#!/usr/bin/env node
/**
 * Gate cepat & selektif (diff-aware via `--changed`).
 *
 * Mode default (`npm run test:fast`):
 *   Fase 1 (paralel): cargo test --workspace ‖ vite build
 *   Fase 2 (paralel): typecheck (tsc -b) ‖ vitest ‖ (build:engine -> (2x social E2E ‖ visual regression))
 *
 * Mode selektif (`npm run test:changed` / `--changed`):
 *   Membaca file berubah via `git status --porcelain` (atau `--base <ref>` / `origin/main..HEAD` / `HEAD`)
 *   lalu hanya menjalankan crate, cek JS/TS, build, dan E2E yang terdampak.
 *
 * Opsi:
 *   --changed        Jalankan hanya komponen yang terdampak diff git
 *   --base <ref>     Bandingkan diff terhadap ref git tertentu (mis. HEAD~1 atau origin/main)
 *   --no-build       (mode --changed) Lewati vite build & build binary engine untuk iterasi cepat
 *   --dry-run        Cetak rencana eksekusi tanpa menjalankan perintah
 *   --allow-dirty    Izinkan mode penuh pada working tree yang belum bersih
 */

import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import {
  computeChangedPlan,
  describePlanSteps,
  normalizeRepoPath,
  parsePorcelainPaths,
} from "./gate-plan.mjs";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const APPS_DIR = path.join(REPO_ROOT, "apps");
const SCRIPTS_DIR = path.join(REPO_ROOT, "scripts");
const VITE_BIN = path.join(REPO_ROOT, "node_modules", "vite", "bin", "vite.js");
const VITEST_BIN = path.join(REPO_ROOT, "node_modules", "vitest", "vitest.mjs");
const TSC_BIN = path.join(REPO_ROOT, "node_modules", "typescript", "bin", "tsc");
const PW_BIN = path.join(REPO_ROOT, "node_modules", "@playwright", "test", "cli.js");
const ENGINE_EXE = path.join(
  REPO_ROOT,
  "target",
  "debug",
  process.platform === "win32" ? "aetheria-engine.exe" : "aetheria-engine",
);

const args = process.argv.slice(2);
const changedMode = args.includes("--changed");
const allowDirty = args.includes("--allow-dirty");
const skipBuild = args.includes("--no-build") || args.includes("--quick");
const dryRun = args.includes("--dry-run");
const withSocial = args.includes("--with-social") || process.env.AETHERIA_SOCIAL_E2E === "1";
const baseArg = (() => {
  const eq = args.find((a) => a.startsWith("--base="));
  if (eq) return eq.slice("--base=".length);
  const idx = args.indexOf("--base");
  return idx !== -1 && args[idx + 1] ? args[idx + 1] : null;
})();

const results = [];

function git(gitArgs, { allowFail = false } = {}) {
  const r = spawnSync("git", gitArgs, { cwd: REPO_ROOT, encoding: "utf8" });
  if (r.status !== 0) {
    if (allowFail) return null;
    throw new Error(`git ${gitArgs.join(" ")} gagal: ${r.stderr?.trim() || r.status}`);
  }
  return r.stdout.trimEnd();
}

