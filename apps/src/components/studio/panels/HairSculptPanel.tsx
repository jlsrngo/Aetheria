// Hair Sculpt mode panel (K-SIM23): 16 grooming brushes with
// radius/strength/symmetry controls. Grooming executes in Rust
// (`geometry::nodes::hair` brushes, K-SIM3); this panel emits typed
// brush requests for the host to dispatch to the viewport tool.
import { useState } from "react";
import { HAIR_BRUSHES } from "./hairSculptMath";

export interface HairBrushAction {
  type: "brush";
  brushId: string;
  radius: number;
  strength: number;
  symmetryX: boolean;
  collideWithMesh: boolean;
}

interface Props {
  onBrush: (action: HairBrushAction) => void;
}

export function HairSculptPanel({ onBrush }: Props) {
  const [brushId, setBrushId] = useState("comb");
  const [radius, setRadius] = useState(0.25);
  const [strength, setStrength] = useState(0.5);
  const [symmetryX, setSymmetryX] = useState(false);
  const [collide, setCollide] = useState(true);

  const emit = (next: Partial<HairBrushAction>) => {
    onBrush({
      type: "brush",
      brushId,
      radius,
      strength,
      symmetryX,
      collideWithMesh: collide,
      ...next,
    });
  };

  return (
    <div className="flex flex-col gap-1.5" data-testid="hair-sculpt-panel">
      <div className="text-[11px] font-medium text-[var(--text-primary)]">Hair Sculpt</div>
      <div className="flex flex-wrap gap-1" role="group" aria-label="Hair brushes">
        {HAIR_BRUSHES.map((b) => (
          <button
            key={b.id}
            type="button"
            aria-pressed={brushId === b.id}
            title={b.implemented ? b.label : `${b.label} (backend pending)`}
            onClick={() => {
              setBrushId(b.id);
              emit({ brushId: b.id });
            }}
            className={`h-5 px-1.5 rounded text-[10px] cursor-pointer ${
              brushId === b.id ? "bg-[#cf6613] text-white" : "bg-[var(--bg-card)] text-[var(--text-muted)]"
            }`}
          >
            {b.label}
          </button>
        ))}
      </div>
      <label className="flex items-center gap-2 text-[10px] text-[var(--text-muted)]">
        Radius
        <input
          type="range"
          min={0.01}
          max={2}
          step={0.01}
          value={radius}
          onChange={(e) => {
            const v = Number(e.target.value);
            setRadius(v);
            emit({ radius: v });
          }}
          className="flex-1"
          aria-label="Brush radius"
        />
        <span>{radius.toFixed(2)}</span>
      </label>
      <label className="flex items-center gap-2 text-[10px] text-[var(--text-muted)]">
        Strength
        <input
          type="range"
          min={0}
          max={1}
          step={0.01}
          value={strength}
          onChange={(e) => {
            const v = Number(e.target.value);
            setStrength(v);
            emit({ strength: v });
          }}
          className="flex-1"
          aria-label="Brush strength"
        />
        <span>{strength.toFixed(2)}</span>
      </label>
      <label className="flex items-center gap-4 text-[10px] text-[var(--text-muted)] cursor-pointer">
        <span className="flex items-center gap-1">
          <input
            type="checkbox"
            checked={symmetryX}
            onChange={(e) => {
              setSymmetryX(e.target.checked);
              emit({ symmetryX: e.target.checked });
            }}
          />
          Symmetry X
        </span>
        <span className="flex items-center gap-1">
          <input
            type="checkbox"
            checked={collide}
            onChange={(e) => {
              setCollide(e.target.checked);
              emit({ collideWithMesh: e.target.checked });
            }}
          />
          Collide with mesh
        </span>
      </label>
    </div>
  );
}
