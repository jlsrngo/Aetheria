import React from "react";
import { Loader2 } from "lucide-react";
import { cn } from "../../../lib/utils";
import {
  formatRigTimecode,
  type ProjectedActorRig,
  type ProjectedJointDot,
  type RigActorSpec,
} from "../rigStudioUtils";

export interface MannequinViewportProps {
  stageRef: React.RefObject<HTMLDivElement | null>;
  previewUrl: string | null;
  projected: ProjectedActorRig | null;
  selectedDotId: string | null;
  loading: boolean;
  fps: number;
  timeSec: number;
  duration: number;
  primaryActor: RigActorSpec;
  onDotPointerDown: (dot: ProjectedJointDot, e: React.PointerEvent<HTMLButtonElement>) => void;
  onDotPointerUp: (e: React.PointerEvent<HTMLButtonElement>) => void;
  onTimeChange: (t: number) => void;
  onDeleteManualPose: (t: number) => void;
}

export const MannequinViewport: React.FC<MannequinViewportProps> = ({
  stageRef,
  previewUrl,
  projected,
  selectedDotId,
  loading,
  fps,
  timeSec,
  duration,
  primaryActor,
  onDotPointerDown,
  onDotPointerUp,
  onTimeChange,
  onDeleteManualPose,
}) => {
  const dotMap = new Map<string, ProjectedJointDot>();
  for (const d of projected?.dots ?? []) {
    dotMap.set(d.id, d);
  }

  return (
    <div className="lg:col-span-7 flex flex-col gap-2.5 p-3 border-b lg:border-b-0 lg:border-r border-[var(--border-color)] bg-[var(--bg-editor)]">
      <div className="text-[11px] text-[var(--text-secondary)] flex items-center justify-between">
        <span>
          Klik &amp; geser titik berwarna (hijau = tangan IK, biru = kaki IK, oranye = kepala/pinggul, ungu = pointer kustom).
        </span>
        {loading && <Loader2 className="w-3.5 h-3.5 animate-spin text-[#cf6613]" />}
      </div>

      <div
        ref={stageRef}
        data-testid="mannequin-interactive-stage"
        className="relative w-full aspect-video rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)] overflow-hidden select-none"
      >
        {previewUrl ? (
          <img
            src={previewUrl}
            alt="Mannequin Rig Preview"
            draggable={false}
            className="w-full h-full object-contain pointer-events-none"
          />
        ) : (
          <div className="w-full h-full flex items-center justify-center text-xs text-[var(--text-secondary)]">
            Memuat Mannequin 3D...
          </div>
        )}

        {/* Skeleton edge lines */}
        <svg
          viewBox="0 0 100 100"
          preserveAspectRatio="none"
          className="absolute inset-0 w-full h-full pointer-events-none"
        >
          {(projected?.edges ?? []).map(([aId, bId]) => {
            const a = dotMap.get(aId);
            const b = dotMap.get(bId);
            if (!a || !b) return null;
            return (
              <line
                key={`${aId}-${bId}`}
                x1={a.screen[0] * 100}
                y1={a.screen[1] * 100}
                x2={b.screen[0] * 100}
                y2={b.screen[1] * 100}
                stroke="rgba(255,255,255,0.65)"
                strokeWidth="0.45"
                strokeDasharray={b.kind === "pointer" ? "1.2 0.8" : undefined}
              />
            );
          })}
        </svg>

        {/* Interactive motion & pointer dots */}
        {(projected?.dots ?? []).map((dot) => {
          const isSelected = selectedDotId === dot.id;
          const sizePx = dot.draggable ? 16 : 9;
          return (
            <button
              key={dot.id}
              type="button"
              data-testid={`rig-dot-${dot.id}`}
              aria-label={`Titik gerak ${dot.label}`}
              title={`${dot.label} (${dot.bone})${dot.draggable ? " — geser untuk mengatur pose" : ""}`}
              onPointerDown={(e) => onDotPointerDown(dot, e)}
              onPointerUp={onDotPointerUp}
              style={{
                left: `${dot.screen[0] * 100}%`,
                top: `${dot.screen[1] * 100}%`,
                width: `${sizePx}px`,
                height: `${sizePx}px`,
                backgroundColor: dot.color,
              }}
              className={cn(
                "absolute -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white shadow-md transition-transform",
                dot.draggable ? "cursor-grab active:cursor-grabbing hover:scale-125" : "opacity-75 pointer-events-none",
                isSelected && "ring-2 ring-[#cf6613] scale-125"
              )}
            />
          );
        })}
      </div>

      {/* Keyframe scrub bar */}
      <div className="flex flex-col gap-2 p-2.5 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)]">
        <div className="flex items-center gap-3">
          <span className="font-mono text-[11px] tabular-nums w-16">
            {formatRigTimecode(timeSec, fps)}
          </span>
          <input
            type="range"
            aria-label="Waktu Pose Mannequin"
            min={0}
            max={duration}
            step={0.1}
            value={timeSec}
            onChange={(e) => onTimeChange(Number(e.target.value))}
            className="flex-1 accent-[#cf6613] cursor-pointer"
          />
          <span className="font-mono text-[11px] text-[var(--text-secondary)]">
            {duration.toFixed(1)}s
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
          <span className="text-[var(--text-secondary)]">Keyframe Manual:</span>
          {(primaryActor.manual_poses ?? []).length === 0 ? (
            <span className="text-[var(--text-dim)] italic">
              Geser titik gerak di atas untuk membuat keyframe otomatis
            </span>
          ) : (
            (primaryActor.manual_poses ?? []).map((kf) => (
              <span
                key={kf.t}
                className="inline-flex items-center gap-1 px-2 py-0.5 rounded-[var(--radius-pill)] border border-[var(--border-color)] bg-[var(--bg-card)] font-mono text-[10px]"
              >
                <button
                  type="button"
                  onClick={() => onTimeChange(kf.t)}
                  className="cursor-pointer hover:text-[#cf6613]"
                >
                  {kf.t.toFixed(2)}s
                </button>
                <button
                  type="button"
                  aria-label={`Hapus keyframe ${kf.t.toFixed(2)}s`}
                  onClick={() => onDeleteManualPose(kf.t)}
                  className="text-[var(--text-dim)] hover:text-red-400 cursor-pointer"
                >
                  ×
                </button>
              </span>
            ))
          )}
        </div>
      </div>
    </div>
  );
};
