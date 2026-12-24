import fs from "node:fs";
import path from "node:path";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const MAX_LINES = 2000;

const ALLOWLIST = {
  "core/scene-core/src/compositor/dag.rs": 8000,
  "core/scene-core/src/grease_pencil/mod.rs": 5245,
  "core/geometry/src/core/shaping/deform/sculpt.rs": 5013,
  "core/scene-core/src/compositor/algos.rs": 4028,
  "core/geometry/src/core/io/fbx.rs": 4010,
  "core/rigging/src/core/deform/skinning.rs": 3740,
  "core/material/src/core/graph/evaluator.rs": 3639,
  "core/material/src/core/graph/ir.rs": 3578,
  "core/scene-core/src/grease_pencil/modifiers.rs": 3468,
  "ui/src/panels/settings/view.rs": 3462,
  "core/geometry/src/modifiers/tests.rs": 3350,
  "core/geometry/src/core/model/ops.rs": 3293,
  "core/scene-core/src/sequencer/strips.rs": 3100,
  "core/geometry/src/core/io/import.rs": 2957,
  "core/render-gpu/src/pipeline/gp_strokes.rs": 2949,
  "core/geometry/src/core/io/usd.rs": 2727,
  "core/material/src/core/graph/wgsl.rs": 2630,
  "core/render-gpu/src/pipeline/gbuffer_pass/tests.rs": 2579,
  "core/geometry/src/core/model/mesh.rs": 2548,
  "core/motion/src/core/timeline/interpolation.rs": 2536,
  "ui/src/panels/chat/view.rs": 2476,
  "core/scene-core/src/unified_scene/evaluation.rs": 2473,
  "core/geometry/src/nodes/spatial.rs": 2428,
  "core/geometry/src/nodes/eval_volume.rs": 2394,
  "core/geometry/src/nodes/graph.rs": 2378,
  "core/render-cpu/src/cpu/post/gp.rs": 2269,
  "core/geometry/src/nodes/eval_mesh.rs": 2150,
  "core/rigging/src/core/drivers/constraints_stack.rs": 2135,
  "core/scene-core/src/unified_scene/export.rs": 2115,
  "core/geometry/tests/blender_golden.rs": 2078,
  "core/rigging/src/core/graph/skeleton.rs": 2071,
  "core/geometry/src/core/csg/boolean/imesh.rs": 2028,
};

function walkRs(dir, out) {
  if (!fs.existsSync(dir)) return;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name === "target" || entry.name === "node_modules") continue;
      walkRs(full, out);
    } else if (entry.isFile() && entry.name.endsWith(".rs")) {
      out.push(full);
    }
  }
}

function countLines(filePath) {
  const text = fs.readFileSync(filePath, "utf8");
  if (text.length === 0) return 0;
  const parts = text.split(/\r?\n/);
  if (parts.length > 0 && parts[parts.length - 1] === "") {
    parts.pop();
  }
  return parts.length;
}

const files = [];
walkRs(path.join(REPO_ROOT, "core"), files);
walkRs(path.join(REPO_ROOT, "ui"), files);

const errors = [];
const shrunk = [];

for (const abs of files) {
  const rel = path.relative(REPO_ROOT, abs).replace(/\\/g, "/");
  const lines = countLines(abs);
  const allowed = ALLOWLIST[rel];
  if (allowed !== undefined) {
    if (lines > allowed) {
      errors.push(`GREW: ${rel} (${lines} lines > allowlist cap ${allowed})`);
    } else if (lines < allowed) {
      shrunk.push(`SHRUNK: ${rel} (${lines} < cap ${allowed} — tighten ALLOWLIST)`);
    }
  } else if (lines >= MAX_LINES) {
    errors.push(`NEW OVERSIZED: ${rel} (${lines} lines >= limit ${MAX_LINES})`);
  }
}

for (const [rel, cap] of Object.entries(ALLOWLIST)) {
  const abs = path.join(REPO_ROOT, rel);
  if (!fs.existsSync(abs)) {
    shrunk.push(`REMOVED: ${rel} (cap ${cap} — remove from ALLOWLIST)`);
  }
}

if (shrunk.length > 0) {
  console.log("[check-file-size] Allowlist entries ready to shrink:");
  for (const s of shrunk) console.log(`  ${s}`);
}

if (errors.length > 0) {
  console.error(`[check-file-size] FAILED (${errors.length} violation(s)):`);
  for (const e of errors) console.error(`  ${e}`);
  process.exit(1);
}

console.log(`[check-file-size] OK — checked ${files.length} .rs files (limit=${MAX_LINES}, allowlisted=${Object.keys(ALLOWLIST).length}).`);
