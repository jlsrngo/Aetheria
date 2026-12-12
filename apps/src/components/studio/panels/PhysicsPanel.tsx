// Physics Properties & Bake panel (K-SIM23): per-object simulation
// configuration tabs + cache/bake controls. All simulation executes in
// Rust (`core/motion` + `UnifiedScene`); this panel only emits typed
// action requests for the host to dispatch.
import { useState } from "react";
import {
  FORCE_FIELD_KINDS,
  PHYSICS_PRESETS,
  PHYSICS_TABS,
  bakeProgress,
  type BakeMode,
  type ForceFieldKind,
} from "./physicsPanelMath";

export type PhysicsAction =
  | { type: "configure"; tab: string; presetId: string | null }
  | { type: "force_field"; kind: ForceFieldKind; strength: number }
  | { type: "bake"; mode: BakeMode; frames: number }
  | { type: "toggle_collision"; enabled: boolean };

interface Props {
  onAction: (action: PhysicsAction) => void;
  /** Bake progress reported back by the Rust bake job (0..1). */
  bakeFraction?: number;
}

export function PhysicsPanel({ onAction, bakeFraction = 0 }: Props) {
  const [tab, setTab] = useState(PHYSICS_TABS[0].id);
  const [presetId, setPresetId] = useState<string | null>(null);
  const [forceKind, setForceKind] = useState<ForceFieldKind>("wind");
  const [forceStrength, setForceStrength] = useState(1);
  const [frames, setFrames] = useState(120);
  const [collisionOn, setCollisionOn] = useState(true);
  const progress = bakeProgress(bakeFraction * frames, frames);

  return (
    <div className="flex flex-col gap-1.5" data-testid="physics-panel">
      <div className="text-[11px] font-medium text-[var(--text-primary)]">Physics</div>
      <div className="flex flex-wrap gap-1" role="tablist" aria-label="Physics tabs">
        {PHYSICS_TABS.map((t) => (
          <button
            key={t.id}
            type="button"
            role="tab"
            aria-selected={tab === t.id}
            title={`${t.label} — ${t.kernel}`}
            onClick={() => {
              setTab(t.id);
              onAction({ type: "configure", tab: t.id, presetId });
            }}
            className={`h-5 px-1.5 rounded text-[10px] cursor-pointer ${
              tab === t.id ? "bg-[#cf6613] text-white" : "bg-[var(--bg-card)] text-[var(--text-muted)]"
            }`}
          >
            {t.label}
          </button>
        ))}
      </div>

      <label className="flex items-center gap-2 text-[10px] text-[var(--text-muted)]">
        Preset
        <select
          value={presetId ?? ""}
          onChange={(e) => {
            const v = e.target.value || null;
            setPresetId(v);
            onAction({ type: "configure", tab, presetId: v });
          }}
          className="h-5 rounded bg-[var(--bg-card)] text-[var(--text-primary)] px-1"
        >
          <option value="">(none)</option>
          {PHYSICS_PRESETS.map((p) => (
            <option key={p.id} value={p.id}>
              {p.label}
            </option>
          ))}
        </select>
      </label>

      <div className="flex items-center gap-2 text-[10px] text-[var(--text-muted)]">
        <span>Force field</span>
        <select
          value={forceKind}
          onChange={(e) => setForceKind(e.target.value as ForceFieldKind)}
          className="h-5 rounded bg-[var(--bg-card)] text-[var(--text-primary)] px-1"
        >
          {FORCE_FIELD_KINDS.map((k) => (
            <option key={k} value={k}>
              {k}
            </option>
          ))}
        </select>
        <input
          type="number"
          step="0.1"
          value={forceStrength}
          onChange={(e) => setForceStrength(Number(e.target.value))}
          className="h-5 w-16 rounded bg-[var(--bg-card)] text-[var(--text-primary)] px-1"
          aria-label="Force strength"
        />
        <button
          type="button"
          onClick={() => onAction({ type: "force_field", kind: forceKind, strength: forceStrength })}
          className="h-5 px-2 rounded text-[10px] bg-[var(--bg-card)] text-[var(--text-primary)] cursor-pointer"
        >
          Add
        </button>
      </div>

      <label className="flex items-center gap-2 text-[10px] text-[var(--text-muted)] cursor-pointer">
        <input
          type="checkbox"
          checked={collisionOn}
          onChange={(e) => {
            setCollisionOn(e.target.checked);
            onAction({ type: "toggle_collision", enabled: e.target.checked });
          }}
        />
        Collision enabled
      </label>

      <div className="flex items-center gap-2 text-[10px] text-[var(--text-muted)]">
        <span>Frames</span>
        <input
          type="number"
          min={1}
          value={frames}
          onChange={(e) => setFrames(Math.max(1, Math.round(Number(e.target.value) || 1)))}
          className="h-5 w-16 rounded bg-[var(--bg-card)] text-[var(--text-primary)] px-1"
          aria-label="Bake frames"
        />
        {(
          [
            ["bake", "Bake"],
            ["bake_all", "Bake All Dynamics"],
            ["free_bake", "Free Bake"],
            ["bake_to_keyframes", "Bake to Keyframes"],
          ] as [BakeMode, string][]
        ).map(([mode, label]) => (
          <button
            key={mode}
            type="button"
            onClick={() => onAction({ type: "bake", mode, frames })}
            className="h-5 px-2 rounded text-[10px] bg-[var(--bg-card)] text-[var(--text-primary)] cursor-pointer"
          >
            {label}
          </button>
        ))}
      </div>
      <div className="h-1.5 rounded bg-[var(--bg-card)] overflow-hidden" aria-label="Bake progress">
        <div className="h-full bg-[#cf6613]" style={{ width: `${Math.round(progress * 100)}%` }} />
      </div>
    </div>
  );
}
