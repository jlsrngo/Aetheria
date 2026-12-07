import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  buildTinyNedoMeshDataFromCloth,
  TinyNedoClothAdapter,
  type ClothBindingSpec,
} from "./tinyNedoAdapter";

function makeClothGrid(cols: number, rows: number, width = 0.6, height = 0.8) {
  const positions = new Float32Array(cols * rows * 3);
  const indices: number[] = [];
  const pinned: number[] = [];
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < cols; c++) {
      const idx = r * cols + c;
      positions[idx * 3] = (c / (cols - 1) - 0.5) * width;
      positions[idx * 3 + 1] = 1.4 - (r / (rows - 1)) * height;
      positions[idx * 3 + 2] = 0.0;
      if (r === 0) pinned.push(idx);
    }
  }
  for (let r = 0; r < rows - 1; r++) {
    for (let c = 0; c < cols - 1; c++) {
      const a = r * cols + c;
      const b = a + 1;
      const d = a + cols;
      const e = d + 1;
      indices.push(a, d, b, b, d, e);
    }
  }
  return { positions, indices: new Uint32Array(indices), pinned };
}

describe("tinyNeDO WebGPU / XPBD Cloth Adapter (AT-08)", () => {
  it("vendors valid tinyNeDO WGSL shaders and v2 weight manifest", () => {
    const shaderDir = path.resolve(__dirname, "tinyNedo/shaders");
    for (const file of [
      "tiny_nedo_v2.wgsl",
      "tiny_nedo_v2_f16.wgsl",
      "physics_grad.wgsl",
      "planar_dat.wgsl",
      "tet_grad.wgsl",
      "normals.wgsl",
      "upsample_cage.wgsl",
    ]) {
      const text = fs.readFileSync(path.join(shaderDir, file), "utf8");
      expect(text.length).toBeGreaterThan(200);
    }

    const weightsDir = path.resolve(__dirname, "tinyNedo/weights");
    const manifest = JSON.parse(
      fs.readFileSync(path.join(weightsDir, "tiny_nedo_v2_w32.manifest.json"), "utf8")
    );
    expect(manifest.format).toBe("tiny-nedo-v2-vcycle-webgpu");
    expect(manifest.width).toBe(32);
    const f32Bytes = fs.statSync(path.join(weightsDir, "tiny_nedo_v2_w32.f32.bin")).size;
    expect(f32Bytes).toBe(11272 * 4);
  });

  it("builds valid CSR + coarse cluster mesh data and simulates cloth reacting to moving bone pins & capsule", () => {
    const { positions, indices, pinned } = makeClothGrid(5, 5);
    const meshData = buildTinyNedoMeshDataFromCloth(positions, indices, pinned);
    expect(meshData.positions.length).toBe(25 * 4);
    expect(meshData.csrRowPtr[25]).toBe(meshData.csrNeighbors.length);
    expect(meshData.hinges.length).toBeGreaterThan(0);

    const spec: ClothBindingSpec = {
      entityId: "cloak",
      parentBone: "chest",
      pinnedVertices: pinned,
      gravity: [0, -9.81, 0],
      damping: 0.985,
      stiffness: 0.85,
    };
    // Cloak starts behind torso (`z = -0.22`); move pinned shoulder vertices forward in +Z
    // while torso capsule sits at `z = shiftZ` (`radius = 0.16`).
    for (let i = 0; i < positions.length / 3; i++) {
      positions[i * 3 + 2] = -0.22;
    }
    const adapter = new TinyNedoClothAdapter(spec, positions, indices);
    expect(adapter.backend).toBe("cpu-xpbd-fallback");

    let last = adapter.step(1 / 60);
    for (let step = 1; step <= 30; step++) {
      const shiftZ = step * 0.015;
      const pinTargets = new Map<number, [number, number, number]>();
      for (const pIdx of pinned) {
        pinTargets.set(pIdx, [
          positions[pIdx * 3],
          positions[pIdx * 3 + 1],
          positions[pIdx * 3 + 2] + shiftZ,
        ]);
      }
      last = adapter.step(
        1 / 60,
        pinTargets,
        [{ a: [0, 0.7, shiftZ], b: [0, 1.35, shiftZ], radius: 0.16 }],
        [0, 0, -1.2]
      );
    }

    expect(last.stepCount).toBe(31);
    expect(last.maxDisplacement).toBeGreaterThan(0.1);
    // Pinned top vertex must strictly follow rig pin target (`-0.22 + 0.45 = +0.23m` in Z)
    expect(last.positions[2]).toBeCloseTo(-0.22 + 30 * 0.015, 4);
    // Bottom free hem lags behind pinned top under forward motion & wind, staying finite & above floor
    const bottomIdx = 22;
    expect(Number.isFinite(last.positions[bottomIdx * 3 + 1])).toBe(true);
    expect(last.positions[bottomIdx * 3 + 1]).toBeGreaterThanOrEqual(0);
    expect(last.positions[bottomIdx * 3 + 2]).toBeLessThan(last.positions[2]);
  });
});
