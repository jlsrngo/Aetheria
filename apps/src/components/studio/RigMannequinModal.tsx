import React, { useEffect, useRef, useState } from "react";
import { Crosshair, Loader2, RotateCcw, Save, X } from "lucide-react";
import { API_BASE, activeDirectory, apiFetch } from "../../lib/api";
import { MannequinSidebar } from "./mannequin/MannequinSidebar";
import { MannequinViewport } from "./mannequin/MannequinViewport";
import {
  addCustomPointer,
  createDefaultMannequinSpec,
  defaultSkinChainForBone,
  deleteManualPoseAt,
  removeAttachment,
  removeCustomPointer,
  screenDeltaToLocalDelta,
  toggleHideMannequinBody,
  upsertAttachment,
  upsertManualPoseDot,
} from "./rigMannequinUtils";
import {
  computeRigDuration,
  type ProjectedActorRig,
  type ProjectedJointDot,
  type RigFilmSpec,
} from "./rigStudioUtils";

export interface RigMannequinModalProps {
  isOpen: boolean;
  onClose: () => void;
  onSpecSaved?: (spec: RigFilmSpec) => void;
}

export const RigMannequinModal: React.FC<RigMannequinModalProps> = ({
  isOpen,
  onClose,
  onSpecSaved,
}) => {
  const [spec, setSpec] = useState<RigFilmSpec>(createDefaultMannequinSpec);
  const [timeSec, setTimeSec] = useState(0);
  const [previewUrl, setPreviewUrl] = useState<string | null>(null);
  const [projected, setProjected] = useState<ProjectedActorRig | null>(null);
  const [selectedDotId, setSelectedDotId] = useState<string | null>("HandR");
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const stageRef = useRef<HTMLDivElement | null>(null);
  const prevBlobRef = useRef<string | null>(null);
  const dragRef = useRef<{
    dot: ProjectedJointDot;
    startClientX: number;
    startClientY: number;
    rectW: number;
    rectH: number;
  } | null>(null);

  const primaryActor = spec.actors[0];
  const duration = computeRigDuration(spec);

  // Load workspace rig-film.json when modal opens
  useEffect(() => {
    if (!isOpen) return;
    let cancelled = false;
    (async () => {
      try {
        const ws = activeDirectory();
        const q = ws ? `?workspaceDir=${encodeURIComponent(ws)}` : "";
        const res = await apiFetch(`${API_BASE}/studio/rig/spec${q}`);
        if (!res.ok) return;
        const body = (await res.json()) as {
          data?: { exists: boolean; spec: RigFilmSpec };
        };
        if (!cancelled && body.data?.spec) {
          setSpec(body.data.spec);
          setStatusMsg(
            body.data.exists
              ? "Dimuat dari rig-film.json workspace"
              : "Mannequin patokan gerak siap — geser titik atau tambah pointer"
          );
        }
      } catch {
        // Fallback silently to default mannequin spec
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [isOpen]);

  // Escape key closes modal
  useEffect(() => {
    if (!isOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [isOpen, onClose]);

  // Render preview PNG + fetch projected 2D joint/pointer coordinates whenever spec or timeSec changes
  useEffect(() => {
    if (!isOpen) return;
    const ctrl = new AbortController();
    const timer = window.setTimeout(async () => {
      setLoading(true);
      try {
        const payload = JSON.stringify({
          workspaceDir: activeDirectory(),
          spec,
          t: timeSec,
          w: 640,
          h: 360,
        });
        const [prevRes, jointsRes] = await Promise.all([
          apiFetch(`${API_BASE}/studio/rig/preview`, {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            signal: ctrl.signal,
            body: payload,
          }),
          apiFetch(`${API_BASE}/studio/rig/joints`, {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            signal: ctrl.signal,
            body: payload,
          }),
        ]);
        if (!prevRes.ok) throw new Error(`Preview HTTP ${prevRes.status}`);
        const blob = await prevRes.blob();
        const url = URL.createObjectURL(blob);
        if (prevBlobRef.current) URL.revokeObjectURL(prevBlobRef.current);
        prevBlobRef.current = url;
        setPreviewUrl(url);

        if (jointsRes.ok) {
          const jBody = (await jointsRes.json()) as {
            data?: { actors?: ProjectedActorRig[] };
          };
          setProjected(jBody.data?.actors?.[0] ?? null);
        }
        setErrorMsg(null);
      } catch (err) {
        if (err instanceof DOMException && err.name === "AbortError") return;
        setErrorMsg(err instanceof Error ? err.message : "Gagal merender mannequin");
      } finally {
        setLoading(false);
      }
    }, 60);

    return () => {
      window.clearTimeout(timer);
      ctrl.abort();
    };
  }, [isOpen, spec, timeSec]);

  useEffect(() => {
    return () => {
      if (prevBlobRef.current) URL.revokeObjectURL(prevBlobRef.current);
    };
  }, []);

  if (!isOpen || !primaryActor) return null;

  const handleDotPointerDown = (dot: ProjectedJointDot, e: React.PointerEvent<HTMLButtonElement>) => {
    e.preventDefault();
    e.stopPropagation();
    setSelectedDotId(dot.id);
    if (!dot.draggable || !stageRef.current) return;
    const rect = stageRef.current.getBoundingClientRect();
    dragRef.current = {
      dot,
      startClientX: e.clientX,
      startClientY: e.clientY,
      rectW: Math.max(1, rect.width),
      rectH: Math.max(1, rect.height),
    };
    e.currentTarget.setPointerCapture(e.pointerId);
  };

  const handleDotPointerUp = (e: React.PointerEvent<HTMLButtonElement>) => {
    const drag = dragRef.current;
    if (!drag) return;
    dragRef.current = null;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    const du = (e.clientX - drag.startClientX) / drag.rectW;
    const dv = (e.clientY - drag.startClientY) / drag.rectH;
    if (Math.abs(du) < 0.004 && Math.abs(dv) < 0.004) return;
    const [dx, dy] = screenDeltaToLocalDelta(du, dv, 3.1);
    const nextLocal: [number, number, number] = [
      drag.dot.localPos[0] + dx,
      drag.dot.localPos[1] + dy,
      drag.dot.localPos[2],
    ];
    setSpec((prev) =>
      upsertManualPoseDot(
        prev,
        primaryActor.id,
        timeSec,
        drag.dot.id,
        drag.dot.kind,
        nextLocal,
        [dx, dy]
      )
    );
    setStatusMsg(`Titik "${drag.dot.label}" digeser @ ${timeSec.toFixed(2)}s`);
  };

  const handleAddPointer = (id: string, bone: string) => {
    setSpec((prev) =>
      addCustomPointer(prev, primaryActor.id, {
        id,
        label: id.trim(),
        bone,
      })
    );
    setStatusMsg(`Pointer baru ditambahkan ke tulang ${bone}`);
  };

  const handleAddAttachment = (target: string, image: string, sz: number, flexSkin: boolean) => {
    const skinChain = flexSkin ? defaultSkinChainForBone(target) : undefined;
    setSpec((prev) =>
      upsertAttachment(prev, primaryActor.id, {
        id: `att_${target}_${Date.now() % 1000}`,
        target,
        image,
        size: [sz, sz],
        offset: [0, 0, 0.04],
        billboard: !skinChain,
        ...(skinChain ? { skin_bones: skinChain } : {}),
      })
    );
    setStatusMsg(
      skinChain
        ? `Gambar lentur (LBS: ${skinChain.join(" → ")}) ditempel`
        : `Gambar ditempel ke "${target}"`
    );
  };

  const handleSaveToWorkspace = async () => {
    setSaving(true);
    setErrorMsg(null);
    try {
      const res = await apiFetch(`${API_BASE}/studio/rig/spec`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          workspaceDir: activeDirectory(),
          specPath: "rig-film.json",
          spec,
        }),
      });
      const json = (await res.json()) as { data?: { path: string }; error?: string };
      if (!res.ok) throw new Error(json.error || `HTTP ${res.status}`);
      setStatusMsg(
        `Tersimpan ke ${json.data?.path ?? "rig-film.json"} — siap dibaca & ditambah LLM`
      );
      onSpecSaved?.(spec);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Gagal menyimpan rig-film.json");
    } finally {
      setSaving(false);
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Popup Rig Mannequin & Pointer Gerak"
      data-testid="rig-mannequin-modal"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-xs p-4"
    >
      <div className="w-full max-w-5xl max-h-[90vh] flex flex-col rounded-[var(--radius-panel)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-[var(--text-primary)] shadow-2xl overflow-hidden">
        {/* Header */}
        <div className="px-4 py-3 border-b border-[var(--border-color)] flex items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <Crosshair className="w-4 h-4 text-[#cf6613]" />
            <h2 className="text-sm font-semibold">
              Mannequin Patokan Gerak &amp; Pointer Rig Manual (2-Arah LLM)
            </h2>
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => {
                setSpec(createDefaultMannequinSpec());
                setTimeSec(0);
                setStatusMsg("Mannequin di-reset ke pose dasar");
              }}
              className="h-7 px-2.5 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] inline-flex items-center gap-1 cursor-pointer"
            >
              <RotateCcw className="w-3 h-3" />
              <span>Reset</span>
            </button>
            <button
              type="button"
              onClick={onClose}
              aria-label="Tutup Popup Mannequin"
              className="w-7 h-7 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Main 2-column body */}
        <div className="flex-1 min-h-0 grid grid-cols-1 lg:grid-cols-12 overflow-hidden">
          <MannequinViewport
            stageRef={stageRef}
            previewUrl={previewUrl}
            projected={projected}
            selectedDotId={selectedDotId}
            loading={loading}
            fps={spec.fps}
            timeSec={timeSec}
            duration={duration}
            primaryActor={primaryActor}
            onDotPointerDown={handleDotPointerDown}
            onDotPointerUp={handleDotPointerUp}
            onTimeChange={setTimeSec}
            onDeleteManualPose={(t) =>
              setSpec((prev) => deleteManualPoseAt(prev, primaryActor.id, t))
            }
          />
          <MannequinSidebar
            primaryActor={primaryActor}
            statusMsg={statusMsg}
            errorMsg={errorMsg}
            onToggleHideBody={(checked) =>
              setSpec((prev) => toggleHideMannequinBody(prev, primaryActor.id, checked))
            }
            onAddPointer={handleAddPointer}
            onRemovePointer={(id) =>
              setSpec((prev) => removeCustomPointer(prev, primaryActor.id, id))
            }
            onAddAttachment={handleAddAttachment}
            onRemoveAttachment={(id) =>
              setSpec((prev) => removeAttachment(prev, primaryActor.id, id))
            }
          />
        </div>

        {/* Footer */}
        <div className="px-4 py-2.5 border-t border-[var(--border-color)] flex items-center justify-between gap-2 bg-[var(--bg-panel)]">
          <span className="text-[11px] text-[var(--text-secondary)]">
            Disimpan ke <code className="font-mono">rig-film.json</code> — LLM dapat langsung membaca, menempel gambar desain karakter, &amp; menambah pointer sendiri.
          </span>
          <button
            type="button"
            disabled={saving}
            onClick={() => void handleSaveToWorkspace()}
            aria-label="Simpan Rig Mannequin ke Workspace"
            className="h-8 px-3.5 rounded-[var(--radius-control)] bg-[#cf6613] text-white text-xs font-medium inline-flex items-center gap-1.5 cursor-pointer disabled:opacity-50 shrink-0"
          >
            {saving ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Save className="w-3.5 h-3.5" />}
            <span>Simpan rig-film.json</span>
          </button>
        </div>
      </div>
    </div>
  );
};
