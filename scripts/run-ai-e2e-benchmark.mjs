#!/usr/bin/env node
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const root = process.cwd();
const scenariosDir = path.join(root, 'benchmarks', 'ai-e2e', 'scenarios');
const reportsDir = path.join(root, 'benchmarks', 'ai-e2e', 'reports');

const scenarios = fs.existsSync(scenariosDir)
  ? fs.readdirSync(scenariosDir).filter((f) => f.endsWith('.json')).sort()
  : [];

console.log(`[ai-e2e] Discovered ${scenarios.length} scenario files in ${scenariosDir}`);

const res = spawnSync(
  'cargo',
  ['test', '-p', 'aetheria-engine', '--lib', 'ai_benchmark', '--', '--nocapture'],
  { cwd: root, stdio: 'inherit', shell: process.platform === 'win32' }
);

fs.mkdirSync(reportsDir, { recursive: true });
const summaryPath = path.join(reportsDir, 'latest-run.json');
fs.writeFileSync(
  summaryPath,
  JSON.stringify(
    {
      schema: 'aetheria.ai-benchmark-runner/v1',
      timestamp: new Date().toISOString(),
      scenarioCount: scenarios.length,
      scenarios,
      exitCode: res.status ?? 1,
    },
    null,
    2
  )
);

process.exit(res.status ?? 1);
