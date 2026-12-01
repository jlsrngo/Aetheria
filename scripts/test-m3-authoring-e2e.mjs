#!/usr/bin/env node
/**
 * Live-Engine E2E test for Prompt 20 & 21 M3 (AGENTS.md §3.3).
 * Reuses `e2e/live-stack.mjs` (`startLiveStack({ startWeb: false })`) against the freshly built
 * debug engine in an isolated `os.tmpdir()` workspace.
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

    // 1. Health check
    const hr = await fetch(`${engineUrl}/api/health`, { headers: { Authorization: authHeader } });
    assert.equal(hr.status, 200);
    const hj = await hr.json();
    assert.equal(hj?.healthy, true, "GET /api/health must return healthy: true");
    console.log("HEALTH_OK:", JSON.stringify(hj));

    // 2. Success path: data-generated presets catalog (includes joy_dance & >= 8 characters)
    const pr = await fetch(`${engineUrl}/api/studio/rig/presets`, { headers: { Authorization: authHeader } });
    assert.equal(pr.status, 200);
    const pj = await pr.json();
    const data = pj.data ?? pj;
    assert.ok(Array.isArray(data.characters) && data.characters.length >= 8, "expected >= 8 characters");
    assert.ok(Array.isArray(data.actionsBase) && data.actionsBase.includes("joy_dance"), "actionsBase must include joy_dance");
    console.log(`PRESETS_OK: ${data.characters.length} characters, ${data.actionsBase.length} actionsBase`);

    // 3. Success path: valid rig-film.json -> POST /api/studio/rig/qa (JSON <= 4 KiB G6)
    const goodSpec = {
      version: 1,
      mode: "3d-stickman",
      width: 540,
      height: 960,
      fps: 24,
      stage: { preset: "studio_putih" },
      actors: [{ id: "hero", preset: "aria" }],
      timeline: [{ t: [0.0, 2.0], actor: "hero", base: "idle" }],
      camera: [{ t: [0.0, 2.0], mode: "static", eyePos: [0, 0.9, 2.6], targetPos: [0, 0.85, 0], fov: 34 }],
    };
    fs.writeFileSync(path.join(workspaceDir, "rig-film.json"), JSON.stringify(goodSpec, null, 2));
    const qr = await fetch(`${engineUrl}/api/studio/rig/qa`, {
      method: "POST",
      headers: { Authorization: authHeader, "Content-Type": "application/json" },
      body: JSON.stringify({ workspaceDir, spec: goodSpec, includeStrip: false }),
    });
    const qText = await qr.text();
    assert.equal(qr.status, 200, `expected 200 QA, got ${qr.status}: ${qText}`);
    assert.ok(qText.length <= 4096, `G6: QA JSON response ${qText.length} bytes > 4096`);
    console.log(`QA_SUCCESS_OK: ${qText.length} bytes`);

    // 4. Failure path: unknown preset -> loud [PERIKSA] error, engine stays healthy
    const badSpec = { ...goodSpec, actors: [{ id: "hero", preset: "alien_unknown_xyz" }] };
    const br = await fetch(`${engineUrl}/api/studio/rig/qa`, {
      method: "POST",
      headers: { Authorization: authHeader, "Content-Type": "application/json" },
      body: JSON.stringify({ workspaceDir, spec: badSpec, includeStrip: false }),
    });
    const bText = await br.text();
    assert.ok(!br.ok && bText.includes("[PERIKSA]"), `expected [PERIKSA] error, got ${br.status}: ${bText}`);
    console.log("FAILURE_PATH_OK:", bText.slice(0, 140));

    // Confirm engine still healthy after failure path
    const hr2 = await fetch(`${engineUrl}/api/health`, { headers: { Authorization: authHeader } });
    assert.equal(hr2.status, 200);
    console.log("M3_E2E_ALL_PASSED");
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("M3_E2E_FAILED:", err);
  process.exit(1);
});
