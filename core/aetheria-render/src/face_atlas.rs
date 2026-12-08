//! Pure-Rust 2D expressive face rasterizer (`tiny-skia`) generating 512x512 transparent RGBA
//! textures mapped smoothly onto the curved front face patch of a 3D head.
//! Supports 39 named expressions, blinking, eye look offset, glasses, and VO lipsync visemes.

use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::OnceLock;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
};

pub const FACE_TEX_SIZE: u32 = 512;

/// Continuous, data-driven facial styling parameters shared by both `face_atlas` and `decal_paint`.
/// Every field is optional; `FaceLook::default()` (all `None`) preserves exact legacy raster output.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FaceLook {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_width_frac: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_height_frac: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iris_ratio: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iris_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight_count: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight_size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lid_ink_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lid_weight: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lash_weight: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blush_radius: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blush_strength: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blush_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brow_weight: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mouth_width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mouth_curve: Option<f32>,
}

fn parse_hex_u8(hex: &str) -> Result<[u8; 3], String> {
    let rgb = crate::schema::parse_strict_hex_rgb(hex)?;
    Ok([
        (rgb[0] * 255.0).round() as u8,
        (rgb[1] * 255.0).round() as u8,
        (rgb[2] * 255.0).round() as u8,
    ])
}

impl FaceLook {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(&self) -> Result<(), String> {
        let check_range = |name: &str, v: Option<f32>, lo: f32, hi: f32| -> Result<(), String> {
            if let Some(val) = v {
                if !val.is_finite() || !(lo..=hi).contains(&val) {
                    return Err(format!(
                        "[CHECK] face_look.{name}={val} must be in {lo}..={hi}"
                    ));
                }
            }
            Ok(())
        };
        check_range("eyeWidthFrac", self.eye_width_frac, 0.015, 0.25)?;
        check_range("eyeHeightFrac", self.eye_height_frac, 0.010, 0.25)?;
        check_range("irisRatio", self.iris_ratio, 0.20, 0.98)?;
        check_range("highlightSize", self.highlight_size, 0.20, 2.50)?;
        check_range("lidWeight", self.lid_weight, 0.10, 4.0)?;
        check_range("lashWeight", self.lash_weight, 0.0, 4.0)?;
        check_range("blushRadius", self.blush_radius, 0.01, 0.25)?;
        check_range("blushStrength", self.blush_strength, 0.0, 1.0)?;
        check_range("browWeight", self.brow_weight, 0.10, 4.0)?;
        check_range("mouthWidth", self.mouth_width, 0.20, 2.50)?;
        check_range("mouthCurve", self.mouth_curve, -1.5, 1.5)?;
        if let Some(hc) = self.highlight_count {
            if hc > 3 {
                return Err(format!(
                    "[CHECK] face_look.highlightCount={hc} must be in 0..=3"
                ));
            }
        }
        if let Some(ref h) = self.iris_hex {
            parse_hex_u8(h)?;
        }
        if let Some(ref h) = self.lid_ink_hex {
            parse_hex_u8(h)?;
        }
        if let Some(ref h) = self.blush_hex {
            parse_hex_u8(h)?;
        }
        Ok(())
    }

    pub fn merge_missing(&mut self, fallback: &FaceLook) {
        if self.eye_width_frac.is_none() {
            self.eye_width_frac = fallback.eye_width_frac;
        }
        if self.eye_height_frac.is_none() {
            self.eye_height_frac = fallback.eye_height_frac;
        }
        if self.iris_ratio.is_none() {
            self.iris_ratio = fallback.iris_ratio;
        }
        if self.iris_hex.is_none() {
            self.iris_hex = fallback.iris_hex.clone();
        }
        if self.highlight_count.is_none() {
            self.highlight_count = fallback.highlight_count;
        }
        if self.highlight_size.is_none() {
            self.highlight_size = fallback.highlight_size;
        }
        if self.lid_ink_hex.is_none() {
            self.lid_ink_hex = fallback.lid_ink_hex.clone();
        }
        if self.lid_weight.is_none() {
            self.lid_weight = fallback.lid_weight;
        }
        if self.lash_weight.is_none() {
            self.lash_weight = fallback.lash_weight;
        }
        if self.blush_radius.is_none() {
            self.blush_radius = fallback.blush_radius;
        }
        if self.blush_strength.is_none() {
            self.blush_strength = fallback.blush_strength;
        }
        if self.blush_hex.is_none() {
            self.blush_hex = fallback.blush_hex.clone();
        }
        if self.brow_weight.is_none() {
            self.brow_weight = fallback.brow_weight;
        }
        if self.mouth_width.is_none() {
            self.mouth_width = fallback.mouth_width;
        }
        if self.mouth_curve.is_none() {
            self.mouth_curve = fallback.mouth_curve;
        }
    }

