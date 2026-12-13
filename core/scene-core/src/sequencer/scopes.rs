//! VSE real-time video scopes (`scene_core::sequencer::scopes`, K-CMP15).
//!
//! Pure functions over a preview `FloatImage`: luma waveform
//! (per-column 256-bin luma histograms), RGB parade (per-channel
//! 256-bin histograms), vectorscope (64×64 Cb/Cr density, BT.601),
//! per-channel statistics, over/underexposed zebra counts, safe-area
//! geometry, and small grayscale/tinted scope renders for UI
//! previews. Luma uses BT.709 coefficients; parade/waveform bins
//! quantize `round(clamp(v,0,1)*255)`.

use crate::compositor::FloatImage;
use serde::{Deserialize, Serialize};

pub const SCOPE_BINS: usize = 256;
pub const VECTOR_BINS: usize = 64;
/// Luma at/above this counts as overexposed (zebra).
pub const OVEREXPOSED_LUMA: f32 = 0.99;
/// Luma at/below this counts as underexposed (zebra).
pub const UNDEREXPOSED_LUMA: f32 = 0.01;

/// BT.709 luma of a pixel.
pub fn bt709_luma(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// BT.601 luma (vectorscope reference).
fn bt601_luma(r: f32, g: f32, b: f32) -> f32 {
    0.299 * r + 0.587 * g + 0.114 * b
}

fn bin256(v: f32) -> usize {
    (v.clamp(0.0, 1.0) * 255.0).round() as usize
}

/// Per-channel min/max/mean statistics (K-CMP15).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelStats {
    pub min: f32,
    pub max: f32,
    pub mean: f32,
}

/// Full scope analysis of one frame (K-CMP15).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeData {
    /// Per-column luma histograms: `waveform[x][bin]`, width = image width.
    pub waveform: Vec<Vec<u32>>,
    /// RGB parade histograms: `parade[channel][bin]`, 3×256.
    pub parade: Vec<Vec<u32>>,
    /// Vectorscope density, row-major 64×64 (y down).
    pub vectorscope: Vec<u32>,
    pub channel_stats: [ChannelStats; 3],
    pub luma_min: f32,
    pub luma_max: f32,
    pub luma_mean: f32,
    pub overexposed: u32,
    pub underexposed: u32,
    pub pixel_count: u32,
}

/// Analyzes a frame into all scope data (K-CMP15).
pub fn analyze_scopes(img: &FloatImage) -> ScopeData {
    let w = img.width as usize;
    let mut waveform = vec![vec![0u32; SCOPE_BINS]; w];
    let mut parade = vec![vec![0u32; SCOPE_BINS]; 3];
    let mut vectorscope = vec![0u32; VECTOR_BINS * VECTOR_BINS];
    let mut mins = [f32::INFINITY; 3];
    let mut maxs = [f32::NEG_INFINITY; 3];
    let mut sums = [0.0f64; 3];
    let (mut luma_min, mut luma_max, mut luma_sum) = (f32::INFINITY, f32::NEG_INFINITY, 0.0f64);
    let (mut over, mut under) = (0u32, 0u32);
    let mut count = 0u64;
    for y in 0..img.height as usize {
        for x in 0..w {
            let i = (y * w + x) * 4;
            let (r, g, b) = (img.data[i], img.data[i + 1], img.data[i + 2]);
            let luma = bt709_luma(r, g, b);
            waveform[x][bin256(luma)] += 1;
            for (ch, v) in [r, g, b].iter().enumerate() {
                parade[ch][bin256(*v)] += 1;
                mins[ch] = mins[ch].min(*v);
                maxs[ch] = maxs[ch].max(*v);
                sums[ch] += *v as f64;
            }
            let y601 = bt601_luma(r, g, b);
            let u = 0.492 * (b - y601);
            let v = 0.877 * (r - y601);
            let gx = ((u + 0.5) * 63.0).round().clamp(0.0, 63.0) as usize;
            let gy = 63 - ((v + 0.5) * 63.0).round().clamp(0.0, 63.0) as usize;
            vectorscope[gy * VECTOR_BINS + gx] += 1;
            luma_min = luma_min.min(luma);
            luma_max = luma_max.max(luma);
            luma_sum += luma as f64;
            if luma >= OVEREXPOSED_LUMA {
                over += 1;
            }
            if luma <= UNDEREXPOSED_LUMA {
                under += 1;
            }
            count += 1;
        }
    }
    let n = count.max(1) as f64;
    let channel_stats = [
        ChannelStats {
            min: if count == 0 { 0.0 } else { mins[0] },
            max: if count == 0 { 0.0 } else { maxs[0] },
            mean: (sums[0] / n) as f32,
        },
        ChannelStats {
            min: if count == 0 { 0.0 } else { mins[1] },
            max: if count == 0 { 0.0 } else { maxs[1] },
            mean: (sums[1] / n) as f32,
        },
        ChannelStats {
            min: if count == 0 { 0.0 } else { mins[2] },
            max: if count == 0 { 0.0 } else { maxs[2] },
            mean: (sums[2] / n) as f32,
        },
    ];
    ScopeData {
        waveform,
        parade,
        vectorscope,
        channel_stats,
        luma_min: if count == 0 { 0.0 } else { luma_min },
        luma_max: if count == 0 { 0.0 } else { luma_max },
        luma_mean: (luma_sum / n) as f32,
        overexposed: over,
        underexposed: under,
        pixel_count: count as u32,
    }
}

