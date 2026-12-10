import { describe, expect, it } from "vitest";
import {
  channelHistogram,
  cropImage,
  flipHorizontal,
  flipVertical,
  rotate90Cw,
  type PixelImage,
} from "./imageEditorMath";

const gray2x2: PixelImage = {
  width: 2,
  height: 2,
  channels: 1,
  data: [0.1, 0.2, 0.3, 0.4],
};

describe("image editor math", () => {
  it("flips and rotates pixel buffers", () => {
    expect(flipHorizontal(gray2x2).data).toEqual([0.2, 0.1, 0.4, 0.3]);
    expect(flipVertical(gray2x2).data).toEqual([0.3, 0.4, 0.1, 0.2]);
    const rotated = rotate90Cw(gray2x2);
    expect(rotated).toMatchObject({ width: 2, height: 2 });
    expect(rotated.data).toEqual([0.3, 0.1, 0.4, 0.2]);
  });

  it("crops with clamping and rejects empty intersections", () => {
    expect(cropImage(gray2x2, 1, 0, 5, 5).data).toEqual([0.2, 0.4]);
    expect(() => cropImage(gray2x2, 5, 5, 2, 2)).toThrow();
    expect(() => cropImage({ width: 2, height: 2, channels: 1, data: [1] }, 0, 0, 1, 1)).toThrow();
  });

  it("builds per-channel histograms", () => {
    const hist = channelHistogram(gray2x2, 0, 4);
    expect(hist.reduce((a, b) => a + b, 0)).toBe(4);
    expect(hist[0]).toBe(2); // 0.1, 0.2 -> bucket 0
    expect(hist[1]).toBe(2); // 0.3, 0.4 -> bucket 1
    expect(() => channelHistogram(gray2x2, 5, 4)).toThrow();
  });
});
