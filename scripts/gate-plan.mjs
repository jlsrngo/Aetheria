import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const FULL_GATE_TRIGGERS = new Set([
  "cargo.toml",
  "cargo.lock",
  "package.json",
  "package-lock.json",
  "requirements-ci.txt",
  ".github/workflows/ci.yml",
  "scripts/fast-gate.mjs",
  "scripts/gate-plan.mjs",
]);

const NON_CODE_META_FILES = new Set([
  ".mergify.yml",
  ".editorconfig",
  ".gitattributes",
  "license",
]);

const GP_PARITY_PATTERN =
  /benchmarks\/gp_parity|ensure-blender-bin|grease_pencil|gp_blender_parity|generate_blender_gp/i;
const GEOMETRY_BLENDER_PATTERN =
  /^core\/geometry\/|^core\/conditioning\/|blender_golden|generate-blender-golden\.py|ensure-blender-bin/i;
const AUDIO_BLENDER_PATTERN =
  /^core\/scene-core\/src\/sequencer\/|^core\/scene-core\/src\/unified_scene\/|^core\/scene-core\/tests\/audio_blender_parity|^core\/audio\/|^core\/motion\/|e2e\/oracle\/audio\/|ensure-blender-bin/i;
const PHYSICS_BLENDER_PATTERN =
  /^core\/motion\/|blender_physics_parity|generate-blender-physics-golden\.py|e2e\/oracle\/physics\/|ensure-blender-bin/i;
const RIGGING_BLENDER_PATTERN =
  /^core\/rigging\/|blender_rigging_parity|generate-blender-rigging-golden\.py|e2e\/oracle\/rigging\/|ensure-blender-bin/i;
const RENDERING_BLENDER_PATTERN =
  /^core\/render-cpu\/|blender_rendering_parity|generate-blender-rendering-golden\.py|e2e\/oracle\/rendering\/|ensure-blender-bin/i;
const SHADING_BLENDER_PATTERN =
  /^core\/material\/|blender_shading_golden|generate-blender-shading-golden\.py|e2e\/oracle\/shading\/|ensure-blender-bin/i;
const PYTHON_CRATES = new Set(["conditioning", "scene-core", "llm-runtime", "studio-host"]);
const FFMPEG_CRATES = new Set(["scene-core", "llm-runtime", "studio-host"]);
const ENGINE_CORE_CRATES = [
  "conditioning",
  "material",
  "rigging",
  "motion",
  "render-cpu",
  "render-gpu",
];
const ENGINE_CORE_CRATE_SET = new Set(ENGINE_CORE_CRATES);

export function normalizeRepoPath(filePath) {
  return String(filePath || "")
    .trim()
    .replace(/^"+|"+$/g, "")
    .replace(/\\/g, "/")
    .replace(/^\.\//, "");
}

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
  return (
    normLower.endsWith(".md") ||
    normLower.startsWith("docs/") ||
    NON_CODE_META_FILES.has(normLower)
  );
}

function makeFullPlan(changedFiles, reason, skipBuild) {
  return {
    full: true,
    reason,
    changedFiles,
    ignoredDocs: [],
    cargoWorkspace: true,
    crates: [],
    checkCrates: [],
    buildEngine: !skipBuild,
    scriptSyntaxChecks: [],
    nodeTestSpecs: ["scripts/gate-plan.test.mjs"],
    pythonTestDirs: ["core/audio"],
  };
}

function mapGrammarPath(lower, crates, checkCrates) {
  if (lower === "grammar/forma_pipe.gbnf") {
    crates.add("geometry");
    for (const c of ["material", "rigging", "motion", "scene-core", "llm-runtime", "studio-host"]) {
      checkCrates.add(c);
    }
    return;
  }
  if (lower === "grammar/aetheria_material.gbnf") {
    crates.add("material");
    for (const c of ["scene-core", "llm-runtime", "studio-host"]) checkCrates.add(c);
    return;
  }
  if (lower === "grammar/aetheria_motion.gbnf") {
    crates.add("motion");
    for (const c of ["scene-core", "llm-runtime", "studio-host"]) checkCrates.add(c);
    return;
  }
  if (lower === "grammar/aetheria_rig.gbnf") {
    crates.add("rigging");
    for (const c of ["motion", "scene-core", "llm-runtime", "studio-host"]) checkCrates.add(c);
    return;
  }
  if (lower === "grammar/aetheria_grease_pencil.gbnf") {
    crates.add("llm-runtime");
    checkCrates.add("studio-host");
    return;
  }
  crates.add("llm-runtime");
  crates.add("scene-core");
  checkCrates.add("studio-host");
}

