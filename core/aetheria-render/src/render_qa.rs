//! Rendered-Frame Photometric & Framing Oracle + LUT-Free Analytical Tone Mappers (`render_qa.rs`).
//!
//! Pure-CPU, deterministic, zero-extra-dependency visual QA & color-science utilities for
//! `core/aetheria-render` (plugs directly into `gbuffer_pass.rs` RGBA + `R32Uint object_id` buffers).
//!
//! Algorithms adapted from `wrong-nebula/jolteon` (`MIT License`, Copyright 2026 Jolteon contributors,
//! commit `b8679b9`, `jolteon-cpu/src/oracle.rs` & `jolteon-cpu/src/postfx.rs`):
//! - `audit_rendered_frame`: 1024-bin luminance quantiles (`p05/p50/p95`), dynamic range / blank check,
//!   exposure audit (`black_pct`, `blown_pct`, closed-form EV correction), per-`object_id` visibility &
//!   border-clipping (`CLIP=0`), perceptual FNV-1a hash, and compact ~95-token agent summary.
//! - `tonemap_pbr_neutral`: Khronos PBR Neutral analytical tone mapper (zero LUTs).
//! - `tonemap_agx`: EaryChow analytical AgX (+ Punchy) tone mapper (zero LUTs).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Structured photometric, exposure, visibility, and framing audit of a rendered RGBA frame.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderFrameAudit {
    pub width: u32,
    pub height: u32,
    pub luma_p05: f32,
    pub luma_p50: f32,
    pub luma_p95: f32,
    pub luma_stdev: f32,
    pub black_pct: f32,
    pub blown_pct: f32,
    pub suggested_ev_delta: f32,
    pub visible_objects: BTreeMap<u32, usize>,
    pub hero_fill_ratio: f32,
    pub border_clipped_pixels: usize,
    pub frame_hash: String,
    pub passed: bool,
    pub issues: Vec<String>,
    pub summary_line: String,
}

