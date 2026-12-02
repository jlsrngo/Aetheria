#!/usr/bin/env node
/**
 * Repeatable E2E API test for Cross-Domain Universal Motion Interpreter,
 * Render Envelope Parity, and Workspace Isolation (`AGENTS.md` §3.3).
 */

import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { startLiveStack } from "../e2e/live-stack.mjs";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, "..");

async function main() {
  const stack = await startLiveStack({ startWeb: false });
  const headers = {
    Authorization: stack.authHeader,
    "Content-Type": "application/json",
  };

  try {
    // 1. Health check
    const healthRes = await fetch(`${stack.engineUrl}/api/health`, {
      headers: { Authorization: stack.authHeader },
    });
    assert.equal(healthRes.status, 200);
    const healthJson = await healthRes.json();
    assert.equal(healthJson.healthy, true);

    // 2. Load complex multi-domain JSON example
    const examplePath = path.join(
      REPO_ROOT,
      "core",
      "aetheria-motion",
      "examples",
      "complex_multidomain.json",
    );
    const doc = JSON.parse(fs.readFileSync(examplePath, "utf8"));

    // 3. Positive validation
    const valOk = await fetch(`${stack.engineUrl}/api/studio/universal-motion/validate`, {
      method: "POST",
      headers,
      body: JSON.stringify({ doc }),
    });
    assert.equal(valOk.status, 200);
    const valJson = await valOk.json();
    assert.equal(valJson.ok, true);
    assert.ok(valJson.domains.includes("rig"));
    assert.ok(valJson.domains.includes("object"));
    assert.ok(valJson.domains.includes("camera"));
    assert.ok(valJson.domains.includes("text"));
    assert.ok(valJson.domains.includes("svg"));
    assert.ok(valJson.domains.includes("html2d"));
    assert.ok(valJson.domains.includes("effects"));

    // 4. Negative validation (invalid schema/negative duration + NaN/cycle must return HTTP 400 cleanly)
    const badRes = await fetch(`${stack.engineUrl}/api/studio/universal-motion/validate`, {
      method: "POST",
      headers,
      body: JSON.stringify({ doc: { schema: "invalid", duration: -2.0, fps: 0 } }),
    });
    assert.equal(badRes.status, 400);
    const badJson = await badRes.json();
    assert.equal(badJson.ok, false);
    assert.equal(typeof badJson.error, "string");
    assert.ok(badJson.error.length > 0);

    // 5. Evaluate snapshot at t=1.2
    const evalRes = await fetch(`${stack.engineUrl}/api/studio/universal-motion/evaluate`, {
      method: "POST",
      headers,
      body: JSON.stringify({ doc, t: 1.2 }),
    });
    assert.equal(evalRes.status, 200);
    const evalJson = await evalRes.json();
    assert.equal(evalJson.ok, true);
    assert.ok(evalJson.snapshot?.domains?.rig?.entities?.hero);
    assert.equal(evalJson.snapshot?.domains?.object?.entities?.cup?.attachedTo, "hero");

    // 6. Compile to isolated temporary workspace
    const compRes = await fetch(`${stack.engineUrl}/api/studio/universal-motion/compile`, {
      method: "POST",
      headers,
      body: JSON.stringify({
        workspaceDir: stack.workspaceDir,
        project: "um_e2e_test",
        doc,
        width: 540,
        height: 960,
      }),
    });
    assert.equal(compRes.status, 200);
    const compJson = await compRes.json();
    assert.equal(compJson.ok, true);
    const compiled = compJson.compiled;
    assert.ok(fs.existsSync(compiled.universalJsonPath));
    assert.ok(fs.existsSync(compiled.rigFilmPath));
    assert.ok(fs.existsSync(compiled.filmJsonPath));
    assert.ok(fs.existsSync(compiled.indexHtmlPath));
    assert.ok(fs.existsSync(compiled.scriptPath));

    // 7. Render progress & media envelope parity (Stage 4 fix for studioRenderJob & RenderQueuePanel)
    const progRes = await fetch(`${stack.engineUrl}/api/render-progress`, {
      headers: { Authorization: stack.authHeader },
    });
    assert.equal(progRes.status, 200);
    const progJson = await progRes.json();
    assert.equal(progJson.success, true);
    assert.ok(Array.isArray(progJson.data), "render-progress must include data[] for RenderQueuePanel");
    assert.ok(Array.isArray(progJson.jobs), "render-progress preserves legacy jobs[]");

    const dirParam = encodeURIComponent(stack.workspaceDir);
    const badRenderRes = await fetch(`${stack.engineUrl}/api/render-media?directory=${dirParam}`, {
      method: "POST",
      headers,
      body: JSON.stringify({ outputName: "../../escape.mp4", codec: "h264" }),
    });
    assert.equal(badRenderRes.status, 400);

    const renderRes = await fetch(`${stack.engineUrl}/api/render-media?directory=${dirParam}`, {
      method: "POST",
      headers,
      body: JSON.stringify({ compositionId: "HtmlMotionFilm", outputName: "um-smoke", codec: "h264" }),
    });
    assert.equal(renderRes.status, 200);
    const renderJson = await renderRes.json();
    assert.equal(renderJson.success, true);
    assert.equal(typeof renderJson.renderId, "string");
    assert.equal(renderJson.data?.renderId, renderJson.renderId, "POST /api/render-media must include data.renderId");

    // Verify engine stays healthy after all checks
    const healthAfter = await fetch(`${stack.engineUrl}/api/health`, {
      headers: { Authorization: stack.authHeader },
    });
    assert.equal(healthAfter.status, 200);

    console.log(JSON.stringify({ ok: true, e2e: "universal_motion_and_envelopes" }));
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("[test-universal-motion-e2e] FAILED:", err);
  process.exit(1);
});
