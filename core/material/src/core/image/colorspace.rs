//! Color spaces (`Srgb`, `LinearRec709`, `AcesCg`, `Aces2065`), Bradford adaptation,
//! and 12-bit sRGB transfer LUT (`colorspace.rs`).
//!
//! Adapted from TextureCraft `crates/texel/src/{colorspace.rs, lib.rs}`
//! (Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0).
//! Pure CPU, deterministic, `#![forbid(unsafe_code)]`, Edition 2021 / MSRV 1.82, WASM-safe.

use crate::bake::linear_to_srgb;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorSpace {
    Srgb,
    #[default]
    LinearRec709,
    AcesCg,
    Aces2065,
}

type Mat3f64 = [[f64; 3]; 3];

const D65: [f64; 2] = [0.3127, 0.3290];
const D60_ACES: [f64; 2] = [0.32168, 0.33767];

const REC709_PRIMARIES: ([f64; 2], [f64; 2], [f64; 2], [f64; 2]) =
    ([0.640, 0.330], [0.300, 0.600], [0.150, 0.060], D65);
const AP1_PRIMARIES: ([f64; 2], [f64; 2], [f64; 2], [f64; 2]) =
    ([0.713, 0.293], [0.165, 0.830], [0.128, 0.044], D60_ACES);
const AP0_PRIMARIES: ([f64; 2], [f64; 2], [f64; 2], [f64; 2]) =
    ([0.7347, 0.2653], [0.0, 1.0], [0.0001, -0.0770], D60_ACES);

const BRADFORD: Mat3f64 = [
    [0.8951, 0.2664, -0.1614],
    [-0.7502, 1.7135, 0.0367],
    [0.0389, -0.0685, 1.0296],
];

