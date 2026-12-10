import { describe, expect, it } from "vitest";
import {
  allStrokePoints,
  datablockFrameRange,
  fitTransform,
  layerStrokesAt,
  toCanvas,
  toData,
  visibleStrokesAt,
  type GpDatablockLike,
} from "./greasePencilMath";

const datablock: GpDatablockLike = {
  name: "hero",
  layers: [
    {
      name: "ink",
      frames: [
        { frame: 1, strokes: [{ points: [{ co: [0, 0, 0] }, { co: [1, 0, 0] }] }] },
        { frame: 10, strokes: [{ points: [{ co: [0, 1, 0] }, { co: [1, 1, 0] }, { co: [1, 2, 0] }] }] },
      ],
    },
    {
      name: "sketch",
      hide: true,
      frames: [{ frame: 1, strokes: [{ points: [{ co: [2, 2, 0] }] }] }],
    },
  ],
};

describe("grease pencil evaluation", () => {
  it("holds the most recent keyframe and skips hidden layers", () => {
    expect(layerStrokesAt(datablock.layers[0], 0)).toEqual([]);
    expect(layerStrokesAt(datablock.layers[0], 5)[0].points).toHaveLength(2);
    expect(layerStrokesAt(datablock.layers[0], 10)[0].points).toHaveLength(3);
    expect(visibleStrokesAt(datablock, 5)).toHaveLength(1);
    expect(datablockFrameRange(datablock)).toEqual({ start: 1, end: 10 });
    expect(allStrokePoints(datablock)).toHaveLength(6);
  });

  it("fits points into the canvas with padding and round-trips", () => {
    const t = fitTransform(
      [
        { x: 0, y: 0 },
        { x: 10, y: 5 },
      ],
      200,
      100,
      10,
    );
    const origin = toCanvas(t, { x: 0, y: 0 });
    const far = toCanvas(t, { x: 10, y: 5 });
    // Y flipped: data-max maps near the top of the canvas.
    expect(far.y).toBeLessThan(origin.y);
    expect(origin.x).toBeGreaterThanOrEqual(10 - 1e-9);
    expect(far.x).toBeLessThanOrEqual(190 + 1e-9);
    expect(origin.y).toBeLessThanOrEqual(90 + 1e-9);
    const back = toData(t, origin.x, origin.y);
    expect(back.x).toBeCloseTo(0, 9);
    expect(back.y).toBeCloseTo(0, 9);
  });

  it("handles empty datablocks", () => {
    const empty: GpDatablockLike = { name: "empty", layers: [] };
    expect(datablockFrameRange(empty)).toBeNull();
    expect(visibleStrokesAt(empty, 1)).toEqual([]);
    expect(allStrokePoints(empty)).toEqual([]);
  });
});
