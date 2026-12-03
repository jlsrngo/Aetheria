import type { VideoLayerSpec } from "../../../types/video";

export type KeyframeHandleType = "auto" | "aligned" | "free";
export type KeyframeInterpolation = "bezier" | "linear" | "constant";
export type FcurveExtrapolation = "constant" | "linear" | "cyclic";
export type StudioTimelineEditorMode = "tracks" | "dope" | "graph" | "nla" | "drivers";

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

function cubicAt(p0: number, p1: number, p2: number, p3: number, t: number): number {
  const u = 1 - t;
  return u * u * u * p0 + 3 * u * u * t * p1 + 3 * u * t * t * p2 + t * t * t * p3;
}

/**
 * Evaluates a cubic Bézier keyframe segment `[k0, k1]` at `frame` by monotonic `t` bisection.
 */
function evalBezierSegment(k0: AnimationKeyframe, k1: AnimationKeyframe, frame: number): number {
  const x0 = k0.frame;
  const x1 = Math.min(k1.frame, Math.max(k0.frame, k0.frame + k0.handleRight[0]));
  const x2 = Math.max(k0.frame, Math.min(k1.frame, k1.frame + k1.handleLeft[0]));
  const x3 = k1.frame;

  const y0 = k0.value;
  const y1 = k0.value + k0.handleRight[1];
  const y2 = k1.value + k1.handleLeft[1];
  const y3 = k1.value;

  let lo = 0;
  let hi = 1;
  for (let iter = 0; iter < 22; iter += 1) {
    const mid = 0.5 * (lo + hi);
    const xm = cubicAt(x0, x1, x2, x3, mid);
    if (xm < frame) lo = mid;
    else hi = mid;
  }
  return cubicAt(y0, y1, y2, y3, 0.5 * (lo + hi));
}

/**
 * Deterministically evaluates an F-Curve channel at any timeline `frame`, honoring
 * segment interpolation (`constant` / `linear` / `bezier`) and pre/post extrapolation
 * (`constant` / `linear` / `cyclic`).
 */
export function evaluateFcurveAt(channel: FcurveChannel, rawFrame: number): number {
  const kfs = sortKeyframes(channel.keyframes);
  if (kfs.length === 0) return 0;
  if (kfs.length === 1) return kfs[0].value;

  const first = kfs[0];
  const last = kfs[kfs.length - 1];
  let frame = rawFrame;

  if (frame < first.frame || frame > last.frame) {
    if (channel.extrapolation === "constant") {
      return frame < first.frame ? first.value : last.value;
    }
    if (channel.extrapolation === "linear") {
      if (frame < first.frame) {
        const next = kfs[1];
        const slope =
          first.interpolation === "bezier" && Math.abs(first.handleRight[0]) > 1e-4
            ? first.handleRight[1] / first.handleRight[0]
            : (next.value - first.value) / Math.max(1e-4, next.frame - first.frame);
        return first.value + (frame - first.frame) * slope;
      }
      const prev = kfs[kfs.length - 2];
      const slope =
        prev.interpolation === "bezier" && Math.abs(last.handleLeft[0]) > 1e-4
          ? last.handleLeft[1] / last.handleLeft[0]
          : (last.value - prev.value) / Math.max(1e-4, last.frame - prev.frame);
      return last.value + (frame - last.frame) * slope;
    }
    // cyclic
    const span = last.frame - first.frame;
    if (span <= 1e-4) return first.value;
    const shifted = ((frame - first.frame) % span + span) % span;
    frame = first.frame + shifted;
  }

  for (let i = 0; i < kfs.length - 1; i += 1) {
    const a = kfs[i];
    const b = kfs[i + 1];
    if (frame <= b.frame || i === kfs.length - 2) {
      if (b.frame - a.frame <= 1e-5 || a.interpolation === "constant") {
        return frame >= b.frame ? b.value : a.value;
      }
      if (a.interpolation === "linear") {
        const u = Math.max(0, Math.min(1, (frame - a.frame) / (b.frame - a.frame)));
        return a.value + (b.value - a.value) * u;
      }
      return evalBezierSegment(a, b, frame);
    }
  }
  return last.value;
}

export interface EvaluatedNlaStrip {
  stripId: string;
  actionName: string;
  phase: number;
  weight: number;
  blendMode: "replace" | "add";
}