/// Safe-area rectangles (K-CMP15): action-safe (90 %) and title-safe
/// (80 %) centered rects as `(x0, y0, x1, y1)` in pixels.
pub fn safe_area_rects(width: u32, height: u32) -> ([f32; 4], [f32; 4]) {
    let rect = |frac: f32| -> [f32; 4] {
        let mx = (1.0 - frac) * 0.5 * width as f32;
        let my = (1.0 - frac) * 0.5 * height as f32;
        [mx, my, width as f32 - mx, height as f32 - my]
    };
    (rect(0.9), rect(0.8))
}

/// Grayscale luma-waveform render: `width = image width`,
/// `height = 256` (bin 255 at top), intensity normalized per column.
pub fn render_waveform(img: &FloatImage) -> FloatImage {
    let data = analyze_scopes(img);
    let h = SCOPE_BINS as u32;
    let mut out = vec![0.0f32; (img.width as usize) * h as usize * 4];
    for (x, col) in data.waveform.iter().enumerate() {
        let max = col.iter().copied().max().unwrap_or(0).max(1) as f32;
        for bin in 0..SCOPE_BINS {
            let y = SCOPE_BINS - 1 - bin;
            let v = col[bin] as f32 / max;
            let i = (y * img.width as usize + x) * 4;
            out[i] = v;
            out[i + 1] = v;
            out[i + 2] = v;
            out[i + 3] = 1.0;
        }
    }
    FloatImage {
        width: img.width,
        height: h,
        data: out,
    }
}

/// Tinted RGB parade render: three 256-wide panels side by side,
/// grayscale intensity tinted by channel, `height = 256`.
pub fn render_parade(img: &FloatImage) -> FloatImage {
    let data = analyze_scopes(img);
    let h = SCOPE_BINS as u32;
    let width = (SCOPE_BINS * 3) as u32;
    let mut out = vec![0.0f32; (width as usize) * h as usize * 4];
    let global_max = data
        .parade
        .iter()
        .flat_map(|c| c.iter().copied())
        .max()
        .unwrap_or(0)
        .max(1) as f32;
    for (ch, hist) in data.parade.iter().enumerate() {
        for bin in 0..SCOPE_BINS {
            let y = SCOPE_BINS - 1 - bin;
            let v = hist[bin] as f32 / global_max;
            for xx in ch * SCOPE_BINS..(ch + 1) * SCOPE_BINS {
                let i = (y * width as usize + xx) * 4;
                out[i + ch] = v;
                out[i + 3] = 1.0;
            }
        }
    }
    FloatImage {
        width,
        height: h,
        data: out,
    }
}