    pub fn parsed_iris_u8(&self) -> Option<[u8; 3]> {
        self.iris_hex.as_deref().and_then(|h| parse_hex_u8(h).ok())
    }

    pub fn parsed_lid_ink_u8(&self) -> Option<[u8; 3]> {
        self.lid_ink_hex
            .as_deref()
            .and_then(|h| parse_hex_u8(h).ok())
    }

    pub fn parsed_blush_u8(&self) -> Option<[u8; 3]> {
        self.blush_hex.as_deref().and_then(|h| parse_hex_u8(h).ok())
    }

    pub fn hash_into<H: Hasher>(&self, h: &mut H) {
        let q = |v: Option<f32>| v.map(|x| (x * 1000.0).round() as i32);
        q(self.eye_width_frac).hash(h);
        q(self.eye_height_frac).hash(h);
        q(self.iris_ratio).hash(h);
        self.iris_hex.hash(h);
        self.highlight_count.hash(h);
        q(self.highlight_size).hash(h);
        self.lid_ink_hex.hash(h);
        q(self.lid_weight).hash(h);
        q(self.lash_weight).hash(h);
        q(self.blush_radius).hash(h);
        q(self.blush_strength).hash(h);
        self.blush_hex.hash(h);
        q(self.brow_weight).hash(h);
        q(self.mouth_width).hash(h);
        q(self.mouth_curve).hash(h);
    }
}