export function computeChangedPlan(rawChangedFiles, options = {}) {
  const skipBuild = Boolean(options.skipBuild);
  const engineBinaryExists = options.engineBinaryExists ?? true;
  const forceFull = Boolean(options.forceFull);
  const changedFiles = Array.from(
    new Set((rawChangedFiles || []).map(normalizeRepoPath).filter(Boolean)),
  );

  if (forceFull) {
    return makeFullPlan(changedFiles, "forced-full", skipBuild);
  }

  const plan = {
    full: false,
    reason: "changed-files",
    changedFiles,
    ignoredDocs: [],
    cargoWorkspace: false,
    crates: [],
    checkCrates: [],
    buildEngine: false,
    scriptSyntaxChecks: [],
    nodeTestSpecs: [],
    pythonTestDirs: [],
  };

  if (changedFiles.length === 0) {
    plan.reason = "no-changes";
    return plan;
  }

  const crates = new Set();
  const checkCrates = new Set();
  const scriptSyntaxChecks = new Set();
  const nodeTestSpecs = new Set();
  const pythonTestDirs = new Set();

  for (const file of changedFiles) {
    const lower = file.toLowerCase();

    if (FULL_GATE_TRIGGERS.has(lower) || lower.startsWith(".cargo/")) {
      return makeFullPlan(changedFiles, `shared-config-changed:${file}`, skipBuild);
    }

    if (isMarkdownOrDocOnly(lower)) {
      plan.ignoredDocs.push(file);
      continue;
    }

    if (lower.startsWith("public/")) {
      pythonTestDirs.add("core/audio");
      continue;
    }

    if (lower.startsWith("ui/")) {
      crates.add("aetheria-ui");
      continue;
    }

    if (lower.startsWith("core/geometry/")) {
      crates.add("geometry");
      crates.add("material");
      crates.add("rigging");
      crates.add("motion");
      crates.add("scene-core");
      checkCrates.add("llm-runtime");
      checkCrates.add("studio-host");
      checkCrates.add("aetheria-ui");
      plan.buildEngine = !skipBuild;
      continue;
    }

    if (lower.startsWith("core/conditioning/")) {
      crates.add("conditioning");
      crates.add("scene-core");
      checkCrates.add("llm-runtime");
      checkCrates.add("studio-host");
      checkCrates.add("aetheria-ui");
      continue;
    }

    if (lower.startsWith("core/material/")) {
      crates.add("material");
      crates.add("scene-core");
      checkCrates.add("llm-runtime");
      checkCrates.add("studio-host");
      checkCrates.add("aetheria-ui");
      continue;
    }

    if (lower.startsWith("core/rigging/")) {
      crates.add("rigging");
      crates.add("motion");
      crates.add("scene-core");
      checkCrates.add("llm-runtime");
      checkCrates.add("studio-host");
      checkCrates.add("aetheria-ui");
      continue;
    }

    if (lower.startsWith("core/motion/")) {
      crates.add("motion");
      crates.add("scene-core");
      crates.add("studio-host");
      plan.buildEngine = !skipBuild;
      continue;
    }

    if (lower.startsWith("core/render-cpu/")) {
      crates.add("render-cpu");
      checkCrates.add("scene-core");
      checkCrates.add("llm-runtime");
      checkCrates.add("studio-host");
      checkCrates.add("aetheria-ui");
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
      checkCrates.add("llm-runtime");
      checkCrates.add("studio-host");
      checkCrates.add("aetheria-ui");
      plan.buildEngine = !skipBuild;
      continue;
    }

    if (lower.startsWith("core/llm-runtime/")) {
      crates.add("llm-runtime");
      checkCrates.add("studio-host");
      checkCrates.add("aetheria-ui");
      plan.buildEngine = !skipBuild;
      continue;
    }

    if (lower.startsWith("core/studio-host/")) {
      crates.add("studio-host");
      checkCrates.add("aetheria-ui");
      plan.buildEngine = !skipBuild;
      continue;
    }

    if (lower.startsWith("core/audio/")) {
      pythonTestDirs.add("core/audio");
      crates.add("llm-runtime");
      checkCrates.add("studio-host");
      continue;
    }

    if (lower.startsWith("grammar/")) {
      mapGrammarPath(lower, crates, checkCrates);
      continue;
    }

    if (lower.startsWith("assets/")) {
      if (!skipBuild) {
        plan.buildEngine = true;
      }
      continue;
    }

    if (lower.startsWith("benchmarks/")) {
      if (!engineBinaryExists && !skipBuild) {
        plan.buildEngine = true;
      }
      continue;
    }

    if (lower.startsWith("e2e/")) {
      if (/\.(?:mjs|cjs|js)$/.test(lower)) {
        scriptSyntaxChecks.add(file);
      }
      continue;
    }

    if (lower.startsWith("scripts/")) {
      if (lower.endsWith(".test.mjs")) {
        nodeTestSpecs.add(file);
      } else if (/\.(?:mjs|cjs|js)$/.test(lower)) {
        scriptSyntaxChecks.add(file);
      } else {
        return makeFullPlan(changedFiles, `script-nonjs-changed:${file}`, skipBuild);
      }
      continue;
    }

    return makeFullPlan(changedFiles, `unmapped-path:${file}`, skipBuild);
  }

  for (const c of crates) {
    checkCrates.delete(c);
  }

  plan.crates = Array.from(crates);
  plan.checkCrates = Array.from(checkCrates);
  plan.scriptSyntaxChecks = Array.from(scriptSyntaxChecks);
  plan.nodeTestSpecs = Array.from(nodeTestSpecs);
  plan.pythonTestDirs = Array.from(pythonTestDirs);

  const hasRunnableWork =
    plan.cargoWorkspace ||
    plan.crates.length > 0 ||
    plan.checkCrates.length > 0 ||
    plan.buildEngine ||
    plan.scriptSyntaxChecks.length > 0 ||
    plan.nodeTestSpecs.length > 0 ||
    plan.pythonTestDirs.length > 0;

  if (!hasRunnableWork && plan.ignoredDocs.length > 0) {
    plan.reason = "docs-only";
  }

  return plan;
}

