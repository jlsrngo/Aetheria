#!/usr/bin/env node
// Wrapper for `core/geometry/examples/kernel_quality.rs`.
import { spawnSync } from 'node:child_process';

const args = process.argv.slice(2);
const res = spawnSync(
  'cargo',
  ['run', '-p', 'geometry', '--example', 'kernel_quality', '--', ...args],
  { stdio: 'inherit', shell: true }
);
process.exit(res.status ?? 1);
