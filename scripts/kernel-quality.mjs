#!/usr/bin/env node
// Wrapper for `core/forma-core/examples/kernel_quality.rs` (Prompt 31 D9).
import { spawnSync } from 'node:child_process';

const args = process.argv.slice(2);
const res = spawnSync(
  'cargo',
  ['run', '-p', 'forma-core', '--example', 'kernel_quality', '--', ...args],
  { stdio: 'inherit', shell: true }
);
process.exit(res.status ?? 1);
