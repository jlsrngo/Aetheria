//! Tahap 1 (Blender-Lite) — Clean anime head base mesh with Shape-Key morphs & 1:1 planar face UV,
//! plus parametric painterly anime face texture generator (`tiny-skia`).

use crate::decal_paint::parse_hex_color;
use crate::mesh::{MeshData, Vertex};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LinearGradient, Paint, PathBuilder, Pixmap, Point,
    RadialGradient, Rect, SpreadMode, Stroke, Transform,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeHeadMorphs {
    /// Cheek softness/fullness in `[0.0, 1.0]` (default `0.65` for cute Ghibli youth).
    pub cheek_fullness: f32,
    /// Chin pointiness in `[0.0, 1.0]` (default `0.35`, softer than sharp V-cone).
    pub chin_sharpness: f32,
    /// Jaw width multiplier in `[0.75, 1.25]` (default `1.0`).
    pub jaw_width: f32,
    /// Vertical face length multiplier in `[0.85, 1.20]` (default `1.0`).
    pub face_length: f32,
    /// Overall head scale in `[0.7, 1.4]` (default `1.0`).
    pub head_scale: f32,
}

impl Default for AnimeHeadMorphs {
    fn default() -> Self {
        Self {
            cheek_fullness: 0.65,
            chin_sharpness: 0.35,
            jaw_width: 1.0,
            face_length: 1.0,
            head_scale: 1.0,
        }
    }
}

