#!/usr/bin/env node
/**
 * Publishes the built DuskTavern website and (optionally) channel release assets
 * into a checked-out `pages` branch working directory.
 *
 * Automatically splits binaries larger than `DEFAULT_MAX_PART_BYTES` (20 MiB) into
 * ordered `.part00`, `.part01`, ... chunks so every single file on `pages` stays well
 * below Tencent Cloud EdgeOne Pages' 25 MB per-file deployment limit.
 *
 * Zero external dependencies — runs on Node 20+.
 */

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

export const PAGES_UPDATES_SCHEMA = 2;
export const DEFAULT_MAX_PART_BYTES = 20 * 1024 * 1024; // 20 MiB (< 25 MB EdgeOne limit)
export const HARD_FILE_SIZE_LIMIT_BYTES = 24 * 1024 * 1024; // 24 MiB safety guardrail

export function parseArgs(argv) {
  const args = {};
  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (!token.startsWith('--')) continue;
    const key = token.slice(2);
    const next = argv[i + 1];
    if (next === undefined || next.startsWith('--')) {
      args[key] = true;
    } else {
      args[key] = next;
      i += 1;
    }
  }
  return args;
}

export function sha256Buffer(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

export function sha256File(filePath) {
  return sha256Buffer(fs.readFileSync(filePath));
}

export function detectPlatformArch(filename) {
  const lower = filename.toLowerCase();
  if (lower.endsWith('.apk')) {
    return { platform: 'android', arch: 'arm64' };
  }
  // Windows ships both the portable .zip and the Inno Setup installer (-setup.exe).
  if (lower.includes('windows') && (lower.endsWith('.zip') || lower.endsWith('.exe'))) {
    return { platform: 'windows', arch: 'x64' };
  }
  // Linux ships both the portable .tar.gz and the single-file .AppImage.
  if (lower.includes('linux') && (lower.endsWith('.tar.gz') || lower.endsWith('.appimage'))) {
    return { platform: 'linux', arch: 'x64' };
  }
  return null;
}

/**
 * Splits `srcFile` into ordered `<filename>.part00`, `<filename>.part01`, ... files
 * inside `destDir`, each at most `maxPartBytes` bytes.
 */
export function splitFileIntoParts(srcFile, destDir, filename, channel, maxPartBytes) {
  const fullData = fs.readFileSync(srcFile);
  const parts = [];
  let offset = 0;
  let index = 0;
  while (offset < fullData.length) {
    const end = Math.min(offset + maxPartBytes, fullData.length);
    const slice = fullData.subarray(offset, end);
    const partName = `${filename}.part${String(index).padStart(2, '0')}`;
    const partPath = path.join(destDir, partName);
    fs.writeFileSync(partPath, slice);
    parts.push({
      index,
      name: partName,
      size: slice.length,
      sha256: sha256Buffer(slice),
      download_url: `files/${channel}/${partName}`,
    });
    offset = end;
    index += 1;
  }
  return parts;
}

/**
 * Fails loudly if any file under `pagesDir` (excluding `.git`) exceeds `limitBytes`,
 * preventing silent EdgeOne Pages deployment rejections.
 */
export function assertNoOversizedFiles(pagesDir, limitBytes = HARD_FILE_SIZE_LIMIT_BYTES) {
  const oversized = [];
  function walk(dir) {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      if (entry.name === '.git') continue;
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        walk(full);
      } else if (entry.isFile()) {
        const { size } = fs.statSync(full);
        if (size > limitBytes) {
          oversized.push({
            path: path.relative(pagesDir, full),
            size,
          });
        }
      }
    }
  }
  if (fs.existsSync(pagesDir)) {
    walk(pagesDir);
  }
  if (oversized.length > 0) {
    const detail = oversized
      .map((item) => `${item.path} (${(item.size / (1024 * 1024)).toFixed(2)} MiB)`)
      .join(', ');
    throw new Error(
      `Refusing to publish oversized files exceeding ${(limitBytes / (1024 * 1024)).toFixed(0)} MiB EdgeOne Pages guardrail: ${detail}`,
    );
  }
}

