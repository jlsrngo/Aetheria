#!/usr/bin/env node
/**
 * Fase 5 — Automated Visual Quality Regression Runner (8 Standard Benchmark Scenes).
 */

import { spawnSync } from "node:child_process";

function run(cmd, args) {
  const r = spawnSync(cmd, args, { stdio: "inherit", shell: process.platform === "win32" });
  if (r.status !== 0) {
    process.exit(r.status ?? 1);
  }
}

if (process.env.AETHERIA_VISUAL_SKIP_MOTION === "1") {
  console.log("[visual-regression] 1/2 Skipping aetheria-motion (already covered by cargo test --workspace)...");
} else {
  console.log("[visual-regression] 1/2 Running aetheria-motion core determinism & cross-domain tests...");
  run("cargo", ["test", "-p", "aetheria-motion"]);
}

console.log("[visual-regression] 2/2 Running m6_visual_regression 8 standard benchmarks (GPU + kinematics)...");
run("cargo", ["test", "-p", "aetheria-rig", "--test", "m6_visual_regression", "--", "--nocapture"]);

console.log(JSON.stringify({ ok: true, suite: "m6_visual_regression", benchmarks: 8 }));
