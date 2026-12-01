#!/usr/bin/env node
/**
 * Live-Engine E2E test for Universal Motion JSON (timed PropSpec + attachTo + layerMode overlay + focusTarget/reachProp + strict [PERIKSA] failure path).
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

    const spec = {
      version: 1,
      mode: "3d-stickman",
      width: 540,
      height: 960,
      fps: 24,
      stage: {
        preset: "studio_putih",
        props: [
          {
            id: "cup_1",
            kind: "crate",
            pos: [0.18, 0.96, 0.55],
            scale: 0.20,
            seatHeight: 0.06,
            keys: [
              { t: 0.0, pos: [0.18, 0.96, 0.55], ease: "linear" },
              { t: 2.0, pos: [0.18, 1.04, 0.65], pathPoints: [[0.22, 1.02, 0.60]], ease: "in_out_cubic" },
            ],
            attachTo: { actor: "hero", bone: "HandR", offset: [0.0, 0.04, 0.04], fromT: 1.2, toT: 2.0 },
          },
        ],
      },
      actors: [
        {
          id: "hero",
          preset: "aria",
          inlineChannelMotion: {
            version: 1,
            id: "walk_head_turn",
            duration: 2.0,
            layerMode: "overlay",
            tracks: [{ ch: "headYaw", keys: [[0, -15], [1, 20], [2, 0]] }],
            events: [[0.0, "handRPose", "grip"]],
          },
        },
      ],
      timeline: [
        { t: [0.0, 1.0], actor: "hero", base: "walk", moveTo: [0.0, 0.0, 0.35], yaw: 0, yawTo: 0, focusTarget: "cup_1" },
        { t: [1.0, 2.0], actor: "hero", base: "idle", yaw: 0, yawTo: 0, focusTarget: "cup_1", reachProp: "cup_1", reachHand: "right" },
      ],
      camera: [{ t: [0.0, 2.0], mode: "orbit", target: "cup_1", dist: 2.2, distTo: 2.8, ease: "in_out_cubic" }],
    };
    fs.writeFileSync(path.join(workspaceDir, "rig-film.json"), JSON.stringify(spec));

    const qr = await fetch(`${engineUrl}/api/studio/rig/qa`, {
      method: "POST",
      headers: { Authorization: authHeader, "Content-Type": "application/json" },
      body: JSON.stringify({ workspaceDir, spec, includeStrip: false }),
    });
    const qText = await qr.text();
    assert.equal(qr.status, 200, `expected 200 QA, got ${qr.status}: ${qText}`);
    const qJson = JSON.parse(qText);
    const data = qJson.data ?? qJson;
    assert.equal(data?.qaV2?.schema, "aetheria.channel_qa.v1");
    assert.equal(data?.qaV2?.feet?.clampFrames, 0, `expected 0 clampFrames on reachable prop, got ${JSON.stringify(data?.qaV2)}`);
    console.log(`UNIVERSAL_MOTION_QA_OK: ${qText.length} bytes, status=${data.qaV2.status}`);

    // Verify controlRigLayerMode: "overlay" layers armL raise cleanly over walk beat via live engine
    const crOvSpec = {
      ...spec,
      actors: [{
        id: "hero",
        preset: "aria",
        controlRigLayerMode: "overlay",
        controlRigKeys: [
          { t: 0.0, armL: { raise: 0.65 } },
          { t: 2.0, armL: { raise: 0.65 } },
        ],
      }],
    };
    const crRes = await fetch(`${engineUrl}/api/studio/rig/qa`, {
      method: "POST",
      headers: { Authorization: authHeader, "Content-Type": "application/json" },
      body: JSON.stringify({ workspaceDir, spec: crOvSpec, includeStrip: false }),
    });
    assert.equal(crRes.status, 200, `expected 200 for controlRigLayerMode overlay, got ${crRes.status}`);
    console.log("CONTROL_RIG_OVERLAY_OK");

    // Failure path: missing focusTarget prop must fail loudly with [PERIKSA] and keep engine healthy
    const badSpec = {
      ...spec,
      timeline: [{ t: [0.0, 2.0], actor: "hero", base: "idle", focusTarget: "missing_prop_xyz" }],
    };
    const br = await fetch(`${engineUrl}/api/studio/rig/qa`, {
      method: "POST",
      headers: { Authorization: authHeader, "Content-Type": "application/json" },
      body: JSON.stringify({ workspaceDir, spec: badSpec, includeStrip: false }),
    });
    assert.ok(br.status >= 400 && br.status < 500, `expected 4xx on missing target, got ${br.status}`);
    const bText = await br.text();
    assert.ok(bText.includes("[PERIKSA]"), `expected [PERIKSA] in error: ${bText}`);
    console.log("UNIVERSAL_MOTION_FAILURE_OK:", bText.slice(0, 120));

    const hr2 = await fetch(`${engineUrl}/api/health`, { headers: { Authorization: authHeader } });
    assert.equal(hr2.status, 200);
    console.log("UNIVERSAL_MOTION_E2E_PASSED");
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("UNIVERSAL_MOTION_E2E_FAILED:", err);
  process.exit(1);
});
