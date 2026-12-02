import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Clipboard, Download, Eraser, MapPin, Pencil, Send, Trash2, Undo2, X } from "lucide-react";
import { toast } from "sonner";
import { cn } from "../../../lib/utils";
import {
  clampNormCoord,
  composeMarkedFrameDataUrl,
  formatMarkupFeedbackMarkdown,
  MARKUP_FEEDBACK_EVENT,
  type MarkupPin,
  type MarkupPoint,
  type MarkupStroke,
  type StudioMarkupFeedbackDetail,
} from "./studioMarkupExport";

export type MarkupTool = "draw" | "pin" | "erase";

export interface StudioMarkupOverlayProps {
  visible: boolean;
  originX: number;
  originY: number;
  renderedW: number;
  renderedH: number;
  stageWidth: number;
  stageHeight: number;
  currentFrame: number;
  fps: number;
  onCaptureFrame: () => Promise<string | null>;
  importedImage?: { name: string; url: string } | null;
  onClose: () => void;
}

function buildSmoothSvgPathD(points: MarkupPoint[]): string {
  if (points.length === 0) return "";
  if (points.length === 1) {
    const x = (points[0].x * 1000).toFixed(1);
    const y = (points[0].y * 1000).toFixed(1);
    return `M ${x} ${y} L ${x} ${y}`;
  }
  const cmds: string[] = [`M ${(points[0].x * 1000).toFixed(1)} ${(points[0].y * 1000).toFixed(1)}`];
  if (points.length === 2) {
    cmds.push(`L ${(points[1].x * 1000).toFixed(1)} ${(points[1].y * 1000).toFixed(1)}`);
    return cmds.join(" ");
  }
  for (let i = 1; i < points.length - 1; i += 1) {
    const cx = points[i].x * 1000;
    const cy = points[i].y * 1000;
    const nx = points[i + 1].x * 1000;
    const ny = points[i + 1].y * 1000;
    cmds.push(`Q ${cx.toFixed(1)} ${cy.toFixed(1)} ${((cx + nx) * 0.5).toFixed(1)} ${((cy + ny) * 0.5).toFixed(1)}`);
  }
  const last = points[points.length - 1];
  cmds.push(`L ${(last.x * 1000).toFixed(1)} ${(last.y * 1000).toFixed(1)}`);
  return cmds.join(" ");
}

function loadMarkupImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("Gagal memuat gambar sketch"));
    img.src = src;
  });
}

function distToStroke(pt: MarkupPoint, stroke: MarkupStroke): number {
  let minD = Infinity;
  for (const p of stroke.points) {
    const d = Math.hypot(pt.x - p.x, pt.y - p.y);
    if (d < minD) minD = d;
  }
  return minD;
}

