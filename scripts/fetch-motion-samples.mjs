#!/usr/bin/env node
/**
 * L2/L5-compliant fetcher for small M1 motion-capture benchmark samples.
 * Downloads ONLY verified < 100 MB individual files into gitignored `data/motion-cache/`
 * and records/verifies SHA-256 digests in `data/motion-cache/manifest.json`.
 *
 * Usage:
 *   node scripts/fetch-motion-samples.mjs [--sources s2,s3]
 */

import { createHash } from 'node:crypto';
import { mkdir, readFile, stat, writeFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(__dirname, '..');
const CACHE_ROOT = join(REPO_ROOT, 'data', 'motion-cache');
const MAX_FILE_BYTES = 100 * 1024 * 1024; // Hard L5 ceiling (100 MB)

/** @type {Array<{id:string, source:string, relPath:string, url:string, expectedSha256?:string, license:string, role:string}>} */
const CATALOG = [
  // S2 — 100STYLE (CC BY 4.0, individual files from https://www.ianxmason.com/100style/)
  {
    id: 's2_frame_cuts',
    source: 's2',
    relPath: 's2/Frame_Cuts.csv',
    url: 'https://drive.google.com/uc?id=1d0VM8k4UjA4dDmaviuZMjAf-WQNLUwnZ&export=download',
    expectedSha256: 'E3C1D2BEAB6486E083622CEF6A5402FE9B20EDC75A9963EA30675C67EC29EE82',
    license: 'CC-BY-4.0',
    role: 'metadata',
  },
  {
    id: 's2_neutral_fw',
    source: 's2',
    relPath: 's2/Neutral_FW.bvh',
    url: 'https://drive.google.com/uc?id=1-TqZdIJvpr-QVvAmYJREUZkuAgpAQSfd&export=download',
    expectedSha256: '2F28800BAA299547C42C257D1C926172542A1E69B46A3D3E6AA0ADED0E9B40F6',
    license: 'CC-BY-4.0',
    role: 'walk_straight',
  },
  {
    id: 's2_neutral_id',
    source: 's2',
    relPath: 's2/Neutral_ID.bvh',
    url: 'https://drive.google.com/uc?id=1Vnz5wnFmOztNzaSBHjSt9v6y0pl0FK8X&export=download',
    expectedSha256: '71AEAD2E3246BDB47A5B839CB3E60E0574E9A1A046C071CC147E2922A35F259F',
    license: 'CC-BY-4.0',
    role: 'idle',
  },
  {
    id: 's2_proud_fw',
    source: 's2',
    relPath: 's2/Proud_FW.bvh',
    url: 'https://drive.google.com/uc?id=1KVawIc51q7SZxtuMJDXFeIztNFEFqSn8&export=download',
    expectedSha256: 'DDE403F6E8A64F1FF13689354D6B3E495C41C295FE364C620965BA98BEEB7DCA',
    license: 'CC-BY-4.0',
    role: 'walk_style_proud',
  },
  {
    id: 's2_depressed_fw',
    source: 's2',
    relPath: 's2/Depressed_FW.bvh',
    url: 'https://drive.google.com/uc?id=1rojQ60Srrc2C61FnU7fQ5pEUsjy_vkbX&export=download',
    expectedSha256: '16E5A44AE16FBF732A52DCA8E59D2A9B6EEB7BE9822AD5758402F73828088B66',
    license: 'CC-BY-4.0',
    role: 'walk_style_depressed',
  },
  // S3 — CMU Graphics Lab Mocap (cgspeed 2010 MotionBuilder BVH conversion)
  {
    id: 's3_07_01_walk',
    source: 's3',
    relPath: 's3/07_01.bvh',
    url: 'https://raw.githubusercontent.com/una-dinosauria/cmu-mocap/master/data/007/07_01.bvh',
    expectedSha256: 'F8D82EA6ED1AAB0CB7D9EE680F476B65471E2322E1DA84ADD8A8527A2CB0B9A2',
    license: 'CMU-Mocap-Terms',
    role: 'walk_straight',
  },
  {
    id: 's3_77_02_standing',
    source: 's3',
    relPath: 's3/77_02.bvh',
    url: 'https://raw.githubusercontent.com/una-dinosauria/cmu-mocap/master/data/077/77_02.bvh',
    expectedSha256: 'D6EEF8F4AB182BEF1BB5DB0C46CBEC0261B81A63CE1720B8A19777B7E79887A9',
    license: 'CMU-Mocap-Terms',
    role: 'idle',
  },
  {
    id: 's3_07_12_brisk',
    source: 's3',
    relPath: 's3/07_12.bvh',
    url: 'https://raw.githubusercontent.com/una-dinosauria/cmu-mocap/master/data/007/07_12.bvh',
    expectedSha256: '704B63C1ECB291CDE10625D2CD6B90D8F77D14763BA9931233AB2DC02148A578',
    license: 'CMU-Mocap-Terms',
    role: 'walk_style_brisk',
  },
];

function sha256Hex(buf) {
  return createHash('sha256').update(buf).digest('hex').toUpperCase();
}

function parseAllowedSources(argv) {
  const idx = argv.indexOf('--sources');
  if (idx >= 0 && argv[idx + 1]) {
    return new Set(argv[idx + 1].split(',').map((s) => s.trim().toLowerCase()).filter(Boolean));
  }
  return new Set(['s2', 's3']);
}

async function fetchOne(entry) {
  const dest = join(CACHE_ROOT, entry.relPath);
  await mkdir(dirname(dest), { recursive: true });

  let buf = null;
  try {
    const info = await stat(dest);
    if (info.isFile() && info.size > 0) {
      const existing = await readFile(dest);
      const digest = sha256Hex(existing);
      if (!entry.expectedSha256 || digest === entry.expectedSha256) {
        buf = existing;
      }
    }
  } catch {
    // Cache miss; fetch below.
  }

  let status = 'cached';
  if (!buf) {
    const res = await fetch(entry.url, {
      redirect: 'follow',
      headers: { 'User-Agent': 'AetheriaRigFetch/1.0' },
    });
    if (!res.ok) {
      throw new Error(`HTTP ${res.status} fetching ${entry.id} (${entry.url})`);
    }
    const contentLen = Number(res.headers.get('content-length') || '0');
    if (contentLen > MAX_FILE_BYTES) {
      throw new Error(`L5 violation: ${entry.id} reports ${contentLen} bytes > 100 MB limit`);
    }
    const arr = new Uint8Array(await res.arrayBuffer());
    if (arr.byteLength > MAX_FILE_BYTES) {
      throw new Error(`L5 violation: ${entry.id} downloaded ${arr.byteLength} bytes > 100 MB limit`);
    }
    buf = Buffer.from(arr);
    await writeFile(dest, buf);
    status = 'downloaded';
  }

  const sha256 = sha256Hex(buf);
  if (entry.expectedSha256 && sha256 !== entry.expectedSha256) {
    throw new Error(`SHA-256 mismatch for ${entry.id}: expected ${entry.expectedSha256}, got ${sha256}`);
  }
  return {
    id: entry.id,
    source: entry.source,
    relPath: entry.relPath,
    license: entry.license,
    role: entry.role,
    url: entry.url,
    bytes: buf.byteLength,
    sha256,
    status,
  };
}

const TRIMS = [
  { src: 's2/Neutral_FW.bvh', dst: 'trimmed/s2_neutral_fw_477_717.bvh', start: 477, end: 717 },
  { src: 's2/Neutral_ID.bvh', dst: 'trimmed/s2_neutral_id_655_895.bvh', start: 655, end: 895 },
  { src: 's2/Proud_FW.bvh', dst: 'trimmed/s2_proud_fw_617_857.bvh', start: 617, end: 857 },
  { src: 's2/Depressed_FW.bvh', dst: 'trimmed/s2_depressed_fw_4730_4970.bvh', start: 4730, end: 4970 },
  { src: 's3/07_01.bvh', dst: 'trimmed/s3_07_01_walk.bvh', start: 1, end: 316 },
  { src: 's3/77_02.bvh', dst: 'trimmed/s3_77_02_standing.bvh', start: 1, end: 481 },
  { src: 's3/07_12.bvh', dst: 'trimmed/s3_07_12_brisk.bvh', start: 1, end: 263 },
];

async function writeTrimmedBvh(srcPath, dstPath, startFrame, endFrame) {
  const txt = await readFile(srcPath, 'utf8');
  const lines = txt.split(/\r?\n/);
  const header = [];
  const motionRows = [];
  let frameTimeLine = 'Frame Time: 0.0166667';
  let inMotion = false;
  for (const line of lines) {
    const tr = line.trim();
    if (!inMotion) {
      header.push(line);
      if (tr.toUpperCase() === 'MOTION') inMotion = true;
    } else {
      const up = tr.toUpperCase();
      if (up.startsWith('FRAMES:')) continue;
      if (up.startsWith('FRAME TIME:')) {
        frameTimeLine = tr;
        continue;
      }
      if (tr.length > 0) motionRows.push(line);
    }
  }
  const s = Math.min(startFrame, Math.max(0, motionRows.length - 1));
  const e = Math.min(endFrame, Math.max(0, motionRows.length - 1));
  if (e <= s) {
    throw new Error(`Invalid trim range ${s}..=${e} for ${srcPath}`);
  }
  const sliced = motionRows.slice(s, e + 1);
  await mkdir(dirname(dstPath), { recursive: true });
  const out = `${header.join('\n')}\nFrames: ${sliced.length}\n${frameTimeLine}\n${sliced.join('\n')}\n`;
  await writeFile(dstPath, out, 'utf8');
  return sliced.length;
}

async function main() {
  const allowed = parseAllowedSources(process.argv.slice(2));
  const selected = CATALOG.filter((item) => allowed.has(item.source));
  if (selected.length === 0) {
    throw new Error(`No catalog entries matched sources: ${[...allowed].join(',')}`);
  }
  await mkdir(CACHE_ROOT, { recursive: true });
  const records = [];
  let totalBytes = 0;
  for (const item of selected) {
    const rec = await fetchOne(item);
    totalBytes += rec.bytes;
    records.push(rec);
    console.log(`[${rec.status}] ${rec.relPath} | ${rec.bytes} bytes | SHA256=${rec.sha256}`);
  }
  for (const tr of TRIMS) {
    const srcKey = tr.src.split('/')[0];
    if (!allowed.has(srcKey)) continue;
    const nFrames = await writeTrimmedBvh(join(CACHE_ROOT, tr.src), join(CACHE_ROOT, tr.dst), tr.start, tr.end);
    console.log(`[trimmed] ${tr.dst} (${nFrames} frames from ${tr.src}[${tr.start}..=${tr.end}])`);
  }
  const manifestPath = join(CACHE_ROOT, 'manifest.json');
  await writeFile(
    manifestPath,
    JSON.stringify({ fetchedAt: new Date().toISOString(), totalBytes, files: records }, null, 2) + '\n',
    'utf8',
  );
  console.log(`Manifest written: ${manifestPath} (total ${(totalBytes / (1024 * 1024)).toFixed(2)} MiB)`);
}

main().catch((err) => {
  console.error(`fetch-motion-samples failed: ${err.message}`);
  process.exit(1);
});
