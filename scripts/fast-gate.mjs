#!/usr/bin/env node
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
    throw new Error(`git ${gitArgs.join(" ")} failed: ${r.stderr?.trim() || r.status}`);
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
    scriptSyntaxChecks: [],
    nodeTestSpecs: ["scripts/gate-plan.test.mjs"],
    pythonTestDirs: ["core/audio"],
  };
}

async function runPlan(plan) {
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
    for (const pyDir of plan.pythonTestDirs || []) {
      const pyBin = process.env.AETHERIA_PYTHON || "python";
      fase1.push(
        run(pyBin, ["-m", "unittest", "discover", "-s", pyDir, "-p", "test_*.py", "-v"], {
          label: `py-test-${path.basename(pyDir)}`,
        }).then(record),
      );
    }
    await Promise.all(fase1);
  }

  const hasFase2 =
    (!needsRustUnit && (plan.nodeTestSpecs.length > 0 || (plan.pythonTestDirs?.length ?? 0) > 0)) ||
    plan.scriptSyntaxChecks.length > 0 ||
    (rustUnitOk && plan.buildEngine);

  if (hasFase2) {
    console.log("\n=== Fase 2: Scripts & Engine Binary ===");
    const fase2 = [];

    if (!needsRustUnit) {
      for (const testRel of plan.nodeTestSpecs) {
        fase2.push(
          run(process.execPath, ["--test", testRel], {
            label: `node-test-${path.basename(testRel)}`,
          }).then(record),
        );
      }
      for (const pyDir of plan.pythonTestDirs || []) {
        const pyBin = process.env.AETHERIA_PYTHON || "python";
        fase2.push(
          run(pyBin, ["-m", "unittest", "discover", "-s", pyDir, "-p", "test_*.py", "-v"], {
            label: `py-test-${path.basename(pyDir)}`,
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

    if (rustUnitOk && plan.buildEngine) {
      fase2.push(
        run("cargo", ["build", "-p", "studio-host", "--bin", "aetheria-engine"], {
          label: "build-engine",
        }).then(record),
      );
    }

    await Promise.all(fase2);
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
      console.log("[fast-gate] Catatan: --no-build aktif (binary linking dilewati).");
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
  if (process.exitCode) console.error("[fast-gate] GATE GAGAL");
  else console.log("[fast-gate] GATE LULUS");
}

main().catch((err) => {
  console.error("[fast-gate] ERROR:", err);
  process.exit(1);
});
