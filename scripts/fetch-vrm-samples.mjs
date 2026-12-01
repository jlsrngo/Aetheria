#!/usr/bin/env node
/**
 * Reproducible VRM 1.0 sample model fetcher with SHA-256 verification (Prompt 20 §2).
 *
 * Downloads the 2 primary-license-verified VRM Public License 1.0 sample models into
 * `scratch/vrm_test/` (gitignored) and verifies exact SHA-256 digests recorded in
 * `docs/legal/LISENSI-MODEL-KARAKTER.md`.
 *
 * Usage:
 *   node scripts/fetch-vrm-samples.mjs          # download if missing & verify SHA-256
 *   node scripts/fetch-vrm-samples.mjs --verify # verify existing files only (offline)
 */

import { createHash } from 'node:crypto';
import { createWriteStream, existsSync, mkdirSync, readFileSync, unlinkSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { pipeline } from 'node:stream/promises';
import { fileURLToPath } from 'node:url';

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const OUT_DIR = resolve(REPO_ROOT, 'scratch', 'vrm_test');

const SAMPLES = [
  {
    name: 'Seed-san.vrm',
    url: 'https://raw.githubusercontent.com/vrm-c/vrm-specification/master/samples/Seed-san/vrm/Seed-san.vrm',
    sha256: '624d0d554bc205bbdc33e22a68a2c3c20edebb3e573011ead8878a65e5329b23',
    license: 'VRM Public License 1.0 (VirtualCast, Inc. — credit required)',
  },
  {
    name: 'VRM1_Constraint_Twist_Sample.vrm',
    url: 'https://raw.githubusercontent.com/vrm-c/vrm-specification/master/samples/VRM1_Constraint_Twist_Sample/vrm/VRM1_Constraint_Twist_Sample.vrm',
    sha256: '12c2b97e95e700783a6a550dc0eee2d7880aeedccef9ae67bc4c5a2f0f2631a2',
    license: 'VRM Public License 1.0 (pixiv Inc.)',
  },
];

function sha256File(filePath) {
  const hash = createHash('sha256');
  hash.update(readFileSync(filePath));
  return hash.digest('hex');
}

async function main() {
  const verifyOnly = process.argv.includes('--verify');
  mkdirSync(OUT_DIR, { recursive: true });

  for (const sample of SAMPLES) {
    const dest = resolve(OUT_DIR, sample.name);
    if (!existsSync(dest)) {
      if (verifyOnly) {
        console.error(`[FAIL] Missing ${dest}`);
        process.exit(1);
      }
      console.log(`[FETCH] ${sample.name} <- ${sample.url}`);
      const res = await fetch(sample.url);
      if (!res.ok || !res.body) {
        console.error(`[FAIL] HTTP ${res.status} fetching ${sample.url}`);
        process.exit(1);
      }
      const tmp = `${dest}.download`;
      await pipeline(res.body, createWriteStream(tmp));
      const got = sha256File(tmp);
      if (got !== sample.sha256) {
        unlinkSync(tmp);
        console.error(`[FAIL] SHA-256 mismatch for ${sample.name}: got ${got}, expected ${sample.sha256}`);
        process.exit(1);
      }
      const { renameSync } = await import('node:fs');
      renameSync(tmp, dest);
    }

    const actual = sha256File(dest);
    if (actual !== sample.sha256) {
      console.error(`[FAIL] SHA-256 mismatch for ${sample.name}: got ${actual}, expected ${sample.sha256}`);
      process.exit(1);
    }
    console.log(`[OK] ${sample.name} sha256=${actual} (${sample.license})`);
  }
}

main().catch((err) => {
  console.error('[FAIL]', err);
  process.exit(1);
});
