import { describe, expect, it } from "vitest";
import {
  lastKnownPoint,
  markerColor,
  trackPathUpTo,
  trackStatusAt,
  trackedFrameCount,
  type ClipTrack,
} from "./clipEditorMath";

const track: ClipTrack = {
  id: 3,
  positions: [
    null,
    { x: 10, y: 12, score: 0.9 },
    { x: 12, y: 13, score: 0.88 },
    null,
    null,
  ],
};

describe("clip editor track math", () => {
  it("reports pending/active/lost transitions", () => {
    expect(trackStatusAt(track, 0)).toBe("pending");
    expect(trackStatusAt(track, 1)).toBe("active");
    expect(trackStatusAt(track, 2)).toBe("active");
    expect(trackStatusAt(track, 3)).toBe("lost");
    expect(trackStatusAt(track, 99)).toBe("unknown");
  });

  it("builds paths up to the current frame only", () => {
    expect(trackPathUpTo(track, 0)).toEqual([]);
    expect(trackPathUpTo(track, 2)).toEqual([
      { x: 10, y: 12 },
      { x: 12, y: 13 },
    ]);
    // Lost frames do not extend the path.
    expect(trackPathUpTo(track, 4)).toEqual([
      { x: 10, y: 12 },
      { x: 12, y: 13 },
    ]);
  });

  it("finds last known point and counts tracked frames", () => {
    expect(lastKnownPoint(track, 4)).toEqual({ x: 12, y: 13, score: 0.88 });
    expect(lastKnownPoint(track, 0)).toBeNull();
    expect(trackedFrameCount(track)).toBe(2);
  });

  it("assigns deterministic distinct marker colors", () => {
    expect(markerColor(3)).toBe(markerColor(3));
    expect(markerColor(0)).not.toBe(markerColor(1));
    expect(markerColor(-1)).toBe(markerColor(7));
  });
});
