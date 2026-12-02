#!/usr/bin/env node
/**
 * Repeatable live E2E test for `BLENDER-PARITY-ROADMAP.md` §10.3 (determinism + random scrub):
 *   1. Executes the identical physics intent twice through /api/studio/physics/bake
 *   2. Verifies identical SHA-256 frame hash across both runs (and cacheHit on run 2)
 *   3. Verifies random scrub order matches sequential frame index lookup identically
 */
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import path from "node:path";
import { pathToFileURL } from "node:url";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const { startLiveStack } = await import(pathToFileURL(path.join(REPO_ROOT, "e2e", "live-stack.mjs")).href);

function hashFrames(frames) {
  const h = createHash("sha256");
  for (const f of frames) {
    h.update(JSON.stringify(f));
  }
  return h.digest("hex");
}

async function main() {
  const stack = await startLiveStack({ startWeb: false });
  try {
    const fps = 30;
    const orderIdx = [0, 17, 42, 7, 42, 0];
    const scrubTimes = orderIdx.map((i) => i / fps);
    const payload = {
      intent: {
        intent: "push",
        object: "crate",
        physics: {
          massKg: 2.0,
          restitution: 0.25,
          friction: 0.4,
          shape: { type: "box", halfExtentsM: [0.25, 0.25, 0.25] },
          initial: { pos: [0, 0.251, 0], vel: [0, 0, 0] },
        },
        impulse: [5.0, 0.0, 0.0],
        atSec: 0.2,
        durationSec: 2.0,
        fps,
      },
      scrubTimes,
    };

    const callBake = async () => {
      const res = await fetch(`${stack.engineUrl}/api/studio/physics/bake`, {
        method: "POST",
        headers: {
          Authorization: stack.authHeader,
          "Content-Type": "application/json",
        },
        body: JSON.stringify(payload),
      });
      const text = await res.text();
      assert.equal(res.status, 200, `physics/bake failed (${res.status}): ${text}`);
      return JSON.parse(text);
    };

    const a = await callBake();
    const b = await callBake();
    const ha = hashFrames(a.frames);
    const hb = hashFrames(b.frames);
    if (ha !== hb) {
      console.error("[PHYSICS_DETERMINISM_FAIL]", ha, hb);
      process.exit(1);
    }
    assert.equal(b.cacheHit, true, "second identical bake call should hit deterministic cache");

    // Verify random scrub matches frame snapshots identically
    for (let k = 0; k < orderIdx.length; k += 1) {
      const idx = orderIdx[k];
      assert.deepEqual(
        a.scrubbed[k]?.bodies,
        a.frames[idx]?.bodies,
        `scrubbed pose at index ${idx} diverged from sequential frame`,
      );
    }

    console.log("[PHYSICS_DETERMINISM_PASS]", ha, JSON.stringify({ bakeKey: a.bakeKey, frames: a.frames.length }));
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("[PHYSICS_DETERMINISM_FAIL]", err);
  process.exit(1);
});
