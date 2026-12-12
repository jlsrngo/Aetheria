//! Per-channel, W3C non-separable, and tangent-space normal blend modes (`blend.rs`).
//!
//! Adapted from TextureCraft (`crates/core/src/blend.rs`), MIT OR Apache-2.0,
//! Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors.

use serde::{Deserialize, Serialize};

/// Complete 32-mode CPU compositing blend set operating on straight linear `0..1` values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    Passthrough,
    Disable,
    Replace,
    Multiply,
    Divide,
    InverseDivide,
    Darken,
    Lighten,
    LinearDodge,
    Subtract,
    InverseSubtract,
    Difference,
    Exclusion,
    SignedAddition,
    Overlay,
    Screen,
    LinearBurn,
    ColorBurn,
    ColorDodge,
    SoftLight,
    HardLight,
    VividLight,
    LinearLight,
    PinLight,
    Tint,
    Saturation,
    Hue,
    Color,
    Value,
    NormalMapCombine,
    NormalMapDetail,
    NormalMapInverseDetail,
}

impl BlendMode {
    /// Every mode in UI/menu grouping order; `None` indicates group separators.
    pub const MENU: [Option<BlendMode>; 39] = [
        Some(BlendMode::Normal),
        Some(BlendMode::Passthrough),
        Some(BlendMode::Disable),
        Some(BlendMode::Replace),
        None,
        Some(BlendMode::Multiply),
        Some(BlendMode::Divide),
        Some(BlendMode::InverseDivide),
        Some(BlendMode::Darken),
        Some(BlendMode::Lighten),
        None,
        Some(BlendMode::LinearDodge),
        Some(BlendMode::Subtract),
        Some(BlendMode::InverseSubtract),
        Some(BlendMode::Difference),
        Some(BlendMode::Exclusion),
        Some(BlendMode::SignedAddition),
        None,
        Some(BlendMode::Overlay),
        Some(BlendMode::Screen),
        Some(BlendMode::LinearBurn),
        Some(BlendMode::ColorBurn),
        Some(BlendMode::ColorDodge),
        None,
        Some(BlendMode::SoftLight),
        Some(BlendMode::HardLight),
        Some(BlendMode::VividLight),
        Some(BlendMode::LinearLight),
        Some(BlendMode::PinLight),
        None,
        Some(BlendMode::Tint),
        Some(BlendMode::Saturation),
        Some(BlendMode::Color),
        Some(BlendMode::Value),
        None,
        Some(BlendMode::NormalMapCombine),
        Some(BlendMode::NormalMapDetail),
        Some(BlendMode::NormalMapInverseDetail),
        None,
    ];

    /// Iterates all 32 supported blend modes once.
    pub fn all() -> impl Iterator<Item = BlendMode> {
        BlendMode::MENU.into_iter().flatten()
    }

    pub fn label(self) -> &'static str {
        match self {
            BlendMode::Normal => "Normal",
            BlendMode::Passthrough => "Passthrough",
            BlendMode::Disable => "Disable",
            BlendMode::Replace => "Replace",
            BlendMode::Multiply => "Multiply",
            BlendMode::Divide => "Divide",
            BlendMode::InverseDivide => "Inverse divide",
            BlendMode::Darken => "Darken (Min)",
            BlendMode::Lighten => "Lighten (Max)",
            BlendMode::LinearDodge => "Linear dodge (Add)",
            BlendMode::Subtract => "Subtract",
            BlendMode::InverseSubtract => "Inverse Subtract",
            BlendMode::Difference => "Difference",
            BlendMode::Exclusion => "Exclusion",
            BlendMode::SignedAddition => "Signed addition (AddSub)",
            BlendMode::Overlay => "Overlay",
            BlendMode::Screen => "Screen",
            BlendMode::LinearBurn => "Linear burn",
            BlendMode::ColorBurn => "Color burn",
            BlendMode::ColorDodge => "Color dodge",
            BlendMode::SoftLight => "Soft light",
            BlendMode::HardLight => "Hard light",
            BlendMode::VividLight => "Vivid light",
            BlendMode::LinearLight => "Linear light",
            BlendMode::PinLight => "Pin light",
            BlendMode::Tint => "Tint",
            BlendMode::Saturation => "Saturation",
            BlendMode::Color => "Color",
            BlendMode::Value => "Value",
            BlendMode::NormalMapCombine => "Normal map combine",
            BlendMode::NormalMapDetail => "Normal map detail",
            BlendMode::NormalMapInverseDetail => "Normal map inverse detail",
            BlendMode::Hue => "Hue",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            BlendMode::Normal => "Norm",
            BlendMode::Passthrough => "Pass",
            BlendMode::Disable => "Dis",
            BlendMode::Replace => "Repl",
            BlendMode::Multiply => "Mult",
            BlendMode::Divide => "Div",
            BlendMode::InverseDivide => "IDiv",
            BlendMode::Darken => "Dark",
            BlendMode::Lighten => "Ligh",
            BlendMode::LinearDodge => "Add",
            BlendMode::Subtract => "Sub",
            BlendMode::InverseSubtract => "ISub",
            BlendMode::Difference => "Diff",
            BlendMode::Exclusion => "Excl",
            BlendMode::SignedAddition => "AdSb",
            BlendMode::Overlay => "Over",
            BlendMode::Screen => "Scrn",
            BlendMode::LinearBurn => "LBrn",
            BlendMode::ColorBurn => "CBrn",
            BlendMode::ColorDodge => "CDdg",
            BlendMode::SoftLight => "SftL",
            BlendMode::HardLight => "HrdL",
            BlendMode::VividLight => "VivL",
            BlendMode::LinearLight => "LinL",
            BlendMode::PinLight => "PinL",
            BlendMode::Tint => "Tint",
            BlendMode::Saturation => "Sat",
            BlendMode::Color => "Colr",
            BlendMode::Value => "Val",
            BlendMode::NormalMapCombine => "NmCb",
            BlendMode::NormalMapDetail => "NmDt",
            BlendMode::NormalMapInverseDetail => "NmID",
            BlendMode::Hue => "Hue",
        }
    }

    /// Parses a label, short code, snake_case name, or PascalCase variant name.
    pub fn parse(s: &str) -> Option<BlendMode> {
        let norm = |x: &str| {
            x.to_ascii_lowercase()
                .replace([' ', '_', '-', '(', ')'], "")
        };
        let want = norm(s);
        BlendMode::all().find(|m| {
            norm(m.label()) == want || norm(m.short()) == want || norm(&format!("{m:?}")) == want
        })
    }

    /// Returns `true` if the mode operates across all 3 RGB/XYZ channels jointly.
    pub fn is_non_separable(self) -> bool {
        matches!(
            self,
            BlendMode::Tint
                | BlendMode::Saturation
                | BlendMode::Color
                | BlendMode::Value
                | BlendMode::NormalMapCombine
                | BlendMode::NormalMapDetail
                | BlendMode::NormalMapInverseDetail
        )
    }
}

