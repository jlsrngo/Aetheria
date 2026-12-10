import { memo, useEffect, useMemo, useRef, useState } from "react";
import { Crosshair, X } from "lucide-react";
import { cn } from "../../../lib/utils";
import {
  lastKnownPoint,
  markerColor,
  trackedFrameCount,
  trackPathUpTo,
  trackStatusAt,
  type ClipFrameImage,
  type ClipTrack,
} from "./clipEditorMath";

export interface ClipEditorPanelProps {
  width?: number | string;
  isFloating?: boolean;
  onClose?: () => void;
  /** Grayscale frames to scrub through (e.g. from the M10 tracking pipeline). */
  frames?: ClipFrameImage[];
  /** Tracked markers aligned with `frames` (e.g. libmv-style tracks from M10/M11). */
  tracks?: ClipTrack[];
}

/**
 * Clip Editor (roadmap M13): scrubs grayscale frames, overlays tracked markers and
 * their paths, and lists per-track status (active / lost / pending). Data is supplied
 * by the parent from the tracking pipeline; this panel is purely presentational.
 */
export const ClipEditorPanel = memo(function ClipEditorPanel({
  width = "100%",
  isFloating = false,
  onClose,
  frames = [],
  tracks = [],
}: ClipEditorPanelProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [frameIndex, setFrameIndex] = useState(0);
  const [selectedTrackId, setSelectedTrackId] = useState<number | null>(null);

  const clampedFrame = frames.length === 0 ? 0 : Math.min(frameIndex, frames.length - 1);
  const currentFrame = frames[clampedFrame];

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !currentFrame) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    canvas.width = currentFrame.width;
    canvas.height = currentFrame.height;
    const imageData = ctx.createImageData(currentFrame.width, currentFrame.height);
    for (let i = 0; i < currentFrame.data.length; i += 1) {
      const v = Math.round(Math.max(0, Math.min(1, currentFrame.data[i] ?? 0)) * 255);
      imageData.data[i * 4] = v;
      imageData.data[i * 4 + 1] = v;
      imageData.data[i * 4 + 2] = v;
      imageData.data[i * 4 + 3] = 255;
    }
    ctx.putImageData(imageData, 0, 0);

    for (const track of tracks) {
      const color = markerColor(track.id);
      const selected = track.id === selectedTrackId;
      const path = trackPathUpTo(track, clampedFrame);
      if (path.length > 1) {
        ctx.strokeStyle = color;
        ctx.lineWidth = selected ? 2 : 1.25;
        ctx.beginPath();
        path.forEach((p, i) => {
          if (i === 0) ctx.moveTo(p.x, p.y);
          else ctx.lineTo(p.x, p.y);
        });
        ctx.stroke();
      }
      const atFrame = track.positions[clampedFrame];
      const marker = atFrame ?? lastKnownPoint(track, clampedFrame);
      if (!marker) continue;
      const lost = !atFrame;
      ctx.strokeStyle = lost ? "#8A8A8A" : color;
      ctx.lineWidth = selected ? 2 : 1.5;
      const r = selected ? 7 : 5;
      if (lost) {
        ctx.beginPath();
        ctx.moveTo(marker.x - r, marker.y - r);
        ctx.lineTo(marker.x + r, marker.y + r);
        ctx.moveTo(marker.x + r, marker.y - r);
        ctx.lineTo(marker.x - r, marker.y + r);
        ctx.stroke();
      } else {
        ctx.beginPath();
        ctx.arc(marker.x, marker.y, r, 0, Math.PI * 2);
        ctx.stroke();
        ctx.beginPath();
        ctx.moveTo(marker.x - r - 3, marker.y);
        ctx.lineTo(marker.x - 2, marker.y);
        ctx.moveTo(marker.x + 2, marker.y);
        ctx.lineTo(marker.x + r + 3, marker.y);
        ctx.moveTo(marker.x, marker.y - r - 3);
        ctx.lineTo(marker.x, marker.y - 2);
        ctx.moveTo(marker.x, marker.y + 2);
        ctx.lineTo(marker.x, marker.y + r + 3);
        ctx.stroke();
      }
    }
  }, [currentFrame, clampedFrame, tracks, selectedTrackId]);

  const summary = useMemo(
    () =>
      tracks.map((track) => ({
        track,
        status: trackStatusAt(track, clampedFrame),
        tracked: trackedFrameCount(track),
      })),
    [tracks, clampedFrame],
  );

  return (
    <div
      className="flex flex-col h-full min-h-0 text-[13px]"
      style={{ width }}
      data-testid="clip-editor-panel"
    >
      <div className="flex items-center gap-2 px-3 h-[38px] shrink-0 border-b border-[var(--border-color)]">
        <Crosshair className="w-4 h-4 text-[var(--text-muted)]" />
        <span className="font-semibold tracking-wide">Clip Editor</span>
        <span className="text-[11px] text-[var(--text-muted)]">tracking</span>
        <div className="flex-1" />
        {onClose && (
          <button
            type="button"
            onClick={onClose}
            aria-label="Close clip editor"
            className="w-6 h-6 flex items-center justify-center rounded hover:bg-[var(--bg-hover)] cursor-pointer"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        )}
      </div>

      <div className="flex-1 min-h-0 overflow-y-auto p-3 flex flex-col gap-3">
        {frames.length === 0 ? (
          <div className="rounded-[var(--radius-md)] border border-dashed border-[var(--border-strong)] p-4 text-center text-[var(--text-muted)]">
            No clip loaded.
            <div className="mt-1 text-[11px]">
              Tracked frames from the tracking pipeline (M10/M11) will appear here with
              markers, paths and lost-track status.
            </div>
          </div>
        ) : (
          <>
            <canvas
              ref={canvasRef}
              className="w-full h-auto rounded-[var(--radius-md)] border border-[var(--border-color)] bg-black"
              data-testid="clip-editor-canvas"
            />
            <div className="flex items-center gap-2">
              <input
                type="range"
                min={0}
                max={frames.length - 1}
                step={1}
                value={clampedFrame}
                onChange={(e) => setFrameIndex(Number(e.target.value))}
                className="flex-1 accent-[var(--btn-primary-bg)]"
                aria-label="Current frame"
                data-testid="clip-editor-scrubber"
              />
              <span className="tabular-nums text-[var(--text-muted)]">
                {clampedFrame + 1} / {frames.length}
              </span>
            </div>
          </>
        )}

        {tracks.length > 0 && (
          <div className="flex flex-col gap-1" data-testid="clip-editor-track-list">
            <div className="text-[11px] font-semibold uppercase tracking-wide text-[var(--text-muted)]">
              Tracks ({tracks.length})
            </div>
            {summary.map(({ track, status, tracked }) => {
              const selected = track.id === selectedTrackId;
              return (
                <button
                  key={track.id}
                  type="button"
                  onClick={() => setSelectedTrackId(selected ? null : track.id)}
                  className={cn(
                    "flex items-center gap-2 rounded-[var(--radius-md)] border px-2 py-1.5 text-left cursor-pointer",
                    selected
                      ? "border-[var(--border-strong)] bg-[var(--bg-hover)]"
                      : "border-transparent hover:bg-[var(--bg-hover)]",
                  )}
                >
                  <span
                    className="w-2.5 h-2.5 rounded-full shrink-0"
                    style={{ backgroundColor: markerColor(track.id) }}
                  />
                  <span className="font-medium">Track {track.id}</span>
                  <span
                    className={cn(
                      "text-[11px] uppercase tracking-wide",
                      status === "active" && "text-emerald-500",
                      status === "lost" && "text-red-400",
                      (status === "pending" || status === "unknown") && "text-[var(--text-muted)]",
                    )}
                  >
                    {status}
                  </span>
                  <div className="flex-1" />
                  <span className="text-[11px] text-[var(--text-muted)] tabular-nums">
                    {tracked}f
                  </span>
                </button>
              );
            })}
          </div>
        )}

        {isFloating && (
          <div className="text-[11px] text-[var(--text-muted)]">
            Floating panel — drag the header to move, dock with the close action.
          </div>
        )}
      </div>
    </div>
  );
});
