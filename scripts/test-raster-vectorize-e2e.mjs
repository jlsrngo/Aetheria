#!/usr/bin/env node
/**
 * Repeatable live E2E test for Chickxel Blueprint Topic 1 (OKLab + Pilar 1 raster_vectorize):
 *   1. POST /api/studio/rig/cutout-slice with `vectorize: true` on synthetic character sheet in os.tmpdir()
 *   2. Verifies generated `parts/part_XX.svg` (closed Bezier paths + paletteHex) & crisp tiny-skia PNGs
 *   3. Binds vectorized parts via `cutout-bind` and renders a preview frame cleanly
 *   4. Verifies failure path (path traversal rejected HTTP 400 cleanly)
 */
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { pathToFileURL } from "node:url";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const { startLiveStack } = await import(pathToFileURL(path.join(REPO_ROOT, "e2e", "live-stack.mjs")).href);

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i += 1) {
    c ^= buf[i];
    for (let k = 0; k < 8; k += 1) {
      c = (c >>> 1) ^ (c & 1 ? 0xedb88320 : 0);
    }
  }
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const tag = Buffer.from(type, "ascii");
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([tag, data])), 0);
  return Buffer.concat([len, tag, data, crc]);
}

function encodeRgbaPng(w, h, rgba) {
  const raw = Buffer.alloc((w * 4 + 1) * h);
  for (let y = 0; y < h; y += 1) {
    const rowOff = y * (w * 4 + 1);
    raw[rowOff] = 0;
    rgba.copy(raw, rowOff + 1, y * w * 4, (y + 1) * w * 4);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // RGBA
  const idat = zlib.deflateSync(raw);
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    pngChunk("IHDR", ihdr),
    pngChunk("IDAT", idat),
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
    const health = await req(stack.engineUrl, "/api/health", { authHeader: stack.authHeader });
    assert.equal(health.status, 200);
    assert.equal(health.json?.healthy, true);

    // Build synthetic 140x120 2-part sheet with cream bg (#f8f3de), head+cyan eye, and torso
    const w = 140;
    const h = 120;
    const rgba = Buffer.alloc(w * h * 4);
    for (let i = 0; i < rgba.length; i += 4) {
      rgba[i] = 248;
      rgba[i + 1] = 243;
      rgba[i + 2] = 222;
      rgba[i + 3] = 255;
    }
    const fillRect = (x0, y0, x1, y1, [r, g, b]) => {
      for (let y = y0; y < y1; y += 1) {
        for (let x = x0; x < x1; x += 1) {
          const p = (y * w + x) * 4;
          rgba[p] = r;
          rgba[p + 1] = g;
          rgba[p + 2] = b;
          rgba[p + 3] = 255;
        }
      }
    };
    // Part 1: Head + saturated cyan eye
    fillRect(20, 12, 68, 56, [240, 196, 162]);
    fillRect(34, 28, 42, 34, [24, 188, 232]);
    // Part 2: Torso
    fillRect(24, 70, 74, 112, [46, 108, 118]);

    const charDir = path.join(wsDir, "characters", "vec_hero");
    fs.mkdirSync(charDir, { recursive: true });
    fs.writeFileSync(path.join(charDir, "sheet.png"), encodeRgbaPng(w, h, rgba));

    // 1. Cutout slice WITH vectorize: true
    const sliceRes = await req(stack.engineUrl, "/api/studio/rig/cutout-slice", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        inputImagePath: "characters/vec_hero/sheet.png",
        outputDir: "characters/vec_hero",
        vectorize: true,
        maxColors: 8,
        outlineWidthPx: 1.5,
      },
    });
    assert.equal(sliceRes.status, 200, `cutout-slice failed: ${sliceRes.buf.toString("utf8")}`);
    const manifest = sliceRes.json?.data?.manifest;
    assert.ok(manifest && Array.isArray(manifest.parts), "missing manifest.parts");
    assert.equal(manifest.parts.length, 2, "expected 2 sliced parts");

    for (const part of manifest.parts) {
      assert.ok(part.svgFile && part.svgFile.endsWith(".svg"), `missing svgFile for ${part.id}`);
      assert.ok(Array.isArray(part.paletteHex) && part.paletteHex.length >= 1, `missing paletteHex for ${part.id}`);
      const svgFull = path.join(charDir, part.svgFile);
      assert.ok(fs.existsSync(svgFull), `SVG missing on disk: ${svgFull}`);
      const svgTxt = fs.readFileSync(svgFull, "utf8");
      assert.ok(svgTxt.includes("<svg ") && svgTxt.includes("<path data-palette-idx="));
      assert.ok(svgTxt.includes("Z\"/>"));

      const pngFull = path.join(charDir, part.file);
      const pngBytes = fs.readFileSync(pngFull);
      assert.deepEqual([...pngBytes.subarray(0, 4)], [0x89, 0x50, 0x4e, 0x47]);
    }

    // 2. Bind vectorized parts into cutout-rig.json & render preview PNG cleanly
    const bindRes = await req(stack.engineUrl, "/api/studio/rig/cutout-bind", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        characterDir: "characters/vec_hero",
        name: "vec_hero",
        bindings: { "1": "Head", "2": "SpineUpper" },
      },
    });
    assert.equal(bindRes.status, 200, `cutout-bind failed: ${bindRes.buf.toString("utf8")}`);
    assert.ok(fs.existsSync(path.join(charDir, "cutout-rig.json")));

    const prevRes = await req(stack.engineUrl, "/api/studio/rig/preview", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        spec: {
          version: 1,
          mode: "3d-stickman",
          width: 320,
          height: 180,
          fps: 24,
          stage: { preset: "studio_putih", props: [] },
          actors: [{ id: "h", preset: "aria", cutoutRig: "characters/vec_hero/cutout-rig.json" }],
          timeline: [{ t: [0.0, 1.0], actor: "h", base: "idle" }],
          camera: [{ t: [0.0, 1.0], mode: "track", target: "h", dist: 3.0 }],
        },
        t: 0.25,
        w: 320,
        h: 180,
      },
    });
    assert.equal(prevRes.status, 200, `cutout preview failed: ${prevRes.buf.toString("utf8")}`);
    assert.deepEqual([...prevRes.buf.subarray(0, 4)], [0x89, 0x50, 0x4e, 0x47]);

    // 3. Verify PaletteEdits (`pinnedColors` + `excludedColors`) alters SVG output + rejects malformed hex
    const editedRes = await req(stack.engineUrl, "/api/studio/rig/cutout-slice", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        inputImagePath: "characters/vec_hero/sheet.png",
        outputDir: "characters/vec_hero_edits",
        vectorize: true,
        maxColors: 8,
        pinnedColors: ["#e03868"],
        excludedColors: ["#18bce8"],
      },
    });
    assert.equal(editedRes.status, 200, `PaletteEdits slice failed: ${editedRes.buf.toString("utf8")}`);
    const editedPart1 = editedRes.json?.data?.manifest?.parts?.[0];
    assert.ok(editedPart1, "missing edited part 1");
    assert.ok(
      editedPart1.paletteHex.includes("#e03868"),
      `pinned color #e03868 missing from paletteHex: ${JSON.stringify(editedPart1.paletteHex)}`,
    );
    assert.ok(
      !editedPart1.paletteHex.includes("#18bce8"),
      `excluded color #18bce8 still in paletteHex: ${JSON.stringify(editedPart1.paletteHex)}`,
    );
    const editedSvg = fs.readFileSync(path.join(wsDir, "characters", "vec_hero_edits", editedPart1.svgFile), "utf8");
    assert.ok(!editedSvg.includes("#18bce8"), "excluded color #18bce8 leaked into SVG");

    const badHexRes = await req(stack.engineUrl, "/api/studio/rig/cutout-slice", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        inputImagePath: "characters/vec_hero/sheet.png",
        outputDir: "characters/vec_hero_edits",
        vectorize: true,
        pinnedColors: ["bad-hex"],
      },
    });
    assert.equal(badHexRes.status, 400);
    assert.match(badHexRes.buf.toString("utf8"), /\[PERIKSA\]/);

    // 4. Failure path: path traversal outside workspace rejected HTTP 400
    const badRes = await req(stack.engineUrl, "/api/studio/rig/cutout-slice", {
      method: "POST",
      authHeader: stack.authHeader,
      body: {
        workspaceDir: wsDir,
        inputImagePath: "../../outside.png",
        outputDir: "characters/vec_hero",
        vectorize: true,
      },
    });
    assert.equal(badRes.status, 400);

    const healthAfter = await req(stack.engineUrl, "/api/health", { authHeader: stack.authHeader });
    assert.equal(healthAfter.status, 200);
    assert.equal(healthAfter.json?.healthy, true);

    console.log(
      "[RASTER_VECTORIZE_E2E_PASS]",
      JSON.stringify({
        parts: manifest.parts.length,
        part1Palette: manifest.parts[0].paletteHex,
        previewBytes: prevRes.buf.length,
      }),
    );
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("[RASTER_VECTORIZE_E2E_FAIL]", err);
  process.exit(1);
});
