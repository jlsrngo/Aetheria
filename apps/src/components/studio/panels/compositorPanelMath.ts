// Pure compositor-editor helpers for the Compositor Node Editor panel
// (K-CMP19). Kept free of React/DOM so the graph/mask math is
// unit-testable like the other studio math modules. Node `kind` strings
// are the serde `DagNodeKind` snake_case tags (`core/scene-core`
// `compositor/dag.rs`); the backend validates strictly on apply.

export interface DagNodeLike {
  id: string;
  kind: string;
}

export interface DagLinkLike {
  fromNode: string;
  fromSocket: string;
  toNode: string;
  toSocket: string;
}

export interface NodePlacement {
  id: string;
  x: number;
  y: number;
  layer: number;
}

export interface PaletteEntry {
  kind: string;
  label: string;
}

export interface PaletteCategory {
  category: string;
  kinds: PaletteEntry[];
}

/** Node palette grouped by function (K-CMP19; kinds are backend tags). */
export const NODE_PALETTE: PaletteCategory[] = [
  {
    category: "Input",
    kinds: [
      { kind: "render_layers", label: "Render Layers" },
      { kind: "image", label: "Image" },
      { kind: "blank_image", label: "Blank Image" },
      { kind: "value_input", label: "Value" },
      { kind: "color_input", label: "Color" },
    ],
  },
  {
    category: "Filter",
    kinds: [
      { kind: "blur", label: "Blur" },
      { kind: "dilate_erode", label: "Dilate / Erode" },
      { kind: "glare", label: "Glare" },
      { kind: "bokeh_blur", label: "Bokeh Blur" },
      { kind: "defocus", label: "Defocus" },
      { kind: "vector_blur", label: "Vector Blur" },
      { kind: "kuwahara", label: "Kuwahara" },
      { kind: "denoise", label: "Denoise" },
    ],
  },
  {
    category: "Color",
    kinds: [
      { kind: "bright_contrast", label: "Bright / Contrast" },
      { kind: "color_balance", label: "Color Balance" },
      { kind: "hue_correct", label: "Hue Correct" },
      { kind: "hsv", label: "HSV" },
      { kind: "rgb_curves", label: "RGB Curves" },
      { kind: "tone_map", label: "Tone Map" },
      { kind: "exposure", label: "Exposure" },
      { kind: "convert_color_space", label: "Convert Color Space" },
    ],
  },
  {
    category: "Matte",
    kinds: [
      { kind: "keying", label: "Keying" },
      { kind: "chroma_key", label: "Chroma Key" },
      { kind: "cryptomatte", label: "Cryptomatte" },
      { kind: "id_mask", label: "ID Mask" },
      { kind: "mask", label: "Mask" },
      { kind: "box_mask", label: "Box Mask" },
      { kind: "ellipse_mask", label: "Ellipse Mask" },
    ],
  },
  {
    category: "Transform",
    kinds: [
      { kind: "transform", label: "Transform" },
      { kind: "translate", label: "Translate" },
      { kind: "rotate", label: "Rotate" },
      { kind: "scale", label: "Scale" },
      { kind: "corner_pin", label: "Corner Pin" },
      { kind: "lens_distortion", label: "Lens Distortion" },
      { kind: "crop", label: "Crop" },
    ],
  },
  {
    category: "Mix / Output",
    kinds: [
      { kind: "mix", label: "Mix" },
      { kind: "blend_mix", label: "Blend Mix" },
      { kind: "alpha_over", label: "Alpha Over" },
      { kind: "viewer", label: "Viewer" },
      { kind: "file_output", label: "File Output" },
      { kind: "group_instance", label: "Group Instance" },
      { kind: "repeat_zone", label: "Repeat Zone" },
    ],
  },
];

/**
 * Layered (longest-path) layout for the node graph (K-CMP19):
 * producers flow left→right; nodes inside cycles are placed one
 * layer past the deepest acyclic layer, sorted by id (deterministic).
 */
export function layoutDagNodes(
  nodes: DagNodeLike[],
  links: DagLinkLike[],
  opts: { layerWidth?: number; rowHeight?: number; originX?: number; originY?: number } = {},
): Map<string, NodePlacement> {
  const layerWidth = opts.layerWidth ?? 220;
  const rowHeight = opts.rowHeight ?? 90;
  const originX = opts.originX ?? 24;
  const originY = opts.originY ?? 24;
  const ids = new Set(nodes.map((n) => n.id));
  const preds = new Map<string, string[]>();
  const succs = new Map<string, string[]>();
  for (const n of nodes) {
    preds.set(n.id, []);
    succs.set(n.id, []);
  }
  for (const l of links) {
    if (!ids.has(l.fromNode) || !ids.has(l.toNode)) continue;
    succs.get(l.fromNode)!.push(l.toNode);
    preds.get(l.toNode)!.push(l.fromNode);
  }
  const layer = new Map<string, number>();
  // Kahn pass assigning longest-path layers.
  const queue: string[] = nodes.filter((n) => preds.get(n.id)!.length === 0).map((n) => n.id);
  for (const id of queue) layer.set(id, 0);
  const indeg = new Map(nodes.map((n) => [n.id, preds.get(n.id)!.length]));
  while (queue.length > 0) {
    const id = queue.shift()!;
    const nextLayer = (layer.get(id) ?? 0) + 1;
    for (const s of succs.get(id)!) {
      layer.set(s, Math.max(layer.get(s) ?? 0, nextLayer));
      indeg.set(s, (indeg.get(s) ?? 0) - 1);
      if (indeg.get(s) === 0) queue.push(s);
    }
  }
  const maxLayer = Math.max(0, ...layer.values());
  for (const n of nodes) {
    if (!layer.has(n.id)) layer.set(n.id, maxLayer + 1);
  }
  const byLayer = new Map<number, string[]>();
  for (const n of nodes) {
    const l = layer.get(n.id)!;
    const arr = byLayer.get(l) ?? [];
    arr.push(n.id);
    byLayer.set(l, arr);
  }
  const out = new Map<string, NodePlacement>();
  for (const [l, arr] of byLayer) {
    const sorted = [...arr].sort();
    sorted.forEach((id, i) => {
      out.set(id, { id, x: originX + l * layerWidth, y: originY + i * rowHeight, layer: l });
    });
  }
  return out;
}

