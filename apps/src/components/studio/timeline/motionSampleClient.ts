/**
 * Thin Rust-authoritative sampling client for the Studio motion editors
 * (kernel K-MOT14). All F-Curve/NLA/driver evaluation happens in
 * `core/motion` via `POST /api/studio/motion/sample`; this module only
 * converts editor state (frame-based TS types) to the wire format and back.
 * On any transport failure it returns `null` and callers fall back to
 * showing raw keyframe points (never a local evaluator).
 */
import { apiFetch, enginePath } from "../../../lib/api";
import type {
  FcurveChannel,
  FcurveExtrapolation,
  FcurveModifierSpec,
  PropertyDriver,
} from "./motionCurveMath";

export interface MotionSampleResponse {
  t: number;
  values: Record<string, number>;
  series: Record<string, [number, number][]>;
  drivers: Record<string, number>;
  anim?: unknown;
}

function extrapolationToRust(mode: FcurveExtrapolation): string {
  switch (mode) {
    case "cyclic":
      return "cycle";
    default:
      return mode;
  }
}

function modifierToWire(m: FcurveModifierSpec): Record<string, unknown> {
  switch (m.type) {
    case "generator":
      return { type: "generator", coefficients: m.coefficients, additive: m.additive };
    case "fnGenerator":
      return {
        type: "fnGenerator",
        kind: m.kind,
        amplitude: m.amplitude,
        phase: m.phase,
        frequency: m.frequency,
        offset: m.offset,
      };
    case "envelope":
      return { type: "envelope", points: m.points, influence: m.influence };
    case "cycles":
      return { type: "cycles", before: m.before, after: m.after, mode: m.mode };
    case "noise":
      return { type: "noise", scale: m.scale, strength: m.strength, phase: m.phase, depth: m.depth };
    case "limits":
      return { type: "limits", min: m.min ?? null, max: m.max ?? null };
    case "stepped":
      return { type: "stepped", step: m.step, offset: m.offset };
    case "smooth":
      return { type: "smooth", iterations: m.iterations, factor: m.factor };
  }
}

/** Converts one editor F-Curve channel (frame-based) to the Rust wire spec (seconds). */
export function channelToSpec(ch: FcurveChannel, fps: number) {
  const safeFps = Math.max(1, fps);
  const keys = [...ch.keyframes]
    .sort((a, b) => a.frame - b.frame)
    .map((k) => ({
      t: k.frame / safeFps,
      value: k.value,
      interpolation: k.interpolation,
      // Stored handles are authoritative here (drag edits already linked them
      // via recomputeKeyframeHandles); Rust evaluates the 2D Bezier segment.
      handleType: "free",
      handleLeft: [(k.frame + k.handleLeft[0]) / safeFps, k.value + k.handleLeft[1]],
      handleRight: [(k.frame + k.handleRight[0]) / safeFps, k.value + k.handleRight[1]],
    }));
  const ex = extrapolationToRust(ch.extrapolation);
  return {
    targetId: ch.layerId,
    channel: ch.property,
    keys,
    spec: {
      extrapolateBefore: ex,
      extrapolateAfter: ex,
      modifiers: (ch.modifiers ?? []).map(modifierToWire),
    },
  };
}

export function channelValueKey(ch: FcurveChannel): string {
  return `${ch.layerId}/${ch.property}`;
}

function fmt(n: number): string {
  return Number.isFinite(n) ? String(n) : "0";
}

/**
 * Converts a declarative editor driver to a Rust `SceneDriverSpec` with a
 * sandboxed scripted expression over the `t` (seconds) variable — the exact
 * same formula the former TS evaluator used, now executed by `core/motion`.
 */
export function driverToSpec(drv: PropertyDriver, fps: number) {
  const safeFps = Math.max(1, fps);
  let base: string;
  switch (drv.sourceKind) {
    case "frame":
      base = `(t * ${fmt(safeFps)})`;
      break;
    case "sin":
      base = `sin(t * ${fmt(Math.max(0, drv.frequency))} * pi * 2)`;
      break;
    case "cos":
      base = `cos(t * ${fmt(Math.max(0, drv.frequency))} * pi * 2)`;
      break;
    default:
      base = "t";
      break;
  }
  let expr = `${fmt(drv.multiplier)} * ${base} + ${fmt(drv.offset)}`;
  const hasMin = typeof drv.clampMin === "number" && Number.isFinite(drv.clampMin);
  const hasMax = typeof drv.clampMax === "number" && Number.isFinite(drv.clampMax);
  if (hasMin && hasMax) {
    expr = `clamp(${expr}, ${fmt(drv.clampMin as number)}, ${fmt(drv.clampMax as number)})`;
  } else if (hasMin) {
    expr = `max(${expr}, ${fmt(drv.clampMin as number)})`;
  } else if (hasMax) {
    expr = `min(${expr}, ${fmt(drv.clampMax as number)})`;
  }
  return {
    target: drv.id,
    kind: { kind: "scripted", expression: expr },
    variables: [{ name: "t", source: { source: "time" } }],
    restValue: 0,
    influence: 1,
  };
}

export interface MotionSampleRequest {
  /** Evaluation time in seconds. */
  t: number;
  fps: number;
  samples?: number;
  range?: [number, number];
  channels?: FcurveChannel[];
  drivers?: PropertyDriver[];
}

/** Samples channels/drivers through Rust `core/motion`; `null` on any failure. */
export async function sampleMotion(req: MotionSampleRequest): Promise<MotionSampleResponse | null> {
  try {
    const res = await apiFetch(enginePath("/api/studio/motion/sample"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        t: req.t,
        samples: req.samples ?? 1,
        range: req.range,
        channels: (req.channels ?? []).map((c) => channelToSpec(c, req.fps)),
        drivers: (req.drivers ?? []).map((d) => driverToSpec(d, req.fps)),
      }),
    });
    if (!res.ok) return null;
    return (await res.json()) as MotionSampleResponse;
  } catch {
    return null;
  }
}