impl AnimeHeadMorphs {
    pub fn validate(&self) -> Result<(), String> {
        let checks = [
            ("cheekFullness", self.cheek_fullness, 0.0, 1.0),
            ("chinSharpness", self.chin_sharpness, 0.0, 1.0),
            ("jawWidth", self.jaw_width, 0.75, 1.25),
            ("faceLength", self.face_length, 0.85, 1.20),
            ("headScale", self.head_scale, 0.70, 1.40),
        ];
        for (name, v, lo, hi) in checks {
            if !v.is_finite() || v < lo || v > hi {
                return Err(format!(
                    "[PERIKSA] animeHeadMorphs.{} = {:?} harus dalam [{}; {}]",
                    name, v, lo, hi
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeFacePaintSpec {
    pub skin_hex: String,
    pub iris_hex: String,
    pub lash_hex: String,
    pub blush_strength: f32, // 0.0..=1.0
    pub eye_scale: f32,      // 0.75..=1.35
    pub mouth_smile: f32,    // -1.0..=1.0 (0 = neutral curious)
}

impl Default for AnimeFacePaintSpec {
    fn default() -> Self {
        Self {
            skin_hex: "#f3cdb0".into(),
            iris_hex: "#323a38".into(),
            lash_hex: "#161316".into(),
            blush_strength: 0.65,
            eye_scale: 1.05,
            mouth_smile: 0.05,
        }
    }
}

/// Builds a sculpted anime head base mesh (`anime_head_v1`) with **1:1 orthographic planar front UV**.
/// Front-facing vertices (`z >= -0.015`) map linearly `(x, y) -> (u, v)` without equirectangular
/// distortion, so circular eyes painted on a square canvas stay perfectly round in 3D.
pub fn build_anime_head_planar_uv(morphs: AnimeHeadMorphs) -> Result<MeshData, String> {
    morphs.validate()?;
    let rings = 28u32;
    let segs = 36u32;
    let mut vertices = Vec::with_capacity(((rings + 1) * (segs + 1)) as usize);
    let mut indices = Vec::with_capacity((rings * segs * 6) as usize);

    for iy in 0..=rings {
        let rv = iy as f32 / rings as f32;
        let phi = rv * PI;
        let sin_p = phi.sin();
        let cos_p = phi.cos();

        for ix in 0..=segs {
            let ru = ix as f32 / segs as f32;
            let theta = (ru - 0.5) * TAU;
            let sx = sin_p * theta.sin();
            let sy = cos_p;
            let sz = sin_p * theta.cos();

            let mut x = sx * 0.118 * morphs.jaw_width.sqrt();
            let mut y = sy * 0.130 * morphs.face_length;
            let mut z = sz * 0.118;

            if sy < 0.0 {
                let t = (-sy).clamp(0.0, 1.0);
                let taper_strength = 0.22 + 0.24 * morphs.chin_sharpness;
                x *= (1.0 - taper_strength * t.powf(1.5)) * (0.9 + 0.1 * morphs.jaw_width);
                let front_mask = sz.max(0.0);
                z *= 1.0 - 0.18 * t.powf(1.5);
                z += front_mask * 0.009 * (1.0 - (t - 0.70).abs() * 2.4).max(0.0);

                // Soft Ghibli cheek fullness
                let cheek = (-((sy + 0.26) / 0.26).powi(2)).exp() * sx.abs().powf(0.75);
                x += sx.signum() * cheek * (0.006 + 0.012 * morphs.cheek_fullness);
                z += front_mask * cheek * (0.004 + 0.008 * morphs.cheek_fullness);
                y -= (0.004 + 0.006 * morphs.chin_sharpness) * t.powf(2.0);
            } else {
                z *= 1.0 + 0.06 * sy;
            }

            // Gentle sculpted anime nose profile (visible at 90° side view, clean from front)
            let nose_y = (-((sy + 0.14) / 0.085).powi(2)).exp();
            let nose_x = (-(sx / 0.075).powi(2)).exp();
            if sz > 0.60 {
                z += nose_y * nose_x * 0.015;
            }
            // Subtle eye-socket concavity so painted eyes wrap naturally at 3/4 & 90° angles
            let eye_y = (-((sy + 0.03) / 0.14).powi(2)).exp();
            let eye_x = (-((sx.abs() - 0.34) / 0.18).powi(2)).exp();
            if sz > 0.55 {
                z -= eye_y * eye_x * 0.0055;
            }

            let pos = Vec3::new(x, y, z) * morphs.head_scale;

            // Sphere-transferred smooth anime face normal (§0.2 #2):
            // Prevents ugly jagged nose/cheek cel-shadow blotches at 3/4 and 90° angles!
            let smooth_n = Vec3::new(
                pos.x / (0.118 * morphs.head_scale),
                (pos.y - 0.010 * morphs.head_scale) / (0.130 * morphs.head_scale),
                (pos.z + 0.015 * morphs.head_scale) / (0.118 * morphs.head_scale),
            )
            .normalize_or_zero();

            // 1:1 planar orthographic UV for front hemisphere (+Z); back hemisphere samples clean skin corner
            let uv = if sz >= -0.05 {
                let pu = (0.5 + (x / 0.26)).clamp(0.06, 0.94);
                let pv = (0.5 - (y / 0.26)).clamp(0.06, 0.94);
                [pu, pv]
            } else {
                [0.02, 0.02]
            };

            vertices.push(Vertex {
                pos: pos.to_array(),
                normal: smooth_n.to_array(),
                smooth_normal: smooth_n.to_array(),
                uv,
            });
        }
    }

    let stride = segs + 1;
    for iy in 0..rings {
        for ix in 0..segs {
            let a = iy * stride + ix;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }

    // Keep sphere-transferred normals intact for clean anime 360° face shading!
    let mut mesh = MeshData { vertices, indices };
    mesh.compute_welded_smooth_normals();
    Ok(mesh)
}

fn color_scale(c: Color, mul: f32, alpha: f32) -> Color {
    Color::from_rgba(
        (c.red() * mul).clamp(0.0, 1.0),
        (c.green() * mul).clamp(0.0, 1.0),
        (c.blue() * mul).clamp(0.0, 1.0),
        alpha.clamp(0.0, 1.0),
    )
    .unwrap_or(Color::WHITE)
}

/// Renders a 1024x1024 straight-RGBA8 anime face texture designed for `build_anime_head_planar_uv`.
pub fn paint_anime_face_planar(spec: &AnimeFacePaintSpec) -> Result<Vec<u8>, String> {
    let skin = parse_hex_color(&spec.skin_hex, "face.skinHex")?;
    let iris = parse_hex_color(&spec.iris_hex, "face.irisHex")?;
    let lash = parse_hex_color(&spec.lash_hex, "face.lashHex")?;
    let eye_s = spec.eye_scale.clamp(0.75, 1.35);
    let blush_a = spec.blush_strength.clamp(0.0, 1.0);
    let smile = spec.mouth_smile.clamp(-1.0, 1.0);

    let w = 1024u32;
    let h = 1024u32;
    let mut pm = Pixmap::new(w, h).ok_or_else(|| "Failed to allocate face pixmap".to_string())?;

    // Warm painterly skin gradient
    let mut bg = Paint::default();
    bg.shader = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(0.0, h as f32),
        vec![
            GradientStop::new(0.0, color_scale(skin, 1.0, 1.0)),
            GradientStop::new(0.60, skin),
            GradientStop::new(0.92, color_scale(skin, 0.91, 1.0)),
            GradientStop::new(1.0, color_scale(skin, 0.85, 1.0)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .ok_or_else(|| "Failed to build skin gradient".to_string())?;
    pm.fill_rect(
        Rect::from_xywh(0.0, 0.0, w as f32, h as f32).unwrap(),
        &bg,
        Transform::identity(),
        None,
    );

    // Soft painterly cheek blush
    if blush_a > 0.01 {
        for cx in [338.0f32, 686.0f32] {
            let mut bp = Paint::default();
            bp.shader = RadialGradient::new(
                Point::from_xy(cx, 616.0),
                Point::from_xy(cx, 616.0),
                86.0,
                vec![
                    GradientStop::new(0.0, Color::from_rgba(0.89, 0.50, 0.43, 0.52 * blush_a).unwrap()),
                    GradientStop::new(0.65, Color::from_rgba(0.91, 0.58, 0.50, 0.22 * blush_a).unwrap()),
                    GradientStop::new(1.0, Color::from_rgba(0.91, 0.58, 0.50, 0.0).unwrap()),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            )
            .unwrap();
            let mut pb = PathBuilder::new();
            pb.push_circle(cx, 616.0, 86.0);
            if let Some(path) = pb.finish() {
                pm.fill_path(&path, &bp, FillRule::Winding, Transform::identity(), None);
            }
        }
    }

    // Large, round, distortion-free Ghibli anime eyes (true 1:1 planar UV!)
    for &(ex, dir) in &[(386.0f32, -1.0f32), (638.0f32, 1.0f32)] {
        let ey = 516.0f32;
        let rx = 64.0 * eye_s;
        let ry = 60.0 * eye_s;

        // Sclera
        let mut sp = Paint::default();
        sp.set_color(Color::from_rgba8(250, 246, 238, 255));
        sp.anti_alias = true;
        if let Some(path) = PathBuilder::from_oval(Rect::from_xywh(ex - rx, ey - ry, rx * 2.0, ry * 2.0).unwrap()) {
            pm.fill_path(&path, &sp, FillRule::Winding, Transform::identity(), None);
        }

        // Upper sclera shadow
        let mut sh = Paint::default();
        sh.set_color(Color::from_rgba8(192, 182, 174, 155));
        sh.anti_alias = true;
        if let Some(path) = PathBuilder::from_oval(Rect::from_xywh(ex - rx * 0.96, ey - ry * 0.96, rx * 1.92, ry * 0.65).unwrap()) {
            pm.fill_path(&path, &sh, FillRule::Winding, Transform::identity(), None);
        }

        // Expressive dark iris
        let ix = ex - dir * 5.0;
        let iy = ey + 3.0;
        let irx = 46.0 * eye_s;
        let iry = 50.0 * eye_s;
        let mut ip = Paint::default();
        ip.shader = RadialGradient::new(
            Point::from_xy(ix, iy + 14.0),
            Point::from_xy(ix, iy),
            iry,
            vec![
                GradientStop::new(0.0, color_scale(iris, 1.35, 1.0)),
                GradientStop::new(0.62, iris),
                GradientStop::new(1.0, color_scale(iris, 0.45, 1.0)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap();
        ip.anti_alias = true;
        if let Some(path) = PathBuilder::from_oval(Rect::from_xywh(ix - irx, iy - iry, irx * 2.0, iry * 2.0).unwrap()) {
            pm.fill_path(&path, &ip, FillRule::Winding, Transform::identity(), None);
        }

        // Deep pupil
        let mut pp = Paint::default();
        pp.set_color(Color::from_rgba8(12, 14, 18, 255));
        pp.anti_alias = true;
        let mut pb = PathBuilder::new();
        pb.push_circle(ix, iy + 2.0, 23.0 * eye_s);
        if let Some(path) = pb.finish() {
            pm.fill_path(&path, &pp, FillRule::Winding, Transform::identity(), None);
        }

        // Crisp specular catchlights
        let mut hp = Paint::default();
        hp.set_color(Color::from_rgba8(255, 255, 255, 248));
        hp.anti_alias = true;
        let mut pb1 = PathBuilder::new();
        pb1.push_circle(ix - 17.0 * eye_s, iy - 19.0 * eye_s, 14.5 * eye_s);
        if let Some(path) = pb1.finish() {
            pm.fill_path(&path, &hp, FillRule::Winding, Transform::identity(), None);
        }
        let mut pb2 = PathBuilder::new();
        pb2.push_circle(ix + 16.0 * eye_s, iy + 18.0 * eye_s, 6.2 * eye_s);
        if let Some(path) = pb2.finish() {
            pm.fill_path(&path, &hp, FillRule::Winding, Transform::identity(), None);
        }

        // Thick painterly upper eyelash arch
        let mut lp = Paint::default();
        lp.set_color(lash);
        lp.anti_alias = true;
        let mut lpb = PathBuilder::new();
        lpb.move_to(ex - rx * 1.12, ey + 6.0);
        lpb.cubic_to(ex - rx * 0.65, ey - ry * 1.24, ex + rx * 0.65, ey - ry * 1.24, ex + rx * 1.12, ey + 6.0);
        let mut st = Stroke::default();
        st.width = 16.0 * eye_s;
        st.line_cap = LineCap::Round;
        if let Some(path) = lpb.finish() {
            pm.stroke_path(&path, &lp, &st, Transform::identity(), None);
        }

        // Subtle lower lash accent
        let mut llpb = PathBuilder::new();
        llpb.move_to(ex - rx * 0.65, ey + ry * 0.92);
        llpb.cubic_to(ex - rx * 0.2, ey + ry * 1.08, ex + rx * 0.2, ey + ry * 1.08, ex + rx * 0.65, ey + ry * 0.92);
        let mut llst = Stroke::default();
        llst.width = 4.5;
        llst.line_cap = LineCap::Round;
        if let Some(path) = llpb.finish() {
            pm.stroke_path(&path, &lp, &llst, Transform::identity(), None);
        }

        // Delicate eyelid crease
        let mut ep = Paint::default();
        ep.set_color(Color::from_rgba8(110, 74, 58, 175));
        ep.anti_alias = true;
        let mut epb = PathBuilder::new();
        epb.move_to(ex - rx * 0.72, ey - ry * 1.12);
        epb.cubic_to(ex - rx * 0.2, ey - ry * 1.38, ex + rx * 0.25, ey - ry * 1.38, ex + rx * 0.72, ey - ry * 1.08);
        let mut est = Stroke::default();
        est.width = 4.2;
        est.line_cap = LineCap::Round;
        if let Some(path) = epb.finish() {
            pm.stroke_path(&path, &ep, &est, Transform::identity(), None);
        }

        // Soft expressive eyebrow
        let mut brp = Paint::default();
        brp.set_color(color_scale(lash, 1.15, 0.92));
        brp.anti_alias = true;
        let mut brpb = PathBuilder::new();
        brpb.move_to(ex - rx * 0.85, ey - ry * 1.56 + dir * 6.0);
        brpb.cubic_to(ex - rx * 0.2, ey - ry * 1.78, ex + rx * 0.3, ey - ry * 1.75, ex + rx * 0.85, ey - ry * 1.48 - dir * 6.0);
        let mut brst = Stroke::default();
        brst.width = 9.0;
        brst.line_cap = LineCap::Round;
        if let Some(path) = brpb.finish() {
            pm.stroke_path(&path, &brp, &brst, Transform::identity(), None);
        }
    }

    // Subtle nose shadow
    let mut np = Paint::default();
    np.set_color(Color::from_rgba8(152, 98, 74, 210));
    np.anti_alias = true;
    let mut npb = PathBuilder::new();
    npb.move_to(506.0, 622.0);
    npb.line_to(518.0, 638.0);
    npb.line_to(509.0, 646.0);
    let mut nst = Stroke::default();
    nst.width = 5.5;
    nst.line_cap = LineCap::Round;
    if let Some(path) = npb.finish() {
        pm.stroke_path(&path, &np, &nst, Transform::identity(), None);
    }

    // Delicate anime mouth
    let mut mp = Paint::default();
    mp.set_color(Color::from_rgba8(116, 62, 50, 235));
    mp.anti_alias = true;
    let mut mpb = PathBuilder::new();
    let mid_y = 720.0 + smile * 14.0;
    mpb.move_to(478.0, 720.0);
    mpb.cubic_to(498.0, mid_y, 526.0, mid_y, 546.0, 718.0);
    let mut mst = Stroke::default();
    mst.width = 6.5;
    mst.line_cap = LineCap::Round;
    if let Some(path) = mpb.finish() {
        pm.stroke_path(&path, &mp, &mst, Transform::identity(), None);
    }

    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for px in pm.pixels() {
        let c = px.demultiply();
        out.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g1_anime_head_planar_uv_and_face_paint_are_deterministic() {
        let m1 = build_anime_head_planar_uv(AnimeHeadMorphs::default()).expect("head 1");
        let m2 = build_anime_head_planar_uv(AnimeHeadMorphs::default()).expect("head 2");
        assert_eq!(
            bytemuck::cast_slice::<Vertex, u8>(&m1.vertices),
            bytemuck::cast_slice::<Vertex, u8>(&m2.vertices)
        );
        for v in &m1.vertices {
            assert!(v.uv[0] >= 0.0 && v.uv[0] <= 1.0 && v.uv[1] >= 0.0 && v.uv[1] <= 1.0);
        }

        let f1 = paint_anime_face_planar(&AnimeFacePaintSpec::default()).expect("face 1");
        let f2 = paint_anime_face_planar(&AnimeFacePaintSpec::default()).expect("face 2");
        assert_eq!(f1, f2);
        assert_eq!(f1.len(), 1024 * 1024 * 4);
    }

    #[test]
    fn g2_rejects_invalid_head_morphs() {
        let mut bad = AnimeHeadMorphs::default();
        bad.cheek_fullness = 2.5;
        assert!(build_anime_head_planar_uv(bad).unwrap_err().contains("[PERIKSA]"));
    }
}
