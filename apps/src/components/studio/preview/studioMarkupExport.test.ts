import { describe, expect, it } from "vitest";
import {
  formatMarkupFeedbackMarkdown,
  normalizedToPixelCoords,
} from "./studioMarkupExport";

describe("studioMarkupExport", () => {
  it("converts normalized 0..1 coordinates to rounded percentages and pixel integers cleanly", () => {
    expect(normalizedToPixelCoords(0.42, 0.68, 1080, 1920)).toEqual({
      xPct: 42,
      yPct: 68,
      pxX: 454,
      pxY: 1306,
    });
    expect(normalizedToPixelCoords(-0.2, 1.5, 1920, 1080)).toEqual({
      xPct: 0,
      yPct: 100,
      pxX: 0,
      pxY: 1080,
    });
  });

  it("formats dual-image visual markup feedback markdown with numbered coordinates", () => {
    const md = formatMarkupFeedbackMarkdown({
      timeSec: 4.2,
      frame: 126,
      width: 1080,
      height: 1920,
      hasStrokes: true,
      pins: [
        { id: "p2", index: 2, x: 0.78, y: 0.22, note: "Kurangi glow di sudut kanan atas" },
        { id: "p1", index: 1, x: 0.42, y: 0.68, note: "Geser teks judul ke atas agar tidak menabrak karakter" },
      ],
    });
    expect(md).toContain("[Studio Visual Markup — t=4.20s (frame 126), 1080×1920]");
    expect(md).toContain("- [Image #1]: Frame asli bersih");
    expect(md).toContain("- [Image #2]: Frame dengan tanda merah & pin komentar");
    expect(md).toContain("#1 (42%, 68% | 454, 1306 px): Geser teks judul ke atas agar tidak menabrak karakter");
    expect(md).toContain("#2 (78%, 22% | 842, 422 px): Kurangi glow di sudut kanan atas");
    expect(md.indexOf("#1")).toBeLessThan(md.indexOf("#2"));
  });
});
