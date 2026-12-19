#!/usr/bin/env node
/**
 * Zero-dependency Dart/Flutter dependency license auditor for DuskTavern.
 *
 * Strictly enforces AGENTS.md §2 & docs/ARCHITECTURE.md §6.1:
 *   Allowed (auto-pass):
 *     MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC,
 *     Zlib, BSL-1.0, CC0-1.0, Unlicense, Unicode-3.0
 *   Restricted (blocked unless explicitly approved):
 *     MPL-2.0
 *   Forbidden (always hard-blocked):
 *     GPL, AGPL, SSPL, BUSL, LGPL, or unknown/missing LICENSE
 *
 * Usage:
 *   node scripts/audit_dart_licenses.mjs \
 *     --pubspec-lock app/pubspec.lock \
 *     --pub-cache ~/.pub-cache
 *
 * Exit codes:
 *   0 = all packages pass the allowlist
 *   1 = forbidden/restricted/unknown license or missing metadata
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const ALLOWED_LICENSES = new Set([
  'MIT',
  'Apache-2.0',
  'BSD-2-Clause',
  'BSD-3-Clause',
  'ISC',
  'Zlib',
  'BSL-1.0',
  'CC0-1.0',
  'Unlicense',
  'Unicode-3.0',
]);

const KNOWN_FLUTTER_SDK_PACKAGES = new Set([
  'flutter',
  'flutter_driver',
  'flutter_goldens',
  'flutter_localizations',
  'flutter_test',
  'flutter_web_plugins',
  'integration_test',
  'sky_engine',
]);

function expandHome(inputPath) {
  if (!inputPath) return inputPath;
  if (inputPath === '~') return os.homedir();
  if (inputPath.startsWith('~/') || inputPath.startsWith('~\\')) {
    return path.join(os.homedir(), inputPath.slice(2));
  }
  return inputPath;
}

function parseArgs(argv) {
  const args = {
    pubspecLock: 'app/pubspec.lock',
    pubCache: process.env.PUB_CACHE || path.join(os.homedir(), '.pub-cache'),
  };

  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (token === '--pubspec-lock') {
      const value = argv[++i];
      if (!value) throw new Error('Missing value for --pubspec-lock');
      args.pubspecLock = value;
    } else if (token.startsWith('--pubspec-lock=')) {
      args.pubspecLock = token.slice('--pubspec-lock='.length);
    } else if (token === '--pub-cache') {
      const value = argv[++i];
      if (!value) throw new Error('Missing value for --pub-cache');
      args.pubCache = value;
    } else if (token.startsWith('--pub-cache=')) {
      args.pubCache = token.slice('--pub-cache='.length);
    } else if (token === '--help' || token === '-h') {
      console.log(
        'Usage: node scripts/audit_dart_licenses.mjs --pubspec-lock <path> --pub-cache <path>',
      );
      process.exit(0);
    } else {
      throw new Error(`Unknown argument: ${token}`);
    }
  }

  return {
    pubspecLock: path.resolve(expandHome(args.pubspecLock)),
    pubCache: path.resolve(expandHome(args.pubCache)),
  };
}

function unquoteYaml(raw) {
  const value = raw.trim();
  if (
    value.length >= 2 &&
    ((value.startsWith('"') && value.endsWith('"')) ||
      (value.startsWith("'") && value.endsWith("'")))
  ) {
    return value.slice(1, -1);
  }
  return value;
}

/**
 * Minimal, strict parser for Dart pubspec.lock files.
 */