export const StudioMarkupOverlay: React.FC<StudioMarkupOverlayProps> = ({
  visible,
  originX,
  originY,
  renderedW,
  renderedH,
  stageWidth,
  stageHeight,
  currentFrame,
  fps,
  onCaptureFrame,
  importedImage,
  onClose,
}) => {
  const surfaceRef = useRef<HTMLDivElement>(null);
  const [tool, setTool] = useState<MarkupTool>("draw");
  const [strokes, setStrokes] = useState<MarkupStroke[]>([]);
  const [activeStroke, setActiveStroke] = useState<MarkupStroke | null>(null);
  const [pins, setPins] = useState<MarkupPin[]>([]);
  const [history, setHistory] = useState<Array<"stroke" | "pin">>([])
  const [selectedPinId, setSelectedPinId] = useState<string | null>(null);
  const [isSending, setIsSending] = useState(false);
  const [captureError, setCaptureError] = useState<string | null>(null);
  const [strokeColor, setStrokeColor] = useState("#EF4444");
  const [extraNote, setExtraNote] = useState("");
  const [sketchRatio, setSketchRatio] = useState("16:9");
  const [sketchPad, setSketchPad] = useState(false);

  useEffect(() => {
    if (importedImage) setSketchPad(true);
  }, [importedImage]);

  const selectedPin = useMemo(
    () => pins.find((p) => p.id === selectedPinId) ?? null,
    [pins, selectedPinId],
  );

  const getNormalizedPoint = useCallback((clientX: number, clientY: number): MarkupPoint | null => {
    const el = surfaceRef.current;
    if (!el) return null;
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return null;
    return {
      x: clampNormCoord((clientX - rect.left) / rect.width),
      y: clampNormCoord((clientY - rect.top) / rect.height),
    };
  }, []);

  const eraseNearestAt = useCallback((pt: MarkupPoint) => {
    let hitPinId: string | null = null;
    let minPinD = 0.045;
    for (const pin of pins) {
      const d = Math.hypot(pt.x - pin.x, pt.y - pin.y);
      if (d < minPinD) {
        minPinD = d;
        hitPinId = pin.id;
      }
    }
    if (hitPinId) {
      setPins((prev) =>
        prev.filter((p) => p.id !== hitPinId).map((p, idx) => ({ ...p, index: idx + 1 })),
      );
      if (selectedPinId === hitPinId) setSelectedPinId(null);
      return;
    }
    let hitStrokeId: string | null = null;
    let minStrokeD = 0.04;
    for (const st of strokes) {
      const d = distToStroke(pt, st);
      if (d < minStrokeD) {
        minStrokeD = d;
        hitStrokeId = st.id;
      }
    }
    if (hitStrokeId) {
      setStrokes((prev) => prev.filter((s) => s.id !== hitStrokeId));
    }
  }, [pins, strokes, selectedPinId]);

  const handlePointerDown = useCallback((e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    const pt = getNormalizedPoint(e.clientX, e.clientY);
    if (!pt) return;
    setCaptureError(null);

    if (tool === "draw") {
      e.currentTarget.setPointerCapture(e.pointerId);
      setActiveStroke({ id: `s-${Date.now()}-${Math.random()}`, points: [pt], color: strokeColor });
    } else if (tool === "pin") {
      const id = `p-${Date.now()}-${Math.random()}`;
      setPins((prev) => [
        ...prev,
        { id, index: prev.length + 1, x: pt.x, y: pt.y, note: "" },
      ]);
      setHistory((prev) => [...prev, "pin"]);
      setSelectedPinId(id);
    } else if (tool === "erase") {
      eraseNearestAt(pt);
    }
  }, [tool, getNormalizedPoint, eraseNearestAt, strokeColor]);

  const handlePointerMove = useCallback((e: React.PointerEvent<HTMLDivElement>) => {
    if (!activeStroke || tool !== "draw") return;
    e.stopPropagation();
    const pt = getNormalizedPoint(e.clientX, e.clientY);
    if (!pt) return;
    setActiveStroke((prev) => {
      if (!prev) return null;
      const last = prev.points[prev.points.length - 1];
      if (last && Math.hypot(pt.x - last.x, pt.y - last.y) < 0.004) return prev;
      return { ...prev, points: [...prev.points, pt] };
    });
  }, [activeStroke, tool, getNormalizedPoint]);

  const finishStroke = useCallback(() => {
    if (!activeStroke) return;
    const finalized = activeStroke;
    setActiveStroke(null);
    setStrokes((prev) => [...prev, finalized]);
    setHistory((prev) => [...prev, "stroke"]);
  }, [activeStroke]);

  const handleUndo = useCallback(() => {
    const lastKind = history[history.length - 1];
    if (!lastKind) {
      if (strokes.length > 0) {
        setStrokes((prev) => prev.slice(0, -1));
      } else if (pins.length > 0) {
        setPins((prev) => prev.slice(0, -1));
      }
      return;
    }
    setHistory((prev) => prev.slice(0, -1));
    if (lastKind === "stroke") {
      setStrokes((prev) => prev.slice(0, -1));
    } else {
      setPins((prev) => prev.slice(0, -1));
      setSelectedPinId(null);
    }
  }, [history, strokes.length, pins.length]);

  const handleClear = useCallback(() => {
    setStrokes([]);
    setPins([]);
    setHistory([]);
    setSelectedPinId(null);
    setCaptureError(null);
  }, []);

  const captureCleanFrame = useCallback(async () => {
    if (sketchPad) {
      const [w, h] = sketchRatio.split(":").map(Number);
      const canvas = document.createElement("canvas");
      canvas.width = w * 120;
      canvas.height = h * 120;
      const context = canvas.getContext("2d");
      if (!context) return null;
      context.fillStyle = "#fff";
      context.fillRect(0, 0, canvas.width, canvas.height);
      if (importedImage?.url) {
        try {
          const img = await loadMarkupImage(importedImage.url);
          const iw = img.naturalWidth || img.width || 1;
          const ih = img.naturalHeight || img.height || 1;
          const scale = Math.min(canvas.width / iw, canvas.height / ih);
          const dw = iw * scale;
          const dh = ih * scale;
          context.drawImage(img, (canvas.width - dw) / 2, (canvas.height - dh) / 2, dw, dh);
        } catch {
          // Keep the blank sketch pad when the imported image cannot be decoded.
        }
      }
      return canvas.toDataURL("image/png");
    }
    return onCaptureFrame();
  }, [sketchPad, sketchRatio, importedImage, onCaptureFrame]);

  const handleSaveFrame = useCallback(async (copy = false) => {
    try {
      const cleanPng = await captureCleanFrame();
      if (!cleanPng) throw new Error("Frame belum siap di-capture.");
      if (copy) {
        const response = await fetch(cleanPng);
        const blob = await response.blob();
        await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
        toast.success("Frame bersih disalin.");
      } else {
        const link = document.createElement("a");
        link.href = cleanPng;
        link.download = `studio-clean-f${currentFrame}.png`;
        link.click();
        toast.success("Frame bersih disimpan.");
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : "Gagal menyimpan frame";
      setCaptureError(msg);
      toast.error(msg);
    }
  }, [captureCleanFrame, currentFrame]);

  const handleSendToAgent = useCallback(async () => {
    if (isSending) return;
    setCaptureError(null);
    setIsSending(true);
    try {
      const cleanPng = await captureCleanFrame();
      if (!cleanPng) {
        const msg = "Stage kosong atau frame belum siap di-capture — muat preview film terlebih dahulu.";
        setCaptureError(msg);
        toast.error(msg);
        return;
      }
      const markedPng = await composeMarkedFrameDataUrl(cleanPng, strokes, pins);
      const timeSec = currentFrame / Math.max(1, fps);
      const text = formatMarkupFeedbackMarkdown({
        timeSec,
        frame: currentFrame,
        width: stageWidth,
        height: stageHeight,
        pins,
        hasStrokes: strokes.length > 0,
        extraNote,
      });
      const detail: StudioMarkupFeedbackDetail = {
        text,
        files: [
          { name: `studio-clean-f${currentFrame}.png`, uri: cleanPng, mime: "image/png" },
          { name: `studio-markup-f${currentFrame}.png`, uri: markedPng, mime: "image/png" },
        ],
        autoSend: false,
      };
      window.dispatchEvent(new CustomEvent(MARKUP_FEEDBACK_EVENT, { detail }));
      handleClear();
      onClose();
    } catch (err) {
      const msg = err instanceof Error ? err.message : "Gagal mengekspor markup visual";
      setCaptureError(msg);
      toast.error(msg);
    } finally {
      setIsSending(false);
    }
  }, [isSending, captureCleanFrame, strokes, pins, currentFrame, fps, stageWidth, stageHeight, extraNote, handleClear, onClose]);

  if (!visible || renderedW <= 0 || renderedH <= 0) return null;

  const [ratioW, ratioH] = sketchRatio.split(":").map(Number);
  const sketchScale = Math.min(renderedW / ratioW, renderedH / ratioH);
  const surfaceW = sketchPad ? ratioW * sketchScale : renderedW;
  const surfaceH = sketchPad ? ratioH * sketchScale : renderedH;
  const surfaceLeft = originX + (renderedW - surfaceW) / 2;
  const surfaceTop = originY + (renderedH - surfaceH) / 2;

  const toolBtn = (active: boolean) =>
    cn(
      "h-7 px-2 rounded-[var(--radius-pill)] border flex items-center gap-1 text-[11px] font-medium cursor-pointer transition-colors",
      active
        ? "bg-[#EF4444] text-white border-[#DC2626]"
        : "bg-[var(--bg-card)] text-[var(--text-secondary)] border-[var(--border-color)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]",
    );

  return (
    <div className="absolute inset-0 z-40 pointer-events-none select-none">
      {/* Stage-aligned drawing & pin surface */}
      <div
        ref={surfaceRef}
        data-testid="studio-markup-surface"
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={finishStroke}
        onPointerCancel={finishStroke}
        onMouseDown={(e) => e.stopPropagation()}
        onWheel={(e) => e.stopPropagation()}
        style={{
          left: `${surfaceLeft}px`,
          top: `${surfaceTop}px`,
          width: `${surfaceW}px`,
          height: `${surfaceH}px`,
        }}
        className={cn(
          "absolute pointer-events-auto ring-2 rounded-[2px] overflow-hidden",
          sketchPad ? "bg-white ring-[var(--border-color)]" : "ring-[var(--accent-primary)]",
          tool === "draw" ? "cursor-crosshair" : tool === "pin" ? "cursor-copy" : "cursor-cell",
        )}
      >
        {sketchPad && importedImage?.url && (
          <img src={importedImage.url} alt={importedImage.name} className="absolute inset-0 w-full h-full object-contain pointer-events-none" />
        )}
        <svg
          viewBox="0 0 1000 1000"
          preserveAspectRatio="none"
          className="w-full h-full pointer-events-none block"
        >
          {[...strokes, ...(activeStroke ? [activeStroke] : [])].map((st) => (
            <path
              key={st.id}
              d={buildSmoothSvgPathD(st.points)}
              fill="none"
              stroke={st.color || strokeColor}
              strokeWidth={6}
              strokeLinecap="round"
              strokeLinejoin="round"
            />
          ))}
        </svg>

        {pins.map((pin) => (
          <button
            key={pin.id}
            type="button"
            data-testid={`studio-markup-pin-${pin.index}`}
            onPointerDown={(e) => {
              e.stopPropagation();
              if (tool === "erase") {
                eraseNearestAt({ x: pin.x, y: pin.y });
              } else {
                setSelectedPinId(pin.id);
              }
            }}
            style={{
              left: `${pin.x * 100}%`,
              top: `${pin.y * 100}%`,
            }}
            aria-label={`Pin komentar #${pin.index}`}
            className={cn(
              "absolute -translate-x-1/2 -translate-y-1/2 w-6 h-6 rounded-full flex items-center justify-center text-[11px] font-bold text-white shadow cursor-pointer border-2",
              selectedPinId === pin.id
                ? "bg-[#cf6613] border-white scale-110"
                : "bg-[#EF4444] border-[#18181B]",
            )}
          >
            {pin.index}
          </button>
        ))}

        {selectedPin && (
          <div
            onPointerDown={(e) => e.stopPropagation()}
            onMouseDown={(e) => e.stopPropagation()}
            style={{
              left: `${Math.min(72, Math.max(8, selectedPin.x * 100))}%`,
              top: `${Math.min(78, Math.max(8, selectedPin.y * 100 + 6))}%`,
            }}
            className="absolute z-50 w-56 rounded-lg bg-[var(--bg-panel)] border border-[var(--border-color)] shadow-xl p-2 flex flex-col gap-1.5"
          >
            <div className="flex items-center justify-between text-[10px] font-semibold text-[var(--text-secondary)]">
              <span>Catatan Pin #{selectedPin.index}</span>
              <button
                type="button"
                aria-label="Tutup editor pin"
                onClick={() => setSelectedPinId(null)}
                className="text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
              >
                <X className="w-3 h-3" />
              </button>
            </div>
            <input
              type="text"
              data-testid="studio-markup-pin-note"
              autoFocus
              value={selectedPin.note}
              onChange={(e) => {
                const val = e.target.value;
                setPins((prev) =>
                  prev.map((p) => (p.id === selectedPin.id ? { ...p, note: val } : p)),
                );
              }}
              onKeyDown={(e) => {
                e.stopPropagation();
                if (e.key === "Enter" || e.key === "Escape") {
                  setSelectedPinId(null);
                }
              }}
              placeholder="Contoh: Geser teks ke atas..."
              className="w-full h-7 px-2 rounded border border-[var(--border-color)] bg-[var(--bg-card)] text-[11px] text-[var(--text-primary)] outline-none focus:border-[#EF4444]"
            />
          </div>
        )}
      </div>

      {/* Floating Markup Toolbar */}
      <div
        data-testid="studio-markup-toolbar"
        onMouseDown={(e) => e.stopPropagation()}
        onPointerDown={(e) => e.stopPropagation()}
        className="pointer-events-auto absolute top-2.5 left-1/2 -translate-x-1/2 z-50 flex items-center gap-1.5 px-2.5 py-1.5 rounded-[var(--radius-pill)] bg-[var(--bg-panel)]/95 border border-[var(--border-color)] shadow-lg backdrop-blur-sm max-w-[95%] overflow-x-auto no-scrollbar"
      >
        <label className="h-7 px-2 rounded-[var(--radius-pill)] border border-[var(--border-color)] bg-[var(--bg-card)] flex items-center gap-1.5 text-[11px] text-[var(--text-secondary)]">
          <span>Ink</span>
          <input aria-label="Markup ink color" data-testid="markup-color-picker" type="color" value={strokeColor} onChange={(e) => setStrokeColor(e.target.value)} className="w-5 h-5 cursor-pointer bg-transparent border-0" />
        </label>
        <button type="button" data-testid="markup-sketch-toggle" aria-pressed={sketchPad} onClick={() => { setSketchPad((enabled) => !enabled); handleClear(); }} className={toolBtn(sketchPad)}>
          Sketch Pad
        </button>
        {sketchPad && (
          <select aria-label="Sketch Pad aspect ratio" data-testid="markup-sketch-ratio" value={sketchRatio} onChange={(e) => setSketchRatio(e.target.value)} className="h-7 rounded border border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-primary)] px-1">
            {["16:9", "9:16", "1:1", "4:3", "3:4"].map((ratio) => <option key={ratio}>{ratio}</option>)}
          </select>
        )}
        <input aria-label="Catatan tambahan markup" data-testid="markup-extra-note" value={extraNote} onChange={(e) => setExtraNote(e.target.value)} placeholder="Catatan…" className="h-7 w-28 px-2 rounded border border-[var(--border-color)] bg-[var(--bg-card)] text-[11px] text-[var(--text-primary)]" />
        <button type="button" data-testid="markup-save-frame" onClick={() => void handleSaveFrame()} aria-label="Simpan frame bersih" title="Simpan frame bersih" className="h-7 w-7 rounded border border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-secondary)] flex items-center justify-center"><Download className="w-3.5 h-3.5" /></button>
        <button type="button" data-testid="markup-copy-frame" onClick={() => void handleSaveFrame(true)} aria-label="Salin frame bersih" title="Salin frame bersih" className="h-7 w-7 rounded border border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-secondary)] flex items-center justify-center"><Clipboard className="w-3.5 h-3.5" /></button>
        <button type="button" data-testid="markup-tool-draw" onClick={() => setTool("draw")} className={toolBtn(tool === "draw")} aria-label="Alat Coret Merah">
          <Pencil className="w-3 h-3" />
          <span>Draw</span>
        </button>
        <button type="button" data-testid="markup-tool-pin" onClick={() => setTool("pin")} className={toolBtn(tool === "pin")} aria-label="Alat Pin Komentar">
          <MapPin className="w-3 h-3" />
          <span>Pin</span>
        </button>
        <button type="button" data-testid="markup-tool-erase" onClick={() => setTool("erase")} className={toolBtn(tool === "erase")} aria-label="Alat Hapus Markup">
          <Eraser className="w-3 h-3" />
          <span>Erase</span>
        </button>
        <button
          type="button"
          onClick={handleUndo}
          aria-label="Undo Markup"
          title="Undo"
          className="h-7 w-7 rounded-[var(--radius-pill)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] flex items-center justify-center cursor-pointer"
        >
          <Undo2 className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          onClick={handleClear}
          aria-label="Bersihkan Markup"
          title="Clear All"
          className="h-7 w-7 rounded-[var(--radius-pill)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] flex items-center justify-center cursor-pointer"
        >
          <Trash2 className="w-3.5 h-3.5" />
        </button>

        <div className="w-px h-4 bg-[var(--border-color)] mx-0.5" />

        <button
          type="button"
          data-testid="markup-send-to-agent"
          disabled={isSending}
          onClick={() => void handleSendToAgent()}
          className="h-7 px-3 rounded-[var(--radius-pill)] bg-[#cf6613] hover:bg-[#b8580f] text-white font-semibold text-[11px] flex items-center gap-1.5 cursor-pointer disabled:opacity-50 shrink-0"
        >
          <Send className="w-3 h-3" />
          <span>{isSending ? "Mengirim..." : "Kirim ke Agent"}</span>
        </button>

        <button
          type="button"
          onClick={onClose}
          aria-label="Tutup Mode Markup"
          className="h-7 w-7 rounded-[var(--radius-pill)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] flex items-center justify-center cursor-pointer"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>

      {captureError && (
        <div
          data-testid="studio-markup-error"
          className="pointer-events-auto absolute bottom-3 left-1/2 -translate-x-1/2 z-50 px-3 py-1.5 rounded-lg bg-[var(--bg-panel)] border border-[#EF4444] text-[11px] text-[#EF4444] shadow-md max-w-md text-center"
        >
          {captureError}
        </div>
      )}
    </div>
  );
};
