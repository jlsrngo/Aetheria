import test from "node:test";
import assert from "node:assert/strict";
import {
  computeChangedPlan,
  computeCiPlan,
  describePlanSteps,
  parsePorcelainPaths,
} from "./gate-plan.mjs";

test("parsePorcelainPaths handles modified, untracked, quoted, and renamed files", () => {
  const sample = [
    " M apps/src/lib/desktopBridge.ts",
    "?? scripts/gate-plan.mjs",
    'R  "docs/old name.md" -> "docs/new name.md"',
    "A  core/aetheria-render/src/stage.rs",
  ].join("\n");

  assert.deepEqual(parsePorcelainPaths(sample), [
    "apps/src/lib/desktopBridge.ts",
    "scripts/gate-plan.mjs",
    "docs/new name.md",
    "core/aetheria-render/src/stage.rs",
  ]);
});

test("docs-only edits require zero builds or tests", () => {
  const plan = computeChangedPlan(["README.md", "apps/design.md", "docs/architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md"]);
  assert.equal(plan.reason, "docs-only");
  assert.deepEqual(describePlanSteps(plan), []);
});

test("apps-only edits run frontend checks only and skip Rust workspace", () => {
  const plan = computeChangedPlan(["apps/src/components/studio/Timeline.tsx"]);
  assert.equal(plan.cargoWorkspace, false);
  assert.deepEqual(plan.crates, []);
  assert.equal(plan.buildEngine, false);
  assert.equal(plan.typecheck, true);
  assert.equal(plan.vitest, true);
  assert.equal(plan.viteBuild, true);

  const quickPlan = computeChangedPlan(["apps/src/components/studio/Timeline.tsx"], {
    skipBuild: true,
  });
  assert.equal(quickPlan.viteBuild, false);
  assert.deepEqual(describePlanSteps(quickPlan), ["typecheck", "vitest"]);
});

test("render-gpu-only edits test render-gpu and check scene-core + studio-host without full workspace or frontend", () => {
  const plan = computeChangedPlan(["core/render-gpu/src/renderer.rs"]);
  assert.deepEqual(plan.crates, ["render-gpu"]);
  assert.deepEqual(plan.checkCrates, ["scene-core", "studio-host"]);
  assert.equal(plan.buildEngine, false);
  assert.equal(plan.typecheck, false);
  assert.equal(plan.vitest, false);
  assert.equal(plan.viteBuild, false);
});

test("studio-host edits test studio-host, check desktop, build binary, and run visual regression without frontend", () => {
  const plan = computeChangedPlan(["core/studio-host/src/studio/unified_scene_bridge.rs"]);
  assert.deepEqual(plan.crates, ["studio-host"]);
  assert.deepEqual(plan.checkCrates, ["aetheria-desktop"]);
  assert.equal(plan.buildEngine, true);
  assert.equal(plan.visualRegression, true);
  assert.equal(plan.viteBuild, false);
});

test("Cargo.toml triggers full gate", () => {
  const plan = computeChangedPlan(["Cargo.toml"]);
  assert.equal(plan.full, true);
  assert.equal(plan.cargoWorkspace, true);
  assert.equal(plan.viteBuild, true);
  assert.equal(plan.buildEngine, true);
  assert.deepEqual(plan.nodeTestSpecs, ["scripts/gate-plan.test.mjs"]);
});

