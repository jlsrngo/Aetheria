
export interface HairBrushDef {
  id: string;
  label: string;
  implemented: boolean;
}

export const HAIR_BRUSHES: HairBrushDef[] = [
  { id: "add", label: "Add", implemented: true },
  { id: "comb", label: "Comb", implemented: true },
  { id: "cut", label: "Cut", implemented: true },
  { id: "delete", label: "Delete", implemented: true },
  { id: "density", label: "Density", implemented: true },
  { id: "grow", label: "Grow", implemented: true },
  { id: "shrink", label: "Shrink", implemented: true },
  { id: "pinch", label: "Pinch", implemented: true },
  { id: "puff", label: "Puff", implemented: true },
  { id: "slide", label: "Slide", implemented: true },
  { id: "smooth", label: "Smooth", implemented: true },
  { id: "snake_hook", label: "Snake Hook", implemented: true },
  { id: "selection_paint", label: "Selection Paint", implemented: true },
  { id: "attach", label: "Attach", implemented: true },
  { id: "inflate", label: "Inflate", implemented: false },
  { id: "randomize", label: "Randomize", implemented: false },
];

export function hairBrushFalloff(distance: number, radius: number): number {
  if (!(radius > 0) || !Number.isFinite(distance)) return 0;
  return Math.min(1, Math.max(0, 1 - distance / radius));
}

export function hairBrushWeight(p: { x: number; y: number; z: number }, center: { x: number; y: number; z: number }, radius: number, strength: number): number {
  const d = Math.hypot(p.x - center.x, p.y - center.y, p.z - center.z);
  return hairBrushFalloff(d, radius) * Math.min(1, Math.max(0, strength));
}
