// UV Editor (K-MAT19): island canvas over plain triangle UV data.
// All unwrap/pack/sculpt math stays in Rust (`core/geometry` UV kernels);
// this panel only displays islands and emits action requests.
import React, { useEffect, useMemo, useRef, useState } from "react";
import { uvBounds, uvIslands, type UvTriangle } from "./uvEditorMath";

export type UvAction =
  // Audit UV-P0c: "abf" removed — no ABF solver exists in the Rust backend
  // (only LSCM `unwrap_lscm` and Smart UV `smart_uv_project`); offering it
  // in the UI implied a capability that was never implemented.
  | { type: "unwrap"; method: "lscm" | "smart" }
  | { type: "pack_exact" }
  | { type: "arrange" }
  | { type: "align"; mode: "auto" | "x" | "y" }
  | { type: "sculpt"; brush: "grab" | "pinch" | "relax"; radius: number; strength: number }
  | { type: "mark_seam" }
  | { type: "export_layout"; format: "svg" | "png" };

interface Props {
  tris: UvTriangle[];
  onAction: (action: UvAction) => void;
}

const ISLAND_COLORS = ["#cf6613", "#3fae5a", "#8a5fd6", "#e6c419", "#4da3d8", "#d84d7a"];

export function UvEditorPanel({ tris, onAction }: Props) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [selectedIsland, setSelectedIsland] = useState<number | null>(null);
  const [method, setMethod] = useState<"lscm" | "smart">("lscm");
  const [sculptBrush, setSculptBrush] = useState<"grab" | "pinch" | "relax">("grab");
  const [radius, setRadius] = useState(0.15);
  const [strength, setStrength] = useState(0.5);

  const islands = useMemo(() => uvIslands(tris), [tris]);
  const bounds = useMemo(() => uvBounds(tris), [tris]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const w = canvas.width;
    const h = canvas.height;
    ctx.fillStyle = "#191922";
    ctx.fillRect(0, 0, w, h);
    // UDIM grid lines at integer coords (fit bounds expands view).
    ctx.strokeStyle = "#33333f";
    ctx.lineWidth = 1;
    const view = bounds ?? { minU: 0, minV: 0, maxU: 1, maxV: 1 };
    const pad = 0.05 * Math.max(view.maxU - view.minU, view.maxV - view.minV, 1e-6);
    const x0 = view.minU - pad;
    const x1 = view.maxU + pad;
    const y0 = view.minV - pad;
    const y1 = view.maxV + pad;
    const px = (u: number) => ((u - x0) / Math.max(x1 - x0, 1e-9)) * w;
    const py = (v: number) => h - ((v - y0) / Math.max(y1 - y0, 1e-9)) * h;
    for (let gu = Math.ceil(view.minU); gu <= Math.floor(view.maxU); gu++) {
      ctx.beginPath();
      ctx.moveTo(px(gu), 0);
      ctx.lineTo(px(gu), h);
      ctx.stroke();
    }
    for (let gv = Math.ceil(view.minV); gv <= Math.floor(view.maxV); gv++) {
      ctx.beginPath();
      ctx.moveTo(0, py(gv));
      ctx.lineTo(w, py(gv));
      ctx.stroke();
    }
    islands.forEach((island, ii) => {
      const color = ISLAND_COLORS[ii % ISLAND_COLORS.length];
      ctx.strokeStyle = selectedIsland === ii ? "#ffffff" : color;
      ctx.lineWidth = selectedIsland === ii ? 2 : 1;
      for (const ti of island) {
        const tri = tris[ti];
        if (!tri) continue;
        ctx.beginPath();
        tri.uv.forEach(([u, v], ci) => {
          if (ci === 0) ctx.moveTo(px(u), py(v));
          else ctx.lineTo(px(u), py(v));
        });
        ctx.closePath();
        ctx.stroke();
      }
    });
  }, [tris, islands, bounds, selectedIsland]);

  const pickIsland = (e: React.MouseEvent<HTMLCanvasElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const u = (e.clientX - rect.left) / rect.width;
    const v = 1 - (e.clientY - rect.top) / rect.height;
    const view = bounds ?? { minU: 0, minV: 0, maxU: 1, maxV: 1 };
    const pad = 0.05 * Math.max(view.maxU - view.minU, view.maxV - view.minV, 1e-6);
    const wu = view.minU - pad + u * (view.maxU - view.minU + 2 * pad);
    const wv = view.minV - pad + v * (view.maxV - view.minV + 2 * pad);
    const inTri = (tri: UvTriangle) => {
      const [a, b, c] = tri.uv;
      if (!a || !b || !c) return false;
      const d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
      if (Math.abs(d) < 1e-12) return false;
      const l1 = ((b[1] - c[1]) * (wu - c[0]) + (c[0] - b[0]) * (wv - c[1])) / d;
      const l2 = ((c[1] - a[1]) * (wu - c[0]) + (a[0] - c[0]) * (wv - c[1])) / d;
      const l3 = 1 - l1 - l2;
      return l1 >= -0.02 && l2 >= -0.02 && l3 >= -0.02;
    };
    const hit = islands.findIndex((island) => island.some((ti) => tris[ti] && inTri(tris[ti])));
    setSelectedIsland(hit >= 0 ? hit : null);
  };

  if (tris.length === 0) {
    return (
      <div data-testid="uv-editor" className="p-2 text-[10px] text-[var(--text-muted)] border border-[var(--border-color)] rounded bg-[var(--bg-card)]">
        UV Editor: belum ada mesh ber-UV (jalankan Unwrap dulu).
      </div>
    );
  }

  return (
    <div data-testid="uv-editor" className="p-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] space-y-1.5 text-[10px]">
      <div className="flex items-center justify-between">
        <span className="font-semibold">UV Editor</span>
        <span className="text-[var(--text-muted)]">
          {islands.length} pulau · {tris.length} tris
          {selectedIsland !== null ? ` · pulau ${selectedIsland + 1}` : ""}
        </span>
      </div>
      <canvas
        ref={canvasRef}
        width={320}
        height={220}
        className="w-full rounded border border-[var(--border-color)] cursor-crosshair"
        onClick={pickIsland}
        data-testid="uv-editor-canvas"
      />
      <div className="flex items-center gap-1 flex-wrap">
        <select aria-label="Unwrap method" className="h-6 bg-[var(--bg-panel)] border border-[var(--border-color)] rounded" value={method} onChange={(e) => setMethod(e.target.value as typeof method)}>
          <option value="lscm">Unwrap (LSCM)</option>
          <option value="smart">Smart UV Project</option>
        </select>
        <button type="button" className="h-6 px-2 rounded bg-[#cf6613] text-white cursor-pointer" onClick={() => onAction({ type: "unwrap", method })}>
          Unwrap
        </button>
        <button type="button" className="h-6 px-2 rounded bg-[var(--bg-panel)] cursor-pointer" onClick={() => onAction({ type: "pack_exact" })}>
          Pack Exact
        </button>
        <button type="button" className="h-6 px-2 rounded bg-[var(--bg-panel)] cursor-pointer" onClick={() => onAction({ type: "arrange" })}>
          Arrange
        </button>
        <button type="button" className="h-6 px-2 rounded bg-[var(--bg-panel)] cursor-pointer" onClick={() => onAction({ type: "mark_seam" })}>
          Mark Seam
        </button>
        {/* Audit UV-P0c: Align action existed in the type but had no control. */}
        <span className="text-[var(--text-muted)]">Align:</span>
        <button type="button" className="h-6 px-2 rounded bg-[var(--bg-panel)] cursor-pointer" onClick={() => onAction({ type: "align", mode: "auto" })}>
          Auto
        </button>
        <button type="button" className="h-6 px-2 rounded bg-[var(--bg-panel)] cursor-pointer" onClick={() => onAction({ type: "align", mode: "x" })}>
          X
        </button>
        <button type="button" className="h-6 px-2 rounded bg-[var(--bg-panel)] cursor-pointer" onClick={() => onAction({ type: "align", mode: "y" })}>
          Y
        </button>
      </div>
      <div className="flex items-center gap-1 flex-wrap">
        <select aria-label="UV sculpt brush" className="h-6 bg-[var(--bg-panel)] border border-[var(--border-color)] rounded" value={sculptBrush} onChange={(e) => setSculptBrush(e.target.value as typeof sculptBrush)}>
          <option value="grab">Grab</option>
          <option value="pinch">Pinch</option>
          <option value="relax">Relax</option>
        </select>
        <label className="flex items-center gap-1">
          R
          <input aria-label="Sculpt radius" type="range" min={0.02} max={0.5} step={0.01} value={radius} onChange={(e) => setRadius(Number(e.target.value))} className="w-16 accent-[#cf6613]" />
        </label>
        <label className="flex items-center gap-1">
          S
          <input aria-label="Sculpt strength" type="range" min={0} max={1} step={0.05} value={strength} onChange={(e) => setStrength(Number(e.target.value))} className="w-16 accent-[#cf6613]" />
        </label>
        <button type="button" className="h-6 px-2 rounded bg-[var(--bg-panel)] cursor-pointer" onClick={() => onAction({ type: "sculpt", brush: sculptBrush, radius, strength })}>
          Sculpt
        </button>
        <button type="button" className="h-6 px-2 rounded bg-[var(--bg-panel)] cursor-pointer" onClick={() => onAction({ type: "export_layout", format: "svg" })}>
          Export SVG
        </button>
        <button type="button" className="h-6 px-2 rounded bg-[var(--bg-panel)] cursor-pointer" onClick={() => onAction({ type: "export_layout", format: "png" })}>
          Export PNG
        </button>
      </div>
    </div>
  );
}
