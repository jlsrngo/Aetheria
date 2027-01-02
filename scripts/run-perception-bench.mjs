import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const repoRoot = path.resolve(__dirname, '..');
const manifestPath = path.join(repoRoot, 'benchmarks', 'perception', 'manifest.json');

if (!fs.existsSync(manifestPath)) {
  console.error(`[FAIL] Missing perception benchmark manifest: ${manifestPath}`);
  process.exit(1);
}

const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
const engineCases = Array.isArray(manifest.engine_rendered_cases) ? manifest.engine_rendered_cases : [];
const realCases = Array.isArray(manifest.real_photo_cases) ? manifest.real_photo_cases : [];
const totalCases = engineCases.length + realCases.length;

console.log(`[perception-bench] engine_rendered_cases=${engineCases.length}, real_photo_cases=${realCases.length} (${manifest.real_photo_status || 'unspecified'})`);

if (totalCases === 0) {
  console.error('[FAIL] Total benchmark cases is 0; refusing to pass empty benchmark.');
  process.exit(1);
}

const env = { ...process.env };
if (process.platform === 'linux' && !env.VK_ICD_FILENAMES) {
  const lvp = '/usr/share/vulkan/icd.d/lvp_icd.json';
  if (fs.existsSync(lvp)) {
    env.VK_ICD_FILENAMES = lvp;
  }
}

const generateFlag = process.argv.includes('--generate');
const testName = generateFlag
  ? 'generate_perception_benchmark_dataset'
  : 'run_perception_benchmark_and_critic_loop';

const res = spawnSync(
  'cargo',
  [
    'test',
    '-p',
    'llm-runtime',
    '--test',
    'perception_benchmark_e2e',
    testName,
    '--',
    '--ignored',
    '--nocapture',
  ],
  {
    cwd: repoRoot,
    env,
    stdio: 'inherit',
  },
);

process.exit(res.status ?? 1);
