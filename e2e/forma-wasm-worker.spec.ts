import fs from "node:fs";
import path from "node:path";
import { expect, test } from "@playwright/test";
import { startLiveStack, type LiveStack } from "./live-stack.mjs";

const CHARACTER_IR_PIPE = [
  'foot_l = box(0.0950, 0.1900, 0.0750) | bevel("all", w=0.0040, segs=1) | move(-0.1100, -0.0400, 0.0375) | mat(name="accent", color=(0.200, 0.300, 0.550), metallic=0.10, roughness=0.50)',
  'leg_l = cyl(r=0.0625, h=0.7600, segs=20) | move(-0.1100, 0.0000, 0.4550) | mat(name="primary", color=(0.620, 0.760, 0.920), metallic=0.05, roughness=0.55)',
  'pelvis = box(0.2400, 0.1600, 0.1400) | bevel("all", w=0.0080, segs=1) | move(0.0000, 0.0000, 0.9000) | mat(name="primary", color=(0.620, 0.760, 0.920), metallic=0.05, roughness=0.55)',
  'torso = box(0.2600, 0.1800, 0.4200) | bevel("all", w=0.0100, segs=1) | move(0.0000, 0.0000, 1.1800) | mat(name="primary", color=(0.620, 0.760, 0.920), metallic=0.05, roughness=0.55)',
  'head = sphere(r=0.5, segs=16) | scale(0.2000, 0.1920, 0.2400) | move(0.0000, 0.0000, 1.5400) | mat(name="skin", color=(0.960, 0.800, 0.700), metallic=0.02, roughness=0.62)',
].join("\n");

