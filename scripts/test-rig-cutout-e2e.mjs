#!/usr/bin/env node
/**
 * Live API E2E test for 2.5D Cut-Out Puppet Pipeline (Phase 1):
 *   - POST /api/studio/rig/cutout-slice (key background, extract connected components, parts_grid.png)
 *   - POST /api/studio/rig/cutout-bind  (map parts -> 22-bone skeleton with DQS skin_bones + mirrorX -> cutout-rig.json)
 *   - POST /api/studio/rig/qa           (motion QA check with cutout_rig actor + mocap clip_id)
 *   - POST /api/studio/rig/preview      (GPU render PNG frame)
 *   - POST /api/studio/rig/render       (GPU -> FFmpeg H.264 MP4 export)
 *   - Failure paths: unauth (401), missing input image (400), path traversal (400), invalid BoneId (400)
 *
 * Uses isolated os.tmpdir() workspace via e2e/live-stack.mjs.
 */
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import zlib from "node:zlib";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const { startLiveStack } = await import(pathToFileURL(path.join(REPO_ROOT, "e2e", "live-stack.mjs")).href);

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c ^= buf[i];
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (c & 1 ? 0xedb88320 : 0);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const typeBuf = Buffer.from(type, "ascii");
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const body = Buffer.concat([typeBuf, data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body), 0);
  return Buffer.concat([len, body, crc]);
}

function encodeRgbaPng(width, height, rgba) {
  const sig = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8;
  ihdr[9] = 6; // RGBA
  const rowLen = width * 4 + 1;
  const raw = Buffer.alloc(rowLen * height);
  for (let y = 0; y < height; y++) {
    raw[y * rowLen] = 0;
    rgba.copy(raw, y * rowLen + 1, y * width * 4, (y + 1) * width * 4);
  }
  const idat = zlib.deflateSync(raw);
  return Buffer.concat([sig, pngChunk("IHDR", ihdr), pngChunk("IDAT", idat), pngChunk("IEND", Buffer.alloc(0))]);
}

