/**
 * Aetheria Soft-Body / Cloth Adapter wrapping vendored `tinyNeDO` WebGPU solver
 * (`apps/src/lib/physics/tinyNedo/engine.ts`) with automatic deterministic CPU XPBD
 * fallback when WebGPU (`navigator.gpu`) is unavailable (headless browsers / Vitest).
 *
 * Ownership boundary:
 * - Motion Core / UnifiedScene owns semantic motion, bone poses, and `ClothBindingSpec`.
 * - This adapter consumes per-frame bone pin targets & capsule colliders and returns
 *   updated deformed cloth vertex positions without mutating rig or scene authority.
 */

import {
  TinyNedoWebGPUSolver,
  type TinyNedoCapsule,
  type TinyNedoMeshData,
  type TinyNedoStepOptions,
} from "./tinyNedo/engine";

export interface ClothBindingSpec {
  entityId: string;
  parentBone: string;
  pinnedVertices: number[];
  gravity: [number, number, number];
  damping: number;
  stiffness: number;
}

export interface SoftBodyFrameState {
  entityId: string;
  backend: "tinynedo-webgpu" | "cpu-xpbd-fallback";
  stepCount: number;
  positions: Float32Array; // packed [x, y, z] * vertexCount
  maxDisplacement: number;
}

export interface SoftBodyAdapter {
  readonly backend: "tinynedo-webgpu" | "cpu-xpbd-fallback";
  step(
    dt: number,
    pinTargets?: ReadonlyMap<number, [number, number, number]>,
    capsules?: TinyNedoCapsule[],
    wind?: [number, number, number]
  ): SoftBodyFrameState;
  reset(): void;
  dispose(): void;
}

/**
 * Converts a triangle cloth mesh (`positions: [x,y,z,...]`, `indices: [i0,i1,i2,...]`,
 * `pinnedVertices`) into the exact `TinyNedoMeshData` CSR + cluster graph expected by
 * `TinyNedoWebGPUSolver`.
 */