export function computeCiPlan(rawChangedFiles, options = {}) {
  const plan = computeChangedPlan(rawChangedFiles, {
    skipBuild: false,
    engineBinaryExists: false,
    forceFull: Boolean(options.forceFull),
  });

  const rust =
    plan.cargoWorkspace ||
    plan.crates.length > 0 ||
    plan.checkCrates.length > 0 ||
    plan.pythonTestDirs.length > 0;

  const crates = plan.crates;
  const engineCrates = plan.cargoWorkspace
    ? ENGINE_CORE_CRATES
    : ENGINE_CORE_CRATES.filter((c) => crates.includes(c));
  const appCrates = crates.filter((c) => c !== "geometry" && !ENGINE_CORE_CRATE_SET.has(c));
  const includeGeometry = plan.cargoWorkspace || crates.includes("geometry");

  const rustShards = [];
  if (rust) {
    rustShards.push("preflight");
    if (includeGeometry) {
      rustShards.push("geometry-kernel", "geometry-slow", "geometry-fast");
    }
    if (plan.cargoWorkspace || engineCrates.length > 0) {
      rustShards.push("engine-crates");
    }
    if (plan.cargoWorkspace || appCrates.length > 0) {
      rustShards.push("app-crates");
    }
  } else {
    rustShards.push("preflight");
  }

  const rustEngineCratesArgs = engineCrates.map((c) => `-p ${c}`).join(" ");
  const rustAppCratesArgs = plan.cargoWorkspace
    ? ["--workspace", "--exclude", "geometry", ...ENGINE_CORE_CRATES.map((c) => `--exclude ${c}`)].join(" ")
    : appCrates.map((c) => `-p ${c}`).join(" ");

  const setupPython =
    plan.cargoWorkspace ||
    plan.pythonTestDirs.length > 0 ||
    crates.some((c) => PYTHON_CRATES.has(c));
  const setupFfmpeg = plan.cargoWorkspace || crates.some((c) => FFMPEG_CRATES.has(c));

  const gp = plan.full || plan.changedFiles.some((f) => GP_PARITY_PATTERN.test(f));
  const geometryBlender =
    plan.full || plan.changedFiles.some((f) => GEOMETRY_BLENDER_PATTERN.test(f));
  const audioBlender =
    plan.full || plan.changedFiles.some((f) => AUDIO_BLENDER_PATTERN.test(f));
  const physicsBlender =
    plan.full || plan.changedFiles.some((f) => PHYSICS_BLENDER_PATTERN.test(f));
  const riggingBlender =
    plan.full || plan.changedFiles.some((f) => RIGGING_BLENDER_PATTERN.test(f));
  const renderingBlender =
    plan.full || plan.changedFiles.some((f) => RENDERING_BLENDER_PATTERN.test(f));
  const shadingBlender =
    plan.full || plan.changedFiles.some((f) => SHADING_BLENDER_PATTERN.test(f));

  return {
    plan,
    outputs: {
      reason: plan.reason,
      node_test_specs: plan.nodeTestSpecs.join(" "),
      script_syntax_checks: plan.scriptSyntaxChecks.join(" "),
      rust: String(rust),
      cargo_workspace: String(plan.cargoWorkspace),
      test_crates_args: crates.map((c) => `-p ${c}`).join(" "),
      rust_matrix: JSON.stringify(rustShards),
      rust_engine_crates_args: rustEngineCratesArgs,
      rust_app_crates_args: rustAppCratesArgs,
      python_test_dirs: plan.pythonTestDirs.join(" "),
      setup_python: String(setupPython),
      setup_ffmpeg: String(setupFfmpeg),
      targeted_smoke: String(plan.cargoWorkspace),
      build_engine: String(plan.buildEngine),
      gp: String(gp),
      geometry_blender: String(geometryBlender),
      audio_blender: String(audioBlender),
      physics_blender: String(physicsBlender),
      rigging_blender: String(riggingBlender),
      rendering_blender: String(renderingBlender),
      shading_blender: String(shadingBlender),
    },
  };
}