#[inline]
fn color_burn(a: f32, b: f32) -> f32 {
    if a >= 1.0 {
        1.0
    } else if b <= 0.0 {
        0.0
    } else {
        1.0 - ((1.0 - a) / b).min(1.0)
    }
}

#[inline]
fn color_dodge(a: f32, b: f32) -> f32 {
    if a <= 0.0 {
        0.0
    } else if b >= 1.0 {
        1.0
    } else {
        (a / (1.0 - b)).min(1.0)
    }
}

#[inline]
fn soft_light(a: f32, b: f32) -> f32 {
    let (a, b) = (a.clamp(0.0, 1.0), b.clamp(0.0, 1.0));
    if b <= 0.5 {
        return a - (1.0 - 2.0 * b) * a * (1.0 - a);
    }
    let d = if a <= 0.25 {
        ((16.0 * a - 12.0) * a + 4.0) * a
    } else {
        a.sqrt()
    };
    a + (2.0 * b - 1.0) * (d - a)
}

#[inline]
fn overlay(a: f32, b: f32) -> f32 {
    if a < 0.5 {
        2.0 * a * b
    } else {
        1.0 - 2.0 * (1.0 - a) * (1.0 - b)
    }
}

/// Evaluates one component of a separable blend mode (`a` base, `b` top layer).
pub fn blend1(mode: BlendMode, a: f32, b: f32) -> f32 {
    match mode {
        BlendMode::Normal | BlendMode::Passthrough | BlendMode::Replace => b,
        BlendMode::Disable => a,
        BlendMode::Multiply => a * b,
        BlendMode::Divide => a / b.max(1e-6),
        BlendMode::InverseDivide => b / a.max(1e-6),
        BlendMode::Darken => a.min(b),
        BlendMode::Lighten => a.max(b),
        BlendMode::LinearDodge => a + b,
        BlendMode::Subtract => a - b,
        BlendMode::InverseSubtract => b - a,
        BlendMode::Difference => (a - b).abs(),
        BlendMode::Exclusion => a + b - 2.0 * a * b,
        BlendMode::SignedAddition | BlendMode::LinearLight => a + 2.0 * b - 1.0,
        BlendMode::Overlay => overlay(a, b),
        BlendMode::Screen => 1.0 - (1.0 - a) * (1.0 - b),
        BlendMode::LinearBurn => a + b - 1.0,
        BlendMode::ColorBurn => color_burn(a, b),
        BlendMode::ColorDodge => color_dodge(a, b),
        BlendMode::SoftLight => soft_light(a, b),
        BlendMode::HardLight => overlay(b, a),
        BlendMode::VividLight => {
            if b < 0.5 {
                color_burn(a, 2.0 * b)
            } else {
                color_dodge(a, 2.0 * (b - 0.5))
            }
        }
        BlendMode::PinLight => {
            if b < 0.5 {
                a.min(2.0 * b)
            } else {
                a.max(2.0 * b - 1.0)
            }
        }
        BlendMode::Tint
        | BlendMode::Saturation
        | BlendMode::Hue
        | BlendMode::Color
        | BlendMode::Value
        | BlendMode::NormalMapCombine
        | BlendMode::NormalMapDetail
        | BlendMode::NormalMapInverseDetail => b,
    }
}

