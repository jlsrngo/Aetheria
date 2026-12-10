// Pure track/clip helpers for the Clip Editor panel (roadmap M13).
// Kept free of React/DOM so the marker math is unit-testable like the other
// studio math modules (motionCurveMath, viewportToolMath).

export interface ClipFrameImage {
  width: number;
  height: number;
  /** Row-major grayscale values in [0, 1] (length = width * height). */
  data: ArrayLike<number>;
}

export interface ClipTrackPoint {
  x: number;
  y: number;
  score: number;
}

export interface ClipTrack {
  id: number;
  /** Per-frame observations; `null` means not tracked (pending before start / lost). */
  positions: Array<ClipTrackPoint | null>;
}

export type TrackStatus = "active" | "lost" | "pending" | "unknown";

/** Status of a track at `frameIndex`: pending before its first point, active while
 *  observations exist, lost after tracking stopped. */
export function trackStatusAt(track: ClipTrack, frameIndex: number): TrackStatus {
  if (frameIndex < 0 || frameIndex >= track.positions.length) {
    return "unknown";
  }
  const current = track.positions[frameIndex];
  if (current) {
    return "active";
  }
  const seenBefore = track.positions.slice(0, frameIndex).some((p) => p !== null);
  return seenBefore ? "lost" : "pending";
}

/** Track polyline points from the first observation up to (and including) `frameIndex`. */
export function trackPathUpTo(track: ClipTrack, frameIndex: number): Array<{ x: number; y: number }> {
  const points: Array<{ x: number; y: number }> = [];
  const end = Math.min(frameIndex, track.positions.length - 1);
  for (let i = 0; i <= end; i += 1) {
    const p = track.positions[i];
    if (p) {
      points.push({ x: p.x, y: p.y });
    }
  }
  return points;
}

/** Last known point at or before `frameIndex`, if any. */
export function lastKnownPoint(
  track: ClipTrack,
  frameIndex: number,
): ClipTrackPoint | null {
  const end = Math.min(frameIndex, track.positions.length - 1);
  for (let i = end; i >= 0; i -= 1) {
    const p = track.positions[i];
    if (p) return p;
  }
  return null;
}

/** Number of frames with an accepted observation. */
export function trackedFrameCount(track: ClipTrack): number {
  return track.positions.reduce((n, p) => (p ? n + 1 : n), 0);
}

const MARKER_PALETTE = [
  "#FF5C5C",
  "#FFB020",
  "#3DD68C",
  "#3EC6FF",
  "#B78CFF",
  "#FF7AC6",
  "#7CFFB2",
  "#FFD23E",
];

/** Deterministic marker color per track id. */
export function markerColor(trackId: number): string {
  const idx = ((trackId % MARKER_PALETTE.length) + MARKER_PALETTE.length) % MARKER_PALETTE.length;
  return MARKER_PALETTE[idx];
}