/// Grayscale vectorscope render (64×64, density-normalized).
pub fn render_vectorscope(img: &FloatImage) -> FloatImage {
    let data = analyze_scopes(img);
    let max = data.vectorscope.iter().copied().max().unwrap_or(0).max(1) as f32;
    let mut out = vec![0.0f32; VECTOR_BINS * VECTOR_BINS * 4];
    for (i, &c) in data.vectorscope.iter().enumerate() {
        let v = c as f32 / max;
        out[i * 4] = v;
        out[i * 4 + 1] = v;
        out[i * 4 + 2] = v;
        out[i * 4 + 3] = 1.0;
    }
    FloatImage {
        width: VECTOR_BINS as u32,
        height: VECTOR_BINS as u32,
        data: out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(pixels: &[[f32; 4]]) -> FloatImage {
        FloatImage {
            width: pixels.len() as u32,
            height: 1,
            data: pixels.iter().flatten().copied().collect(),
        }
    }

    #[test]
    fn scopes_analytic_red_blue() {
        let img = px(&[[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]]);
        let s = analyze_scopes(&img);
        assert_eq!(s.pixel_count, 2);
        // Parade: R bin255 + bin0; B bin255 (px1) + bin0 (px0).
        assert_eq!(s.parade[0][255], 1);
        assert_eq!(s.parade[0][0], 1);
        assert_eq!(s.parade[2][255], 1);
        assert_eq!(s.parade[2][0], 1);
        assert_eq!(s.parade[1][0], 2);
        // Stats.
        assert_eq!(s.channel_stats[0].min, 0.0);
        assert_eq!(s.channel_stats[0].max, 1.0);
        assert!((s.channel_stats[0].mean - 0.5).abs() < 1e-6);
        // Waveform: red luma 0.2126 -> bin 54; blue 0.0722 -> bin 18.
        assert_eq!(s.waveform[0][54], 1, "red luma bin");
        assert_eq!(s.waveform[1][18], 1, "blue luma bin");
        // Vectorscope totals equal pixel count; red lands at (22, 0).
        assert_eq!(s.vectorscope.iter().sum::<u32>(), 2);
        assert_eq!(s.vectorscope[22], 1, "red at gx=22, gy=0");
        assert_eq!((s.overexposed, s.underexposed), (0, 0));
    }

    #[test]
    fn zebra_and_renders() {
        let white = px(&[[1.0, 1.0, 1.0, 1.0]]);
        let s = analyze_scopes(&white);
        assert_eq!(s.overexposed, 1);
        assert_eq!(s.underexposed, 0);
        assert!((s.luma_mean - 1.0).abs() < 1e-6);
        let black = px(&[[0.0, 0.0, 0.0, 1.0]]);
        let s = analyze_scopes(&black);
        assert_eq!(s.underexposed, 1);

        let wave = render_waveform(&px(&[[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]]));
        assert_eq!((wave.width, wave.height), (2, 256));
        // bin 54 (row 201) col 0 is the column max -> intensity 1.
        let i = (201 * 2) * 4;
        assert!((wave.data[i] - 1.0).abs() < 1e-6, "waveform peak {}", wave.data[i]);
        let parade = render_parade(&white);
        assert_eq!((parade.width, parade.height), (768, 256));
        let vec = render_vectorscope(&white);
        assert_eq!((vec.width, vec.height), (64, 64));
        assert_eq!(vec.data.len(), 64 * 64 * 4);
    }

    #[test]
    fn safe_areas_geometry() {
        let (action, title) = safe_area_rects(100, 100);
        for (got, want) in action.iter().zip([5.0, 5.0, 95.0, 95.0]) {
            assert!((got - want).abs() < 1e-4, "action safe {got} != {want}");
        }
        for (got, want) in title.iter().zip([10.0, 10.0, 90.0, 90.0]) {
            assert!((got - want).abs() < 1e-4, "title safe {got} != {want}");
        }
    }
}
