//! Pure-Rust procedural anime texture painter for Forma-Pipe character parts.
//!
//! Forma itself outputs clean solid PBR materials (`color`, `metallic`, `roughness`, `emissive`).
//! This module synthesizes crisp 192x192 stylized PNG textures per semantic part (anisotropic
//! anime hair strands + angel-ring highlight, pleated tunic cloth with ornamental gold hem trim,
//! draped cloak folds, saddle-stitched leather, wood grain, and warm anime skin shading) and
//! embeds them directly into the rigged `.glb` via `RiggedGlbPart::part_texture_png`.

use aetheria_rig::encode_rgba_png;

#[inline]
fn clamp_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[inline]
fn hash2(x: u32, y: u32) -> f32 {
    let mut h = x.wrapping_mul(374_761_393).wrapping_add(y.wrapping_mul(668_265_263));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xFFFF) as f32 / 65535.0
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TextureKind {
    Hair,
    TunicHem,
    ClothPleated,
    Cloak,
    Leather,
    Wood,
    Skin,
    Solid,
}

fn classify_part_texture(part_name: &str, metallic: f32, emissive: [f32; 3]) -> TextureKind {
    if emissive.iter().any(|e| *e > 0.05) || metallic > 0.4 {
        return TextureKind::Solid;
    }
    let n = part_name.to_ascii_lowercase();
    if n.contains("eye")
        || n.contains("lash")
        || n.contains("brow")
        || n.contains("blush")
        || n.contains("nose")
        || n.contains("mouth")
        || n.contains("gold")
        || n.contains("trim")
        || n.contains("brooch")
        || n.contains("gem")
        || n.contains("orb")
        || n.contains("tab_")
        || n.contains("strap_tip")
        || n.contains("collar") && n.contains("staff")
    {
        return TextureKind::Solid;
    }
    if n.contains("hair") || n.contains("bang") || n.contains("curl") || n.contains("ahoge") {
        TextureKind::Hair
    } else if n.contains("skirt") || n.contains("sleeve") {
        TextureKind::TunicHem
    } else if n.contains("torso") || n.contains("tunic") || n.contains("shirt") {
        TextureKind::ClothPleated
    } else if n.contains("cloak") || n.contains("cape") || n.contains("hood") {
        TextureKind::Cloak
    } else if n.contains("belt")
        || n.contains("pouch")
        || n.contains("glove")
        || n.contains("boot")
        || n.contains("cuff")
        || n.contains("leather")
        || n.contains("strap")
    {
        TextureKind::Leather
    } else if n.contains("staff") || n.contains("wood") || n.contains("wand") {
        TextureKind::Wood
    } else if n.contains("head") || n.contains("neck") || n.contains("ear") || n.contains("hand") || n.contains("forearm") {
        TextureKind::Skin
    } else {
        TextureKind::Solid
    }
}