#[inline]
fn mul3(m: &Mat3f64, v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn mat_mul(a: &Mat3f64, b: &Mat3f64) -> Mat3f64 {
    let mut o = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            o[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    o
}

fn mat_inv(m: &Mat3f64) -> Mat3f64 {
    let c00 = m[1][1] * m[2][2] - m[1][2] * m[2][1];
    let c01 = -(m[1][0] * m[2][2] - m[1][2] * m[2][0]);
    let c02 = m[1][0] * m[2][1] - m[1][1] * m[2][0];
    let c10 = -(m[0][1] * m[2][2] - m[0][2] * m[2][1]);
    let c11 = m[0][0] * m[2][2] - m[0][2] * m[2][0];
    let c12 = -(m[0][0] * m[2][1] - m[0][1] * m[2][0]);
    let c20 = m[0][1] * m[1][2] - m[0][2] * m[1][1];
    let c21 = -(m[0][0] * m[1][2] - m[0][2] * m[1][0]);
    let c22 = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    let det = m[0][0] * c00 + m[0][1] * c01 + m[0][2] * c02;
    let inv = if det.abs() > 1e-18 { 1.0 / det } else { 1.0 };
    [
        [c00 * inv, c10 * inv, c20 * inv],
        [c01 * inv, c11 * inv, c21 * inv],
        [c02 * inv, c12 * inv, c22 * inv],
    ]
}

#[inline]
fn xy_to_xyz(xy: [f64; 2]) -> [f64; 3] {
    [xy[0] / xy[1], 1.0, (1.0 - xy[0] - xy[1]) / xy[1]]
}

fn rgb_to_xyz_matrix(prim: ([f64; 2], [f64; 2], [f64; 2], [f64; 2])) -> Mat3f64 {
    let xr = xy_to_xyz(prim.0);
    let xg = xy_to_xyz(prim.1);
    let xb = xy_to_xyz(prim.2);
    let w = xy_to_xyz(prim.3);
    let p = [
        [xr[0], xg[0], xb[0]],
        [xr[1], xg[1], xb[1]],
        [xr[2], xg[2], xb[2]],
    ];
    let s = mul3(&mat_inv(&p), w);
    [
        [p[0][0] * s[0], p[0][1] * s[1], p[0][2] * s[2]],
        [p[1][0] * s[0], p[1][1] * s[1], p[1][2] * s[2]],
        [p[2][0] * s[0], p[2][1] * s[1], p[2][2] * s[2]],
    ]
}

fn bradford_adapt(src_w: [f64; 2], dst_w: [f64; 2]) -> Mat3f64 {
    if (src_w[0] - dst_w[0]).abs() < 1e-12 && (src_w[1] - dst_w[1]).abs() < 1e-12 {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let b_inv = mat_inv(&BRADFORD);
    let src_cone = mul3(&BRADFORD, xy_to_xyz(src_w));
    let dst_cone = mul3(&BRADFORD, xy_to_xyz(dst_w));
    let diag = [
        [dst_cone[0] / src_cone[0], 0.0, 0.0],
        [0.0, dst_cone[1] / src_cone[1], 0.0],
        [0.0, 0.0, dst_cone[2] / src_cone[2]],
    ];
    mat_mul(&b_inv, &mat_mul(&diag, &BRADFORD))
}

fn linear_conversion_matrix(from: ColorSpace, to: ColorSpace) -> Mat3f64 {
    let (p_from, p_to) = match (from, to) {
        (ColorSpace::Srgb | ColorSpace::LinearRec709, ColorSpace::AcesCg) => {
            (REC709_PRIMARIES, AP1_PRIMARIES)
        }
        (ColorSpace::Srgb | ColorSpace::LinearRec709, ColorSpace::Aces2065) => {
            (REC709_PRIMARIES, AP0_PRIMARIES)
        }
        (ColorSpace::AcesCg, ColorSpace::Srgb | ColorSpace::LinearRec709) => {
            (AP1_PRIMARIES, REC709_PRIMARIES)
        }
        (ColorSpace::AcesCg, ColorSpace::Aces2065) => (AP1_PRIMARIES, AP0_PRIMARIES),
        (ColorSpace::Aces2065, ColorSpace::Srgb | ColorSpace::LinearRec709) => {
            (AP0_PRIMARIES, REC709_PRIMARIES)
        }
        (ColorSpace::Aces2065, ColorSpace::AcesCg) => (AP0_PRIMARIES, AP1_PRIMARIES),
        _ => return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };
    let m_from = rgb_to_xyz_matrix(p_from);
    let m_to_inv = mat_inv(&rgb_to_xyz_matrix(p_to));
    let adapt = bradford_adapt(p_from.3, p_to.3);
    mat_mul(&m_to_inv, &mat_mul(&adapt, &m_from))
}

#[inline]
fn srgb_to_linear_channel(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn mat_rec709_to_acescg() -> &'static Mat3f64 {
    static M: OnceLock<Mat3f64> = OnceLock::new();
    M.get_or_init(|| linear_conversion_matrix(ColorSpace::LinearRec709, ColorSpace::AcesCg))
}

fn mat_acescg_to_rec709() -> &'static Mat3f64 {
    static M: OnceLock<Mat3f64> = OnceLock::new();
    M.get_or_init(|| linear_conversion_matrix(ColorSpace::AcesCg, ColorSpace::LinearRec709))
}

fn mat_rec709_to_aces2065() -> &'static Mat3f64 {
    static M: OnceLock<Mat3f64> = OnceLock::new();
    M.get_or_init(|| linear_conversion_matrix(ColorSpace::LinearRec709, ColorSpace::Aces2065))
}

fn mat_aces2065_to_rec709() -> &'static Mat3f64 {
    static M: OnceLock<Mat3f64> = OnceLock::new();
    M.get_or_init(|| linear_conversion_matrix(ColorSpace::Aces2065, ColorSpace::LinearRec709))
}

fn mat_acescg_to_aces2065() -> &'static Mat3f64 {
    static M: OnceLock<Mat3f64> = OnceLock::new();
    M.get_or_init(|| linear_conversion_matrix(ColorSpace::AcesCg, ColorSpace::Aces2065))
}

fn mat_aces2065_to_acescg() -> &'static Mat3f64 {
    static M: OnceLock<Mat3f64> = OnceLock::new();
    M.get_or_init(|| linear_conversion_matrix(ColorSpace::Aces2065, ColorSpace::AcesCg))
}

