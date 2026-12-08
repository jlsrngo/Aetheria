import { describe, expect, it } from "vitest";
import {
  buildViewProjMatrix,
  computeAxisDragDelta,
  computeStudioCamera,
  hitTestGizmoAxis,
  projectWorldToScreen,
  recomputeSmoothNormals,
} from "./unifiedWebglViewport";

describe("unifiedWebglViewport", () => {
  it("projects character centroid into viewport center and matches Rust camera orbit", () => {
    const cam = computeStudioCamera({
      orbitDeg: 0,
      pitchDeg: 0,
      distance: 3.1,
      pan: [0, 0],
    });
    expect(cam.target[1]).toBeCloseTo(0.95, 5);
    expect(cam.eye[2]).toBeCloseTo(3.1, 4);

    const vp = buildViewProjMatrix(cam, 1.0);
    const center = projectWorldToScreen([0, 0.95, 0], vp, 400, 400);
    expect(center).not.toBeNull();
    expect(center![0]).toBeCloseTo(200, 1);
    expect(center![1]).toBeCloseTo(200, 1);
  });

  it("hit-tests 3D X/Y/Z transform gizmo axes and projects screen drag to meters", () => {
    const cam = computeStudioCamera({
      orbitDeg: 25,
      pitchDeg: 12,
      distance: 3.0,
      pan: [0, 0],
    });
    const vp = buildViewProjMatrix(cam, 1.0);
    const origin: [number, number, number] = [0, 1.0, 0];
    const yTip = projectWorldToScreen([0, 1.28, 0], vp, 400, 400)!;
    const hitY = hitTestGizmoAxis(yTip[0], yTip[1], origin, vp, 400, 400, 0.28, 14);
    expect(hitY).toBe(1);

    // Dragging straight upward on screen (-dy) produces positive +Y world delta
    const dyMeters = computeAxisDragDelta(1, 0, -40, origin, vp, 400, 400, 0.28);
    expect(dyMeters).toBeGreaterThan(0.05);
  });

  it("recomputes unit smooth normals for live deformed tinyNeDO cloth meshes", () => {
    const pos = new Float32Array([
      0, 0, 0,
      1, 0, 0,
      0, 1, 0,
    ]);
    const idx = new Uint32Array([0, 1, 2]);
    const nrm = recomputeSmoothNormals(pos, idx);
    expect(nrm.length).toBe(9);
    // Counter-clockwise XY triangle has +Z normal
    expect(nrm[2]).toBeCloseTo(1, 4);
    expect(nrm[5]).toBeCloseTo(1, 4);
    expect(nrm[8]).toBeCloseTo(1, 4);
  });
});