export function evaluateNlaStripsAt(
  strips: NlaStrip[],
  layerId: string,
  frame: number,
): EvaluatedNlaStrip[] {
  const active: EvaluatedNlaStrip[] = [];
  for (const s of strips) {
    if (s.layerId !== layerId) continue;
    const baseLen = Math.max(1, (s.endFrame - s.startFrame) * Math.max(0.1, s.scale));
    const totalLen = baseLen * Math.max(1, s.repeat);
    if (frame < s.startFrame || frame > s.startFrame + totalLen) continue;
    const local = frame - s.startFrame;
    const phase = (local % baseLen) / baseLen;
    active.push({
      stripId: s.id,
      actionName: s.actionName,
      phase,
      weight: Math.max(0, Math.min(1, s.weight)),
      blendMode: s.blendMode,
    });
  }
  return active;
}

/**
 * Evaluates a declarative property driver safely without `eval()` or dynamic JS execution.
 */
export function evaluateDriverAt(driver: PropertyDriver, frame: number, fps: number): number {
  const safeFps = Math.max(1, fps);
  const timeSec = frame / safeFps;
  let base = 0;
  switch (driver.sourceKind) {
    case "frame":
      base = frame;
      break;
    case "time":
      base = timeSec;
      break;
    case "sin":
      base = Math.sin(timeSec * Math.max(0, driver.frequency) * Math.PI * 2);
      break;
    case "cos":
      base = Math.cos(timeSec * Math.max(0, driver.frequency) * Math.PI * 2);
      break;
  }
  let val = base * driver.multiplier + driver.offset;
  if (typeof driver.clampMin === "number" && Number.isFinite(driver.clampMin)) {
    val = Math.max(driver.clampMin, val);
  }
  if (typeof driver.clampMax === "number" && Number.isFinite(driver.clampMax)) {
    val = Math.min(driver.clampMax, val);
  }
  return Number.isFinite(val) ? val : 0;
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

export interface EvaluatedNexusMotionOverrides {
  byLayer: Record<string, Record<string, number>>;
  activeNlaActions: Record<string, string[]>;
  activeNlaStates: Record<string, EvaluatedNlaStrip[]>;
}

/**
 * Evaluates persisted `NexusVideoProps` (`layerOffsets`, `fcurveChannels`, `nlaStrips`, `propertyDrivers`)
 * at `frame` / `fps` so preview stages and exporters read one unified motion state.
 */
export function evaluateNexusMotionOverridesAt(
  props: Record<string, unknown> | undefined,
  frame: number,
  fps: number,
): EvaluatedNexusMotionOverrides {
  const byLayer: Record<string, Record<string, number>> = {};
  const activeNlaActions: Record<string, string[]> = {};
  const activeNlaStates: Record<string, EvaluatedNlaStrip[]> = {};
  if (!props) {
    return { byLayer, activeNlaActions, activeNlaStates };
  }

  const ensureLayer = (id: string) => {
    if (!byLayer[id]) byLayer[id] = {};
    return byLayer[id];
  };

  const layerOffsets = props.layerOffsets as
    | Record<string, { x?: number; y?: number }>
    | undefined;
  if (layerOffsets && typeof layerOffsets === "object") {
    for (const [layerId, off] of Object.entries(layerOffsets)) {
      if (!off) continue;
      const bucket = ensureLayer(layerId);
      if (typeof off.x === "number" && Number.isFinite(off.x)) bucket.offsetX = off.x;
      if (typeof off.y === "number" && Number.isFinite(off.y)) bucket.offsetY = off.y;
    }
  }

  const channels = props.fcurveChannels as FcurveChannel[] | undefined;
  if (Array.isArray(channels)) {
    for (const ch of channels) {
      if (!ch?.layerId || !ch?.property) continue;
      const val = evaluateFcurveAt(ch, frame);
      if (Number.isFinite(val)) {
        ensureLayer(ch.layerId)[ch.property] = val;
      }
    }
  }

  const drivers = props.propertyDrivers as PropertyDriver[] | undefined;
  if (Array.isArray(drivers)) {
    for (const drv of drivers) {
      if (!drv?.targetLayerId || !drv?.targetProp) continue;
      const val = evaluateDriverAt(drv, frame, fps);
      if (Number.isFinite(val)) {
        ensureLayer(drv.targetLayerId)[drv.targetProp] = val;
      }
    }
  }

  const strips = props.nlaStrips as NlaStrip[] | undefined;
  if (Array.isArray(strips)) {
    const layerIds = new Set<string>();
    for (const st of strips) {
      if (st?.layerId && st?.actionName) {
        layerIds.add(st.layerId);
      }
    }
    for (const layerId of layerIds) {
      const evaluated = evaluateNlaStripsAt(strips, layerId, frame).filter(
        (entry) => entry.weight > 0,
      );
      if (evaluated.length > 0) {
        activeNlaStates[layerId] = evaluated;
        activeNlaActions[layerId] = evaluated.map((entry) => entry.actionName);
      }
    }
  }

  return { byLayer, activeNlaActions, activeNlaStates };
}
