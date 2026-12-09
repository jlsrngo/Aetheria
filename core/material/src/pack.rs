//! PBR channel packing presets, Sobel/Sharp height-to-normal conversion, RNM layering,
//! and 8×8 Bayer ordered dithering (`pack.rs`).
//!
//! Adapted from TextureCraft `crates/formats/src/{presets.rs, export/mod.rs, height_to_normal.rs}`
//! (Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0).
//! Pure CPU, deterministic, `#![forbid(unsafe_code)]`, Edition 2021 / MSRV 1.82, WASM-safe.

use crate::bake::BakedMaterialMaps;
use crate::blend::rnm;
use crate::image_buf::TextureRgba;
use crate::pbr_map::NormalFormat;
use serde::{Deserialize, Serialize};

/// Engine-specific PBR channel packing presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelPackPreset {
    /// glTF 2.0: `R = AO, G = Roughness, B = Metallic, A = 1.0`.
    #[default]
    GltfOrm,
    /// Unreal Engine packed: `R = AO, G = Roughness, B = Metallic, A = 1.0` (with DirectX normals).
    UnrealPacked,
    /// Unity HDRP MaskMap: `R = Metallic, G = AO, B = 0, A = 1.0 - Roughness`.
    UnityHdrpMask,
    /// Unity URP/Standard MetallicSmoothness: `R = Metallic, G = 0, B = 0, A = 1.0 - Roughness`.
    UnityUrpMetallicSmoothness,
    /// Godot 4 ORM: `R = AO, G = Roughness, B = Metallic, A = 1.0`.
    Godot4,
    /// Blender Principled separate/packed compatibility (`R = AO, G = Roughness, B = Metallic, A = Opacity`).
    Blender,
    /// OpenPBR standard packing (`R = AO, G = Roughness, B = Metallic, A = Opacity`).
    OpenPbr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeightToNormalMethod {
    Sharp,
    #[default]
    Smooth,
}

#[rustfmt::skip]
const BAYER8: [u8; 64] = [
     0, 32,  8, 40,  2, 34, 10, 42,
    48, 16, 56, 24, 50, 18, 58, 26,
    12, 44,  4, 36, 14, 46,  6, 38,
    60, 28, 52, 20, 62, 30, 54, 22,
     3, 35, 11, 43,  1, 33,  9, 41,
    51, 19, 59, 27, 49, 17, 57, 25,
    15, 47,  7, 39, 13, 45,  5, 37,
    63, 31, 55, 23, 61, 29, 53, 21,
];

/// Ordered 8×8 Bayer dithering quantizing `val` in `[0.0, 1.0]` to `u8`.
#[inline]
pub fn dither_bayer8_u8(val: f32, x: u32, y: u32) -> u8 {
    if !val.is_finite() {
        return 0;
    }
    let threshold = (BAYER8[((y % 8) * 8 + (x % 8)) as usize] as f32 + 0.5) / 64.0;
    (val.clamp(0.0, 1.0) * 255.0 + threshold)
        .floor()
        .clamp(0.0, 255.0) as u8
}

/// Converts a scalar height map (`[0.0, 1.0]`) into a tangent-space normal [`TextureRgba`].
pub fn height_to_normal_rgba(
    height: &[f32],
    w: u32,
    h: u32,
    scale: f32,
    method: HeightToNormalMethod,
    format: NormalFormat,
) -> TextureRgba {
    let wi = w.max(1) as usize;
    let hi = h.max(1) as usize;
    let mut out = TextureRgba::filled(w.max(1), h.max(1), [128, 128, 255, 255]);
    if height.len() < wi * hi {
        return out;
    }
    let at = |x: isize, y: isize| -> f32 {
        let cx = x.clamp(0, wi as isize - 1) as usize;
        let cy = y.clamp(0, hi as isize - 1) as usize;
        height[cy * wi + cx]
    };
    let flip_y = matches!(format, NormalFormat::DirectX);

    for y in 0..hi {
        for x in 0..wi {
            let xi = x as isize;
            let yi = y as isize;
            let (gx, gy) = match method {
                HeightToNormalMethod::Sharp => (
                    (at(xi + 1, yi) - at(xi - 1, yi)) * 0.5,
                    (at(xi, yi + 1) - at(xi, yi - 1)) * 0.5,
                ),
                HeightToNormalMethod::Smooth => {
                    let ul = at(xi - 1, yi - 1);
                    let u = at(xi, yi - 1);
                    let ur = at(xi + 1, yi - 1);
                    let l = at(xi - 1, yi);
                    let r = at(xi + 1, yi);
                    let ll = at(xi - 1, yi + 1);
                    let d = at(xi, yi + 1);
                    let lr = at(xi + 1, yi + 1);
                    (
                        (ur + 2.0 * r + lr - ul - 2.0 * l - ll) * 0.125,
                        (ll + 2.0 * d + lr - ul - 2.0 * u - ur) * 0.125,
                    )
                }
            };
            let nx = -gx * scale;
            // OpenGL / glTF (+v = +B): matches `bake.rs` `normalize([-dh_dt, -dh_db, 1.0])`.
            let mut ny = -gy * scale;
            if flip_y {
                ny = -ny;
            }
            let len = (nx * nx + ny * ny + 1.0).sqrt();
            out.set(
                x as u32,
                y as u32,
                [
                    (nx / len) * 0.5 + 0.5,
                    (ny / len) * 0.5 + 0.5,
                    (1.0 / len) * 0.5 + 0.5,
                    1.0,
                ],
            );
        }
    }
    out
}