test("previously unmapped Rust crates and wasm subcrate map cleanly with dependents", () => {
  const wasm = computeChangedPlan(["core/geometry/wasm/src/lib.rs"]);
  assert.deepEqual(wasm.crates, ["geometry-wasm"]);
  assert.equal(wasm.cargoWorkspace, false);

  const geo = computeChangedPlan(["core/geometry/src/core/model/ops.rs"]);
  assert.deepEqual(geo.crates, ["geometry", "material", "rigging", "motion", "scene-core"]);
  assert.ok(geo.checkCrates.includes("geometry-wasm"));
  assert.ok(geo.checkCrates.includes("llm-runtime"));
  assert.equal(geo.buildEngine, true);

  const cond = computeChangedPlan(["core/conditioning/src/voxel.rs"]);
  assert.deepEqual(cond.crates, ["conditioning", "scene-core"]);
  assert.equal(cond.buildEngine, false);

  const mat = computeChangedPlan(["core/material/src/lib.rs"]);
  assert.deepEqual(mat.crates, ["material", "scene-core"]);
  assert.equal(mat.visualRegression, true);

  const rig = computeChangedPlan(["core/rigging/src/lib.rs"]);
  assert.deepEqual(rig.crates, ["rigging", "motion", "scene-core"]);
  assert.equal(rig.visualRegression, true);

  const cpu = computeChangedPlan(["core/render-cpu/src/lib.rs"]);
  assert.deepEqual(cpu.crates, ["render-cpu"]);
  assert.ok(cpu.checkCrates.includes("scene-core"));
});

test("core/audio and grammar files trigger targeted Python/Rust suites", () => {
  const audio = computeChangedPlan(["core/audio/voicebox_engine.py"]);
  assert.deepEqual(audio.pythonTestDirs, ["core/audio"]);
  assert.deepEqual(audio.crates, ["llm-runtime"]);
  assert.deepEqual(audio.checkCrates, ["studio-host"]);

  const gpGrammar = computeChangedPlan(["grammar/aetheria_grease_pencil.gbnf"]);
  assert.deepEqual(gpGrammar.crates, ["llm-runtime"]);
  assert.deepEqual(gpGrammar.checkCrates, ["studio-host"]);
});

test("unknown non-doc paths and ci.yml fail-safe to full gate", () => {
  const ci = computeChangedPlan([".github/workflows/ci.yml"]);
  assert.equal(ci.full, true);
  assert.equal(ci.cargoWorkspace, true);

  const unknown = computeChangedPlan(["custom/unknown.txt"]);
  assert.equal(unknown.full, true);
  assert.equal(unknown.cargoWorkspace, true);
  assert.match(unknown.reason, /^unmapped-path:/);
});

