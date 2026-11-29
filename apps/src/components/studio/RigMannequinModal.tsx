import React, { useEffect, useRef, useState } from "react";
import {
  Crosshair,
  ImagePlus,
  Loader2,
  Plus,
  RotateCcw,
  Save,
  Trash2,
  X,
} from "lucide-react";
import { API_BASE, activeDirectory, apiFetch } from "../../lib/api";
import { cn } from "../../lib/utils";
import {
  addCustomPointer,
  createDefaultMannequinSpec,
  defaultSkinChainForBone,
  deleteManualPoseAt,
  MANNEQUIN_BONE_OPTIONS,
  removeAttachment,
  removeCustomPointer,
  screenDeltaToLocalDelta,
  toggleHideMannequinBody,
  upsertAttachment,
  upsertManualPoseDot,
} from "./rigMannequinUtils";
import {
  computeRigDuration,
  formatRigTimecode,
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

  // Add Pointer form state
  const [newPtrId, setNewPtrId] = useState("");
  const [newPtrBone, setNewPtrBone] = useState("Head");

  // Add Attachment form state
  const [attTarget, setAttTarget] = useState("Head");
  const [attImage, setAttImage] = useState("");
  const [attSize, setAttSize] = useState("0.55");
  const [attFlexSkin, setAttFlexSkin] = useState(false);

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

  const dotMap = new Map<string, ProjectedJointDot>();
  for (const d of projected?.dots ?? []) {
    dotMap.set(d.id, d);
  }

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

  const handleAddPointer = (e: React.FormEvent) => {
    e.preventDefault();
    if (!newPtrId.trim()) return;
    setSpec((prev) =>
      addCustomPointer(prev, primaryActor.id, {
        id: newPtrId,
        label: newPtrId.trim(),
        bone: newPtrBone,
      })
    );
    setNewPtrId("");
    setStatusMsg(`Pointer baru ditambahkan ke tulang ${newPtrBone}`);
  };

  const handleAddAttachment = (e: React.FormEvent) => {
    e.preventDefault();
    if (!attImage.trim()) return;
    const sz = Math.max(0.1, Math.min(3.0, Number(attSize) || 0.55));
    const skinChain = attFlexSkin ? defaultSkinChainForBone(attTarget) : undefined;
    setSpec((prev) =>
      upsertAttachment(prev, primaryActor.id, {
        id: `att_${attTarget}_${Date.now() % 1000}`,
        target: attTarget,
        image: attImage.trim(),
        size: [sz, sz],
        offset: [0, 0, 0.04],
        billboard: !skinChain,
        ...(skinChain ? { skin_bones: skinChain } : {}),
      })
    );
    setAttImage("");
    setStatusMsg(
      skinChain
        ? `Gambar lentur (LBS: ${skinChain.join(" → ")}) ditempel`
        : `Gambar ditempel ke "${attTarget}"`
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

  const targetChoices: Array<{ id: string; label: string }> = [
    ...MANNEQUIN_BONE_OPTIONS,
    ...(primaryActor.pointers ?? []).map((p) => ({
      id: p.id,
      label: `Pointer: ${p.label || p.id}`,
    })),
  ];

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
          {/* Left: Interactive Mannequin Viewport with draggable dots */}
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
                    onPointerDown={(e) => handleDotPointerDown(dot, e)}
                    onPointerUp={handleDotPointerUp}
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
                  {formatRigTimecode(timeSec, spec.fps)}
                </span>
                <input
                  type="range"
                  aria-label="Waktu Pose Mannequin"
                  min={0}
                  max={duration}
                  step={0.1}
                  value={timeSec}
                  onChange={(e) => setTimeSec(Number(e.target.value))}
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
                        onClick={() => setTimeSec(kf.t)}
                        className="cursor-pointer hover:text-[#cf6613]"
                      >
                        {kf.t.toFixed(2)}s
                      </button>
                      <button
                        type="button"
                        aria-label={`Hapus keyframe ${kf.t.toFixed(2)}s`}
                        onClick={() => setSpec((prev) => deleteManualPoseAt(prev, primaryActor.id, kf.t))}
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

          {/* Right: Pointer + LLM Image Attachment Manager */}
          <div className="lg:col-span-5 flex flex-col gap-3 p-3 overflow-y-auto bg-[var(--bg-panel)]">
            {/* Hide mannequin body toggle for pure LLM character artwork */}
            <label className="flex items-center justify-between gap-2 p-2.5 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-card)] cursor-pointer text-xs">
              <div>
                <div className="font-medium">Sembunyikan Badan Mannequin</div>
                <div className="text-[10px] text-[var(--text-secondary)]">
                  Aktifkan saat gambar karakter buatan LLM sudah ditempel ke tulang/pointer
                </div>
              </div>
              <input
                type="checkbox"
                aria-label="Sembunyikan Badan Mannequin"
                checked={Boolean(primaryActor.hide_mannequin_body)}
                onChange={(e) =>
                  setSpec((prev) =>
                    toggleHideMannequinBody(prev, primaryActor.id, e.target.checked)
                  )
                }
                className="accent-[#cf6613] w-4 h-4 cursor-pointer"
              />
            </label>

            {/* + Tambah Pointer */}
            <form
              onSubmit={handleAddPointer}
              className="flex flex-col gap-2 p-2.5 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-card)]"
            >
              <div className="text-xs font-semibold flex items-center gap-1.5">
                <Plus className="w-3.5 h-3.5 text-[#a855f7]" />
                <span>Tambah Pointer Kustom</span>
              </div>
              <div className="flex gap-1.5">
                <input
                  type="text"
                  aria-label="Nama Pointer Baru"
                  placeholder="mis. topi, mikrofon, logo_dada"
                  value={newPtrId}
                  onChange={(e) => setNewPtrId(e.target.value)}
                  className="flex-1 h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-xs"
                />
                <select
                  aria-label="Tulang Induk Pointer"
                  value={newPtrBone}
                  onChange={(e) => setNewPtrBone(e.target.value)}
                  className="h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-xs"
                >
                  {MANNEQUIN_BONE_OPTIONS.map((b) => (
                    <option key={b.id} value={b.id}>
                      {b.label}
                    </option>
                  ))}
                </select>
                <button
                  type="submit"
                  aria-label="Tambah Pointer"
                  className="h-7 px-2.5 rounded-[var(--radius-control)] bg-[#cf6613] text-white text-xs font-medium cursor-pointer shrink-0"
                >
                  + Pointer
                </button>
              </div>
              {(primaryActor.pointers ?? []).length > 0 && (
                <div className="flex flex-col gap-1 pt-1">
                  {(primaryActor.pointers ?? []).map((p) => (
                    <div
                      key={p.id}
                      className="flex items-center justify-between text-[11px] px-2 py-1 rounded-[var(--radius-control)] bg-[var(--bg-panel)] border border-[var(--border-color)]"
                    >
                      <span>
                        <strong className="text-[#a855f7]">{p.id}</strong> · {p.bone}
                      </span>
                      <button
                        type="button"
                        aria-label={`Hapus pointer ${p.id}`}
                        onClick={() =>
                          setSpec((prev) => removeCustomPointer(prev, primaryActor.id, p.id))
                        }
                        className="text-[var(--text-dim)] hover:text-red-400 cursor-pointer"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </form>

            {/* + Tempel Gambar Desain Karakter (LLM / User) */}
            <form
              onSubmit={handleAddAttachment}
              className="flex flex-col gap-2 p-2.5 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-card)]"
            >
              <div className="text-xs font-semibold flex items-center gap-1.5">
                <ImagePlus className="w-3.5 h-3.5 text-[#cf6613]" />
                <span>Tempel Gambar Karakter / Prop ke Tulang</span>
              </div>
              <div className="grid grid-cols-3 gap-1.5">
                <select
                  aria-label="Target Tulang atau Pointer"
                  value={attTarget}
                  onChange={(e) => setAttTarget(e.target.value)}
                  className="col-span-2 h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-xs"
                >
                  {targetChoices.map((c) => (
                    <option key={c.id} value={c.id}>
                      {c.label}
                    </option>
                  ))}
                </select>
                <input
                  type="number"
                  step="0.05"
                  min="0.1"
                  max="3.0"
                  aria-label="Ukuran Gambar Meter"
                  value={attSize}
                  onChange={(e) => setAttSize(e.target.value)}
                  title="Ukuran (meter)"
                  className="h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-xs font-mono"
                />
              </div>
              <div className="flex gap-1.5">
                <input
                  type="text"
                  aria-label="Path Gambar Relatif Workspace"
                  placeholder="img/karakter_kepala.png"
                  value={attImage}
                  onChange={(e) => setAttImage(e.target.value)}
                  className="flex-1 h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-xs font-mono"
                />
                <button
                  type="submit"
                  aria-label="Tempel Gambar"
                  className="h-7 px-2.5 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] hover:bg-[var(--bg-hover)] text-xs font-medium cursor-pointer shrink-0"
                >
                  Tempel
                </button>
              </div>
              {defaultSkinChainForBone(attTarget) && (
                <label className="flex items-center gap-2 text-[11px] text-[var(--text-secondary)] cursor-pointer">
                  <input
                    type="checkbox"
                    checked={attFlexSkin}
                    onChange={(e) => setAttFlexSkin(e.target.checked)}
                    className="w-3.5 h-3.5 accent-[#cf6613] cursor-pointer"
                  />
                  <span>
                    Lentur Ikut Sendi 2.5D LBS ({defaultSkinChainForBone(attTarget)?.join(" → ")})
                  </span>
                </label>
              )}
              {(primaryActor.attachments ?? []).length > 0 && (
                <div className="flex flex-col gap-1 pt-1">
                  {(primaryActor.attachments ?? []).map((att) => (
                    <div
                      key={att.id}
                      className="flex items-center justify-between text-[11px] px-2 py-1 rounded-[var(--radius-control)] bg-[var(--bg-panel)] border border-[var(--border-color)]"
                    >
                      <span className="truncate">
                        <strong>{att.target}</strong> ← <code className="font-mono">{att.image}</code>
                      </span>
                      <button
                        type="button"
                        aria-label={`Hapus tempelan ${att.id}`}
                        onClick={() =>
                          setSpec((prev) => removeAttachment(prev, primaryActor.id, att.id))
                        }
                        className="text-[var(--text-dim)] hover:text-red-400 cursor-pointer ml-1"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </form>

            {errorMsg && (
              <div
                role="alert"
                className="p-2 rounded-[var(--radius-control)] border border-red-500/40 bg-red-500/10 text-xs text-red-400"
              >
                {errorMsg}
              </div>
            )}
            {statusMsg && (
              <div
                data-testid="mannequin-status-msg"
                className="p-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[11px] text-[var(--text-secondary)]"
              >
                {statusMsg}
              </div>
            )}
          </div>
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