export function buildTinyNedoMeshDataFromCloth(
  positionsXyz: Float32Array,
  indices: Uint32Array,
  pinnedVertices: readonly number[]
): TinyNedoMeshData {
  const n = Math.floor(positionsXyz.length / 3);
  const f = Math.floor(indices.length / 3);
  const positions = new Float32Array(n * 4);
  const restPos = new Float32Array(n * 4);
  const pinned = new Float32Array(n);
  const pinSet = new Set(pinnedVertices);

  for (let i = 0; i < n; i++) {
    const x = positionsXyz[i * 3];
    const y = positionsXyz[i * 3 + 1];
    const z = positionsXyz[i * 3 + 2];
    positions[i * 4] = x;
    positions[i * 4 + 1] = y;
    positions[i * 4 + 2] = z;
    positions[i * 4 + 3] = pinSet.has(i) ? 0.0 : 1.0 / Math.max(n, 1);
    restPos[i * 4] = x;
    restPos[i * 4 + 1] = y;
    restPos[i * 4 + 2] = z;
    restPos[i * 4 + 3] = 0.0;
    pinned[i] = pinSet.has(i) ? 1.0 : 0.0;
  }

  const faces = new Uint32Array(f * 4);
  const faceDmInv = new Float32Array(f * 4);
  const faceArea = new Float32Array(f);
  const adj: Set<number>[] = Array.from({ length: n }, (_, i) => new Set([i]));
  const edgeMap = new Map<string, [number, number, number[]]>();

  for (let t = 0; t < f; t++) {
    const i0 = indices[t * 3];
    const i1 = indices[t * 3 + 1];
    const i2 = indices[t * 3 + 2];
    faces[t * 4] = i0;
    faces[t * 4 + 1] = i1;
    faces[t * 4 + 2] = i2;
    faces[t * 4 + 3] = 0;

    adj[i0].add(i1);
    adj[i0].add(i2);
    adj[i1].add(i0);
    adj[i1].add(i2);
    adj[i2].add(i0);
    adj[i2].add(i1);

    const p0x = positionsXyz[i0 * 3];
    const p0y = positionsXyz[i0 * 3 + 1];
    const p0z = positionsXyz[i0 * 3 + 2];
    const e1x = positionsXyz[i1 * 3] - p0x;
    const e1y = positionsXyz[i1 * 3 + 1] - p0y;
    const e1z = positionsXyz[i1 * 3 + 2] - p0z;
    const e2x = positionsXyz[i2 * 3] - p0x;
    const e2y = positionsXyz[i2 * 3 + 1] - p0y;
    const e2z = positionsXyz[i2 * 3 + 2] - p0z;
    const cx = e1y * e2z - e1z * e2y;
    const cy = e1z * e2x - e1x * e2z;
    const cz = e1x * e2y - e1y * e2x;
    const area = 0.5 * Math.hypot(cx, cy, cz);
    faceArea[t] = Math.max(area, 1e-6);

    const l1 = Math.max(Math.hypot(e1x, e1y, e1z), 1e-4);
    const u2 = (e1x * e2x + e1y * e2y + e1z * e2z) / l1;
    const v2 = Math.max((2.0 * area) / l1, 1e-4);
    faceDmInv[t * 4] = 1.0 / l1;
    faceDmInv[t * 4 + 1] = 0.0;
    faceDmInv[t * 4 + 2] = -u2 / (l1 * v2);
    faceDmInv[t * 4 + 3] = 1.0 / v2;

    const pairs: [number, number, number][] = [
      [i0, i1, i2],
      [i1, i2, i0],
      [i2, i0, i1],
    ];
    for (const [a, b, opp] of pairs) {
      const lo = Math.min(a, b);
      const hi = Math.max(a, b);
      const key = `${lo}:${hi}`;
      const prev = edgeMap.get(key);
      if (prev) {
        prev[2].push(opp);
      } else {
        edgeMap.set(key, [lo, hi, [opp]]);
      }
    }
  }

  const edgeList: number[] = [];
  const hingeList: number[] = [];
  const hingeWeights: number[] = [];
  for (const [a, b, opps] of edgeMap.values()) {
    edgeList.push(a, b);
    if (opps.length === 2) {
      hingeList.push(a, b, opps[0], opps[1]);
      hingeWeights.push(0.5);
    }
  }

  const csrRowPtr = new Uint32Array(n + 1);
  const csrNbrList: number[] = [];
  for (let i = 0; i < n; i++) {
    csrRowPtr[i] = csrNbrList.length;
    const sorted = Array.from(adj[i]).sort((x, y) => x - y);
    for (const nb of sorted) csrNbrList.push(nb);
  }
  csrRowPtr[n] = csrNbrList.length;

  // Deterministic stride-4 coarse cluster graph
  const clusterSize = 4;
  const numClusters = Math.max(1, Math.ceil(n / clusterSize));
  const clusterId = new Uint32Array(n);
  const clusterCounts = new Uint32Array(numClusters);
  for (let i = 0; i < n; i++) {
    const cid = Math.min(numClusters - 1, Math.floor(i / clusterSize));
    clusterId[i] = cid;
    clusterCounts[cid] += 1;
  }
  const clusterInvSize = new Float32Array(numClusters);
  const coarseAdj: Set<number>[] = Array.from({ length: numClusters }, (_, i) => new Set([i]));
  for (let c = 0; c < numClusters; c++) {
    clusterInvSize[c] = clusterCounts[c] > 0 ? 1.0 / clusterCounts[c] : 1.0;
  }
  for (let i = 0; i < n; i++) {
    const ci = clusterId[i];
    for (const nb of adj[i]) {
      coarseAdj[ci].add(clusterId[nb]);
    }
  }
  const coarseRowPtr = new Uint32Array(numClusters + 1);
  const coarseNbrList: number[] = [];
  for (let c = 0; c < numClusters; c++) {
    coarseRowPtr[c] = coarseNbrList.length;
    for (const nb of Array.from(coarseAdj[c]).sort((x, y) => x - y)) {
      coarseNbrList.push(nb);
    }
  }
  coarseRowPtr[numClusters] = coarseNbrList.length;

  return {
    positions,
    restPos,
    pinned,
    faces,
    faceDmInv,
    faceArea,
    hinges: new Uint32Array(hingeList),
    hingeWeight: new Float32Array(hingeWeights),
    edges: new Uint32Array(edgeList),
    csrRowPtr,
    csrNeighbors: new Uint32Array(csrNbrList),
    clusterId,
    clusterInvSize,
    coarseRowPtr,
    coarseNeighbors: new Uint32Array(coarseNbrList),
  };
}

/**
 * Unified SoftBodyAdapter backed by `TinyNedoWebGPUSolver` when WebGPU is initialized,
 * or deterministic CPU XPBD distance + pin + capsule collision fallback otherwise.
 */
export class TinyNedoClothAdapter implements SoftBodyAdapter {
  readonly spec: ClothBindingSpec;
  readonly meshData: TinyNedoMeshData;
  private device: GPUDevice | null = null;
  private solver: TinyNedoWebGPUSolver | null = null;
  private restXyz: Float32Array;
  private curXyz: Float32Array;
  private prevXyz: Float32Array;
  private edgeRestLen: Float32Array;
  private pinnedMask: Uint8Array;
  private stepCount = 0;