test.describe("Forma Browser WebWorker WASM + Native Rust Engine Parity", () => {
  let stack: LiveStack;

  test.beforeEach(async () => {
    stack = await startLiveStack();
  });

  test.afterEach(async () => {
    await stack?.stop();
  });

  test("executes Forma-Pipe inside a real Browser WebWorker matching Native Rust engine metrics exactly", async ({
    page,
  }) => {
    const appErrors: string[] = [];
    page.on("pageerror", (err) => appErrors.push(err.message));

    if (!stack.webUrl) {
      throw new Error("Live web server URL not started");
    }

    // 1. Run exact same script natively in Rust engine via MCP rig_studio(action='forma_pipe') + forma_export
    const headers = {
      Authorization: stack.authHeader,
      "Content-Type": "application/json",
      "MCP-Scope": "studio",
      "X-Aetheria-Workspace": stack.workspaceDir,
    };
    const nativeRes = await fetch(`${stack.engineUrl}/mcp`, {
      method: "POST",
      headers,
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 1,
        method: "tools/call",
        params: {
          name: "rig_studio",
          arguments: {
            action: "forma_pipe",
            script: CHARACTER_IR_PIPE,
            strict: true,
            outputPath: "output/native_char.glb",
          },
        },
      }),
    });
    expect(nativeRes.status).toBe(200);
    const nativePayload = await nativeRes.json();
    const nativeContent = nativePayload.result?.structuredContent;
    expect(nativeContent?.ok).toBe(true);
    const nativeGlbPath = path.join(stack.workspaceDir, "output", "native_char.glb");
    expect(fs.existsSync(nativeGlbPath)).toBe(true);
    type NativePartInvariant = { verts: number; faces: number; watertight: boolean; non_manifold_edges: number; volume: number; bbox_min: number[]; bbox_max: number[] };
    const nativeParts: Record<string, NativePartInvariant> = {};
    const rawParts = (nativeContent.parts ?? {}) as Record<string, NativePartInvariant>;
    for (const [name, inv] of Object.entries(rawParts)) {
      nativeParts[name] = inv;
    }

    // 2. Navigate browser page to live Vite dev server & run REAL Chromium `new Worker(..., { type: "module" })`
    await page.goto(stack.webUrl, { waitUntil: "domcontentloaded" });

    const workerResult = await page.evaluate(async (pipeCode) => {
      const worker = new Worker(new URL("/src/lib/geometry/geometry.worker.ts", window.location.origin), {
        type: "module",
      });
      const callWorker = (payload: Record<string, unknown>) =>
        new Promise<Record<string, unknown>>((resolve, reject) => {
          const timer = setTimeout(() => reject(new Error("worker timeout")), 30_000);
          const onMsg = (ev: MessageEvent<Record<string, unknown>>) => {
            if (ev.data?.id === payload.id) {
              clearTimeout(timer);
              worker.removeEventListener("message", onMsg);
              resolve(ev.data);
            }
          };
          worker.addEventListener("message", onMsg);
          worker.addEventListener("error", (err) => {
            clearTimeout(timer);
            reject(new Error(err.message || "worker error"));
          });
          worker.postMessage(payload);
        });

      try {
        const evalRes = await callWorker({ id: 1, op: "eval", code: pipeCode, strict: true });
        const exportRes = await callWorker({ id: 2, op: "export", code: pipeCode, format: "glb", scene: true });
        const qualRes = await callWorker({ id: 3, op: "verifyQuality", code: pipeCode, part: "head", layers: 16 });
        const errRes = await callWorker({ id: 4, op: "eval", code: "broken = box(-1, 1, 1)", strict: true });
        return {
          evalRes,
          exportMagic:
            exportRes.ok && exportRes.bytes instanceof Uint8Array
              ? String.fromCharCode(...Array.from(exportRes.bytes.slice(0, 4)))
              : "",
          exportBytesLen:
            exportRes.ok && exportRes.bytes instanceof Uint8Array ? exportRes.bytes.byteLength : 0,
          qualRes,
          errRes,
        };
      } finally {
        worker.terminate();
      }
    }, CHARACTER_IR_PIPE);

    // 3. Assert Chromium WebWorker execution & strict numerical Native Rust == WASM parity
    expect(workerResult.evalRes.ok).toBe(true);
    const wasmObs = workerResult.evalRes.observation as {
      ok: boolean;
      parts: Record<string, { verts: number; faces: number; watertight: boolean; non_manifold_edges: number; volume: number; bbox_min: number[]; bbox_max: number[] }>;
    };
    expect(wasmObs.ok).toBe(true);
    expect(Object.keys(wasmObs.parts).sort()).toEqual(Object.keys(nativeParts).sort());

    for (const [name, wInv] of Object.entries(wasmObs.parts)) {
      const nInv = nativeParts[name];
      expect(wInv.verts).toBe(nInv.verts);
      expect(wInv.faces).toBe(nInv.faces);
      expect(wInv.watertight).toBe(nInv.watertight);
      expect(wInv.non_manifold_edges).toBe(nInv.non_manifold_edges);
      expect(Math.abs(wInv.volume - nInv.volume)).toBeLessThanOrEqual(1e-4);
      for (let k = 0; k < 3; k++) {
        expect(Math.abs(wInv.bbox_min[k] - nInv.bbox_min[k])).toBeLessThanOrEqual(1e-4);
        expect(Math.abs(wInv.bbox_max[k] - nInv.bbox_max[k])).toBeLessThanOrEqual(1e-4);
      }
    }

    expect(workerResult.exportMagic).toBe("glTF");
    expect(workerResult.exportBytesLen).toBeGreaterThan(200);
    expect((workerResult.qualRes as { ok: boolean; quality?: { sliceability?: { passed?: boolean } } }).ok).toBe(true);
    expect(
      (workerResult.qualRes as { quality: { sliceability: { passed: boolean } } }).quality.sliceability.passed,
    ).toBe(true);
    expect((workerResult.errRes as { ok: boolean; error?: string }).ok).toBe(false);
    expect(((workerResult.errRes as { error?: string }).error ?? "").length).toBeGreaterThan(0);
    expect(appErrors).toEqual([]);
  });
});
