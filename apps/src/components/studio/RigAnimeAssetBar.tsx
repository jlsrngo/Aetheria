import React, { useState } from "react";
import { Clapperboard, Layers, Loader2, RotateCcw, Sparkles } from "lucide-react";
import { API_BASE, activeDirectory, apiFetch } from "../../lib/api";
import type { SpriteIngestResponse } from "./rigStudioUtils";

export interface RigAnimeAssetBarProps {
  modelPath: string;
  modelAnimation: string;
  spriteClipDir: string;
  onApplyModel: (modelPath: string, modelAnimation: string) => void;
  onApplySpriteClip: (spriteClipDir: string) => void;
  onResetAssets: () => void;
}

export const RigAnimeAssetBar: React.FC<RigAnimeAssetBarProps> = ({
  modelPath,
  modelAnimation,
  spriteClipDir,
  onApplyModel,
  onApplySpriteClip,
  onResetAssets,
}) => {
  const [draftModel, setDraftModel] = useState(modelPath);
  const [draftAnim, setDraftAnim] = useState(modelAnimation);

  const [videoPath, setVideoPath] = useState("");
  const [outDir, setOutDir] = useState("sprites/anime-walk");
  const [clipMode, setClipMode] = useState<"loop" | "one_shot">("loop");
  const [clipFps, setClipFps] = useState("12");
  const [ingesting, setIngesting] = useState(false);
  const [ingestResult, setIngestResult] = useState<SpriteIngestResponse | null>(null);
  const [ingestError, setIngestError] = useState<string | null>(null);

  const handleModelSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    onApplyModel(draftModel.trim(), draftAnim.trim());
  };

  const handleSpriteIngest = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!videoPath.trim() || !outDir.trim() || ingesting) return;
    setIngesting(true);
    setIngestError(null);
    setIngestResult(null);
    try {
      const res = await apiFetch(`${API_BASE}/studio/rig/sprite-ingest`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          workspaceDir: activeDirectory(),
          inputVideoPath: videoPath.trim(),
          outputDir: outDir.trim(),
          clipName: outDir.trim().split("/").pop() || "anime_clip",
          mode: clipMode,
          fps: Number(clipFps) || 12,
          maxWidth: 320,
          minLoopFrames: 8,
        }),
      });
      const json = (await res.json()) as { data?: SpriteIngestResponse; error?: string };
      if (!res.ok || !json.data) {
        throw new Error(json.error || `HTTP ${res.status}`);
      }
      setIngestResult(json.data);
      onApplySpriteClip(outDir.trim());
    } catch (err) {
      setIngestError(err instanceof Error ? err.message : "Gagal mengekstrak SpriteClip 2D");
    } finally {
      setIngesting(false);
    }
  };

  return (
    <div
      data-testid="rig-anime-asset-bar"
      className="grid grid-cols-1 lg:grid-cols-2 gap-2.5 p-2.5 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)]"
    >
      {/* 1. Real 3D Anime .vrm / .glb Character Model */}
      <form
        onSubmit={handleModelSubmit}
        className="flex flex-col gap-2 p-2.5 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-card)]"
      >
        <div className="flex items-center justify-between gap-2">
          <span className="text-xs font-semibold inline-flex items-center gap-1.5">
            <Layers className="w-3.5 h-3.5 text-[#cf6613]" />
            <span>Model Anime 3D (.vrm / .glb + SpringBone)</span>
          </span>
          {(modelPath || spriteClipDir) && (
            <button
              type="button"
              onClick={() => {
                setDraftModel("");
                setDraftAnim("");
                onResetAssets();
              }}
              className="text-[10px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] inline-flex items-center gap-1 cursor-pointer"
            >
              <RotateCcw className="w-3 h-3" />
              <span>Reset Aset</span>
            </button>
          )}
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-3 gap-1.5">
          <input
            type="text"
            aria-label="Path Model VRM atau GLB"
            placeholder="models/aria.vrm"
            value={draftModel}
            onChange={(e) => setDraftModel(e.target.value)}
            className="sm:col-span-2 h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-xs font-mono"
          />
          <input
            type="text"
            aria-label="Nama Klip Animasi GLB"
            placeholder="klip (opsional)"
            value={draftAnim}
            onChange={(e) => setDraftAnim(e.target.value)}
            className="h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-xs font-mono"
          />
        </div>

        <div className="flex items-center justify-between gap-2">
          <span className="text-[10px] text-[var(--text-secondary)] truncate">
            {modelPath
              ? `Aktif: ${modelPath}${modelAnimation ? ` (${modelAnimation})` : ""}`
              : "MToon cel-shading, BlendShape lip-sync, & fisika rambut/kain otomatis"}
          </span>
          <button
            type="submit"
            aria-label="Terapkan Model VRM GLB"
            className="h-7 px-2.5 rounded-[var(--radius-control)] bg-[#cf6613] text-white text-[11px] font-medium cursor-pointer shrink-0"
          >
            Terapkan
          </button>
        </div>
      </form>

      {/* 2. Video/GIF -> 2D SpriteClip (video2dsprite ala aria-set.gif) */}
      <form
        onSubmit={(e) => void handleSpriteIngest(e)}
        className="flex flex-col gap-2 p-2.5 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-card)]"
      >
        <div className="flex items-center justify-between gap-2">
          <span className="text-xs font-semibold inline-flex items-center gap-1.5">
            <Clapperboard className="w-3.5 h-3.5 text-[#cf6613]" />
            <span>Video/GIF → 2D SpriteClip (Auto-Keying &amp; Loop)</span>
          </span>
          {spriteClipDir && (
            <span className="text-[10px] px-1.5 py-0.5 rounded-[var(--radius-pill)] bg-[var(--bg-panel)] border border-[var(--border-color)] font-mono">
              {spriteClipDir}
            </span>
          )}
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
          <input
            type="text"
            aria-label="Path Video Sumber SpriteClip"
            placeholder="raw/aria-walk.mp4"
            value={videoPath}
            onChange={(e) => setVideoPath(e.target.value)}
            className="h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-xs font-mono"
          />
          <input
            type="text"
            aria-label="Folder Output SpriteClip"
            placeholder="sprites/aria-walk"
            value={outDir}
            onChange={(e) => setOutDir(e.target.value)}
            className="h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-xs font-mono"
          />
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          <select
            aria-label="Mode Loop SpriteClip"
            value={clipMode}
            onChange={(e) => setClipMode(e.target.value as "loop" | "one_shot")}
            className="h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-[11px]"
          >
            <option value="loop">Auto-Loop</option>
            <option value="one_shot">One-Shot</option>
          </select>
          <select
            aria-label="FPS SpriteClip"
            value={clipFps}
            onChange={(e) => setClipFps(e.target.value)}
            className="h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-[11px]"
          >
            <option value="12">12 fps (Anime)</option>
            <option value="24">24 fps</option>
          </select>
          <button
            type="submit"
            disabled={ingesting || !videoPath.trim()}
            aria-label="Ekstrak SpriteClip 2D"
            className="ml-auto h-7 px-2.5 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-panel)] hover:bg-[var(--bg-hover)] text-[11px] font-medium inline-flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
          >
            {ingesting ? <Loader2 className="w-3 h-3 animate-spin" /> : <Sparkles className="w-3 h-3 text-[#cf6613]" />}
            <span>{ingesting ? "Mengekstrak..." : "Ekstrak & Pakai"}</span>
          </button>
        </div>

        {ingestError && (
          <div role="alert" className="text-[11px] text-red-400">
            {ingestError}
          </div>
        )}
        {ingestResult && (
          <div className="text-[11px] text-emerald-400 font-mono">
            {ingestResult.manifest.frames.length} frame · key {ingestResult.manifest.keyColorHex} · seam{" "}
            {ingestResult.manifest.loopSeamScore}
          </div>
        )}
      </form>
    </div>
  );
};
