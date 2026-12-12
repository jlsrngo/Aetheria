import { describe, it, expect } from "vitest";
import {
  buildDefaultFcurveChannels,
  recomputeKeyframeHandles,
  type FcurveChannel,
  type PropertyDriver,
} from "./motionCurveMath";
import { channelToSpec, channelValueKey, driverToSpec } from "./motionSampleClient";

// K-MOT14: evaluation moved to Rust `core/motion`
// (`POST /api/studio/motion/sample`, covered by studio-host Rust tests).
// These tests pin the remaining TS surface: drag-handle linking, default
// channels, and the frame→seconds wire conversion.
describe("motionCurveMath (K-MOT14: types + drag handles + Rust wire conversion)", () => {
  it("recomputes auto handles with clamped extrema and aligned collinearity", () => {
    const out = recomputeKeyframeHandles([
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
    ]);
    // Auto handles point along the chord (non-zero right handle on `a`).
    expect(out[0]?.handleRight[0]).toBeGreaterThan(0);
    expect(out[1]?.handleLeft[0]).toBeLessThan(0);

    const aligned = recomputeKeyframeHandles([
      {
        id: "x",
        frame: 0,
        value: 5,
        interpolation: "bezier",
        handleType: "aligned",
        handleLeft: [-2, 0],
        handleRight: [4, 3],
      },
    ]);
    const [hl] = aligned;
    // Collinear opposite direction, length preserved from stored left handle.
    expect(hl?.handleLeft[0]).toBeLessThan(0);
    expect(Math.abs(hl?.handleLeft[1] ?? 0)).toBeGreaterThan(0);
  });

  it("builds default editor channels (opacity + offsetY)", () => {
    const channels = buildDefaultFcurveChannels(
      [{ id: "layer-1", label: "Hero" } as never],
      120,
    );
    expect(channels.map((c) => c.property)).toEqual(["opacity", "offsetY"]);
    expect(channels[0]?.keyframes.length).toBeGreaterThan(1);
  });

  it("converts channels to Rust wire specs in seconds with absolute handles", () => {
    const ch: FcurveChannel = {
      id: "ch1",
      layerId: "layer1",
      label: "Opacity",
      property: "opacity",
      extrapolation: "cyclic",
      keyframes: [
        {
          id: "a",
          frame: 30,
          value: 10,
          interpolation: "linear",
          handleType: "free",
          handleLeft: [-6, -2],
          handleRight: [6, 2],
        },
        {
          id: "b",
          frame: 0,
          value: 0,
          interpolation: "bezier",
          handleType: "free",
          handleLeft: [-3, 0],
          handleRight: [3, 1],
        },
      ],
      modifiers: [{ type: "limits", min: 0, max: 5 }],
    };
    const spec = channelToSpec(ch, 30);
    expect(spec.targetId).toBe("layer1");
    expect(spec.channel).toBe("opacity");
    expect(spec.spec.extrapolateBefore).toBe("cycle");
    // Sorted by frame; times in seconds; handles absolute.
    expect(spec.keys[0]?.t).toBe(0);
    expect(spec.keys[1]?.t).toBeCloseTo(1, 6);
    expect(spec.keys[1]?.handleLeft[0]).toBeCloseTo((30 - 6) / 30, 6);
    expect(spec.keys[1]?.handleLeft[1]).toBe(8);
    expect(channelValueKey(ch)).toBe("layer1/opacity");
  });

  it("converts declarative drivers to scripted Rust expressions with clamps", () => {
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
    const spec = driverToSpec(sinDriver, 60);
    expect(spec.target).toBe("drv-1");
    expect(spec.kind).toEqual({
      kind: "scripted",
      expression: "clamp(20 * sin(t * 1 * pi * 2) + 5, -10, 25)",
    });
    expect(spec.variables).toEqual([{ name: "t", source: { source: "time" } }]);

    const frameDriver: PropertyDriver = {
      ...sinDriver,
      sourceKind: "frame",
      clampMin: undefined,
      clampMax: undefined,
    };
    expect(driverToSpec(frameDriver, 30).kind).toEqual({
      kind: "scripted",
      expression: "20 * (t * 30) + 5",
    });
  });
});
