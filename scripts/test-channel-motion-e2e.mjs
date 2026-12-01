#!/usr/bin/env node
/**
 * Live-Engine E2E test for Prompt 22 M2 (`channelMotionPath` & `inlineChannelMotion`).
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

    fs.mkdirSync(path.join(workspaceDir, "motions"), { recursive: true });
    const waveMotion = {
      version: 1,
      id: "m4_wave",
      duration: 4.0,
      loop: false,
      customChannels: [
        { id: "wristFlickR", bone: "HandR", axis: "roll", min: -30, max: 30 },
      ],
      tracks: [
        { ch: "armR.raise", keys: [[0, 0.0], [0.6, 0.9, "in_out_cubic"], [3.2, 0.9], [4.0, 0.0, "in_out_cubic"]] },
        { ch: "armR.out", keys: [[0, 0.3]], osc: [{ amp: 0.28, hz: 1.8, env: [[0.6, 0], [0.9, 1], [3.0, 1], [3.3, 0]] }] },
        { ch: "armR.twist", follow: { of: "armR.out", lagSec: 0.1, gain: 0.5 } },
        { ch: "wristFlickR", follow: { of: "armR.out", lagSec: 0.08, gain: 30 } },
      ],
      events: [[0.5, "handRPose", "open"], [3.5, "handRPose", "relaxed"]],
    };
    fs.writeFileSync(path.join(workspaceDir, "motions", "wave.channel.json"), JSON.stringify(waveMotion));

    const baseSpec = {
      version: 1,
      mode: "3d-stickman",
      width: 540,
      height: 960,
      fps: 24,
      stage: { preset: "studio_putih" },
      actors: [{ id: "hero", preset: "aria", channelMotionPath: "motions/wave.channel.json" }],
      timeline: [{ t: [0.0, 4.0], actor: "hero", base: "idle" }],
      camera: [{ t: [0.0, 4.0], mode: "static", eyePos: [0, 0.9, 2.6], targetPos: [0, 0.85, 0], fov: 34 }],
    };
    fs.writeFileSync(path.join(workspaceDir, "rig-film.json"), JSON.stringify(baseSpec));

    const qr = await fetch(`${engineUrl}/api/studio/rig/qa`, {
      method: "POST",
      headers: { Authorization: authHeader, "Content-Type": "application/json" },
      body: JSON.stringify({ workspaceDir, spec: baseSpec, includeStrip: false }),
    });
    const qText = await qr.text();
    assert.equal(qr.status, 200, `expected 200 QA, got ${qr.status}: ${qText}`);
    assert.ok(qText.length <= 4096, `QA response too large: ${qText.length} bytes > 4096`);
    const qJson = JSON.parse(qText);
    const qaV2 = qJson?.data?.qaV2 ?? qJson?.qaV2;
    assert.equal(qaV2?.schema, "aetheria.channel_qa.v1", "expected qaV2 aetheria.channel_qa.v1");
    assert.equal(qaV2?.status, "pass", `expected clean wave pass, got ${JSON.stringify(qaV2?.issues)}`);
    assert.equal(qaV2?.channels?.length, 4, "expected 4 active channel metrics (3 Tier1 + 1 Tier2) in qaV2");
    assert.ok(qaV2?.channels?.some((c) => c.ch === "wristFlickR"), "expected Tier 2 wristFlickR metric in qaV2");
    console.log(`CHANNEL_MOTION_QA_OK: ${qText.length} bytes, qaV2.status=${qaV2.status}`);

    // Failure path: unknown channel via inlineChannelMotion must return loud [PERIKSA] without crash
    const badSpec = {
      ...baseSpec,
      actors: [{
        id: "hero",
        preset: "aria",
        inlineChannelMotion: { version: 1, id: "bad", duration: 2.0, tracks: [{ ch: "wingFlap", keys: [[0, 0.5]] }] },
      }],
    };
    const br = await fetch(`${engineUrl}/api/studio/rig/qa`, {
      method: "POST",
      headers: { Authorization: authHeader, "Content-Type": "application/json" },
      body: JSON.stringify({ workspaceDir, spec: badSpec, includeStrip: false }),
    });
    assert.ok(br.status >= 400 && br.status < 500, `expected 4xx on unknown channel, got ${br.status}`);
    const bText = await br.text();
    assert.ok(bText.includes("[PERIKSA]"), `expected [PERIKSA] in error: ${bText}`);
    console.log("UNKNOWN_CHANNEL_FAILURE_OK:", bText.slice(0, 140));

    // Failure path 2: unknown Tier 2 customChannels bone must also return loud [PERIKSA]
    const badBoneSpec = {
      ...baseSpec,
      actors: [{
        id: "hero",
        preset: "aria",
        inlineChannelMotion: {
          version: 1,
          id: "bad_bone",
          duration: 2.0,
          customChannels: [{ id: "wingL", bone: "WingBone", axis: "pitch", min: -20, max: 20 }],
          tracks: [{ ch: "wingL", keys: [[0, 10]] }],
        },
      }],
    };
    const b2 = await fetch(`${engineUrl}/api/studio/rig/qa`, {
      method: "POST",
      headers: { Authorization: authHeader, "Content-Type": "application/json" },
      body: JSON.stringify({ workspaceDir, spec: badBoneSpec, includeStrip: false }),
    });
    assert.ok(b2.status >= 400 && b2.status < 500, `expected 4xx on bad Tier 2 bone, got ${b2.status}`);
    const b2Text = await b2.text();
    assert.ok(b2Text.includes("[PERIKSA]"), `expected [PERIKSA] in Tier 2 bone error: ${b2Text}`);
    console.log("UNKNOWN_TIER2_BONE_FAILURE_OK:", b2Text.slice(0, 140));

    const hr2 = await fetch(`${engineUrl}/api/health`, { headers: { Authorization: authHeader } });
    assert.equal(hr2.status, 200);
    console.log("M2_CHANNEL_MOTION_E2E_PASSED");
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("M2_E2E_FAILED:", err);
  process.exit(1);
});
