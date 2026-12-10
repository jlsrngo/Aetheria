import type { VideoLayerSpec } from "../../../types/video";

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

function evalInsideSorted(kfs: AnimationKeyframe[], frame: number): number {
  const first = kfs[0];
  const last = kfs[kfs.length - 1];
  if (kfs.length === 1) return first.value;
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

function wrapIntoSpan(frame: number, first: number, last: number): { wrapped: number; cycles: number } {
  const span = last - first;
  if (span <= 1e-9) return { wrapped: first, cycles: 0 };
  const rel = frame - first;
  let cycles = Math.floor(rel / span);
  let wrappedRel = rel - cycles * span;
  if (wrappedRel > span - 1e-9 && rel > 0) {
    wrappedRel = span;
    cycles -= 1;
  }
  return { wrapped: first + Math.max(0, Math.min(span, wrappedRel)), cycles };
}

function bounceIntoSpan(frame: number, first: number, last: number): number {
  const span = last - first;
  if (span <= 1e-9) return first;
  const rel = (((frame - first) % (2 * span)) + 2 * span) % (2 * span);
  return first + (rel <= span ? rel : 2 * span - rel);
}

function smoothValues(kfs: AnimationKeyframe[], iterations: number, factor: number): AnimationKeyframe[] {
  let current = kfs.map((k) => ({ ...k }));
  if (current.length < 3) return current;
  const f = Math.max(0, Math.min(1, factor));
  for (let n = 0; n < iterations; n += 1) {
    const prev = current.map((k) => k.value);
    current = current.map((k, i) =>
      i === 0 || i === current.length - 1
        ? k
        : { ...k, value: prev[i] + ((prev[i - 1] + prev[i + 1]) / 2 - prev[i]) * f },
    );
  }
  return current;
}

function latticeHash(n: number, phase: number): number {
  const s = Math.sin(n * 127.1 + phase * 311.7) * 43758.5453123;
  return (s - Math.floor(s)) * 2 - 1;
}

function fcurveNoise1d(t: number, scale: number, phase: number, depth: number): number {
  const safeScale = Number.isFinite(scale) && scale > 1e-6 ? scale : 1;
  const octaves = Math.max(1, Math.min(8, Math.floor(depth) || 1));
  let sum = 0;
  let norm = 0;
  let amp = 1;
  let freq = safeScale;
  for (let o = 0; o < octaves; o += 1) {
    const x = t * freq + phase;
    const n0 = Math.floor(x);
    const frac = x - n0;
    const u = frac * frac * (3 - 2 * frac);
    sum += (latticeHash(n0, phase) * (1 - u) + latticeHash(n0 + 1, phase) * u) * amp;
    norm += amp;
    amp *= 0.5;
    freq *= 2;
  }
  return norm > 1e-9 ? sum / norm : 0;
}

function envelopeAt(points: Array<[number, number]>, t: number): number {
  if (points.length === 0) return 1;
  const sorted = [...points].sort((a, b) => a[0] - b[0]);
  if (t <= sorted[0][0]) return sorted[0][1];
  const last = sorted[sorted.length - 1];
  if (t >= last[0]) return last[1];
  for (let i = 0; i < sorted.length - 1; i += 1) {
    const [t0, v0] = sorted[i];
    const [t1, v1] = sorted[i + 1];
    if (t >= t0 && t <= t1) {
      const span = Math.abs(t1 - t0);
      return span <= 1e-9 ? v1 : v0 + (v1 - v0) * ((t - t0) / span);
    }
  }
  return last[1];
}

function evalWithExtrapolation(
  kfs: AnimationKeyframe[],
  frame: number,
  mode: FcurveExtrapolation,
): number {
  const first = kfs[0];
  const last = kfs[kfs.length - 1];
  if (frame >= first.frame && frame <= last.frame) {
    return evalInsideSorted(kfs, frame);
  }
  if (mode === "constant") {
    return frame < first.frame ? first.value : last.value;
  }
  if (mode === "linear") {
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
  if (mode === "bounce") {
    return evalInsideSorted(kfs, bounceIntoSpan(frame, first.frame, last.frame));
  }
  const { wrapped, cycles } = wrapIntoSpan(frame, first.frame, last.frame);
  const base = evalInsideSorted(kfs, wrapped);
  if (mode === "cycleWithOffset") {
    return base + cycles * (last.value - first.value);
  }
  return base;
}

function evalCycles(
  kfs: AnimationKeyframe[],
  frame: number,
  spec: Extract<FcurveModifierSpec, { type: "cycles" }>,
): number {
  const first = kfs[0];
  const last = kfs[kfs.length - 1];
  const spanV = last.value - first.value;
  const { wrapped, cycles } = wrapIntoSpan(frame, first.frame, last.frame);
  if (frame < first.frame) {
    const needed = -cycles;
    if (spec.before >= 0 && needed > spec.before) {
      return spec.mode === "absolute" ? first.value : first.value - spec.before * spanV;
    }
    const base = evalInsideSorted(kfs, wrapped);
    return spec.mode === "offset" ? base + cycles * spanV : base;
  }
  const needed = cycles;
  if (spec.after >= 0 && needed > spec.after) {
    return spec.mode === "absolute" ? last.value : last.value + spec.after * spanV;
  }
  const base = evalInsideSorted(kfs, wrapped);
  return spec.mode === "offset" ? base + cycles * spanV : base;
}

/**
 * Deterministically evaluates an F-Curve channel at any timeline `frame`, honoring
 * segment interpolation (`constant` / `linear` / `bezier`), per-curve extrapolation
 * (`constant` / `linear` / `cyclic` / `cycleWithOffset` / `bounce`), and the optional
 * F-Curve modifier stack (M20 parity with Rust `interpolate_keyframes_scalar_ex`).
 */
export function evaluateFcurveAt(channel: FcurveChannel, rawFrame: number): number {
  const sorted = sortKeyframes(channel.keyframes);
  if (sorted.length === 0) return 0;
  const modifiers = channel.modifiers ?? [];

  const smooth = modifiers.find((m) => m.type === "smooth");
  const kfs = smooth && smooth.type === "smooth" ? smoothValues(sorted, smooth.iterations, smooth.factor) : sorted;

  let tBase = rawFrame;
  const stepped = modifiers.find((m) => m.type === "stepped");
  if (stepped && stepped.type === "stepped" && stepped.step > 1e-6 && Number.isFinite(stepped.step)) {
    tBase = stepped.offset + Math.floor((rawFrame - stepped.offset) / stepped.step) * stepped.step;
  }

  const first = kfs[0];
  const last = kfs[kfs.length - 1];
  let value: number;
  if (kfs.length === 1) {
    value = first.value;
  } else if (tBase < first.frame || tBase > last.frame) {
    const cycles = modifiers.find((m) => m.type === "cycles");
    value =
      cycles && cycles.type === "cycles"
        ? evalCycles(kfs, tBase, cycles)
        : evalWithExtrapolation(kfs, tBase, channel.extrapolation);
  } else {
    value = evalInsideSorted(kfs, tBase);
  }

  for (const m of modifiers) {
    switch (m.type) {
      case "generator": {
        const [a, b, c, d] = m.coefficients;
        const poly = ((a * rawFrame + b) * rawFrame + c) * rawFrame + d;
        value = m.additive ? value + poly : poly;
        break;
      }
      case "fnGenerator": {
        const arg = m.frequency * rawFrame + m.phase;
        let fn = 0;
        if (m.kind === "sine") fn = Math.sin(arg);
        else if (m.kind === "cosine") fn = Math.cos(arg);
        else if (m.kind === "square") fn = Math.sin(arg) >= 0 ? 1 : -1;
        else if (m.kind === "triangle") fn = (2 / Math.PI) * Math.asin(Math.sin(arg));
        else fn = 2 * ((((arg / (2 * Math.PI)) % 1) + 1) % 1) - 1;
        value = m.offset + m.amplitude * fn;
        break;
      }
      case "envelope": {
        const env = envelopeAt(m.points, rawFrame);
        const inf = Math.max(0, Math.min(1, m.influence));
        value *= 1 + inf * (env - 1);
        break;
      }
      case "noise":
        value += m.strength * fcurveNoise1d(rawFrame, m.scale, m.phase, m.depth);
        break;
      case "limits": {
        if (m.min !== undefined && Number.isFinite(m.min)) value = Math.max(value, m.min);
        if (m.max !== undefined && Number.isFinite(m.max)) value = Math.min(value, m.max);
        break;
      }
      default:
        break;
    }
  }
  return value;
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