export function syncWebsiteDist({ websiteDist, pagesDir, siteDomain }) {
  if (!websiteDist) return;
  if (!fs.existsSync(websiteDist)) {
    throw new Error(`Website dist directory not found: ${websiteDist}`);
  }
  fs.mkdirSync(pagesDir, { recursive: true });

  // Remove old static site files while preserving `.git`, `files`, and `CNAME`.
  for (const entry of fs.readdirSync(pagesDir)) {
    if (entry === '.git' || entry === 'files' || entry === 'CNAME') continue;
    fs.rmSync(path.join(pagesDir, entry), { recursive: true, force: true });
  }

  fs.cpSync(websiteDist, pagesDir, { recursive: true });
  fs.writeFileSync(path.join(pagesDir, '.nojekyll'), '', 'utf8');

  if (typeof siteDomain === 'string' && siteDomain.trim().length > 0) {
    const cleanDomain = siteDomain
      .trim()
      .replace(/^https?:\/\//i, '')
      .replace(/\/.*$/, '');
    if (cleanDomain) {
      fs.writeFileSync(path.join(pagesDir, 'CNAME'), `${cleanDomain}\n`, 'utf8');
    }
  }
}

export function syncChannelAssets({
  pagesDir,
  channel,
  assetsDir,
  version,
  build,
  gitSha = '',
  tag,
  notes = '',
  htmlUrl = '',
  fallbackBaseUrl = '',
  maxPartBytes = DEFAULT_MAX_PART_BYTES,
  hardLimitBytes = HARD_FILE_SIZE_LIMIT_BYTES,
  publishedAt = new Date().toISOString().replace(/\.\d{3}Z$/, 'Z'),
}) {
  const cleanChannel = String(channel || '').trim().toLowerCase();
  if (cleanChannel !== 'stable' && cleanChannel !== 'dev') {
    throw new Error(`Unsupported channel "${channel}"; expected "stable" or "dev".`);
  }
  if (!assetsDir || !fs.existsSync(assetsDir)) {
    throw new Error(`Assets directory not found: ${assetsDir}`);
  }
  if (!Number.isFinite(maxPartBytes) || maxPartBytes <= 0) {
    throw new Error(`Invalid maxPartBytes: ${maxPartBytes}`);
  }

  const filesRoot = path.join(pagesDir, 'files');
  const channelDir = path.join(filesRoot, cleanChannel);
  fs.mkdirSync(channelDir, { recursive: true });

  // Collect candidate binary archives from assetsDir.
  const sourceEntries = fs
    .readdirSync(assetsDir, { withFileTypes: true })
    .filter((d) => d.isFile())
    .map((d) => d.name)
    .filter((name) => detectPlatformArch(name) !== null)
    .sort();

  if (sourceEntries.length === 0) {
    throw new Error(`No supported release binaries found in ${assetsDir}`);
  }

  // Remove stale channel binaries, parts, and checksums before copying the new build.
  for (const existing of fs.readdirSync(channelDir)) {
    fs.rmSync(path.join(channelDir, existing), { recursive: true, force: true });
  }

  const cleanFallbackBase = String(fallbackBaseUrl || '').trim().replace(/\/+$/, '');
  const checksumLines = [];
  const manifestAssets = [];

  for (const filename of sourceEntries) {
    const src = path.join(assetsDir, filename);
    const stat = fs.statSync(src);
    const digest = sha256File(src);
    const { platform, arch } = detectPlatformArch(filename);
    checksumLines.push(`${digest}  ${filename}`);

    if (stat.size <= maxPartBytes) {
      const dest = path.join(channelDir, filename);
      fs.copyFileSync(src, dest);
      manifestAssets.push({
        platform,
        arch,
        name: filename,
        size: stat.size,
        sha256: digest,
        download_url: `files/${cleanChannel}/${filename}`,
        parts: [],
      });
    } else {
      const parts = splitFileIntoParts(src, channelDir, filename, cleanChannel, maxPartBytes);
      const fallbackUrl = cleanFallbackBase ? `${cleanFallbackBase}/${filename}` : '';
      manifestAssets.push({
        platform,
        arch,
        name: filename,
        size: stat.size,
        sha256: digest,
        download_url: fallbackUrl,
        parts,
      });
    }
  }

  fs.writeFileSync(
    path.join(channelDir, 'SHA256SUMS.txt'),
    `${checksumLines.join('\n')}\n`,
    'utf8',
  );

  const updatesJsonPath = path.join(filesRoot, 'updates.json');
  let index = {
    schema: PAGES_UPDATES_SCHEMA,
    updated_at: publishedAt,
    channels: {},
  };
  if (fs.existsSync(updatesJsonPath)) {
    try {
      const parsed = JSON.parse(fs.readFileSync(updatesJsonPath, 'utf8'));
      if (parsed && typeof parsed === 'object' && parsed.channels && typeof parsed.channels === 'object') {
        index = {
          schema: PAGES_UPDATES_SCHEMA,
          updated_at: publishedAt,
          channels: { ...parsed.channels },
        };
      }
    } catch {
      // Overwrite corrupted index cleanly.
    }
  }

  const cleanVersion = String(version || '').replace(/^v/i, '').trim();
  const numericBuild = Number.parseInt(String(build || '0'), 10) || 0;

  index.channels[cleanChannel] = {
    schema: 1,
    channel: cleanChannel,
    version: cleanVersion,
    build: numericBuild,
    git_sha: String(gitSha || '').trim(),
    tag: String(tag || '').trim() || (cleanChannel === 'stable' ? `v${cleanVersion}` : 'dev-latest'),
    published_at: publishedAt,
    notes: String(notes || '').trim(),
    html_url: String(htmlUrl || '').trim(),
    assets: manifestAssets,
  };

  fs.writeFileSync(updatesJsonPath, `${JSON.stringify(index, null, 2)}\n`, 'utf8');
  assertNoOversizedFiles(pagesDir, hardLimitBytes);
  return index;
}

function main() {
  const args = parseArgs(process.argv.slice(2));
  const pagesDir = args['pages-dir'];
  if (!pagesDir) {
    throw new Error('Missing required argument: --pages-dir <path>');
  }

  if (args['website-dist']) {
    syncWebsiteDist({
      websiteDist: args['website-dist'],
      pagesDir,
      siteDomain: args['site-domain'] || '',
    });
  }

  const maxPartBytes = args['max-part-bytes']
    ? Number.parseInt(String(args['max-part-bytes']), 10)
    : DEFAULT_MAX_PART_BYTES;

  if (args['channel']) {
    let notes = args['notes'] || '';
    if (args['notes-file'] && fs.existsSync(args['notes-file'])) {
      notes = fs.readFileSync(args['notes-file'], 'utf8');
    }
    const index = syncChannelAssets({
      pagesDir,
      channel: args['channel'],
      assetsDir: args['assets-dir'],
      version: args['version'],
      build: args['build'],
      gitSha: args['git-sha'] || '',
      tag: args['tag'] || '',
      notes,
      htmlUrl: args['html-url'] || '',
      fallbackBaseUrl: args['fallback-base-url'] || '',
      maxPartBytes,
      publishedAt: args['published-at'] || undefined,
    });
    console.log(`Updated ${path.join(pagesDir, 'files', 'updates.json')} for channel "${args['channel']}" (channels: ${Object.keys(index.channels).join(', ')})`);
  } else {
    assertNoOversizedFiles(pagesDir);
    console.log(`Synced website dist into ${pagesDir} (files/ preserved).`);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main();
}