/// Resolves a named face preset entry from embedded data (`assets/face_presets.json`),
/// falling back to the `"default"` data row without hardcoded match arms.
pub fn resolve_face_preset_look(name: &str) -> FaceLook {
    static PRESETS: OnceLock<BTreeMap<String, FaceLook>> = OnceLock::new();
    let table = PRESETS.get_or_init(|| {
        serde_json::from_str(include_str!("../assets/face_presets.json"))
            .expect("embedded face_presets.json must be valid")
    });
    let key = name.trim().to_ascii_lowercase();
    table
        .get(&key)
        .or_else(|| table.get("default"))
        .cloned()
        .unwrap_or_default()
}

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
    /// Optional continuous facial style parameters resolved from style pack or override.
    pub look_style: Option<FaceLook>,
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
            look_style: None,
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
        if let Some(ref ls) = self.look_style {
            if !ls.is_empty() {
                1u8.hash(&mut h);
                ls.hash_into(&mut h);
            }
        }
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
    let look = state.look_style.as_ref().filter(|l| !l.is_empty());
    let canvas = FACE_TEX_SIZE as f32;
    let ink_rgb = look
        .and_then(|l| l.parsed_lid_ink_u8())
        .unwrap_or(state.ink_rgb);
    let ink = Color::from_rgba8(ink_rgb[0], ink_rgb[1], ink_rgb[2], 255);
    let white = Color::from_rgba8(255, 255, 255, 255);
    let mouth_dark = Color::from_rgba8(142, 46, 54, 255);
    let tongue_pink = Color::from_rgba8(226, 118, 126, 255);

    let eye_y = 288.0f32;
    let eye_lx = 172.0f32;
    let eye_rx = 340.0f32;
    let look_x = state.look[0].clamp(-1.0, 1.0) * 10.0;
    let look_y = state.look[1].clamp(-1.0, 1.0) * 8.0;

    // 1. Soft cheek blush beneath the eyes
    let blush_str_opt = look.and_then(|l| l.blush_strength);
    let blush_eff = blush_str_opt.unwrap_or(prof.blush);
    if blush_eff > 0.02 {
        let a = if let Some(bs) = blush_str_opt {
            (bs.clamp(0.0, 1.0) * 160.0).clamp(0.0, 210.0) as u8
        } else {
            (prof.blush * 95.0).clamp(0.0, 110.0) as u8
        };
        let b_rgb = look
            .and_then(|l| l.parsed_blush_u8())
            .unwrap_or([244, 134, 142]);
        let blush_col = Color::from_rgba8(b_rgb[0], b_rgb[1], b_rgb[2], a);
        let (brx, bry) = if let Some(r_frac) = look.and_then(|l| l.blush_radius) {
            let rx = r_frac * canvas;
            (rx, rx * 0.72)
        } else {
            (34.0, 16.0)
        };
        fill_oval(&mut pm, eye_lx - 14.0, eye_y + 52.0, brx, bry, blush_col);
        fill_oval(&mut pm, eye_rx + 14.0, eye_y + 52.0, brx, bry, blush_col);
    }

    // 2. Eyes (blink overrides open state smoothly)
    let blink = state.blink.clamp(0.0, 1.0);
    let lid_weight = look.and_then(|l| l.lid_weight).unwrap_or(1.0);
    let lash_weight = look.and_then(|l| l.lash_weight).unwrap_or(1.0);
    for &ex in &[eye_lx, eye_rx] {
        if blink > 0.72 {
            let mut pb = PathBuilder::new();
            pb.move_to(ex - 32.0, eye_y + 4.0);
            pb.quad_to(ex, eye_y + 18.0, ex + 32.0, eye_y + 4.0);
            if let Some(p) = pb.finish() {
                stroke_path(&mut pm, &p, 11.0 * lid_weight, ink);
            }
        } else if prof.eye_mode == 1 {
            // Cheerful happy arc (^ ^)
            let mut pb = PathBuilder::new();
            pb.move_to(ex - 32.0, eye_y + 10.0);
            pb.quad_to(ex, eye_y - 26.0, ex + 32.0, eye_y + 10.0);
            if let Some(p) = pb.finish() {
                stroke_path(&mut pm, &p, 12.0 * lid_weight, ink);
            }
        } else {
            let open_scale = (1.0 - blink * 0.85).max(0.18);
            let rx = look
                .and_then(|l| l.eye_width_frac)
                .map(|f| f * canvas)
                .unwrap_or_else(|| match prof.eye_mode {
                    2 => 48.0,
                    3 => 42.0,
                    _ => 46.0,
                });
            let ry = look
                .and_then(|l| l.eye_height_frac)
                .map(|f| {
                    let expr_mod = match prof.eye_mode {
                        2 => 1.08,
                        3 => 0.65,
                        4 => 0.72,
                        _ => 1.0,
                    };
                    f * canvas * expr_mod * open_scale
                })
                .unwrap_or_else(|| {
                    (match prof.eye_mode {
                        2 => 54.0,
                        3 => 32.0,
                        4 => 36.0,
                        _ => 51.0,
                    }) * open_scale
                });

            let sclera_shadow = Color::from_rgba8(214, 219, 238, 255);
            let (iris_deep, iris_mid, iris_glow) =
                if let Some([ir, ig, ib]) = look.and_then(|l| l.parsed_iris_u8()) {
                    let deep = Color::from_rgba8(
                        (ir as f32 * 0.58) as u8,
                        (ig as f32 * 0.58) as u8,
                        (ib as f32 * 0.65) as u8,
                        255,
                    );
                    let mid = Color::from_rgba8(ir, ig, ib, 255);
                    let glow = Color::from_rgba8(
                        (ir as f32 + (255.0 - ir as f32) * 0.38) as u8,
                        (ig as f32 + (255.0 - ig as f32) * 0.38) as u8,
                        (ib as f32 + (255.0 - ib as f32) * 0.42) as u8,
                        255,
                    );
                    (deep, mid, glow)
                } else {
                    (
                        Color::from_rgba8(30, 40, 94, 255),
                        Color::from_rgba8(62, 112, 206, 255),
                        Color::from_rgba8(152, 214, 255, 255),
                    )
                };
            let pupil_col = Color::from_rgba8(18, 20, 44, 255);
            let crease_col = Color::from_rgba8(ink_rgb[0], ink_rgb[1], ink_rgb[2], 145);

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

            // Layered 3-tone iris + pupil + luminous lower crescent
            let (ir_x, ir_y) = if let Some(ratio) = look.and_then(|l| l.iris_ratio) {
                let expr_shrink = if prof.eye_mode == 2 { 0.85 } else { 1.0 };
                let ix_r = (rx * ratio * expr_shrink * open_scale.sqrt()).max(2.0);
                let iy_r = (ry * ratio * expr_shrink / open_scale.sqrt())
                    .min(ry * 0.96)
                    .max(2.0);
                (ix_r, iy_r)
            } else {
                let ix_r = if prof.eye_mode == 2 { 26.0 } else { 32.0 } * open_scale.sqrt();
                let iy_r = ix_r * 1.18 * open_scale.sqrt();
                (ix_r, iy_r)
            };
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

            // Crisp catchlights governed by highlight_count / highlight_size (default preserves legacy)
            let hl_scale = look.and_then(|l| l.highlight_size).unwrap_or(1.0);
            if let Some(hl_count) = look.and_then(|l| l.highlight_count) {
                if hl_count >= 1 {
                    fill_oval(
                        &mut pm,
                        ix - ir_x * 0.36,
                        iy - ir_y * 0.32,
                        (ir_x * 0.26 * hl_scale).max(1.5),
                        (ir_y * 0.24 * hl_scale).max(1.5),
                        white,
                    );
                }
                if hl_count >= 2 {
                    fill_circle(
                        &mut pm,
                        ix + ir_x * 0.34,
                        iy + ir_y * 0.30,
                        (ir_x.min(ir_y) * 0.14 * hl_scale).max(1.2),
                        white,
                    );
                }
                if hl_count >= 3 {
                    fill_circle(
                        &mut pm,
                        ix + ir_x * 0.24,
                        iy - ir_y * 0.40,
                        (ir_x.min(ir_y) * 0.11 * hl_scale).max(1.0),
                        white,
                    );
                }
            } else {
                fill_oval(
                    &mut pm,
                    ix - ir_x * 0.38,
                    iy - ir_y * 0.34,
                    ir_x * 0.30 * hl_scale,
                    ir_y * 0.24 * hl_scale,
                    white,
                );
                fill_circle(
                    &mut pm,
                    ix + ir_x * 0.34,
                    iy + ir_y * 0.28,
                    ir_x * 0.14 * hl_scale,
                    white,
                );
                if prof.eye_mode == 5 {
                    fill_circle(
                        &mut pm,
                        ix + ir_x * 0.22,
                        iy - ir_y * 0.42,
                        ir_x * 0.13 * hl_scale,
                        white,
                    );
                }
            }

            // Bold tapered upper eyelash
            let mut lash = PathBuilder::new();
            lash.move_to(ex - rx - 6.0, eye_y - ry * 0.12);
            lash.quad_to(ex, eye_y - ry - 11.0, ex + rx + 6.0, eye_y - ry * 0.12);
            if let Some(p) = lash.finish() {
                stroke_path(&mut pm, &p, 11.5 * lid_weight, ink);
            }
            if lash_weight > 0.05 {
                // Delicate lower lash hint
                let mut low_lash = PathBuilder::new();
                low_lash.move_to(ex - rx * 0.55, eye_y + ry * 0.92);
                low_lash.quad_to(ex, eye_y + ry * 1.04, ex + rx * 0.55, eye_y + ry * 0.92);
                if let Some(p) = low_lash.finish() {
                    stroke_path(&mut pm, &p, 3.2 * lash_weight, crease_col);
                }
                // Subtle upper eyelid crease arc
                let mut crease = PathBuilder::new();
                crease.move_to(ex - rx * 0.78, eye_y - ry - 13.0);
                crease.quad_to(ex, eye_y - ry - 22.0, ex + rx * 0.78, eye_y - ry - 13.0);
                if let Some(p) = crease.finish() {
                    stroke_path(&mut pm, &p, 3.0 * lash_weight, crease_col);
                }
            }
        }
    }

    // 3. Delicate eyebrows
    let brow_base_y = eye_y - 58.0 + prof.brow_y * 0.7;
    let brow_w = 6.5 * look.and_then(|l| l.brow_weight).unwrap_or(1.0);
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
            stroke_path(&mut pm, &p, brow_w, ink);
        }
    }

    // Subtle nose shadow accent
    let nose_col = Color::from_rgba8(168, 114, 104, 150);
    fill_oval(&mut pm, 256.0, eye_y + 48.0, 4.5, 3.0, nose_col);

    // 4. Mouth (closed curve + VO lipsync viseme/openness)
    let mx = 256.0f32;
    let my = eye_y + 88.0;
    let lip_ink = if look.and_then(|l| l.parsed_lid_ink_u8()).is_some() {
        Color::from_rgba8(ink_rgb[0], ink_rgb[1], ink_rgb[2], 230)
    } else {
        Color::from_rgba8(146, 74, 78, 230)
    };
    let eff_open = state.mouth_open.max(prof.mouth_open_base).clamp(0.0, 1.0);
    let viseme_open = match state.viseme {
        Viseme::Rest | Viseme::M => eff_open,
        Viseme::F => eff_open.max(0.22),
        Viseme::I | Viseme::E => eff_open.max(0.42),
        Viseme::U | Viseme::O => eff_open.max(0.58),
        Viseme::A => eff_open.max(0.78),
    };

    if viseme_open > 0.16 {
        let m_scale = look.and_then(|l| l.mouth_width).unwrap_or(1.0);
        let (rx, ry) = match state.viseme {
            Viseme::O | Viseme::U => (
                (24.0 + viseme_open * 16.0) * m_scale,
                22.0 + viseme_open * 24.0,
            ),
            Viseme::I | Viseme::E => (
                (40.0 + viseme_open * 18.0) * m_scale,
                14.0 + viseme_open * 16.0,
            ),
            Viseme::F => (36.0 * m_scale, 12.0 + viseme_open * 10.0),
            _ => (
                (30.0 + viseme_open * 22.0) * m_scale,
                14.0 + viseme_open * 28.0,
            ),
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
        let curve = if let Some(mc) = look.and_then(|l| l.mouth_curve) {
            mc * 14.0
        } else {
            prof.mouth_smile * 12.0
        };
        let half_w = (18.0 + prof.mouth_smile.abs() * 6.0)
            * look.and_then(|l| l.mouth_width).unwrap_or(1.0);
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
    use crate::decal_paint::{paint_to_rgba, PaintOp, PaintSpec};
    use crate::world_catalog::StylePackCatalog;

    fn fnv1a(bytes: &[u8]) -> u64 {
        let mut h = 0xcbf29ce484222325u64;
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }

    struct EyeMetrics {
        iris_w: f32,
        iris_h: f32,
        iris_diam_over_face: f32,
        iris_aspect: f32,
        highlight_blobs: usize,
        ink_mean_rgb: [f32; 3],
    }

    /// Measures iris size/aspect, inside-iris catchlight count, and lid ink color from a 512x512 face RGBA buffer.
    fn measure_left_eye_metrics(
        rgba: &[u8],
        size: u32,
        iris_target: [u8; 3],
        ink_target: [u8; 3],
    ) -> EyeMetrics {
        let w = size as usize;
        let x0 = (size as f32 * 0.18) as usize;
        let x1 = (size as f32 * 0.49) as usize;
        let y0 = (size as f32 * 0.36) as usize;
        let y1 = (size as f32 * 0.72) as usize;

        // 1. Identify iris pixels by proximity to iris_target hue (excluding near-white sclera and dark ink)
        let mut min_ix = w;
        let mut max_ix = 0usize;
        let mut min_iy = size as usize;
        let mut max_iy = 0usize;
        let mut ink_sum = [0.0f32; 3];
        let mut ink_cnt = 0usize;

        let ir_t = iris_target[0] as f32;
        let ig_t = iris_target[1] as f32;
        let ib_t = iris_target[2] as f32;
        let t_mean = (ir_t + ig_t + ib_t) / 3.0;
        let tv = [ir_t - t_mean, ig_t - t_mean, ib_t - t_mean];
        let t_norm = (tv[0] * tv[0] + tv[1] * tv[1] + tv[2] * tv[2]).sqrt().max(1e-3);

        for y in y0..y1 {
            for x in x0..x1 {
                let idx = (y * w + x) * 4;
                let (r, g, b, a) = (rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]);
                if a < 180 {
                    continue;
                }
                let luma = r as f32 * 0.299 + g as f32 * 0.587 + b as f32 * 0.114;
                let chroma = (r.max(g).max(b) - r.min(g).min(b)) as f32;
                let dist_iris = ((r as f32 - ir_t).powi(2)
                    + (g as f32 - ig_t).powi(2)
                    + (b as f32 - ib_t).powi(2))
                .sqrt();
                let dist_ink = ((r as f32 - ink_target[0] as f32).powi(2)
                    + (g as f32 - ink_target[1] as f32).powi(2)
                    + (b as f32 - ink_target[2] as f32).powi(2))
                .sqrt();
                let p_mean = (r as f32 + g as f32 + b as f32) / 3.0;
                let pv = [r as f32 - p_mean, g as f32 - p_mean, b as f32 - p_mean];
                let p_norm = (pv[0] * pv[0] + pv[1] * pv[1] + pv[2] * pv[2]).sqrt().max(1e-3);
                let hue_cos = (pv[0] * tv[0] + pv[1] * tv[1] + pv[2] * tv[2]) / (p_norm * t_norm);
                // Iris mid/deep/glow pixels share iris hue direction and are distinct from lid ink
                if chroma > 28.0 && hue_cos > 0.85 && dist_iris < 115.0 && dist_ink > 45.0 {
                    min_ix = min_ix.min(x);
                    max_ix = max_ix.max(x);
                    min_iy = min_iy.min(y);
                    max_iy = max_iy.max(y);
                }
                // Upper lid / brow ink pixels (darkest non-pupil pixels in upper eye band)
                if luma < 72.0 && y < (size as f32 * 0.50) as usize {
                    ink_sum[0] += r as f32;
                    ink_sum[1] += g as f32;
                    ink_sum[2] += b as f32;
                    ink_cnt += 1;
                }
            }
        }

        let iris_w = if max_ix >= min_ix {
            (max_ix - min_ix + 1) as f32
        } else {
            0.0
        };
        let iris_h = if max_iy >= min_iy {
            (max_iy - min_iy + 1) as f32
        } else {
            0.0
        };
        let iris_diam_over_face = ((iris_w + iris_h) * 0.5) / size as f32;
        let iris_aspect = if iris_h > 0.0 { iris_w / iris_h } else { 0.0 };

        // 2. Count connected components of pure-white highlight blobs strictly inside the iris ellipse
        let mut hl_blobs = 0usize;
        if iris_w > 4.0 && iris_h > 4.0 {
            let cx = (min_ix + max_ix) as f32 * 0.5;
            let cy = (min_iy + max_iy) as f32 * 0.5;
            let rx = (iris_w * 0.46).max(1.0);
            let ry = (iris_h * 0.46).max(1.0);
            let bw = max_ix - min_ix + 1;
            let bh = max_iy - min_iy + 1;
            let mut mask = vec![false; bw * bh];
            for ly in 0..bh {
                for lx in 0..bw {
                    let gx = min_ix + lx;
                    let gy = min_iy + ly;
                    let dx = (gx as f32 - cx) / rx;
                    let dy = (gy as f32 - cy) / ry;
                    if dx * dx + dy * dy <= 0.88 {
                        let idx = (gy * w + gx) * 4;
                        if rgba[idx] > 235
                            && rgba[idx + 1] > 235
                            && rgba[idx + 2] > 235
                            && rgba[idx + 3] > 200
                        {
                            mask[ly * bw + lx] = true;
                        }
                    }
                }
            }
            let mut visited = vec![false; bw * bh];
            for ly in 0..bh {
                for lx in 0..bw {
                    let start = ly * bw + lx;
                    if !mask[start] || visited[start] {
                        continue;
                    }
                    let mut stack = vec![(lx, ly)];
                    visited[start] = true;
                    let mut area = 0usize;
                    while let Some((px, py)) = stack.pop() {
                        area += 1;
                        for (dx, dy) in [(-1isize, 0), (1, 0), (0, -1), (0, 1)] {
                            let nx = px as isize + dx;
                            let ny = py as isize + dy;
                            if nx >= 0 && ny >= 0 && (nx as usize) < bw && (ny as usize) < bh {
                                let ni = ny as usize * bw + nx as usize;
                                if mask[ni] && !visited[ni] {
                                    visited[ni] = true;
                                    stack.push((nx as usize, ny as usize));
                                }
                            }
                        }
                    }
                    if area >= 6 {
                        hl_blobs += 1;
                    }
                }
            }
        }

        let ink_mean_rgb = if ink_cnt > 0 {
            [
                ink_sum[0] / ink_cnt as f32,
                ink_sum[1] / ink_cnt as f32,
                ink_sum[2] / ink_cnt as f32,
            ]
        } else {
            [0.0; 3]
        };

        EyeMetrics {
            iris_w,
            iris_h,
            iris_diam_over_face,
            iris_aspect,
            highlight_blobs: hl_blobs,
            ink_mean_rgb,
        }
    }

    #[test]
    fn face_atlas_supports_all_39_expressions_and_produces_non_empty_alpha() {
        assert_eq!(supported_expressions().len(), 39);
        for &expr in supported_expressions() {
            let st_none = FaceState {
                expr: expr.to_string(),
                glasses: GlassesStyle::Round,
                ..Default::default()
            };
            let st_empty = FaceState {
                look_style: Some(FaceLook::default()),
                ..st_none.clone()
            };
            let rgba_none = rasterize_face_rgba(&st_none);
            let rgba_empty = rasterize_face_rgba(&st_empty);
            assert_eq!(rgba_none.len(), (FACE_TEX_SIZE * FACE_TEX_SIZE * 4) as usize);
            assert_eq!(
                fnv1a(&rgba_none),
                fnv1a(&rgba_empty),
                "empty FaceLook must be bit-identical to legacy None for '{expr}'"
            );
            assert_eq!(st_none.cache_key(), st_empty.cache_key());
            let opaque_px = rgba_none.chunks_exact(4).filter(|p| p[3] > 200).count();
            assert!(
                opaque_px > 5_000,
                "expression '{}' drew too few pixels: {}",
                expr,
                opaque_px
            );
        }
    }

    #[test]
    fn decal_face_preset_legacy_styles_use_data_table_and_remain_distinct() {
        let mut hashes = Vec::new();
        for style in ["anime", "sharp", "happy", "wink"] {
            let spec = PaintSpec {
                version: 1,
                size: [256, 256],
                ops: vec![
                    PaintOp::Fill {
                        color: "#f4d2cb".into(),
                    },
                    PaintOp::FacePreset {
                        eye_style: style.into(),
                        iris_color: "#2c64a8".into(),
                        lash_weight: 1.0,
                        blush_strength: 0.45,
                        brow_angle: 0.0,
                        mouth_shape: "smile".into(),
                        face_look: None,
                    },
                ],
            };
            let rgba_a = paint_to_rgba(&spec).expect("paint legacy face preset");
            let rgba_b = paint_to_rgba(&spec).expect("paint legacy face preset repeat");
            assert_eq!(rgba_a, rgba_b, "FacePreset '{style}' must be deterministic");
            hashes.push((style, fnv1a(&rgba_a)));
        }
        // anime != sharp != happy; happy == wink (same eyeHeightFrac in table)
        assert_ne!(hashes[0].1, hashes[1].1);
        assert_ne!(hashes[1].1, hashes[2].1);
        assert_eq!(hashes[2].1, hashes[3].1);
    }

    #[test]
    fn face_look_storybook_data_and_extreme_json_second_look_shift_metrics_and_emit_sheet() {
        let cat = StylePackCatalog::load_embedded();
        let sb_pack = cat.find("storybook_soft").expect("storybook_soft pack");
        let sb_look = sb_pack
            .face_style
            .as_ref()
            .expect("storybook_soft faceStyle")
            .to_face_look();
        sb_look.validate().expect("storybook_soft faceLook valid");

        let sb_rgba = rasterize_face_rgba(&FaceState {
            expr: "senang".into(),
            look_style: Some(sb_look.clone()),
            ..Default::default()
        });
        let sb_m =
            measure_left_eye_metrics(&sb_rgba, FACE_TEX_SIZE, [0x2f, 0x6f, 0xd0], [0x2b, 0x19, 0x10]);
        assert!(
            (0.10..=0.14).contains(&sb_m.iris_diam_over_face),
            "storybook iris_diameter/face_width expected in [0.10, 0.14], got {:.4} (w={}, h={})",
            sb_m.iris_diam_over_face,
            sb_m.iris_w,
            sb_m.iris_h
        );
        assert!(
            (0.90..=1.10).contains(&sb_m.iris_aspect),
            "storybook iris aspect w/h expected in [0.90, 1.10], got {:.3}",
            sb_m.iris_aspect
        );
        assert_eq!(
            sb_m.highlight_blobs, 2,
            "storybook face must render 2 crisp highlights inside iris"
        );
        assert!(
            sb_m.ink_mean_rgb[0] > sb_m.ink_mean_rgb[2] + 10.0,
            "storybook ink must be warm brown (R > B), got {:?}",
            sb_m.ink_mean_rgb
        );

        // Generic proof: second extreme FaceLook supplied purely as JSON without touching Rust logic
        let narrow_json = r##"{
            "eyeWidthFrac": 0.090,
            "eyeHeightFrac": 0.032,
            "irisRatio": 0.44,
            "irisHex": "#209c56",
            "highlightCount": 0,
            "lidInkHex": "#0a1c44",
            "lidWeight": 1.4,
            "lashWeight": 0.0,
            "blushStrength": 0.0,
            "browWeight": 1.3,
            "mouthWidth": 1.15,
            "mouthCurve": -0.35
        }"##;
        let narrow_look: FaceLook =
            serde_json::from_str(narrow_json).expect("deserialize narrow JSON FaceLook");
        narrow_look.validate().expect("narrow FaceLook valid");

        let narrow_rgba = rasterize_face_rgba(&FaceState {
            expr: "senang".into(),
            look_style: Some(narrow_look.clone()),
            ..Default::default()
        });
        let narrow_m = measure_left_eye_metrics(
            &narrow_rgba,
            FACE_TEX_SIZE,
            [0x20, 0x9c, 0x56],
            [0x0a, 0x1c, 0x44],
        );
        assert!(
            narrow_m.iris_diam_over_face < sb_m.iris_diam_over_face * 0.72,
            "narrow FaceLook iris ratio ({:.4}) must be smaller than storybook ({:.4})",
            narrow_m.iris_diam_over_face,
            sb_m.iris_diam_over_face
        );
        assert!(
            narrow_m.iris_aspect > 1.5,
            "narrow FaceLook iris aspect w/h must be wide (> 1.5), got {:.3}",
            narrow_m.iris_aspect
        );
        assert_eq!(
            narrow_m.highlight_blobs, 0,
            "narrow FaceLook highlightCount=0 must draw 0 highlights"
        );
        assert!(
            narrow_m.ink_mean_rgb[2] > narrow_m.ink_mean_rgb[0] + 15.0,
            "narrow FaceLook dark-blue ink must have B > R, got {:?}",
            narrow_m.ink_mean_rgb
        );

        // Also verify decal_paint::FacePreset consumes the exact same FaceLook struct
        let paint_with_look = |fl: &FaceLook| -> Vec<u8> {
            paint_to_rgba(&PaintSpec {
                version: 1,
                size: [256, 256],
                ops: vec![
                    PaintOp::Fill {
                        color: "#f4d2cb".into(),
                    },
                    PaintOp::FacePreset {
                        eye_style: "anime".into(),
                        iris_color: "#355c9a".into(),
                        lash_weight: 1.0,
                        blush_strength: 0.45,
                        brow_angle: 0.0,
                        mouth_shape: "smile".into(),
                        face_look: Some(fl.clone()),
                    },
                ],
            })
            .expect("decal FacePreset with FaceLook")
        };
        let decal_sb = paint_with_look(&sb_look);
        let decal_narrow = paint_with_look(&narrow_look);
        assert_ne!(
            fnv1a(&decal_sb),
            fnv1a(&decal_narrow),
            "decal_paint::FacePreset must respond to continuous FaceLook parameters"
        );

        // Emit 3x2 contact sheet (netral/senang/kaget x 2 looks) to target/ for human visual inspection
        let exprs = ["netral", "senang", "kaget"];
        let looks = [&sb_look, &narrow_look];
        let tile = 256u32;
        let sheet_w = tile * exprs.len() as u32;
        let sheet_h = tile * looks.len() as u32;
        let mut sheet = vec![0u8; (sheet_w * sheet_h * 4) as usize];
        let skin_bg = [244u8, 210u8, 203u8];
        for (row, &look) in looks.iter().enumerate() {
            for (col, &expr) in exprs.iter().enumerate() {
                let face = rasterize_face_rgba(&FaceState {
                    expr: expr.into(),
                    look_style: Some(look.clone()),
                    ..Default::default()
                });
                for ty in 0..tile {
                    for tx in 0..tile {
                        let sx = (tx * 2) as usize;
                        let sy = (ty * 2) as usize;
                        let si = (sy * FACE_TEX_SIZE as usize + sx) * 4;
                        let a = face[si + 3] as f32 / 255.0;
                        let r = (face[si] as f32 * a + skin_bg[0] as f32 * (1.0 - a)) as u8;
                        let g = (face[si + 1] as f32 * a + skin_bg[1] as f32 * (1.0 - a)) as u8;
                        let b = (face[si + 2] as f32 * a + skin_bg[2] as f32 * (1.0 - a)) as u8;
                        let dx = col as u32 * tile + tx;
                        let dy = row as u32 * tile + ty;
                        let di = ((dy * sheet_w + dx) * 4) as usize;
                        sheet[di..di + 4].copy_from_slice(&[r, g, b, 255]);
                    }
                }
            }
        }
        let png = crate::encode_rgba_png(sheet_w, sheet_h, sheet)
            .expect("encode face contact sheet png");
        let out_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/face_look_contact_sheet.png");
        if let Some(parent) = out_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&out_path, &png).expect("write face_look_contact_sheet.png");
        assert!(out_path.exists() && png.len() > 2000);
    }
}
