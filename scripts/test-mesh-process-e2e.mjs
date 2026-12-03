#!/usr/bin/env node
/** Live MCP E2E for mesh_process, including isolation and no-overwrite guarantees. */

import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { startLiveStack } from "../e2e/live-stack.mjs";

function makeTriangleGlb() {
  const positions = Buffer.alloc(36);
  [[0, 0, 0], [1, 0, 0], [0, 1, 0]].flat().forEach((value, i) => positions.writeFloatLE(value, i * 4));
  const normals = Buffer.alloc(36);
  for (let i = 0; i < 3; i++) normals.writeFloatLE(1, i * 12 + 8);
  const indices = Buffer.from([0, 0, 1, 0, 2, 0]);
  const binary = Buffer.concat([positions, normals, indices, Buffer.alloc(2)]);
  const document = {
    asset: { version: "2.0" },
    scene: 0,
    scenes: [{ nodes: [0] }],
    nodes: [{ mesh: 0 }],
    meshes: [{ primitives: [{ attributes: { POSITION: 0, NORMAL: 1 }, indices: 2 }] }],
    buffers: [{ byteLength: binary.length }],
    bufferViews: [
      { buffer: 0, byteOffset: 0, byteLength: 36, target: 34962 },
      { buffer: 0, byteOffset: 36, byteLength: 36, target: 34962 },
      { buffer: 0, byteOffset: 72, byteLength: 6, target: 34963 },
    ],
    accessors: [
      { bufferView: 0, componentType: 5126, count: 3, type: "VEC3", min: [0, 0, 0], max: [1, 1, 0] },
      { bufferView: 1, componentType: 5126, count: 3, type: "VEC3" },
      { bufferView: 2, componentType: 5123, count: 3, type: "SCALAR" },
    ],
  };
  const jsonChunk = Buffer.from(JSON.stringify(document));
  const jsonPadded = Buffer.concat([jsonChunk, Buffer.alloc((4 - jsonChunk.length % 4) % 4, 0x20)]);
  const totalLength = 12 + 8 + jsonPadded.length + 8 + binary.length;
  const header = Buffer.alloc(12);
  header.write("glTF", 0);
  header.writeUInt32LE(2, 4);
  header.writeUInt32LE(totalLength, 8);
  const jsonHeader = Buffer.alloc(8);
  jsonHeader.writeUInt32LE(jsonPadded.length, 0);
  jsonHeader.writeUInt32LE(0x4e4f534a, 4);
  const binHeader = Buffer.alloc(8);
  binHeader.writeUInt32LE(binary.length, 0);
  binHeader.writeUInt32LE(0x004e4942, 4);
  return Buffer.concat([header, jsonHeader, jsonPadded, binHeader, binary]);
}

async function main() {
  const stack = await startLiveStack({ startWeb: false });
  const headers = {
    Authorization: stack.authHeader,
    "Content-Type": "application/json",
    "MCP-Scope": "studio",
    "X-Aetheria-Workspace": stack.workspaceDir,
  };
  try {
    const health = await fetch(`${stack.engineUrl}/api/health`, { headers });
    assert.equal(health.status, 200);
    assert.equal((await health.json()).healthy, true);
    assert.equal(fs.existsSync(path.join(stack.tempRoot, "escape.glb")), false);

    const toolsResponse = await fetch(`${stack.engineUrl}/mcp`, {
      method: "POST",
      headers,
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list", params: {} }),
    });
    assert.equal(toolsResponse.status, 200);
    const tools = (await toolsResponse.json()).result.tools;
    assert.ok(tools.some((tool) => tool.name === "mesh_process"), "MCP studio must expose mesh_process");

    const source = path.join(stack.workspaceDir, "source.glb");
    const sourceBytes = makeTriangleGlb();
    fs.writeFileSync(source, sourceBytes);

    const call = async (id, arguments_) => {
      const response = await fetch(`${stack.engineUrl}/mcp`, {
        method: "POST",
        headers,
        body: JSON.stringify({
          jsonrpc: "2.0",
          id,
          method: "tools/call",
          params: { name: "mesh_process", arguments: arguments_ },
        }),
      });
      assert.equal(response.status, 200);
      return (await response.json()).result;
    };

    const success = await call(2, {
      inputPath: "source.glb",
      outputPath: "processed.glb",
      modifiers: [{ op: "subsurf", level: 1 }],
    });
    assert.equal(success.isError, false, JSON.stringify(success));
    assert.equal(success.structuredContent.ok, true);
    assert.ok(fs.statSync(path.join(stack.workspaceDir, "processed.glb")).size > 0);
    const processedBytes = fs.readFileSync(path.join(stack.workspaceDir, "processed.glb"));
    assert.deepEqual(fs.readFileSync(source), sourceBytes, "source GLB must remain unchanged");

    const overwrite = await call(3, {
      inputPath: "source.glb",
      outputPath: "processed.glb",
      modifiers: [{ op: "subsurf", level: 1 }],
    });
    assert.equal(overwrite.isError, true);
    assert.equal(overwrite.structuredContent.ok, false);
    assert.deepEqual(
      fs.readFileSync(path.join(stack.workspaceDir, "processed.glb")),
      processedBytes,
      "existing output must remain intact",
    );

    const invalid = await call(4, {
      inputPath: "source.glb",
      outputPath: "../escape.glb",
      modifiers: [{ op: "subsurf", level: 1 }],
    });
    assert.equal(invalid.isError, true);
    assert.equal(invalid.structuredContent.ok, false);
    assert.equal(fs.existsSync(path.join(stack.tempRoot, "escape.glb")), false);

    const unknownModifier = await call(5, {
      inputPath: "source.glb",
      outputPath: "invalid.glb",
      modifiers: [{ op: "not_supported" }],
    });
    assert.equal(unknownModifier.isError, true);
    assert.equal(unknownModifier.structuredContent.ok, false);
    assert.equal(fs.existsSync(path.join(stack.workspaceDir, "invalid.glb")), false);

    const healthAfter = await fetch(`${stack.engineUrl}/api/health`, { headers });
    assert.equal(healthAfter.status, 200);
    assert.equal((await healthAfter.json()).healthy, true);
    console.log(JSON.stringify({ ok: true, e2e: "mesh_process_mcp_success_overwrite_traversal" }));
  } finally {
    await stack.stop();
  }
}

main().catch((error) => {
  console.error("[test-mesh-process-e2e] FAILED:", error);
  process.exit(1);
});
