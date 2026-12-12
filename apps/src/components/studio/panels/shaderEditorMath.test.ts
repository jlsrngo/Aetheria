import { describe, expect, it } from "vitest";
import {
  addGraphNode,
  layoutGraph,
  removeGraphNode,
  setGraphContext,
  setNodeField,
  SOCKET_COLORS,
  type GraphJson,
} from "./shaderEditorMath";

const graph: GraphJson = {
  version: 1,
  params: { tint: [0.8, 0.2, 0.1] },
  nodes: {
    src: { op: "const", value: 0.25 },
    mid: { op: "math", operation: "pingpong", a: "src", b: 1.0 },
    out: { op: "map_range", input: "mid", from_min: 0, from_max: 1 },
  },
  outputs: { base_color: "out", roughness: "out", metallic: "src", height: "out", ao: "src" },
};

describe("shaderEditorMath", () => {
  it("socket colors follow Blender convention", () => {
    expect(SOCKET_COLORS.float).toBe("#9e9e9e");
    expect(SOCKET_COLORS.color).toBe("#e6c419");
    expect(SOCKET_COLORS.vector).toBe("#8a5fd6");
    expect(SOCKET_COLORS.shader).toBe("#3fae5a");
  });

  it("layout orders producers left of consumers", () => {
    const pos = layoutGraph(graph);
    expect(pos.get("src")!.x).toBeLessThan(pos.get("mid")!.x);
    expect(pos.get("mid")!.x).toBeLessThan(pos.get("out")!.x);
  });

  it("add/set/remove node helpers keep JSON valid and ids unique", () => {
    const [g1, id1] = addGraphNode(graph, "principled");
    expect(id1).toBe("principled_1");
    const [g2, id2] = addGraphNode(g1, "principled");
    expect(id2).toBe("principled_2");
    const g3 = setNodeField(g2, id1, "base_color", "src");
    expect((g3.nodes[id1] as Record<string, unknown>).base_color).toBe("src");
    // Original graph untouched (immutability).
    expect(graph.nodes[id1]).toBeUndefined();
    const g4 = removeGraphNode(g3, id1);
    expect(g4.nodes[id1]).toBeUndefined();
    expect(g4.nodes[id2]).toBeDefined();
  });

  it("context switcher sets world/light contexts", () => {
    expect(setGraphContext(graph, "world").context).toBe("world");
    expect(setGraphContext(graph, "light").context).toBe("light");
    expect(setGraphContext(graph, "object").context).toBe("object");
  });
});
