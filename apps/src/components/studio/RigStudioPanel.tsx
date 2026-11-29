import React, { useEffect, useRef, useState } from "react";
import { Box, Film, Layers, Loader2, RefreshCw, Sparkles } from "lucide-react";
import { API_BASE, activeDirectory, apiFetch } from "../../lib/api";
import { cn } from "../../lib/utils";
import { RigAnimeAssetBar } from "./RigAnimeAssetBar";
import {
  applyQuickRigOverrides,
  clampRigTime,
  computeRigDuration,
  formatRigTimecode,
  resolveRigCanvasDimensions,
  type RigAspectPreset,
  type RigFilmSpec,
  type RigPresetsPayload,
  type RigRenderResult,
} from "./rigStudioUtils";

export const RigStudioPanel: React.FC = () => {
  const [presets, setPresets] = useState<RigPresetsPayload | null>(null);
  const [loadingPresets, setLoadingPresets] = useState(true);
  const [characterId, setCharacterId] = useState("aria");
  const [stageId, setStageId] = useState("taman_ghibli_sore");
  const [expression, setExpression] = useState("senang");
  const [mode, setMode] = useState<"3d-stickman" | "2.5d-ghibli">("3d-stickman");
  const [aspect, setAspect] = useState<RigAspectPreset>("9:16");
  const [animeOnTwos, setAnimeOnTwos] = useState(false);
  const [showAssetBar, setShowAssetBar] = useState(false);
  const [modelPath, setModelPath] = useState("");
  const [modelAnimation, setModelAnimation] = useState("");
  const [spriteClipDir, setSpriteClipDir] = useState("");
  const [timeSec, setTimeSec] = useState(0.75);
  const [previewUrl, setPreviewUrl] = useState<string | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [rendering, setRendering] = useState(false);
  const [renderResult, setRenderResult] = useState<RigRenderResult | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const prevBlobUrlRef = useRef<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const res = await apiFetch(`${API_BASE}/studio/rig/presets`);
        if (!res.ok) {
          throw new Error(`HTTP ${res.status}`);
        }
        const body = (await res.json()) as { data?: RigPresetsPayload };
        if (!cancelled && body.data) {
          setPresets(body.data);
          setErrorMsg(null);
        }
      } catch (err) {
        if (!cancelled) {
          setErrorMsg(
            err instanceof Error ? `Gagal memuat preset Rig: ${err.message}` : "Gagal memuat preset Rig"
          );
        }
      } finally {
        if (!cancelled) setLoadingPresets(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  const activeSpec: RigFilmSpec | null = presets
    ? applyQuickRigOverrides(presets.demoSpec, {
        characterPreset: characterId,
        stagePreset: stageId,
        expression,
        mode,
        aspect,
        animeOnTwos,
        modelPath,
        modelAnimation,
        spriteClipDir,
      })
    : null;

  const duration = activeSpec ? computeRigDuration(activeSpec) : 12;
  const dims = resolveRigCanvasDimensions(aspect);

  useEffect(() => {
    if (!activeSpec) return;
    const ctrl = new AbortController();
    const timer = window.setTimeout(async () => {
      setPreviewLoading(true);
      try {
        const res = await apiFetch(`${API_BASE}/studio/rig/preview`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          signal: ctrl.signal,
          body: JSON.stringify({
            workspaceDir: activeDirectory(),
            spec: activeSpec,
            t: clampRigTime(timeSec, duration),
            w: dims.previewWidth,
            h: dims.previewHeight,
          }),
        });
        if (!res.ok) {
          const text = await res.text();
          throw new Error(text || `HTTP ${res.status}`);
        }
        const blob = await res.blob();
        const url = URL.createObjectURL(blob);
        if (prevBlobUrlRef.current) {
          URL.revokeObjectURL(prevBlobUrlRef.current);
        }
        prevBlobUrlRef.current = url;
        setPreviewUrl(url);
        setErrorMsg(null);
      } catch (err) {
        if (err instanceof DOMException && err.name === "AbortError") return;
        setErrorMsg(
          err instanceof Error ? `Preview GPU gagal: ${err.message}` : "Preview GPU gagal"
        );
      } finally {
        setPreviewLoading(false);
      }
    }, 90);

    return () => {
      window.clearTimeout(timer);
      ctrl.abort();
    };
  }, [
    presets,
    characterId,
    stageId,
    expression,
    mode,
    aspect,
    animeOnTwos,
    modelPath,
    modelAnimation,
    spriteClipDir,
    timeSec,
    duration,
    dims.previewWidth,
    dims.previewHeight,
  ]);

  useEffect(() => {
    return () => {
      if (prevBlobUrlRef.current) {
        URL.revokeObjectURL(prevBlobUrlRef.current);
      }
    };
  }, []);

  const handleRenderMp4 = async () => {
    if (!activeSpec || rendering) return;
    setRendering(true);
    setRenderResult(null);
    setErrorMsg(null);
    try {
      const res = await apiFetch(`${API_BASE}/studio/rig/render`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          workspaceDir: activeDirectory(),
          spec: activeSpec,
          outputName: `rig-${characterId}-${Date.now()}.mp4`,
        }),
      });
      const json = (await res.json()) as { data?: RigRenderResult; error?: string };
      if (!res.ok || !json.data) {
        throw new Error(json.error || `HTTP ${res.status}`);
      }
      setRenderResult(json.data);
    } catch (err) {
      setErrorMsg(err instanceof Error ? `Render MP4 gagal: ${err.message}` : "Render MP4 gagal");
    } finally {
      setRendering(false);
    }
  };

  return (
    <div
      data-testid="rig-studio-panel"
      className="flex-1 min-h-0 flex flex-col gap-3 p-3 bg-[var(--bg-editor)] text-[var(--text-primary)] overflow-y-auto"
    >
      {/* Top control bar */}
      <div className="flex flex-wrap items-center gap-2 p-2.5 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)]">
        <span className="inline-flex items-center gap-1.5 text-xs font-semibold mr-1">
          <Box className="w-3.5 h-3.5 text-[#cf6613]" />
          <span>Aetheria Rig 3D / 2.5D</span>
        </span>

        <label className="flex items-center gap-1.5 text-[11px] text-[var(--text-secondary)]">
          <span>Karakter</span>
          <select
            aria-label="Pilih Karakter 3D Rig"
            value={characterId}
            onChange={(e) => setCharacterId(e.target.value)}
            className="h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-primary)] text-[11px]"
          >
            {(presets?.characters ?? []).map((c) => (
              <option key={c.id} value={c.id}>
                {c.label}
              </option>
            ))}
          </select>
        </label>

        <label className="flex items-center gap-1.5 text-[11px] text-[var(--text-secondary)]">
          <span>Panggung</span>
          <select
            aria-label="Pilih Panggung 3D"
            value={stageId}
            onChange={(e) => setStageId(e.target.value)}
            className="h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-primary)] text-[11px]"
          >
            {(presets?.stages ?? []).map((s) => (
              <option key={s.id} value={s.id}>
                {s.label}
              </option>
            ))}
          </select>
        </label>

        <label className="flex items-center gap-1.5 text-[11px] text-[var(--text-secondary)]">
          <span>Ekspresi</span>
          <select
            aria-label="Pilih Ekspresi Wajah"
            value={expression}
            onChange={(e) => setExpression(e.target.value)}
            className="h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-primary)] text-[11px]"
          >
            {(presets?.expressions ?? ["senang", "tenang", "semangat", "mikir"]).map((ex) => (
              <option key={ex} value={ex}>
                {ex}
              </option>
            ))}
          </select>
        </label>

        <div className="flex flex-wrap items-center gap-1 ml-auto">
          {(["9:16", "16:9"] as const).map((ar) => (
            <button
              key={ar}
              type="button"
              aria-label={`Rasio ${ar}`}
              aria-pressed={aspect === ar}
              onClick={() => setAspect(ar)}
              className={cn(
                "h-7 px-2 rounded-[var(--radius-pill)] border text-[11px] font-medium cursor-pointer transition-colors",
                aspect === ar
                  ? "bg-[#cf6613] text-white border-[#e07b27]"
                  : "bg-[var(--bg-card)] text-[var(--text-secondary)] border-[var(--border-color)] hover:text-[var(--text-primary)]"
              )}
            >
              {ar === "9:16" ? "9:16 TikTok" : "16:9"}
            </button>
          ))}

          <button
            type="button"
            aria-label="Toggle Anime On-2s 12fps"
            aria-pressed={animeOnTwos}
            onClick={() => setAnimeOnTwos((v) => !v)}
            className={cn(
              "h-7 px-2 rounded-[var(--radius-pill)] border text-[11px] font-medium cursor-pointer transition-colors",
              animeOnTwos
                ? "bg-[#cf6613] text-white border-[#e07b27]"
                : "bg-[var(--bg-card)] text-[var(--text-secondary)] border-[var(--border-color)] hover:text-[var(--text-primary)]"
            )}
          >
            On-2s
          </button>

          <button
            type="button"
            aria-label="Toggle Aset Anime VRM dan SpriteClip"
            aria-expanded={showAssetBar}
            onClick={() => setShowAssetBar((v) => !v)}
            className={cn(
              "h-7 px-2.5 rounded-[var(--radius-pill)] border text-[11px] font-medium inline-flex items-center gap-1 cursor-pointer transition-colors",
              showAssetBar || modelPath || spriteClipDir
                ? "bg-[var(--bg-hover)] text-[var(--text-primary)] border-[#cf6613]"
                : "bg-[var(--bg-card)] text-[var(--text-secondary)] border-[var(--border-color)] hover:text-[var(--text-primary)]"
            )}
          >
            <Layers className="w-3 h-3 text-[#cf6613]" />
            <span>Aset Anime</span>
          </button>

          {(["3d-stickman", "2.5d-ghibli"] as const).map((m) => (
            <button
              key={m}
              type="button"
              onClick={() => setMode(m)}
              className={cn(
                "h-7 px-2.5 rounded-[var(--radius-pill)] border text-[11px] font-medium cursor-pointer transition-colors",
                mode === m
                  ? "bg-[#cf6613] text-white border-[#e07b27]"
                  : "bg-[var(--bg-card)] text-[var(--text-secondary)] border-[var(--border-color)] hover:text-[var(--text-primary)]"
              )}
            >
              {m === "3d-stickman" ? "3D" : "2.5D"}
            </button>
          ))}

          <button
            type="button"
            onClick={() => void handleRenderMp4()}
            disabled={!activeSpec || rendering}
            aria-label="Render 3D Rig MP4"
            className="h-7 px-3 rounded-[var(--radius-control)] bg-[#cf6613] text-white text-[11px] font-medium inline-flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
          >
            {rendering ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Film className="w-3.5 h-3.5" />}
            <span>{rendering ? "Rendering..." : "Render MP4"}</span>
          </button>
        </div>
      </div>

      {showAssetBar && (
        <RigAnimeAssetBar
          modelPath={modelPath}
          modelAnimation={modelAnimation}
          spriteClipDir={spriteClipDir}
          onApplyModel={(mp, anim) => {
            setModelPath(mp);
            setModelAnimation(anim);
            if (mp) setSpriteClipDir("");
          }}
          onApplySpriteClip={(dir) => {
            setSpriteClipDir(dir);
            if (dir) {
              setModelPath("");
              setModelAnimation("");
            }
          }}
          onResetAssets={() => {
            setModelPath("");
            setModelAnimation("");
            setSpriteClipDir("");
          }}
        />
      )}

      {/* Viewport */}
      <div className="flex-1 min-h-[240px] flex items-center justify-center rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)] relative overflow-hidden p-2">
        {loadingPresets ? (
          <div className="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
            <Loader2 className="w-4 h-4 animate-spin" />
            <span>Menyiapkan GPU Aetheria Rig...</span>
          </div>
        ) : previewUrl ? (
          <img
            src={previewUrl}
            alt="Aetheria Rig 3D Preview"
            className="max-w-full max-h-full object-contain rounded-[var(--radius-control)] shadow-sm"
          />
        ) : (
          <div className="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
            <Sparkles className="w-4 h-4" />
            <span>Belum ada frame preview</span>
          </div>
        )}
        {previewLoading && (
          <span className="absolute top-2.5 right-2.5 px-2 py-0.5 rounded-[var(--radius-pill)] bg-[var(--bg-card)] border border-[var(--border-color)] text-[10px] text-[var(--text-secondary)] inline-flex items-center gap-1">
            <RefreshCw className="w-3 h-3 animate-spin" />
            GPU
          </span>
        )}
      </div>

      {/* Scrubbing timeline bar */}
      <div className="flex items-center gap-3 p-2.5 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)]">
        <span className="font-mono text-[11px] text-[var(--text-primary)] tabular-nums w-16">
          {formatRigTimecode(timeSec, activeSpec?.fps ?? 24)}
        </span>
        <input
          type="range"
          aria-label="Scrub Timeline 3D Rig"
          min={0}
          max={duration}
          step={0.05}
          value={timeSec}
          onChange={(e) => setTimeSec(Number(e.target.value))}
          className="flex-1 accent-[#cf6613] cursor-pointer"
        />
        <span className="font-mono text-[11px] text-[var(--text-secondary)] tabular-nums">
          {duration.toFixed(1)}s
        </span>
      </div>

      {errorMsg && (
        <div
          role="alert"
          className="p-2.5 rounded-[var(--radius-card)] border border-red-500/40 bg-red-500/10 text-xs text-red-400"
        >
          {errorMsg}
        </div>
      )}

      {renderResult && (
        <div className="p-2.5 rounded-[var(--radius-card)] border border-emerald-500/40 bg-emerald-500/10 text-xs text-emerald-300 flex flex-wrap items-center justify-between gap-2">
          <span>
            Selesai: <code className="font-mono">{renderResult.outputPath}</code> ({renderResult.width}×{renderResult.height} · {renderResult.totalFrames} frame)
          </span>
          <span className="font-mono text-[11px]">
            {(renderResult.renderMs / 1000).toFixed(2)}s ({renderResult.msPerFrame.toFixed(1)} ms/frame · {renderResult.adapter})
          </span>
        </div>
      )}
    </div>
  );
};
