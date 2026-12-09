import React from "react";
import { Brush, Move, Paintbrush, RotateCw, Scale, Sparkles } from "lucide-react";
import {
  clampBrushRadius,
  clampBrushStrength,
  type GizmoMode,
  type ViewportToolMode,
} from "./viewportToolMath";

export interface TransformGizmoControlsProps {
  gizmoMode: GizmoMode;
  toolMode: ViewportToolMode;
  brushRadius: number;
  brushStrength: number;
  editing: boolean;
  onChangeGizmoMode: (mode: GizmoMode) => void;
  onChangeToolMode: (mode: ViewportToolMode) => void;
  onChangeBrushRadius: (r: number) => void;
  onChangeBrushStrength: (s: number) => void;
  onGizmoStep: (axis: 0 | 1 | 2, sign: -1 | 1) => void;
}

export const TransformGizmoControls: React.FC<TransformGizmoControlsProps> = ({
  gizmoMode,
  toolMode,
  brushRadius,
  brushStrength,
  editing,
  onChangeGizmoMode,
  onChangeToolMode,
  onChangeBrushRadius,
  onChangeBrushStrength,
  onGizmoStep,
}) => {
  return (
    <div className="p-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] space-y-1.5">
      <div className="flex items-center justify-between gap-1">
        <span className="text-[10px] font-semibold">Viewport Tools</span>
        <div className="flex gap-1">
          {(
            [
              ["gizmo", Move, "Transform Gizmo"],
              ["sculpt", Brush, "Sculpt Brush (IR)"],
              ["weight_paint", Sparkles, "Skin Weight Paint"],
              ["texture_paint", Paintbrush, "Texture Paint"],
            ] as const
          ).map(([mode, Icon, label]) => (
            <button
              key={mode}
              type="button"
              onClick={() => onChangeToolMode(mode)}
              className={`px-1.5 py-0.5 rounded border text-[10px] inline-flex items-center gap-0.5 cursor-pointer ${
                toolMode === mode
                  ? "border-[#cf6613] bg-[#cf6613]/20 text-[var(--text-primary)]"
                  : "border-[var(--border-color)] text-[var(--text-secondary)]"
              }`}
              title={label}
            >
              <Icon className="w-2.5 h-2.5" />
            </button>
          ))}
        </div>
      </div>

      <div className="flex items-center justify-between gap-1">
        <span className="text-[10px] text-[var(--text-secondary)]">Transform Gizmo</span>
        <div className="flex gap-1">
          {(
            [
              ["translate", Move, "Move"],
              ["rotate", RotateCw, "Rotate"],
              ["scale", Scale, "Scale"],
            ] as const
          ).map(([mode, Icon, label]) => (
            <button
              key={mode}
              type="button"
              onClick={() => {
                onChangeToolMode("gizmo");
                onChangeGizmoMode(mode);
              }}
              className={`px-1.5 py-0.5 rounded border text-[10px] inline-flex items-center gap-0.5 cursor-pointer ${
                gizmoMode === mode
                  ? "border-[#cf6613] bg-[#cf6613]/20 text-[var(--text-primary)]"
                  : "border-[var(--border-color)] text-[var(--text-secondary)]"
              }`}
              title={label}
            >
              <Icon className="w-2.5 h-2.5" />
            </button>
          ))}
        </div>
      </div>

      <div className="grid grid-cols-3 gap-1 font-mono text-[10px]">
        {(["X", "Y", "Z"] as const).map((axisLabel, axisIdx) => (
          <div key={axisLabel} className="flex items-center justify-between gap-0.5">
            <button
              type="button"
              disabled={editing}
              onClick={() => onGizmoStep(axisIdx as 0 | 1 | 2, -1)}
              className="px-1.5 py-0.5 rounded border border-[var(--border-color)] bg-[var(--bg-panel)] cursor-pointer disabled:opacity-50"
            >
              -{axisLabel}
            </button>
            <button
              type="button"
              disabled={editing}
              onClick={() => onGizmoStep(axisIdx as 0 | 1 | 2, 1)}
              className="px-1.5 py-0.5 rounded border border-[var(--border-color)] bg-[var(--bg-panel)] cursor-pointer disabled:opacity-50"
            >
              +{axisLabel}
            </button>
          </div>
        ))}
      </div>

      {(toolMode === "sculpt" || toolMode === "weight_paint" || toolMode === "texture_paint") && (
        <div className="pt-1 border-t border-[var(--border-color)] space-y-1 text-[10px] font-mono">
          <div className="flex items-center justify-between gap-2">
            <span>Radius {brushRadius.toFixed(2)}m</span>
            <input
              type="range"
              aria-label="Viewport Brush Radius"
              min={0.02}
              max={0.8}
              step={0.02}
              value={brushRadius}
              onChange={(e) => onChangeBrushRadius(clampBrushRadius(Number(e.target.value)))}
              className="w-24 accent-[#cf6613]"
            />
          </div>
          <div className="flex items-center justify-between gap-2">
            <span>Strength {brushStrength.toFixed(2)}</span>
            <input
              type="range"
              aria-label="Viewport Brush Strength"
              min={0.05}
              max={1.0}
              step={0.05}
              value={brushStrength}
              onChange={(e) => onChangeBrushStrength(clampBrushStrength(Number(e.target.value)))}
              className="w-24 accent-[#cf6613]"
            />
          </div>
        </div>
      )}
    </div>
  );
};
