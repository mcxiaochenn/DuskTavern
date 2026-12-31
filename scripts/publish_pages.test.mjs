import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';

import {
  PAGES_UPDATES_SCHEMA,
  assertNoOversizedFiles,
  detectPlatformArch,
  sha256Buffer,
  sha256File,
  syncChannelAssets,
  syncWebsiteDist,
} from './publish_pages.mjs';

test('syncWebsiteDist refreshes static files while preserving files/ and writing CNAME', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'dusk-pages-site-'));
  try {
    const pagesDir = path.join(root, 'pages');
    const distDir = path.join(root, 'dist');
    fs.mkdirSync(path.join(pagesDir, 'files', 'stable'), { recursive: true });
    fs.writeFileSync(path.join(pagesDir, 'files', 'stable', 'keep.apk'), 'binary');
    fs.writeFileSync(path.join(pagesDir, 'stale.html'), 'old');

    fs.mkdirSync(path.join(distDir, 'assets'), { recursive: true });
    fs.writeFileSync(path.join(distDir, 'index.html'), '<html>new</html>');
    fs.writeFileSync(path.join(distDir, 'assets', 'app.js'), 'console.log(1);');

    syncWebsiteDist({
      websiteDist: distDir,
      pagesDir,
      siteDomain: 'https://dusktavern.mcxiaochen.top/',
    });

    assert.equal(fs.existsSync(path.join(pagesDir, 'stale.html')), false);
    assert.equal(fs.readFileSync(path.join(pagesDir, 'index.html'), 'utf8'), '<html>new</html>');
    assert.equal(fs.existsSync(path.join(pagesDir, '.nojekyll')), true);
    assert.equal(
      fs.readFileSync(path.join(pagesDir, 'CNAME'), 'utf8'),
      'dusktavern.mcxiaochen.top\n',
    );
    assert.equal(
      fs.readFileSync(path.join(pagesDir, 'files', 'stable', 'keep.apk'), 'utf8'),
      'binary',
    );
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test('syncChannelAssets merges channels, splits oversized files into parts, and preserves exact SHA-256', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'dusk-pages-assets-'));
  try {
    const pagesDir = path.join(root, 'pages');
    const stableSrc = path.join(root, 'stable-src');
    const devSrc = path.join(root, 'dev-src');
    fs.mkdirSync(stableSrc, { recursive: true });
    fs.mkdirSync(devSrc, { recursive: true });

    const bigApkPayload = Buffer.from('A'.repeat(100) + 'B'.repeat(100) + 'C'.repeat(45));
    fs.writeFileSync(path.join(stableSrc, 'DuskTavern-v0.2.1-android-arm64.apk'), bigApkPayload);
    fs.writeFileSync(path.join(stableSrc, 'DuskTavern-v0.2.1-windows-x64.zip'), 'win-stable');
    fs.writeFileSync(path.join(stableSrc, 'DuskTavern-v0.2.1-linux-x64.tar.gz'), 'lin-stable');

    syncChannelAssets({
      pagesDir,
      channel: 'stable',
      assetsDir: stableSrc,
      version: 'v0.2.1',
      build: 80,
      gitSha: 'aaa1111',
      tag: 'v0.2.1',
      notes: 'Stable release',
      htmlUrl: 'https://github.com/mcxiaochenn/DuskTavern/releases/tag/v0.2.1',
      fallbackBaseUrl: 'https://github.com/mcxiaochenn/DuskTavern/releases/download/v0.2.1',
      maxPartBytes: 100,
      hardLimitBytes: 64 * 1024,
      publishedAt: '2026-12-28T00:00:00Z',
    });

    // Oversized APK must NOT exist as a single file on pages branch
    assert.equal(
      fs.existsSync(path.join(pagesDir, 'files', 'stable', 'DuskTavern-v0.2.1-android-arm64.apk')),
      false,
    );

    fs.writeFileSync(path.join(devSrc, 'DuskTavern-ci-android-arm64.apk'), 'apk-dev');
    fs.writeFileSync(path.join(devSrc, 'DuskTavern-ci-windows-x64.zip'), 'win-dev');
    fs.writeFileSync(path.join(devSrc, 'DuskTavern-ci-linux-x64.tar.gz'), 'lin-dev');

    const index = syncChannelAssets({
      pagesDir,
      channel: 'dev',
      assetsDir: devSrc,
      version: '0.2.1',
      build: 95,
      gitSha: 'bbb2222',
      tag: 'dev-latest',
      notes: 'Dev build',
      htmlUrl: 'https://github.com/mcxiaochenn/DuskTavern/releases/tag/dev-latest',
      maxPartBytes: 100,
      hardLimitBytes: 64 * 1024,
      publishedAt: '2026-12-29T06:00:00Z',
    });

    assert.equal(index.schema, PAGES_UPDATES_SCHEMA);
    assert.ok(index.channels.stable, 'stable channel must be preserved');
    assert.ok(index.channels.dev, 'dev channel must be added');

    const stableApk = index.channels.stable.assets.find((a) => a.platform === 'android');
    assert.ok(stableApk);
    assert.equal(stableApk.size, bigApkPayload.length);
    assert.equal(stableApk.sha256, sha256Buffer(bigApkPayload));
    assert.equal(
      stableApk.download_url,
      'https://github.com/mcxiaochenn/DuskTavern/releases/download/v0.2.1/DuskTavern-v0.2.1-android-arm64.apk',
    );
    assert.equal(stableApk.parts.length, 3);
    assert.equal(stableApk.parts[0].download_url, 'files/stable/DuskTavern-v0.2.1-android-arm64.apk.part00');
    assert.equal(stableApk.parts[2].size, 45);

    // Reassemble parts and verify exact byte-for-byte match
    const reassembled = Buffer.concat(
      stableApk.parts.map((part) => fs.readFileSync(path.join(pagesDir, part.download_url))),
    );
    assert.equal(Buffer.compare(reassembled, bigApkPayload), 0);

    const devApk = index.channels.dev.assets.find((a) => a.platform === 'android');
    assert.ok(devApk);
    assert.equal(devApk.download_url, 'files/dev/DuskTavern-ci-android-arm64.apk');
    assert.deepEqual(devApk.parts, []);
    assert.equal(
      devApk.sha256,
      sha256File(path.join(pagesDir, 'files', 'dev', 'DuskTavern-ci-android-arm64.apk')),
    );
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test('detectPlatformArch recognises every published packaging form', () => {
  assert.deepEqual(detectPlatformArch('DuskTavern-v0.3.0-android-arm64.apk'), {
    platform: 'android',
    arch: 'arm64',
  });
  assert.deepEqual(detectPlatformArch('DuskTavern-v0.3.0-windows-x64.zip'), {
    platform: 'windows',
    arch: 'x64',
  });
  assert.deepEqual(detectPlatformArch('DuskTavern-v0.3.0-windows-x64-setup.exe'), {
    platform: 'windows',
    arch: 'x64',
  });
  assert.deepEqual(detectPlatformArch('DuskTavern-v0.3.0-linux-x64.tar.gz'), {
    platform: 'linux',
    arch: 'x64',
  });
  assert.deepEqual(detectPlatformArch('DuskTavern-v0.3.0-linux-x86_64.AppImage'), {
    platform: 'linux',
    arch: 'x64',
  });
  assert.equal(detectPlatformArch('DuskTavern-v0.3.0-notes.txt'), null);
  assert.equal(detectPlatformArch('setup.exe'), null);
  assert.equal(detectPlatformArch('DuskTavern-v0.3.0-macos-universal.dmg'), null);
});

test('syncChannelAssets publishes installer and AppImage next to the portable archives', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'dusk-pages-forms-'));
  try {
    const pagesDir = path.join(root, 'pages');
    const srcDir = path.join(root, 'src');
    fs.mkdirSync(srcDir, { recursive: true });

    fs.writeFileSync(path.join(srcDir, 'DuskTavern-v0.3.0-android-arm64.apk'), 'apk-payload');
    fs.writeFileSync(path.join(srcDir, 'DuskTavern-v0.3.0-windows-x64.zip'), 'win-zip-payload');
    fs.writeFileSync(path.join(srcDir, 'DuskTavern-v0.3.0-windows-x64-setup.exe'), 'win-setup-payload');
    fs.writeFileSync(path.join(srcDir, 'DuskTavern-v0.3.0-linux-x64.tar.gz'), 'lin-tar-payload');
    fs.writeFileSync(path.join(srcDir, 'DuskTavern-v0.3.0-linux-x86_64.AppImage'), 'lin-appimage-payload');
    fs.writeFileSync(path.join(srcDir, 'DuskTavern-v0.3.0-release-notes.txt'), 'ignored');
    fs.writeFileSync(path.join(srcDir, 'unrelated-installer.exe'), 'ignored');

    const index = syncChannelAssets({
      pagesDir,
      channel: 'stable',
      assetsDir: srcDir,
      version: 'v0.3.0',
      build: 120,
      gitSha: 'ccc3333',
      tag: 'v0.3.0',
      notes: 'Stable release',
      htmlUrl: 'https://github.com/mcxiaochenn/DuskTavern/releases/tag/v0.3.0',
      maxPartBytes: 1024 * 1024,
      hardLimitBytes: 64 * 1024,
      publishedAt: '2026-12-31T00:00:00Z',
    });

    const assets = index.channels.stable.assets;
    assert.deepEqual(
      assets.map((asset) => asset.name),
      [
        'DuskTavern-v0.3.0-android-arm64.apk',
        'DuskTavern-v0.3.0-linux-x64.tar.gz',
        'DuskTavern-v0.3.0-linux-x86_64.AppImage',
        'DuskTavern-v0.3.0-windows-x64-setup.exe',
        'DuskTavern-v0.3.0-windows-x64.zip',
      ],
    );

    const byName = new Map(assets.map((asset) => [asset.name, asset]));
    for (const name of [
      'DuskTavern-v0.3.0-windows-x64.zip',
      'DuskTavern-v0.3.0-windows-x64-setup.exe',
    ]) {
      assert.equal(byName.get(name).platform, 'windows');
      assert.equal(byName.get(name).arch, 'x64');
    }
    for (const name of [
      'DuskTavern-v0.3.0-linux-x64.tar.gz',
      'DuskTavern-v0.3.0-linux-x86_64.AppImage',
    ]) {
      assert.equal(byName.get(name).platform, 'linux');
      assert.equal(byName.get(name).arch, 'x64');
    }

    const setup = byName.get('DuskTavern-v0.3.0-windows-x64-setup.exe');
    assert.equal(setup.download_url, 'files/stable/DuskTavern-v0.3.0-windows-x64-setup.exe');
    assert.deepEqual(setup.parts, []);
    assert.equal(
      setup.sha256,
      sha256File(path.join(pagesDir, 'files', 'stable', 'DuskTavern-v0.3.0-windows-x64-setup.exe')),
    );

    const appimage = byName.get('DuskTavern-v0.3.0-linux-x86_64.AppImage');
    assert.equal(appimage.download_url, 'files/stable/DuskTavern-v0.3.0-linux-x86_64.AppImage');

    const checksumLines = fs
      .readFileSync(path.join(pagesDir, 'files', 'stable', 'SHA256SUMS.txt'), 'utf8')
      .trim()
      .split('\n');
    assert.equal(checksumLines.length, 5);

    // Files that are not published packaging forms must never reach the pages branch.
    assert.equal(
      fs.existsSync(path.join(pagesDir, 'files', 'stable', 'DuskTavern-v0.3.0-release-notes.txt')),
      false,
    );
    assert.equal(
      fs.existsSync(path.join(pagesDir, 'files', 'stable', 'unrelated-installer.exe')),
      false,
    );
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test('assertNoOversizedFiles throws when any file exceeds hard limit', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'dusk-pages-limit-'));
  try {
    fs.writeFileSync(path.join(root, 'too-big.bin'), Buffer.alloc(128, 1));
    assert.throws(() => assertNoOversizedFiles(root, 64), /Refusing to publish oversized files/);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});
