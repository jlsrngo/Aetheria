//! Pure-Rust 2D expressive face rasterizer (`tiny-skia`) generating 512x512 transparent RGBA
//! textures mapped smoothly onto the curved front face patch of a 3D head.
//! Supports 39 named expressions, blinking, eye look offset, glasses, and VO lipsync visemes.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
};

pub const FACE_TEX_SIZE: u32 = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Viseme {
    Rest,
    A,
    I,
    U,
    E,
    O,
    M,
    F,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlassesStyle {
    None,
    Round,
    Square,
}

#[derive(Debug, Clone)]
pub struct FaceState {
    pub expr: String,
    /// `0.0` = fully open, `1.0` = closed blink.
    pub blink: f32,
    /// Horizontal/vertical pupil look offset in `[-1.0, 1.0]`.
    pub look: [f32; 2],
    /// Lip-sync mouth openness `0.0..=1.0`.
    pub mouth_open: f32,
    pub viseme: Viseme,
    pub glasses: GlassesStyle,
    pub ink_rgb: [u8; 3],
}

impl Default for FaceState {
    fn default() -> Self {
        Self {
            expr: "senang".to_string(),
            blink: 0.0,
            look: [0.0, 0.0],
            mouth_open: 0.0,
            viseme: Viseme::Rest,
            glasses: GlassesStyle::None,
            ink_rgb: [42, 32, 28],
        }
    }
}

impl FaceState {
    /// Quantized hash key so near-identical face frames share a single cached GPU texture.
    pub fn cache_key(&self) -> u64 {
        let mut h = DefaultHasher::new();
        0xFACE_5120u64.hash(&mut h);
        self.expr.to_ascii_lowercase().hash(&mut h);
        ((self.blink.clamp(0.0, 1.0) * 10.0).round() as i32).hash(&mut h);
        ((self.look[0].clamp(-1.0, 1.0) * 8.0).round() as i32).hash(&mut h);
        ((self.look[1].clamp(-1.0, 1.0) * 8.0).round() as i32).hash(&mut h);
        ((self.mouth_open.clamp(0.0, 1.0) * 10.0).round() as i32).hash(&mut h);
        self.viseme.hash(&mut h);
        self.glasses.hash(&mut h);
        self.ink_rgb.hash(&mut h);
        h.finish()
    }
}

#[derive(Debug, Clone, Copy)]
struct ExprProfile {
    eye_mode: u8,     // 0=normal, 1=happy-arc, 2=wide, 3=squint, 4=calm-half, 5=sparkle
    brow_tilt: f32,   // + = cheerful/up outer, - = angry/furrowed inner
    brow_y: f32,      // offset in px
    mouth_smile: f32, // -1..+1
    mouth_open_base: f32,
    blush: f32,
}

/// Maps all 39 supported Indonesian/English expression names into expressive face parameters.
fn expr_profile(name: &str) -> ExprProfile {
    match name.trim().to_ascii_lowercase().as_str() {
        "senang" | "happy" | "ramah" | "optimis" => ExprProfile {
            eye_mode: 0,
            brow_tilt: 0.25,
            brow_y: -8.0,
            mouth_smile: 0.85,
            mouth_open_base: 0.12,
            blush: 0.35,
        },
        "semangat" | "antusias" | "kagum" | "excited" => ExprProfile {
            eye_mode: 5,
            brow_tilt: 0.35,
            brow_y: -14.0,
            mouth_smile: 0.95,
            mouth_open_base: 0.45,
            blush: 0.45,
        },
        "nyengir" | "lucu" | "kocak" | "bangga" => ExprProfile {
            eye_mode: 1,
            brow_tilt: 0.2,
            brow_y: -10.0,
            mouth_smile: 1.0,
            mouth_open_base: 0.25,
            blush: 0.38,
        },
        "tenang" | "santuy" | "lega" | "calm" => ExprProfile {
            eye_mode: 4,
            brow_tilt: 0.1,
            brow_y: -4.0,
            mouth_smile: 0.45,
            mouth_open_base: 0.0,
            blush: 0.20,
        },
        "kaget" | "syok" | "melongo" | "surprised" => ExprProfile {
            eye_mode: 2,
            brow_tilt: 0.45,
            brow_y: -22.0,
            mouth_smile: -0.1,
            mouth_open_base: 0.72,
            blush: 0.15,
        },
        "mikir" | "penasaran" | "bingung" | "ragu" | "thinking" => ExprProfile {
            eye_mode: 0,
            brow_tilt: -0.15,
            brow_y: -6.0,
            mouth_smile: -0.1,
            mouth_open_base: 0.05,
            blush: 0.08,
        },
        "marah" | "tegang" | "kritis" | "angry" => ExprProfile {
            eye_mode: 3,
            brow_tilt: -0.85,
            brow_y: 12.0,
            mouth_smile: -0.75,
            mouth_open_base: 0.22,
            blush: 0.12,
        },
        "sedih" | "kecewa" | "terharu" | "sad" => ExprProfile {
            eye_mode: 4,
            brow_tilt: 0.72,
            brow_y: 6.0,
            mouth_smile: -0.70,
            mouth_open_base: 0.05,
            blush: 0.25,
        },
        "jahil" | "sarkas" | "curiga" | "sombong" => ExprProfile {
            eye_mode: 3,
            brow_tilt: -0.35,
            brow_y: 4.0,
            mouth_smile: 0.55,
            mouth_open_base: 0.0,
            blush: 0.15,
        },
        "malu" | "shy" => ExprProfile {
            eye_mode: 1,
            brow_tilt: 0.4,
            brow_y: 2.0,
            mouth_smile: 0.4,
            mouth_open_base: 0.0,
            blush: 0.78,
        },
        "ngantuk" | "lelah" | "tired" => ExprProfile {
            eye_mode: 4,
            brow_tilt: 0.3,
            brow_y: 10.0,
            mouth_smile: -0.2,
            mouth_open_base: 0.15,
            blush: 0.1,
        },
        "takut" | "panik" | "scared" => ExprProfile {
            eye_mode: 2,
            brow_tilt: 0.75,
            brow_y: -16.0,
            mouth_smile: -0.65,
            mouth_open_base: 0.58,
            blush: 0.05,
        },
        "fokus" | "serius" | "yakin" | "focused" => ExprProfile {
            eye_mode: 0,
            brow_tilt: -0.45,
            brow_y: 6.0,
            mouth_smile: 0.15,
            mouth_open_base: 0.0,
            blush: 0.08,
        },
        _ => ExprProfile {
            eye_mode: 0,
            brow_tilt: 0.05,
            brow_y: 0.0,
            mouth_smile: 0.32,
            mouth_open_base: 0.0,
            blush: 0.20,
        },
    }
}

pub fn supported_expressions() -> &'static [&'static str] {
    &[
        "netral",
        "senang",
        "tenang",
        "kaget",
        "mikir",
        "marah",
        "sedih",
        "semangat",
        "jahil",
        "malu",
        "bingung",
        "ngantuk",
        "bangga",
        "takut",
        "fokus",
        "sarkas",
        "lega",
        "curiga",
        "terharu",
        "kagum",
        "lelah",
        "serius",
        "optimis",
        "kecewa",
        "lucu",
        "panik",
        "sombong",
        "ramah",
        "penasaran",
        "yakin",
        "ragu",
        "kocak",
        "santuy",
        "kritis",
        "antusias",
        "syok",
        "nyengir",
        "melongo",
        "tegang",
    ]
}

