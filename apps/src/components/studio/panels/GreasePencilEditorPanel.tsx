import { memo, useEffect, useMemo, useRef, useState } from "react";
import { Brush, Eye, EyeOff, Trash2, X } from "lucide-react";
import { cn } from "../../../lib/utils";
import {
  allStrokePoints,
  datablockFrameRange,
  fitTransform,
  layerStrokesAt,
  toCanvas,
  toData,
  type GpDatablockLike,
  type GpStrokeLike,
} from "./greasePencilMath";

export interface GreasePencilEditorPanelProps {
  width?: number | string;
  isFloating?: boolean;
  onClose?: () => void;
  /** Initial datablock (defaults to one empty "ink" layer). */
  datablock?: GpDatablockLike;
  /** Notified with the updated datablock after each committed stroke/edit. */
  onDatablockChange?: (datablock: GpDatablockLike) => void;
}

const CANVAS_W = 640;
const CANVAS_H = 400;
const LAYER_COLORS = ["#FFB020", "#3EC6FF", "#3DD68C", "#FF7AC6", "#B78CFF"];

/**
 * Grease Pencil editor (roadmap M16): draw 2D strokes on the current frame with the
 * pointer, scrub the timeline (hold evaluation), and manage layer visibility.
 * Stroke editing operations (simplify/smooth/resample/fill) live in
 * `core/geometry/src/grease_pencil` (M15); this panel owns datablock authoring only.
 */
