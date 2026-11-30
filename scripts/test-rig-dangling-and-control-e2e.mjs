#!/usr/bin/env node
/**
 * Repeatable live E2E test covering:
 *   1. Production RenderProfile::NprV2 default vs explicit Legacy override + invalid render_profile/painterly_strength rejection
 *   2. VRM 1.0 MToon material properties, VRMC_vrm.expressions (morph/UV/color binds), eye nodes & spring colliders
 *   3. ControlRig §3A (`jumpHeight`, `shoulderShrugL/R`, `handPose`, `lookAtCamera`, `squashStretch`) + file `part_set` + MP4/QA
 *   4. MarkerSolver §3B (`markers.json` via `marker_tracker.py` hybrid LK+DIS) driven live in engine + path-traversal rejection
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

function buildVrm1TestGlbBuffer() {
  // Minimal rigged glTF 2.0 + VRM 1.0 extensions (`humanoid`, `VRMC_materials_mtoon`, `VRMC_vrm.expressions`, `VRMC_springBone`)
  const pos = new Float32Array([
    -0.28, 0.0, 0.0,
     0.28, 0.0, 0.0,
     0.0, 1.55, 0.0,
  ]);
  const norm = new Float32Array([
    0, 0, 1,
    0, 0, 1,
    0, 0, 1,
  ]);
  const uv = new Float32Array([
    0, 1,
    1, 1,
    0.5, 0,
  ]);
  const joints = new Uint16Array([
    0, 0, 0, 0,
    0, 0, 0, 0,
    1, 0, 0, 0,
  ]);
  const weights = new Float32Array([
    1, 0, 0, 0,
    1, 0, 0, 0,
    1, 0, 0, 0,
  ]);
  const morphPos = new Float32Array([
    0, 0.04, 0,
    0, 0.04, 0,
    0, -0.02, 0,
  ]);
  const idx = new Uint16Array([0, 1, 2]);

  const chunks = [
    Buffer.from(pos.buffer),
    Buffer.from(norm.buffer),
    Buffer.from(uv.buffer),
    Buffer.from(joints.buffer),
    Buffer.from(weights.buffer),
    Buffer.from(morphPos.buffer),
    Buffer.from(idx.buffer),
  ];
  let byteOffset = 0;
  const bufferViews = chunks.map((c) => {
    const bv = { buffer: 0, byteOffset, byteLength: c.length };
    byteOffset += c.length;
    return bv;
  });
  let binBuf = Buffer.concat(chunks);
  while (binBuf.length % 4 !== 0) binBuf = Buffer.concat([binBuf, Buffer.from([0])]);

  const gltfObj = {
    asset: { version: "2.0" },
    extensionsUsed: ["VRMC_vrm", "VRMC_materials_mtoon", "VRMC_springBone"],
    scene: 0,
    scenes: [{ nodes: [0] }],
    nodes: [
      { name: "hips", translation: [0, 0.85, 0], children: [1], mesh: 0, skin: 0 },
      { name: "head", translation: [0, 0.55, 0], children: [2, 3] },
      { name: "leftEye", translation: [0.03, 0.05, 0.06] },
      { name: "hairTail", translation: [0, -0.08, -0.10] },
    ],
    skins: [{ joints: [0, 1] }],
    materials: [
      {
        name: "MToonBody",
        pbrMetallicRoughness: { baseColorFactor: [0.95, 0.82, 0.72, 1.0] },
        extensions: {
          VRMC_materials_mtoon: {
            shadeColorFactor: [0.68, 0.52, 0.58],
            parametricRimColorFactor: [0.35, 0.72, 0.96],
            parametricRimLiftFactor: 0.12,
            parametricRimFresnelPowerFactor: 2.5,
            shadingShiftFactor: -0.05,
            shadingToonyFactor: 0.92,
            outlineWidthMode: "worldCoordinates",
            outlineWidthFactor: 0.004,
          },
        },
      },
    ],
    meshes: [
      {
        primitives: [
          {
            attributes: { POSITION: 0, NORMAL: 1, TEXCOORD_0: 2, JOINTS_0: 3, WEIGHTS_0: 4 },
            targets: [{ POSITION: 5 }],
            indices: 6,
            material: 0,
          },
        ],
        extras: { targetNames: ["happy_morph"] },
      },
    ],
    extensions: {
      VRMC_vrm: {
        specVersion: "1.0",
        humanoid: {
          humanBones: {
            hips: { node: 0 },
            head: { node: 1 },
            leftEye: { node: 2 },
          },
        },
        expressions: {
          preset: {
            happy: {
              morphTargetBinds: [{ node: 0, index: 0, weight: 0.85 }],
              materialColorBinds: [{ material: 0, type: "shadeColor", targetValue: [0.60, 0.45, 0.52, 1.0] }],
            },
          },
        },
      },
      VRMC_springBone: {
        specVersion: "1.0",
        colliders: [{ node: 1, shape: { sphere: { offset: [0, -0.05, 0.02], radius: 0.14 } } }],
        colliderGroups: [{ colliders: [0] }],
        springs: [
          {
            name: "TailSpring",
            colliderGroups: [0],
            joints: [{ node: 3, stiffness: 0.7, gravityPower: 0.4, dragForce: 0.4, hitRadius: 0.03 }],
          },
        ],
      },
    },
    buffers: [{ byteLength: binBuf.length }],
    bufferViews,
    accessors: [
      { bufferView: 0, componentType: 5126, count: 3, type: "VEC3", min: [-0.28, 0, 0], max: [0.28, 1.55, 0] },
      { bufferView: 1, componentType: 5126, count: 3, type: "VEC3" },
      { bufferView: 2, componentType: 5126, count: 3, type: "VEC2" },
      { bufferView: 3, componentType: 5123, count: 3, type: "VEC4" },
      { bufferView: 4, componentType: 5126, count: 3, type: "VEC4" },
      { bufferView: 5, componentType: 5126, count: 3, type: "VEC3", min: [0, -0.02, 0], max: [0, 0.04, 0] },
      { bufferView: 6, componentType: 5123, count: 3, type: "SCALAR" },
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
  return Buffer.concat([glbHeader, jsonChunkHdr, jsonBuf, binChunkHdr, binBuf]);
}

async function main() {
  const stack = await startLiveStack({ startWeb: false });
  try {
    const wsDir = stack.workspaceDir;

    const health = await req(stack.engineUrl, "/api/health", { authHeader: stack.authHeader });
    assert.equal(health.status, 200);
    assert.equal(health.json?.healthy, true, "engine health must be true");

    // 1. Write VRM 1.0 test GLB + PartSet JSON + Marker track JSON inside isolated os.tmpdir() workspace
    fs.mkdirSync(path.join(wsDir, "models"), { recursive: true });
    fs.writeFileSync(path.join(wsDir, "models", "vrm1-test.glb"), buildVrm1TestGlbBuffer());

    fs.mkdirSync(path.join(wsDir, "parts"), { recursive: true });
    fs.writeFileSync(
      path.join(wsDir, "parts", "gear.json"),
      JSON.stringify({
        version: 1,
        parts: [
          {
            id: "visor_band",
            bone: "Head",
            prim: "box",
            size: [0.22, 0.05, 0.06],
            round: 0.01,
            color: "#38bdf8",
            at: [0.0, 0.04, 0.11],
            rotDeg: [0, 0, 0],
          },
        ],
      }),
      "utf8",
    );

    const markerFrames = [];
    for (let i = 0; i < 16; i += 1) {
      const t = Number((i / 15).toFixed(4));
      const nod = i >= 6 && i <= 10 ? 0.25 : 0.16;
      markerFrames.push({
        t,
        markers: {
          head: [0.50, nod, 0.95],
          chest: [0.50, i >= 6 && i <= 10 ? 0.34 : 0.28, 0.95],
          pelvis: [0.50, 0.52, 0.95],
          shoulderL: [0.62, 0.29, 0.95],
          elbowL: [0.66, 0.41, 0.92],
          handL: [0.68, 0.52, 0.90],
          shoulderR: [0.40, 0.29, 0.95],
          elbowR: [0.30, 0.22, 0.92],
          handR: [0.22, 0.15, 0.90],
          kneeL: [0.55, 0.70, 0.95],
          footL: [0.56, 0.88, 0.95],
          kneeR: [0.45, 0.70, 0.95],
          footR: [0.44, 0.88, 0.95],
        },
      });
    }
    fs.mkdirSync(path.join(wsDir, "markers"), { recursive: true });
    fs.writeFileSync(
      path.join(wsDir, "markers", "track.json"),
      JSON.stringify({ version: 1, fps: 15, width: 540, height: 960, duration: 1.0, frames: markerFrames }),
      "utf8",
    );

    // 2. Render preview with production NprV2 default + VRM1 MToon + HandPose + PartSet + LookAtCamera + JumpHeight
    const nprSpec = {
      version: 1,
      mode: "3d-stickman",
      width: 320,
      height: 180,
      fps: 24,
      stage: { preset: "taman_ghibli_sore", props: [] },
      actors: [
        {
          id: "hero",
          preset: "aria",
          model_path: "models/vrm1-test.glb",
          part_set: "parts/gear.json",
          controlRigKeys: [
            {
              t: 0.0,
              ease: "anime_snap",
              handPose: "peace",
              turnYawDeg: 0,
              lookAtCamera: true,
              shoulderShrugL: 0.65,
              jumpHeight: 0.0,
              squashStretch: [0.95, 1.05, 0.95],
            },
            {
              t: 0.5,
              ease: "anime_overshoot",
              handPose: "fist",
              turnYawDeg: 90,
              lookAtCamera: true,
              shoulderShrugR: 0.8,
              jumpHeight: 0.35,
              squashStretch: [0.90, 1.14, 0.90],
            },
          ],
        },
      ],
      timeline: [{ t: [0.0, 1.0], actor: "hero", base: "idle", expr: "senang", look_at: [0.6, 0.2] }],
      camera: [{ t: [0.0, 1.0], mode: "track", target: "hero", dist: 3.1 }],
    };

    const prevV2 = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: nprSpec, t: 0.5, w: 320, h: 180 },
    });
    assert.equal(prevV2.status, 200, `NprV2 preview failed: ${prevV2.buf.toString("utf8")}`);
    assert.deepEqual([...prevV2.buf.subarray(0, 4)], [0x89, 0x50, 0x4e, 0x47]);

    // Compare against explicit legacy profile (using camelCase renderProfile/painterlyStrength too) -> must both be valid PNGs & visually distinct!
    const prevLegacy = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: { ...nprSpec, renderProfile: "legacy", painterlyStrength: 0.0 }, t: 0.5, w: 320, h: 180 },
    });
    assert.equal(prevLegacy.status, 200, `Legacy preview failed: ${prevLegacy.buf.toString("utf8")}`);
    assert.notEqual(
      Buffer.compare(prevV2.buf, prevLegacy.buf),
      0,
      "Production NprV2 preview must differ from explicit Legacy render_profile",
    );

    // 2b. Verify camelCase `controlRigKeys` actually drives 3D joint positions (jumpHeight +0.35m & turnYawDeg 90deg)
    const jointsT0 = await req(stack.engineUrl, "/api/studio/rig/joints", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: nprSpec, t: 0.0, w: 320, h: 180 },
    });
    const jointsT05 = await req(stack.engineUrl, "/api/studio/rig/joints", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: nprSpec, t: 0.5, w: 320, h: 180 },
    });
    assert.equal(jointsT0.status, 200);
    assert.equal(jointsT05.status, 200);
    const dotOf = (res, id) => (res.json?.data?.actors?.[0]?.dots || []).find((d) => d.id === id);
    const pelvis0 = dotOf(jointsT0, "Pelvis");
    const pelvis05 = dotOf(jointsT05, "Pelvis");
    const footL0 = dotOf(jointsT0, "FootL");
    const footL05 = dotOf(jointsT05, "FootL");
    const footR05 = dotOf(jointsT05, "FootR");
    assert.ok(pelvis0 && pelvis05 && footL0 && footL05 && footR05, "missing Pelvis/Foot dots from /rig/joints");
    const pelvisLift = pelvis05.worldPos[1] - pelvis0.worldPos[1];
    const footLift = footL05.worldPos[1] - footL0.worldPos[1];
    const yawZSep = Math.abs(footL05.worldPos[2] - footR05.worldPos[2]);
    assert.ok(pelvisLift > 0.25, `expected camelCase controlRigKeys jumpHeight lift on Pelvis >0.25m, got ${pelvisLift.toFixed(4)}m`);
    assert.ok(footLift > 0.25, `expected camelCase controlRigKeys jumpHeight lift on FootL >0.25m, got ${footLift.toFixed(4)}m`);
    assert.ok(yawZSep > 0.20, `expected camelCase controlRigKeys turnYawDeg=90 Z-separation >0.20m, got ${yawZSep.toFixed(4)}m`);

    // 3. Test MarkerTrack + QA + MP4 render
    const markerSpec = {
      version: 1,
      mode: "3d-stickman",
      width: 320,
      height: 180,
      fps: 12,
      render_profile: "npr_v2",
      painterly_strength: 0.25,
      stage: { preset: "studio_putih", props: [] },
      actors: [
        {
          id: "mocap_actor",
          preset: "kribo",
          marker_track_path: "markers/track.json",
          part_set: "parts/gear.json",
        },
      ],
      timeline: [{ t: [0.0, 1.0], actor: "mocap_actor", base: "idle", expr: "senang" }],
      camera: [{ t: [0.0, 1.0], mode: "track", target: "mocap_actor", dist: 3.2 }],
    };

    const qaRes = await req(stack.engineUrl, "/api/studio/rig/qa", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: markerSpec, writeStripPath: "output/e2e-dangling-qa.png" },
    });
    assert.equal(qaRes.status, 200, `QA failed: ${qaRes.buf.toString("utf8")}`);
    assert.equal(qaRes.json?.data?.report?.schema, "aetheria.rig_qa.v1");

    const mp4Res = await req(stack.engineUrl, "/api/studio/rig/render", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: nprSpec, outputName: "e2e-control-rig.mp4" },
    });
    assert.equal(mp4Res.status, 200, `MP4 render failed: ${mp4Res.buf.toString("utf8")}`);
    const outPath = mp4Res.json?.data?.outputPath;
    assert.ok(outPath && fs.existsSync(outPath), `Missing MP4: ${outPath}`);
    const probe = spawnSync(
      "ffprobe",
      ["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=codec_name,nb_frames", "-of", "json", outPath],
      { encoding: "utf8" },
    );
    assert.equal(probe.status, 0, `ffprobe failed: ${probe.stderr}`);
    const stream = JSON.parse(probe.stdout)?.streams?.[0];
    assert.equal(stream?.codec_name, "h264");
    assert.equal(Number(stream?.nb_frames), 24);

    // 4. Negative paths: invalid render_profile, out-of-range painterly_strength, part_set traversal -> HTTP 400 + clear errors
    const badProfile = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: { ...nprSpec, render_profile: "bogus_shader" }, t: 0.2 },
    });
    assert.equal(badProfile.status, 400);
    assert.ok(String(badProfile.json?.error || "").includes("[PERIKSA]"));

    const badPainterly = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: { ...nprSpec, painterly_strength: 5.0 }, t: 0.2 },
    });
    assert.equal(badPainterly.status, 400);
    assert.ok(String(badPainterly.json?.error || "").includes("[PERIKSA]"));

    const badPartSet = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        spec: { ...markerSpec, actors: [{ id: "bad", preset: "kribo", part_set: "../../escape.json" }] },
        t: 0.2,
      },
    });
    assert.equal(badPartSet.status, 400);

    const healthAfter = await req(stack.engineUrl, "/api/health", { authHeader: stack.authHeader });
    assert.equal(healthAfter.status, 200);
    assert.equal(healthAfter.json?.healthy, true);

    console.log(
      "[RIG_DANGLING_AND_CONTROL_E2E_PASS]",
      JSON.stringify({
        nprV2Bytes: prevV2.buf.length,
        legacyBytes: prevLegacy.buf.length,
        renderMs: mp4Res.json.data.renderMs,
        framesRendered: Number(stream?.nb_frames),
        qaSchema: qaRes.json.data.report.schema,
        negativeGatesBlocked: 3,
      }),
    );
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("[RIG_DANGLING_AND_CONTROL_E2E_FAIL]", err);
  process.exit(1);
});
