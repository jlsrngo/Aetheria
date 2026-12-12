import { describe, expect, it } from "vitest";
import {
  FORCE_FIELD_KINDS,
  PHYSICS_PRESETS,
  PHYSICS_TABS,
  bakeProgress,
  cacheFrameLabel,
} from "./physicsPanelMath";

describe("physics panel math", () => {
  it("covers every K-SIM23 tab with its owning kernel", () => {
    const ids = PHYSICS_TABS.map((t) => t.id);
    for (const id of ["cloth", "rigid_body", "rigid_constraint", "fluid_domain", "force_fields", "dynamic_paint", "ocean", "collision"]) {
      expect(ids).toContain(id);
    }
    expect(PHYSICS_TABS.every((t) => t.kernel.length > 0)).toBe(true);
  });

  it("lists the 13 force-field kinds", () => {
    expect(FORCE_FIELD_KINDS).toHaveLength(13);
    expect(FORCE_FIELD_KINDS).toContain("wind");
    expect(FORCE_FIELD_KINDS).toContain("lennard_jones");
    expect(new Set(FORCE_FIELD_KINDS).size).toBe(13);
  });

  it("ships the seven physics presets", () => {
    expect(PHYSICS_PRESETS.map((p) => p.id)).toEqual([
      "silk",
      "cotton",
      "leather",
      "rubber",
      "water",
      "honey",
      "campfire_smoke",
    ]);
    const water = PHYSICS_PRESETS.find((p) => p.id === "water")!;
    expect(water.params.viscosityBase).toBe(1e-6);
  });

  it("computes clamped bake progress and frame labels", () => {
    expect(bakeProgress(15, 30)).toBe(0.5);
    expect(bakeProgress(45, 30)).toBe(1);
    expect(bakeProgress(-5, 30)).toBe(0);
    expect(bakeProgress(0, 0)).toBe(1);
    expect(cacheFrameLabel(60, 30)).toBe("60 / 2.00s");
    expect(cacheFrameLabel(-10, 30)).toBe("0 / 0.00s");
  });
});
