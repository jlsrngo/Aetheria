// Shader Editor math (K-MAT19, headless-first): node catalog, socket
// colors, deterministic graph layout, and pure graph-JSON edit helpers.
// The editor only edits the MaterialGraph JSON document; evaluation stays
// in Rust (`core/material` bake evaluator + render-gpu WGSL compiler).

export type ShaderContextKind = "object" | "world" | "light";

export interface SocketInfo {
  name: string;
  kind: "float" | "color" | "vector" | "shader";
}

export const SOCKET_COLORS: Record<SocketInfo["kind"], string> = {
  float: "#9e9e9e",
  color: "#e6c419",
  vector: "#8a5fd6",
  shader: "#3fae5a",
};

export interface NodeCatalogEntry {
  op: string;
  label: string;
  group: string;
  inputs: SocketInfo[];
  output: SocketInfo["kind"];
}

const f = (name: string): SocketInfo => ({ name, kind: "float" });
const c = (name: string): SocketInfo => ({ name, kind: "color" });
const v = (name: string): SocketInfo => ({ name, kind: "vector" });
const s = (name: string): SocketInfo => ({ name, kind: "shader" });

export const NODE_CATALOG: NodeCatalogEntry[] = [
  { op: "const", label: "Value", group: "Input", inputs: [], output: "float" },
  { op: "param", label: "Parameter", group: "Input", inputs: [], output: "float" },
  { op: "attr", label: "Attribute", group: "Input", inputs: [], output: "vector" },
  { op: "texture_coordinate", label: "Texture Coordinate", group: "Input", inputs: [], output: "vector" },
  { op: "geometry_info", label: "Geometry", group: "Input", inputs: [], output: "vector" },
  { op: "fresnel", label: "Fresnel", group: "Input", inputs: [f("ior")], output: "float" },
  { op: "layer_weight", label: "Layer Weight", group: "Input", inputs: [f("blend")], output: "float" },
  { op: "noise", label: "Noise Texture", group: "Texture", inputs: [v("coord")], output: "float" },
  { op: "noise4d", label: "Noise 4D", group: "Texture", inputs: [v("coord"), f("w")], output: "float" },
  { op: "voronoi", label: "Voronoi (cells)", group: "Texture", inputs: [v("coord")], output: "float" },
  { op: "image_texture", label: "Image Texture", group: "Texture", inputs: [v("coord")], output: "color" },
  { op: "gradient_texture", label: "Gradient Texture", group: "Texture", inputs: [v("coord")], output: "float" },
  { op: "sky_texture", label: "Sky Texture", group: "Texture", inputs: [], output: "color" },
  { op: "gradient", label: "ColorRamp", group: "Color", inputs: [f("input")], output: "color" },
  { op: "mix", label: "Mix", group: "Color", inputs: [f("t"), c("a"), c("b")], output: "color" },
  { op: "mix_shader", label: "Mix Shader", group: "Shader", inputs: [f("fac"), s("a"), s("b")], output: "shader" },
  { op: "add_shader", label: "Add Shader", group: "Shader", inputs: [s("a"), s("b")], output: "shader" },
  { op: "principled", label: "Principled BSDF", group: "Shader", inputs: [c("base_color"), f("metallic"), f("roughness")], output: "shader" },
  { op: "open_pbr", label: "OpenPBR", group: "Shader", inputs: [c("base_color"), f("roughness")], output: "shader" },
  { op: "toon", label: "Toon BSDF", group: "Shader", inputs: [c("color"), f("size"), f("smooth")], output: "shader" },
  { op: "diffuse", label: "Diffuse BSDF", group: "Shader", inputs: [c("color"), f("roughness")], output: "shader" },
  { op: "glossy", label: "Glossy BSDF", group: "Shader", inputs: [c("color"), f("roughness")], output: "shader" },
  { op: "glass", label: "Glass BSDF", group: "Shader", inputs: [c("color"), f("ior")], output: "shader" },
  { op: "emission", label: "Emission", group: "Shader", inputs: [c("color"), f("strength")], output: "shader" },
  { op: "shader_to_rgb", label: "Shader To RGB", group: "Shader", inputs: [s("closure")], output: "color" },
  { op: "volume_principled", label: "Principled Volume", group: "Volume", inputs: [c("color"), f("density")], output: "shader" },
  { op: "math", label: "Math", group: "Math", inputs: [f("a"), f("b"), f("c")], output: "float" },
  { op: "vector_math", label: "Vector Math", group: "Math", inputs: [v("a"), v("b")], output: "vector" },
  { op: "map_range", label: "Map Range", group: "Math", inputs: [f("input")], output: "float" },
  { op: "bump", label: "Bump", group: "Perturbation", inputs: [f("height"), f("strength"), f("distance")], output: "vector" },
  { op: "normal_map", label: "Normal Map", group: "Perturbation", inputs: [c("color"), f("strength")], output: "vector" },
  { op: "background", label: "Background", group: "World", inputs: [c("color"), f("strength")], output: "color" },
  { op: "light_falloff", label: "Light Falloff", group: "Light", inputs: [f("strength"), f("distance")], output: "float" },
  { op: "ies_light", label: "IES Light", group: "Light", inputs: [], output: "float" },
  { op: "group", label: "Node Group", group: "Group", inputs: [], output: "float" },
];

