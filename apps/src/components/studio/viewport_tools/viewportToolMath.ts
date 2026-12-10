export type GizmoMode = "translate" | "rotate" | "scale";
export type ViewportToolMode = "select" | "gizmo" | "sculpt" | "weight_paint" | "texture_paint";
export type TransformOrientation = "world" | "local";

export interface GizmoStepOptions {
  gridSnap?: boolean;
  snapIncrement?: number;
  orientation?: TransformOrientation;
}

export interface GizmoEditPayload {
  sceneId: string;
  entityId: string;
  rebakeMaterial: false;
  translate?: [number, number, number];
  rotateDeg?: [number, number, number];
  scale?: [number, number, number];
  orientation?: TransformOrientation;
}

export function snapGridDelta(value: number, increment = 0.05): number {
  const inc = Number.isFinite(increment) && increment > 1e-4 ? increment : 0.05;
  return Number((Math.round(value / inc) * inc).toFixed(4));
}

export function snapAngleDeg(angleDeg: number, incrementDeg = 15): number {
  const inc = Number.isFinite(incrementDeg) && incrementDeg > 0.1 ? incrementDeg : 15;
  return Number((Math.round(angleDeg / inc) * inc).toFixed(3));
}

/** Builds a `/api/studio/unified/edit` transform payload for one discrete axis step. */
export function buildGizmoEditPayload(
  sceneId: string,
  entityId: string,
  mode: GizmoMode,
  axis: 0 | 1 | 2,
  sign: -1 | 1,
  stepFactor = 1.0,
  options?: GizmoStepOptions,
): GizmoEditPayload {
  const payload: GizmoEditPayload = {
    sceneId,
    entityId,
    rebakeMaterial: false,
  };
  if (options?.orientation) {
    payload.orientation = options.orientation;
  }
  if (mode === "translate") {
    const delta: [number, number, number] = [0, 0, 0];
    const raw = sign * 0.04 * stepFactor;
    delta[axis] = options?.gridSnap
      ? snapGridDelta(raw, options.snapIncrement ?? 0.05)
      : Number(raw.toFixed(4));
    payload.translate = delta;
  } else if (mode === "rotate") {
    const delta: [number, number, number] = [0, 0, 0];
    const raw = sign * 12 * stepFactor;
    delta[axis] = options?.gridSnap
      ? snapAngleDeg(raw, options.snapIncrement ?? 15)
      : Number(raw.toFixed(3));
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
