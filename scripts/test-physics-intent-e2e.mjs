#!/usr/bin/env node
/**
 * Repeatable live E2E test for `BLENDER-PARITY-ROADMAP.md` §10.4 (physics_intent contract):
 *   1. Valid declarative physics intent -> non-empty frames & genuine vertical fall under gravity
 *   2. Invalid parameter (`massKg: -1`) -> HTTP 400 with `[PERIKSA]`, engine stays healthy
 *   3. Forbidden manual frame/curve authoring fields (`frames`, `channels`, `manualPoses`) -> HTTP 400 `[PERIKSA]`
 */
import assert from "node:assert/strict";
import path from "node:path";
import { pathToFileURL } from "node:url";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const { startLiveStack } = await import(pathToFileURL(path.join(REPO_ROOT, "e2e", "live-stack.mjs")).href);

async function postJson(baseUrl, urlPath, authHeader, body) {
  const res = await fetch(`${baseUrl}${urlPath}`, {
    method: "POST",
    headers: {
      Authorization: authHeader,
      "Content-Type": "application/json",
    },
    body: JSON.stringify(body),
  });
  const text = await res.text();
  let json = null;
  try {
    json = JSON.parse(text);
  } catch {}
  return { ok: res.ok, status: res.status, text, json };
}

async function main() {
  const stack = await startLiveStack({ startWeb: false });
  try {
    // 1. Valid declarative physics intent -> engine computes motion deterministically
    const okRes = await postJson(stack.engineUrl, "/api/studio/physics/intent", stack.authHeader, {
      intent: "drop",
      object: "ball",
      physics: {
        massKg: 0.45,
        restitution: 0.6,
        friction: 0.4,
        shape: { type: "sphere", radiusM: 0.11 },
        initial: { pos: [0, 2.0, 0], vel: [0, 0, 0] },
      },
      durationSec: 1.5,
      fps: 30,
    });
    assert.equal(okRes.status, 200, `Expected 200 for valid intent, got ${okRes.status}: ${okRes.text}`);
    assert.equal(okRes.json?.ok, true);
    assert.ok(Array.isArray(okRes.json?.frames) && okRes.json.frames.length > 10, "expected motion frames");
    const yStart = okRes.json.frames[0]?.bodies?.ball?.position?.[1];
    const yMid = okRes.json.frames[Math.floor(okRes.json.frames.length / 2)]?.bodies?.ball?.position?.[1];
    assert.ok(Number.isFinite(yStart) && Number.isFinite(yMid) && yMid < yStart, `ball must fall (${yStart} -> ${yMid})`);

    // 2. Invalid physical parameter -> rejected [PERIKSA], no crash
    const badRes = await postJson(stack.engineUrl, "/api/studio/physics/intent", stack.authHeader, {
      intent: "drop",
      object: "ball",
      physics: { massKg: -1 },
    });
    assert.equal(badRes.status, 400);
    assert.match(badRes.text, /\[PERIKSA\]/);

    // 3. Forbidden manual frame/curve authoring fields -> strictly rejected
    for (const field of ["frames", "channels", "manualPoses"]) {
      const forbidden = await postJson(stack.engineUrl, "/api/studio/physics/intent", stack.authHeader, {
        intent: "drop",
        object: "ball",
        [field]: [[0, 0, 0]],
      });
      assert.equal(forbidden.status, 400, `Forbidden field '${field}' must return 400`);
      assert.match(forbidden.text, /\[PERIKSA\]/, `Forbidden field '${field}' missing [PERIKSA]`);
    }

    const health = await fetch(`${stack.engineUrl}/api/health`, {
      headers: { Authorization: stack.authHeader },
    });
    assert.equal(health.status, 200);

    console.log(
      "[PHYSICS_INTENT_E2E_PASS]",
      JSON.stringify({
        frames: okRes.json.frames.length,
        bakeKey: okRes.json.bakeKey,
        yStart,
        yMid,
      }),
    );
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("[PHYSICS_INTENT_FAIL]", err);
  process.exit(1);
});
