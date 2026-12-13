import { describe, expect, it } from "vitest";
import {
  OUTLINER_MODES,
  filterOutliner,
  flattenOutliner,
  lightLinkCell,
  toggleCollapsed,
  type OutlinerNodeLike,
} from "./outlinerPanelMath";

const tree: OutlinerNodeLike[] = [
  {
    id: "root",
    label: "Scene Collection",
    kind: "collection",
    children: [
      {
        id: "chars",
        label: "Characters",
        kind: "collection",
        badges: ["hide-render"],
        children: [
          { id: "hero", label: "Hero", kind: "object" },
          { id: "cape", label: "Cape", kind: "object" },
        ],
      },
      { id: "ground", label: "Ground", kind: "object" },
    ],
  },
];

describe("outliner panel math (K-WF20)", () => {
  it("exposes the seven modes", () => {
    expect(OUTLINER_MODES.map((m) => m.id)).toEqual([
      "view-layer",
      "scenes",
      "data-api",
      "libraries",
      "orphaned-data",
      "library-overrides",
      "video-sequencer",
    ]);
  });

  it("flattens with collapse support", () => {
    const all = flattenOutliner(tree, new Set());
    expect(all.map((r) => r.label)).toEqual(["Scene Collection", "Characters", "Hero", "Cape", "Ground"]);
    expect(all[1].depth).toBe(1);
    expect(all[0].hasChildren).toBe(true);
    const collapsed = toggleCollapsed(new Set(), "chars");
    const flat = flattenOutliner(tree, collapsed);
    expect(flat.map((r) => r.label)).toEqual(["Scene Collection", "Characters", "Ground"]);
    expect(toggleCollapsed(collapsed, "chars").has("chars")).toBe(false);
  });

  it("filters by query keeping ancestors", () => {
    const filtered = filterOutliner(tree, "cape");
    expect(filtered).toHaveLength(1);
    expect(filtered[0].children?.[0].children?.[0].label).toBe("Cape");
    expect(filterOutliner(tree, "HERO").length).toBe(1);
    expect(filterOutliner(tree, "  ")).toEqual(tree);
    expect(filterOutliner(tree, "nomatch")).toEqual([]);
  });

  it("computes light-linking matrix cells like the Rust rules", () => {
    expect(lightLinkCell("chars", [], [])).toBe("all");
    const receivers = [{ targetId: "chars", state: "include" as const }];
    expect(lightLinkCell("chars", receivers, [])).toBe("include");
    expect(lightLinkCell("env", receivers, [])).toBe("none");
    const blockers = [{ targetId: "env", state: "include" as const }];
    expect(lightLinkCell("env", receivers, blockers)).toBe("block");
    const excl = [
      { targetId: "chars", state: "include" as const },
      { targetId: "chars", state: "exclude" as const },
    ];
    expect(lightLinkCell("chars", excl, [])).toBe("exclude");
  });
});
