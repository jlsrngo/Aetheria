// Shader Editor (K-MAT19): node-graph canvas over MaterialGraph JSON.
// Edits only the JSON document (Rust evaluates/compiles it); socket colors
// follow Blender convention (grey Float, yellow Color, purple Vector,
// green Shader). Context switcher: Object | World | Light.
import { useMemo, useState } from "react";
import {
  addGraphNode,
  catalogByOp,
  layoutGraph,
  NODE_CATALOG,
  removeGraphNode,
  setGraphContext,
  setNodeField,
  SOCKET_COLORS,
  type GraphJson,
  type ShaderContextKind,
} from "./shaderEditorMath";

interface Props {
  graphJson: string;
  onChange: (json: string) => void;
  onApply?: (json: string) => void;
}

export function ShaderEditorPanel({ graphJson, onChange, onApply }: Props) {
  const [selected, setSelected] = useState<string | null>(null);
  const [fullGraph, setFullGraph] = useState(true);
  const [addOp, setAddOp] = useState("principled");
  const [error, setError] = useState<string | null>(null);

  const graph = useMemo<GraphJson | null>(() => {
    try {
      const parsed = JSON.parse(graphJson) as GraphJson;
      if (!parsed.nodes || typeof parsed.nodes !== "object") return null;
      return parsed;
    } catch {
      return null;
    }
  }, [graphJson]);

  const emit = (next: GraphJson) => {
    setError(null);
    onChange(JSON.stringify(next, null, 2));
  };

  if (!graph) {
    return (
      <div data-testid="shader-editor" className="p-2 text-[10px] text-[var(--text-muted)]">
        Shader Editor: graph JSON tidak valid — perbaiki dokumen untuk mengedit node.
        <textarea
          aria-label="Shader graph JSON"
          className="mt-1 w-full h-24 bg-[var(--bg-panel)] border border-[var(--border-color)] rounded p-1 font-mono"
          value={graphJson}
          onChange={(e) => onChange(e.target.value)}
        />
      </div>
    );
  }

  const pos = layoutGraph(graph);
  const context = (graph.context as ShaderContextKind | undefined) ?? "object";
  const selNode = selected ? graph.nodes[selected] : undefined;

  return (
    <div data-testid="shader-editor" className="p-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] space-y-1.5 text-[10px]">
      <div className="flex items-center gap-1 flex-wrap">
        <span className="font-semibold">Shader Editor</span>
        {(["object", "world", "light"] as const).map((ctx) => (
          <button
            key={ctx}
            type="button"
            aria-pressed={context === ctx}
            onClick={() => emit(setGraphContext(graph, ctx))}
            className={`h-5 px-1.5 rounded cursor-pointer ${context === ctx ? "bg-[#cf6613] text-white" : "bg-[var(--bg-panel)] text-[var(--text-muted)]"}`}
          >
            {ctx[0].toUpperCase() + ctx.slice(1)}
          </button>
        ))}
        <button
          type="button"
          onClick={() => setFullGraph((v) => !v)}
          className="h-5 px-1.5 rounded bg-[var(--bg-panel)] text-[var(--text-muted)] cursor-pointer"
        >
          {fullGraph ? "Simple Params" : "Full Node Graph"}
        </button>
        <span className="flex items-center gap-1 ml-auto">
          <span className="inline-block w-2 h-2 rounded-full" style={{ background: SOCKET_COLORS.float }} /> Float
          <span className="inline-block w-2 h-2 rounded-full" style={{ background: SOCKET_COLORS.color }} /> Color
          <span className="inline-block w-2 h-2 rounded-full" style={{ background: SOCKET_COLORS.vector }} /> Vector
          <span className="inline-block w-2 h-2 rounded-full" style={{ background: SOCKET_COLORS.shader }} /> Shader
        </span>
      </div>

      {fullGraph ? (
        <svg data-testid="shader-graph-canvas" className="w-full h-44 bg-[var(--bg-panel)] rounded border border-[var(--border-color)]" viewBox="0 0 640 200">
          {Object.entries(graph.nodes).flatMap(([id, node]) =>
            Object.values(node)
              .filter((val): val is string => typeof val === "string" && Boolean(graph.nodes[val]))
              .map((target) => {
                const a = pos.get(target);
                const b = pos.get(id);
                if (!a || !b) return null;
                const kind = catalogByOp(node.op)?.output ?? "float";
                return (
                  <line
                    key={`${target}-${id}`}
                    x1={a.x + 150}
                    y1={a.y + 16}
                    x2={b.x}
                    y2={b.y + 16}
                    stroke={SOCKET_COLORS[kind]}
                    strokeWidth={1.5}
                  />
                );
              }),
          )}
          {Object.entries(graph.nodes).map(([id, node]) => {
            const p = pos.get(id) ?? { x: 0, y: 0 };
            const entry = catalogByOp(node.op);
            return (
              <g key={id} onClick={() => setSelected(id)} style={{ cursor: "pointer" }}>
                <rect x={p.x} y={p.y} width={150} height={32} rx={4} fill={selected === id ? "#cf6613" : "#2a2a33"} stroke={SOCKET_COLORS[entry?.output ?? "float"]} />
                <text x={p.x + 6} y={p.y + 14} fill="#eee" fontSize={9}>
                  {entry?.label ?? node.op}
                </text>
                <text x={p.x + 6} y={p.y + 26} fill="#999" fontSize={8}>
                  {id}
                </text>
              </g>
            );
          })}
        </svg>
      ) : (
        <div className="text-[var(--text-muted)]">Simple view — params dari preset aktif (graph penuh disembunyikan).</div>
      )}

      <div className="flex items-center gap-1">
        <select
          aria-label="Add shader node"
          className="flex-1 h-6 bg-[var(--bg-panel)] border border-[var(--border-color)] rounded"
          value={addOp}
          onChange={(e) => setAddOp(e.target.value)}
        >
          {NODE_CATALOG.map((e) => (
            <option key={e.op} value={e.op}>
              {e.label} ({e.op})
            </option>
          ))}
        </select>
        <button
          type="button"
          className="h-6 px-2 rounded bg-[#cf6613] text-white cursor-pointer"
          onClick={() => {
            const [next, id] = addGraphNode(graph, addOp);
            setSelected(id);
            emit(next);
          }}
        >
          + Node
        </button>
        {onApply && (
          <button
            type="button"
            className="h-6 px-2 rounded border border-[#cf6613]/60 cursor-pointer"
            onClick={() => onApply(JSON.stringify(graph, null, 2))}
          >
            Apply Graph
          </button>
        )}
      </div>

      {selNode && selected && (
        <div className="space-y-1 border-t border-[var(--border-color)] pt-1.5" data-testid="shader-node-inspector">
          <div className="flex items-center justify-between">
            <span className="font-mono">
              {selected} · {selNode.op}
            </span>
            <button
              type="button"
              className="text-red-400 cursor-pointer"
              onClick={() => {
                emit(removeGraphNode(graph, selected));
                setSelected(null);
              }}
            >
              Hapus node
            </button>
          </div>
          {Object.entries(selNode)
            .filter(([k]) => k !== "op")
            .map(([key, value]) => (
              <label key={key} className="flex items-center gap-1">
                <span className="w-24 text-[var(--text-muted)]">{key}</span>
                <input
                  aria-label={`Field ${key}`}
                  className="flex-1 h-5 bg-[var(--bg-panel)] border border-[var(--border-color)] rounded px-1 font-mono"
                  defaultValue={typeof value === "string" || typeof value === "number" ? String(value) : JSON.stringify(value)}
                  onBlur={(e) => {
                    const raw = e.target.value;
                    const num = Number(raw);
                    const nextVal: unknown = raw !== "" && Number.isFinite(num) && /^[-0-9.eE+]+$/.test(raw) ? num : raw;
                    emit(setNodeField(graph, selected, key, nextVal));
                  }}
                />
              </label>
            ))}
        </div>
      )}
      {error && <div className="text-red-400">{error}</div>}
    </div>
  );
}