test("computeCiPlan produces selective CI outputs matching local fast-gate", () => {
  const docsCi = computeCiPlan(["README.md", ".mergify.yml"]);
  assert.equal(docsCi.outputs.frontend, "false");
  assert.equal(docsCi.outputs.rust, "false");
  assert.equal(docsCi.outputs.rust_matrix, '["preflight"]');
  assert.equal(docsCi.outputs.build_engine, "false");
  assert.equal(docsCi.outputs.gp, "false");
  assert.equal(docsCi.outputs.geometry_blender, "false");
  assert.equal(docsCi.outputs.audio_blender, "false");
  assert.equal(docsCi.outputs.physics_blender, "false");
  assert.equal(docsCi.outputs.rigging_blender, "false");
  assert.equal(docsCi.outputs.rendering_blender, "false");
  assert.equal(docsCi.outputs.shading_blender, "false");
  assert.equal(docsCi.outputs.visual, "false");
  assert.equal(docsCi.outputs.e2e, "false");

  const appsCi = computeCiPlan(["apps/src/App.tsx"]);
  assert.equal(appsCi.outputs.frontend, "true");
  assert.equal(appsCi.outputs.apps_frontend, "true");
  assert.equal(appsCi.outputs.rust, "false");
  assert.equal(appsCi.outputs.build_engine, "false");
  assert.equal(appsCi.outputs.geometry_blender, "false");
  assert.equal(appsCi.outputs.audio_blender, "false");
  assert.equal(appsCi.outputs.e2e, "true");

  const gpuCi = computeCiPlan(["core/render-gpu/src/lib.rs"]);
  assert.equal(gpuCi.outputs.frontend, "false");
  assert.equal(gpuCi.outputs.rust, "true");
  assert.equal(gpuCi.outputs.cargo_workspace, "false");
  assert.equal(gpuCi.outputs.test_crates_args, "-p render-gpu");
  assert.equal(gpuCi.outputs.rust_matrix, '["preflight","engine-crates"]');
  assert.equal(gpuCi.outputs.rust_engine_crates_args, "-p render-gpu");
  assert.equal(gpuCi.outputs.rust_app_crates_args, "");
  assert.equal(gpuCi.outputs.setup_python, "false");
  assert.equal(gpuCi.outputs.setup_ffmpeg, "false");
  assert.equal(gpuCi.outputs.build_engine, "false");
  assert.equal(gpuCi.outputs.visual, "true");
  assert.equal(gpuCi.outputs.gp, "false");
  assert.equal(gpuCi.outputs.geometry_blender, "false");
  assert.equal(gpuCi.outputs.audio_blender, "false");

  const geoCi = computeCiPlan(["core/geometry/src/core/model/ops.rs"]);
  assert.equal(
    geoCi.outputs.rust_matrix,
    '["preflight","geometry-kernel","geometry-slow","geometry-fast","engine-crates","app-crates"]',
  );
  assert.equal(geoCi.outputs.rust_engine_crates_args, "-p material -p rigging -p motion");
  assert.equal(geoCi.outputs.rust_app_crates_args, "-p scene-core");
  assert.equal(geoCi.outputs.geometry_blender, "true");
  assert.equal(geoCi.outputs.audio_blender, "false");

  const seqCi = computeCiPlan(["core/scene-core/src/sequencer/sound.rs"]);
  assert.equal(seqCi.outputs.audio_blender, "true");
  assert.equal(seqCi.outputs.geometry_blender, "false");
  assert.equal(seqCi.outputs.physics_blender, "false");
  assert.equal(seqCi.outputs.rigging_blender, "false");
  assert.equal(seqCi.outputs.rendering_blender, "false");
  assert.equal(seqCi.outputs.shading_blender, "false");

  assert.equal(computeCiPlan(["core/motion/src/core/sim/force_fields.rs"]).outputs.physics_blender, "true");
  assert.equal(computeCiPlan(["core/rigging/src/core/graph/skeleton.rs"]).outputs.rigging_blender, "true");
  assert.equal(computeCiPlan(["core/render-cpu/src/cpu/mod.rs"]).outputs.rendering_blender, "true");
  assert.equal(computeCiPlan(["core/material/src/core/graph/shader_math.rs"]).outputs.shading_blender, "true");

  const blenderHelperCi = computeCiPlan(["scripts/ensure-blender-bin.mjs"]);
  assert.equal(blenderHelperCi.outputs.gp, "true");
  assert.equal(blenderHelperCi.outputs.geometry_blender, "true");
  assert.equal(blenderHelperCi.outputs.audio_blender, "true");
  assert.equal(blenderHelperCi.outputs.physics_blender, "true");
  assert.equal(blenderHelperCi.outputs.rigging_blender, "true");
  assert.equal(blenderHelperCi.outputs.rendering_blender, "true");
  assert.equal(blenderHelperCi.outputs.shading_blender, "true");

  const forcedCi = computeCiPlan(["README.md"], { forceFull: true });
  assert.equal(forcedCi.outputs.frontend, "true");
  assert.equal(forcedCi.outputs.rust, "true");
  assert.equal(forcedCi.outputs.cargo_workspace, "true");
  assert.equal(
    forcedCi.outputs.rust_matrix,
    '["preflight","geometry-kernel","geometry-slow","geometry-fast","engine-crates","app-crates"]',
  );
  assert.match(forcedCi.outputs.rust_app_crates_args, /^--workspace --exclude geometry /);
  assert.equal(forcedCi.outputs.build_engine, "true");
  assert.equal(forcedCi.outputs.gp, "true");
  assert.equal(forcedCi.outputs.geometry_blender, "true");
  assert.equal(forcedCi.outputs.audio_blender, "true");
  assert.equal(forcedCi.outputs.physics_blender, "true");
  assert.equal(forcedCi.outputs.rigging_blender, "true");
  assert.equal(forcedCi.outputs.rendering_blender, "true");
  assert.equal(forcedCi.outputs.shading_blender, "true");
});