export function describePlanSteps(plan) {
  const steps = [];
  if (plan.cargoWorkspace) steps.push("cargo-workspace");
  else if (plan.crates.length > 0) steps.push(`cargo-test(${plan.crates.join(",")})`);
  if (plan.checkCrates.length > 0) steps.push(`cargo-check(${plan.checkCrates.join(",")})`);
  if (plan.pythonTestDirs?.length > 0) {
    steps.push(`python-test(${plan.pythonTestDirs.join(",")})`);
  }
  if (plan.buildEngine) steps.push("build-engine");
  if (plan.nodeTestSpecs.length > 0) steps.push(`node-test(${plan.nodeTestSpecs.map((s) => path.basename(s)).join(",")})`);
  if (plan.scriptSyntaxChecks.length > 0) steps.push(`node-check(${plan.scriptSyntaxChecks.length})`);
  return steps;
}

if (process.argv[1] && pathToFileURL(path.resolve(process.argv[1])).href === import.meta.url) {
  const cliArgs = process.argv.slice(2);
  if (cliArgs.includes("--ci-outputs")) {
    const forceFull = cliArgs.includes("--force-full");
    const raw = fs.readFileSync(0, "utf8");
    const files = raw.split(/\r?\n/).map(normalizeRepoPath).filter(Boolean);
    const { outputs } = computeCiPlan(files, { forceFull });
    for (const [k, v] of Object.entries(outputs)) {
      const safe = String(v).replace(/[\r\n]+/g, " ");
      process.stdout.write(`${k}=${safe}\n`);
    }
  }
}
