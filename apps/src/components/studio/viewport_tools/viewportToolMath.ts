export type GizmoMode = "translate" | "rotate" | "scale";
export type ViewportToolMode = "select" | "gizmo" | "sculpt" | "weight_paint" | "texture_paint";

export interface GizmoEditPayload {
  sceneId: string;
  entityId: string;
  rebakeMaterial: false;
  translate?: [number, number, number];
  rotateDeg?: [number, number, number];
  scale?: [number, number, number];
}

/** Builds a `/api/studio/unified/edit` transform payload for one discrete axis step. */
export function buildGizmoEditPayload(
  sceneId: string,
  entityId: string,
  mode: GizmoMode,
  axis: 0 | 1 | 2,
  sign: -1 | 1,
  stepFactor = 1.0,
): GizmoEditPayload {
  const payload: GizmoEditPayload = {
    sceneId,
    entityId,
    rebakeMaterial: false,
  };
  if (mode === "translate") {
    const delta: [number, number, number] = [0, 0, 0];
    delta[axis] = Number((sign * 0.04 * stepFactor).toFixed(4));
    payload.translate = delta;
  } else if (mode === "rotate") {
    const delta: [number, number, number] = [0, 0, 0];
    delta[axis] = Number((sign * 12 * stepFactor).toFixed(3));
    payload.rotateDeg = delta;
  } else {
    const sc: [number, number, number] = [1, 1, 1];
    sc[axis] = sign > 0 ? 1 + 0.08 * stepFactor : Math.max(0.2, 1 - 0.08 * stepFactor);
    payload.scale = sc;
  }
  return payload;
}

export function clampBrushRadius(radius: number): number {
  return Number.isFinite(radius) ? Math.max(0.01, Math.min(2.0, radius)) : 0.12;
}

export function clampBrushStrength(strength: number): number {
  return Number.isFinite(strength) ? Math.max(0.01, Math.min(1.0, strength)) : 0.45;
}

/** Smooth cubic Wendland-style brush falloff in `[0, 1]` over `[0, radius]`. */
export function computeBrushFalloff(dist: number, radius: number): number {
  const r = clampBrushRadius(radius);
  if (!Number.isFinite(dist) || dist < 0 || dist >= r) return 0;
  const u = dist / r;
  const oneMinus = 1 - u;
  return oneMinus * oneMinus * (1 + 2 * u);
}