/// W3C luminance weight (`0.3 R + 0.59 G + 0.11 B`) for non-separable blend modes.
#[inline]
pub fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn clip_color(c: [f32; 3]) -> [f32; 3] {
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    let mut out = c;
    if n < 0.0 && l - n > 1e-6 {
        out = out.map(|v| l + (v - l) * l / (l - n));
    }
    if x > 1.0 && x - l > 1e-6 {
        out = out.map(|v| l + (v - l) * (1.0 - l) / (x - l));
    }
    out
}

fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    clip_color(c.map(|v| v + d))
}

fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let mx = c[0].max(c[1]).max(c[2]);
    let mn = c[0].min(c[1]).min(c[2]);
    if mx - mn <= 1e-6 {
        return [0.0; 3];
    }
    c.map(|v| (v - mn) * s / (mx - mn))
}

#[inline]
fn unpack_n(n: [f32; 3]) -> [f32; 3] {
    [n[0] * 2.0 - 1.0, n[1] * 2.0 - 1.0, n[2] * 2.0 - 1.0]
}

#[inline]
fn pack_n(n: [f32; 3]) -> [f32; 3] {
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
    [
        n[0] / len * 0.5 + 0.5,
        n[1] / len * 0.5 + 0.5,
        n[2] / len * 0.5 + 0.5,
    ]
}

/// Reoriented normal mapping (Barré-Brisebois & Hill): re-orients `detail` onto `base` (`0..1`).
pub fn rnm(base: [f32; 3], detail: [f32; 3]) -> [f32; 3] {
    let t = unpack_n(base);
    let t = [t[0], t[1], t[2] + 1.0];
    let u = unpack_n(detail);
    let u = [-u[0], -u[1], u[2]];
    let d = t[0] * u[0] + t[1] * u[1] + t[2] * u[2];
    pack_n([
        t[0] * d - u[0] * t[2],
        t[1] * d - u[1] * t[2],
        t[2] * d - u[2] * t[2],
    ])
}

/// Evaluates a 3-component blend, supporting both separable and non-separable modes.
pub fn blend3(mode: BlendMode, a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    match mode {
        BlendMode::Color => set_lum(b, lum(a)),
        BlendMode::Saturation => set_lum(set_sat(a, sat(b)), lum(a)),
        // K-MAT14/Blender Mix "Hue": hue of top (b), saturation and
        // luminance of base (a) — completes the 16 Photoshop blend modes.
        BlendMode::Hue => set_lum(set_sat(b, sat(a)), lum(a)),
        BlendMode::Value => {
            let va = a[0].max(a[1]).max(a[2]);
            let vb = b[0].max(b[1]).max(b[2]);
            if va <= 1e-6 {
                [vb; 3]
            } else {
                a.map(|v| v * vb / va)
            }
        }
        BlendMode::Tint => {
            let l = lum(a);
            b.map(|v| v * l)
        }
        BlendMode::NormalMapCombine => {
            let (na, nb) = (unpack_n(a), unpack_n(b));
            pack_n([na[0] + nb[0], na[1] + nb[1], na[2] * nb[2]])
        }
        BlendMode::NormalMapDetail => rnm(a, b),
        BlendMode::NormalMapInverseDetail => rnm(b, a),
        _ => [
            blend1(mode, a[0], b[0]),
            blend1(mode, a[1], b[1]),
            blend1(mode, a[2], b[2]),
        ],
    }
}

/// Linearly mixes `blended` over base `a` by factor `w` (e.g. `opacity * mask`).
#[inline]
pub fn mix3(a: [f32; 3], blended: [f32; 3], w: f32) -> [f32; 3] {
    [
        a[0] + (blended[0] - a[0]) * w,
        a[1] + (blended[1] - a[1]) * w,
        a[2] + (blended[2] - a[2]) * w,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_has_32_unique_modes_and_parse_round_trips() {
        let all: Vec<_> = BlendMode::all().collect();
        assert_eq!(all.len(), 32);
        for m in &all {
            assert_eq!(all.iter().filter(|x| *x == m).count(), 1);
            assert_eq!(BlendMode::parse(m.label()), Some(*m));
            assert_eq!(BlendMode::parse(m.short()), Some(*m));
            assert_eq!(BlendMode::parse(&format!("{m:?}")), Some(*m));
        }
    }

    #[test]
    fn rnm_and_normal_combine_preserve_flat_identity() {
        let flat = [0.5, 0.5, 1.0];
        let base = pack_n([0.3, -0.2, 0.9]);
        for m in [BlendMode::NormalMapDetail, BlendMode::NormalMapCombine] {
            let out = blend3(m, base, flat);
            for i in 0..3 {
                assert!((out[i] - base[i]).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn all_modes_stay_finite_on_unit_grid() {
        let vals = [0.0, 0.25, 0.5, 1.0];
        for m in BlendMode::all() {
            for a in vals {
                for b in vals {
                    assert!(blend1(m, a, b).is_finite());
                    assert!(blend3(m, [a; 3], [b; 3]).iter().all(|v| v.is_finite()));
                }
            }
        }
    }
}
