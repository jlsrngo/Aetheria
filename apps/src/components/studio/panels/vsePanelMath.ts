// Pure VSE timeline helpers for the Studio VSE panel (K-CMP20).
// Kept free of React/DOM so timeline/scope math is unit-testable.
// Frame semantics mirror `core/scene-core` sequencer strips:
// inclusive start/end frames, channels sorted ascending for
// compositing with the highest channel drawn on the top lane.

export interface VseStripLike {
  id: string;
  name?: string;
  kind: string;
  channel: number;
  startFrame: number;
  endFrame: number;
  mute?: boolean;
  locked?: boolean;
}

export interface StripRect {
  id: string;
  x: number;
  width: number;
  /** Lane index from the top (highest channel first). */
  lane: number;
  channel: number;
}

export interface ChannelHeaderLike {
  index: number;
  name?: string;
}

/** Frame → timeline pixel x. */
export function frameToX(frame: number, pxPerFrame: number, originX = 0): number {
  return originX + frame * pxPerFrame;
}

/** Timeline pixel x → frame (floored, clamped at `minFrame`). */
export function xToFrame(
  x: number,
  pxPerFrame: number,
  originX = 0,
  minFrame = 0,
): number {
  if (!(pxPerFrame > 0)) return minFrame;
  return Math.max(minFrame, Math.floor((x - originX) / pxPerFrame));
}

/** Pixels-per-frame that fits `[start, end]` into `viewportWidth`. */
export function fitPxPerFrame(start: number, end: number, viewportWidth: number): number {
  const span = Math.max(1, end - start);
  return Math.max(0.01, viewportWidth / span);
}

/** Unique channels, descending (top lane = highest channel). */
export function timelineLanes(strips: VseStripLike[]): number[] {
  return [...new Set(strips.map((s) => s.channel))].sort((a, b) => b - a);
}

/** Display rectangles for every strip on its channel lane. */
export function layoutStripRects(
  strips: VseStripLike[],
  pxPerFrame: number,
  originX = 0,
): StripRect[] {
  const lanes = timelineLanes(strips);
  const laneOf = new Map(lanes.map((c, i) => [c, i]));
  return strips.map((s) => ({
    id: s.id,
    x: frameToX(s.startFrame, pxPerFrame, originX),
    width: Math.max(2, (s.endFrame - s.startFrame + 1) * pxPerFrame),
    lane: laneOf.get(s.channel) ?? 0,
    channel: s.channel,
  }));
}

/** All snap targets: strip edges plus the playhead, sorted unique. */
export function snapTargets(strips: VseStripLike[], playheadFrame: number): number[] {
  const set = new Set<number>([playheadFrame]);
  for (const s of strips) {
    set.add(s.startFrame);
    set.add(s.endFrame);
  }
  return [...set].sort((a, b) => a - b);
}

/** Nearest snap target within threshold frames, else unchanged. */
export function snapFrame(frame: number, targets: number[], thresholdFrames: number): number {
  let best: number | null = null;
  let bestD = thresholdFrames;
  for (const t of targets) {
    const d = Math.abs(t - frame);
    if (d <= bestD) {
      bestD = d;
      best = t;
    }
  }
  return best ?? frame;
}

/** Clamps the playhead into `[minFrame, maxFrame]`. */
export function clampPlayhead(frame: number, minFrame: number, maxFrame: number): number {
  if (maxFrame < minFrame) return minFrame;
  return Math.min(maxFrame, Math.max(minFrame, Math.round(frame)));
}

/**
 * Non-drop timecode `HH:MM:SS:FF` (mirrors the Rust
 * `frame_to_timecode` FreeRun mode). FPS is rounded; non-positive
 * fps falls back to 24.
 */
export function formatTimecode(frame: number, fps: number): string {
  const fpsI = Math.max(1, Math.round(fps) || 24);
  let total = Math.max(0, Math.floor(frame));
  const f = total % fpsI;
  total = Math.floor(total / fpsI);
  const s = total % 60;
  const m = Math.floor(total / 60) % 60;
  const h = Math.floor(total / 3600);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(h)}:${pad(m)}:${pad(s)}:${pad(f)}`;
}

/** Min/max peak pairs per bucket (mirrors Rust `waveform_peaks`). */
export function waveformBuckets(
  samples: ArrayLike<number>,
  buckets: number,
): { min: number; max: number }[] {
  const n = Math.max(0, Math.floor(buckets));
  if (n === 0) return [];
  if (samples.length === 0) return Array.from({ length: n }, () => ({ min: 0, max: 0 }));
  const out: { min: number; max: number }[] = [];
  for (let b = 0; b < n; b++) {
    const start = Math.floor((b * samples.length) / n);
    const end = Math.min(samples.length, Math.max(start + 1, Math.floor(((b + 1) * samples.length) / n)));
    let lo = Infinity;
    let hi = -Infinity;
    for (let i = start; i < end; i++) {
      lo = Math.min(lo, samples[i]);
      hi = Math.max(hi, samples[i]);
    }
    out.push({ min: lo, max: hi });
  }
  return out;
}

/** Channel display label: header name when present, else `CH<n>`. */
export function channelLabel(channel: number, headers: ChannelHeaderLike[] = []): string {
  const h = headers.find((x) => x.index === channel);
  return h?.name && h.name.length > 0 ? h.name : `CH${channel}`;
}

/**
 * Strips active at `frame` (inclusive ends, muted excluded),
 * sorted by channel ascending — the VSE resolve order.
 */
export function visibleStripsAtFrame(strips: VseStripLike[], frame: number): VseStripLike[] {
  return strips
    .filter((s) => !s.mute && frame >= s.startFrame && frame <= s.endFrame)
    .sort((a, b) => a.channel - b.channel || a.startFrame - b.startFrame || a.id.localeCompare(b.id));
}
