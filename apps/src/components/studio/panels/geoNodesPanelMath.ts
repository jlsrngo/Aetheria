// Geometry Nodes panel math (K-SIM23): node-kind inventory groups and
// spreadsheet row shaping. Graph evaluation stays in Rust
// (`core/geometry` GeoNodes engine, K-SIM15..19); this module only
// carries display vocabulary.

export interface GeoNodeGroup {
  id: string;
  label: string;
  /** Zone frames render with a colored border in the graph editor. */
  isZone: boolean;
  kinds: string[];
}

export const GEO_NODE_GROUPS: GeoNodeGroup[] = [
  {
    id: "geometry",
    label: "Geometry",
    isZone: false,
    kinds: ["cube", "grid", "uv_sphere", "transform", "join_geometry", "realize_instances", "convex_hull", "triangulate"],
  },
  {
    id: "field",
    label: "Field",
    isZone: false,
    kinds: ["position", "normal", "index", "random_value", "hash_value", "noise_texture", "voronoi_texture", "map_range"],
  },
  {
    id: "simulation",
    label: "Simulation Zone",
    isZone: true,
    kinds: ["simulation_input", "simulation_output"],
  },
  {
    id: "repeat",
    label: "Repeat Zone",
    isZone: true,
    kinds: ["repeat_input", "repeat_output"],
  },
  {
    id: "foreach",
    label: "For Each Element",
    isZone: true,
    kinds: ["foreach_geometry_element_input", "foreach_geometry_element_output"],
  },
  {
    id: "function",
    label: "Function",
    isZone: false,
    kinds: ["combine_matrix", "matrix_multiply", "string_length", "boolean_math", "compare", "integer_math", "bit_math"],
  },
];

export interface SpreadsheetRow {
  name: string;
  domain: string;
  count: number;
}

/** Counts rows per attribute name+domain for the spreadsheet viewer. */
export function spreadsheetRows(attributes: { name: string; domain: string }[]): SpreadsheetRow[] {
  const counts = new Map<string, number>();
  for (const a of attributes) {
    const key = `${a.domain}:${a.name}`;
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  return [...counts.entries()]
    .map(([key, count]) => {
      const sep = key.indexOf(":");
      return { domain: key.slice(0, sep), name: key.slice(sep + 1), count };
    })
    .sort((a, b) => a.domain.localeCompare(b.domain) || a.name.localeCompare(b.name));
}

/** Total node kinds across all palette groups. */
export function totalNodeKinds(groups: GeoNodeGroup[] = GEO_NODE_GROUPS): number {
  return groups.reduce((sum, g) => sum + g.kinds.length, 0);
}
