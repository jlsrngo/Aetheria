// Texture Paint toolbar (K-MAT19): brush modes, layer stack, and UDIM
// tile management UI. Painting itself stays in Rust (`core/material`
// PaintCanvas); this panel only manages tool/layer state and emits
// stroke requests.
import { useState } from "react";

export type PaintTool =
  | "draw"
  | "soften"
  | "sharpen"
  | "clone"
  | "smudge"
  | "fill"
  | "gradient"
  | "project_image";

export interface PaintLayerUi {
  id: string;
  name: string;
  slot: "albedo" | "roughness" | "metallic" | "height" | "normal" | "emissive" | "opacity";
  opacity: number;
  blend: string;
  visible: boolean;
}

export interface PaintToolRequest {
  tool: PaintTool;
  radius: number;
  strength: number;
  hardness: number;
  layers: PaintLayerUi[];
  activeLayerId: string | null;
  udimTiles: number[];
}

interface Props {
  onToolRequest: (req: PaintToolRequest) => void;
}

const BLENDS = ["normal", "multiply", "overlay", "add", "subtract", "screen"];
const SLOTS: PaintLayerUi["slot"][] = ["albedo", "roughness", "metallic", "height", "normal", "emissive", "opacity"];

export function TexturePaintPanel({ onToolRequest }: Props) {
  const [tool, setTool] = useState<PaintTool>("draw");
  const [radius, setRadius] = useState(0.12);
  const [strength, setStrength] = useState(0.8);
  const [hardness, setHardness] = useState(0.5);
  const [symmetry, setSymmetry] = useState<"off" | "x" | "xyz" | "radial">("off");
  const [layers, setLayers] = useState<PaintLayerUi[]>([
    { id: "l1", name: "Albedo 1", slot: "albedo", opacity: 1, blend: "normal", visible: true },
  ]);
  const [activeLayerId, setActiveLayerId] = useState<string | null>("l1");
  const [tiles, setTiles] = useState<number[]>([1001]);

  const emit = (patch: Partial<PaintToolRequest>) => {
    onToolRequest({
      tool,
      radius,
      strength,
      hardness,
      layers,
      activeLayerId,
      udimTiles: tiles,
      ...patch,
    });
  };

  return (
    <div data-testid="texture-paint-panel" className="p-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] space-y-1.5 text-[10px]">
      <div className="font-semibold">Texture Paint</div>
      <div className="flex flex-wrap gap-1">
        {(["draw", "soften", "sharpen", "clone", "smudge", "fill", "gradient", "project_image"] as PaintTool[]).map((t) => (
          <button
            key={t}
            type="button"
            aria-pressed={tool === t}
            onClick={() => {
              setTool(t);
              emit({ tool: t });
            }}
            className={`h-6 px-1.5 rounded cursor-pointer ${tool === t ? "bg-[#cf6613] text-white" : "bg-[var(--bg-panel)] text-[var(--text-muted)]"}`}
          >
            {t === "project_image" ? "Project Image" : t[0].toUpperCase() + t.slice(1)}
          </button>
        ))}
      </div>
      <div className="flex items-center gap-2 flex-wrap">
        <label className="flex items-center gap-1">
          Radius
          <input aria-label="Brush radius" type="range" min={0.01} max={0.5} step={0.01} value={radius} onChange={(e) => { setRadius(Number(e.target.value)); emit({ radius: Number(e.target.value) }); }} className="w-20 accent-[#cf6613]" />
        </label>
        <label className="flex items-center gap-1">
          Strength
          <input aria-label="Brush strength" type="range" min={0} max={1} step={0.05} value={strength} onChange={(e) => { setStrength(Number(e.target.value)); emit({ strength: Number(e.target.value) }); }} className="w-20 accent-[#cf6613]" />
        </label>
        <label className="flex items-center gap-1">
          Hardness
          <input aria-label="Brush hardness" type="range" min={0} max={1} step={0.05} value={hardness} onChange={(e) => { setHardness(Number(e.target.value)); emit({ hardness: Number(e.target.value) }); }} className="w-20 accent-[#cf6613]" />
        </label>
        <select aria-label="Symmetry" className="h-6 bg-[var(--bg-panel)] border border-[var(--border-color)] rounded" value={symmetry} onChange={(e) => setSymmetry(e.target.value as typeof symmetry)}>
          <option value="off">Symmetry Off</option>
          <option value="x">Mirror X</option>
          <option value="xyz">Mirror XYZ</option>
          <option value="radial">Radial</option>
        </select>
      </div>

      <div className="border-t border-[var(--border-color)] pt-1.5 space-y-1">
        <div className="flex items-center justify-between">
          <span className="font-semibold">Layers</span>
          <button
            type="button"
            className="h-5 px-1.5 rounded bg-[var(--bg-panel)] cursor-pointer"
            onClick={() => {
              const id = `l${layers.length + 1}-${Date.now() % 100000}`;
              const next = [...layers, { id, name: `Layer ${layers.length + 1}`, slot: "albedo" as const, opacity: 1, blend: "normal", visible: true }];
              setLayers(next);
              setActiveLayerId(id);
              emit({ layers: next, activeLayerId: id });
            }}
          >
            + Layer
          </button>
        </div>
        {layers.map((layer) => (
          <div key={layer.id} className={`flex items-center gap-1 rounded px-1 py-0.5 ${activeLayerId === layer.id ? "bg-[var(--bg-panel)]" : ""}`} onClick={() => { setActiveLayerId(layer.id); emit({ activeLayerId: layer.id }); }}>
            <button
              type="button"
              aria-label={`Toggle visibility ${layer.name}`}
              className="cursor-pointer"
              onClick={(e) => {
                e.stopPropagation();
                const next = layers.map((l) => (l.id === layer.id ? { ...l, visible: !l.visible } : l));
                setLayers(next);
                emit({ layers: next });
              }}
            >
              {layer.visible ? "◉" : "○"}
            </button>
            <span className="flex-1 truncate">{layer.name}</span>
            <select
              aria-label={`Slot ${layer.name}`}
              className="h-5 bg-[var(--bg-card)] border border-[var(--border-color)] rounded"
              value={layer.slot}
              onClick={(e) => e.stopPropagation()}
              onChange={(e) => {
                const next = layers.map((l) => (l.id === layer.id ? { ...l, slot: e.target.value as PaintLayerUi["slot"] } : l));
                setLayers(next);
                emit({ layers: next });
              }}
            >
              {SLOTS.map((s) => (
                <option key={s} value={s}>{s}</option>
              ))}
            </select>
            <select
              aria-label={`Blend ${layer.name}`}
              className="h-5 bg-[var(--bg-card)] border border-[var(--border-color)] rounded"
              value={layer.blend}
              onClick={(e) => e.stopPropagation()}
              onChange={(e) => {
                const next = layers.map((l) => (l.id === layer.id ? { ...l, blend: e.target.value } : l));
                setLayers(next);
                emit({ layers: next });
              }}
            >
              {BLENDS.map((b) => (
                <option key={b} value={b}>{b}</option>
              ))}
            </select>
            <input
              aria-label={`Opacity ${layer.name}`}
              type="range"
              min={0}
              max={1}
              step={0.05}
              value={layer.opacity}
              className="w-14 accent-[#cf6613]"
              onClick={(e) => e.stopPropagation()}
              onChange={(e) => {
                const next = layers.map((l) => (l.id === layer.id ? { ...l, opacity: Number(e.target.value) } : l));
                setLayers(next);
                emit({ layers: next });
              }}
            />
          </div>
        ))}
      </div>

      <div className="border-t border-[var(--border-color)] pt-1.5 flex items-center gap-1 flex-wrap">
        <span className="font-semibold">UDIM</span>
        {tiles.map((t) => (
          <span key={t} className="inline-flex items-center gap-0.5 px-1 rounded bg-[var(--bg-panel)]">
            {t}
            <button
              type="button"
              aria-label={`Remove tile ${t}`}
              className="text-red-400 cursor-pointer"
              onClick={() => {
                const next = tiles.filter((x) => x !== t);
                setTiles(next);
                emit({ udimTiles: next });
              }}
            >
              ×
            </button>
          </span>
        ))}
        <button
          type="button"
          className="h-5 px-1.5 rounded bg-[var(--bg-panel)] cursor-pointer"
          onClick={() => {
            const next = [...tiles, 1001 + tiles.length].sort((a, b) => a - b);
            setTiles(next);
            emit({ udimTiles: next });
          }}
        >
          + Tile
        </button>
      </div>
    </div>
  );
}
