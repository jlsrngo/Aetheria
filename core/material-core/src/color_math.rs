//! OKLab / perceptual OKLCh HSL color adjustment and highpass space transforms (`color_math.rs`).
//!
//! Adapted from TextureCraft `crates/core/src/{oklab.rs, highpass_space.rs}`
//! (Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0).
//! Pure CPU, deterministic, `#![forbid(unsafe_code)]`, Edition 2021 / MSRV 1.82, WASM-safe.

use crate::bake::linear_to_srgb;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[inline]
fn srgb_to_linear_c(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Converts linear Rec.709 RGB `[r, g, b]` into OKLab `[L, a, b]`.
#[inline]
pub fn oklab_from_linear(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb;
    let l = (0.41222146 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
    let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
    [
        0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
        1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
        0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
    ]
}

/// Converts OKLab `[L, a, b]` back into linear Rec.709 RGB `[r, g, b]`.
#[inline]
pub fn oklab_to_linear(lab: [f32; 3]) -> [f32; 3] {
    let [big_l, a, b] = lab;
    let l = (big_l + 0.39633778 * a + 0.21580376 * b).powi(3);
    let m = (big_l - 0.105561346 * a - 0.06385417 * b).powi(3);
    let s = (big_l - 0.08948418 * a - 1.2914855 * b).powi(3);
    [
        4.0767417 * l - 3.3077116 * m + 0.23096994 * s,
        -1.268438 * l + 2.6097574 * m - 0.34131938 * s,
        -0.0041960863 * l - 0.7034186 * m + 1.7076147 * s,
    ]
}

/// Smoothly shifts unit-range lightness `x` by `amount` (`-1.0..=1.0`).
#[inline]
pub fn shift_unit(x: f32, amount: f32) -> f32 {
    let a = amount.clamp(-1.0, 1.0);
    if a >= 0.0 {
        x + (1.0 - x) * a
    } else {
        x * (1.0 + a)
    }
}

/// Perceptual OKLCh HSL adjustment operating directly on linear Rec.709 RGB (`hue` in turns `-0.5..=0.5`,
/// `sat` and `light` in `-1.0..=1.0`).
#[inline]
pub fn perceptive_hsl_adjust(rgb: [f32; 3], hue: f32, sat: f32, light: f32) -> [f32; 3] {
    let clamped = [
        rgb[0].clamp(0.0, 1.0),
        rgb[1].clamp(0.0, 1.0),
        rgb[2].clamp(0.0, 1.0),
    ];
    let [l, a, b] = oklab_from_linear(clamped);
    let (sin_h, cos_h) = (hue * TAU).sin_cos();
    let chroma = 1.0 + sat.clamp(-1.0, 1.0);
    let a2 = (a * cos_h - b * sin_h) * chroma;
    let b2 = (a * sin_h + b * cos_h) * chroma;
    let l2 = shift_unit(l.clamp(0.0, 1.0), light);
    let out = oklab_to_linear([l2, a2, b2]);
    [
        out[0].clamp(0.0, 1.0),
        out[1].clamp(0.0, 1.0),
        out[2].clamp(0.0, 1.0),
    ]
}

/// Working-space transfer mode used around high-pass filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HighpassSpace {
    #[default]
    Working,
    SrgbFromLinear,
    SrgbFromAcescg,
}

const AP1_TO_REC709: [[f32; 3]; 3] = [
    [1.70505, -0.62179, -0.08326],
    [-0.13026, 1.14080, -0.01055],
    [-0.02400, -0.12897, 1.15297],
];

const REC709_TO_AP1: [[f32; 3]; 3] = [
    [0.61310, 0.33952, 0.04737],
    [0.07019, 0.91635, 0.01345],
    [0.02062, 0.10957, 0.86981],
];

#[inline]
fn mul3x3(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// Converts working RGB into perceptual `HighpassSpace` prior to blur subtraction.
#[inline]
pub fn to_highpass_space(rgb: [f32; 3], space: HighpassSpace) -> [f32; 3] {
    match space {
        HighpassSpace::Working => rgb,
        HighpassSpace::SrgbFromLinear => [
            linear_to_srgb(rgb[0]),
            linear_to_srgb(rgb[1]),
            linear_to_srgb(rgb[2]),
        ],
        HighpassSpace::SrgbFromAcescg => {
            let rec = mul3x3(&AP1_TO_REC709, rgb);
            [
                linear_to_srgb(rec[0]),
                linear_to_srgb(rec[1]),
                linear_to_srgb(rec[2]),
            ]
        }
    }
}

/// Converts back from `HighpassSpace` to the working linear RGB space.
#[inline]
pub fn from_highpass_space(rgb: [f32; 3], space: HighpassSpace) -> [f32; 3] {
    match space {
        HighpassSpace::Working => rgb,
        HighpassSpace::SrgbFromLinear => [
            srgb_to_linear_c(rgb[0]),
            srgb_to_linear_c(rgb[1]),
            srgb_to_linear_c(rgb[2]),
        ],
        HighpassSpace::SrgbFromAcescg => {
            let lin = [
                srgb_to_linear_c(rgb[0]),
                srgb_to_linear_c(rgb[1]),
                srgb_to_linear_c(rgb[2]),
            ];
            mul3x3(&REC709_TO_AP1, lin)
        }
    }
}
