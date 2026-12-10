// UV editor math (roadmap M31, headless-first): UV islands, bounds, and island
// transforms over plain triangle/UV data. Mirrors the conditioning crate's UV
// pipeline concepts (`core/conditioning/src/uv.rs`) on the TypeScript side so the
// (minimal) editor surface and LLM tools share one tested implementation.

export interface UvTriangle {
  /** Per-corner UV coordinates (typically 3 corners). */
  uv: Array<[number, number]>;
}

export interface UvBounds {
  minU: number;
  minV: number;
  maxU: number;
  maxV: number;
}

export function uvBounds(tris: UvTriangle[]): UvBounds | null {
  let minU = Infinity;
  let minV = Infinity;
  let maxU = -Infinity;
  let maxV = -Infinity;
  let seen = false;
  for (const tri of tris) {
    for (const [u, v] of tri.uv) {
      seen = true;
      minU = Math.min(minU, u);
      minV = Math.min(minV, v);
      maxU = Math.max(maxU, u);
      maxV = Math.max(maxV, v);
    }
  }
  return seen ? { minU, minV, maxU, maxV } : null;
}

function quantizeKey(u: number, v: number): string {
  return `${Math.round(u * 10000)},${Math.round(v * 10000)}`;
}

/**
 * Groups triangles into UV islands: triangles are connected when they share a UV
 * edge (both endpoints equal within quantization). Returns island index lists
 * sorted by descending size.
 */
export function uvIslands(tris: UvTriangle[]): number[][] {
  const parent = tris.map((_, i) => i);
  const find = (a: number): number => {
    let root = a;
    while (parent[root] !== root) root = parent[root];
    let cur = a;
    while (parent[cur] !== root) {
      const next = parent[cur];
      parent[cur] = root;
      cur = next;
    }
    return root;
  };
  const union = (a: number, b: number) => {
    const ra = find(a);
    const rb = find(b);
    if (ra !== rb) parent[rb] = ra;
  };

  const edgeOwners = new Map<string, number>();
  tris.forEach((tri, triIdx) => {
    const n = tri.uv.length;
    for (let i = 0; i < n; i += 1) {
      const a = tri.uv[i];
      const b = tri.uv[(i + 1) % n];
      const ka = quantizeKey(a[0], a[1]);
      const kb = quantizeKey(b[0], b[1]);
      const key = ka < kb ? `${ka}|${kb}` : `${kb}|${ka}`;
      const owner = edgeOwners.get(key);
      if (owner === undefined) edgeOwners.set(key, triIdx);
      else union(owner, triIdx);
    }
  });

  const groups = new Map<number, number[]>();
  tris.forEach((_, i) => {
    const root = find(i);
    const group = groups.get(root) ?? [];
    group.push(i);
    groups.set(root, group);
  });
  return [...groups.values()].sort((a, b) => b.length - a.length);
}

export interface UvIslandTransform {
  translate?: [number, number];
  rotateDeg?: number;
  scale?: number;
}

/**
 * Applies translate/rotate/scale (around the island centroid) to the UVs of the
 * selected triangles, returning a transformed copy of the whole triangle list.
 */
export function transformUvIsland(
  tris: UvTriangle[],
  island: number[],
  transform: UvIslandTransform,
): UvTriangle[] {
  const selected = new Set(island);
  const islandBounds = uvBounds(island.map((i) => tris[i]).filter(Boolean));
  const pivotU = islandBounds ? (islandBounds.minU + islandBounds.maxU) / 2 : 0;
  const pivotV = islandBounds ? (islandBounds.minV + islandBounds.maxV) / 2 : 0;
  const angle = ((transform.rotateDeg ?? 0) * Math.PI) / 180;
  const cos = Math.cos(angle);
  const sin = Math.sin(angle);
  const scale = transform.scale ?? 1;
  const [du, dv] = transform.translate ?? [0, 0];

  return tris.map((tri, idx) => {
    if (!selected.has(idx)) return tri;
    return {
      uv: tri.uv.map(([u, v]) => {
        const dx = (u - pivotU) * scale;
        const dy = (v - pivotV) * scale;
        const rx = dx * cos - dy * sin;
        const ry = dx * sin + dy * cos;
        return [pivotU + rx + du, pivotV + ry + dv] as [number, number];
      }),
    };
  });
}
