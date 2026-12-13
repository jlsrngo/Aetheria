import { memo, useEffect, useMemo, useRef, useState } from "react";
import { X } from "lucide-react";
import { cn } from "../../../lib/utils";
import {
  channelLabel,
  clampPlayhead,
  fitPxPerFrame,
  formatTimecode,
  frameToX,
  layoutStripRects,
  timelineLanes,
  type ChannelHeaderLike,
  type VseStripLike,
} from "./vsePanelMath";

export interface VsePanelProps {
  width?: number | string;
  isFloating?: boolean;
  onClose?: () => void;
  strips?: VseStripLike[];
  playheadFrame?: number;
  fps?: number;
  channelHeaders?: ChannelHeaderLike[];
  /** Waveform min/max peaks for the audio overview strip. */
  audioPeaks?: { min: number; max: number }[];
  /** RGB parade histograms `[channel][bin]` counts (K-CMP15 data). */
  parade?: number[][];
  onSeek?: (frame: number) => void;
  onSelectStrip?: (id: string) => void;
}

/**
 * VSE panel (K-CMP20): channel-lane timeline with playhead, ruler
 * timecodes, waveform overview, and RGB-parade scope canvas.
 * Presentational — the parent owns the `StripStack` state and the
 * preview frame; edits flow back through the seek/select callbacks.
 */
export const VsePanel = memo(function VsePanel({
  width = "100%",
  isFloating = false,
  onClose,
  strips = [],
  playheadFrame = 0,
  fps = 24,
  channelHeaders = [],
  audioPeaks = [],
  parade = [],
  onSeek,
  onSelectStrip,
}: VsePanelProps) {
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const waveRef = useRef<HTMLCanvasElement | null>(null);
  const paradeRef = useRef<HTMLCanvasElement | null>(null);

  const range = useMemo(() => {
    if (strips.length === 0) return { start: 0, end: 96 };
    return {
      start: Math.min(...strips.map((s) => s.startFrame)),
      end: Math.max(...strips.map((s) => s.endFrame)),
    };
  }, [strips]);
  const pxPerFrame = useMemo(
    () => fitPxPerFrame(range.start, range.end, 640),
    [range.start, range.end],
  );
  const lanes = useMemo(() => timelineLanes(strips), [strips]);
  const rects = useMemo(
    () => layoutStripRects(strips, pxPerFrame),
    [strips, pxPerFrame],
  );
  const clampedPlayhead = clampPlayhead(playheadFrame, range.start, range.end);
  const playheadX = frameToX(clampedPlayhead - range.start, pxPerFrame);
  const timelineWidth = Math.max(320, (range.end - range.start + 1) * pxPerFrame);

  const rulerTicks = useMemo(() => {
    const ticks: number[] = [];
    const step = Math.max(1, Math.round(fps));
    for (let f = range.start; f <= range.end; f += step) ticks.push(f);
    return ticks.slice(0, 40);
  }, [range.start, range.end, fps]);

  useEffect(() => {
    const canvas = waveRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    ctx.fillStyle = "currentColor";
    const n = Math.max(1, audioPeaks.length);
    audioPeaks.forEach((p, i) => {
      const x = (i / n) * canvas.width;
      const y1 = ((1 - p.max) / 2) * canvas.height;
      const y2 = ((1 - p.min) / 2) * canvas.height;
      ctx.fillRect(x, y1, Math.max(1, canvas.width / n - 1), Math.max(1, y2 - y1));
    });
  }, [audioPeaks]);

  useEffect(() => {
    const canvas = paradeRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    const colors = ["#f87171", "#4ade80", "#60a5fa"];
    const max = Math.max(1, ...parade.flatMap((c) => c));
    parade.slice(0, 3).forEach((hist, ch) => {
      ctx.fillStyle = colors[ch];
      const panelW = canvas.width / 3;
      hist.forEach((count, bin) => {
        const h = (count / max) * canvas.height;
        ctx.fillRect(ch * panelW + (bin / hist.length) * panelW, canvas.height - h, 1, h);
      });
    });
  }, [parade]);

  return (
    <div
      className={cn(
        "flex flex-col overflow-hidden rounded-md border border-border bg-card text-card-foreground",
        isFloating && "shadow-lg",
      )}
      style={{ width }}
    >
      <div className="flex items-center justify-between border-b border-border px-3 py-2">
        <span className="text-xs font-semibold tracking-wide">Video Sequencer</span>
        <div className="flex items-center gap-2">
          <span className="font-mono text-[11px] text-muted-foreground">
            {formatTimecode(clampedPlayhead, fps)} · f{clampedPlayhead}
          </span>
          {onClose ? (
            <button type="button" aria-label="Close VSE panel" onClick={onClose}>
              <X className="h-3.5 w-3.5" />
            </button>
          ) : null}
        </div>
      </div>

      <div className="relative flex text-[10px] text-muted-foreground" style={{ width: timelineWidth }}>
        {rulerTicks.map((f) => (
          <span
            key={f}
            className="absolute"
            style={{ left: frameToX(f - range.start, pxPerFrame) }}
          >
            {formatTimecode(f, fps).slice(3)}
          </span>
        ))}
        <span className="invisible">.</span>
      </div>

      <div
        className="relative overflow-x-auto border-t border-border"
        onClick={(e) => {
          const rect = (e.currentTarget as HTMLDivElement).getBoundingClientRect();
          const frame = range.start + Math.floor((e.clientX - rect.left) / pxPerFrame);
          onSeek?.(clampPlayhead(frame, range.start, range.end));
        }}
      >
        <div className="relative" style={{ width: timelineWidth, height: Math.max(56, lanes.length * 30 + 8) }}>
          {lanes.map((ch, lane) => (
            <div
              key={ch}
              className="absolute left-0 flex w-full items-center border-b border-border/50 px-1 text-[10px] text-muted-foreground"
              style={{ top: lane * 30 + 4, height: 26 }}
            >
              {channelLabel(ch, channelHeaders)}
            </div>
          ))}
          {rects.map((r) => {
            const strip = strips.find((s) => s.id === r.id);
            return (
              <button
                key={r.id}
                type="button"
                className={cn(
                  "absolute overflow-hidden rounded border px-1.5 text-left text-[11px]",
                  selectedId === r.id ? "border-primary bg-primary/15" : "border-border bg-background",
                  strip?.mute && "opacity-40 line-through",
                )}
                style={{ left: r.x, top: r.lane * 30 + 6, width: r.width, height: 22 }}
                onClick={(e) => {
                  e.stopPropagation();
                  setSelectedId(r.id);
                  onSelectStrip?.(r.id);
                }}
              >
                {strip?.name ?? r.id}
                <span className="text-muted-foreground"> · {strip?.kind}</span>
                {strip?.locked ? <span className="text-muted-foreground"> · locked</span> : null}
              </button>
            );
          })}
          <div
            className="pointer-events-none absolute top-0 h-full w-px bg-primary"
            style={{ left: playheadX }}
          />
        </div>
      </div>

      {audioPeaks.length > 0 ? (
        <canvas ref={waveRef} width={512} height={48} className="w-full border-t border-border" />
      ) : null}
      {parade.length > 0 ? (
        <canvas ref={paradeRef} width={512} height={96} className="w-full border-t border-border" />
      ) : null}
    </div>
  );
});