export const GreasePencilEditorPanel = memo(function GreasePencilEditorPanel({
  width = "100%",
  isFloating = false,
  onClose,
  datablock: initialDatablock,
  onDatablockChange,
}: GreasePencilEditorPanelProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [datablock, setDatablock] = useState<GpDatablockLike>(
    () =>
      initialDatablock ?? {
        name: "untitled_gp",
        layers: [{ name: "ink", frames: [] }],
      },
  );
  const [frame, setFrame] = useState(() => datablockFrameRange(initialDatablock ?? { name: "x", layers: [] })?.start ?? 1);
  const [activeLayer, setActiveLayer] = useState(0);
  const [drawing, setDrawing] = useState<Array<{ x: number; y: number }>>([]);
  const drawingRef = useRef<Array<{ x: number; y: number }>>([]);
  const transformRef = useRef(fitTransform([], CANVAS_W, CANVAS_H, 24));

  const range = useMemo(() => {
    const r = datablockFrameRange(datablock);
    return r ?? { start: 1, end: Math.max(24, frame) };
  }, [datablock, frame]);

  const transform = useMemo(() => {
    const points = [...allStrokePoints(datablock), ...drawing];
    return fitTransform(points, CANVAS_W, CANVAS_H, 24);
  }, [datablock, drawing]);
  transformRef.current = transform;

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.fillStyle = "#101418";
    ctx.fillRect(0, 0, CANVAS_W, CANVAS_H);
    ctx.strokeStyle = "rgba(255,255,255,0.08)";
    ctx.lineWidth = 1;
    for (let x = 0; x <= CANVAS_W; x += 64) {
      ctx.beginPath();
      ctx.moveTo(x, 0);
      ctx.lineTo(x, CANVAS_H);
      ctx.stroke();
    }
    for (let y = 0; y <= CANVAS_H; y += 64) {
      ctx.beginPath();
      ctx.moveTo(0, y);
      ctx.lineTo(CANVAS_W, y);
      ctx.stroke();
    }

    datablock.layers.forEach((layer, layerIdx) => {
      ctx.strokeStyle = LAYER_COLORS[layerIdx % LAYER_COLORS.length];
      ctx.lineWidth = 2.5;
      ctx.lineJoin = "round";
      ctx.lineCap = "round";
      for (const stroke of layerStrokesAt(layer, frame)) {
        drawStroke(ctx, stroke, transform);
      }
    });

    if (drawing.length > 1) {
      ctx.strokeStyle = "#FF5C5C";
      ctx.lineWidth = 2.5;
      ctx.beginPath();
      drawing.forEach((p, i) => {
        const c = toCanvas(transform, p);
        if (i === 0) ctx.moveTo(c.x, c.y);
        else ctx.lineTo(c.x, c.y);
      });
      ctx.stroke();
    }
  }, [datablock, drawing, frame, transform]);

  const canvasPoint = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (!canvas) return null;
    const rect = canvas.getBoundingClientRect();
    const cx = ((e.clientX - rect.left) / rect.width) * CANVAS_W;
    const cy = ((e.clientY - rect.top) / rect.height) * CANVAS_H;
    return toData(transformRef.current, cx, cy);
  };

  const commitStroke = () => {
    const points = drawingRef.current;
    drawingRef.current = [];
    setDrawing([]);
    if (points.length < 2) return;
    setDatablock((prev) => {
      const next: GpDatablockLike = {
        ...prev,
        layers: prev.layers.map((layer, idx) => {
          if (idx !== activeLayer) return layer;
          const frames = layer.frames.map((f) => ({ ...f, strokes: [...f.strokes] }));
          let entry = frames.find((f) => f.frame === frame);
          if (!entry) {
            entry = { frame, strokes: [] };
            frames.push(entry);
            frames.sort((a, b) => a.frame - b.frame);
          }
          entry.strokes.push({
            points: points.map((p) => ({ co: [p.x, p.y, 0] as [number, number, number] })),
            cyclic: false,
          });
          return { ...layer, frames };
        }),
      };
      onDatablockChange?.(next);
      return next;
    });
  };

  const clearCurrentFrame = () => {
    setDatablock((prev) => {
      const next: GpDatablockLike = {
        ...prev,
        layers: prev.layers.map((layer, idx) =>
          idx === activeLayer
            ? {
                ...layer,
                frames: layer.frames.map((f) =>
                  f.frame === frame ? { ...f, strokes: [] } : f,
                ),
              }
            : layer,
        ),
      };
      onDatablockChange?.(next);
      return next;
    });
  };

  const toggleLayerHide = (idx: number) => {
    setDatablock((prev) => {
      const next: GpDatablockLike = {
        ...prev,
        layers: prev.layers.map((l, i) => (i === idx ? { ...l, hide: !l.hide } : l)),
      };
      onDatablockChange?.(next);
      return next;
    });
  };

  return (
    <div
      className="flex flex-col h-full min-h-0 text-[13px]"
      style={{ width }}
      data-testid="grease-pencil-editor-panel"
    >
      <div className="flex items-center gap-2 px-3 h-[38px] shrink-0 border-b border-[var(--border-color)]">
        <Brush className="w-4 h-4 text-[var(--text-muted)]" />
        <span className="font-semibold tracking-wide">Grease Pencil</span>
        <span className="text-[11px] text-[var(--text-muted)]">2D strokes</span>
        <div className="flex-1" />
        <button
          type="button"
          onClick={clearCurrentFrame}
          aria-label="Clear strokes on current frame"
          title="Clear current frame (active layer)"
          className="w-6 h-6 flex items-center justify-center rounded hover:bg-[var(--bg-hover)] cursor-pointer"
        >
          <Trash2 className="w-3.5 h-3.5" />
        </button>
        {onClose && (
          <button
            type="button"
            onClick={onClose}
            aria-label="Close Grease Pencil editor"
            className="w-6 h-6 flex items-center justify-center rounded hover:bg-[var(--bg-hover)] cursor-pointer"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        )}
      </div>

      <div className="flex-1 min-h-0 overflow-y-auto p-3 flex flex-col gap-3">
        <canvas
          ref={canvasRef}
          width={CANVAS_W}
          height={CANVAS_H}
          className="w-full h-auto rounded-[var(--radius-md)] border border-[var(--border-color)] touch-none cursor-crosshair"
          data-testid="grease-pencil-canvas"
          onPointerDown={(e) => {
            const p = canvasPoint(e);
            if (!p) return;
            (e.target as HTMLElement).setPointerCapture(e.pointerId);
            drawingRef.current = [p];
            setDrawing([p]);
          }}
          onPointerMove={(e) => {
            if (drawingRef.current.length === 0) return;
            const p = canvasPoint(e);
            if (!p) return;
            const last = drawingRef.current[drawingRef.current.length - 1];
            if (Math.hypot(p.x - last.x, p.y - last.y) < 0.002) return;
            drawingRef.current = [...drawingRef.current, p];
            setDrawing(drawingRef.current);
          }}
          onPointerUp={commitStroke}
          onPointerCancel={commitStroke}
        />

        <div className="flex items-center gap-2">
          <span className="text-[11px] text-[var(--text-muted)] shrink-0">Frame</span>
          <input
            type="range"
            min={range.start}
            max={range.end}
            step={1}
            value={frame}
            onChange={(e) => setFrame(Number(e.target.value))}
            className="flex-1 accent-[var(--btn-primary-bg)]"
            aria-label="Current frame"
            data-testid="grease-pencil-scrubber"
          />
          <span className="tabular-nums text-[var(--text-muted)]">{frame}</span>
        </div>

        <div className="flex flex-col gap-1" data-testid="grease-pencil-layer-list">
          <div className="text-[11px] font-semibold uppercase tracking-wide text-[var(--text-muted)]">
            Layers ({datablock.layers.length})
          </div>
          {datablock.layers.map((layer, idx) => (
            <div
              key={layer.name}
              className={cn(
                "flex items-center gap-2 rounded-[var(--radius-md)] border px-2 py-1.5",
                idx === activeLayer
                  ? "border-[var(--border-strong)] bg-[var(--bg-hover)]"
                  : "border-transparent",
              )}
            >
              <button
                type="button"
                onClick={() => setActiveLayer(idx)}
                className="flex items-center gap-2 flex-1 text-left cursor-pointer min-w-0"
              >
                <span
                  className="w-2.5 h-2.5 rounded-full shrink-0"
                  style={{ backgroundColor: LAYER_COLORS[idx % LAYER_COLORS.length] }}
                />
                <span className="font-medium truncate">{layer.name}</span>
              </button>
              <button
                type="button"
                onClick={() => toggleLayerHide(idx)}
                aria-label={layer.hide ? `Show layer ${layer.name}` : `Hide layer ${layer.name}`}
                className="w-6 h-6 flex items-center justify-center rounded hover:bg-[var(--bg-hover)] cursor-pointer"
              >
                {layer.hide ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
              </button>
            </div>
          ))}
        </div>

        <div className="text-[11px] text-[var(--text-muted)]">
          Draw on the canvas to add strokes on the active layer at the current frame.
          Strokes hold until the next keyframed frame.
          {isFloating ? " Floating panel — drag the header to move." : ""}
        </div>
      </div>
    </div>
  );
});

function drawStroke(
  ctx: CanvasRenderingContext2D,
  stroke: GpStrokeLike,
  transform: ReturnType<typeof fitTransform>,
) {
  if (stroke.points.length === 0) return;
  ctx.beginPath();
  stroke.points.forEach((p, i) => {
    const c = toCanvas(transform, { x: p.co[0], y: p.co[1] });
    if (i === 0) ctx.moveTo(c.x, c.y);
    else ctx.lineTo(c.x, c.y);
  });
  if (stroke.cyclic) ctx.closePath();
  ctx.stroke();
}