function run(cmd, cmdArgs, { cwd = REPO_ROOT, env = {}, label, shell = false }) {
  return new Promise((resolve) => {
    const started = Date.now();
    const child = spawn(cmd, cmdArgs, {
      cwd,
      env: { ...process.env, ...env },
      shell,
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

function splitLines(out) {
  return String(out || "")
    .split(/\r?\n/)
    .map(normalizeRepoPath)
    .filter(Boolean);
}

/**
 * Resolves changed repository paths cleanly from explicit `--base`, working tree,
 * `origin/main...HEAD`, or `HEAD`.
 */
function resolveChangedFiles(dirtyPorcelain) {
  const workingTreeFiles = parsePorcelainPaths(dirtyPorcelain);

  if (baseArg) {
    const committedDiff = splitLines(git(["diff", "--name-only", baseArg]));
    const combined = Array.from(new Set([...committedDiff, ...workingTreeFiles]));
    return { source: workingTreeFiles.length ? `${baseArg} + working-tree` : baseArg, files: combined };
  }

  if (workingTreeFiles.length > 0) {
    return { source: "working-tree", files: workingTreeFiles };
  }

  const aheadCountRaw = git(["rev-list", "--count", "origin/main..HEAD"], { allowFail: true });
  const aheadCount = Number.parseInt(aheadCountRaw || "0", 10);
  if (aheadCount > 0) {
    const diffFiles = splitLines(git(["diff", "--name-only", "origin/main...HEAD"]));
    return { source: `origin/main..HEAD (${aheadCount} commit)`, files: diffFiles };
  }

  const headFiles = splitLines(git(["diff-tree", "--no-commit-id", "--name-only", "-r", "HEAD"], { allowFail: true }));
  return { source: "HEAD", files: headFiles };
}

function buildFullPlan() {
  return {
    full: true,
    reason: "full-gate",
    changedFiles: [],
    ignoredDocs: [],
    cargoWorkspace: true,
    crates: [],
    checkCrates: [],
    buildEngine: true,
    viteBuild: true,
    typecheck: true,
    vitest: true,
    socialE2e: withSocial,
    visualRegression: true,
    skipMotionInVisual: true,
    e2eSpecs: [],
    scriptSyntaxChecks: [],
    nodeTestSpecs: ["scripts/gate-plan.test.mjs"],
  };
}

async function runPlan(plan) {
  const socialScript = path.join(SCRIPTS_DIR, "test-social-scheduler-e2e.mjs");
  const visualScript = path.join(SCRIPTS_DIR, "run-visual-regression.mjs");

  const runRustUnitLane = async () => {
    if (plan.cargoWorkspace) {
      const res = await run("cargo", ["test", "--workspace"], { label: "cargo-workspace" }).then(record);
      if (res.code !== 0) return false;
    } else {
      if (plan.crates.length > 0) {
        const cargoArgs = ["test"];
        for (const crateName of plan.crates) {
          cargoArgs.push("-p", crateName);
        }
        const res = await run("cargo", cargoArgs, {
          label: `cargo-test-${plan.crates.join("+")}`,
        }).then(record);
        if (res.code !== 0) return false;
      }
      if (plan.checkCrates.length > 0) {
        const checkArgs = ["check", "--tests"];
        for (const crateName of plan.checkCrates) {
          checkArgs.push("-p", crateName);
        }
        const res = await run("cargo", checkArgs, {
          label: `cargo-check-${plan.checkCrates.join("+")}`,
        }).then(record);
        if (res.code !== 0) return false;
      }
    }
    return true;
  };

  const needsRustUnit = plan.cargoWorkspace || plan.crates.length > 0 || plan.checkCrates.length > 0;
  let rustUnitOk = true;

  // Fase 1: Rust test/check berjalan tanpa berebut CPU dengan Vite bundle (mencegah timeout budget tes seperti decal_paint)
  if (needsRustUnit) {
    console.log("\n=== Fase 1: Rust test/check ===");
    const fase1 = [
      runRustUnitLane().then((ok) => {
        rustUnitOk = ok;
      }),
    ];
    for (const testRel of plan.nodeTestSpecs) {
      fase1.push(
        run(process.execPath, ["--test", testRel], {
          label: `node-test-${path.basename(testRel)}`,
        }).then(record),
      );
    }
    await Promise.all(fase1);
  }

  // Fase 2: Vite build || Typecheck || Vitest || Script checks || (build:engine -> Social E2E || Visual Regression)
  const hasFase2 =
    plan.viteBuild ||
    plan.typecheck ||
    plan.vitest ||
    (!needsRustUnit && plan.nodeTestSpecs.length > 0) ||
    plan.scriptSyntaxChecks.length > 0 ||
    (rustUnitOk && (plan.buildEngine || plan.socialE2e || plan.visualRegression));

  if (hasFase2) {
    console.log("\n=== Fase 2: Frontend & Runtime E2E ===");
    const fase2 = [];

    if (plan.viteBuild) {
      fase2.push(
        run(process.execPath, [VITE_BIN, "build"], {
          cwd: APPS_DIR,
          label: "vite-build",
        }).then(record),
      );
    }
    if (plan.typecheck) {
      fase2.push(
        run(process.execPath, [TSC_BIN, "-b", "apps/tsconfig.json"], {
          label: "typecheck",
        }).then(record),
      );
    }
    if (plan.vitest) {
      fase2.push(
        run(process.execPath, [VITEST_BIN, "run"], {
          cwd: APPS_DIR,
          label: "vitest",
        }).then(record),
      );
    }
    if (!needsRustUnit) {
      for (const testRel of plan.nodeTestSpecs) {
        fase2.push(
          run(process.execPath, ["--test", testRel], {
            label: `node-test-${path.basename(testRel)}`,
          }).then(record),
        );
      }
    }
    for (const scriptRel of plan.scriptSyntaxChecks) {
      fase2.push(
        run(process.execPath, ["--check", scriptRel], {
          label: `node-check-${path.basename(scriptRel)}`,
        }).then(record),
      );
    }

    if (rustUnitOk && (plan.buildEngine || plan.socialE2e || plan.visualRegression)) {
      fase2.push(
        (async () => {
          const runSocialE2e = plan.socialE2e && withSocial;
          if (plan.socialE2e && !withSocial) {
            console.log(
              "[fast-gate] Melewati social-e2e (fitur `social` nonaktif pada build default; gunakan --with-social untuk menguji rute sosial).",
            );
          }
          if (plan.buildEngine) {
            const buildArgs = ["build", "-p", "aetheria-engine", "--bin", "aetheria-engine"];
            if (runSocialE2e) buildArgs.push("--features", "social");
            const built = await run("cargo", buildArgs, { label: "build-engine" }).then(record);
            if (built.code !== 0) return;
          }

          const runtimeTasks = [];
          if (runSocialE2e) {
            runtimeTasks.push(
              (async () => {
                await run(process.execPath, [socialScript], { label: "social-e2e-1" }).then(record);
                await run(process.execPath, [socialScript], { label: "social-e2e-2" }).then(record);
              })(),
            );
          }
          if (plan.visualRegression) {
            runtimeTasks.push(
              run(process.execPath, [visualScript], {
                label: "visual-regression",
                env: { AETHERIA_VISUAL_SKIP_MOTION: plan.skipMotionInVisual ? "1" : "0" },
              }).then(record),
            );
          }
          await Promise.all(runtimeTasks);
        })(),
      );
    }

    await Promise.all(fase2);
  }

  // Fase 3: Playwright untuk spec e2e/ yang berubah
  if (plan.e2eSpecs.length > 0 && !process.exitCode) {
    console.log("\n=== Fase 3: Playwright E2E terseleksi ===");
    await run(process.execPath, [PW_BIN, "test", ...plan.e2eSpecs, "--workers=1"], {
      label: "playwright",
    }).then(record);
  }
}

async function main() {
  const head = git(["rev-parse", "--short", "HEAD"]);
  const dirtyPorcelain = git(["status", "--porcelain"]);
  console.log(
    `[fast-gate] HEAD=${head} dirty=${dirtyPorcelain ? "ya" : "tidak"} mode=${changedMode ? "changed" : "full"}`,
  );

  if (!changedMode && dirtyPorcelain && !allowDirty) {
    console.error("[fast-gate] Tree tidak bersih. Commit/stash dulu, atau pakai --allow-dirty (atau `npm run test:changed`).");
    process.exit(2);
  }

  let plan;
  if (changedMode) {
    const resolved = resolveChangedFiles(dirtyPorcelain);
    const engineBinaryExists = fs.existsSync(ENGINE_EXE);
    plan = computeChangedPlan(resolved.files, { skipBuild, engineBinaryExists });
    const steps = describePlanSteps(plan);
    console.log(`[fast-gate] diffSource=${resolved.source} changedFiles=${resolved.files.length} reason=${plan.reason}`);
    if (resolved.files.length > 0 && resolved.files.length <= 25) {
      console.log(`[fast-gate] files: ${resolved.files.join(", ")}`);
    }
    console.log(`[fast-gate] steps: ${steps.length ? steps.join(" | ") : "(tidak ada build/test yang diperlukan)"}`);
    if (skipBuild) {
      console.log("[fast-gate] Catatan: --no-build aktif (vite build & binary linking dilewati).");
    }
    if (plan.typecheck && plan.e2eSpecs.length === 0 && !plan.full) {
      console.log("[fast-gate] Tip: perubahan apps/ tanpa spec e2e/ — jalankan spec Playwright relevan secara terarah bila mengubah UI.");
    }
    if (dryRun) return;
    if (steps.length === 0) {
      console.log("[fast-gate] GATE LULUS (0 langkah perlu dijalankan)");
      return;
    }
  } else {
    plan = buildFullPlan();
    if (dryRun) {
      console.log(`[fast-gate] steps: ${describePlanSteps(plan).join(" | ")}`);
      return;
    }
  }

  const started = Date.now();
  await runPlan(plan);

  console.log("\n=== Ringkasan ===");
  for (const r of results) {
    console.log(`${r.code === 0 ? "OK  " : "FAIL"} ${r.label.padEnd(28)} ${(r.ms / 1000).toFixed(1)}s`);
  }
  const total = (Date.now() - started) / 1000;
  console.log(`TOTAL ${total.toFixed(1)}s`);
  if (!changedMode && total >= 120) {
    console.warn("[fast-gate] Melebihi target 120 detik — periksa apakah cache Cargo invalidasi.");
  }
  if (process.exitCode) console.error("[fast-gate] GATE GAGAL");
  else console.log("[fast-gate] GATE LULUS");
}

main().catch((err) => {
  console.error("[fast-gate] ERROR:", err);
  process.exit(1);
});