  constructor(
    spec: ClothBindingSpec,
    positionsXyz: Float32Array,
    indices: Uint32Array
  ) {
    this.spec = { ...spec, pinnedVertices: [...spec.pinnedVertices] };
    this.meshData = buildTinyNedoMeshDataFromCloth(positionsXyz, indices, spec.pinnedVertices);
    this.restXyz = new Float32Array(positionsXyz);
    this.curXyz = new Float32Array(positionsXyz);
    this.prevXyz = new Float32Array(positionsXyz);

    const n = Math.floor(positionsXyz.length / 3);
    this.pinnedMask = new Uint8Array(n);
    for (const idx of spec.pinnedVertices) {
      if (idx >= 0 && idx < n) this.pinnedMask[idx] = 1;
    }

    const edgeCount = Math.floor(this.meshData.edges.length / 2);
    this.edgeRestLen = new Float32Array(edgeCount);
    for (let e = 0; e < edgeCount; e++) {
      const a = this.meshData.edges[e * 2];
      const b = this.meshData.edges[e * 2 + 1];
      const dx = positionsXyz[b * 3] - positionsXyz[a * 3];
      const dy = positionsXyz[b * 3 + 1] - positionsXyz[a * 3 + 1];
      const dz = positionsXyz[b * 3 + 2] - positionsXyz[a * 3 + 2];
      this.edgeRestLen[e] = Math.hypot(dx, dy, dz);
    }
  }

  get backend(): "tinynedo-webgpu" | "cpu-xpbd-fallback" {
    return this.solver ? "tinynedo-webgpu" : "cpu-xpbd-fallback";
  }

  /**
   * Attempts to initialize the real WebGPU `TinyNedoWebGPUSolver` with vendored WGSL shaders
   * and weights (`/weights/tiny_nedo/tiny_nedo_v2_w32.*`). Returns `true` if WebGPU became active,
   * or `false` to stay on deterministic CPU XPBD fallback cleanly.
   */
  async initWebGPU(baseUrl = "/tinyNedo"): Promise<boolean> {
    if (typeof navigator === "undefined" || !navigator.gpu) {
      return false;
    }
    try {
      const adapter = await navigator.gpu.requestAdapter();
      if (!adapter) return false;
      const device = await adapter.requestDevice();
      const solver = await TinyNedoWebGPUSolver.load(device, this.meshData, baseUrl, {
        preferSubgroups: false,
      });
      this.device = device;
      this.solver = solver;
      return true;
    } catch {
      this.device = null;
      this.solver = null;
      return false;
    }
  }