function paintRect(rgba, w, x0, y0, x1, y1, [r, g, b, a]) {
  for (let y = y0; y < y1; y++) {
    for (let x = x0; x < x1; x++) {
      const i = (y * w + x) * 4;
      rgba[i] = r;
      rgba[i + 1] = g;
      rgba[i + 2] = b;
      rgba[i + 3] = a;
    }
  }
}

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

    // 1. Engine healthy
    const health = await req(stack.engineUrl, "/api/health", { authHeader: stack.authHeader });
    assert.equal(health.status, 200);
    assert.equal(health.json?.healthy, true);

    // 2. Failure path: unauthenticated slice blocked (401)
    const unauth = await req(stack.engineUrl, "/api/studio/rig/cutout-slice", {
      method: "POST",
      body: { workspaceDir: wsDir, inputImagePath: "x.png", outputDir: "out" },
    });
    assert.equal(unauth.status, 401, `Expected 401 without auth, got ${unauth.status}`);

    // 3. Create synthetic 4-part cut-out sheet on solid cream background inside isolated workspace
    const sw = 240;
    const sh = 200;
    const rgba = Buffer.alloc(sw * sh * 4);
    paintRect(rgba, sw, 0, 0, sw, sh, [247, 242, 224, 255]);
    paintRect(rgba, sw, 20, 15, 70, 65, [225, 175, 145, 255]); // #1 Head
    paintRect(rgba, sw, 95, 15, 155, 95, [55, 115, 110, 255]); // #2 Torso
    paintRect(rgba, sw, 180, 15, 215, 110, [210, 155, 120, 255]); // #3 Arm (DQS + mirror_x reuse!)
    paintRect(rgba, sw, 25, 115, 65, 185, [48, 86, 92, 255]); // #4 Leg

    const charDir = path.join(wsDir, "characters", "e2e_girl");
    fs.mkdirSync(charDir, { recursive: true });
    fs.writeFileSync(path.join(charDir, "sheet.png"), encodeRgbaPng(sw, sh, rgba));

    // 4. Happy path: POST /api/studio/rig/cutout-slice
    const sliceRes = await req(stack.engineUrl, "/api/studio/rig/cutout-slice", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        inputImagePath: "characters/e2e_girl/sheet.png",
        outputDir: "characters/e2e_girl",
      },
    });
    assert.equal(sliceRes.status, 200, `cutout-slice failed: ${sliceRes.buf.toString("utf8")}`);
    const manifest = sliceRes.json?.data?.manifest;
    assert.equal(manifest?.schema, "aetheria.cutout_slices.v1");
    assert.equal(manifest?.parts?.length, 4, `expected 4 parts, got ${manifest?.parts?.length}`);
    assert.ok(fs.existsSync(path.join(charDir, "parts_grid.png")), "expected parts_grid.png");
    assert.ok(fs.existsSync(path.join(charDir, "cutout-slices.json")), "expected cutout-slices.json");

    // 5. Failure paths: path traversal & missing input rejected cleanly (400)
    const travSlice = await req(stack.engineUrl, "/api/studio/rig/cutout-slice", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        inputImagePath: "../../outside.png",
        outputDir: "characters/e2e_girl",
      },
    });
    assert.equal(travSlice.status, 400, `Expected 400 on traversal, got ${travSlice.status}`);

    const missSlice = await req(stack.engineUrl, "/api/studio/rig/cutout-slice", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        inputImagePath: "characters/e2e_girl/nonexistent.png",
        outputDir: "characters/e2e_girl",
      },
    });
    assert.equal(missSlice.status, 400, `Expected 400 on missing image, got ${missSlice.status}`);

    // 6. Happy path: POST /api/studio/rig/cutout-bind (map + DQS skinBones + mirrored twin reuse)
    const bindRes = await req(stack.engineUrl, "/api/studio/rig/cutout-bind", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        characterDir: "characters/e2e_girl",
        name: "e2e_girl",
        proportions: "anime",
        view: "front",
        bindings: [
          { part: "1", target: "Head" },
          { part: "2", target: "SpineUpper" },
          { part: "3", target: "UpperArmL", skinBones: ["UpperArmL", "ForeArmL"], id: "arm_l" },
          { part: "3", target: "UpperArmR", skinBones: ["UpperArmR", "ForeArmR"], mirrorX: true, id: "arm_r" },
          { part: "4", target: "ThighL", skinBones: ["ThighL", "ShinL"], id: "leg_l" },
          { part: "4", target: "ThighR", skinBones: ["ThighR", "ShinR"], mirrorX: true, id: "leg_r" },
        ],
      },
    });
    assert.equal(bindRes.status, 200, `cutout-bind failed: ${bindRes.buf.toString("utf8")}`);
    assert.equal(bindRes.json?.data?.rig?.views?.front?.length, 6);
    assert.ok(fs.existsSync(path.join(charDir, "cutout-rig.json")), "expected cutout-rig.json");

    // 7. Failure path: invalid BoneId rejected (400)
    const badBind = await req(stack.engineUrl, "/api/studio/rig/cutout-bind", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        characterDir: "characters/e2e_girl",
        bindings: { "1": "UnknownAlienTentacle" },
      },
    });
    assert.equal(badBind.status, 400, `Expected 400 on invalid bone target, got ${badBind.status}`);

    // 8. Happy path: QA + Preview + GPU Render MP4 with `actors[].cutout_rig`
    const filmSpec = {
      version: 1,
      mode: "2.5d-ghibli",
      width: 360,
      height: 640,
      fps: 24,
      anime_stepped_fps: 12,
      stage: { preset: "studio_putih", props: [] },
      actors: [
        {
          id: "girl",
          preset: "aria",
          cutout_rig: "characters/e2e_girl/cutout-rig.json",
          start_pos: [0, 0, 0],
          start_yaw: 10,
        },
      ],
      timeline: [
        { t: [0.0, 0.8], actor: "girl", base: "idle", upper: "wave", expr: "senang" },
        { t: [0.8, 1.8], actor: "girl", base: "walk", move_to: [0.25, 0, 0.3], yaw_to: 20, expr: "semangat" },
      ],
      camera: [{ t: [0.0, 1.8], mode: "track", target: "girl", dist: 2.7, height: 0.92, angle_deg: 14, fov: 38 }],
    };

    const qaRes = await req(stack.engineUrl, "/api/studio/rig/qa", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: filmSpec },
    });
    assert.equal(qaRes.status, 200, `QA failed: ${qaRes.buf.toString("utf8")}`);
    assert.equal(qaRes.json?.data?.report?.schema, "aetheria.rig_qa.v1");

    const prevRes = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: filmSpec, t: 0.4, w: 270, h: 480 },
    });
    assert.equal(prevRes.status, 200, `Preview failed: ${prevRes.buf.toString("utf8")}`);
    assert.deepEqual([...prevRes.buf.subarray(0, 4)], [0x89, 0x50, 0x4e, 0x47]);

    const renderRes = await req(stack.engineUrl, "/api/studio/rig/render", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: filmSpec, outputName: "e2e-cutout.mp4" },
    });
    assert.equal(renderRes.status, 200, `Render failed: ${renderRes.buf.toString("utf8")}`);
    const mp4Path = renderRes.json?.data?.outputPath;
    assert.ok(mp4Path && fs.existsSync(mp4Path), "expected MP4 output on disk");
    const stat = fs.statSync(mp4Path);
    assert.ok(stat.size > 4000, `Rendered MP4 too small: ${stat.size} bytes`);

    // 9. Confirm traversal via actors[].cutout_rig rejected cleanly (400)
    const travSpec = {
      ...filmSpec,
      actors: [{ id: "bad", preset: "aria", cutout_rig: "../../escape/cutout-rig.json" }],
    };
    const travPrev = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: travSpec, t: 0 },
    });
    assert.equal(travPrev.status, 400, `Expected 400 on cutout_rig traversal, got ${travPrev.status}`);

    const healthAfter = await req(stack.engineUrl, "/api/health", { authHeader: stack.authHeader });
    assert.equal(healthAfter.json?.healthy, true, "Engine must remain healthy after error paths");

    console.log(
      "[RIG_CUTOUT_E2E_PASS]",
      JSON.stringify({
        partsSliced: manifest.parts.length,
        boundLayers: 6,
        renderBytes: stat.size,
        renderMs: renderRes.json?.data?.renderMs,
        adapter: renderRes.json?.data?.adapter,
      }),
    );
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("[RIG_CUTOUT_E2E_FAIL]", err);
  process.exit(1);
});
