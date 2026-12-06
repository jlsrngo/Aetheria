import test from "node:test";
import assert from "node:assert/strict";
import {
  computeChangedPlan,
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

test("rig-only edits test aetheria-render and check aetheria-engine without full workspace or frontend", () => {
  const plan = computeChangedPlan(["core/aetheria-render/src/stage.rs"]);
  assert.deepEqual(plan.crates, ["aetheria-render"]);
  assert.deepEqual(plan.checkCrates, ["aetheria-engine"]);
  assert.equal(plan.buildEngine, false);
  assert.equal(plan.typecheck, false);
  assert.equal(plan.vitest, false);
  assert.equal(plan.viteBuild, false);
});

test("engine studio edits test engine, check desktop, build binary, and run visual regression without frontend", () => {
  const plan = computeChangedPlan(["core/aetheria-engine/src/studio/universal_interpreter.rs"]);
  assert.deepEqual(plan.crates, ["aetheria-engine"]);
  assert.deepEqual(plan.checkCrates, ["aetheria-desktop"]);
  assert.equal(plan.buildEngine, true);
  assert.equal(plan.visualRegression, true);
  assert.equal(plan.socialE2e, false);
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
