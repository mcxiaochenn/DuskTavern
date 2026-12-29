#!/usr/bin/env node
/**
 * Publishes the built DuskTavern website and (optionally) channel release assets
 * into a checked-out `pages` branch working directory.
 *
 * Zero external dependencies — runs on Node 20+.
 */

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

export const PAGES_UPDATES_SCHEMA = 2;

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

export function sha256File(filePath) {
  const hash = crypto.createHash('sha256');
  hash.update(fs.readFileSync(filePath));
  return hash.digest('hex');
}

export function detectPlatformArch(filename) {
  const lower = filename.toLowerCase();
  if (lower.endsWith('.apk')) {
    return { platform: 'android', arch: 'arm64' };
  }
  if (lower.endsWith('.zip') && lower.includes('windows')) {
    return { platform: 'windows', arch: 'x64' };
  }
  if (lower.endsWith('.tar.gz') && lower.includes('linux')) {
    return { platform: 'linux', arch: 'x64' };
  }
  return null;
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
  publishedAt = new Date().toISOString().replace(/\.\d{3}Z$/, 'Z'),
}) {
  const cleanChannel = String(channel || '').trim().toLowerCase();
  if (cleanChannel !== 'stable' && cleanChannel !== 'dev') {
    throw new Error(`Unsupported channel "${channel}"; expected "stable" or "dev".`);
  }
  if (!assetsDir || !fs.existsSync(assetsDir)) {
    throw new Error(`Assets directory not found: ${assetsDir}`);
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

  // Remove stale channel binaries and checksums before copying the new build.
  for (const existing of fs.readdirSync(channelDir)) {
    fs.rmSync(path.join(channelDir, existing), { recursive: true, force: true });
  }

  const checksumLines = [];
  const manifestAssets = [];

  for (const filename of sourceEntries) {
    const src = path.join(assetsDir, filename);
    const dest = path.join(channelDir, filename);
    fs.copyFileSync(src, dest);
    const stat = fs.statSync(dest);
    const digest = sha256File(dest);
    const { platform, arch } = detectPlatformArch(filename);
    checksumLines.push(`${digest}  ${filename}`);
    manifestAssets.push({
      platform,
      arch,
      name: filename,
      size: stat.size,
      sha256: digest,
      download_url: `files/${cleanChannel}/${filename}`,
    });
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
      publishedAt: args['published-at'] || undefined,
    });
    console.log(`Updated ${path.join(pagesDir, 'files', 'updates.json')} for channel "${args['channel']}" (channels: ${Object.keys(index.channels).join(', ')})`);
  } else {
    console.log(`Synced website dist into ${pagesDir} (files/ preserved).`);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main();
}
