// Pure Grease Pencil evaluation/display helpers for the GP editor panel (roadmap M16).
// Mirrors the scene-core datablock semantics (M14): layers hold keyframed stroke sets,
// evaluation holds the most recent keyframe at or before the current frame.

export interface GpStrokeLike {
  points: Array<{ co: [number, number, number] }>;
  cyclic?: boolean;
}

export interface GpFrameLike {
  frame: number;
  strokes: GpStrokeLike[];
}

export interface GpLayerLike {
  name: string;
  hide?: boolean;
  opacity?: number;
  frames: GpFrameLike[];
}

export interface GpDatablockLike {
  name: string;
  layers: GpLayerLike[];
}

/** Overall keyframed range across layers, if any frame exists. */
export function datablockFrameRange(
  datablock: GpDatablockLike,
): { start: number; end: number } | null {
  let start: number | null = null;
  let end: number | null = null;
  for (const layer of datablock.layers) {
    for (const frame of layer.frames) {
      start = start === null ? frame.frame : Math.min(start, frame.frame);
      end = end === null ? frame.frame : Math.max(end, frame.frame);
    }
  }
  return start === null || end === null ? null : { start, end };
}

/** Strokes visible at `frame` for one layer (hold-last-keyframe semantics). */
export function layerStrokesAt(layer: GpLayerLike, frame: number): GpStrokeLike[] {
  if (layer.hide) return [];
  let best: GpFrameLike | null = null;
  for (const candidate of layer.frames) {
    if (candidate.frame <= frame && (best === null || candidate.frame > best.frame)) {
      best = candidate;
    }
  }
  return best ? best.strokes : [];
}

/** All visible strokes at `frame`, tagged with their layer index. */
export function visibleStrokesAt(
  datablock: GpDatablockLike,
  frame: number,
): Array<{ layerIndex: number; stroke: GpStrokeLike }> {
  const out: Array<{ layerIndex: number; stroke: GpStrokeLike }> = [];
  datablock.layers.forEach((layer, layerIndex) => {
    for (const stroke of layerStrokesAt(layer, frame)) {
      out.push({ layerIndex, stroke });
    }
  });
  return out;
}

/** All 2D points (x/y) across every stroke of every layer. */
export function allStrokePoints(datablock: GpDatablockLike): Array<{ x: number; y: number }> {
  const points: Array<{ x: number; y: number }> = [];
  for (const layer of datablock.layers) {
    for (const frame of layer.frames) {
      for (const stroke of frame.strokes) {
        for (const p of stroke.points) {
          points.push({ x: p.co[0], y: p.co[1] });
        }
      }
    }
  }
  return points;
}

export interface DisplayTransform {
  scale: number;
  tx: number;
  ty: number;
}

/**
 * Fits data points into a `canvasW x canvasH` pixel area with padding.
 * Y is flipped (data +Y up, canvas +Y down). Degenerate/empty inputs fall back
 * to a unit transform centered on the origin.
 */
export function fitTransform(
  points: Array<{ x: number; y: number }>,
  canvasW: number,
  canvasH: number,
  padding: number,
): DisplayTransform {
  if (points.length === 0 || canvasW <= 0 || canvasH <= 0) {
    return { scale: 1, tx: canvasW / 2, ty: canvasH / 2 };
  }
  let minX = Infinity;
  let maxX = -Infinity;
  let minY = Infinity;
  let maxY = -Infinity;
  for (const p of points) {
    minX = Math.min(minX, p.x);
    maxX = Math.max(maxX, p.x);
    minY = Math.min(minY, p.y);
    maxY = Math.max(maxY, p.y);
  }
  const spanX = Math.max(maxX - minX, 1e-9);
  const spanY = Math.max(maxY - minY, 1e-9);
  const usableW = Math.max(canvasW - padding * 2, 1);
  const usableH = Math.max(canvasH - padding * 2, 1);
  const scale = Math.min(usableW / spanX, usableH / spanY);
  const tx = (canvasW - spanX * scale) / 2 - minX * scale;
  const ty = (canvasH + spanY * scale) / 2 + minY * scale;
  return { scale, tx, ty };
}

export function toCanvas(t: DisplayTransform, p: { x: number; y: number }): { x: number; y: number } {
  return { x: p.x * t.scale + t.tx, y: t.ty - p.y * t.scale };
}

export function toData(t: DisplayTransform, cx: number, cy: number): { x: number; y: number } {
  return { x: (cx - t.tx) / t.scale, y: (t.ty - cy) / t.scale };
}
