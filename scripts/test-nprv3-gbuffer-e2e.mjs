#!/usr/bin/env node
/**
 * Repeatable live E2E test for Chickxel Blueprint Topic 3 (Pilar 2: NprV3 5-Tier G-Buffer Outline + Medoid SSAA):
 *   1. Renders 360-deg turnaround keyframes with `renderProfile: "npr_v3"` vs `"npr_v2"` -> valid distinct PNGs
 *   2. Renders short MP4 under `renderProfile: "npr_v3"` and verifies valid H.264 stream
 *   3. Verifies negative path (`renderProfile: "invalid_v9"`) fails cleanly with `[PERIKSA]` HTTP 400
 */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const { startLiveStack } = await import(pathToFileURL(path.join(REPO_ROOT, "e2e", "live-stack.mjs")).href);

async function req(baseUrl, urlPath, { method = "GET", authHeader, body } = {}) {
  const headers = {};
  if (authHeader) headers.Authorization = authHeader;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const res = await fetch(`${baseUrl}${urlPath}`, {
    method,
    headers,
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  const buf = Buffer.from(await res.arrayBuffer());
  let json = null;
  try {
    json = JSON.parse(buf.toString("utf8"));
  } catch {}
  return { ok: res.ok, status: res.status, buf, json };
}

async function main() {
  const stack = await startLiveStack({ startWeb: false });
  try {
    const wsDir = stack.workspaceDir;
    const baseSpec = {
      version: 1,
      mode: "3d-stickman",
      width: 320,
      height: 180,
      fps: 24,
      renderProfile: "npr_v3",
      painterlyStrength: 0.22,
      stage: { preset: "taman_ghibli_sore", props: [] },
      actors: [
        {
          id: "aria",
          preset: "aria",
          controlRigKeys: [
            { t: 0.0, turnYawDeg: 0, armL: { raise: 0.7, forward: 0.3 } },
            { t: 0.5, turnYawDeg: 180, armL: { raise: 0.85, forward: 0.2 } },
            { t: 1.0, turnYawDeg: 360, armL: { raise: 0.7, forward: 0.3 } },
          ],
        },
      ],
      timeline: [{ t: [0.0, 1.0], actor: "aria", base: "idle", expr: "semangat" }],
      camera: [{ t: [0.0, 1.0], mode: "track", target: "aria", dist: 2.8 }],
    };

    const v3Prev = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: baseSpec, t: 0.5, w: 320, h: 180 },
    });
    assert.equal(v3Prev.status, 200, `NprV3 preview failed: ${v3Prev.buf.toString("utf8")}`);
    assert.deepEqual([...v3Prev.buf.subarray(0, 4)], [0x89, 0x50, 0x4e, 0x47]);

    const v2Prev = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: { ...baseSpec, renderProfile: "npr_v2" }, t: 0.5, w: 320, h: 180 },
    });
    assert.equal(v2Prev.status, 200);
    assert.notEqual(
      Buffer.compare(v3Prev.buf, v2Prev.buf),
      0,
      "NprV3 G-Buffer outline render must differ visibly from NprV2",
    );

    const mp4Res = await req(stack.engineUrl, "/api/studio/rig/render", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: baseSpec, outputName: "e2e-nprv3-360.mp4" },
    });
    assert.equal(mp4Res.status, 200, `NprV3 render failed: ${mp4Res.buf.toString("utf8")}`);
    const outPath = mp4Res.json?.data?.outputPath;
    assert.ok(outPath && fs.existsSync(outPath), `Missing MP4: ${outPath}`);
    const probe = spawnSync(
      "ffprobe",
      ["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=codec_name,nb_frames", "-of", "json", outPath],
      { encoding: "utf8" },
    );
    assert.equal(probe.status, 0);
    const stream = JSON.parse(probe.stdout)?.streams?.[0];
    assert.equal(stream?.codec_name, "h264");
    assert.equal(Number(stream?.nb_frames), 24);

    // Negative path
    const badRes = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: { ...baseSpec, renderProfile: "invalid_v9" }, t: 0.2 },
    });
    assert.equal(badRes.status, 400);
    assert.ok(String(badRes.json?.error || "").includes("[PERIKSA]"));

    console.log(
      "[NPRV3_GBUFFER_E2E_PASS]",
      JSON.stringify({ v3Bytes: v3Prev.buf.length, v2Bytes: v2Prev.buf.length, renderMs: mp4Res.json.data.renderMs }),
    );
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("[NPRV3_GBUFFER_E2E_FAIL]", err);
  process.exit(1);
});
