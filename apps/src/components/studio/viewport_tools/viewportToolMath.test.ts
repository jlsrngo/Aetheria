import { describe, expect, it } from "vitest";
import {
  buildGizmoEditPayload,
  clampBrushRadius,
  clampBrushStrength,
  computeBrushFalloff,
} from "./viewportToolMath";

describe("viewportToolMath", () => {
  it("builds exact translate, rotate, and scale gizmo payloads", () => {
    expect(buildGizmoEditPayload("s1", "head", "translate", 1, 1)).toEqual({
      sceneId: "s1",
      entityId: "head",
      rebakeMaterial: false,
      translate: [0, 0.04, 0],
    });
    expect(buildGizmoEditPayload("s1", "arm_l", "rotate", 2, -1)).toEqual({
      sceneId: "s1",
      entityId: "arm_l",
      rebakeMaterial: false,
      rotateDeg: [0, 0, -12],
    });
    expect(buildGizmoEditPayload("s1", "torso", "scale", 0, 1)).toEqual({
      sceneId: "s1",
      entityId: "torso",
      rebakeMaterial: false,
      scale: [1.08, 1, 1],
    });
  });

  it("evaluates monotonic smooth brush falloff inside radius and zero outside", () => {
    expect(computeBrushFalloff(0, 0.2)).toBeCloseTo(1.0, 5);
    expect(computeBrushFalloff(0.1, 0.2)).toBeGreaterThan(0.2);
    expect(computeBrushFalloff(0.1, 0.2)).toBeLessThan(0.9);
    expect(computeBrushFalloff(0.2, 0.2)).toBe(0);
    expect(computeBrushFalloff(0.35, 0.2)).toBe(0);
    expect(clampBrushRadius(-1)).toBe(0.01);
    expect(clampBrushStrength(5)).toBe(1.0);
  });

  it("supports optional grid/angle snap and local/world orientation", () => {
    const snappedT = buildGizmoEditPayload("s1", "prop", "translate", 0, 1, 2.0, {
      gridSnap: true,
      snapIncrement: 0.05,
      orientation: "local",
    });
    expect(snappedT.translate).toEqual([0.1, 0, 0]);
    expect(snappedT.orientation).toBe("local");

    const snappedR = buildGizmoEditPayload("s1", "prop", "rotate", 1, 1, 1.0, {
      gridSnap: true,
      snapIncrement: 15,
    });
    expect(snappedR.rotateDeg).toEqual([0, 15, 0]);
  });
});
