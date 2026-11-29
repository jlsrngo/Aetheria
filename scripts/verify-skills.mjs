#!/usr/bin/env node
/**
 * Validates an externally pulled Aetheria skills pack (`.aetheria/skills` or `AETHERIA_SKILLS_DIR`)
 * against the core runtime (`aetheria-motion.js`, `three.min.js`) and ClayKit 3D invariants.
 */
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const skillsRoot = process.env.AETHERIA_SKILLS_DIR || path.join(REPO_ROOT, ".aetheria", "skills");

if (!fs.existsSync(skillsRoot)) {
  console.error(`[skills:test] Skills directory not found at '${skillsRoot}'. Run 'npm run skills:pull' first.`);
  process.exit(1);
}

const mgDirs = fs
  .readdirSync(skillsRoot, { withFileTypes: true })
  .filter((d) => d.isDirectory() && d.name.startsWith("mg-"))
  .map((d) => d.name)
  .sort();

assert.equal(mgDirs.length, 21, `Expected 21 pulled mg-* skills, found ${mgDirs.length}`);

// Verify ClayKit assets from pulled mg-soft-clay-story against core three.min.js + aetheria-motion.js
const clayScriptRoot = path.join(skillsRoot, "mg-soft-clay-story", "examples", "script");
const ctx = {
  console,
  Math,
  Map,
  Set,
  Array,
  Object,
  Number,
  String,
  Boolean,
  Error,
  TypeError,
  RangeError,
  RegExp,
  Float32Array,
  Uint16Array,
  Uint32Array,
  Int32Array,
};
ctx.window = ctx;
ctx.self = ctx;
ctx.globalThis = ctx;

for (const f of [
  path.join(REPO_ROOT, "core", "aetheria-engine", "assets", "script", "three.min.js"),
  path.join(REPO_ROOT, "apps", "public", "script", "aetheria-motion.js"),
  path.join(clayScriptRoot, "clay-kit.js"),
  path.join(clayScriptRoot, "clay-buildings.js"),
  path.join(clayScriptRoot, "clay-people.js"),
  path.join(clayScriptRoot, "clay-gestures.js"),
  path.join(clayScriptRoot, "clay-assets.js"),
]) {
  vm.runInNewContext(fs.readFileSync(f, "utf8"), ctx, { filename: path.basename(f) });
}

assert.equal(ctx.ClayKit.ASSET_KINDS.length, 8);
assert.equal(ctx.ClayKit.ASSET_ANIMATIONS.length, 14);
const sample = ctx.ClayKit.makeAsset({ id: "farmer-check", kind: "humanoid", accessories: ["hat-conical"] });
sample.group.updateWorldMatrix(true, true);
const box = new ctx.THREE.Box3().setFromObject(sample.group);
assert.equal(box.isEmpty(), false);

console.log(`[skills:test] Verified ${mgDirs.length} mg-* skills + ClayKit runtime parity in ${skillsRoot}`);