function parsePubspecLock(content) {
  const lines = content.split(/\r?\n/);
  const packages = [];
  let inPackages = false;
  let current = null;
  let inDescription = false;

  for (const line of lines) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith('#')) {
      continue;
    }

    const indent = line.length - line.trimStart().length;

    if (indent === 0) {
      if (trimmed === 'packages:') {
        inPackages = true;
        current = null;
        inDescription = false;
      } else {
        inPackages = false;
        current = null;
        inDescription = false;
      }
      continue;
    }

    if (!inPackages) continue;

    if (indent === 2 && trimmed.endsWith(':')) {
      const name = unquoteYaml(trimmed.slice(0, -1));
      current = {
        name,
        dependency: '',
        source: '',
        version: '',
        description: {},
      };
      packages.push(current);
      inDescription = false;
      continue;
    }

    if (!current) continue;

    if (indent === 4) {
      inDescription = false;
      const sepIdx = trimmed.indexOf(':');
      if (sepIdx === -1) continue;
      const key = trimmed.slice(0, sepIdx).trim();
      const rawVal = trimmed.slice(sepIdx + 1).trim();
      if (key === 'description') {
        if (rawVal) {
          current.description = unquoteYaml(rawVal);
        } else {
          current.description = {};
          inDescription = true;
        }
      } else if (key === 'dependency' || key === 'source' || key === 'version') {
        current[key] = unquoteYaml(rawVal);
      }
      continue;
    }

    if (indent >= 6 && inDescription && typeof current.description === 'object') {
      const sepIdx = trimmed.indexOf(':');
      if (sepIdx === -1) continue;
      const key = trimmed.slice(0, sepIdx).trim();
      const rawVal = trimmed.slice(sepIdx + 1).trim();
      current.description[key] = unquoteYaml(rawVal);
    }
  }

  return packages;
}

