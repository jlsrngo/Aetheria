import React, { useCallback, useEffect, useRef, useState } from "react";
import {
  Box,
  Download,
  Layers,
  Loader2,
  Pause,
  Play,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  Wind,
} from "lucide-react";
import {
  buildUnifiedScene,
  clampUnifiedTime,
  createClothPreviewSolver,
  DEFAULT_CHARACTER_ACTIONS,
  evaluateUnifiedScene,
  exportUnifiedSceneGlb,
  formatUnifiedTimecode,
  renderUnifiedSceneFrame,
  type UnifiedBuildResponse,
  type UnifiedEvaluateResponse,
  type UnifiedExportResponse,
  type UnifiedRenderBackend,
} from "../../lib/unifiedSceneClient";

export const UnifiedCharacterStudioPanel: React.FC = () => {
  const [scene, setScene] = useState<UnifiedBuildResponse | null>(null);
  const [evalState, setEvalState] = useState<UnifiedEvaluateResponse | null>(null);
  const [building, setBuilding] = useState(false);
  const [rendering, setRendering] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [isPlaying, setIsPlaying] = useState(false);
  const [timeSec, setTimeSec] = useState(0.8);
  const [orbitDeg, setOrbitDeg] = useState(20);
  const [backend, setBackend] = useState<UnifiedRenderBackend>("wgpu");
  const [clothEnabled, setClothEnabled] = useState(true);
  const [clothSimDisp, setClothSimDisp] = useState<number>(0);
  const [clothBackendLabel, setClothBackendLabel] = useState<string>("cpu-xpbd-fallback");
  const [previewSrc, setPreviewSrc] = useState<string | null>(null);
  const [renderMeta, setRenderMeta] = useState<string | null>(null);
  const [exportResult, setExportResult] = useState<UnifiedExportResponse | null>(null);
  const [selectedEntityId, setSelectedEntityId] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const clothSolverRef = useRef<ReturnType<typeof createClothPreviewSolver> | null>(null);
  const bodyCapsulesRef = useRef<UnifiedEvaluateResponse["bodyCapsules"]>(undefined);

  const handleBuild = useCallback(async () => {
    setBuilding(true);
    setErrorMsg(null);
    setExportResult(null);
    try {
      const built = await buildUnifiedScene({
        objectId: "hero_character",
        conditionTorso: true,
        bakeMaterials: true,
        sequence: DEFAULT_CHARACTER_ACTIONS,
      });
      setScene(built);
      setSelectedEntityId(built.entities[0]?.id ?? null);
      clothSolverRef.current?.adapter.dispose();
      clothSolverRef.current = null;
      if (built.clothBindings.length > 0) {
        const solver = createClothPreviewSolver(built.clothBindings[0]);
        clothSolverRef.current = solver;
        setClothBackendLabel(solver.adapter.backend);
        void solver.adapter.initWebGPU().then((ok) => {
          if (ok && clothSolverRef.current === solver) {
            setClothBackendLabel(solver.adapter.backend);
          }
        });
      }
      const ev = await evaluateUnifiedScene({
        sceneId: built.sceneId,
        timeS: 0.8,
        stepPhysics: true,
        stepCloth: true,
      });
      setEvalState(ev);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Gagal membangun Unified 3D Character");
    } finally {
      setBuilding(false);
    }
  }, []);

  useEffect(() => {
    void handleBuild();
    return () => {
      clothSolverRef.current?.adapter.dispose();
      clothSolverRef.current = null;
    };
  }, [handleBuild]);

  const duration = scene?.durationSec ?? DEFAULT_CHARACTER_ACTIONS.duration;

  // Timeline playback loop (`AT-11`)
  useEffect(() => {
    if (!isPlaying || !scene) return;
    let rafId = 0;
    let prev = performance.now();
    const tick = (now: number) => {
      const dt = Math.min((now - prev) / 1000, 0.1);
      prev = now;
      setTimeSec((t) => {
        const next = t + dt;
        return next >= duration ? 0 : next;
      });
      if (clothEnabled && clothSolverRef.current) {
        const st = clothSolverRef.current.stepPreview(
          dt,
          Math.sin(now * 0.003) * 0.25,
          bodyCapsulesRef.current
        );
        setClothSimDisp(st.maxDisplacement);
      }
      rafId = window.requestAnimationFrame(tick);
    };
    rafId = window.requestAnimationFrame(tick);
    return () => window.cancelAnimationFrame(rafId);
  }, [isPlaying, scene, duration, clothEnabled]);

  // Scrub / camera / backend viewport render sync
  useEffect(() => {
    if (!scene) return;
    const ctrl = new AbortController();
    const timer = window.setTimeout(async () => {
      setRendering(true);
      try {
        const safeT = clampUnifiedTime(timeSec, duration);
        const [ev, rendered] = await Promise.all([
          evaluateUnifiedScene({
            sceneId: scene.sceneId,
            timeS: safeT,
            stepPhysics: false,
            stepCloth: clothEnabled,
          }),
          renderUnifiedSceneFrame({
            sceneId: scene.sceneId,
            timeS: safeT,
            width: backend === "jolteon" ? 240 : 384,
            height: backend === "jolteon" ? 288 : 448,
            backend,
            spp: backend === "jolteon" ? 1 : undefined,
            cameraOrbitDeg: orbitDeg,
            signal: ctrl.signal,
          }),
        ]);
        setEvalState(ev);
        bodyCapsulesRef.current = ev.bodyCapsules;
        setPreviewSrc(`data:image/png;base64,${rendered.pngBase64}`);
        setRenderMeta(`${rendered.backend} · ${rendered.width}×${rendered.height} · ${rendered.renderMs}ms`);
        setErrorMsg(null);
      } catch (err) {
        if (err instanceof DOMException && err.name === "AbortError") return;
        setErrorMsg(err instanceof Error ? err.message : "Render Unified 3D gagal");
      } finally {
        setRendering(false);
      }
    }, isPlaying ? 180 : 90);
    return () => {
      window.clearTimeout(timer);
      ctrl.abort();
    };
  }, [scene, timeSec, duration, backend, orbitDeg, clothEnabled, isPlaying]);

  const handleExportGlb = async () => {
    if (!scene || exporting) return;
    setExporting(true);
    setErrorMsg(null);
    try {
      const res = await exportUnifiedSceneGlb({
        sceneId: scene.sceneId,
        format: "glb",
        timeS: timeSec,
        outputPath: `exports/${scene.objectId}-${Date.now()}.glb`,
      });
      setExportResult(res);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Export GLB gagal");
    } finally {
      setExporting(false);
    }
  };

  const selectedEntity = scene?.entities.find((e) => e.id === selectedEntityId) ?? null;

  return (
    <div
      data-testid="unified-character-studio-panel"
      className="flex-1 min-h-0 flex flex-col gap-2.5 overflow-y-auto"
    >
      {/* Top Toolbar */}
      <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)]">
        <div className="flex items-center gap-2 min-w-0">
          <Box className="w-3.5 h-3.5 text-[#cf6613] shrink-0" />
          <span className="text-xs font-semibold">Unified 3D Character</span>
          {scene && (
            <span className="px-2 py-0.5 rounded-[var(--radius-pill)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[10px] font-mono text-[var(--text-secondary)]">
              {scene.entities.length} parts · {scene.rigHygiene.boneCount} bones · {scene.bakedMaterialCount} PBR
            </span>
          )}
        </div>

        <div className="flex items-center gap-1.5 flex-wrap">
          <select
            aria-label="Backend Render 3D"
            value={backend}
            onChange={(e) => setBackend(e.target.value as UnifiedRenderBackend)}
            className="h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[11px] text-[var(--text-primary)]"
          >
            <option value="wgpu">wgpu GPU</option>
            <option value="jolteon">Jolteon CPU</option>
          </select>

          <button
            type="button"
            onClick={() => setClothEnabled((v) => !v)}
            className={`h-7 px-2.5 rounded-[var(--radius-control)] border text-[11px] inline-flex items-center gap-1 cursor-pointer ${
              clothEnabled
                ? "border-[#cf6613]/60 bg-[#cf6613]/15 text-[var(--text-primary)]"
                : "border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-secondary)]"
            }`}
            title={`Cloth adapter: ${clothBackendLabel}`}
          >
            <Wind className="w-3 h-3" />
            <span>Cloth</span>
          </button>

          <button
            type="button"
            onClick={() => void handleBuild()}
            disabled={building}
            className="h-7 px-2.5 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[11px] text-[var(--text-primary)] inline-flex items-center gap-1 cursor-pointer disabled:opacity-50"
          >
            <RefreshCw className={`w-3 h-3 ${building ? "animate-spin" : ""}`} />
            <span>Rebuild</span>
          </button>

          <button
            type="button"
            onClick={() => void handleExportGlb()}
            disabled={!scene || exporting}
            className="h-7 px-3 rounded-[var(--radius-control)] bg-[#cf6613] text-white text-[11px] font-medium inline-flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
          >
            {exporting ? <Loader2 className="w-3 h-3 animate-spin" /> : <Download className="w-3 h-3" />}
            <span>Export GLB</span>
          </button>
        </div>
      </div>

      {/* Main Split: Viewport + Inspector */}
      <div className="flex-1 min-h-[260px] grid grid-cols-1 lg:grid-cols-[1fr_260px] gap-2.5">
        {/* Viewport */}
        <div className="flex flex-col items-center justify-center rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)] relative overflow-hidden p-2 min-h-[260px]">
          {building && !previewSrc ? (
            <div className="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
              <Loader2 className="w-4 h-4 animate-spin" />
              <span>Membangun Forma + Hullyeah + BoneDry + Material Core...</span>
            </div>
          ) : previewSrc ? (
            <img
              src={previewSrc}
              alt="Unified 3D Character Viewport"
              className="max-w-full max-h-full object-contain rounded-[var(--radius-control)]"
            />
          ) : (
            <div className="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
              <Sparkles className="w-4 h-4" />
              <span>Klik Rebuild untuk memulai Unified 3D Character</span>
            </div>
          )}

          {renderMeta && (
            <span className="absolute bottom-2 left-2 px-2 py-0.5 rounded-[var(--radius-pill)] bg-[var(--bg-card)]/90 border border-[var(--border-color)] text-[10px] font-mono text-[var(--text-secondary)]">
              {renderMeta}
            </span>
          )}
          {rendering && (
            <span className="absolute top-2 right-2 px-2 py-0.5 rounded-[var(--radius-pill)] bg-[var(--bg-card)] border border-[var(--border-color)] text-[10px] text-[var(--text-secondary)] inline-flex items-center gap-1">
              <RefreshCw className="w-3 h-3 animate-spin" />
              Render
            </span>
          )}
        </div>

        {/* Inspector Sidebar */}
        <div className="flex flex-col gap-2 p-2.5 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-[11px] overflow-y-auto max-h-[420px]">
          <div className="flex items-center justify-between">
            <span className="font-semibold inline-flex items-center gap-1">
              <Layers className="w-3.5 h-3.5 text-[#cf6613]" />
              Entities &amp; Provenance
            </span>
            {scene?.rigHygiene.passed && (
              <span className="inline-flex items-center gap-0.5 text-[10px] text-emerald-400">
                <ShieldCheck className="w-3 h-3" />
                BoneDry OK
              </span>
            )}
          </div>

          <div className="flex items-center justify-between gap-2 text-[10px] text-[var(--text-secondary)] font-mono">
            <span>Orbit {orbitDeg}°</span>
            <input
              type="range"
              aria-label="Orbit Kamera 3D"
              min={-180}
              max={180}
              step={5}
              value={orbitDeg}
              onChange={(e) => setOrbitDeg(Number(e.target.value))}
              className="w-28 accent-[#cf6613]"
            />
          </div>

          {evalState && (
            <div className="p-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] space-y-0.5 font-mono text-[10px]">
              <div>Jolt Ground: {evalState.groundState} (y={evalState.footY.toFixed(2)})</div>
              <div>
                Cloth ({clothBackendLabel}): {Math.max(evalState.clothMaxDisplacement, clothSimDisp).toFixed(3)}m
              </div>
              <div>Active Bones: {evalState.motionAppliedBones.length}</div>
            </div>
          )}

          <div className="flex flex-wrap gap-1">
            {scene?.entities.map((ent) => (
              <button
                key={ent.id}
                type="button"
                onClick={() => setSelectedEntityId(ent.id)}
                className={`px-1.5 py-0.5 rounded border text-[10px] font-mono cursor-pointer ${
                  selectedEntityId === ent.id
                    ? "border-[#cf6613] bg-[#cf6613]/15 text-[var(--text-primary)]"
                    : "border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-secondary)]"
                }`}
              >
                {ent.id}
              </button>
            ))}
          </div>

          {selectedEntity && (
            <div className="p-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[10px] font-mono space-y-0.5">
              <div className="font-semibold text-[var(--text-primary)]">{selectedEntity.id}</div>
              <div>type: {selectedEntity.partType} · rev: {selectedEntity.meshRevision}</div>
              <div>rig: {selectedEntity.rigGroup ?? "none"} · PBR: {selectedEntity.hasBakedMaterial ? "baked" : "raw"}</div>
              {selectedEntity.conditioningProvenance && (
                <div className="text-emerald-400">
                  Hullyeah ({selectedEntity.conditioningProvenance.operation}): {selectedEntity.conditioningProvenance.outputVerts}v / {selectedEntity.conditioningProvenance.outputFaces}f · UV {selectedEntity.conditioningProvenance.preservedUvs ? "OK" : "rebuilt"}
                </div>
              )}
            </div>
          )}
        </div>
      </div>

      {/* Play / Pause / Scrub Timeline + Action Badges */}
      <div className="flex flex-col gap-1.5 px-3 py-2 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)]">
        <div className="flex items-center gap-2.5">
          <button
            type="button"
            aria-label={isPlaying ? "Pause Timeline 3D" : "Play Timeline 3D"}
            onClick={() => setIsPlaying((p) => !p)}
            disabled={!scene}
            className="w-7 h-7 rounded-[var(--radius-control)] bg-[#cf6613] text-white inline-flex items-center justify-center cursor-pointer disabled:opacity-50"
          >
            {isPlaying ? <Pause className="w-3.5 h-3.5" /> : <Play className="w-3.5 h-3.5" />}
          </button>
          <span className="font-mono text-[11px] tabular-nums w-16">
            {formatUnifiedTimecode(timeSec, 30)}
          </span>
          <input
            type="range"
            aria-label="Scrub Unified Character Timeline"
            min={0}
            max={duration}
            step={0.05}
            value={timeSec}
            onChange={(e) => {
              setIsPlaying(false);
              setTimeSec(Number(e.target.value));
            }}
            className="flex-1 accent-[#cf6613] cursor-pointer"
          />
          <span className="font-mono text-[11px] text-[var(--text-secondary)] tabular-nums">
            {duration.toFixed(1)}s
          </span>
        </div>

        <div className="flex flex-wrap gap-1">
          {DEFAULT_CHARACTER_ACTIONS.sequence.map((step, idx) => {
            const active = timeSec >= step.start && timeSec <= step.end;
            return (
              <button
                key={`${step.action}-${idx}`}
                type="button"
                onClick={() => {
                  setIsPlaying(false);
                  setTimeSec(step.start + 0.05);
                }}
                className={`px-2 py-0.5 rounded-[var(--radius-pill)] border text-[10px] font-mono cursor-pointer ${
                  active
                    ? "border-[#cf6613] bg-[#cf6613]/20 text-[var(--text-primary)]"
                    : "border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-secondary)]"
                }`}
              >
                {step.action} ({step.start.toFixed(1)}–{step.end.toFixed(1)}s)
              </button>
            );
          })}
        </div>
      </div>

      {errorMsg && (
        <div role="alert" className="p-2 rounded-[var(--radius-card)] border border-red-500/40 bg-red-500/10 text-xs text-red-400">
          {errorMsg}
        </div>
      )}

      {exportResult && (
        <div className="p-2 rounded-[var(--radius-card)] border border-emerald-500/40 bg-emerald-500/10 text-xs font-mono">
          GLB Validated ({exportResult.meshCount} meshes, {exportResult.byteLength} bytes)
          {exportResult.savedPath ? ` -> ${exportResult.savedPath}` : ""}
        </div>
      )}
    </div>
  );
};