#[inline]
fn srgb_u8_to_linear(c: u8) -> f32 {
    let s = (c as f32) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// Audits a rendered RGBA8 frame (and optional `R32Uint` `object_id` buffer where `0` = background)
/// for blank frames, exposure clipping, framing fill, border clipping, and deterministic hashing.
pub fn audit_rendered_frame(
    rgba: &[u8],
    object_ids: Option<&[u32]>,
    width: u32,
    height: u32,
) -> RenderFrameAudit {
    let px_count = (width as usize).saturating_mul(height as usize);
    if px_count == 0 || rgba.len() < px_count * 4 {
        return RenderFrameAudit {
            width,
            height,
            luma_p05: 0.0,
            luma_p50: 0.0,
            luma_p95: 0.0,
            luma_stdev: 0.0,
            black_pct: 100.0,
            blown_pct: 0.0,
            suggested_ev_delta: 0.0,
            visible_objects: BTreeMap::new(),
            hero_fill_ratio: 0.0,
            border_clipped_pixels: 0,
            frame_hash: "0000000000000000".into(),
            passed: false,
            issues: vec!["empty or truncated RGBA framebuffer".into()],
            summary_line: "FAIL empty_frame".into(),
        };
    }

    const BINS: usize = 1024;
    let mut hist = [0u32; BINS];
    let mut sum_y = 0.0f64;
    let mut sum_y2 = 0.0f64;
    let mut black_cnt = 0usize;
    let mut blown_cnt = 0usize;
    let mut visible_objects: BTreeMap<u32, usize> = BTreeMap::new();
    let mut foreground_px = 0usize;
    let mut border_clipped_pixels = 0usize;
    let mut fnv: u64 = 0xcbf29ce484222325;

    for y in 0..height as usize {
        for x in 0..width as usize {
            let idx = y * width as usize + x;
            let off = idx * 4;
            let r = rgba[off];
            let g = rgba[off + 1];
            let b = rgba[off + 2];
            let a = rgba[off + 3];

            for byte in [r, g, b, a] {
                fnv ^= byte as u64;
                fnv = fnv.wrapping_mul(0x100000001b3);
            }

            let yl = 0.2126 * srgb_u8_to_linear(r)
                + 0.7152 * srgb_u8_to_linear(g)
                + 0.0722 * srgb_u8_to_linear(b);
            let yd = yl as f64;
            sum_y += yd;
            sum_y2 += yd * yd;
            if yl < 0.004 {
                black_cnt += 1;
            }
            if yl > 0.985 {
                blown_cnt += 1;
            }
            let bin = ((yl.clamp(0.0, 1.0) * (BINS - 1) as f32).round() as usize).min(BINS - 1);
            hist[bin] += 1;

            if let Some(ids) = object_ids {
                if let Some(&oid) = ids.get(idx) {
                    if oid != 0 {
                        foreground_px += 1;
                        *visible_objects.entry(oid).or_insert(0) += 1;
                        if x == 0 || y == 0 || x + 1 == width as usize || y + 1 == height as usize {
                            border_clipped_pixels += 1;
                        }
                    }
                }
            }
        }
    }

    let quantile = |q: f32| -> f32 {
        let target = ((px_count as f32) * q).ceil() as u64;
        let mut acc = 0u64;
        for (bi, &cnt) in hist.iter().enumerate() {
            acc += cnt as u64;
            if acc >= target {
                return (bi as f32) / ((BINS - 1) as f32);
            }
        }
        1.0
    };

    let luma_p05 = quantile(0.05);
    let luma_p50 = quantile(0.50);
    let luma_p95 = quantile(0.95);
    let mean = sum_y / (px_count as f64);
    let var = (sum_y2 / (px_count as f64) - mean * mean).max(0.0);
    let luma_stdev = var.sqrt() as f32;
    let black_pct = (black_cnt as f32 * 100.0) / (px_count as f32);
    let blown_pct = (blown_cnt as f32 * 100.0) / (px_count as f32);
    // Closed-form EV shift toward neutral mid-key luminance (0.22 linear)
    let suggested_ev_delta = if luma_p50 > 1e-4 {
        (0.22f32 / luma_p50).log2().clamp(-4.0, 4.0)
    } else {
        4.0
    };
    let hero_fill_ratio = if object_ids.is_some() {
        (foreground_px as f32) / (px_count as f32)
    } else {
        0.0
    };

    let mut issues = Vec::new();
    if luma_stdev < 0.005 {
        issues.push(format!("flat/blank frame (stdev={luma_stdev:.4})"));
    }
    if black_pct > 92.0 {
        issues.push(format!("underexposed/black frame ({black_pct:.1}% black)"));
    }
    if blown_pct > 45.0 {
        issues.push(format!(
            "overexposed/blown highlights ({blown_pct:.1}% blown)"
        ));
    }
    if object_ids.is_some() && foreground_px == 0 {
        issues.push("no foreground object visible in camera frustum".into());
    }
    if border_clipped_pixels > 0 {
        issues.push(format!(
            "subject clipped at viewport border ({border_clipped_pixels} px)"
        ));
    }

    let passed = issues.is_empty();
    let frame_hash = format!("{fnv:016x}");
    let summary_line = format!(
        "{} {}x{} Y=[{:.2},{:.2},{:.2}] sd={:.3} blk={:.1}% bln={:.1}% ev={:+.2} fill={:.1}% clip={} objs={} hash={}",
        if passed { "OK" } else { "WARN" },
        width,
        height,
        luma_p05,
        luma_p50,
        luma_p95,
        luma_stdev,
        black_pct,
        blown_pct,
        suggested_ev_delta,
        hero_fill_ratio * 100.0,
        border_clipped_pixels,
        visible_objects.len(),
        frame_hash,
    );

    RenderFrameAudit {
        width,
        height,
        luma_p05,
        luma_p50,
        luma_p95,
        luma_stdev,
        black_pct,
        blown_pct,
        suggested_ev_delta,
        visible_objects,
        hero_fill_ratio,
        border_clipped_pixels,
        frame_hash,
        passed,
        issues,
        summary_line,
    }
}

/// Khronos PBR Neutral analytical tone mapper (exact reference parity, hue-preserving, LUT-free).
pub fn tonemap_pbr_neutral(rgb: [f32; 3]) -> [f32; 3] {
    let mut c = [rgb[0].max(0.0), rgb[1].max(0.0), rgb[2].max(0.0)];
    let start_compression: f32 = 0.8 - 0.04;
    let desaturation: f32 = 0.15;

    let x = c[0].min(c[1]).min(c[2]);
    let offset = if x < 0.08 { x - 6.25 * x * x } else { 0.04 };
    c[0] -= offset;
    c[1] -= offset;
    c[2] -= offset;

    let peak = c[0].max(c[1]).max(c[2]);
    if peak < start_compression {
        return c;
    }

    let d = 1.0 - start_compression;
    let new_peak = 1.0 - d * d / (peak + d - start_compression);
    let scale = new_peak / peak;
    c[0] *= scale;
    c[1] *= scale;
    c[2] *= scale;

    let g = 1.0 - 1.0 / (desaturation * (peak - new_peak) + 1.0);
    [
        c[0] + (new_peak - c[0]) * g,
        c[1] + (new_peak - c[1]) * g,
        c[2] + (new_peak - c[2]) * g,
    ]
}

/// EaryChow analytical AgX tone mapper (LUT-free, smooth highlight desaturation roll-off).
pub fn tonemap_agx(rgb: [f32; 3], punchy: bool) -> [f32; 3] {
    let r = rgb[0].max(1e-10);
    let g = rgb[1].max(1e-10);
    let b = rgb[2].max(1e-10);

    // AgX inset matrix (linear sRGB -> AgX working space)
    let mut v = [
        0.84247906 * r + 0.07843360 * g + 0.07922375 * b,
        0.04232824 * r + 0.87846864 * g + 0.07916613 * b,
        0.04237565 * r + 0.07843360 * g + 0.87914297 * b,
    ];

    const MIN_EV: f32 = -12.47393;
    const MAX_EV: f32 = 4.026069;
    for ch in &mut v {
        let logv = ch.max(1e-10).log2().clamp(MIN_EV, MAX_EV);
        let x = (logv - MIN_EV) / (MAX_EV - MIN_EV);
        let x2 = x * x;
        let x4 = x2 * x2;
        *ch = (15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x
            + 0.4298 * x2
            + 0.1191 * x
            - 0.00232)
            .clamp(0.0, 1.0);
    }

    // AgX outset matrix (AgX working space -> display sRGB)
    let mut out = [
        1.19687900 * v[0] - 0.09802088 * v[1] - 0.09902974 * v[2],
        -0.05289685 * v[0] + 1.15190313 * v[1] - 0.09896118 * v[2],
        -0.05297163 * v[0] - 0.09804345 * v[1] + 1.15107367 * v[2],
    ];
    for ch in &mut out {
        *ch = ch.clamp(0.0, 1.0);
    }
    if punchy {
        let luma = 0.2126 * out[0] + 0.7152 * out[1] + 0.0722 * out[2];
        for ch in &mut out {
            let p = ch.powf(1.35);
            *ch = (luma + 1.4 * (p - luma)).clamp(0.0, 1.0);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_qa_audits_clean_framed_subject_vs_blank_and_border_clipped() {
        let (w, h) = (32u32, 32u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        let mut oids = vec![0u32; (w * h) as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let idx = y * w as usize + x;
                let off = idx * 4;
                let inside = (8..24).contains(&x) && (8..24).contains(&y);
                if inside {
                    rgba[off..off + 4].copy_from_slice(&[200, 150, 120, 255]);
                    oids[idx] = 1;
                } else {
                    rgba[off..off + 4].copy_from_slice(&[60, 70, 90, 255]);
                }
            }
        }
        let ok = audit_rendered_frame(&rgba, Some(&oids), w, h);
        assert!(ok.passed, "expected framed subject pass: {ok:?}");
        assert_eq!(ok.border_clipped_pixels, 0);
        assert_eq!(ok.visible_objects.get(&1), Some(&256));
        assert!(ok.summary_line.starts_with("OK 32x32"));

        // Border clipping must be detected
        oids[0] = 1;
        let clipped = audit_rendered_frame(&rgba, Some(&oids), w, h);
        assert!(!clipped.passed);
        assert_eq!(clipped.border_clipped_pixels, 1);

        // Blank frame must fail
        let blank = vec![0u8; (w * h * 4) as usize];
        let blank_rep = audit_rendered_frame(&blank, None, w, h);
        assert!(!blank_rep.passed);
    }

    #[test]
    fn analytical_tonemappers_are_monotonic_and_bounded() {
        let low = tonemap_pbr_neutral([0.2, 0.4, 0.6]);
        let high = tonemap_pbr_neutral([5.0, 10.0, 20.0]);
        for k in 0..3 {
            assert!(low[k] >= 0.0 && low[k] <= 1.0);
            assert!(high[k] >= low[k] && high[k] <= 1.0);
        }
        let agx_base = tonemap_agx([1.5, 0.8, 0.2], false);
        let agx_punch = tonemap_agx([1.5, 0.8, 0.2], true);
        for k in 0..3 {
            assert!(agx_base[k].is_finite() && (0.0..=1.0).contains(&agx_base[k]));
            assert!(agx_punch[k].is_finite() && (0.0..=1.0).contains(&agx_punch[k]));
        }
    }
}