/// Combines baked base normal map with optional height/detail tangent normals via RNM.
pub fn combine_normals_rnm(base: &TextureRgba, detail: &TextureRgba) -> TextureRgba {
    let w = base.width;
    let h = base.height;
    let mut out = TextureRgba::filled(w, h, [128, 128, 255, 255]);
    for y in 0..h {
        for x in 0..w {
            let b = base.get(x, y);
            let d = detail.get(x, y);
            let c = rnm([b[0], b[1], b[2]], [d[0], d[1], d[2]]);
            out.set(x, y, [c[0], c[1], c[2], b[3]]);
        }
    }
    out
}

/// Packs engine-specific PBR utility texture according to `preset` with optional 8×8 Bayer dithering.
pub fn pack_pbr_channels(
    maps: &BakedMaterialMaps,
    preset: ChannelPackPreset,
    dither: bool,
) -> TextureRgba {
    let w = maps.width.max(1);
    let h = maps.height.max(1);
    let mut out = TextureRgba::filled(w, h, [255, 180, 0, 255]);
    let write_c = |v: f32, x: u32, y: u32| -> u8 {
        if dither {
            dither_bayer8_u8(v, x, y)
        } else {
            (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
        }
    };
    for y in 0..h {
        for x in 0..w {
            let orm = maps.orm.get(x, y);
            let ao = maps
                .ao_map
                .as_ref()
                .map(|m| m.get(x, y))
                .unwrap_or(orm[0]);
            let rough = orm[1];
            let metal = orm[2];
            let opacity = maps
                .opacity_map
                .as_ref()
                .map(|m| m.get(x, y))
                .unwrap_or(1.0);
            let rgba = match preset {
                ChannelPackPreset::GltfOrm
                | ChannelPackPreset::UnrealPacked
                | ChannelPackPreset::Godot4 => [ao, rough, metal, 1.0],
                ChannelPackPreset::UnityHdrpMask => [metal, ao, 0.0, 1.0 - rough],
                ChannelPackPreset::UnityUrpMetallicSmoothness => [metal, 0.0, 0.0, 1.0 - rough],
                ChannelPackPreset::Blender | ChannelPackPreset::OpenPbr => [ao, rough, metal, opacity],
            };
            let idx = ((y as usize) * (w as usize) + (x as usize)) * 4;
            out.pixels[idx] = write_c(rgba[0], x, y);
            out.pixels[idx + 1] = write_c(rgba[1], x, y);
            out.pixels[idx + 2] = write_c(rgba[2], x, y);
            out.pixels[idx + 3] = write_c(rgba[3], x, y);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn height_to_normal_opengl_y_matches_bake_convention() {
        // Height increases down (+y = +v = +B) and right (+x = +u = +T).
        let mut h = vec![0.0f32; 9];
        for y in 0..3 {
            for x in 0..3 {
                h[y * 3 + x] = x as f32 * 0.2 + y as f32 * 0.3;
            }
        }
        let gl = height_to_normal_rgba(&h, 3, 3, 2.0, HeightToNormalMethod::Sharp, NormalFormat::OpenGl);
        let dx = height_to_normal_rgba(&h, 3, 3, 2.0, HeightToNormalMethod::Sharp, NormalFormat::DirectX);
        let c_gl = gl.get(1, 1);
        let c_dx = dx.get(1, 1);
        // OpenGL +T/+B slope tilts normal toward -T (< 0.5) and -B (< 0.5), matching bake_material.
        assert!(c_gl[0] < 0.5 && c_gl[1] < 0.5, "expected OpenGL -dh/dt,-dh/db < 0.5, got {c_gl:?}");
        assert!(c_dx[1] > 0.5, "expected DirectX flipped +Y > 0.5, got {c_dx:?}");
    }
}
