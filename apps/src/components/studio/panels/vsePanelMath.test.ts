import { describe, expect, it } from "vitest";
import {
  channelLabel,
  clampPlayhead,
  fitPxPerFrame,
  formatTimecode,
  frameToX,
  layoutStripRects,
  snapFrame,
  snapTargets,
  timelineLanes,
  visibleStripsAtFrame,
  waveformBuckets,
  xToFrame,
  type VseStripLike,
} from "./vsePanelMath";

const strips: VseStripLike[] = [
  { id: "bg", kind: "image", channel: 1, startFrame: 0, endFrame: 24 },
  { id: "fg", kind: "image", channel: 3, startFrame: 12, endFrame: 36 },
  { id: "vo", kind: "sound", channel: 2, startFrame: 0, endFrame: 48, mute: true },
];

describe("VSE panel math (K-CMP20)", () => {
  it("converts frames and pixels both ways", () => {
    expect(frameToX(10, 4, 100)).toBe(140);
    expect(xToFrame(140, 4, 100)).toBe(10);
    expect(xToFrame(50, 4, 100)).toBe(0);
    expect(fitPxPerFrame(0, 100, 400)).toBe(4);
    expect(fitPxPerFrame(5, 5, 400)).toBe(400);
  });

  it("lays strips on descending channel lanes", () => {
    expect(timelineLanes(strips)).toEqual([3, 2, 1]);
    const rects = layoutStripRects(strips, 2);
    const fg = rects.find((r) => r.id === "fg")!;
    expect(fg).toMatchObject({ x: 24, width: 50, lane: 0, channel: 3 });
    const bg = rects.find((r) => r.id === "bg")!;
    expect(bg).toMatchObject({ x: 0, width: 50, lane: 2, channel: 1 });
  });

  it("snaps to edges and playhead within threshold", () => {
    const targets = snapTargets(strips, 18);
    expect(targets).toContain(12);
    expect(targets).toContain(36);
    expect(snapFrame(13, targets, 3)).toBe(12);
    expect(snapFrame(20, targets, 3)).toBe(18);
    expect(snapFrame(30, targets, 3)).toBe(30);
    expect(clampPlayhead(999, 0, 48)).toBe(48);
    expect(clampPlayhead(-5, 0, 48)).toBe(0);
    expect(clampPlayhead(7.6, 0, 48)).toBe(8);
  });

  it("formats non-drop timecodes like the Rust backend", () => {
    expect(formatTimecode(3723, 25)).toBe("00:02:28:23");
    expect(formatTimecode(90000, 25)).toBe("01:00:00:00");
    expect(formatTimecode(0, 24)).toBe("00:00:00:00");
    expect(formatTimecode(-10, 24)).toBe("00:00:00:00");
  });

  it("buckets waveform peaks", () => {
    expect(waveformBuckets([0, 0.5, -0.25, 1, -1, 0.25], 3)).toEqual([
      { min: 0, max: 0.5 },
      { min: -0.25, max: 1 },
      { min: -1, max: 0.25 },
    ]);
    expect(waveformBuckets([], 2)).toEqual([
      { min: 0, max: 0 },
      { min: 0, max: 0 },
    ]);
    expect(waveformBuckets([1], 0)).toEqual([]);
  });

  it("resolves visible strips in channel order, mute excluded", () => {
    expect(visibleStripsAtFrame(strips, 12).map((s) => s.id)).toEqual(["bg", "fg"]);
    // Inclusive end frame; muted vo never shows.
    expect(visibleStripsAtFrame(strips, 36).map((s) => s.id)).toEqual(["fg"]);
    expect(visibleStripsAtFrame(strips, 37)).toEqual([]);
    expect(channelLabel(3, [{ index: 3, name: "Grade" }])).toBe("Grade");
    expect(channelLabel(7)).toBe("CH7");
  });
});
