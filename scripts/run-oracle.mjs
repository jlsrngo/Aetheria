#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { ensureBlenderBinary } from "./ensure-blender-bin.mjs";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, "..");

const DOMAINS = [
  "audio",
  "geometry",
  "grease_pencil",
  "physics",
  "rigging",
  "rendering",
  "shading",
];

function run(cmd, args, env) {
  const res = spawnSync(cmd, args, {
    cwd: REPO_ROOT,
    env,
    stdio: "inherit",
  });
  if (res.status !== 0) {
    process.exit(res.status ?? 1);
  }
}

function defaultTempOut(...parts) {
  return path.join(os.tmpdir(), "aetheria", ...parts);
}

function runDomain(domain, blenderBin, flags) {
  const env = { ...process.env, BLENDER_BIN: blenderBin };
  console.log(`=== ${domain} Direct Blender 5.3.1 Oracle ===`);
  run(blenderBin, ["--version"], env);

  switch (domain) {
    case "audio": {
      run("cargo", ["test", "-p", "scene-core", "--no-fail-fast", "--test", "audio_blender_parity_e2e", "--", "--include-ignored", "--nocapture"], env);
      run("cargo", ["test", "-p", "scene-core", "--no-fail-fast", "--lib", "sequencer", "--", "--nocapture"], env);
      break;
    }
    case "geometry": {
      const goldenOut = env.AETHERIA_BLENDER_GOLDEN_JSON || defaultTempOut("blender_golden.json");
      env.AETHERIA_BLENDER_GOLDEN_JSON = goldenOut;
      env.AETHERIA_BLENDER_EXE = blenderBin;
      run(blenderBin, ["--background", "--factory-startup", "--python-exit-code", "1", "--python", path.join(REPO_ROOT, "scripts", "generate-blender-golden.py")], env);
      run("cargo", ["test", "-p", "geometry", "--no-fail-fast", "--test", "blender_golden", "--", "--ignored", "--nocapture"], env);
      break;
    }
    case "grease_pencil": {
      if (flags.skipBlenderRender) {
        env.AETHERIA_GP_SKIP_RENDER = "1";
      } else {
        delete env.AETHERIA_GP_SKIP_RENDER;
      }
      run(blenderBin, [
        "--background",
        "--factory-startup",
        "--gpu-backend",
        "opengl",
        "--python-exit-code",
        "1",
        "--python",
        path.join(REPO_ROOT, "benchmarks", "gp_parity", "generate_blender_gp_fixtures.py"),
        "--",
        "--out",
        path.join(REPO_ROOT, "benchmarks", "gp_parity", "golden"),
      ], env);
      run("cargo", ["test", "-p", "scene-core", "--test", "gp_blender_parity", "--", "--nocapture"], env);
      run("cargo", ["test", "-p", "scene-core", "--test", "gp_parity_harness", "--", "--nocapture"], env);
      if (!flags.skipUnitTests) {
        run("cargo", ["test", "-p", "geometry", "--lib", "grease_pencil", "--", "--nocapture"], env);
        run("cargo", ["test", "-p", "scene-core", "--lib", "grease_pencil", "--", "--nocapture"], env);
      }
      break;
    }
    case "physics": {
      const goldenOut = env.AETHERIA_BLENDER_PHYSICS_GOLDEN_JSON || defaultTempOut("blender_physics_golden.json");
      env.AETHERIA_BLENDER_PHYSICS_GOLDEN_JSON = goldenOut;
      run(blenderBin, ["--background", "--factory-startup", "--python-exit-code", "1", "--python", path.join(REPO_ROOT, "scripts", "generate-blender-physics-golden.py")], env);
      run("cargo", ["test", "-p", "motion", "--no-fail-fast", "--test", "blender_physics_parity", "--", "--include-ignored", "--nocapture"], env);
      run("cargo", ["test", "-p", "motion", "--no-fail-fast"], env);
      run("cargo", ["test", "-p", "scene-core", "--no-fail-fast", "--test", "motion_anim_parity", "--", "--nocapture"], env);
      break;
    }
    case "rigging": {
      const goldenOut = env.AETHERIA_BLENDER_RIGGING_GOLDEN_JSON || defaultTempOut("blender_rigging_golden.json");
      env.AETHERIA_BLENDER_RIGGING_GOLDEN_JSON = goldenOut;
      run(blenderBin, ["--background", "--factory-startup", "--python-exit-code", "1", "--python", path.join(REPO_ROOT, "scripts", "generate-blender-rigging-golden.py")], env);
      run("cargo", ["test", "-p", "rigging", "--no-fail-fast", "--test", "blender_rigging_parity", "--", "--include-ignored", "--nocapture"], env);
      run("cargo", ["test", "-p", "rigging", "--no-fail-fast"], env);
      break;
    }
    case "rendering": {
      const goldenDir = env.AETHERIA_BLENDER_RENDERING_GOLDEN_DIR || defaultTempOut("blender_rendering_golden");
      env.AETHERIA_BLENDER_RENDERING_GOLDEN_DIR = goldenDir;
      run(blenderBin, ["--background", "--factory-startup", "--python-exit-code", "1", "--python", path.join(REPO_ROOT, "scripts", "generate-blender-rendering-golden.py")], env);
      run("cargo", ["test", "-p", "render-cpu", "--no-fail-fast", "--test", "blender_rendering_parity", "--", "--include-ignored", "--nocapture"], env);
      run("cargo", ["test", "-p", "render-cpu", "--no-fail-fast"], env);
      run("cargo", ["test", "-p", "render-gpu", "--no-fail-fast"], env);
      break;
    }
    case "shading": {
      const goldenOut = env.AETHERIA_BLENDER_SHADING_GOLDEN_JSON || defaultTempOut("blender_shading_golden.json");
      env.AETHERIA_BLENDER_SHADING_GOLDEN_JSON = goldenOut;
      run(blenderBin, ["--background", "--factory-startup", "--python-exit-code", "1", "--python", path.join(REPO_ROOT, "scripts", "generate-blender-shading-golden.py")], env);
      run("cargo", ["test", "-p", "material", "--no-fail-fast", "--test", "blender_shading_golden", "--", "--include-ignored", "--nocapture"], env);
      run("cargo", ["test", "-p", "material", "--no-fail-fast"], env);
      break;
    }
    default:
      throw new Error(`Unknown oracle domain '${domain}'. Expected one of: ${DOMAINS.join(", ")}, all`);
  }
  console.log(`${domain} Direct Blender 5.3.1 Oracle: PASSED`);
}

const args = process.argv.slice(2);
const target = args.find((a) => !a.startsWith("-"));
const flags = {
  install: args.includes("--install"),
  skipBlenderRender: args.includes("--skip-blender-render"),
  skipUnitTests: args.includes("--skip-unit-tests"),
};

if (!target) {
  console.error(`Usage: node scripts/run-oracle.mjs <${DOMAINS.join("|")}|all> [--install] [--skip-blender-render] [--skip-unit-tests]`);
  process.exit(2);
}

const { binPath } = ensureBlenderBinary({ install: flags.install });
const selected = target === "all" ? DOMAINS : [target];
for (const domain of selected) {
  runDomain(domain, binPath, flags);
}
