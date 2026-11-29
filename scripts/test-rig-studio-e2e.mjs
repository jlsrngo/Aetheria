#!/usr/bin/env node
/**
 * Live E2E test for Aetheria Rig 3D / 2.5D Engine Routes:
 *   - GET  /api/studio/rig/presets
 *   - GET  /api/studio/rig/preview (valid specPath + path-traversal rejection)
 *   - POST /api/studio/rig/preview (inline spec -> PNG bytes)
 *   - POST /api/studio/rig/render  (2s 640x360 @ 24fps MP4 via headless wgpu -> FFmpeg + ffprobe validation + invalid payload rejection)
 *
 * Runs strictly inside an isolated os.tmpdir() workspace via e2e/live-stack.mjs.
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
  return { ok: res.ok, status: res.status, buf, json, contentType: res.headers.get("content-type") || "" };
}

async function main() {
  const stack = await startLiveStack({ startWeb: false });
  try {
    const wsDir = stack.workspaceDir;

    // 1. Health check
    const health = await req(stack.engineUrl, "/api/health", { authHeader: stack.authHeader });
    assert.equal(health.status, 200);
    assert.equal(health.json?.healthy, true, "engine must report healthy: true");

    // 2. Presets endpoint
    const presets = await req(stack.engineUrl, "/api/studio/rig/presets", { authHeader: stack.authHeader });
    assert.equal(presets.status, 200, `presets failed: ${presets.buf.toString("utf8")}`);
    assert.ok(presets.json?.data?.characters?.length >= 6, "expected >= 6 character presets");
    assert.equal(presets.json?.data?.expressions?.length, 39, "expected 39 expressions");
    assert.ok(presets.json?.data?.demoSpec, "expected demoSpec");

    // 3. Write compact valid 2s rig-film.json in isolated temp workspace
    const spec = {
      version: 1,
      mode: "3d-stickman",
      width: 640,
      height: 360,
      fps: 24,
      stage: {
        preset: "taman_ghibli_sore",
        props: [{ id: "bench1", kind: "park_bench", pos: [0.9, 0.0, -0.2], seat_height: 0.28 }],
      },
      actors: [{ id: "kribo", preset: "kribo" }],
      timeline: [
        { t: [0.0, 1.0], actor: "kribo", base: "idle", upper: "wave", expr: "senang" },
        { t: [1.0, 2.0], actor: "kribo", base: "walk", move_to: [0.9, 0.0, 0.0], yaw: 90, yaw_to: 90, expr: "semangat" },
      ],
      camera: [{ t: [0.0, 2.0], mode: "track", target: "kribo", dist: 3.6, fov: 38 }],
    };
    fs.writeFileSync(path.join(wsDir, "rig-film.json"), JSON.stringify(spec, null, 2), "utf8");

    // 4. GET /api/studio/rig/preview with valid specPath -> valid PNG magic header
    const q = new URLSearchParams({
      workspaceDir: wsDir,
      specPath: "rig-film.json",
      t: "0.5",
      w: "320",
      h: "180",
    });
    const prevGet = await req(stack.engineUrl, `/api/studio/rig/preview?${q.toString()}`, {
      authHeader: stack.authHeader,
    });
    assert.equal(prevGet.status, 200, `GET preview failed: ${prevGet.buf.toString("utf8")}`);
    assert.ok(prevGet.contentType.includes("image/png"), `expected image/png, got ${prevGet.contentType}`);
    assert.deepEqual([...prevGet.buf.subarray(0, 4)], [0x89, 0x50, 0x4e, 0x47], "valid PNG signature");

    // 5. POST /api/studio/rig/preview with inline spec -> valid PNG
    const prevPost = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec, t: 1.4, w: 320, h: 180 },
    });
    assert.equal(prevPost.status, 200, `POST preview failed: ${prevPost.buf.toString("utf8")}`);
    assert.deepEqual([...prevPost.buf.subarray(0, 4)], [0x89, 0x50, 0x4e, 0x47], "valid POST PNG signature");

    // 6. POST /api/studio/rig/render -> valid H.264 MP4 verified by ffprobe
    const renderRes = await req(stack.engineUrl, "/api/studio/rig/render", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, specPath: "rig-film.json", outputName: "e2e-rig-smoke.mp4" },
    });
    assert.equal(renderRes.status, 200, `render failed: ${renderRes.buf.toString("utf8")}`);
    const outPath = renderRes.json?.data?.outputPath;
    assert.ok(outPath && fs.existsSync(outPath), `missing output MP4: ${outPath}`);
    assert.equal(renderRes.json?.data?.totalFrames, 48);

    const probe = spawnSync(
      "ffprobe",
      [
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream=codec_name,width,height,nb_frames",
        "-of",
        "json",
        outPath,
      ],
      { encoding: "utf8" }
    );
    assert.equal(probe.status, 0, `ffprobe failed: ${probe.stderr}`);
    const stream = JSON.parse(probe.stdout)?.streams?.[0];
    assert.equal(stream?.codec_name, "h264");
    assert.equal(stream?.width, 640);
    assert.equal(stream?.height, 360);
    assert.equal(Number(stream?.nb_frames), 48);

    // 7. Failure path 1: path traversal rejected cleanly (400)
    const badPathQ = new URLSearchParams({
      workspaceDir: wsDir,
      specPath: "../../../Windows/win.ini",
      t: "0",
    });
    const travRes = await req(stack.engineUrl, `/api/studio/rig/preview?${badPathQ.toString()}`, {
      authHeader: stack.authHeader,
    });
    assert.equal(travRes.status, 400, `expected 400 on path traversal, got ${travRes.status}`);
    assert.ok(travRes.json?.error, "expected clear error message on path traversal");

    // 8. Failure path 2: invalid empty-actors spec rejected cleanly (400)
    const badSpecRes = await req(stack.engineUrl, "/api/studio/rig/render", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: { version: 1, mode: "3d-stickman", width: 640, height: 360, fps: 24, actors: [] } },
    });
    assert.equal(badSpecRes.status, 400, `expected 400 on empty actors, got ${badSpecRes.status}`);
    assert.ok(badSpecRes.json?.error, "expected clear error message on invalid spec");

    // 8b. Mannequin pointers + manual_poses -> POST /api/studio/rig/spec, GET /api/studio/rig/spec, POST /api/studio/rig/joints
    const mannequinSpec = {
      version: 1,
      mode: "3d-stickman",
      width: 640,
      height: 360,
      fps: 24,
      stage: { preset: "studio_putih", props: [] },
      actors: [
        {
          id: "mannequin_1",
          preset: "mannequin",
          pointers: [{ id: "topi", label: "Slot Topi", bone: "Head", offset: [0, 0.25, 0] }],
          attachments: [],
          manual_poses: [{ t: 0.5, hand_r: [0.35, 1.25, 0.12] }],
        },
      ],
      timeline: [{ t: [0, 2.0], actor: "mannequin_1", base: "idle" }],
      camera: [{ t: [0, 2.0], mode: "static_track", target: "mannequin_1", dist: 3.1, fov: 38 }],
    };
    const saveSpecRes = await req(stack.engineUrl, "/api/studio/rig/spec", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, specPath: "mannequin-e2e.json", spec: mannequinSpec },
    });
    assert.equal(saveSpecRes.status, 200, `save spec failed: ${saveSpecRes.buf.toString("utf8")}`);
    assert.equal(saveSpecRes.json?.data?.saved, true);

    const loadSpecRes = await req(
      stack.engineUrl,
      `/api/studio/rig/spec?workspaceDir=${encodeURIComponent(wsDir)}&specPath=mannequin-e2e.json`,
      { authHeader: stack.authHeader }
    );
    assert.equal(loadSpecRes.status, 200);
    assert.equal(loadSpecRes.json?.data?.exists, true);
    assert.equal(loadSpecRes.json?.data?.spec?.actors?.[0]?.pointers?.[0]?.id, "topi");

    const jointsRes = await req(stack.engineUrl, "/api/studio/rig/joints", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: mannequinSpec, t: 0.5, w: 640, h: 360 },
    });
    assert.equal(jointsRes.status, 200, `joints failed: ${jointsRes.buf.toString("utf8")}`);
    const dots = jointsRes.json?.data?.actors?.[0]?.dots || [];
    assert.ok(dots.some((d) => d.id === "HandR" && d.draggable), "expected draggable HandR joint dot");
    assert.ok(dots.some((d) => d.id === "topi" && d.kind === "pointer"), "expected custom topi pointer dot");

    // Failure path 3: spec save path traversal blocked cleanly (400)
    const badSaveRes = await req(stack.engineUrl, "/api/studio/rig/spec", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, specPath: "../../outside.json", spec: mannequinSpec },
    });
    assert.equal(badSaveRes.status, 400, `expected 400 on spec path traversal, got ${badSaveRes.status}`);

    // 8b. Quantitative Motion QA endpoint (/api/studio/rig/qa) + contact-travel strip + path traversal block
    const qaRes = await req(stack.engineUrl, "/api/studio/rig/qa", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        specPath: "rig-film.json",
        writeStripPath: "output/e2e-qa-strip.png",
        stripCols: 4,
        stripRows: 1,
      },
    });
    assert.equal(qaRes.status, 200, `rig qa failed: ${qaRes.buf.toString("utf8")}`);
    const qaReport = qaRes.json?.data?.report;
    assert.equal(qaReport?.schema, "aetheria.rig_qa.v1");
    assert.notEqual(qaReport?.status, "fail", `unexpected QA fail: ${JSON.stringify(qaReport)}`);
    assert.equal(qaReport?.actors?.[0]?.contralateralWalkOk, true);
    assert.ok(qaReport?.actors?.[0]?.ikFootDriftMaxM < 0.008, "expected low foot drift");
    const qaStripFile = path.join(wsDir, "output", "e2e-qa-strip.png");
    assert.ok(fs.existsSync(qaStripFile), "expected QA travel strip PNG on disk");

    // Failure path 4: QA writeStripPath path traversal blocked (400)
    const badQaRes = await req(stack.engineUrl, "/api/studio/rig/qa", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, specPath: "rig-film.json", writeStripPath: "../../escape.png" },
    });
    assert.equal(badQaRes.status, 400, `expected 400 on QA strip traversal, got ${badQaRes.status}`);

    // 8c. video2dsprite pipeline (/api/studio/rig/sprite-ingest) + 2.5D SpriteClip live GPU preview + traversal guard
    const ingestRes = await req(stack.engineUrl, "/api/studio/rig/sprite-ingest", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        inputVideoPath: "output/e2e-rig-smoke.mp4",
        outputDir: "sprites/e2e-walk",
        clipName: "walk",
        mode: "loop",
        fps: 12,
        maxWidth: 160,
        minLoopFrames: 6,
      },
    });
    assert.equal(ingestRes.status, 200, `sprite ingest failed: ${ingestRes.buf.toString("utf8")}`);
    const spriteManifest = ingestRes.json?.data?.manifest;
    assert.equal(spriteManifest?.schema, "aetheria.sprite_clip.v1");
    assert.ok(spriteManifest?.frames?.length >= 6, "expected >= 6 packaged sprite frames");
    assert.ok(fs.existsSync(path.join(wsDir, "sprites", "e2e-walk", "review-sheet.png")));

    // Render a live 2.5D stage preview driven by the extracted SpriteClip actor!
    const spriteSceneSpec = {
      version: 1,
      mode: "2.5d-ghibli",
      width: 320,
      height: 180,
      fps: 24,
      stage: { preset: "taman_ghibli_sore", props: [] },
      actors: [
        {
          id: "hero2d",
          preset: "aria",
          sprite_clips: { walk: "sprites/e2e-walk" },
        },
      ],
      timeline: [{ t: [0, 2], actor: "hero2d", base: "walk", move_to: [1.0, 0, 0], yaw: 90, yaw_to: 90 }],
      camera: [{ t: [0, 2], mode: "track", target: "hero2d", dist: 3.2 }],
    };
    const spritePrev = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: spriteSceneSpec, t: 0.6, w: 320, h: 180 },
    });
    assert.equal(spritePrev.status, 200, `sprite actor preview failed: ${spritePrev.buf.toString("utf8")}`);
    assert.deepEqual([...spritePrev.buf.subarray(0, 4)], [0x89, 0x50, 0x4e, 0x47]);

    // Failure path 5: sprite-ingest path traversal blocked (400)
    const badIngestRes = await req(stack.engineUrl, "/api/studio/rig/sprite-ingest", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, inputVideoPath: "../../outside.mp4", outputDir: "sprites/bad" },
    });
    assert.equal(badIngestRes.status, 400, `expected 400 on sprite ingest traversal, got ${badIngestRes.status}`);

    // 8d. Real .glb / .vrm MToon anime model loading + anime_stepped_fps + traversal guard
    const modelsDir = path.join(wsDir, "models");
    fs.mkdirSync(modelsDir, { recursive: true });
    // Minimal spec-compliant binary GLB (single textured triangle)
    const posF32 = new Float32Array([-0.4, 0.0, 0.0, 0.4, 0.0, 0.0, 0.0, 1.5, 0.0]);
    const normF32 = new Float32Array([0, 0, 1, 0, 0, 1, 0, 0, 1]);
    const uvF32 = new Float32Array([0, 1, 1, 1, 0.5, 0]);
    const idxU16 = new Uint16Array([0, 1, 2, 0]);
    const binBuf = Buffer.concat([
      Buffer.from(posF32.buffer),
      Buffer.from(normF32.buffer),
      Buffer.from(uvF32.buffer),
      Buffer.from(idxU16.buffer),
    ]);
    const gltfObj = {
      asset: { version: "2.0" },
      scene: 0,
      scenes: [{ nodes: [0] }],
      nodes: [{ name: "Hips", mesh: 0 }],
      materials: [{ pbrMetallicRoughness: { baseColorFactor: [0.95, 0.82, 0.72, 1.0] } }],
      meshes: [{ primitives: [{ attributes: { POSITION: 0, NORMAL: 1, TEXCOORD_0: 2 }, indices: 3, material: 0 }] }],
      buffers: [{ byteLength: binBuf.length }],
      bufferViews: [
        { buffer: 0, byteOffset: 0, byteLength: 36 },
        { buffer: 0, byteOffset: 36, byteLength: 36 },
        { buffer: 0, byteOffset: 72, byteLength: 24 },
        { buffer: 0, byteOffset: 96, byteLength: 6 },
      ],
      accessors: [
        { bufferView: 0, componentType: 5126, count: 3, type: "VEC3", min: [-0.4, 0, 0], max: [0.4, 1.5, 0] },
        { bufferView: 1, componentType: 5126, count: 3, type: "VEC3" },
        { bufferView: 2, componentType: 5126, count: 3, type: "VEC2" },
        { bufferView: 3, componentType: 5123, count: 3, type: "SCALAR" },
      ],
    };
    let jsonBuf = Buffer.from(JSON.stringify(gltfObj), "utf8");
    while (jsonBuf.length % 4 !== 0) jsonBuf = Buffer.concat([jsonBuf, Buffer.from(" ")]);
    const glbHeader = Buffer.alloc(12);
    glbHeader.write("glTF", 0, 4, "ascii");
    glbHeader.writeUInt32LE(2, 4);
    glbHeader.writeUInt32LE(12 + 8 + jsonBuf.length + 8 + binBuf.length, 8);
    const jsonChunkHdr = Buffer.alloc(8);
    jsonChunkHdr.writeUInt32LE(jsonBuf.length, 0);
    jsonChunkHdr.write("JSON", 4, 4, "ascii");
    const binChunkHdr = Buffer.alloc(8);
    binChunkHdr.writeUInt32LE(binBuf.length, 0);
    binChunkHdr.write("BIN\0", 4, 4, "ascii");
    fs.writeFileSync(path.join(modelsDir, "e2e-hero.glb"), Buffer.concat([glbHeader, jsonChunkHdr, jsonBuf, binChunkHdr, binBuf]));

    const glbSpec = {
      version: 1,
      mode: "3d-stickman",
      width: 320,
      height: 180,
      fps: 24,
      anime_stepped_fps: 12,
      stage: { preset: "taman_ghibli_sore", props: [] },
      actors: [
        {
          id: "vrm_hero",
          preset: "aria",
          model_path: "models/e2e-hero.glb",
          manual_poses: [
            { t: 0.0, hand_r: [0.25, 0.85, 0.1], ease: "anime_snap" },
            { t: 0.6, hand_r: [0.35, 1.45, 0.15], ease: "anime_overshoot" },
          ],
        },
      ],
      timeline: [{ t: [0, 1], actor: "vrm_hero", base: "walk", move_to: [0.8, 0, 0], ease: "anime_snap", expr: "senang" }],
      camera: [{ t: [0, 1], mode: "track", target: "vrm_hero", dist: 3.2 }],
    };
    const glbPrev = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: glbSpec, t: 0.4, w: 320, h: 180 },
    });
    assert.equal(glbPrev.status, 200, `glb actor preview failed: ${glbPrev.buf.toString("utf8")}`);
    assert.deepEqual([...glbPrev.buf.subarray(0, 4)], [0x89, 0x50, 0x4e, 0x47]);

    // Failure path 6: model_path path traversal blocked (400)
    const badGlbRes = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        spec: { ...glbSpec, actors: [{ id: "bad", preset: "aria", model_path: "../../outside.vrm" }] },
        t: 0,
      },
    });
    assert.equal(badGlbRes.status, 400, `expected 400 on model_path traversal, got ${badGlbRes.status}`);

    // 9. Confirm engine remains healthy after error paths
    const healthAfter = await req(stack.engineUrl, "/api/health", { authHeader: stack.authHeader });
    assert.equal(healthAfter.json?.healthy, true);

    console.log(
      "[RIG_STUDIO_E2E_PASS]",
      JSON.stringify({
        characters: presets.json.data.characters.length,
        expressions: presets.json.data.expressions.length,
        previewPngBytes: prevGet.buf.length,
        renderMs: renderRes.json.data.renderMs,
        msPerFrame: Number(renderRes.json.data.msPerFrame.toFixed(2)),
        adapter: renderRes.json.data.adapter,
        pathTraversalBlocked: true,
        invalidSpecBlocked: true,
      })
    );
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("[RIG_STUDIO_E2E_FAIL]", err);
  process.exit(1);
});
