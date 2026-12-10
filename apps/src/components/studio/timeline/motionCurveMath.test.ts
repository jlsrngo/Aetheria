import { describe, it, expect } from "vitest";
import {
  evaluateDriverAt,
  evaluateFcurveAt,
  evaluateNexusMotionOverridesAt,
  evaluateNlaStripsAt,
  recomputeKeyframeHandles,
  type FcurveChannel,
  type NlaStrip,
  type PropertyDriver,
} from "./motionCurveMath";

describe("motionCurveMath (Blender Fase 8 Graph/Dope/NLA/Drivers)", () => {
  it("computes auto and aligned handles and evaluates monotonic cubic bezier + extrapolations", () => {
    const channel: FcurveChannel = {
      id: "ch1",
      layerId: "layer1",
      label: "Layer1 Opacity",
      property: "opacity",
      extrapolation: "constant",
      keyframes: recomputeKeyframeHandles([
        {
          id: "a",
          frame: 10,
          value: 0,
          interpolation: "bezier",
          handleType: "auto",
          handleLeft: [0, 0],
          handleRight: [0, 0],
        },
        {
          id: "b",
          frame: 30,
          value: 10,
          interpolation: "bezier",
          handleType: "auto",
          handleLeft: [0, 0],
          handleRight: [0, 0],
        },
      ]),
    };

    expect(evaluateFcurveAt(channel, 0)).toBe(0);
    expect(evaluateFcurveAt(channel, 10)).toBeCloseTo(0, 3);
    expect(evaluateFcurveAt(channel, 20)).toBeGreaterThan(2);
    expect(evaluateFcurveAt(channel, 20)).toBeLessThan(8);
    expect(evaluateFcurveAt(channel, 40)).toBe(10);

    // Cyclic repeats cleanly across [10..30]
    const cyclic: FcurveChannel = { ...channel, extrapolation: "cyclic" };
    expect(evaluateFcurveAt(cyclic, 40)).toBeCloseTo(evaluateFcurveAt(cyclic, 20), 3);

    // Linear extrapolation extends slope linearly
    const linearExt: FcurveChannel = {
      id: "ch_lin",
      layerId: "layer1",
      label: "Linear",
      property: "x",
      extrapolation: "linear",
      keyframes: [
        {
          id: "a",
          frame: 0,
          value: 0,
          interpolation: "linear",
          handleType: "free",
          handleLeft: [-2, 0],
          handleRight: [2, 0],
        },
        {
          id: "b",
          frame: 10,
          value: 20,
          interpolation: "linear",
          handleType: "free",
          handleLeft: [-2, 0],
          handleRight: [2, 0],
        },
      ],
    };
    expect(evaluateFcurveAt(linearExt, 15)).toBeCloseTo(30, 3);
  });

  it("evaluates NLA strip repeats/scaling and declarative drivers without eval", () => {
    const strips: NlaStrip[] = [
      {
        id: "nla-1",
        trackName: "Action 1",
        layerId: "hero",
        actionName: "walk",
        startFrame: 10,
        endFrame: 30,
        repeat: 2,
        scale: 1,
        blendMode: "replace",
        weight: 0.8,
      },
    ];
    expect(evaluateNlaStripsAt(strips, "hero", 5)).toHaveLength(0);
    const active = evaluateNlaStripsAt(strips, "hero", 40);
    expect(active).toHaveLength(1);
    expect(active[0]?.phase).toBeCloseTo(0.5, 4);
    expect(active[0]?.weight).toBe(0.8);

    const sinDriver: PropertyDriver = {
      id: "drv-1",
      targetLayerId: "hero",
      targetProp: "offsetY",
      sourceKind: "sin",
      frequency: 1,
      multiplier: 20,
      offset: 5,
      clampMin: -10,
      clampMax: 25,
    };
    expect(evaluateDriverAt(sinDriver, 0, 30)).toBeCloseTo(5, 4);
    expect(evaluateDriverAt(sinDriver, 15, 60)).toBeCloseTo(25, 4); // t=0.25 -> sin(pi/2)=1 -> 25

    // evaluateNexusMotionOverridesAt must consume evaluateNlaStripsAt (repeat + scale + weight + phase)
    const overrides = evaluateNexusMotionOverridesAt({ nlaStrips: strips }, 40, 30);
    expect(overrides.activeNlaActions.hero).toEqual(["walk"]);
    expect(overrides.activeNlaStates.hero).toHaveLength(1);
    expect(overrides.activeNlaStates.hero?.[0]?.phase).toBeCloseTo(0.5, 4);
    expect(overrides.activeNlaStates.hero?.[0]?.weight).toBe(0.8);
  });

  it("evaluates extended extrapolation modes and modifiers (M20 parity with Rust M01)", () => {
    const kf = (id: string, frame: number, value: number) => ({
      id,
      frame,
      value,
      interpolation: "linear" as const,
      handleType: "free" as const,
      handleLeft: [0, 0] as [number, number],
      handleRight: [0, 0] as [number, number],
    });
    const base: FcurveChannel = {
      id: "ch",
      layerId: "l1",
      label: "X",
      property: "x",
      extrapolation: "constant",
      keyframes: [kf("a", 0, 0), kf("b", 10, 10)],
    };

    // cycleWithOffset: +1 span per cycle forward, -1 span backward.
    const off: FcurveChannel = { ...base, extrapolation: "cycleWithOffset" };
    expect(evaluateFcurveAt(off, 15)).toBeCloseTo(15, 4);
    expect(evaluateFcurveAt(off, 25)).toBeCloseTo(25, 4);
    expect(evaluateFcurveAt(off, -5)).toBeCloseTo(-5, 4);

    // bounce mirrors the span.
    const bounce: FcurveChannel = { ...base, extrapolation: "bounce" };
    expect(evaluateFcurveAt(bounce, 12.5)).toBeCloseTo(7.5, 4);
    expect(evaluateFcurveAt(bounce, 25)).toBeCloseTo(5, 4);
    expect(evaluateFcurveAt(bounce, -2.5)).toBeCloseTo(2.5, 4);

    // Cyclic still wraps without offset.
    const cyc: FcurveChannel = { ...base, extrapolation: "cyclic" };
    expect(evaluateFcurveAt(cyc, 15)).toBeCloseTo(5, 4);

    // Generator replaces; additive adds.
    const gen: FcurveChannel = {
      ...base,
      modifiers: [{ type: "generator", coefficients: [0, 0, 1, 2], additive: false }],
    };
    expect(evaluateFcurveAt(gen, 5)).toBeCloseTo(7, 4);
    const genAdd: FcurveChannel = {
      ...base,
      modifiers: [{ type: "generator", coefficients: [0, 0, 1, 2], additive: true }],
    };
    expect(evaluateFcurveAt(genAdd, 5)).toBeCloseTo(12, 4);

    // Cycles modifier: one absolute repeat, then hold.
    const cycMod: FcurveChannel = {
      ...base,
      modifiers: [{ type: "cycles", before: 0, after: 1, mode: "absolute" }],
    };
    expect(evaluateFcurveAt(cycMod, 15)).toBeCloseTo(5, 4);
    expect(evaluateFcurveAt(cycMod, 25)).toBeCloseTo(10, 4);

    // Limits + Stepped.
    const lim: FcurveChannel = {
      ...base,
      modifiers: [{ type: "limits", min: 0, max: 5 }],
    };
    expect(evaluateFcurveAt(lim, 10)).toBeCloseTo(5, 4);
    const stepped: FcurveChannel = {
      ...base,
      modifiers: [{ type: "stepped", step: 5, offset: 0 }],
    };
    expect(evaluateFcurveAt(stepped, 7)).toBeCloseTo(5, 4);
    expect(evaluateFcurveAt(stepped, 4)).toBeCloseTo(0, 4);

    // Noise is deterministic and bounded by strength.
    const noisy: FcurveChannel = {
      ...base,
      modifiers: [{ type: "noise", scale: 0.3, strength: 1, phase: 0.7, depth: 4 }],
    };
    const n1 = evaluateFcurveAt(noisy, 3.7);
    const n2 = evaluateFcurveAt(noisy, 3.7);
    expect(n1).toBe(n2);
    expect(Math.abs(n1 - evaluateFcurveAt(base, 3.7))).toBeLessThanOrEqual(1);

    // Envelope multiplies: env(5)=1.5 over base 5 -> 7.5.
    const env: FcurveChannel = {
      ...base,
      modifiers: [{ type: "envelope", points: [[0, 1], [10, 2]], influence: 1 }],
    };
    expect(evaluateFcurveAt(env, 5)).toBeCloseTo(7.5, 4);
  });
});