function hostDirCandidates(rawUrl) {
  const urlStr = rawUrl || 'https://pub.dev';
  const candidates = new Set();
  try {
    const parsed = new URL(urlStr);
    candidates.add(parsed.host);
    candidates.add(parsed.hostname);
    // Legacy pub cache encoding for non-default hosts
    candidates.add(urlStr.replace(/^https?:\/\//, '').replace(/[/:]/g, '%'));
  } catch {
    candidates.add('pub.dev');
  }
  return [...candidates];
}

function resolvePackageDir(pkg, pubCache, lockDir) {
  if (pkg.source === 'path') {
    const relPath =
      typeof pkg.description === 'object' ? pkg.description.path : String(pkg.description || '');
    if (!relPath) return null;
    const candidate = path.resolve(lockDir, relPath);
    return fs.existsSync(candidate) ? candidate : null;
  }

  if (pkg.source === 'hosted') {
    const hostedRoot = path.join(pubCache, 'hosted');
    if (!fs.existsSync(hostedRoot)) return null;

    const dirName = `${pkg.name}-${pkg.version}`;
    const rawUrl = typeof pkg.description === 'object' ? pkg.description.url : '';
    for (const host of hostDirCandidates(rawUrl)) {
      const candidate = path.join(hostedRoot, host, dirName);
      if (fs.existsSync(candidate)) return candidate;
    }

    // Fallback: scan host subdirectories inside .pub-cache/hosted
    for (const entry of fs.readdirSync(hostedRoot, { withFileTypes: true })) {
      if (!entry.isDirectory()) continue;
      const candidate = path.join(hostedRoot, entry.name, dirName);
      if (fs.existsSync(candidate)) return candidate;
    }
    return null;
  }

  if (pkg.source === 'git') {
    const gitRoot = path.join(pubCache, 'git');
    if (!fs.existsSync(gitRoot)) return null;
    const resolvedRef =
      typeof pkg.description === 'object' ? pkg.description['resolved-ref'] || '' : '';
    if (resolvedRef) {
      const exact = path.join(gitRoot, `${pkg.name}-${resolvedRef}`);
      if (fs.existsSync(exact)) return exact;
      const prefix = `${pkg.name}-${resolvedRef.slice(0, 7)}`;
      for (const entry of fs.readdirSync(gitRoot, { withFileTypes: true })) {
        if (entry.isDirectory() && entry.name.startsWith(prefix)) {
          return path.join(gitRoot, entry.name);
        }
      }
    }
    return null;
  }

  return null;
}

function findLicenseFiles(pkgDir) {
  const exactNames = new Set([
    'license',
    'license.md',
    'license.txt',
    'licence',
    'licence.md',
    'licence.txt',
    'copying',
    'copying.md',
    'copying.txt',
  ]);

  const files = [];
  for (const entry of fs.readdirSync(pkgDir, { withFileTypes: true })) {
    if (!entry.isFile()) continue;
    const lower = entry.name.toLowerCase();
    if (exactNames.has(lower) || lower.startsWith('license.') || lower.startsWith('licence.')) {
      files.push(path.join(pkgDir, entry.name));
    }
  }
  return files.sort();
}

function normalizeText(text) {
  return text
    .replace(/\r\n/g, '\n')
    .replace(/[#*_`>]/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
    .toLowerCase();
}

/**
 * Detects allowed, restricted, and forbidden license identifiers in text.
 */
function classifyLicenseText(rawText) {
  const text = normalizeText(rawText);
  const allowedFound = new Set();
  const blockedFound = new Set();

  // Forbidden / restricted checks
  if (/gnu affero general public license/.test(text) || /\bagpl[- ]?(?:v?[23](?:\.0)?)\b/.test(text)) {
    blockedFound.add('AGPL');
  }
  if (/gnu lesser general public license/.test(text) || /gnu library general public license/.test(text) || /\blgpl[- ]?(?:v?2\.1|v?3(?:\.0)?)\b/.test(text)) {
    blockedFound.add('LGPL');
  }
  if (/gnu general public license/.test(text) && !/gnu lesser general public license/.test(text) && !/gnu affero general public license/.test(text)) {
    blockedFound.add('GPL');
  }
  if (/server side public license/.test(text) || /\bsspl[- ]?1\.0\b/.test(text)) {
    blockedFound.add('SSPL');
  }
  if (/business source license/.test(text) || /\bbusl[- ]?1\.1\b/.test(text)) {
    blockedFound.add('BUSL');
  }
  if (/mozilla public license/.test(text) && /\bversion\s+2\.0\b|\b2\.0\b/.test(text)) {
    blockedFound.add('MPL-2.0');
  }

  // Allowed checks (exact allowlist from AGENTS.md §2)
  if (
    /permission is hereby granted,\s*free of charge/.test(text) &&
    /without restriction/.test(text)
  ) {
    allowedFound.add('MIT');
  }
  if (/apache license/.test(text) && /version 2\.0/.test(text)) {
    allowedFound.add('Apache-2.0');
  }
  if (/redistribution and use in source and binary forms/.test(text)) {
    if (
      /neither the name of/.test(text) ||
      /the names of its contributors may (?:not )?be used to endorse/.test(text)
    ) {
      allowedFound.add('BSD-3-Clause');
    } else {
      allowedFound.add('BSD-2-Clause');
    }
  }
  if (/permission to use,\s*copy,\s*modify,\s*and\/or distribute this software/.test(text)) {
    allowedFound.add('ISC');
  }
  if (
    /this software is provided 'as-is'/.test(text) &&
    /altered source versions must be plainly marked/.test(text)
  ) {
    allowedFound.add('Zlib');
  }
  if (/boost software license\s*[-–]?\s*version 1\.0/.test(text)) {
    allowedFound.add('BSL-1.0');
  }
  if (/cc0 1\.0 universal/.test(text) || /creative commons zero/.test(text)) {
    allowedFound.add('CC0-1.0');
  }
  if (/this is free and unencumbered software released into the public domain/.test(text)) {
    allowedFound.add('Unlicense');
  }
  if (
    /unicode license v3/.test(text) ||
    /unicode,\s*inc\.\s*license agreement/.test(text)
  ) {
    allowedFound.add('Unicode-3.0');
  }

  // Explicit dual-license OR clause detection (e.g. "dual-licensed under MIT or GPL-3.0")
  const hasExplicitOr =
    /dual[- ]licensed under/.test(text) ||
    /licensed under either/.test(text) ||
    /\b(?:mit|apache-?2\.0|bsd-[23]-clause)\s+or\s+(?:apache-?2\.0|mit|gpl|lgpl|agpl|mpl)\b/.test(
      text,
    );

  return {
    allowed: [...allowedFound],
    blocked: [...blockedFound],
    hasExplicitOr,
  };
}

function auditPackage(pkg, pubCache, lockDir) {
  if (pkg.source === 'sdk') {
    if (KNOWN_FLUTTER_SDK_PACKAGES.has(pkg.name)) {
      return {
        name: pkg.name,
        version: pkg.version,
        source: pkg.source,
        status: 'PASS',
        licenses: ['BSD-3-Clause (SDK)'],
        reason: 'Flutter/Dart SDK package',
      };
    }
    return {
      name: pkg.name,
      version: pkg.version,
      source: pkg.source,
      status: 'FAIL',
      licenses: [],
      reason: `Unrecognized SDK package: ${pkg.name}`,
    };
  }

  const pkgDir = resolvePackageDir(pkg, pubCache, lockDir);
  if (!pkgDir) {
    return {
      name: pkg.name,
      version: pkg.version,
      source: pkg.source,
      status: 'FAIL',
      licenses: [],
      reason: `Package directory not found in cache (${pubCache})`,
    };
  }

  const licenseFiles = findLicenseFiles(pkgDir);
  if (licenseFiles.length === 0) {
    return {
      name: pkg.name,
      version: pkg.version,
      source: pkg.source,
      status: 'FAIL',
      licenses: [],
      reason: `No LICENSE file found in ${pkgDir}`,
    };
  }

  const combinedAllowed = new Set();
  const combinedBlocked = new Set();
  let explicitOrSeen = false;

  for (const file of licenseFiles) {
    const content = fs.readFileSync(file, 'utf8');
    const result = classifyLicenseText(content);
    for (const lic of result.allowed) combinedAllowed.add(lic);
    for (const lic of result.blocked) combinedBlocked.add(lic);
    if (result.hasExplicitOr) explicitOrSeen = true;
  }

  const allowedList = [...combinedAllowed].filter((lic) => ALLOWED_LICENSES.has(lic));
  const blockedList = [...combinedBlocked];

  if (blockedList.length > 0 && !(explicitOrSeen && allowedList.length > 0)) {
    return {
      name: pkg.name,
      version: pkg.version,
      source: pkg.source,
      status: 'FAIL',
      licenses: [...allowedList, ...blockedList],
      reason: `Forbidden/restricted license detected: ${blockedList.join(', ')}`,
    };
  }

  if (allowedList.length === 0) {
    return {
      name: pkg.name,
      version: pkg.version,
      source: pkg.source,
      status: 'FAIL',
      licenses: [],
      reason: `Could not identify an allowlisted license in: ${licenseFiles
        .map((f) => path.basename(f))
        .join(', ')}`,
    };
  }

  const note =
    blockedList.length > 0
      ? `Dual-licensed OR; selecting ${allowedList.join(', ')}`
      : licenseFiles.map((f) => path.basename(f)).join(', ');

  return {
    name: pkg.name,
    version: pkg.version,
    source: pkg.source,
    status: 'PASS',
    licenses: allowedList,
    reason: note,
  };
}

function main() {
  const { pubspecLock, pubCache } = parseArgs(process.argv.slice(2));

  if (!fs.existsSync(pubspecLock)) {
    console.error(`ERROR: pubspec.lock not found: ${pubspecLock}`);
    process.exit(1);
  }

  const content = fs.readFileSync(pubspecLock, 'utf8');
  if (!/^packages:/m.test(content)) {
    console.error(`ERROR: Invalid pubspec.lock (missing top-level "packages:"): ${pubspecLock}`);
    process.exit(1);
  }

  const packages = parsePubspecLock(content);
  const lockDir = path.dirname(pubspecLock);

  const results = packages.map((pkg) => auditPackage(pkg, pubCache, lockDir));
  const failures = results.filter((r) => r.status === 'FAIL');

  console.log(`Audited ${results.length} Dart/Flutter packages from ${pubspecLock}`);
  console.log(`Pub cache: ${pubCache}`);
  console.log('');

  for (const r of results) {
    const licLabel = r.licenses.length > 0 ? r.licenses.join(' + ') : 'UNKNOWN';
    console.log(`[${r.status}] ${r.name} ${r.version} (${r.source}) — ${licLabel} | ${r.reason}`);
  }

  console.log('');
  console.log(`Summary: ${results.length - failures.length} passed, ${failures.length} failed.`);

  if (failures.length > 0) {
    console.error('License audit FAILED. Disallowed or unrecognized packages:');
    for (const f of failures) {
      console.error(`  - ${f.name} ${f.version}: ${f.reason}`);
    }
    process.exit(1);
  }
}

main();
