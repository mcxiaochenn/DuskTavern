import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';

import {
  PAGES_UPDATES_SCHEMA,
  assertNoOversizedFiles,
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

test('assertNoOversizedFiles throws when any file exceeds hard limit', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'dusk-pages-limit-'));
  try {
    fs.writeFileSync(path.join(root, 'too-big.bin'), Buffer.alloc(128, 1));
    assert.throws(() => assertNoOversizedFiles(root, 64), /Refusing to publish oversized files/);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});
