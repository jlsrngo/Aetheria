export interface MarkupPoint {
  x: number;
  y: number;
}

export interface MarkupStroke {
  id: string;
  points: MarkupPoint[];
  color?: string;
  widthNorm?: number;
}

export interface MarkupPin {
  id: string;
  index: number;
  x: number;
  y: number;
  note: string;
}

export interface MarkupMarkdownInput {
  timeSec: number;
  frame: number;
  width: number;
  height: number;
  pins: MarkupPin[];
  hasStrokes: boolean;
  extraNote?: string;
}

export const MARKUP_FEEDBACK_EVENT = "aetheria:studio-markup-feedback" as const;

export interface StudioMarkupFeedbackDetail {
  text: string;
  files: Array<{ name: string; uri: string; mime?: string }>;
  autoSend: boolean;
}

export function clampNormCoord(v: number): number {
  if (!Number.isFinite(v)) return 0;
  return Math.max(0, Math.min(1, v));
}

export function normalizedToPixelCoords(
  xNorm: number,
  yNorm: number,
  width: number,
  height: number,
): { xPct: number; yPct: number; pxX: number; pxY: number } {
  const nx = clampNormCoord(xNorm);
  const ny = clampNormCoord(yNorm);
  const safeW = Math.max(1, Math.round(width));
  const safeH = Math.max(1, Math.round(height));
  return {
    xPct: Math.round(nx * 100),
    yPct: Math.round(ny * 100),
    pxX: Math.round(nx * safeW),
    pxY: Math.round(ny * safeH),
  };
}

export function formatMarkupFeedbackMarkdown(input: MarkupMarkdownInput): string {
  const safeTime = Number.isFinite(input.timeSec) ? Math.max(0, input.timeSec) : 0;
  const safeFrame = Number.isFinite(input.frame) ? Math.max(0, Math.round(input.frame)) : 0;
  const safeW = Math.max(1, Math.round(input.width));
  const safeH = Math.max(1, Math.round(input.height));

  const lines: string[] = [
    `[Studio Visual Markup — t=${safeTime.toFixed(2)}s (frame ${safeFrame}), ${safeW}×${safeH}]`,
    "- [Image #1]: Frame asli bersih",
    "- [Image #2]: Frame dengan tanda merah & pin komentar",
    "Catatan:",
  ];

  const sortedPins = [...input.pins].sort((a, b) => a.index - b.index);
  for (const pin of sortedPins) {
    const coords = normalizedToPixelCoords(pin.x, pin.y, safeW, safeH);
    const note = pin.note.trim() || "(tandai area ini untuk revisi)";
    lines.push(
      `#${pin.index} (${coords.xPct}%, ${coords.yPct}% | ${coords.pxX}, ${coords.pxY} px): ${note}`,
    );
  }

  if (sortedPins.length === 0 && input.hasStrokes) {
    lines.push("- Lihat area yang ditandai dengan coretan merah pada Image #2.");
  }

  const extra = input.extraNote?.trim();
  if (extra) {
    lines.push(`Catatan tambahan: ${extra}`);
  }

  return lines.join("\n");
}

function loadHtmlImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("Gagal memuat gambar frame hasil capture"));
    img.src = src;
  });
}

/**
 * Composites freehand red Bezier strokes and numbered comment pins onto a copy of `cleanDataUrl`.
 */
export async function composeMarkedFrameDataUrl(
  cleanDataUrl: string,
  strokes: MarkupStroke[],
  pins: MarkupPin[],
): Promise<string> {
  const img = await loadHtmlImage(cleanDataUrl);
  const w = Math.max(1, img.naturalWidth || img.width || 1080);
  const h = Math.max(1, img.naturalHeight || img.height || 1920);
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext("2d");
  if (!ctx) {
    throw new Error("Canvas 2D context tidak tersedia");
  }

  ctx.drawImage(img, 0, 0, w, h);

  const minSide = Math.min(w, h);
  for (const stroke of strokes) {
    if (stroke.points.length === 0) continue;
    const strokeW = Math.max(2.5, minSide * (stroke.widthNorm ?? 0.0065));
    ctx.save();
    ctx.strokeStyle = stroke.color || "#EF4444";
    ctx.lineWidth = strokeW;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    ctx.beginPath();
    const pts = stroke.points;
    ctx.moveTo(clampNormCoord(pts[0].x) * w, clampNormCoord(pts[0].y) * h);
    if (pts.length === 1) {
      ctx.lineTo(clampNormCoord(pts[0].x) * w + 0.5, clampNormCoord(pts[0].y) * h + 0.5);
    } else if (pts.length === 2) {
      ctx.lineTo(clampNormCoord(pts[1].x) * w, clampNormCoord(pts[1].y) * h);
    } else {
      for (let i = 1; i < pts.length - 1; i += 1) {
        const cx = clampNormCoord(pts[i].x) * w;
        const cy = clampNormCoord(pts[i].y) * h;
        const nx = clampNormCoord(pts[i + 1].x) * w;
        const ny = clampNormCoord(pts[i + 1].y) * h;
        ctx.quadraticCurveTo(cx, cy, (cx + nx) * 0.5, (cy + ny) * 0.5);
      }
      const last = pts[pts.length - 1];
      ctx.lineTo(clampNormCoord(last.x) * w, clampNormCoord(last.y) * h);
    }
    ctx.stroke();
    ctx.restore();
  }

  const pinR = Math.max(12, Math.round(minSide * 0.026));
  const sortedPins = [...pins].sort((a, b) => a.index - b.index);
  for (const pin of sortedPins) {
    const px = clampNormCoord(pin.x) * w;
    const py = clampNormCoord(pin.y) * h;
    ctx.save();
    ctx.beginPath();
    ctx.arc(px, py, pinR + 2, 0, Math.PI * 2);
    ctx.fillStyle = "#18181B";
    ctx.fill();

    ctx.beginPath();
    ctx.arc(px, py, pinR, 0, Math.PI * 2);
    ctx.fillStyle = "#EF4444";
    ctx.fill();

    ctx.fillStyle = "#FFFFFF";
    ctx.font = `700 ${Math.round(pinR * 1.15)}px ui-sans-serif, system-ui, sans-serif`;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillText(String(pin.index), px, py + 0.5);
    ctx.restore();
  }

  return canvas.toDataURL("image/png");
}