/** Structural link errors shown live in the editor (K-CMP19). */
export function validateDagLinks(nodes: DagNodeLike[], links: DagLinkLike[]): string[] {
  const errors: string[] = [];
  const ids = new Set(nodes.map((n) => n.id));
  const seen = new Set<string>();
  for (const l of links) {
    if (!ids.has(l.fromNode)) errors.push(`link from missing node '${l.fromNode}'`);
    if (!ids.has(l.toNode)) errors.push(`link to missing node '${l.toNode}'`);
    if (l.fromNode === l.toNode) errors.push(`self link on node '${l.fromNode}'`);
    const key = `${l.fromNode}.${l.fromSocket}->${l.toNode}.${l.toSocket}`;
    if (seen.has(key)) errors.push(`duplicate link ${key}`);
    seen.add(key);
  }
  return errors;
}

export interface Pt {
  x: number;
  y: number;
}

/** Cubic Bézier flattening for mask spline display (K-CMP19). */
export function flattenCubicBezier(
  p0: Pt,
  p1: Pt,
  p2: Pt,
  p3: Pt,
  segments: number,
): Pt[] {
  const n = Math.max(1, Math.floor(segments));
  const out: Pt[] = [];
  for (let i = 0; i <= n; i++) {
    const t = i / n;
    const u = 1 - t;
    out.push({
      x: u * u * u * p0.x + 3 * u * u * t * p1.x + 3 * u * t * t * p2.x + t * t * t * p3.x,
      y: u * u * u * p0.y + 3 * u * u * t * p1.y + 3 * u * t * t * p2.y + t * t * t * p3.y,
    });
  }
  return out;
}

/** Nearest mask point within `radius` (editor hit-testing), else -1. */
export function maskPointHit(points: Pt[], x: number, y: number, radius: number): number {
  let best = -1;
  let bestD = radius;
  points.forEach((p, i) => {
    const d = Math.hypot(p.x - x, p.y - y);
    if (d <= bestD) {
      bestD = d;
      best = i;
    }
  });
  return best;
}

/** Axis-aligned bounds of mask points (zeros for an empty spline). */
export function maskBounds(points: Pt[]): { minX: number; minY: number; maxX: number; maxY: number } {
  if (points.length === 0) return { minX: 0, minY: 0, maxX: 0, maxY: 0 };
  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
  for (const p of points) {
    minX = Math.min(minX, p.x);
    minY = Math.min(minY, p.y);
    maxX = Math.max(maxX, p.x);
    maxY = Math.max(maxY, p.y);
  }
  return { minX, minY, maxX, maxY };
}

/** Eyedropper sample from a row-major Float32 RGBA buffer (K-CMP19). */
export function pickPixel(
  data: ArrayLike<number>,
  width: number,
  x: number,
  y: number,
): [number, number, number, number] {
  const xi = Math.floor(x);
  const yi = Math.floor(y);
  if (xi < 0 || yi < 0 || xi >= width) return [0, 0, 0, 0];
  const i = (yi * width + xi) * 4;
  if (i + 3 >= data.length) return [0, 0, 0, 0];
  return [data[i], data[i + 1], data[i + 2], data[i + 3]];
}

/** Cryptomatte picker id triple (R, G, B floats) at a pixel (K-CMP19). */
export function pickCryptomatteId(
  data: ArrayLike<number>,
  width: number,
  x: number,
  y: number,
): [number, number, number] {
  const [r, g, b] = pickPixel(data, width, x, y);
  return [r, g, b];
}

/** HSV (h in turns 0..1, s/v 0..1) → RGB for ASC-CDL color wheels. */
export function hsvToRgb(h: number, s: number, v: number): [number, number, number] {
  const hh = ((h % 1) + 1) % 1;
  const c = v * s;
  const x = c * (1 - Math.abs(((hh * 6) % 2) - 1));
  const m = v - c;
  let rgb: [number, number, number];
  if (hh < 1 / 6) rgb = [c, x, 0];
  else if (hh < 2 / 6) rgb = [x, c, 0];
  else if (hh < 3 / 6) rgb = [0, c, x];
  else if (hh < 4 / 6) rgb = [0, x, c];
  else if (hh < 5 / 6) rgb = [x, 0, c];
  else rgb = [c, 0, x];
  return [rgb[0] + m, rgb[1] + m, rgb[2] + m];
}
