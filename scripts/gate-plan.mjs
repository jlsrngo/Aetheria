/**
 * Pure diff-to-check planner for `scripts/fast-gate.mjs --changed`.
 * Maps changed workspace paths onto minimal cargo, frontend, runtime, and E2E checks
 * following the Cargo workspace graph without sacrificing soundness.
 */

import path from "node:path";

const FULL_GATE_TRIGGERS = new Set([
  "cargo.toml",
  "cargo.lock",
  "package.json",
  "package-lock.json",
  "scripts/fast-gate.mjs",
  "scripts/gate-plan.mjs",
]);

/**
 * Normalizes a git path to lowercase-safe forward-slash form (preserving original case for execution).
 * @param {string} filePath
 */
export function normalizeRepoPath(filePath) {
  return String(filePath || "")
    .trim()
    .replace(/^"+|"+$/g, "")
    .replace(/\\/g, "/")
    .replace(/^\.\//, "");
}

/**
 * Parses `git status --porcelain` lines into repo-relative file paths.
 * Handles renames (`R  old -> new`) and quoted Windows paths.
 * @param {string} output
 * @returns {string[]}
 */
export function parsePorcelainPaths(output) {
  const paths = [];
  for (const rawLine of String(output || "").split(/\r?\n/)) {
    if (!rawLine || rawLine.length < 4) continue;
    let body = rawLine.slice(3).trim();
    const arrowIdx = body.lastIndexOf(" -> ");
    if (arrowIdx !== -1) {
      body = body.slice(arrowIdx + 4).trim();
    }
    const clean = normalizeRepoPath(body);
    if (clean) paths.push(clean);
  }
  return Array.from(new Set(paths));
}

function isMarkdownOrDocOnly(normLower) {
  return normLower.endsWith(".md") || normLower.startsWith("docs/");
}

/**
 * Computes the minimal gate execution plan for `--changed` mode.
 * @param {string[]} rawChangedFiles
 * @param {{ skipBuild?: boolean, engineBinaryExists?: boolean }} [options]
 */
export function computeChangedPlan(rawChangedFiles, options = {}) {
  const skipBuild = Boolean(options.skipBuild);
  const engineBinaryExists = options.engineBinaryExists ?? true;
  const changedFiles = Array.from(
    new Set((rawChangedFiles || []).map(normalizeRepoPath).filter(Boolean)),
  );

  const plan = {
    full: false,
    reason: "changed-files",
    changedFiles,
    ignoredDocs: [],
    cargoWorkspace: false,
    crates: [],
    checkCrates: [],
    buildEngine: false,
    viteBuild: false,
    typecheck: false,
    vitest: false,
    visualRegression: false,
    skipMotionInVisual: false,
    e2eSpecs: [],
    scriptSyntaxChecks: [],
    nodeTestSpecs: [],
  };

  if (changedFiles.length === 0) {
    plan.reason = "no-changes";
    return plan;
  }

  const crates = new Set();
  const checkCrates = new Set();
  const e2eSpecs = new Set();
  const scriptSyntaxChecks = new Set();
  const nodeTestSpecs = new Set();

  let hasAppsCode = false;
  let hasRustEngineVisualSubpath = false;
  let hasRustEngineGeneric = false;

  for (const file of changedFiles) {
    const lower = file.toLowerCase();

    if (
      FULL_GATE_TRIGGERS.has(lower) ||
      lower.startsWith(".cargo/") ||
      lower === "apps/package.json" ||
      lower === "apps/tsconfig.json"
    ) {
      plan.full = true;
      plan.reason = `shared-config-changed:${file}`;
      plan.cargoWorkspace = true;
      plan.buildEngine = !skipBuild;
      plan.viteBuild = !skipBuild;
      plan.typecheck = true;
      plan.vitest = true;
      plan.visualRegression = !skipBuild;
      plan.skipMotionInVisual = true;
      plan.nodeTestSpecs = ["scripts/gate-plan.test.mjs"];
      return plan;
    }

    if (isMarkdownOrDocOnly(lower)) {
      plan.ignoredDocs.push(file);
      continue;
    }

    if (lower.startsWith("apps/")) {
      hasAppsCode = true;
      continue;
    }

    if (lower.startsWith("core/motion/")) {
      crates.add("motion");
      crates.add("scene-core");
      crates.add("studio-host");
      plan.buildEngine = !skipBuild;
      plan.visualRegression = !skipBuild;
      plan.skipMotionInVisual = true;
      continue;
    }

    if (lower.startsWith("core/render-gpu/")) {
      crates.add("render-gpu");
      checkCrates.add("scene-core");
      checkCrates.add("studio-host");
      continue;
    }

    if (lower.startsWith("core/scene-core/")) {
      crates.add("scene-core");
      checkCrates.add("studio-host");
      plan.buildEngine = !skipBuild;
      hasRustEngineVisualSubpath = true;
      hasRustEngineGeneric = true;
      continue;
    }

    if (lower.startsWith("core/llm-runtime/")) {
      crates.add("llm-runtime");
      checkCrates.add("studio-host");
      plan.buildEngine = !skipBuild;
      hasRustEngineGeneric = true;
      continue;
    }

    if (lower.startsWith("core/studio-host/")) {
      crates.add("studio-host");
      checkCrates.add("aetheria-desktop");
      plan.buildEngine = !skipBuild;

      if (/(?:^|\/)(?:studio|lib\.rs)/.test(lower)) {
        hasRustEngineVisualSubpath = true;
      }
      hasRustEngineGeneric = true;
      continue;
    }

    if (lower.startsWith("src-tauri/")) {
      crates.add("aetheria-desktop");
      continue;
    }

    if (lower.startsWith("benchmarks/")) {
      plan.visualRegression = true;
      if (!engineBinaryExists && !skipBuild) {
        plan.buildEngine = true;
      }
      continue;
    }

    if (lower.startsWith("e2e/")) {
      if (lower.endsWith(".spec.ts") || lower.endsWith(".spec.js")) {
        e2eSpecs.add(file);
      } else if (/\.(?:mjs|cjs|js)$/.test(lower)) {
        scriptSyntaxChecks.add(file);
      }
      if (!engineBinaryExists && !skipBuild) {
        plan.buildEngine = true;
      }
      continue;
    }

    if (lower.startsWith("scripts/")) {
      if (lower === "scripts/run-visual-regression.mjs") {
        plan.visualRegression = true;
        if (!engineBinaryExists && !skipBuild) plan.buildEngine = true;
      } else if (lower.endsWith(".test.mjs")) {
        nodeTestSpecs.add(file);
      } else if (/\.(?:mjs|cjs|js)$/.test(lower)) {
        scriptSyntaxChecks.add(file);
      }
    }
  }

  if (hasAppsCode) {
    plan.typecheck = true;
    plan.vitest = true;
    plan.viteBuild = !skipBuild;
  }

  if (hasRustEngineGeneric && !skipBuild) {
    plan.visualRegression = hasRustEngineVisualSubpath;
  }

  for (const c of crates) {
    checkCrates.delete(c);
  }

  plan.crates = Array.from(crates);
  plan.checkCrates = Array.from(checkCrates);
  plan.e2eSpecs = Array.from(e2eSpecs);
  plan.scriptSyntaxChecks = Array.from(scriptSyntaxChecks);
  plan.nodeTestSpecs = Array.from(nodeTestSpecs);

  const hasRunnableWork =
    plan.cargoWorkspace ||
    plan.crates.length > 0 ||
    plan.checkCrates.length > 0 ||
    plan.buildEngine ||
    plan.viteBuild ||
    plan.typecheck ||
    plan.vitest ||
    plan.visualRegression ||
    plan.e2eSpecs.length > 0 ||
    plan.scriptSyntaxChecks.length > 0 ||
    plan.nodeTestSpecs.length > 0;

  if (!hasRunnableWork && plan.ignoredDocs.length > 0) {
    plan.reason = "docs-only";
  }

  return plan;
}

/**
 * Formats a human-readable summary of the planned steps.
 * @param {ReturnType<typeof computeChangedPlan>} plan
 */
export function describePlanSteps(plan) {
  const steps = [];
  if (plan.cargoWorkspace) steps.push("cargo-workspace");
  else if (plan.crates.length > 0) steps.push(`cargo-test(${plan.crates.join(",")})`);
  if (plan.checkCrates.length > 0) steps.push(`cargo-check(${plan.checkCrates.join(",")})`);
  if (plan.typecheck) steps.push("typecheck");
  if (plan.vitest) steps.push("vitest");
  if (plan.viteBuild) steps.push("vite-build");
  if (plan.buildEngine) steps.push("build-engine");
  if (plan.visualRegression) steps.push("visual-regression");
  if (plan.e2eSpecs.length > 0) steps.push(`playwright(${plan.e2eSpecs.map((s) => path.basename(s)).join(",")})`);
  if (plan.nodeTestSpecs.length > 0) steps.push(`node-test(${plan.nodeTestSpecs.map((s) => path.basename(s)).join(",")})`);
  if (plan.scriptSyntaxChecks.length > 0) steps.push(`node-check(${plan.scriptSyntaxChecks.length})`);
  return steps;
}
