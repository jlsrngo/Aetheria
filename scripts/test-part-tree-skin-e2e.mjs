#!/usr/bin/env node
/**
 * Repeatable live E2E test for Chickxel Blueprint Topic 5 (Pilar 4: Part-Tree + SkinPreset + Single-Pass PaletteSwap):
 *   1. Creates synthetic 2.5D Cut-Out character parts + `cutout-rig.json` with hierarchical `partTree`, `skins`, and `skinPresets`
 *   2. Renders beat 1 (`skinPreset: "default_look"`) vs beat 2 (`skinPreset: "cyber_swap"` with single-pass red<->blue OKLab swap) -> distinct PNGs
 *   3. Renders short 24fps MP4 across skin-swap beat -> valid H.264 stream
 *   4. Verifies negative paths (`skinPreset: "nonexistent"`, cyclic `partTree`) return `[PERIKSA]` HTTP 400
 */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { pathToFileURL } from "node:url";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const { startLiveStack } = await import(pathToFileURL(path.join(REPO_ROOT, "e2e", "live-stack.mjs")).href);

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c ^= buf[i];
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
  }
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const typeBuf = Buffer.from(type, "ascii");
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(Buffer.concat([typeBuf, data])), 0);
  return Buffer.concat([len, typeBuf, data, crcBuf]);
}

