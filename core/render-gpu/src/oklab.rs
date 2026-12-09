//! Perceptual OKLab & OKLCh color space conversions, gamut mapping, lightness shifting,
//! and hue-weighted palette matching with shade-family guard (Björn Ottosson, 2020).
//!
//! Shared foundation used by Pilar 1 (`raster_vectorize`), Pilar 2 (`NprV3` G-buffer outline
//! / medoid resolve), Pilar 4 (single-pass `PaletteSwap`), and Pilar 7A (visual search).

/// Perceptual color in OKLab coordinates (`l` in `0..=1`, `a`/`b` chromaticity axes).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Oklab {
    pub l: f32,
    pub a: f32,
    pub b: f32,
}

impl Oklab {
    #[inline]
    pub const fn new(l: f32, a: f32, b: f32) -> Self {
        Self { l, a, b }
    }

    #[inline]
    pub fn chroma(self) -> f32 {
        (self.a * self.a + self.b * self.b).sqrt()
    }
}

/// Converts an 8-bit sRGB channel `0..=255` to linear light `[0.0, 1.0]`.
#[inline]
pub fn srgb_u8_to_linear(u: u8) -> f32 {
    let c = u as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Converts a linear light channel to an 8-bit sRGB integer `0..=255`.
#[inline]
pub fn linear_to_srgb_u8(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let v = if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (255.0 * v).round().clamp(0.0, 255.0) as u8
}

/// Converts non-negative linear RGB `[r, g, b]` into OKLab (Ottosson 2020 matrices).
#[inline]
pub fn linear_rgb_to_oklab(r: f32, g: f32, b: f32) -> Oklab {
    let r = r.max(0.0);
    let g = g.max(0.0);
    let b = b.max(0.0);

    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();

    Oklab {
        l: 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        a: 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        b: 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    }
}

/// Converts 8-bit sRGB `[r, g, b]` into OKLab.
#[inline]
pub fn srgb_u8_to_oklab(rgb: [u8; 3]) -> Oklab {
    linear_rgb_to_oklab(
        srgb_u8_to_linear(rgb[0]),
        srgb_u8_to_linear(rgb[1]),
        srgb_u8_to_linear(rgb[2]),
    )
}

/// Converts OKLab back into unconstrained linear RGB `[r, g, b]`.
#[inline]
pub fn oklab_to_linear_rgb(lab: Oklab) -> [f32; 3] {
    let l_ = lab.l + 0.3963377774 * lab.a + 0.2158037573 * lab.b;
    let m_ = lab.l - 0.1055613458 * lab.a - 0.0638541728 * lab.b;
    let s_ = lab.l - 0.0894841775 * lab.a - 1.2914855480 * lab.b;

    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;

    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ]
}

/// Converts OKLab to clamped 8-bit sRGB `[r, g, b]`.
#[inline]
pub fn oklab_to_srgb_u8(lab: Oklab) -> [u8; 3] {
    let lin = oklab_to_linear_rgb(lab);
    [
        linear_to_srgb_u8(lin[0]),
        linear_to_srgb_u8(lin[1]),
        linear_to_srgb_u8(lin[2]),
    ]
}

/// Returns true if linear RGB of `lab` stays inside `[-1e-4, 1.0 + 1e-4]`.
#[inline]
pub fn in_srgb_gamut(lab: Oklab) -> bool {
    const EPS: f32 = 1e-4;
    let lin = oklab_to_linear_rgb(lab);
    lin[0] >= -EPS
        && lin[0] <= 1.0 + EPS
        && lin[1] >= -EPS
        && lin[1] <= 1.0 + EPS
        && lin[2] >= -EPS
        && lin[2] <= 1.0 + EPS
}

/// Projects `lab` back inside the sRGB gamut via 16-iteration chroma bisection, preserving hue & lightness.
pub fn clamp_oklab_to_gamut(mut lab: Oklab) -> Oklab {
    lab.l = lab.l.clamp(0.0, 1.0);
    if in_srgb_gamut(lab) {
        return lab;
    }
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        let cand = Oklab::new(lab.l, lab.a * mid, lab.b * mid);
        if in_srgb_gamut(cand) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Oklab::new(lab.l, lab.a * lo, lab.b * lo)
}

/// Converts OKLab to sRGB with chroma-bisection gamut mapping (prevents hue clipping).
#[inline]
pub fn oklab_to_gamut_srgb_u8(lab: Oklab) -> [u8; 3] {
    oklab_to_srgb_u8(clamp_oklab_to_gamut(lab))
}

/// Shifts OKLab lightness by `amount` (`-1.0..=1.0`) while preserving hue via gamut bisection.
pub fn shift_oklab_lightness(lab: Oklab, amount: f32) -> Oklab {
    let amt = amount.clamp(-1.0, 1.0);
    let l_prime = if amt < 0.0 {
        lab.l * (1.0 + amt)
    } else {
        lab.l + (1.0 - lab.l) * amt
    }
    .clamp(0.0, 1.0);
    clamp_oklab_to_gamut(Oklab::new(l_prime, lab.a, lab.b))
}

/// Shifts 8-bit sRGB lightness cleanly in perceptual OKLab (`amount in [-1.0, 1.0]`).
pub fn shift_lightness(rgb: [u8; 3], amount: f32) -> [u8; 3] {
    let lab = srgb_u8_to_oklab(rgb);
    oklab_to_srgb_u8(shift_oklab_lightness(lab, amount))
}

