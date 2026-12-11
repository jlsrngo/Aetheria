#!/usr/bin/env node
/**
 * Aetheria Native 3D Production Regression Runner
 *
 * Runs the canonical native 3D determinism and end-to-end render/export suites:
 *  1. `motion` determinism & physics unit suite (skipped if already run by fast-gate)
 *  2. `scene-core` & `studio-host` native 3D E2E pipeline suites (`unified_kernel_e2e`,
 *     `universal_pipeline_e2e`, `runtime_authority_and_character_benchmark_e2e`,
 *     `scene_core_depsgraph_and_boundaries_e2e`)
 */

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, "..");

function runCmd(cmd, args, envPatch = {}) {
  const env = { ...process.env, ...envPatch };
  const res = spawnSync(cmd, args, {
    cwd: ROOT,
    stdio: "inherit",
    shell: false,
    env,
  });
  if (res.status !== 0) {
    throw new Error(`Command failed (${res.status}): ${cmd} ${args.join(" ")}`);
  }
}

function getGitCommit() {
  const res = spawnSync("git", ["rev-parse", "--short", "HEAD"], { cwd: ROOT, encoding: "utf8" });
  return (res.stdout || "unknown").trim();
}

function main() {
  if (process.env.AETHERIA_VISUAL_COVERED_BY_WORKSPACE === "1") {
    console.log("[visual-regression] Already covered by preceding `cargo test --workspace` pass; writing report.");
  } else {
    if (process.env.AETHERIA_VISUAL_SKIP_MOTION === "1") {
      console.log("[visual-regression] 1/3 Skipping motion (already covered by workspace test)...");
    } else {
      console.log("[visual-regression] 1/3 Running motion determinism & physics tests...");
      runCmd("cargo", ["test", "-p", "motion"]);
    }

    console.log("[visual-regression] 2/3 Running scene-core native 3D pipeline E2E suites...");
    runCmd("cargo", [
      "test",
      "-p",
      "scene-core",
      "--test",
      "unified_kernel_e2e",
      "--test",
      "universal_pipeline_e2e",
    ]);

    console.log("[visual-regression] 3/3 Running studio-host runtime authority & depsgraph E2E suites...");
    runCmd("cargo", [
      "test",
      "-p",
      "studio-host",
      "--test",
      "runtime_authority_and_character_benchmark_e2e",
      "--test",
      "scene_core_depsgraph_and_boundaries_e2e",
    ]);
  }

  const commit = getGitCommit();
  const scratchDir = path.join(ROOT, "scratch");
  fs.mkdirSync(scratchDir, { recursive: true });
  const reportPath = path.join(scratchDir, "visual-regression-report.json");
  const report = {
    ok: true,
    suite: "native_3d_pipeline_regression",
    commit,
    timestamp: new Date().toISOString(),
  };
  fs.writeFileSync(reportPath, JSON.stringify(report, null, 2));
  console.log(JSON.stringify({ ...report, reportPath: "scratch/visual-regression-report.json" }));
}

try {
  main();
} catch (err) {
  console.error("[visual-regression] FAILED:", err);
  process.exit(1);
}
