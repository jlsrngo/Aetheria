import { describe, expect, it } from "vitest";
import {
  NODE_PALETTE,
  flattenCubicBezier,
  hsvToRgb,
  layoutDagNodes,
  maskBounds,
  maskPointHit,
  pickCryptomatteId,
  pickPixel,
  validateDagLinks,
  type DagLinkLike,
  type DagNodeLike,
} from "./compositorPanelMath";

const nodes: DagNodeLike[] = [
  { id: "src", kind: "render_layers" },
  { id: "blur", kind: "blur" },
  { id: "grade", kind: "color_balance" },
  { id: "view", kind: "viewer" },
];
const links: DagLinkLike[] = [
  { fromNode: "src", fromSocket: "image", toNode: "blur", toSocket: "image" },
  { fromNode: "blur", fromSocket: "image", toNode: "grade", toSocket: "image" },
  { fromNode: "grade", fromSocket: "image", toNode: "view", toSocket: "image" },
];

describe("compositor panel math (K-CMP19)", () => {
  it("palette exposes backend node kinds in categories", () => {
    const cats = NODE_PALETTE.map((c) => c.category);
    expect(cats).toContain("Filter");
    expect(cats).toContain("Matte");
    const kinds = NODE_PALETTE.flatMap((c) => c.kinds.map((k) => k.kind));
    expect(kinds).toContain("viewer");
    expect(kinds).toContain("cryptomatte");
    expect(kinds).toContain("file_output");
    expect(new Set(kinds).size).toBe(kinds.length);
  });

  it("lays out the chain in increasing layers", () => {
    const placed = layoutDagNodes(nodes, links);
    expect(placed.get("src")!.layer).toBe(0);
    expect(placed.get("blur")!.layer).toBe(1);
    expect(placed.get("grade")!.layer).toBe(2);
    expect(placed.get("view")!.layer).toBe(3);
    expect(placed.get("view")!.x).toBeGreaterThan(placed.get("src")!.x);
  });

  it("places cycle members deterministically after acyclic layers", () => {
    const cyclic: DagNodeLike[] = [
      { id: "a", kind: "mix" },
      { id: "b", kind: "mix" },
    ];
    const cycLinks: DagLinkLike[] = [
      { fromNode: "a", fromSocket: "image", toNode: "b", toSocket: "image" },
      { fromNode: "b", fromSocket: "image", toNode: "a", toSocket: "image" },
    ];
    const placed = layoutDagNodes(cyclic, cycLinks);
    expect(placed.get("a")!.layer).toBe(placed.get("b")!.layer);
    expect(placed.get("a")!.layer).toBeGreaterThan(0);
  });

  it("validates dangling, duplicate and self links", () => {
    const errs = validateDagLinks(nodes, [
      ...links,
      links[0],
      { fromNode: "ghost", fromSocket: "image", toNode: "view", toSocket: "image" },
      { fromNode: "src", fromSocket: "image", toNode: "src", toSocket: "image" },
    ]);
    expect(errs.some((e) => e.includes("duplicate"))).toBe(true);
    expect(errs.some((e) => e.includes("ghost"))).toBe(true);
    expect(errs.some((e) => e.includes("self link"))).toBe(true);
    expect(validateDagLinks(nodes, links)).toEqual([]);
  });

  it("flattens cubic Bézier mask splines", () => {
    const pts = flattenCubicBezier({ x: 0, y: 0 }, { x: 0, y: 10 }, { x: 10, y: 10 }, { x: 10, y: 0 }, 2);
    expect(pts).toHaveLength(3);
    expect(pts[0]).toEqual({ x: 0, y: 0 });
    expect(pts[2]).toEqual({ x: 10, y: 0 });
    expect(pts[1].y).toBeCloseTo(7.5, 6);
    expect(maskPointHit([{ x: 0, y: 0 }, { x: 10, y: 0 }], 9, 1, 5)).toBe(1);
    expect(maskPointHit([{ x: 0, y: 0 }], 100, 100, 5)).toBe(-1);
    expect(maskBounds([{ x: 2, y: 3 }, { x: 8, y: 1 }])).toEqual({ minX: 2, minY: 1, maxX: 8, maxY: 3 });
    expect(maskBounds([])).toEqual({ minX: 0, minY: 0, maxX: 0, maxY: 0 });
  });

  it("picks pixels and cryptomatte ids (eyedropper)", () => {
    const data = new Float32Array([1, 0, 0, 1, 0.25, 0.5, 0.75, 1]);
    expect(pickPixel(data, 2, 1, 0)).toEqual([0.25, 0.5, 0.75, 1]);
    expect(pickPixel(data, 2, 99, 0)).toEqual([0, 0, 0, 0]);
    expect(pickCryptomatteId(data, 2, 0, 0)).toEqual([1, 0, 0]);
  });

  it("converts HSV wheel coordinates to RGB", () => {
    expect(hsvToRgb(0, 1, 1)).toEqual([1, 0, 0]);
    const green = hsvToRgb(1 / 3, 1, 1);
    expect(green[0]).toBeCloseTo(0, 9);
    expect(green[1]).toBeCloseTo(1, 9);
    expect(green[2]).toBeCloseTo(0, 9);
    expect(hsvToRgb(0.5, 1, 1)).toEqual([0, 1, 1]);
    expect(hsvToRgb(0, 0, 0.5)).toEqual([0.5, 0.5, 0.5]);
  });
});
