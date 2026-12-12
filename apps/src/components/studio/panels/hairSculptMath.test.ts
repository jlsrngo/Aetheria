import { describe, expect, it } from "vitest";
import { HAIR_BRUSHES, hairBrushFalloff, hairBrushWeight } from "./hairSculptMath";

describe("hair sculpt math", () => {
  it("exposes the 16-brush palette", () => {
    expect(HAIR_BRUSHES).toHaveLength(16);
    const ids = HAIR_BRUSHES.map((b) => b.id);
    for (const id of ["add", "comb", "cut", "density", "snake_hook", "selection_paint"]) {
      expect(ids).toContain(id);
    }
    expect(new Set(ids).size).toBe(16);
  });

  it("mirrors the Rust linear falloff", () => {
    expect(hairBrushFalloff(0, 2)).toBe(1);
    expect(hairBrushFalloff(1, 2)).toBe(0.5);
    expect(hairBrushFalloff(3, 2)).toBe(0);
    expect(hairBrushFalloff(1, 0)).toBe(0);
    expect(hairBrushWeight({ x: 0, y: 0, z: 0 }, { x: 0, y: 0, z: 0 }, 2, 0.5)).toBe(0.5);
    expect(hairBrushWeight({ x: 3, y: 4, z: 0 }, { x: 0, y: 0, z: 0 }, 5, 1)).toBe(0);
  });
});