/// Converts an `[r, g, b]` color from `from` color space to `to` color space with Bradford adaptation.
pub fn convert_rgb(rgb: [f32; 3], from: ColorSpace, to: ColorSpace) -> [f32; 3] {
    if from == to {
        return rgb;
    }
    let lin_src = match from {
        ColorSpace::Srgb => [
            srgb_to_linear_channel(rgb[0]),
            srgb_to_linear_channel(rgb[1]),
            srgb_to_linear_channel(rgb[2]),
        ],
        _ => rgb,
    };
    let src_l = match from {
        ColorSpace::Srgb => ColorSpace::LinearRec709,
        other => other,
    };
    let dst_l = match to {
        ColorSpace::Srgb => ColorSpace::LinearRec709,
        other => other,
    };
    let lin_dst = if src_l == dst_l {
        lin_src
    } else {
        let m = match (src_l, dst_l) {
            (ColorSpace::LinearRec709, ColorSpace::AcesCg) => mat_rec709_to_acescg(),
            (ColorSpace::AcesCg, ColorSpace::LinearRec709) => mat_acescg_to_rec709(),
            (ColorSpace::LinearRec709, ColorSpace::Aces2065) => mat_rec709_to_aces2065(),
            (ColorSpace::Aces2065, ColorSpace::LinearRec709) => mat_aces2065_to_rec709(),
            (ColorSpace::AcesCg, ColorSpace::Aces2065) => mat_acescg_to_aces2065(),
            _ => mat_aces2065_to_acescg(),
        };
        let v = mul3(m, [lin_src[0] as f64, lin_src[1] as f64, lin_src[2] as f64]);
        [v[0] as f32, v[1] as f32, v[2] as f32]
    };
    match to {
        ColorSpace::Srgb => [
            linear_to_srgb(lin_dst[0]),
            linear_to_srgb(lin_dst[1]),
            linear_to_srgb(lin_dst[2]),
        ],
        _ => lin_dst,
    }
}

/// 12-bit sRGB encoding lookup table (`u16 >> 4 -> u8`).
pub fn srgb_lut() -> &'static [u8; 4096] {
    static LUT: OnceLock<[u8; 4096]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut table = [0u8; 4096];
        for (i, slot) in table.iter_mut().enumerate() {
            let lin = (i as f32 + 0.5) / 4096.0;
            *slot = (linear_to_srgb(lin).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
        table
    })
}

/// Fast 12-bit LUT conversion from linear `u16` (`[0..=65535]`) to sRGB8 (`u8`).
#[inline]
pub fn u16_linear_to_srgb8(v: u16) -> u8 {
    srgb_lut()[(v >> 4) as usize]
}

impl ColorSpace {
    /// Canonical OCIO colorspace name for this space (render-side config, M36).
    pub fn ocio_name(&self) -> &'static str {
        match self {
            ColorSpace::Srgb => "srgb_texture",
            ColorSpace::LinearRec709 => "lin_rec709",
            ColorSpace::AcesCg => "acescg",
            ColorSpace::Aces2065 => "aces2065",
        }
    }

    /// Resolves an OCIO colorspace name (with common aliases) to a built-in space.
    pub fn from_ocio_name(name: &str) -> Option<ColorSpace> {
        match name.trim().to_ascii_lowercase().as_str() {
            "srgb" | "srgb_texture" | "texture" | "srgb_texture_paint" => Some(ColorSpace::Srgb),
            "linear" | "lin_rec709" | "rec709" | "linear_rec709" | "linear_srgb" => {
                Some(ColorSpace::LinearRec709)
            }
            "acescg" | "acg" | "ap1" | "aces_cg" => Some(ColorSpace::AcesCg),
            "aces2065" | "ap0" | "aces_2065" => Some(ColorSpace::Aces2065),
            _ => None,
        }
    }
}

#[cfg(test)]
mod ocio_name_tests {
    use super::*;

    #[test]
    fn ocio_names_roundtrip_with_aliases() {
        for cs in [
            ColorSpace::Srgb,
            ColorSpace::LinearRec709,
            ColorSpace::AcesCg,
            ColorSpace::Aces2065,
        ] {
            assert_eq!(ColorSpace::from_ocio_name(cs.ocio_name()), Some(cs));
        }
        assert_eq!(ColorSpace::from_ocio_name("ACEScg"), Some(ColorSpace::AcesCg));
        assert_eq!(ColorSpace::from_ocio_name(" linear "), Some(ColorSpace::LinearRec709));
        assert_eq!(ColorSpace::from_ocio_name("ap0"), Some(ColorSpace::Aces2065));
        assert_eq!(ColorSpace::from_ocio_name("unknown_space"), None);
        assert_eq!(ColorSpace::Srgb.ocio_name(), "srgb_texture");
    }
}