function makeSolidTwoTonePng(w, h, topRgba, botRgba) {
  const rows = Buffer.alloc(h * (1 + w * 4));
  for (let y = 0; y < h; y++) {
    const rowStart = y * (1 + w * 4);
    rows[rowStart] = 0;
    const c = y < h / 2 ? topRgba : botRgba;
    for (let x = 0; x < w; x++) {
      const p = rowStart + 1 + x * 4;
      rows[p] = c[0];
      rows[p + 1] = c[1];
      rows[p + 2] = c[2];
      rows[p + 3] = c[3];
    }
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    pngChunk("IHDR", ihdr),
    pngChunk("IDAT", zlib.deflateSync(rows)),
    pngChunk("IEND", Buffer.alloc(0)),
  ]);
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
    const charDir = path.join(wsDir, "characters", "cyra");
    const partsDir = path.join(charDir, "parts");
    fs.mkdirSync(partsDir, { recursive: true });
    fs.writeFileSync(path.join(partsDir, "body.png"), makeSolidTwoTonePng(48, 64, [240, 64, 64, 255], [48, 128, 224, 255]));
    fs.writeFileSync(path.join(partsDir, "head.png"), makeSolidTwoTonePng(48, 48, [245, 210, 180, 255], [240, 64, 64, 255]));
    fs.writeFileSync(path.join(partsDir, "head_cyber.png"), makeSolidTwoTonePng(48, 48, [30, 200, 240, 255], [250, 230, 40, 255]));

    const cutoutSpec = {
      schema: "aetheria.cutout_rig.v1",
      name: "cyra",
      proportions: "anime",
      views: {
        front: [
          { id: "torso", slot: "body", image: "parts/body.png", target: "SpineUpper" },
          { id: "head_slot", slot: "head", image: "parts/head.png", target: "Head" },
        ],
      },
      partTree: [
        { id: "torso", bone: "SpineUpper", zOrder: 0, visible: true },
        { id: "head_slot", parent: "torso", slot: "head", bone: "Head", localOffset: [0, 0.02, 0], zOrder: 2, visible: true },
      ],
      skins: [
        {
          id: "cyber_head",
          label: "Cyber Helmet",
          overrides: [{ slot: "head", image: "parts/head_cyber.png", zOrder: 12 }],
        },
      ],
      skinPresets: [
        { id: "default_look", label: "Default", skins: [] },
        {
          id: "cyber_swap",
          label: "Cyber Cross-Swap",
          skins: ["cyber_head"],
          paletteSwap: {
            entries: [
              { from: "#f04040", to: "#3080e0", tolerance: 0.06, preserveLuma: true },
              { from: "#3080e0", to: "#f04040", tolerance: 0.06, preserveLuma: false },
            ],
          },
        },
      ],
    };
    fs.writeFileSync(path.join(charDir, "cutout-rig.json"), JSON.stringify(cutoutSpec, null, 2));

    const filmSpec = {
      version: 1,
      mode: "2.5d-cutout",
      width: 320,
      height: 180,
      fps: 24,
      renderProfile: "npr_v2",
      stage: { preset: "taman_ghibli_sore", props: [] },
      actors: [
        {
          id: "cyra",
          preset: "aria",
          cutoutRig: "characters/cyra/cutout-rig.json",
          skinPreset: "default_look",
        },
      ],
      timeline: [
        { t: [0.0, 0.5], actor: "cyra", base: "idle", skinPreset: "default_look" },
        { t: [0.5, 1.0], actor: "cyra", base: "wave", skinPreset: "cyber_swap" },
      ],
      camera: [{ t: [0.0, 1.0], mode: "track", target: "cyra", dist: 2.5 }],
    };

    const prevDefault = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: filmSpec, t: 0.25, w: 320, h: 180 },
    });
    assert.equal(prevDefault.status, 200, `Default skin preview failed: ${prevDefault.buf.toString("utf8")}`);
    assert.deepEqual([...prevDefault.buf.subarray(0, 4)], [0x89, 0x50, 0x4e, 0x47]);

    const prevCyber = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: filmSpec, t: 0.75, w: 320, h: 180 },
    });
    assert.equal(prevCyber.status, 200);
    assert.notEqual(
      Buffer.compare(prevDefault.buf, prevCyber.buf),
      0,
      "SkinPreset + single-pass PaletteSwap beat must alter rendered pixels visibly",
    );

    const mp4Res = await req(stack.engineUrl, "/api/studio/rig/render", {
      method: "POST",
      authHeader: stack.authHeader,
      body: { workspaceDir: wsDir, spec: filmSpec, outputName: "e2e-topic5-skin-swap.mp4" },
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

    // Negative 1: Unknown skinPreset rejected with [PERIKSA]
    const badPreset = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        spec: { ...filmSpec, actors: [{ ...filmSpec.actors[0], skinPreset: "nonexistent_preset" }] },
        t: 0.1,
      },
    });
    assert.equal(badPreset.status, 400);
    assert.ok(String(badPreset.json?.error || "").includes("[PERIKSA]"));

    // Negative 2: Cyclic partTree in cutout-rig.json rejected with [PERIKSA]
    const badDir = path.join(wsDir, "characters", "cyra_bad");
    fs.mkdirSync(path.join(badDir, "parts"), { recursive: true });
    fs.copyFileSync(path.join(partsDir, "body.png"), path.join(badDir, "parts", "body.png"));
    fs.writeFileSync(
      path.join(badDir, "cutout-rig.json"),
      JSON.stringify({
        schema: "aetheria.cutout_rig.v1",
        name: "cyra_bad",
        views: { front: [{ id: "a", image: "parts/body.png", target: "Head" }] },
        partTree: [
          { id: "a", parent: "b" },
          { id: "b", parent: "a" },
        ],
      }),
    );
    const badCycle = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        spec: {
          ...filmSpec,
          actors: [{ id: "cyra", preset: "aria", cutoutRig: "characters/cyra_bad/cutout-rig.json" }],
          timeline: [{ t: [0.0, 1.0], actor: "cyra", base: "idle" }],
        },
        t: 0.1,
      },
    });
    assert.equal(badCycle.status, 400);
    assert.ok(String(badCycle.json?.error || "").includes("[PERIKSA]"));

    console.log(
      "[PART_TREE_SKIN_E2E_PASS]",
      JSON.stringify({ defaultBytes: prevDefault.buf.length, cyberBytes: prevCyber.buf.length, renderMs: mp4Res.json.data.renderMs }),
    );
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("[PART_TREE_SKIN_E2E_FAIL]", err);
  process.exit(1);
});
