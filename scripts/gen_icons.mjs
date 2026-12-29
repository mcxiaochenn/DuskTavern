#!/usr/bin/env node
/**
 * Dev-only icon generator for DuskTavern (not bundled into the app).
 * Renders app/assets/branding/logo_dark.svg into:
 *   - Android mipmap-*dpi/ic_launcher.png (legacy API 24-25 fallback)
 *   - Windows app/windows/runner/resources/app_icon.ico (multi-size ICO)
 *   - Linux app/linux/dusktavern.png (256x256)
 *
 * Usage:
 *   node scripts/gen_icons.mjs
 * Requires @resvg/resvg-js (installed ephemerally or via npx).
 */
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';

const root = process.cwd();
const darkSvgPath = path.join(root, 'app/assets/branding/logo_dark.svg');
const svg = fs.readFileSync(darkSvgPath, 'utf8');

async function loadResvg() {
  try {
    return await import('@resvg/resvg-js');
  } catch {
    const req = createRequire(import.meta.url);
    const searchPaths = (process.env.NODE_PATH || '')
      .split(path.delimiter)
      .filter(Boolean);
    for (const dir of searchPaths) {
      try {
        return req(path.join(dir, '@resvg/resvg-js'));
      } catch {
        // continue
      }
    }
    console.error('Install @resvg/resvg-js in a temp dir or run with NODE_PATH.');
    process.exit(1);
  }
}

function renderPng(Resvg, size) {
  const resvg = new Resvg(svg, { fitTo: { mode: 'width', value: size } });
  return resvg.render().asPng();
}

function buildIco(pngEntries) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(pngEntries.length, 4);

  const dirEntries = [];
  let offset = 6 + pngEntries.length * 16;
  for (const { size, data } of pngEntries) {
    const entry = Buffer.alloc(16);
    entry.writeUInt8(size >= 256 ? 0 : size, 0);
    entry.writeUInt8(size >= 256 ? 0 : size, 1);
    entry.writeUInt8(0, 2);
    entry.writeUInt8(0, 3);
    entry.writeUInt16LE(1, 4);
    entry.writeUInt16LE(32, 6);
    entry.writeUInt32LE(data.length, 8);
    entry.writeUInt32LE(offset, 12);
    dirEntries.push(entry);
    offset += data.length;
  }
  return Buffer.concat([header, ...dirEntries, ...pngEntries.map((e) => e.data)]);
}

const { Resvg } = await loadResvg();

const androidSizes = [
  ['mipmap-mdpi', 48],
  ['mipmap-hdpi', 72],
  ['mipmap-xhdpi', 96],
  ['mipmap-xxhdpi', 144],
  ['mipmap-xxxhdpi', 192],
];

for (const [folder, size] of androidSizes) {
  const out = path.join(root, 'app/android/app/src/main/res', folder, 'ic_launcher.png');
  fs.mkdirSync(path.dirname(out), { recursive: true });
  fs.writeFileSync(out, renderPng(Resvg, size));
  console.log(`Generated ${out} (${size}x${size})`);
}

const linuxPng = path.join(root, 'app/linux/dusktavern.png');
fs.writeFileSync(linuxPng, renderPng(Resvg, 256));
console.log(`Generated ${linuxPng} (256x256)`);

const icoSizes = [16, 32, 48, 64, 128, 256];
const icoBuf = buildIco(icoSizes.map((size) => ({ size, data: renderPng(Resvg, size) })));
const icoPath = path.join(root, 'app/windows/runner/resources/app_icon.ico');
fs.writeFileSync(icoPath, icoBuf);
console.log(`Generated ${icoPath} (${icoSizes.join(',')})`);
