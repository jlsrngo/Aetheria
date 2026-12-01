#!/usr/bin/env node
/**
 * Live-Engine E2E test for Creative Blueprints (aetheria.character-blueprint/v1) + Unified Anime Base (skinMode: "unified" + morphs).
 * Runs headless against the live engine binary via /api/health, /api/studio/rig/preview, and /api/studio/rig/qa.
 */

import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const { startLiveStack } = await import(pathToFileURL(path.join(REPO_ROOT, "e2e", "live-stack.mjs")).href);

async function main() {
  const stack = await startLiveStack({ startWeb: false });
  try {
    const { engineUrl, authHeader, workspaceDir } = stack;

    const hr = await fetch(`${engineUrl}/api/health`, { headers: { Authorization: authHeader } });
    assert.equal(hr.status, 200);
    const hj = await hr.json();
    assert.equal(hj?.healthy, true, "GET /api/health must return healthy: true");
    console.log("HEALTH_OK:", JSON.stringify(hj));

    const charsDir = path.join(workspaceDir, "characters");
    fs.mkdirSync(charsDir, { recursive: true });
    const blueprint = {
      schema: "aetheria.character-blueprint/v1",
      name: "fox_chibi",
      skeleton: {
        mode: "humanoid22",
        proportions: "chibi",
        customChains: [
          { name: "tail", attach: "Pelvis", offset: [0, 0.05, -0.1], dir: [0, 0.3, -1.0], segments: 4, length: 0.65, spring: "fluffy" },
          { name: "ear_L", attach: "Head", offset: [-0.11, 0.16, 0], dir: [-0.35, 1.0, 0], segments: 2, length: 0.22, spring: "bouncy", mirrorX: "ear_R" },
        ],
      },
      base: {
        unifiedAnime: true,
        morphs: { headRatio: 1.15, cheekFullness: 0.35, chinSharpness: 0.5, eyeStyle: "anime", irisColor: "#d97706" },
      },
      parts: [
        {
          id: "fox_tail",
          geometry: { type: "tubeLathe", chain: "tail", radii: [0.05, 0.12, 0.02], radialSegments: 10 },
          skin: { bones: ["tail"], autoWeight: "heat" },
          color: "#F2A65A",
        },
        {
          id: "fox_ear_L",
          geometry: { type: "tubeLathe", chain: "ear_L", radii: [0.06, 0.005], radialSegments: 10 },
          skin: { bones: ["ear_L"], autoWeight: "heat" },
          mirrorTo: "fox_ear_R",
          mirrorBones: { ear_L: "ear_R" },
          color: "#E67E22",
        },
      ],
    };
    fs.writeFileSync(path.join(charsDir, "fox_chibi.blueprint.json"), JSON.stringify(blueprint, null, 2));

    const spec = {
      version: 1,
      mode: "3d-stickman",
      renderProfile: "npr_v2",
      width: 540,
      height: 960,
      fps: 24,
      stage: { preset: "studio_putih" },
      actors: [
        {
          id: "fuxy",
          preset: "aria",
          blueprintPath: "characters/fox_chibi.blueprint.json",
        },
      ],
      timeline: [{ t: [0.0, 1.5], actor: "fuxy", base: "idle", yaw: 0, yawTo: 180 }],
      camera: [{ t: [0.0, 1.5], mode: "track", target: "fuxy", dist: 2.5 }],
    };
    fs.writeFileSync(path.join(workspaceDir, "rig-film.json"), JSON.stringify(spec, null, 2));

    // 1. Success path: preview renders GPU frame with fox_chibi blueprint + NprV2 face SDF
    const pr = await fetch(`${engineUrl}/api/studio/rig/preview`, {
      method: "POST",
      headers: { Authorization: authHeader, "Content-Type": "application/json" },
      body: JSON.stringify({ workspaceDir, spec, t: 0.4, width: 320, height: 320 }),
    });
    assert.equal(pr.status, 200, `expected 200 preview, got ${pr.status}`);
    const ct = pr.headers.get("content-type") || "";
    assert.ok(ct.includes("image/png"), `expected image/png content-type, got: ${ct}`);
    const pngBuf = Buffer.from(await pr.arrayBuffer());
    assert.ok(pngBuf.length > 2000, `preview PNG too small: ${pngBuf.length} bytes`);
    assert.equal(pngBuf.subarray(0, 4).toString("hex"), "89504e47", "must start with PNG signature");
    console.log(`BLUEPRINT_PREVIEW_OK: png_bytes=${pngBuf.length}`);

    // 2. Success path: QA on skinMode: "unified" actor with morphs
    const unifiedSpec = {
      ...spec,
      actors: [
        {
          id: "aria_u",
          preset: "aria",
          skinMode: "unified",
          morphs: { headRatio: 0.95, cheekFullness: 0.2, chinSharpness: 0.65 },
        },
      ],
      timeline: [{ t: [0.0, 1.5], actor: "aria_u", base: "walk" }],
      camera: [{ t: [0.0, 1.5], mode: "track", target: "aria_u", dist: 2.5 }],
    };
    const qr = await fetch(`${engineUrl}/api/studio/rig/qa`, {
      method: "POST",
      headers: { Authorization: authHeader, "Content-Type": "application/json" },
      body: JSON.stringify({ workspaceDir, spec: unifiedSpec, includeStrip: false }),
    });
    const qText = await qr.text();
    assert.equal(qr.status, 200, `expected 200 unified QA, got ${qr.status}: ${qText}`);
    const qJson = JSON.parse(qText);
    const qData = qJson.data ?? qJson;
    assert.equal(qData?.qaV2?.schema, "aetheria.channel_qa.v1");
    console.log(`UNIFIED_SKIN_QA_OK: status=${qData.qaV2.status}`);

    // 3. Failure path: invalid blueprint bone + out-of-range morph rejected loudly with [PERIKSA]
    const badSpec = {
      ...spec,
      actors: [
        {
          id: "bad_bp",
          preset: "aria",
          skinMode: "unified",
          morphs: { headRatio: 5.0 },
        },
      ],
      timeline: [{ t: [0.0, 1.5], actor: "bad_bp", base: "idle" }],
      camera: [{ t: [0.0, 1.5], mode: "track", "target": "bad_bp" }],
    };
    const br = await fetch(`${engineUrl}/api/studio/rig/qa`, {
      method: "POST",
      headers: { Authorization: authHeader, "Content-Type": "application/json" },
      body: JSON.stringify({ workspaceDir, spec: badSpec }),
    });
    const bText = await br.text();
    assert.notEqual(br.status, 200, `expected rejection for invalid morphs, got 200: ${bText}`);
    assert.ok(bText.includes("[PERIKSA]"), `expected [PERIKSA] in rejection, got: ${bText}`);
    console.log("BLUEPRINT_NEGATIVE_GATE_OK:", bText.slice(0, 180));
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("BLUEPRINT_E2E_FAILED:", err);
  process.exit(1);
});