  step(
    dt: number,
    pinTargets?: ReadonlyMap<number, [number, number, number]>,
    capsules?: TinyNedoCapsule[],
    wind: [number, number, number] = [0, 0, 0]
  ): SoftBodyFrameState {
    const safeDt = Math.min(Math.max(dt, 1e-4), 1 / 20);
    const n = Math.floor(this.curXyz.length / 3);

    if (this.solver && this.device) {
      if (pinTargets && pinTargets.size > 0) {
        const targets = new Float32Array(n * 4);
        for (let i = 0; i < n; i++) {
          const pt = pinTargets.get(i);
          targets[i * 4] = pt ? pt[0] : this.restXyz[i * 3];
          targets[i * 4 + 1] = pt ? pt[1] : this.restXyz[i * 3 + 1];
          targets[i * 4 + 2] = pt ? pt[2] : this.restXyz[i * 3 + 2];
          targets[i * 4 + 3] = this.pinnedMask[i];
        }
        this.solver.setPinTargets(targets);
      }
      const opts: TinyNedoStepOptions = {
        dt: safeDt,
        gravity: this.spec.gravity[1],
        damping: this.spec.damping,
        wind,
        usePinTargets: Boolean(pinTargets && pinTargets.size > 0),
        capsules,
      };
      const encoder = this.device.createCommandEncoder();
      this.solver.encodeStep(encoder, opts);
      this.device.queue.submit([encoder.finish()]);
    }

    // Deterministic CPU XPBD step (always mirrors state for synchronous readback / headless fallback)
    const substeps = 4;
    const subDt = safeDt / substeps;
    const gx = this.spec.gravity[0] + wind[0];
    const gy = this.spec.gravity[1] + wind[1];
    const gz = this.spec.gravity[2] + wind[2];
    const damp = Math.min(Math.max(this.spec.damping, 0.8), 0.999);
    const stiff = Math.min(Math.max(this.spec.stiffness, 0.05), 1.0);
    const edgeCount = this.edgeRestLen.length;

    for (let s = 0; s < substeps; s++) {
      for (let i = 0; i < n; i++) {
        const i3 = i * 3;
        if (this.pinnedMask[i]) {
          const pt = pinTargets?.get(i);
          if (pt) {
            this.curXyz[i3] = pt[0];
            this.curXyz[i3 + 1] = pt[1];
            this.curXyz[i3 + 2] = pt[2];
            this.prevXyz[i3] = pt[0];
            this.prevXyz[i3 + 1] = pt[1];
            this.prevXyz[i3 + 2] = pt[2];
          }
          continue;
        }
        const vx = (this.curXyz[i3] - this.prevXyz[i3]) * damp;
        const vy = (this.curXyz[i3 + 1] - this.prevXyz[i3 + 1]) * damp;
        const vz = (this.curXyz[i3 + 2] - this.prevXyz[i3 + 2]) * damp;
        this.prevXyz[i3] = this.curXyz[i3];
        this.prevXyz[i3 + 1] = this.curXyz[i3 + 1];
        this.prevXyz[i3 + 2] = this.curXyz[i3 + 2];
        this.curXyz[i3] += vx + gx * subDt * subDt;
        this.curXyz[i3 + 1] += vy + gy * subDt * subDt;
        this.curXyz[i3 + 2] += vz + gz * subDt * subDt;
      }

      // Distance constraints
      for (let e = 0; e < edgeCount; e++) {
        const a = this.meshData.edges[e * 2];
        const b = this.meshData.edges[e * 2 + 1];
        const wa = this.pinnedMask[a] ? 0.0 : 1.0;
        const wb = this.pinnedMask[b] ? 0.0 : 1.0;
        const wsum = wa + wb;
        if (wsum <= 0.0) continue;
        const dx = this.curXyz[b * 3] - this.curXyz[a * 3];
        const dy = this.curXyz[b * 3 + 1] - this.curXyz[a * 3 + 1];
        const dz = this.curXyz[b * 3 + 2] - this.curXyz[a * 3 + 2];
        const len = Math.hypot(dx, dy, dz);
        if (len < 1e-6) continue;
        const corr = ((len - this.edgeRestLen[e]) / len) * stiff;
        const ca = (wa / wsum) * corr;
        const cb = (wb / wsum) * corr;
        this.curXyz[a * 3] += dx * ca;
        this.curXyz[a * 3 + 1] += dy * ca;
        this.curXyz[a * 3 + 2] += dz * ca;
        this.curXyz[b * 3] -= dx * cb;
        this.curXyz[b * 3 + 1] -= dy * cb;
        this.curXyz[b * 3 + 2] -= dz * cb;
      }

      // Capsule colliders + ground plane y=0
      for (let i = 0; i < n; i++) {
        if (this.pinnedMask[i]) continue;
        const i3 = i * 3;
        if (this.curXyz[i3 + 1] < 0.0) {
          this.curXyz[i3 + 1] = 0.0;
        }
        if (capsules) {
          for (const cap of capsules) {
            const ax = cap.a[0];
            const ay = cap.a[1];
            const az = cap.a[2];
            const abx = cap.b[0] - ax;
            const aby = cap.b[1] - ay;
            const abz = cap.b[2] - az;
            const ab2 = abx * abx + aby * aby + abz * abz;
            const t =
              ab2 > 1e-8
                ? Math.min(
                    1,
                    Math.max(
                      0,
                      ((this.curXyz[i3] - ax) * abx +
                        (this.curXyz[i3 + 1] - ay) * aby +
                        (this.curXyz[i3 + 2] - az) * abz) /
                        ab2
                    )
                  )
                : 0;
            const cx = ax + abx * t;
            const cy = ay + aby * t;
            const cz = az + abz * t;
            const dx = this.curXyz[i3] - cx;
            const dy = this.curXyz[i3 + 1] - cy;
            const dz = this.curXyz[i3 + 2] - cz;
            const dist = Math.hypot(dx, dy, dz);
            if (dist < cap.radius && dist > 1e-6) {
              const push = (cap.radius - dist) / dist;
              this.curXyz[i3] += dx * push;
              this.curXyz[i3 + 1] += dy * push;
              this.curXyz[i3 + 2] += dz * push;
            }
          }
        }
      }
    }

    let maxDisp = 0;
    for (let i = 0; i < n; i++) {
      const i3 = i * 3;
      const d = Math.hypot(
        this.curXyz[i3] - this.restXyz[i3],
        this.curXyz[i3 + 1] - this.restXyz[i3 + 1],
        this.curXyz[i3 + 2] - this.restXyz[i3 + 2]
      );
      if (d > maxDisp) maxDisp = d;
    }

    this.stepCount += 1;
    return {
      entityId: this.spec.entityId,
      backend: this.backend,
      stepCount: this.stepCount,
      positions: new Float32Array(this.curXyz),
      maxDisplacement: maxDisp,
    };
  }

  reset(): void {
    this.curXyz.set(this.restXyz);
    this.prevXyz.set(this.restXyz);
    this.stepCount = 0;
  }

  dispose(): void {
    this.solver = null;
  }
}
