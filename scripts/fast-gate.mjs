#!/usr/bin/env node
/**
 * Fast final gate: menjalankan semua pemeriksaan wajib tanpa duplikasi kerja
 * dan menghindari bentrok port/Cargo lock.
 *
 * Fase 1 (paralel): cargo test --workspace ‖ vite build (tanpa tsc --noEmit ganda)
 * Fase 2 (paralel): typecheck (tsc -b) ‖ vitest ‖ (build:engine -> (2x social E2E ‖ visual regression))
 *
 * Jalankan dari tree yang beku (tidak ada edit/commit bersamaan).
 * Gunakan --allow-dirty hanya bila memang disengaja.
 */

import { spawn, spawnSync } from "node:child_process";
import path from "node:path";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const APPS_DIR = path.join(REPO_ROOT, "apps");
const SCRIPTS_DIR = path.join(REPO_ROOT, "scripts");
const VITE_BIN = path.join(REPO_ROOT, "node_modules", "vite", "bin", "vite.js");
const allowDirty = process.argv.includes("--allow-dirty");
const results = [];

function git(args) {
  const r = spawnSync("git", args, { cwd: REPO_ROOT, encoding: "utf8" });
  if (r.status !== 0) throw new Error(`git ${args.join(" ")} gagal: ${r.stderr?.trim() || r.status}`);
  return r.stdout.trim();
}

function run(cmd, args, { cwd = REPO_ROOT, env = {}, label, shell }) {
  return new Promise((resolve) => {
    const started = Date.now();
    const child = spawn(cmd, args, {
      cwd,
      env: { ...process.env, ...env },
      shell: shell ?? process.platform === "win32",
      stdio: ["ignore", "pipe", "pipe"],
      windowsHide: true,
    });
    const pending = { stdout: "", stderr: "" };
    const forward = (chunk, stream) => {
      const text = pending[stream] + chunk.toString("utf8");
      const lines = text.split(/\r?\n/);
      pending[stream] = lines.pop() ?? "";
      for (const line of lines) {
        if (stream === "stdout") console.log(`[${label}] ${line}`);
        else console.error(`[${label}] ${line}`);
      }
    };
    child.stdout?.on("data", (d) => forward(d, "stdout"));
    child.stderr?.on("data", (d) => forward(d, "stderr"));
    child.on("error", (err) => {
      console.error(`[${label}] ${err.message}`);
      resolve({ label, code: 1, ms: Date.now() - started });
    });
    child.on("close", (code, signal) => {
      if (pending.stdout) console.log(`[${label}] ${pending.stdout}`);
      if (pending.stderr) console.error(`[${label}] ${pending.stderr}`);
      resolve({ label, code: code ?? 1, signal, ms: Date.now() - started });
    });
  });
}

function record(result) {
  results.push(result);
  if (result.code !== 0) process.exitCode = 1;
  return result;
}

async function main() {
  const head = git(["rev-parse", "--short", "HEAD"]);
  const dirty = git(["status", "--porcelain"]);
  console.log(`[fast-gate] HEAD=${head} dirty=${dirty ? "ya" : "tidak"}`);
  if (dirty && !allowDirty) {
    console.error("[fast-gate] Tree tidak bersih. Commit/stash dulu, atau pakai --allow-dirty.");
    process.exit(2);
  }

  const started = Date.now();
  const socialScript = path.join(SCRIPTS_DIR, "test-social-scheduler-e2e.mjs");
  const visualScript = path.join(SCRIPTS_DIR, "run-visual-regression.mjs");

  console.log("\n=== Fase 1: cargo workspace ‖ vite build ===");
  await Promise.all([
    run("npm", ["run", "test:unit"], { label: "cargo-workspace" }).then(record),
    run(process.execPath, [VITE_BIN, "build"], {
      cwd: APPS_DIR,
      label: "vite-build",
      shell: false,
    }).then(record),
  ]);

  console.log("\n=== Fase 2: typecheck ‖ vitest ‖ engine+E2E+visual ===");
  async function engineAndRuntimeGates() {
    const built = await run("npm", ["run", "build:engine"], { label: "build-engine" }).then(record);
    if (built.code !== 0) return;

    // Dua social E2E berurutan (port 4196 sama); visual-regression paralel tanpa aetheria-motion ganda.
    async function socialTwice() {
      await run(process.execPath, [socialScript], { label: "social-e2e-1", shell: false }).then(record);
      await run(process.execPath, [socialScript], { label: "social-e2e-2", shell: false }).then(record);
    }

    await Promise.all([
      socialTwice(),
      run(process.execPath, [visualScript], {
        label: "visual-regression",
        shell: false,
        env: { AETHERIA_VISUAL_SKIP_MOTION: "1" },
      }).then(record),
    ]);
  }

  await Promise.all([
    run("npm", ["run", "typecheck"], { label: "typecheck" }).then(record),
    run("npx", ["vitest", "run"], { cwd: APPS_DIR, label: "vitest" }).then(record),
    engineAndRuntimeGates(),
  ]);

  console.log("\n=== Ringkasan ===");
  for (const r of results) {
    console.log(`${r.code === 0 ? "OK  " : "FAIL"} ${r.label.padEnd(20)} ${(r.ms / 1000).toFixed(1)}s`);
  }
  const total = (Date.now() - started) / 1000;
  console.log(`TOTAL ${total.toFixed(1)}s`);
  if (total >= 120) {
    console.warn("[fast-gate] Melebihi target 120 detik — periksa apakah cache Cargo invalidasi.");
  }
  if (process.exitCode) console.error("[fast-gate] GATE GAGAL");
  else console.log("[fast-gate] GATE LULUS");
}

main().catch((err) => {
  console.error("[fast-gate] ERROR:", err);
  process.exit(1);
});