/// Formats `[r, g, b]` as `#RRGGBB`.
#[inline]
pub fn rgb_to_hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

/// Squared Euclidean OKLab perceptual distance.
#[inline]
pub fn oklab_dist_sq(x: Oklab, y: Oklab) -> f32 {
    let dl = x.l - y.l;
    let da = x.a - y.a;
    let db = x.b - y.b;
    dl * dl + da * da + db * db
}

/// Euclidean OKLab perceptual distance.
#[inline]
pub fn oklab_dist(x: Oklab, y: Oklab) -> f32 {
    oklab_dist_sq(x, y).sqrt()
}

/// OKLCh hue-weighted distance metric (`w_L=1, w_C=1, w_H=2`).
#[inline]
pub fn oklab_hue_weighted_dist(x: Oklab, y: Oklab) -> f32 {
    let dl = x.l - y.l;
    let da = x.a - y.a;
    let db = x.b - y.b;
    let c1 = x.chroma();
    let c2 = y.chroma();
    let dc = c1 - c2;
    let dh_sq = (da * da + db * db - dc * dc).max(0.0);
    (dl * dl + dc * dc + 4.0 * dh_sq).sqrt()
}

/// Angular hue difference in degrees `[0.0, 180.0]`.
#[inline]
pub fn hue_diff_deg(x: Oklab, y: Oklab) -> f32 {
    let h1 = x.b.atan2(x.a);
    let h2 = y.b.atan2(y.a);
    let mut diff = (h1 - h2).abs().to_degrees();
    if diff > 180.0 {
        diff = 360.0 - diff;
    }
    diff
}

/// Finds the best palette index using OKLCh hue-weighted distance plus the shade-family guard:
/// when both query & best match are chromatic (`C >= 0.04`) and differ in hue by `> 20°`,
/// prefers an alternate palette entry in the same hue family (`<= 20°`, `C in [0.5 C_q, 2.0 C_q]`, `|dL| <= 0.20`).
pub fn closest_palette_with_shade_guard(query: Oklab, palette: &[Oklab]) -> Option<usize> {
    if palette.is_empty() {
        return None;
    }
    let mut best_idx = 0usize;
    let mut best_d = f32::INFINITY;
    for (i, &cand) in palette.iter().enumerate() {
        let d = oklab_hue_weighted_dist(query, cand);
        if d < best_d {
            best_d = d;
            best_idx = i;
        }
    }

    let cq = query.chroma();
    let cb = palette[best_idx].chroma();
    if cq >= 0.04 && cb >= 0.04 && hue_diff_deg(query, palette[best_idx]) > 20.0 {
        let mut alt_idx: Option<usize> = None;
        let mut alt_dl = f32::INFINITY;
        for (i, &cand) in palette.iter().enumerate() {
            let cc = cand.chroma();
            let dl = (query.l - cand.l).abs();
            if cc >= cq * 0.5
                && cc <= cq * 2.0
                && hue_diff_deg(query, cand) <= 20.0
                && dl <= 0.20
                && dl < alt_dl
            {
                alt_dl = dl;
                alt_idx = Some(i);
            }
        }
        if let Some(idx) = alt_idx {
            return Some(idx);
        }
    }

    Some(best_idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oklab_srgb_roundtrip_stays_within_one_8bit_level() {
        let samples = [
            [0, 0, 0],
            [255, 255, 255],
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [244, 198, 165], // skin tone
            [56, 189, 248],  // cyan accent
            [128, 128, 128],
            [220, 48, 92],
        ];
        for rgb in samples {
            let lab = srgb_u8_to_oklab(rgb);
            let back = oklab_to_gamut_srgb_u8(lab);
            for ch in 0..3 {
                let diff = (rgb[ch] as i32 - back[ch] as i32).abs();
                assert!(
                    diff <= 1,
                    "roundtrip mismatch for {:?}: got {:?}",
                    rgb,
                    back
                );
            }
        }
    }

    #[test]
    fn shift_lightness_preserves_hue_and_stays_in_gamut() {
        let base = [235, 92, 68];
        let dark = shift_lightness(base, -0.50);
        let light = shift_lightness(base, 0.45);
        let lab_base = srgb_u8_to_oklab(base);
        let lab_dark = srgb_u8_to_oklab(dark);
        let lab_light = srgb_u8_to_oklab(light);
        assert!(lab_dark.l < lab_base.l);
        assert!(lab_light.l > lab_base.l);
        assert!(hue_diff_deg(lab_base, lab_dark) < 6.0);
        assert!(hue_diff_deg(lab_base, lab_light) < 6.0);
    }

    #[test]
    fn shade_family_guard_prefers_matching_hue_family_over_close_foreign_hue() {
        let query_dark_cyan = srgb_u8_to_oklab([22, 120, 145]);
        let wrong_hue_dark_purple = srgb_u8_to_oklab([78, 86, 128]);
        let same_hue_bright_cyan = srgb_u8_to_oklab([44, 168, 196]);
        let palette = [wrong_hue_dark_purple, same_hue_bright_cyan];
        let picked = closest_palette_with_shade_guard(query_dark_cyan, &palette);
        assert_eq!(
            picked,
            Some(1),
            "shade guard should pick same hue-family cyan"
        );
    }
}