export function catalogByOp(op: string): NodeCatalogEntry | undefined {
  return NODE_CATALOG.find((e) => e.op === op);
}

export interface GraphNodeJson {
  op: string;
  [key: string]: unknown;
}

export interface GraphJson {
  version: number;
  params?: Record<string, unknown>;
  context?: string;
  nodes: Record<string, GraphNodeJson>;
  outputs: Record<string, unknown>;
  groups?: Record<string, unknown>;
  [key: string]: unknown;
}

/** Deterministic layered layout: x = longest-path depth, y = sibling order. */
export function layoutGraph(graph: GraphJson): Map<string, { x: number; y: number }> {
  const ids = Object.keys(graph.nodes);
  const depth = new Map<string, number>();
  const depthOf = (id: string, seen: Set<string>): number => {
    const cached = depth.get(id);
    if (cached !== undefined) return cached;
    if (seen.has(id)) return 0;
    seen.add(id);
    const node = graph.nodes[id];
    let d = 0;
    if (node) {
      for (const val of Object.values(node)) {
        if (typeof val === "string" && graph.nodes[val]) {
          d = Math.max(d, depthOf(val, seen) + 1);
        } else if (Array.isArray(val)) {
          for (const item of val) {
            if (typeof item === "string" && graph.nodes[item]) {
              d = Math.max(d, depthOf(item, seen) + 1);
            }
          }
        } else if (val && typeof val === "object") {
          for (const inner of Object.values(val as Record<string, unknown>)) {
            if (typeof inner === "string" && graph.nodes[inner]) {
              d = Math.max(d, depthOf(inner, seen) + 1);
            }
          }
        }
      }
    }
    depth.set(id, d);
    return d;
  };
  for (const id of ids) depthOf(id, new Set());
  const byDepth = new Map<number, string[]>();
  for (const id of ids) {
    const d = depth.get(id) ?? 0;
    const row = byDepth.get(d) ?? [];
    row.push(id);
    byDepth.set(d, row);
  }
  const pos = new Map<string, { x: number; y: number }>();
  for (const [d, row] of [...byDepth.entries()].sort((a, b) => a[0] - b[0])) {
    row.forEach((id, i) => {
      pos.set(id, { x: 24 + d * 190, y: 24 + i * 86 });
    });
  }
  return pos;
}

/** Returns a copy of the graph JSON with one node field replaced. */
export function setNodeField(graph: GraphJson, nodeId: string, field: string, value: unknown): GraphJson {
  const node = graph.nodes[nodeId];
  if (!node) return graph;
  return {
    ...graph,
    nodes: {
      ...graph.nodes,
      [nodeId]: { ...node, [field]: value },
    },
  };
}

/** Adds a fresh node of catalog op `op` with a unique id; returns [graph, id]. */
export function addGraphNode(graph: GraphJson, op: string): [GraphJson, string] {
  let n = 1;
  let id = `${op}_${n}`;
  while (graph.nodes[id]) {
    n += 1;
    id = `${op}_${n}`;
  }
  const seed: GraphNodeJson = { op };
  if (op === "const") seed.value = 0.5;
  if (op === "param") seed.name = "param_1";
  if (op === "attr") seed.attr = "ao";
  return [{ ...graph, nodes: { ...graph.nodes, [id]: seed } }, id];
}

export function removeGraphNode(graph: GraphJson, nodeId: string): GraphJson {
  const nodes = { ...graph.nodes };
  delete nodes[nodeId];
  return { ...graph, nodes };
}

export function setGraphContext(graph: GraphJson, context: ShaderContextKind): GraphJson {
  return { ...graph, context };
}