/// Paints a stylized 192x192 PNG texture tailored to `part_name` and its base PBR color,
/// or returns `None` for small crisp accents/emissive/metallic parts that look best solid.
pub fn paint_procedural_part_texture_png(
    part_name: &str,
    base_rgba: [f32; 4],
    metallic: f32,
    emissive: [f32; 3],
) -> Option<Vec<u8>> {
    let kind = classify_part_texture(part_name, metallic, emissive);
    if kind == TextureKind::Solid {
        return None;
    }

    let size = 192u32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    let [br, bg, bb, _] = base_rgba;

    for y in 0..size {
        let v = y as f32 / (size - 1) as f32; // 0 = top, 1 = bottom
        for x in 0..size {
            let u = x as f32 / (size - 1) as f32;
            let (mut r, mut g, mut b) = (br, bg, bb);

            match kind {
                TextureKind::Hair => {
                    // Warm crown-to-tip ombre + multi-frequency vertical hair strands + anime angel-ring
                    let ombre = 1.08 - 0.24 * v;
                    let tip_warm = v * v * 0.14;
                    let s1 = (u * std::f32::consts::TAU * 18.0 + (v * 4.0).sin() * 0.6).sin();
                    let s2 = (u * std::f32::consts::TAU * 42.0 - v * 2.5).sin();
                    let strand = 1.0 + 0.065 * s1 + 0.032 * s2;
                    let ring_d = ((v - 0.28) / 0.065).abs();
                    let halo = if ring_d < 1.0 {
                        let w = (1.0 - ring_d * ring_d) * (0.55 + 0.45 * (u * std::f32::consts::TAU * 10.0).cos().abs());
                        w * 0.22
                    } else {
                        0.0
                    };
                    r = (br * ombre * strand + halo).min(1.0);
                    g = (bg * (ombre - tip_warm) * strand + halo * 0.85).min(1.0);
                    b = (bb * (ombre + tip_warm * 0.5) * strand + halo * 0.55).min(1.0);
                }
                TextureKind::TunicHem => {
                    // Soft pleated cloth + subtle linen weave + ornamental gold embroidery near bottom hem
                    let pleat = 1.0 + 0.075 * (u * std::f32::consts::TAU * 9.0).sin() * (0.35 + 0.65 * v);
                    let shade = (1.04 - 0.12 * v) * pleat;
                    let weave = 1.0 + 0.018 * ((x % 2) as f32 - 0.5) + 0.015 * ((y % 2) as f32 - 0.5);
                    r = br * shade * weave;
                    g = bg * shade * weave;
                    b = bb * shade * weave;
                    // Ornamental gold trim band + diamond motifs at v in [0.81..0.93]
                    if (0.81..=0.93).contains(&v) {
                        let border = v < 0.835 || v > 0.905;
                        let cell_u = (u * 12.0).fract() - 0.5;
                        let cell_v = (v - 0.87) / 0.035;
                        let diamond = cell_u.abs() * 1.4 + cell_v.abs() < 0.52;
                        if border || diamond {
                            let sheen = 0.94 + 0.08 * (u * std::f32::consts::TAU * 6.0).cos();
                            r = (0.90 * sheen).min(1.0);
                            g = (0.71 * sheen).min(1.0);
                            b = (0.30 * sheen).min(1.0);
                        } else {
                            r *= 0.72;
                            g *= 0.75;
                            b *= 0.78;
                        }
                    }
                }
                TextureKind::ClothPleated => {
                    let pleat = 1.0 + 0.055 * (u * std::f32::consts::TAU * 7.0).sin();
                    let grad = 1.05 - 0.10 * v;
                    let weave = 1.0 + 0.016 * (hash2(x / 2, y / 2) - 0.5);
                    r = br * pleat * grad * weave;
                    g = bg * pleat * grad * weave;
                    b = bb * pleat * grad * weave;
                }
                TextureKind::Cloak => {
                    // Dramatic draped fold shadows + subtle weathered wool grain + muted gold hem stitch
                    let fold = 1.0 + 0.14 * (u * std::f32::consts::TAU * 6.0).sin() * (0.25 + 0.75 * v);
                    let grad = 1.08 - 0.20 * v;
                    let grain = 1.0 + 0.035 * (hash2(x, y) - 0.5);
                    r = br * fold * grad * grain;
                    g = bg * fold * grad * grain;
                    b = bb * fold * grad * grain;
                    if (0.91..=0.935).contains(&v) {
                        r = (r * 0.55 + 0.36).min(1.0);
                        g = (g * 0.55 + 0.30).min(1.0);
                        b = (b * 0.55 + 0.18).min(1.0);
                    }
                }
                TextureKind::Leather => {
                    // Warm tanned leather grain + subtle edge wear + light saddle stitching
                    let grain = 1.0 + 0.06 * (hash2(x / 2, y / 2) - 0.5);
                    let grad = 1.07 - 0.16 * v;
                    r = br * grain * grad;
                    g = bg * grain * grad;
                    b = bb * grain * grad;
                    let stitch_row = (v - 0.12).abs() < 0.014 || (v - 0.88).abs() < 0.014;
                    if stitch_row && ((x / 5) % 2 == 0) {
                        r = (br + 0.24).min(1.0);
                        g = (bg + 0.19).min(1.0);
                        b = (bb + 0.12).min(1.0);
                    }
                }
                TextureKind::Wood => {
                    // Organic wood grain rings & fibers
                    let wave = (u * std::f32::consts::TAU * 5.0 + (v * 14.0).sin() * 1.1).sin();
                    let fine = (u * std::f32::consts::TAU * 22.0 + v * 3.0).sin();
                    let k = 1.0 + 0.11 * wave + 0.04 * fine;
                    r = br * k;
                    g = bg * k;
                    b = bb * k;
                }
                TextureKind::Skin => {
                    // Soft anime warm skin gradient (brighter warm top/cheeks, gentle rose-peach lower shadow)
                    let k = 1.03 - 0.07 * v;
                    let warmth = 0.025 * (1.0 - (v - 0.52).abs() * 2.0).max(0.0);
                    r = (br * k + warmth).min(1.0);
                    g = (bg * k + warmth * 0.35).min(1.0);
                    b = (bb * k).min(1.0);
                }
                TextureKind::Solid => {}
            }

            rgba.push(clamp_u8(r));
            rgba.push(clamp_u8(g));
            rgba.push(clamp_u8(b));
            rgba.push(255);
        }
    }

    encode_rgba_png(size, size, rgba).ok()
}
