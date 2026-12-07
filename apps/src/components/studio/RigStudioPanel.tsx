import React, { useCallback, useEffect, useRef, useState } from "react";
import { StudioMarkupOverlay } from "./preview/StudioMarkupOverlay";
import { UnifiedCharacterStudioPanel } from "./UnifiedCharacterStudioPanel";
import { Box, Film, Loader2, RefreshCw, Sparkles } from "lucide-react";
import { API_BASE, activeDirectory, apiFetch } from "../../lib/api";
import {
  clampRigTime,
  computeRigDuration,
  formatRigTimecode,
  type RigFilmSpec,
  type RigRenderResult,
} from "./rigStudioUtils";

function computePreviewSize(spec: RigFilmSpec): { w: number; h: number } {
  const sw = Math.max(64, spec.width || 1080);
  const sh = Math.max(64, spec.height || 1920);
  if (sh > sw) {
    const h = 640;
    const w = Math.max(160, Math.round((sw / sh) * h / 2) * 2);
    return { w, h };
  }
  const w = 640;
  const h = Math.max(160, Math.round((sh / sw) * w / 2) * 2);
  return { w, h };
}

export const RigStudioPanel: React.FC<{ markupMode?: boolean; onCloseMarkup?: () => void }> = ({
  markupMode = false,
  onCloseMarkup = () => {},
}) => {
  const [studioMode, setStudioMode] = useState<"rig_film" | "unified_character">("rig_film");
  const [spec, setSpec] = useState<RigFilmSpec | null>(null);
  const [specSource, setSpecSource] = useState<string>("rig-film.json");
  const [loadingSpec, setLoadingSpec] = useState(true);
  const [timeSec, setTimeSec] = useState(0.75);
  const [previewUrl, setPreviewUrl] = useState<string | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [rendering, setRendering] = useState(false);
  const [renderResult, setRenderResult] = useState<RigRenderResult | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const prevBlobUrlRef = useRef<string | null>(null);
  const previewViewportRef = useRef<HTMLDivElement>(null);
  const previewImageRef = useRef<HTMLImageElement>(null);
  const [previewBounds, setPreviewBounds] = useState({ x: 0, y: 0, w: 0, h: 0 });

  const updatePreviewBounds = useCallback(() => {
    const viewport = previewViewportRef.current?.getBoundingClientRect();
    const image = previewImageRef.current?.getBoundingClientRect();
    if (viewport && image) {
      setPreviewBounds({ x: image.left - viewport.left, y: image.top - viewport.top, w: image.width, h: image.height });
    }
  }, []);

  const loadWorkspaceSpec = useCallback(async () => {
    setLoadingSpec(true);
    try {
      const ws = activeDirectory();
      const q = ws ? `?workspaceDir=${encodeURIComponent(ws)}` : "";
      const res = await apiFetch(`${API_BASE}/studio/rig/spec${q}`);
      const body = (await res.json()) as {
        data?: { exists: boolean; path: string; spec: RigFilmSpec };
        error?: string;
      };
      if (!res.ok || !body.data?.spec) {
        throw new Error(body.error || `HTTP ${res.status}`);
      }
      const loaded = body.data.spec;
      // Default to TikTok-first 9:16 portrait when workspace has no rig-film.json yet
      const effectiveSpec: RigFilmSpec = body.data.exists
        ? loaded
        : { ...loaded, width: 1080, height: 1920 };
      setSpec(effectiveSpec);
      setSpecSource(body.data.exists ? body.data.path : "Default · Siap diatur LLM");
      setErrorMsg(null);
    } catch (err) {
      setErrorMsg(
        err instanceof Error ? `Gagal memuat rig-film.json: ${err.message}` : "Gagal memuat rig-film.json"
      );
    } finally {
      setLoadingSpec(false);
    }
  }, []);

  useEffect(() => {
    void loadWorkspaceSpec();
  }, [loadWorkspaceSpec]);

  // Auto-reload preview immediately when the LLM writes/edits rig-film.json or rig assets in workspace
  useEffect(() => {
    const onFileEdited = (event: Event) => {
      const detail = (event as CustomEvent<{ path?: string; file?: string }>).detail;
      const p = String(detail?.path || detail?.file || "").toLowerCase();
      if (!p || p.includes("rig-film.json") || p.endsWith(".vrm") || p.endsWith(".glb") || p.endsWith(".bvh") || p.includes("sprite-clip.json")) {
        void loadWorkspaceSpec();
      }
    };
    window.addEventListener("aetheria:sse-file-edited", onFileEdited);
    window.addEventListener("aetheria:file.edited", onFileEdited);
    return () => {
      window.removeEventListener("aetheria:sse-file-edited", onFileEdited);
      window.removeEventListener("aetheria:file.edited", onFileEdited);
    };
  }, [loadWorkspaceSpec]);

  const duration = spec ? computeRigDuration(spec) : 12;

  useEffect(() => {
    const viewport = previewViewportRef.current;
    if (!viewport) return;
    const observer = new ResizeObserver(updatePreviewBounds);
    observer.observe(viewport);
    if (previewImageRef.current) observer.observe(previewImageRef.current);
    updatePreviewBounds();
    return () => observer.disconnect();
  }, [updatePreviewBounds, previewUrl]);

  useEffect(() => {
    if (!spec) return;
    const ctrl = new AbortController();
    const { w, h } = computePreviewSize(spec);
    const timer = window.setTimeout(async () => {
      setPreviewLoading(true);
      try {
        const res = await apiFetch(`${API_BASE}/studio/rig/preview`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          signal: ctrl.signal,
          body: JSON.stringify({
            workspaceDir: activeDirectory(),
            spec,
            t: clampRigTime(timeSec, duration),
            w,
            h,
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
  }, [spec, timeSec, duration]);

  useEffect(() => {
    return () => {
      if (prevBlobUrlRef.current) {
        URL.revokeObjectURL(prevBlobUrlRef.current);
      }
    };
  }, []);

  const handleRenderMp4 = async () => {
    if (!spec || rendering) return;
    setRendering(true);
    setRenderResult(null);
    setErrorMsg(null);
    try {
      const res = await apiFetch(`${API_BASE}/studio/rig/render`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          workspaceDir: activeDirectory(),
          spec,
          outputName: `rig-${Date.now()}.mp4`,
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

  const ratioLabel = spec
    ? spec.height > spec.width
      ? `9:16 · ${spec.width}×${spec.height}`
      : `${spec.width}×${spec.height}`
    : "9:16";

  return (
    <div
      data-testid="rig-studio-panel"
      className="flex-1 min-h-0 flex flex-col gap-2.5 p-3 bg-[var(--bg-editor)] text-[var(--text-primary)] overflow-y-auto"
    >
      {/* Minimal LLM-first header bar */}
      <div className="flex items-center justify-between gap-2 px-3 py-2 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)]">
        <div className="flex items-center gap-2 min-w-0">
          <Box className="w-3.5 h-3.5 text-[#cf6613] shrink-0" />
          <span className="text-xs font-semibold truncate">Aetheria Rig</span>
          <span
            data-testid="rig-spec-badge"
            className="px-2 py-0.5 rounded-[var(--radius-pill)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[10px] font-mono text-[var(--text-secondary)] truncate"
          >
            {specSource} · {ratioLabel}
            {spec?.anime_stepped_fps ? ` · ${spec.anime_stepped_fps}fps` : ""}
          </span>
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          <div className="inline-flex rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] p-0.5 text-[10px]">
            <button
              type="button"
              onClick={() => setStudioMode("rig_film")}
              className={`px-2 py-0.5 rounded-[var(--radius-control)] cursor-pointer ${
                studioMode === "rig_film"
                  ? "bg-[#cf6613] text-white font-medium"
                  : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              }`}
            >
              Rig Film
            </button>
            <button
              type="button"
              onClick={() => setStudioMode("unified_character")}
              className={`px-2 py-0.5 rounded-[var(--radius-control)] cursor-pointer ${
                studioMode === "unified_character"
                  ? "bg-[#cf6613] text-white font-medium"
                  : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              }`}
            >
              Unified 3D
            </button>
          </div>

          <button
            type="button"
            onClick={() => void loadWorkspaceSpec()}
            disabled={loadingSpec}
            aria-label="Muat Ulang Spec Rig"
            title="Muat ulang rig-film.json dari workspace"
            className="w-7 h-7 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] inline-flex items-center justify-center cursor-pointer disabled:opacity-50"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${loadingSpec ? "animate-spin" : ""}`} />
          </button>

          <button
            type="button"
            onClick={() => void handleRenderMp4()}
            disabled={!spec || rendering}
            aria-label="Render 3D Rig MP4"
            className="h-7 px-3 rounded-[var(--radius-control)] bg-[#cf6613] text-white text-[11px] font-medium inline-flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
          >
            {rendering ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Film className="w-3.5 h-3.5" />}
            <span>{rendering ? "Rendering..." : "Render MP4"}</span>
          </button>
        </div>
      </div>

      {studioMode === "unified_character" ? (
        <UnifiedCharacterStudioPanel />
      ) : (
      <>
      {/* Clean full-focus GPU Viewport */}
      <div ref={previewViewportRef} className="flex-1 min-h-[260px] flex items-center justify-center rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)] relative overflow-hidden p-2">
        {loadingSpec && !previewUrl ? (
          <div className="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
            <Loader2 className="w-4 h-4 animate-spin" />
            <span>Menyiapkan GPU Aetheria Rig...</span>
          </div>
        ) : previewUrl ? (
          <img
            ref={previewImageRef}
            src={previewUrl}
            alt="Aetheria Rig 3D Preview"
            onLoad={updatePreviewBounds}
            className="max-w-full max-h-full object-contain rounded-[var(--radius-control)] shadow-sm"
          />
        ) : (
          <div className="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
            <Sparkles className="w-4 h-4" />
            <span>Minta Agent LLM membuat atau mengubah adegan di rig-film.json</span>
          </div>
        )}
        {previewLoading && (
          <span className="absolute top-2.5 right-2.5 px-2 py-0.5 rounded-[var(--radius-pill)] bg-[var(--bg-card)] border border-[var(--border-color)] text-[10px] text-[var(--text-secondary)] inline-flex items-center gap-1">
            <RefreshCw className="w-3 h-3 animate-spin" />
            GPU
          </span>
        )}
        {previewUrl && spec && previewBounds.w > 0 && previewBounds.h > 0 && (
          <StudioMarkupOverlay
            visible={markupMode}
            originX={previewBounds.x}
            originY={previewBounds.y}
            renderedW={previewBounds.w}
            renderedH={previewBounds.h}
            stageWidth={spec.width}
            stageHeight={spec.height}
            currentFrame={Math.round(timeSec * (spec.fps || 24))}
            fps={spec.fps || 24}
            onCaptureFrame={async () => previewUrl}
            onClose={onCloseMarkup}
          />
        )}
      </div>

      {/* Compact scrub bar */}
      <div className="flex items-center gap-3 px-3 py-2 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)]">
        <span className="font-mono text-[11px] text-[var(--text-primary)] tabular-nums w-16">
          {formatRigTimecode(timeSec, spec?.fps ?? 24)}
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
        <div className="p-2.5 rounded-[var(--radius-card)] border border-[var(--status-done-border)]/50 bg-[var(--status-done-bg)]/15 text-xs text-[var(--text-primary)] flex flex-wrap items-center justify-between gap-2">
          <span>
            Selesai: <code className="font-mono">{renderResult.outputPath}</code> ({renderResult.width}×{renderResult.height} · {renderResult.totalFrames} frame)
          </span>
          <span className="font-mono text-[11px]">
            {(renderResult.renderMs / 1000).toFixed(2)}s ({renderResult.msPerFrame.toFixed(1)} ms/frame)
          </span>
        </div>
      )}
      </>
      )}
    </div>
  );
};
