import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';

import {
  PAGES_UPDATES_SCHEMA,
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

test('syncChannelAssets merges channels, replaces stale binaries, and emits relative URLs', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'dusk-pages-assets-'));
  try {
    const pagesDir = path.join(root, 'pages');
    const stableSrc = path.join(root, 'stable-src');
    const devSrc = path.join(root, 'dev-src');
    fs.mkdirSync(stableSrc, { recursive: true });
    fs.mkdirSync(devSrc, { recursive: true });

    fs.writeFileSync(path.join(stableSrc, 'DuskTavern-v0.2.0-android-arm64.apk'), 'apk-stable');
    fs.writeFileSync(path.join(stableSrc, 'DuskTavern-v0.2.0-windows-x64.zip'), 'win-stable');
    fs.writeFileSync(path.join(stableSrc, 'DuskTavern-v0.2.0-linux-x64.tar.gz'), 'lin-stable');

    syncChannelAssets({
      pagesDir,
      channel: 'stable',
      assetsDir: stableSrc,
      version: 'v0.2.0',
      build: 80,
      gitSha: 'aaa1111',
      tag: 'v0.2.0',
      notes: 'Stable release',
      htmlUrl: 'https://github.com/mcxiaochenn/DuskTavern/releases/tag/v0.2.0',
      publishedAt: '2026-12-28T00:00:00Z',
    });

    fs.writeFileSync(path.join(devSrc, 'DuskTavern-ci-android-arm64.apk'), 'apk-dev');
    fs.writeFileSync(path.join(devSrc, 'DuskTavern-ci-windows-x64.zip'), 'win-dev');
    fs.writeFileSync(path.join(devSrc, 'DuskTavern-ci-linux-x64.tar.gz'), 'lin-dev');

    const index = syncChannelAssets({
      pagesDir,
      channel: 'dev',
      assetsDir: devSrc,
      version: '0.2.0',
      build: 95,
      gitSha: 'bbb2222',
      tag: 'dev-latest',
      notes: 'Dev build',
      htmlUrl: 'https://github.com/mcxiaochenn/DuskTavern/releases/tag/dev-latest',
      publishedAt: '2026-12-29T06:00:00Z',
    });

    assert.equal(index.schema, PAGES_UPDATES_SCHEMA);
    assert.ok(index.channels.stable, 'stable channel must be preserved');
    assert.ok(index.channels.dev, 'dev channel must be added');
    assert.equal(index.channels.stable.version, '0.2.0');
    assert.equal(index.channels.dev.build, 95);

    const apkAsset = index.channels.dev.assets.find((a) => a.platform === 'android');
    assert.ok(apkAsset);
    assert.equal(apkAsset.download_url, 'files/dev/DuskTavern-ci-android-arm64.apk');
    assert.equal(
      apkAsset.sha256,
      sha256File(path.join(pagesDir, 'files', 'dev', 'DuskTavern-ci-android-arm64.apk')),
    );

    const sums = fs.readFileSync(
      path.join(pagesDir, 'files', 'dev', 'SHA256SUMS.txt'),
      'utf8',
    );
    assert.match(sums, /DuskTavern-ci-android-arm64\.apk/);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});
