import type { VideoLayerSpec } from "../../../types/video";

/**
 * K-MOT14: curve/NLA/driver *evaluation* no longer lives in TypeScript.
 * The sole authority is Rust `core/motion`, reached through
 * `POST /api/studio/motion/sample` (see `motionSampleClient.ts`). This module
 * keeps only the shared editor types, the drag-time handle-linking helper
 * (`recomputeKeyframeHandles`, a pure editor interaction helper), and the
 * default channel builder.
 */

export type KeyframeHandleType = "auto" | "aligned" | "free";
export type KeyframeInterpolation = "bezier" | "linear" | "constant";
export type FcurveExtrapolation = "constant" | "linear" | "cyclic" | "cycleWithOffset" | "bounce";
export type StudioTimelineEditorMode = "tracks" | "dope" | "graph" | "nla" | "drivers";

/**
 * Blender-style F-Curve modifier (roadmap M20 headless parity with Rust `core/motion`
 * `FcurveModifier`): applied in stack order after base curve evaluation.
 */
export type FcurveModifierSpec =
  | { type: "generator"; coefficients: [number, number, number, number]; additive: boolean }
  | {
      type: "fnGenerator";
      kind: "sine" | "cosine" | "square" | "triangle" | "sawtooth";
      amplitude: number;
      phase: number;
      frequency: number;
      offset: number;
    }
  | { type: "envelope"; points: Array<[number, number]>; influence: number }
  | { type: "cycles"; before: number; after: number; mode: "absolute" | "offset" }
  | { type: "noise"; scale: number; strength: number; phase: number; depth: number }
  | { type: "limits"; min?: number; max?: number }
  | { type: "stepped"; step: number; offset: number }
  | { type: "smooth"; iterations: number; factor: number };

export interface AnimationKeyframe {
  id: string;
  frame: number;
  value: number;
  interpolation: KeyframeInterpolation;
  handleType: KeyframeHandleType;
  /** Offset `[dx_frames, dy_value]` from keyframe to incoming left Bézier handle. */
  handleLeft: [number, number];
  /** Offset `[dx_frames, dy_value]` from keyframe to outgoing right Bézier handle. */
  handleRight: [number, number];
}

export interface FcurveChannel {
  id: string;
  layerId: string;
  label: string;
  property: string;
  extrapolation: FcurveExtrapolation;
  keyframes: AnimationKeyframe[];
  /** Optional F-Curve modifier stack (M01 parity with Rust `FcurveSpec`). */
  modifiers?: FcurveModifierSpec[];
}

export interface NlaStrip {
  id: string;
  trackName: string;
  layerId: string;
  actionName: string;
  startFrame: number;
  endFrame: number;
  repeat: number;
  scale: number;
  blendMode: "replace" | "add";
  weight: number;
}

export interface PropertyDriver {
  id: string;
  targetLayerId: string;
  targetProp: string;
  sourceKind: "frame" | "time" | "sin" | "cos";
  frequency: number;
  multiplier: number;
  offset: number;
  clampMin?: number;
  clampMax?: number;
}

function sortKeyframes(kfs: AnimationKeyframe[]): AnimationKeyframe[] {
  return [...kfs].sort((a, b) => a.frame - b.frame);
}

/**
 * Recomputes smooth Catmull-Rom / clamped handles on keyframes whose `handleType` is `"auto"`,
 * and enforces collinearity on `"aligned"` handles. `"free"` handles remain untouched.
 */
export function recomputeKeyframeHandles(keyframes: AnimationKeyframe[]): AnimationKeyframe[] {
  const sorted = sortKeyframes(keyframes);
  const n = sorted.length;
  return sorted.map((kf, i) => {
    const prev = i > 0 ? sorted[i - 1] : null;
    const next = i + 1 < n ? sorted[i + 1] : null;
    const leftSpan = prev ? Math.max(1, (kf.frame - prev.frame) / 3) : 5;
    const rightSpan = next ? Math.max(1, (next.frame - kf.frame) / 3) : 5;

    if (kf.handleType === "auto") {
      let slope = 0;
      if (prev && next) {
        const dt = Math.max(1, next.frame - prev.frame);
        slope = (next.value - prev.value) / dt;
        // Clamp overshoot at local extrema (Blender Auto-Clamped behavior)
        if ((next.value - kf.value) * (kf.value - prev.value) <= 0) {
          slope = 0;
        }
      } else if (next) {
        slope = (next.value - kf.value) / Math.max(1, next.frame - kf.frame);
      } else if (prev) {
        slope = (kf.value - prev.value) / Math.max(1, kf.frame - prev.frame);
      }
      return {
        ...kf,
        handleLeft: [-leftSpan, -slope * leftSpan],
        handleRight: [rightSpan, slope * rightSpan],
      };
    }

    if (kf.handleType === "aligned") {
      const rx = Math.max(0.5, kf.handleRight[0]);
      const ry = kf.handleRight[1];
      const rLen = Math.hypot(rx, ry) || 1;
      const lLen = Math.max(0.5, Math.hypot(kf.handleLeft[0], kf.handleLeft[1]));
      return {
        ...kf,
        handleLeft: [-(rx / rLen) * lLen, -(ry / rLen) * lLen],
        handleRight: [rx, ry],
      };
    }

    return kf;
  });
}
export function buildDefaultFcurveChannels(
  layers: VideoLayerSpec[],
  durationInFrames: number,
): FcurveChannel[] {
  const target = layers[0];
  const layerId = target?.id || "comp-root";
  const label = target?.label || "Main Layer";
  const end = Math.max(30, durationInFrames - 1);
  const mid = Math.round(end * 0.45);
  return [
    {
      id: `fcurve-${layerId}-opacity`,
      layerId,
      label: `${label} · Opacity`,
      property: "opacity",
      extrapolation: "constant",
      keyframes: recomputeKeyframeHandles([
        {
          id: "kf-0",
          frame: 0,
          value: 0,
          interpolation: "bezier",
          handleType: "auto",
          handleLeft: [-4, 0],
          handleRight: [6, 0.35],
        },
        {
          id: "kf-1",
          frame: mid,
          value: 1,
          interpolation: "bezier",
          handleType: "auto",
          handleLeft: [-6, 0],
          handleRight: [6, 0],
        },
        {
          id: "kf-2",
          frame: end,
          value: 1,
          interpolation: "bezier",
          handleType: "auto",
          handleLeft: [-6, 0],
          handleRight: [4, 0],
        },
      ]),
    },
    {
      id: `fcurve-${layerId}-offsetY`,
      layerId,
      label: `${label} · Offset Y`,
      property: "offsetY",
      extrapolation: "constant",
      keyframes: recomputeKeyframeHandles([
        {
          id: "kf-y-0",
          frame: 0,
          value: 40,
          interpolation: "bezier",
          handleType: "aligned",
          handleLeft: [-4, 0],
          handleRight: [8, -25],
        },
        {
          id: "kf-y-1",
          frame: end,
          value: 0,
          interpolation: "bezier",
          handleType: "auto",
          handleLeft: [-8, 0],
          handleRight: [4, 0],
        },
      ]),
    },
  ];
}