fn fill_circle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, color: Color) {
    if let Some(path) = PathBuilder::from_circle(cx, cy, r) {
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        pm.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn fill_oval(pm: &mut Pixmap, cx: f32, cy: f32, rx: f32, ry: f32, color: Color) {
    if let Some(rect) = tiny_skia::Rect::from_ltrb(cx - rx, cy - ry, cx + rx, cy + ry) {
        let path = PathBuilder::from_oval(rect).unwrap();
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        pm.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn stroke_path(pm: &mut Pixmap, path: &tiny_skia::Path, width: f32, color: Color) {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    };
    pm.stroke_path(path, &paint, &stroke, Transform::identity(), None);
}

/// Rasterizes the 2D expressive face into a 512x512 straight-RGBA byte vector (transparent backdrop).
pub fn rasterize_face_rgba(state: &FaceState) -> Vec<u8> {
    let mut pm = Pixmap::new(FACE_TEX_SIZE, FACE_TEX_SIZE).expect("512x512 pixmap");
    let prof = expr_profile(&state.expr);
    let ink = Color::from_rgba8(state.ink_rgb[0], state.ink_rgb[1], state.ink_rgb[2], 255);
    let white = Color::from_rgba8(255, 255, 255, 255);
    let mouth_dark = Color::from_rgba8(142, 46, 54, 255);
    let tongue_pink = Color::from_rgba8(226, 118, 126, 255);

    let eye_y = 288.0f32;
    let eye_lx = 172.0f32;
    let eye_rx = 340.0f32;
    let look_x = state.look[0].clamp(-1.0, 1.0) * 10.0;
    let look_y = state.look[1].clamp(-1.0, 1.0) * 8.0;

    // 1. Soft Genshin-style anime cheek blush right beneath the eyes
    if prof.blush > 0.02 {
        let a = (prof.blush * 95.0).clamp(0.0, 110.0) as u8;
        let blush_col = Color::from_rgba8(244, 134, 142, a);
        fill_oval(&mut pm, eye_lx - 14.0, eye_y + 52.0, 34.0, 16.0, blush_col);
        fill_oval(&mut pm, eye_rx + 14.0, eye_y + 52.0, 34.0, 16.0, blush_col);
    }

    // 2. Eyes (blink overrides open state smoothly)
    let blink = state.blink.clamp(0.0, 1.0);
    for &ex in &[eye_lx, eye_rx] {
        if blink > 0.72 {
            let mut pb = PathBuilder::new();
            pb.move_to(ex - 32.0, eye_y + 4.0);
            pb.quad_to(ex, eye_y + 18.0, ex + 32.0, eye_y + 4.0);
            if let Some(p) = pb.finish() {
                stroke_path(&mut pm, &p, 11.0, ink);
            }
        } else if prof.eye_mode == 1 {
            // Cheerful happy arc (^ ^)
            let mut pb = PathBuilder::new();
            pb.move_to(ex - 32.0, eye_y + 10.0);
            pb.quad_to(ex, eye_y - 26.0, ex + 32.0, eye_y + 10.0);
            if let Some(p) = pb.finish() {
                stroke_path(&mut pm, &p, 12.0, ink);
            }
        } else {
            let open_scale = (1.0 - blink * 0.85).max(0.18);
            let rx = match prof.eye_mode {
                2 => 48.0,
                3 => 42.0,
                _ => 46.0,
            };
            let ry = match prof.eye_mode {
                2 => 54.0,
                3 => 32.0,
                4 => 36.0,
                _ => 51.0,
            } * open_scale;

            // Genshin-style layered anime eye: open lower contour, soft upper sclera shadow,
            // 3-tier gradient iris, dual crisp catchlights, bold curved upper lash, and eyelid crease.
            let sclera_shadow = Color::from_rgba8(214, 219, 238, 255);
            let iris_deep = Color::from_rgba8(30, 40, 94, 255);
            let iris_mid = Color::from_rgba8(62, 112, 206, 255);
            let iris_glow = Color::from_rgba8(152, 214, 255, 255);
            let pupil_col = Color::from_rgba8(18, 20, 44, 255);
            let crease_col =
                Color::from_rgba8(state.ink_rgb[0], state.ink_rgb[1], state.ink_rgb[2], 145);

            // Sclera base + soft upper shadow band
            fill_oval(&mut pm, ex, eye_y, rx, ry, white);
            fill_oval(
                &mut pm,
                ex,
                eye_y - ry * 0.42,
                rx * 0.92,
                ry * 0.42,
                sclera_shadow,
            );

            // Layered 3-tone anime iris + pupil + luminous lower crescent
            let ir_x = if prof.eye_mode == 2 { 26.0 } else { 32.0 } * open_scale.sqrt();
            let ir_y = ir_x * 1.18 * open_scale.sqrt();
            let ix = ex + look_x;
            let iy = eye_y + look_y + 2.0;
            fill_oval(&mut pm, ix, iy, ir_x, ir_y, iris_deep);
            fill_oval(
                &mut pm,
                ix,
                iy + ir_y * 0.08,
                ir_x * 0.84,
                ir_y * 0.84,
                iris_mid,
            );
            fill_oval(
                &mut pm,
                ix,
                iy + ir_y * 0.34,
                ir_x * 0.62,
                ir_y * 0.36,
                iris_glow,
            );
            fill_oval(
                &mut pm,
                ix,
                iy - ir_y * 0.04,
                ir_x * 0.42,
                ir_y * 0.46,
                pupil_col,
            );

            // Dual crisp anime catchlights (large upper-left + small lower-right sparkle)
            fill_oval(
                &mut pm,
                ix - ir_x * 0.38,
                iy - ir_y * 0.34,
                ir_x * 0.30,
                ir_y * 0.24,
                white,
            );
            fill_circle(
                &mut pm,
                ix + ir_x * 0.34,
                iy + ir_y * 0.28,
                ir_x * 0.14,
                white,
            );
            if prof.eye_mode == 5 {
                fill_circle(
                    &mut pm,
                    ix + ir_x * 0.22,
                    iy - ir_y * 0.42,
                    ir_x * 0.13,
                    white,
                );
            }

            // Bold tapered upper eyelash (no heavy cartoon black circle around bottom!)
            let mut lash = PathBuilder::new();
            lash.move_to(ex - rx - 6.0, eye_y - ry * 0.12);
            lash.quad_to(ex, eye_y - ry - 11.0, ex + rx + 6.0, eye_y - ry * 0.12);
            if let Some(p) = lash.finish() {
                stroke_path(&mut pm, &p, 11.5, ink);
            }
            // Delicate lower lash hint
            let mut low_lash = PathBuilder::new();
            low_lash.move_to(ex - rx * 0.55, eye_y + ry * 0.92);
            low_lash.quad_to(ex, eye_y + ry * 1.04, ex + rx * 0.55, eye_y + ry * 0.92);
            if let Some(p) = low_lash.finish() {
                stroke_path(&mut pm, &p, 3.2, crease_col);
            }
            // Subtle upper eyelid crease arc
            let mut crease = PathBuilder::new();
            crease.move_to(ex - rx * 0.78, eye_y - ry - 13.0);
            crease.quad_to(ex, eye_y - ry - 22.0, ex + rx * 0.78, eye_y - ry - 13.0);
            if let Some(p) = crease.finish() {
                stroke_path(&mut pm, &p, 3.0, crease_col);
            }
        }
    }

    // 3. Delicate anime eyebrows
    let brow_base_y = eye_y - 58.0 + prof.brow_y * 0.7;
    for (idx, &ex) in [eye_lx, eye_rx].iter().enumerate() {
        let side = if idx == 0 { -1.0f32 } else { 1.0f32 };
        let inner_y = brow_base_y - prof.brow_tilt * 12.0;
        let outer_y = brow_base_y + prof.brow_tilt * 8.0;
        let (x0, y0, x1, y1) = if side < 0.0 {
            (ex - 32.0, outer_y, ex + 26.0, inner_y)
        } else {
            (ex - 26.0, inner_y, ex + 32.0, outer_y)
        };
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.quad_to(ex, (y0 + y1) * 0.5 - 6.0, x1, y1);
        if let Some(p) = pb.finish() {
            stroke_path(&mut pm, &p, 6.5, ink);
        }
    }

    // Subtle anime nose shadow accent
    let nose_col = Color::from_rgba8(168, 114, 104, 150);
    fill_oval(&mut pm, 256.0, eye_y + 48.0, 4.5, 3.0, nose_col);

    // 4. Mouth (delicate Genshin-style anime mouth + VO lipsync viseme/openness)
    let mx = 256.0f32;
    let my = eye_y + 88.0;
    let lip_ink = Color::from_rgba8(146, 74, 78, 230);
    let eff_open = state.mouth_open.max(prof.mouth_open_base).clamp(0.0, 1.0);
    let viseme_open = match state.viseme {
        Viseme::Rest | Viseme::M => eff_open,
        Viseme::F => eff_open.max(0.22),
        Viseme::I | Viseme::E => eff_open.max(0.42),
        Viseme::U | Viseme::O => eff_open.max(0.58),
        Viseme::A => eff_open.max(0.78),
    };

    if viseme_open > 0.16 {
        let (rx, ry) = match state.viseme {
            Viseme::O | Viseme::U => (24.0 + viseme_open * 16.0, 22.0 + viseme_open * 24.0),
            Viseme::I | Viseme::E => (40.0 + viseme_open * 18.0, 14.0 + viseme_open * 16.0),
            Viseme::F => (36.0, 12.0 + viseme_open * 10.0),
            _ => (30.0 + viseme_open * 22.0, 14.0 + viseme_open * 28.0),
        };
        fill_oval(&mut pm, mx, my + 4.0, rx, ry, mouth_dark);
        fill_oval(
            &mut pm,
            mx,
            my + 4.0 + ry * 0.42,
            rx * 0.62,
            ry * 0.42,
            tongue_pink,
        );
        if matches!(state.viseme, Viseme::I | Viseme::E | Viseme::F) {
            // Upper teeth bar for crisp anime talking readability
            fill_oval(
                &mut pm,
                mx,
                my + 4.0 - ry * 0.52,
                rx * 0.72,
                ry * 0.28,
                white,
            );
        }
        if let Some(rect) =
            tiny_skia::Rect::from_ltrb(mx - rx, my + 4.0 - ry, mx + rx, my + 4.0 + ry)
        {
            if let Some(oval) = PathBuilder::from_oval(rect) {
                stroke_path(&mut pm, &oval, 7.5, ink);
            }
        }
    } else {
        // Delicate closed anime mouth curve (small, graceful rose-brown line)
        let curve = prof.mouth_smile * 12.0;
        let half_w = 18.0 + prof.mouth_smile.abs() * 6.0;
        let mut pb = PathBuilder::new();
        pb.move_to(mx - half_w, my);
        pb.quad_to(mx, my + curve, mx + half_w, my);
        if let Some(p) = pb.finish() {
            stroke_path(&mut pm, &p, 5.5, lip_ink);
        }
    }

    // 5. Optional Glasses (Round for Habibie, Square for Bos)
    if state.glasses != GlassesStyle::None {
        let frame_col = Color::from_rgba8(44, 42, 46, 255);
        let lens_col = Color::from_rgba8(225, 242, 255, 58);
        for &ex in &[eye_lx, eye_rx] {
            match state.glasses {
                GlassesStyle::Round => {
                    fill_circle(&mut pm, ex, eye_y, 58.0, lens_col);
                    if let Some(c) = PathBuilder::from_circle(ex, eye_y, 58.0) {
                        stroke_path(&mut pm, &c, 8.5, frame_col);
                    }
                }
                GlassesStyle::Square => {
                    if let Some(r) =
                        tiny_skia::Rect::from_ltrb(ex - 62.0, eye_y - 46.0, ex + 62.0, eye_y + 46.0)
                    {
                        let p = PathBuilder::from_rect(r);
                        let mut lp = Paint::default();
                        lp.set_color(lens_col);
                        pm.fill_path(&p, &lp, FillRule::Winding, Transform::identity(), None);
                        stroke_path(&mut pm, &p, 9.0, frame_col);
                    }
                }
                GlassesStyle::None => {}
            }
        }
        // Bridge between lenses
        let mut br = PathBuilder::new();
        br.move_to(eye_lx + 58.0, eye_y - 4.0);
        br.line_to(eye_rx - 58.0, eye_y - 4.0);
        if let Some(p) = br.finish() {
            stroke_path(&mut pm, &p, 8.0, frame_col);
        }
    }

    // Convert premultiplied BGRA/RGBA pixmap to straight RGBA8 for wgpu texture upload
    let data = pm.data();
    let mut out = vec![0u8; data.len()];
    for (dst, src) in out.chunks_exact_mut(4).zip(data.chunks_exact(4)) {
        let a = src[3];
        if a == 0 {
            dst.copy_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            dst.copy_from_slice(src);
        } else {
            let af = a as f32 / 255.0;
            dst[0] = ((src[0] as f32 / af).min(255.0)) as u8;
            dst[1] = ((src[1] as f32 / af).min(255.0)) as u8;
            dst[2] = ((src[2] as f32 / af).min(255.0)) as u8;
            dst[3] = a;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn face_atlas_supports_all_39_expressions_and_produces_non_empty_alpha() {
        assert_eq!(supported_expressions().len(), 39);
        for &expr in supported_expressions() {
            let st = FaceState {
                expr: expr.to_string(),
                glasses: GlassesStyle::Round,
                ..Default::default()
            };
            let rgba = rasterize_face_rgba(&st);
            assert_eq!(rgba.len(), (FACE_TEX_SIZE * FACE_TEX_SIZE * 4) as usize);
            let opaque_px = rgba.chunks_exact(4).filter(|p| p[3] > 200).count();
            assert!(
                opaque_px > 5_000,
                "expression '{}' drew too few pixels: {}",
                expr,
                opaque_px
            );
        }
    }
}
