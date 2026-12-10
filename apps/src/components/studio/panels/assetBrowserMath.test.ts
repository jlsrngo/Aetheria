import { describe, expect, it } from "vitest";
import {
  buildCatalogTree,
  filterAssets,
  presentTypes,
  type AssetBrowserEntry,
} from "./assetBrowserMath";

const entries: AssetBrowserEntry[] = [
  {
    id: "a1",
    name: "Run Cycle",
    type: "action",
    sourcePath: "lib/run.glb",
    catalogPath: ["Characters", "Hero", "Actions"],
    tags: ["hero", "loop"],
    fingerprint: 1,
  },
  {
    id: "m1",
    name: "Hero Mesh",
    type: "mesh",
    sourcePath: "lib/hero.glb",
    catalogPath: ["Characters", "Hero"],
    tags: ["hero"],
    fingerprint: 2,
  },
  {
    id: "a2",
    name: "Idle",
    type: "action",
    sourcePath: "lib/idle.glb",
    catalogPath: ["Characters", "Villain", "Actions"],
    tags: [],
    fingerprint: 3,
  },
];

describe("asset browser math", () => {
  it("builds a nested catalog tree with sorted folders and entries", () => {
    const tree = buildCatalogTree(entries);
    expect(tree.folders.map((f) => f.name)).toEqual(["Characters"]);
    const characters = tree.folders[0];
    expect(characters.folders.map((f) => f.name)).toEqual(["Hero", "Villain"]);
    const hero = characters.folders[0];
    expect(hero.entries.map((e) => e.id)).toEqual(["m1"]);
    expect(hero.folders[0].name).toBe("Actions");
    expect(hero.folders[0].entries.map((e) => e.id)).toEqual(["a1"]);
    expect(hero.folders[0].path).toEqual(["Characters", "Hero", "Actions"]);
  });

  it("filters by query and type", () => {
    expect(filterAssets(entries, "run", null).map((e) => e.id)).toEqual(["a1"]);
    expect(filterAssets(entries, "HERO", null)).toHaveLength(2);
    expect(filterAssets(entries, "", "action")).toHaveLength(2);
    expect(filterAssets(entries, "loop", null).map((e) => e.id)).toEqual(["a1"]);
    expect(filterAssets(entries, "missing", null)).toEqual([]);
    expect(presentTypes(entries)).toEqual(["action", "mesh"]);
  });
});
