import { describe, expect, it } from "vitest";
import {
  transformUvIsland,
  uvBounds,
  uvIslands,
  type UvTriangle,
} from "./uvEditorMath";

// Two triangles forming one quad (shared UV edge), plus one disconnected triangle.
const tris: UvTriangle[] = [
  { uv: [[0, 0], [1, 0], [1, 1]] },
  { uv: [[0, 0], [1, 1], [0, 1]] },
  { uv: [[2, 2], [3, 2], [3, 3]] },
];

describe("uv editor math", () => {
  it("finds islands by shared UV edges", () => {
    const islands = uvIslands(tris);
    expect(islands).toHaveLength(2);
    expect(islands[0]).toHaveLength(2);
    expect(islands[1]).toHaveLength(1);
    expect(uvBounds(tris)).toEqual({ minU: 0, minV: 0, maxU: 3, maxV: 3 });
    expect(uvBounds([])).toBeNull();
  });

  it("transforms only the selected island", () => {
    const islands = uvIslands(tris);
    const moved = transformUvIsland(tris, islands[1], { translate: [10, -2] });
    expect(uvBounds([moved[2]])).toEqual({ minU: 12, minV: 0, maxU: 13, maxV: 1 });
    expect(moved[0]).toEqual(tris[0]);

    const rotated = transformUvIsland(tris, islands[0], { rotateDeg: 90 });
    const b = uvBounds(islands[0].map((i) => rotated[i]));
    // 1x1 quad rotated 90 degrees around its centroid stays within [0,0]-[1,1].
    expect(b).not.toBeNull();
    expect(Math.abs(b!.minU)).toBeLessThan(1e-9);
    expect(Math.abs(b!.maxU - 1)).toBeLessThan(1e-9);
  });
});
