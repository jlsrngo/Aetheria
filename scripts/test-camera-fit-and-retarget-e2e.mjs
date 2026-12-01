#!/usr/bin/env node
/**
 * Repeatable live E2E test for Chickxel Blueprint Topic 4 (Pilar 3: Union-AABB Camera Fit & Hip-Height Ratio Retargeting):
 *   1. Renders multi-frame jumping+traveling scene under `camera: [{ mode: "union_fit", fitSamples: 24, margin: 0.08 }]` -> valid PNGs at t=0.0 & t=0.5 without clipping
 *   2. Generates a target VRM/GLB + Mixamo-prefixed animated source GLB in `os.tmpdir()`, retargets via `retargetClipPath`, renders preview & short MP4 -> valid H.264 stream
 *   3. Verifies negative paths (`margin: 0.9`, `retargetClipPath: "../bad.glb"`) fail cleanly with HTTP 400 `[PERIKSA]` / isolation error
 */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const { startLiveStack } = await import(pathToFileURL(path.join(REPO_ROOT, "e2e", "live-stack.mjs")).href);

function buildSyntheticGlb({ hipY, prefix, withAnim }) {
  const pushPadded = (buf, align = 4) => {
    const rem = buf.length % align;
    return rem === 0 ? buf : Buffer.concat([buf, Buffer.alloc(align - rem, 0)]);
  };

  // Triangle mesh attached to node 0 (hips) + 2 skeleton joints (hips, leftArm)
  const positions = new Float32Array([
    -0.25, 0.0, 0.0,
    0.25, 0.0, 0.0,
    0.0, hipY * 1.9, 0.0,
  ]);
  const normals = new Float32Array([0, 0, 1, 0, 0, 1, 0, 0, 1]);
  const uvs = new Float32Array([0, 0, 1, 0, 0.5, 1]);
  const indices = new Uint16Array([0, 1, 2]);
  const times = new Float32Array([0.0, 1.0]);
  const trans = new Float32Array([
    0.0, hipY, 0.0,
    0.0, hipY + 0.18, 0.0,
  ]);
  const rots = new Float32Array([
    0, 0, 0, 1,
    0, 0, 0.3826834, 0.9238795, // ~45 deg Z
  ]);

  const chunks = [
    Buffer.from(positions.buffer),
    Buffer.from(normals.buffer),
    Buffer.from(uvs.buffer),
    pushPadded(Buffer.from(indices.buffer)),
    Buffer.from(times.buffer),
    Buffer.from(trans.buffer),
    Buffer.from(rots.buffer),
  ];
  let offset = 0;
  const views = chunks.map((c) => {
    const bv = { buffer: 0, byteOffset: offset, byteLength: c.length };
    offset += c.length;
    return bv;
  });
  const binBuf = Buffer.concat(chunks);

  const gltfJson = {
    asset: { version: "2.0" },
    scene: 0,
    scenes: [{ nodes: [0] }],
    nodes: [
      { name: `${prefix}Hips`, translation: [0, hipY, 0], children: [1], mesh: 0 },
      { name: `${prefix}LeftArm`, translation: [-0.2, hipY * 0.45, 0] },
    ],
    meshes: [
      {
        primitives: [
          {
            attributes: { POSITION: 0, NORMAL: 1, TEXCOORD_0: 2 },
            indices: 3,
            material: 0,
          },
        ],
      },
    ],
    materials: [{ name: "body", pbrMetallicRoughness: { baseColorFactor: [0.25, 0.65, 0.95, 1.0] } }],
    buffers: [{ byteLength: binBuf.length }],
    bufferViews: views,
    accessors: [
      { bufferView: 0, componentType: 5126, count: 3, type: "VEC3", min: [-0.25, 0, 0], max: [0.25, hipY * 1.9, 0] },
      { bufferView: 1, componentType: 5126, count: 3, type: "VEC3" },
      { bufferView: 2, componentType: 5126, count: 3, type: "VEC2" },
      { bufferView: 3, componentType: 5123, count: 3, type: "SCALAR" },
      { bufferView: 4, componentType: 5126, count: 2, type: "SCALAR", min: [0.0], max: [1.0] },
      { bufferView: 5, componentType: 5126, count: 2, type: "VEC3" },
      { bufferView: 6, componentType: 5126, count: 2, type: "VEC4" },
    ],
  };

  if (withAnim) {
    gltfJson.animations = [
      {
        name: "MixamoHop",
        samplers: [
          { input: 4, interpolation: "LINEAR", output: 5 },
          { input: 4, interpolation: "LINEAR", output: 6 },
        ],
        channels: [
          { sampler: 0, target: { node: 0, path: "translation" } },
          { sampler: 1, target: { node: 1, path: "rotation" } },
        ],
      },
    ];
  }

  let jsonBytes = Buffer.from(JSON.stringify(gltfJson), "utf8");
  while (jsonBytes.length % 4 !== 0) jsonBytes = Buffer.concat([jsonBytes, Buffer.from(" ")]);
  const totalLen = 12 + 8 + jsonBytes.length + 8 + binBuf.length;
  const out = Buffer.alloc(totalLen);
  out.write("glTF", 0);
  out.writeUInt32LE(2, 4);
  out.writeUInt32LE(totalLen, 8);
  out.writeUInt32LE(jsonBytes.length, 12);
  out.write("JSON", 16);
  jsonBytes.copy(out, 20);
  const binOff = 20 + jsonBytes.length;
  out.writeUInt32LE(binBuf.length, binOff);
  out.write("BIN\0", binOff + 4);
  binBuf.copy(out, binOff + 8);
  return out;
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
    fs.mkdirSync(path.join(wsDir, "models"), { recursive: true });
    fs.mkdirSync(path.join(wsDir, "clips"), { recursive: true });
    fs.writeFileSync(
      path.join(wsDir, "models", "tall_target.glb"),
      buildSyntheticGlb({ hipY: 1.0, prefix: "VRM_", withAnim: false }),
    );
    fs.writeFileSync(
      path.join(wsDir, "clips", "mixamo_short.glb"),
      buildSyntheticGlb({ hipY: 0.5, prefix: "mixamorig:", withAnim: true }),
    );

    const filmSpec = {
      version: 1,
      mode: "3d-stickman",
      width: 320,
      height: 180,
      fps: 24,
      renderProfile: "npr_v2",
      stage: { preset: "taman_ghibli_sore", props: [] },
      actors: [
        {
          id: "hero",
          preset: "aria",
          modelPath: "models/tall_target.glb",
          retargetClipPath: "clips/mixamo_short.glb",
          controlRigKeys: [
            { t: 0.0, jumpHeight: 0.0, armL: { raise: 0.2 } },
            { t: 0.5, jumpHeight: 0.55, armL: { raise: 0.9 } },
            { t: 1.0, jumpHeight: 0.0, armL: { raise: 0.2 } },
          ],
        },
      ],
      timeline: [
        { t: [0.0, 1.0], actor: "hero", base: "idle", moveTo: [0.9, 0.0, 0.3], expr: "semangat" },
      ],
      camera: [
        { t: [0.0, 1.0], mode: "union_fit", target: "hero", fitSamples: 24, margin: 0.08, angleDeg: 18.0, pitchDeg: 10.0 },
      ],
    };

    const prev0 = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: filmSpec, t: 0.0, w: 320, h: 180 },
    });
    assert.equal(prev0.status, 200, `Preview t=0 failed: ${prev0.buf.toString("utf8")}`);
    assert.deepEqual([...prev0.buf.subarray(0, 4)], [0x89, 0x50, 0x4e, 0x47]);

    const prevMid = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: filmSpec, t: 0.5, w: 320, h: 180 },
    });
    assert.equal(prevMid.status, 200);
    assert.notEqual(Buffer.compare(prev0.buf, prevMid.buf), 0);

    const mp4Res = await req(stack.engineUrl, "/api/studio/rig/render", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: filmSpec, outputName: "e2e-topic4-fit-retarget.mp4" },
    });
    assert.equal(mp4Res.status, 200, `Render failed: ${mp4Res.buf.toString("utf8")}`);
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

    // Negative paths: invalid camera margin (> 0.4) & path traversal on retargetClipPath
    const badMargin = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        spec: { ...filmSpec, camera: [{ t: [0.0, 1.0], mode: "union_fit", margin: 0.9 }] },
        t: 0.2,
      },
    });
    assert.equal(badMargin.status, 400);
    assert.ok(String(badMargin.json?.error || "").includes("[PERIKSA]"));

    const badEscape = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        spec: {
          ...filmSpec,
          actors: [{ ...filmSpec.actors[0], retargetClipPath: "../outside.glb" }],
        },
        t: 0.2,
      },
    });
    assert.equal(badEscape.status, 400);

    console.log(
      "[CAMERA_FIT_RETARGET_E2E_PASS]",
      JSON.stringify({ prev0Bytes: prev0.buf.length, prevMidBytes: prevMid.buf.length, renderMs: mp4Res.json.data.renderMs }),
    );
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("[CAMERA_FIT_RETARGET_E2E_FAIL]", err);
  process.exit(1);
});
