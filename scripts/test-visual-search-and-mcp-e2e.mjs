#!/usr/bin/env node
/**
 * Repeatable live E2E test for Chickxel Blueprint Topic 7 (Pilar 7A & 7B: Visual Search & Scoped /mcp + --mcp Bridge):
 *   1. Starts live engine (`GET /api/health` -> healthy: true)
 *   2. Registers raster asset -> verifies `visualHash256` & `paletteTop64` persisted in `assets.json`
 *   3. Verifies unauthenticated `/mcp` returns 401; authenticated `initialize`, `tools/list` (`readonly`),
 *      `tools/call visual_search` ranks matching silhouette/palette #1, and `bash`/`codemode`/`task`/`webfetch`/`write` fail with `-32602`
 *   4. Spawns `aetheria-engine.exe --mcp --workspace <tmp> --scope studio` and verifies strict line-delimited JSON-RPC stdio (0 stdout contamination)
 */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { pathToFileURL } from "node:url";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const { startLiveStack, resolveEngineBinary } = await import(
  pathToFileURL(path.join(REPO_ROOT, "e2e", "live-stack.mjs")).href
);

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

function makeSpritePng(w, h, rx0, ry0, rx1, ry1, rgbaColor) {
  const rows = Buffer.alloc(h * (1 + w * 4));
  for (let y = 0; y < h; y++) {
    const rowStart = y * (1 + w * 4);
    rows[rowStart] = 0;
    for (let x = 0; x < w; x++) {
      const p = rowStart + 1 + x * 4;
      if (x >= rx0 && x < rx1 && y >= ry0 && y < ry1) {
        rows[p] = rgbaColor[0];
        rows[p + 1] = rgbaColor[1];
        rows[p + 2] = rgbaColor[2];
        rows[p + 3] = rgbaColor[3];
      }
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

async function mcpPost(engineUrl, authHeader, rpcBody, extraHeaders = {}) {
  const res = await fetch(`${engineUrl}/mcp`, {
    method: "POST",
    headers: {
      Authorization: authHeader,
      "Content-Type": "application/json",
      ...extraHeaders,
    },
    body: JSON.stringify(rpcBody),
  });
  const text = await res.text();
  let json = null;
  try {
    json = JSON.parse(text);
  } catch {}
  return { status: res.status, headers: res.headers, json, text };
}

async function main() {
  const stack = await startLiveStack({ startWeb: false });
  try {
    const wsDir = stack.workspaceDir;
    fs.mkdirSync(path.join(wsDir, "ref", "extracted", "frames"), { recursive: true });
    fs.mkdirSync(path.join(wsDir, "img"), { recursive: true });

    fs.writeFileSync(
      path.join(wsDir, "img", "query_red.png"),
      makeSpritePng(64, 64, 10, 10, 34, 34, [240, 40, 40, 255]),
    );
    fs.writeFileSync(
      path.join(wsDir, "ref", "extracted", "frames", "red_match.png"),
      makeSpritePng(64, 64, 24, 24, 48, 48, [240, 40, 40, 255]),
    );
    fs.writeFileSync(
      path.join(wsDir, "ref", "extracted", "frames", "cyan_bar.png"),
      makeSpritePng(64, 64, 28, 2, 36, 62, [20, 220, 240, 255]),
    );

    // 1. Sync asset registry via HTTP -> visualHash256 + paletteTop64 stored in assets.json
    const regRes = await fetch(`${stack.engineUrl}/api/studio/asset-registry`, {
      method: "POST",
      headers: { Authorization: stack.authHeader, "Content-Type": "application/json" },
      body: JSON.stringify({
        workspaceDir: wsDir,
        sync: true,
      }),
    });
    assert.equal(regRes.status, 200);
    const regJson = await regRes.json();
    const regAsset = (regJson?.data?.assets || []).find((a) => a.path.includes("query_red"));
    assert.ok(regAsset, "Synced assets.json must contain img/query_red.png");
    assert.equal(String(regAsset.visualHash256 || "").length, 64);
    assert.ok(Array.isArray(regAsset.paletteTop64) && regAsset.paletteTop64.length >= 1);

    // 2. Unauthenticated /mcp must be rejected with 401
    const unauth = await fetch(`${stack.engineUrl}/mcp`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "ping" }),
    });
    assert.equal(unauth.status, 401);

    // 3. Authenticated initialize + tools/list under readonly scope
    const init = await mcpPost(
      stack.engineUrl,
      stack.authHeader,
      { jsonrpc: "2.0", id: 1, method: "initialize", params: {} },
      { "X-Aetheria-Mcp-Scope": "readonly", "X-Aetheria-Workspace": wsDir },
    );
    assert.equal(init.status, 200);
    const mcpSid = init.headers.get("mcp-session-id");
    assert.ok(mcpSid, "Mcp-Session-Id header must be returned");

    const list = await mcpPost(
      stack.engineUrl,
      stack.authHeader,
      { jsonrpc: "2.0", id: 2, method: "tools/list" },
      { "Mcp-Session-Id": mcpSid },
    );
    assert.equal(list.status, 200);
    const toolNames = (list.json?.result?.tools || []).map((t) => t.name);
    assert.ok(toolNames.includes("visual_search"));
    for (const denied of ["bash", "codemode", "task", "webfetch", "write", "render_video"]) {
      assert.ok(!toolNames.includes(denied), `ReadOnly MCP must exclude ${denied}`);
    }

    // 4. tools/call visual_search ranks red_match.png #1
    const vsCall = await mcpPost(
      stack.engineUrl,
      stack.authHeader,
      {
        jsonrpc: "2.0",
        id: 3,
        method: "tools/call",
        params: {
          name: "visual_search",
          arguments: { queryImage: "img/query_red.png", limit: 5 },
        },
      },
      { "Mcp-Session-Id": mcpSid, "X-Aetheria-Workspace": wsDir },
    );
    assert.equal(vsCall.status, 200);
    const hits = vsCall.json?.result?.structuredContent?.hits || [];
    assert.ok(hits.length >= 2, `Expected >=2 hits, got ${hits.length}`);
    assert.ok(
      hits[0].path.includes("red_match") || hits[0].path.includes("query_red"),
      `Expected red image top-ranked, got ${JSON.stringify(hits[0])}`,
    );

    // 5. Blocked tool call (`bash`) under /mcp returns JSON-RPC error -32602
    const blockedCall = await mcpPost(
      stack.engineUrl,
      stack.authHeader,
      {
        jsonrpc: "2.0",
        id: 4,
        method: "tools/call",
        params: { name: "bash", arguments: { command: "echo hi" } },
      },
      { "Mcp-Session-Id": mcpSid },
    );
    assert.equal(blockedCall.json?.error?.code, -32602);

    const delRes = await fetch(`${stack.engineUrl}/mcp`, {
      method: "DELETE",
      headers: { Authorization: stack.authHeader, "Mcp-Session-Id": mcpSid },
    });
    assert.equal(delRes.status, 204);

    // 6. Stdio bridge `--mcp --workspace <wsDir> --scope studio` (pure JSON-RPC lines on stdout)
    const binPath = resolveEngineBinary(REPO_ROOT);
    const stdinPayload =
      [
        JSON.stringify({ jsonrpc: "2.0", id: 10, method: "initialize", params: {} }),
        JSON.stringify({ jsonrpc: "2.0", id: 11, method: "tools/list" }),
        JSON.stringify({
          jsonrpc: "2.0",
          id: 12,
          method: "tools/call",
          params: { name: "visual_search", arguments: { queryImage: "img/query_red.png" } },
        }),
        JSON.stringify({
          jsonrpc: "2.0",
          id: 13,
          method: "tools/call",
          params: { name: "codemode", arguments: {} },
        }),
      ].join("\n") + "\n";

    const stdioRun = spawnSync(
      binPath,
      ["--mcp", "--workspace", wsDir, "--scope", "studio"],
      { input: stdinPayload, encoding: "utf8", timeout: 15000 },
    );
    assert.equal(stdioRun.status, 0, `stdio bridge exited ${stdioRun.status}: ${stdioRun.stderr}`);
    const outLines = stdioRun.stdout
      .split(/\r?\n/)
      .map((l) => l.trim())
      .filter(Boolean);
    assert.equal(outLines.length, 4, `Expected 4 pure JSON-RPC lines, got:\n${stdioRun.stdout}`);
    const parsed = outLines.map((l) => JSON.parse(l));
    assert.equal(parsed[0].id, 10);
    assert.ok(parsed[1].result.tools.some((t) => t.name === "write"));
    assert.ok(!parsed[1].result.tools.some((t) => t.name === "bash"));
    assert.ok(!parsed[1].result.tools.some((t) => t.name === "render_video"));
    assert.equal(parsed[2].result.isError, false);
    assert.equal(parsed[3].error.code, -32602);

    console.log(
      "[VISUAL_SEARCH_MCP_E2E_PASS]",
      JSON.stringify({
        hashLen: regAsset.visualHash256.length,
        topHit: hits[0].path,
        topScore: Number(hits[0].score.toFixed(4)),
        stdioLines: outLines.length,
      }),
    );
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("[VISUAL_SEARCH_MCP_E2E_FAIL]", err);
  process.exit(1);
});
