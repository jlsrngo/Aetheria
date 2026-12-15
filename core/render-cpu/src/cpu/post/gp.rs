//! CPU Grease Pencil stroke & fill rasterizer for `jolteon-cpu`.
//!
//! Rasterizes evaluated GP stroke capsules (round/flat caps, bevel/sharp/round
//! miter joints, dots/squares with aspect & rotation, hardness falloff,
//! lighting), triangulated fill polygons, per-layer accumulation with
//! isolated holdout revealage, multi-mask alpha clipping, scene + intra-GP
//! 3D depth testing, and Blender GP layer blend modes.

/// One CPU Grease Pencil stroke segment in world space.
#[derive(Clone, Copy, Debug)]
pub struct CpuGpStrokeSegment {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub color_a: [f32; 4],
    pub color_b: [f32; 4],
    pub radius_a: f32,
    pub radius_b: f32,
    pub holdout: bool,
}

/// One CPU Grease Pencil fill triangle in world space.
#[derive(Clone, Copy, Debug)]
pub struct CpuGpFillTriangle {
    pub p0: [f32; 3],
    pub p1: [f32; 3],
    pub p2: [f32; 3],
    pub color: [f32; 4],
    pub holdout: bool,
}

/// Layer blend mode matching `GpBlendMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CpuGpBlendMode {
    #[default]
    Regular,
    Multiply,
    Add,
    Subtract,
    Divide,
    HardLight,
    Overlay,
}

/// One CPU Grease Pencil layer of fills and stroke segments.
#[derive(Clone, Debug, Default)]
pub struct CpuGpLayer {
    pub opacity: f32,
    pub blend_mode: CpuGpBlendMode,
    pub fills: Vec<CpuGpFillTriangle>,
    pub segments: Vec<CpuGpStrokeSegment>,
}

/// Corner join style for extended CPU GP strokes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CpuGpCornerType {
    #[default]
    Round,
    Bevel,
    Sharp,
}

/// Stroke primitive shape for extended CPU GP segments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CpuGpDotShape {
    #[default]
    Line,
    Dot,
    Square,
}

/// Light kind for CPU GP stroke & fill lighting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CpuGpLightKind {
    #[default]
    Point,
    Spot,
    Sun,
    Ambient,
}

/// Light descriptor for CPU GP lighting (`use_lights`).
#[derive(Clone, Copy, Debug, Default)]
pub struct CpuGpLight {
    pub pos: [f32; 3],
    /// Emission direction (from light toward the scene) for `Sun` and `Spot`.
    pub dir: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
    pub spot_cos: f32,
    pub kind: CpuGpLightKind,
}

impl CpuGpLight {
    pub fn ambient(color: [f32; 3], intensity: f32) -> Self {
        Self {
            color,
            intensity,
            kind: CpuGpLightKind::Ambient,
            ..Default::default()
        }
    }

    pub fn sun(dir: [f32; 3], color: [f32; 3], intensity: f32) -> Self {
        Self {
            dir,
            color,
            intensity,
            kind: CpuGpLightKind::Sun,
            ..Default::default()
        }
    }

    pub fn point(pos: [f32; 3], color: [f32; 3], intensity: f32) -> Self {
        Self {
            pos,
            color,
            intensity,
            kind: CpuGpLightKind::Point,
            ..Default::default()
        }
    }

    pub fn spot(
        pos: [f32; 3],
        dir: [f32; 3],
        color: [f32; 3],
        intensity: f32,
        spot_cos: f32,
    ) -> Self {
        Self {
            pos,
            dir,
            color,
            intensity,
            spot_cos,
            kind: CpuGpLightKind::Spot,
        }
    }
}

/// Fill style mode matching GPU `GP_FILL_STYLE_*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CpuGpFillStyle {
    #[default]
    Solid,
    LinearGradient,
    RadialGradient,
    Texture,
}

/// Bitmap texture image (sRGB RGBA8 pixels decoded to linear RGBA on sample).
#[derive(Clone, Debug, PartialEq)]
pub struct CpuGpTexture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl CpuGpTexture {
    /// Bilinearly samples sRGB RGBA8 texels and returns linear `[r, g, b, a]`.
    pub fn sample_linear(&self, u: f32, v: f32, clamp_uv: bool) -> [f32; 4] {
        if self.width == 0 || self.height == 0 || self.rgba.len() < (self.width as usize * self.height as usize * 4) {
            return [1.0, 1.0, 1.0, 1.0];
        }
        let w = self.width as i32;
        let h = self.height as i32;
        let (x0, x1, tx) = if clamp_uv {
            let fx = (u.clamp(0.0, 1.0) * self.width as f32 - 0.5).clamp(0.0, (self.width - 1) as f32);
            let x0 = fx.floor() as u32;
            (x0, (x0 + 1).min(self.width - 1), fx - x0 as f32)
        } else {
            let fx = u.rem_euclid(1.0) * self.width as f32 - 0.5;
            let f0 = fx.floor();
            let x0 = (f0 as i32).rem_euclid(w) as u32;
            (x0, (x0 + 1) % self.width, fx - f0)
        };
        let (y0, y1, ty) = if clamp_uv {
            let fy = (v.clamp(0.0, 1.0) * self.height as f32 - 0.5).clamp(0.0, (self.height - 1) as f32);
            let y0 = fy.floor() as u32;
            (y0, (y0 + 1).min(self.height - 1), fy - y0 as f32)
        } else {
            let fy = v.rem_euclid(1.0) * self.height as f32 - 0.5;
            let f0 = fy.floor();
            let y0 = (f0 as i32).rem_euclid(h) as u32;
            (y0, (y0 + 1) % self.height, fy - f0)
        };
        let fetch = |x: u32, y: u32| -> [f32; 4] {
            let i = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
            [
                crate::ir::srgb_to_linear(self.rgba[i] as f32 / 255.0),
                crate::ir::srgb_to_linear(self.rgba[i + 1] as f32 / 255.0),
                crate::ir::srgb_to_linear(self.rgba[i + 2] as f32 / 255.0),
                self.rgba[i + 3] as f32 / 255.0,
            ]
        };
        let c00 = fetch(x0, y0);
        let c10 = fetch(x1, y0);
        let c01 = fetch(x0, y1);
        let c11 = fetch(x1, y1);
        let mut out = [0.0f32; 4];
        for k in 0..4 {
            let top = c00[k] + (c10[k] - c00[k]) * tx;
            let bot = c01[k] + (c11[k] - c01[k]) * tx;
            out[k] = top + (bot - top) * ty;
        }
        out
    }
}

/// Extended CPU GP fill triangle with per-item depth, lighting, and material style fields.
#[derive(Clone, Copy, Debug)]
pub struct CpuGpFillEx {
    pub tri: CpuGpFillTriangle,
    pub depth_order_3d: bool,
    pub use_lights: bool,
    pub uv0: [f32; 2],
    pub uv1: [f32; 2],
    pub uv2: [f32; 2],
    pub fill_style: CpuGpFillStyle,
    pub mix_factor: f32,
    pub mix_color: [f32; 4],
    pub grad_end: [f32; 4],
    pub tex_clamp: bool,
}

impl Default for CpuGpFillEx {
    fn default() -> Self {
        Self {
            tri: CpuGpFillTriangle {
                p0: [0.0; 3],
                p1: [0.0; 3],
                p2: [0.0; 3],
                color: [0.0; 4],
                holdout: false,
            },
            depth_order_3d: false,
            use_lights: false,
            uv0: [0.0; 2],
            uv1: [0.0; 2],
            uv2: [0.0; 2],
            fill_style: CpuGpFillStyle::Solid,
            mix_factor: 0.0,
            mix_color: [0.0; 4],
            grad_end: [0.0; 4],
            tex_clamp: false,
        }
    }
}

impl From<CpuGpFillTriangle> for CpuGpFillEx {
    fn from(tri: CpuGpFillTriangle) -> Self {
        Self {
            tri,
            ..Default::default()
        }
    }
}

/// Extended CPU GP stroke segment with full GPU-parity parameters.
#[derive(Clone, Copy, Debug)]
pub struct CpuGpSegmentEx {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub prev_a: Option<[f32; 3]>,
    pub next_b: Option<[f32; 3]>,
    pub color_a: [f32; 4],
    pub color_b: [f32; 4],
    pub radius_a: f32,
    pub radius_b: f32,
    pub holdout: bool,
    pub depth_order_3d: bool,
    pub hardness: f32,
    pub aspect_ratio: f32,
    pub uv_rotation: f32,
    pub start_cap_flat: bool,
    pub end_cap_flat: bool,
    pub corner_type: CpuGpCornerType,
    pub miter_limit: f32,
    pub dot_shape: CpuGpDotShape,
    pub use_lights: bool,
    pub stroke_id: u32,
    pub uv_u: [f32; 2],
    pub textured: bool,
    pub tex_mix: f32,
}

impl Default for CpuGpSegmentEx {
    fn default() -> Self {
        Self {
            a: [0.0; 3],
            b: [0.0; 3],
            prev_a: None,
            next_b: None,
            color_a: [0.0, 0.0, 0.0, 1.0],
            color_b: [0.0, 0.0, 0.0, 1.0],
            radius_a: 0.01,
            radius_b: 0.01,
            holdout: false,
            depth_order_3d: false,
            hardness: 1.0,
            aspect_ratio: 1.0,
            uv_rotation: 0.0,
            start_cap_flat: false,
            end_cap_flat: false,
            corner_type: CpuGpCornerType::Round,
            miter_limit: 0.5,
            dot_shape: CpuGpDotShape::Line,
            use_lights: false,
            stroke_id: 0,
            uv_u: [0.0, 1.0],
            textured: false,
            tex_mix: 0.0,
        }
    }
}

/// Extended CPU GP layer with GPU-parity controls, multi-masks, and `CpuGpLayer` fallback.
#[derive(Clone, Debug)]
pub struct CpuGpLayerEx {
    pub layer: CpuGpLayer,
    pub fills_ex: Vec<CpuGpFillEx>,
    pub segments_ex: Vec<CpuGpSegmentEx>,
    pub depth_order_3d: bool,
    pub hardness: f32,
    pub aspect_ratio: f32,
    pub uv_rotation: f32,
    pub start_cap_flat: bool,
    pub end_cap_flat: bool,
    pub corner_type: CpuGpCornerType,
    pub miter_limit: f32,
    pub use_lights: bool,
    /// Multi-mask stack: `(mask_fills, mask_segments, invert)`.
    pub masks: Vec<(Vec<CpuGpFillTriangle>, Vec<CpuGpSegmentEx>, bool)>,
    pub fill_texture: Option<CpuGpTexture>,
    pub stroke_texture: Option<CpuGpTexture>,
}

impl Default for CpuGpLayerEx {
    fn default() -> Self {
        Self {
            layer: CpuGpLayer {
                opacity: 1.0,
                ..Default::default()
            },
            fills_ex: Vec::new(),
            segments_ex: Vec::new(),
            depth_order_3d: false,
            hardness: 1.0,
            aspect_ratio: 1.0,
            uv_rotation: 0.0,
            start_cap_flat: false,
            end_cap_flat: false,
            corner_type: CpuGpCornerType::Round,
            miter_limit: 0.5,
            use_lights: false,
            masks: Vec::new(),
            fill_texture: None,
            stroke_texture: None,
        }
    }
}

#[inline]
fn project_world(p: [f32; 3], vp: &[[f32; 4]; 4], w: f32, h: f32) -> Option<(f32, f32, f32, f32)> {
    // `vp` is column-major (`Mat4::to_cols_array_2d()`).
    let cx = vp[0][0] * p[0] + vp[1][0] * p[1] + vp[2][0] * p[2] + vp[3][0];
    let cy = vp[0][1] * p[0] + vp[1][1] * p[1] + vp[2][1] * p[2] + vp[3][1];
    let cz = vp[0][2] * p[0] + vp[1][2] * p[1] + vp[2][2] * p[2] + vp[3][2];
    let cw = vp[0][3] * p[0] + vp[1][3] * p[1] + vp[2][3] * p[2] + vp[3][3];
    if cw <= 1e-5 {
        return None;
    }
    let inv_w = 1.0 / cw;
    let ndc_x = cx * inv_w;
    let ndc_y = cy * inv_w;
    let ndc_z = cz * inv_w;
    let sx = (ndc_x * 0.5 + 0.5) * w;
    let sy = (0.5 - ndc_y * 0.5) * h;
    Some((sx, sy, ndc_z, cw))
}

#[inline]
fn sub2(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

#[inline]
fn dot2(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

#[inline]
fn len_sq2(a: [f32; 2]) -> f32 {
    dot2(a, a)
}

#[inline]
fn orth2(a: [f32; 2]) -> [f32; 2] {
    [-a[1], a[0]]
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn norm3(v: [f32; 3]) -> [f32; 3] {
    let l2 = dot3(v, v);
    if l2 > 1e-12 {
        let inv = 1.0 / l2.sqrt();
        [v[0] * inv, v[1] * inv, v[2] * inv]
    } else {
        [0.0; 3]
    }
}

#[inline]
fn dist_sq3(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

#[inline]
fn smoothstep_cpu(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = edge1 - edge0;
    if denom.abs() <= 1e-12 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / denom).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn gp_hardness_mask(dist_norm: f32, hardfac: f32) -> f32 {
    let d = (1.0 - dist_norm).clamp(0.0, 1.0);
    if hardfac > 0.999 {
        if d > 1e-8 { 1.0 } else { 0.0 }
    } else {
        let hardness = (1.0 - hardfac).clamp(0.0, 1.0);
        let shaped = d.powf(10.0 * hardness);
        smoothstep_cpu(0.0, 1.0, shaped)
    }
}

#[inline]
fn camera_basis_from_vp(vp: &[[f32; 4]; 4]) -> ([f32; 3], [f32; 3]) {
    let r = norm3([vp[0][0], vp[1][0], vp[2][0]]);
    let u = norm3([vp[0][1], vp[1][1], vp[2][1]]);
    let mut back = norm3(cross3(r, u));
    if dot3(back, back) < 1e-6 {
        back = [0.0, 0.0, 1.0];
    }
    let right = if dot3(r, r) < 1e-6 { [1.0, 0.0, 0.0] } else { r };
    (right, back)
}

fn eval_gp_lighting(wpos: [f32; 3], normal: [f32; 3], lights: &[CpuGpLight]) -> [f32; 3] {
    let n = norm3(normal);
    let mut accum = [0.0f32; 3];
    for l in lights {
        let intensity = l.intensity.max(0.0);
        if intensity <= 0.0 {
            continue;
        }
        let vis = match l.kind {
            CpuGpLightKind::Ambient => 1.0,
            CpuGpLightKind::Sun => {
                let d = norm3(l.dir);
                let to_light = [-d[0], -d[1], -d[2]];
                dot3(n, to_light).clamp(0.0, 1.0)
            }
            CpuGpLightKind::Point => {
                let delta = [l.pos[0] - wpos[0], l.pos[1] - wpos[1], l.pos[2] - wpos[2]];
                let d2 = dot3(delta, delta).max(1e-6);
                let inv_d = 1.0 / d2.sqrt();
                let dir_l = [delta[0] * inv_d, delta[1] * inv_d, delta[2] * inv_d];
                dot3(n, dir_l).clamp(0.0, 1.0) / d2
            }
            CpuGpLightKind::Spot => {
                let delta = [l.pos[0] - wpos[0], l.pos[1] - wpos[1], l.pos[2] - wpos[2]];
                let d2 = dot3(delta, delta).max(1e-6);
                let inv_d = 1.0 / d2.sqrt();
                let dir_l = [delta[0] * inv_d, delta[1] * inv_d, delta[2] * inv_d];
                let d = norm3(l.dir);
                let to_light = [-d[0], -d[1], -d[2]];
                let cos_theta = dot3(dir_l, to_light);
                if cos_theta <= 0.0 {
                    0.0
                } else {
                    let blend = (1.0 - l.spot_cos).max(0.05);
                    let cone = smoothstep_cpu(0.0, 1.0, (cos_theta - l.spot_cos) / blend);
                    cone * dot3(n, dir_l).clamp(0.0, 1.0) / d2
                }
            }
        };
        let scale = vis * intensity;
        accum[0] += l.color[0] * scale;
        accum[1] += l.color[1] * scale;
        accum[2] += l.color[2] * scale;
    }
    [
        accum[0].clamp(0.0, 1e6),
        accum[1].clamp(0.0, 1e6),
        accum[2].clamp(0.0, 1e6),
    ]
}

#[inline]
fn attenuate_toward_bg(dst: &mut [u8], bg: &[u8], keep_gp: f32, srgb: bool) {
    let r = keep_gp.clamp(0.0, 1.0);
    let inv_r = 1.0 - r;
    let ca = dst[3] as f32 / 255.0;
    let ba = bg[3] as f32 / 255.0;
    let decode = |b: u8| {
        let v = b as f32 / 255.0;
        if srgb {
            crate::ir::srgb_to_linear(v)
        } else {
            v
        }
    };
    let encode = |v: f32| {
        let c = v.clamp(0.0, 1.0);
        if srgb {
            crate::ir::linear_to_srgb(c)
        } else {
            c
        }
    };
    let cp = [decode(dst[0]) * ca, decode(dst[1]) * ca, decode(dst[2]) * ca];
    let bp = [decode(bg[0]) * ba, decode(bg[1]) * ba, decode(bg[2]) * ba];
    let out_a = (r * ca + inv_r * ba).clamp(0.0, 1.0);
    if out_a > 1e-5 {
        let inv_oa = 1.0 / out_a;
        dst[0] = (encode((r * cp[0] + inv_r * bp[0]) * inv_oa) * 255.0)
            .clamp(0.0, 255.0)
            .round() as u8;
        dst[1] = (encode((r * cp[1] + inv_r * bp[1]) * inv_oa) * 255.0)
            .clamp(0.0, 255.0)
            .round() as u8;
        dst[2] = (encode((r * cp[2] + inv_r * bp[2]) * inv_oa) * 255.0)
            .clamp(0.0, 255.0)
            .round() as u8;
        dst[3] = (out_a * 255.0).clamp(0.0, 255.0).round() as u8;
    } else {
        dst[0] = 0;
        dst[1] = 0;
        dst[2] = 0;
        dst[3] = 0;
    }
}

#[inline]
fn composite_layer_pixel(
    dst: &mut [u8],
    src_rgb: [f32; 3],
    sa: f32,
    mode: CpuGpBlendMode,
    srgb: bool,
) {
    let sa = sa.clamp(0.0, 1.0);
    if sa <= 1e-5 {
        return;
    }
    let decode = |b: u8| {
        let v = b as f32 / 255.0;
        if srgb {
            crate::ir::srgb_to_linear(v)
        } else {
            v
        }
    };
    let dr = decode(dst[0]);
    let dg = decode(dst[1]);
    let db = decode(dst[2]);
    let da = dst[3] as f32 / 255.0;
    let sr = src_rgb[0].clamp(0.0, 1.0);
    let sg = src_rgb[1].clamp(0.0, 1.0);
    let sb = src_rgb[2].clamp(0.0, 1.0);
    let dp = [dr * da, dg * da, db * da];
    let sp = [sr * sa, sg * sa, sb * sa];

    let (out_p, out_a) = match mode {
        CpuGpBlendMode::Regular => {
            let inv = 1.0 - sa;
            (
                [sp[0] + dp[0] * inv, sp[1] + dp[1] * inv, sp[2] + dp[2] * inv],
                (sa + da * inv).clamp(0.0, 1.0),
            )
        }
        CpuGpBlendMode::Add => (
            [
                (dp[0] + sp[0]).min(1.0),
                (dp[1] + sp[1]).min(1.0),
                (dp[2] + sp[2]).min(1.0),
            ],
            (da + sa).clamp(0.0, 1.0),
        ),
        CpuGpBlendMode::Multiply
        | CpuGpBlendMode::Subtract
        | CpuGpBlendMode::Divide
        | CpuGpBlendMode::HardLight
        | CpuGpBlendMode::Overlay => {
            if da <= 1e-4 {
                (sp, sa)
            } else {
                let (br, bg, bb) = match mode {
                    CpuGpBlendMode::Multiply => (dr * sr, dg * sg, db * sb),
                    CpuGpBlendMode::Subtract => (
                        (dr - sr).max(0.0),
                        (dg - sg).max(0.0),
                        (db - sb).max(0.0),
                    ),
                    CpuGpBlendMode::Divide => (
                        (dr / sr.max(1e-4)).min(1.0),
                        (dg / sg.max(1e-4)).min(1.0),
                        (db / sb.max(1e-4)).min(1.0),
                    ),
                    CpuGpBlendMode::HardLight => {
                        let hl = |d: f32, s: f32| {
                            if s < 0.5 {
                                2.0 * d * s
                            } else {
                                1.0 - 2.0 * (1.0 - d) * (1.0 - s)
                            }
                        };
                        (hl(dr, sr), hl(dg, sg), hl(db, sb))
                    }
                    CpuGpBlendMode::Overlay => {
                        let ov = |d: f32, s: f32| {
                            if d < 0.5 {
                                2.0 * d * s
                            } else {
                                1.0 - 2.0 * (1.0 - d) * (1.0 - s)
                            }
                        };
                        (ov(dr, sr), ov(dg, sg), ov(db, sb))
                    }
                    _ => unreachable!(),
                };
                let inv = 1.0 - sa;
                (
                    [
                        dp[0] * inv + br * da * sa,
                        dp[1] * inv + bg * da * sa,
                        dp[2] * inv + bb * da * sa,
                    ],
                    da.max(sa),
                )
            }
        }
    };

    if out_a > 1e-5 {
        let inv_oa = 1.0 / out_a;
        let encode = |v: f32| {
            let c = v.clamp(0.0, 1.0);
            if srgb {
                crate::ir::linear_to_srgb(c)
            } else {
                c
            }
        };
        dst[0] = (encode(out_p[0] * inv_oa) * 255.0).clamp(0.0, 255.0).round() as u8;
        dst[1] = (encode(out_p[1] * inv_oa) * 255.0).clamp(0.0, 255.0).round() as u8;
        dst[2] = (encode(out_p[2] * inv_oa) * 255.0).clamp(0.0, 255.0).round() as u8;
        dst[3] = (out_a * 255.0).clamp(0.0, 255.0).round() as u8;
    } else {
        dst[0] = 0;
        dst[1] = 0;
        dst[2] = 0;
        dst[3] = 0;
    }
}

#[inline]
fn alpha_over_premul(dst: &mut [f32; 4], src_rgb: [f32; 3], sa: f32) {
    let sa = sa.clamp(0.0, 1.0);
    if sa <= 1e-5 {
        return;
    }
    let inv = 1.0 - sa;
    dst[0] = src_rgb[0] * sa + dst[0] * inv;
    dst[1] = src_rgb[1] * sa + dst[1] * inv;
    dst[2] = src_rgb[2] * sa + dst[2] * inv;
    dst[3] = (sa + dst[3] * inv).clamp(0.0, 1.0);
}

#[inline]
fn edge_top_left_ok(ax: f32, ay: f32, bx: f32, by: f32, w: f32, area_sign: f32) -> bool {
    if w > 0.0 {
        return true;
    }
    if w < 0.0 {
        return false;
    }
    let ex = (bx - ax) * area_sign;
    let ey = (by - ay) * area_sign;
    ey < 0.0 || (ey == 0.0 && ex > 0.0)
}

#[allow(clippy::too_many_arguments)]
fn eval_line_segment_coverage(
    frag: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    p0: Option<[f32; 2]>,
    p3: Option<[f32; 2]>,
    ra: f32,
    rb: f32,
    hardness: f32,
    start_cap_flat: bool,
    end_cap_flat: bool,
    corner_type: CpuGpCornerType,
    miter_limit: f32,
) -> Option<(f32, f32, f32)> {
    let line1 = sub2(p2, p1);
    let len_sq1 = len_sq2(line1);
    let pos1 = sub2(frag, p1);
    if len_sq1 <= 1e-6 {
        let r = ra.max(rb);
        if r <= 1e-5 {
            return None;
        }
        let dist = len_sq2(pos1).sqrt();
        let cov = if hardness > 0.999 {
            (r + 0.5 - dist).clamp(0.0, 1.0)
        } else {
            gp_hardness_mask(dist / r, hardness)
        };
        return if cov > 1e-4 { Some((0.0, cov, 0.5)) } else { None };
    }

    let t1 = dot2(pos1, line1) / len_sq1;
    let is_start = match p0 {
        None => true,
        Some(v) => len_sq2(sub2(p1, v)) < 1e-6,
    };
    let is_end = match p3 {
        None => true,
        Some(v) => len_sq2(sub2(v, p2)) < 1e-6,
    };

    if is_start && start_cap_flat && t1 < 0.0 {
        return None;
    }
    if is_end && end_cap_flat && t1 > 1.0 {
        return None;
    }

    let t_clamped = t1.clamp(0.0, 1.0);
    let r = ra + (rb - ra) * t_clamped;
    if r <= 1e-5 {
        return None;
    }
    let clamped = [pos1[0] - t_clamped * line1[0], pos1[1] - t_clamped * line1[1]];
    let mut dist_sq = len_sq2(clamped);

    if corner_type != CpuGpCornerType::Round && !(is_start && is_end) {
        let inv_len1 = 1.0 / len_sq1.sqrt();
        let dir1 = [line1[0] * inv_len1, line1[1] * inv_len1];
        let tan_norm1 = orth2(dir1);
        let perp1_vec = [pos1[0] - t1 * line1[0], pos1[1] - t1 * line1[1]];
        let dist_sq_1 = len_sq2(perp1_vec);

        if t1 <= 0.0 && !is_start {
            if let Some(p0v) = p0 {
                let line0 = sub2(p1, p0v);
                let len_sq0 = len_sq2(line0);
                if len_sq0 > 1e-6 && dot2(pos1, line0) >= 0.0 {
                    let inv_len0 = 1.0 / len_sq0.sqrt();
                    let dir0 = [line0[0] * inv_len0, line0[1] * inv_len0];
                    let cos_angle1 = -dot2(dir1, dir0);
                    let use_bevel = corner_type == CpuGpCornerType::Bevel
                        || (corner_type == CpuGpCornerType::Sharp && cos_angle1 > miter_limit);
                    if use_bevel {
                        let tan_norm0 = orth2(dir0);
                        let bevel_tan = orth2(sub2(tan_norm0, tan_norm1));
                        let denom = dot2(tan_norm1, bevel_tan);
                        if denom.abs() > 1e-6 {
                            let d = dot2(pos1, bevel_tan) / denom;
                            dist_sq = d * d;
                        } else {
                            dist_sq = dist_sq_1;
                        }
                    } else {
                        let perp0 = dot2(pos1, orth2(dir0));
                        dist_sq = dist_sq_1.max(perp0 * perp0);
                    }
                }
            }
        }

        if t1 >= 1.0 && !is_end {
            if let Some(p3v) = p3 {
                let pos2 = sub2(frag, p2);
                let line2 = sub2(p3v, p2);
                let len_sq2_seg = len_sq2(line2);
                if len_sq2_seg > 1e-6 && dot2(pos2, line2) <= 0.0 {
                    let inv_len2 = 1.0 / len_sq2_seg.sqrt();
                    let dir2 = [line2[0] * inv_len2, line2[1] * inv_len2];
                    let cos_angle2 = -dot2(dir1, dir2);
                    let use_bevel = corner_type == CpuGpCornerType::Bevel
                        || (corner_type == CpuGpCornerType::Sharp && cos_angle2 > miter_limit);
                    if use_bevel {
                        let tan_norm2 = orth2(dir2);
                        let bevel_tan = orth2(sub2(tan_norm2, tan_norm1));
                        let denom = dot2(tan_norm1, bevel_tan);
                        if denom.abs() > 1e-6 {
                            let d = dot2(pos2, bevel_tan) / denom;
                            dist_sq = d * d;
                        } else {
                            dist_sq = dist_sq_1;
                        }
                    } else {
                        let perp2 = dot2(pos2, orth2(dir2));
                        dist_sq = dist_sq_1.max(perp2 * perp2);
                    }
                }
            }
        }
    }

    let dist = dist_sq.sqrt();
    let cov = if hardness > 0.999 {
        (r + 0.5 - dist).clamp(0.0, 1.0)
    } else {
        gp_hardness_mask(dist / r, hardness)
    };
    if cov > 1e-4 {
        let dir = {
            let inv = 1.0 / len_sq1.sqrt();
            [line1[0] * inv, line1[1] * inv]
        };
        let signed_perp = dot2(pos1, orth2(dir));
        let v_coord = (signed_perp / (2.0 * r) + 0.5).clamp(0.0, 1.0);
        Some((t_clamped, cov, v_coord))
    } else {
        None
    }
}

#[inline]
fn segs_connected(prev: &CpuGpSegmentEx, curr: &CpuGpSegmentEx) -> bool {
    if prev.dot_shape != curr.dot_shape || prev.holdout != curr.holdout {
        return false;
    }
    if prev.stroke_id != 0 || curr.stroke_id != 0 {
        return prev.stroke_id == curr.stroke_id;
    }
    if curr.dot_shape != CpuGpDotShape::Line {
        return false;
    }
    const EPS_SQ: f32 = 1e-6;
    dist_sq3(prev.b, curr.a) < EPS_SQ
        || dist_sq3(prev.a, curr.b) < EPS_SQ
        || dist_sq3(prev.a, curr.a) < EPS_SQ
        || dist_sq3(prev.b, curr.b) < EPS_SQ
}

struct RasterScratch {
    layer_buf: Vec<[f32; 4]>,
    revealage: Vec<f32>,
    stroke_buf: Vec<[f32; 4]>,
    stroke_depth: Vec<f32>,
    stroke_touched: Vec<usize>,
    holdout_cov: Vec<f32>,
    holdout_touched: Vec<usize>,
    gp_depth: Vec<f32>,
    mask_combined: Vec<f32>,
    mask_layer: Vec<f32>,
}

impl RasterScratch {
    fn new(npx: usize) -> Self {
        Self {
            layer_buf: vec![[0.0; 4]; npx],
            revealage: vec![1.0; npx],
            stroke_buf: vec![[0.0; 4]; npx],
            stroke_depth: vec![f32::INFINITY; npx],
            stroke_touched: Vec::new(),
            holdout_cov: vec![0.0; npx],
            holdout_touched: Vec::new(),
            gp_depth: vec![f32::INFINITY; npx],
            mask_combined: vec![1.0; npx],
            mask_layer: vec![0.0; npx],
        }
    }

    fn reset_layer(&mut self) {
        self.layer_buf.fill([0.0; 4]);
        self.revealage.fill(1.0);
        self.clear_stroke();
        self.clear_holdout_stroke();
    }

    fn clear_stroke(&mut self) {
        for &pidx in &self.stroke_touched {
            self.stroke_buf[pidx] = [0.0; 4];
            self.stroke_depth[pidx] = f32::INFINITY;
        }
        self.stroke_touched.clear();
    }

    fn clear_holdout_stroke(&mut self) {
        for &pidx in &self.holdout_touched {
            self.holdout_cov[pidx] = 0.0;
        }
        self.holdout_touched.clear();
    }

    fn flush_stroke(&mut self, write_gp_depth: bool) {
        for &pidx in &self.stroke_touched {
            let s = self.stroke_buf[pidx];
            let sa = s[3].clamp(0.0, 1.0);
            if sa > 1e-5 {
                let inv = 1.0 - sa;
                self.layer_buf[pidx][0] = s[0] + self.layer_buf[pidx][0] * inv;
                self.layer_buf[pidx][1] = s[1] + self.layer_buf[pidx][1] * inv;
                self.layer_buf[pidx][2] = s[2] + self.layer_buf[pidx][2] * inv;
                self.layer_buf[pidx][3] = (sa + self.layer_buf[pidx][3] * inv).clamp(0.0, 1.0);
                if write_gp_depth && sa >= 0.5 {
                    let z = self.stroke_depth[pidx];
                    if z < self.gp_depth[pidx] {
                        self.gp_depth[pidx] = z;
                    }
                }
            }
            self.stroke_buf[pidx] = [0.0; 4];
            self.stroke_depth[pidx] = f32::INFINITY;
        }
        self.stroke_touched.clear();
    }

    fn flush_holdout_stroke(&mut self) {
        for &pidx in &self.holdout_touched {
            let ha = self.holdout_cov[pidx].clamp(0.0, 1.0);
            if ha > 1e-5 {
                self.revealage[pidx] = (self.revealage[pidx] * (1.0 - ha)).clamp(0.0, 1.0);
            }
            self.holdout_cov[pidx] = 0.0;
        }
        self.holdout_touched.clear();
    }
}

#[allow(clippy::too_many_arguments)]
fn rasterize_fill_item(
    fill: &CpuGpFillEx,
    width: u32,
    height: u32,
    view_proj: &[[f32; 4]; 4],
    scene_depth: Option<&[f32]>,
    intra_gp_depth: bool,
    lights: &[CpuGpLight],
    fill_texture: Option<&CpuGpTexture>,
    layer_buf: &mut [[f32; 4]],
    revealage: Option<&mut [f32]>,
    gp_depth: &mut [f32],
    write_alpha_only: Option<&mut [f32]>,
) {
    let wf = width as f32;
    let hf = height as f32;
    let iw = width as i32;
    let ih = height as i32;
    let tri = &fill.tri;

    let (Some((x0, y0, z0, cw0)), Some((x1, y1, z1, cw1)), Some((x2, y2, z2, cw2))) = (
        project_world(tri.p0, view_proj, wf, hf),
        project_world(tri.p1, view_proj, wf, hf),
        project_world(tri.p2, view_proj, wf, hf),
    ) else {
        return;
    };
    let area = (x1 - x0) * (y2 - y0) - (y1 - y0) * (x2 - x0);
    if area.abs() < 1e-5 {
        return;
    }
    let inv_area = 1.0 / area;
    let area_sign = if area >= 0.0 { 1.0 } else { -1.0 };
    let min_x = x0.min(x1).min(x2).floor().max(0.0) as i32;
    let max_x = x0.max(x1).max(x2).ceil().min((iw - 1) as f32) as i32;
    let min_y = y0.min(y1).min(y2).floor().max(0.0) as i32;
    let max_y = y0.max(y1).max(y2).ceil().min((ih - 1) as f32) as i32;

    let base_rgb = [
        tri.color[0].clamp(0.0, 1.0),
        tri.color[1].clamp(0.0, 1.0),
        tri.color[2].clamp(0.0, 1.0),
    ];
    let base_a = tri.color[3].clamp(0.0, 1.0);
    if base_a <= 1e-5 && fill.fill_style == CpuGpFillStyle::Solid {
        return;
    }
    let light_gain = if !tri.holdout && fill.use_lights && write_alpha_only.is_none() {
        let u = [tri.p1[0] - tri.p0[0], tri.p1[1] - tri.p0[1], tri.p1[2] - tri.p0[2]];
        let v = [tri.p2[0] - tri.p0[0], tri.p2[1] - tri.p0[1], tri.p2[2] - tri.p0[2]];
        let n = norm3(cross3(u, v));
        let centroid = [
            (tri.p0[0] + tri.p1[0] + tri.p2[0]) * (1.0 / 3.0),
            (tri.p0[1] + tri.p1[1] + tri.p2[1]) * (1.0 / 3.0),
            (tri.p0[2] + tri.p1[2] + tri.p2[2]) * (1.0 / 3.0),
        ];
        Some(eval_gp_lighting(centroid, n, lights))
    } else {
        None
    };

    let mix_f = fill.mix_factor.clamp(0.0, 1.0);
    let mut rev_buf = revealage;
    let mut alpha_buf = write_alpha_only;

    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let cx = px as f32 + 0.5;
            let cy = py as f32 + 0.5;
            let w0 = ((x1 - cx) * (y2 - cy) - (y1 - cy) * (x2 - cx)) * inv_area;
            let w1 = ((x2 - cx) * (y0 - cy) - (y2 - cy) * (x0 - cx)) * inv_area;
            let w2 = 1.0 - w0 - w1;
            if edge_top_left_ok(x1, y1, x2, y2, w0, area_sign)
                && edge_top_left_ok(x2, y2, x0, y0, w1, area_sign)
                && edge_top_left_ok(x0, y0, x1, y1, w2, area_sign)
            {
                let pidx = (py as usize) * (width as usize) + (px as usize);
                let z = w0 * z0 + w1 * z1 + w2 * z2;
                if fill.depth_order_3d {
                    if let Some(db) = scene_depth {
                        if z > db[pidx] + 1e-4 {
                            continue;
                        }
                    }
                    if intra_gp_depth && z > gp_depth[pidx] + 1e-4 {
                        continue;
                    }
                }
                let (mut rgb, sa) = match fill.fill_style {
                    CpuGpFillStyle::Solid => (base_rgb, base_a),
                    CpuGpFillStyle::LinearGradient | CpuGpFillStyle::RadialGradient => {
                        let pw0 = w0 / cw0;
                        let pw1 = w1 / cw1;
                        let pw2 = w2 / cw2;
                        let inv_pw = 1.0 / (pw0 + pw1 + pw2).max(1e-8);
                        let u = (pw0 * fill.uv0[0] + pw1 * fill.uv1[0] + pw2 * fill.uv2[0]) * inv_pw;
                        let v = (pw0 * fill.uv0[1] + pw1 * fill.uv1[1] + pw2 * fill.uv2[1]) * inv_pw;
                        let t = if fill.fill_style == CpuGpFillStyle::LinearGradient {
                            u.clamp(0.0, 1.0)
                        } else {
                            ((u * u + v * v).sqrt() * 2.0).clamp(0.0, 1.0)
                        };
                        let grad = [
                            fill.mix_color[0] + (fill.grad_end[0] - fill.mix_color[0]) * t,
                            fill.mix_color[1] + (fill.grad_end[1] - fill.mix_color[1]) * t,
                            fill.mix_color[2] + (fill.grad_end[2] - fill.mix_color[2]) * t,
                            fill.mix_color[3] + (fill.grad_end[3] - fill.mix_color[3]) * t,
                        ];
                        (
                            [
                                (grad[0] + (base_rgb[0] - grad[0]) * mix_f).clamp(0.0, 1.0),
                                (grad[1] + (base_rgb[1] - grad[1]) * mix_f).clamp(0.0, 1.0),
                                (grad[2] + (base_rgb[2] - grad[2]) * mix_f).clamp(0.0, 1.0),
                            ],
                            (grad[3] * (1.0 - mix_f) + base_a * mix_f).clamp(0.0, 1.0),
                        )
                    }
                    CpuGpFillStyle::Texture => {
                        let pw0 = w0 / cw0;
                        let pw1 = w1 / cw1;
                        let pw2 = w2 / cw2;
                        let inv_pw = 1.0 / (pw0 + pw1 + pw2).max(1e-8);
                        let u = (pw0 * fill.uv0[0] + pw1 * fill.uv1[0] + pw2 * fill.uv2[0]) * inv_pw;
                        let v = (pw0 * fill.uv0[1] + pw1 * fill.uv1[1] + pw2 * fill.uv2[1]) * inv_pw;
                        let texel = fill_texture
                            .map(|tx| tx.sample_linear(u, v, fill.tex_clamp))
                            .unwrap_or([1.0, 1.0, 1.0, 1.0]);
                        (
                            [
                                (texel[0] + (base_rgb[0] - texel[0]) * mix_f).clamp(0.0, 1.0),
                                (texel[1] + (base_rgb[1] - texel[1]) * mix_f).clamp(0.0, 1.0),
                                (texel[2] + (base_rgb[2] - texel[2]) * mix_f).clamp(0.0, 1.0),
                            ],
                            ((texel[3] * (1.0 - mix_f) + mix_f) * base_a).clamp(0.0, 1.0),
                        )
                    }
                };
                if sa <= 1e-5 {
                    continue;
                }
                if let Some(l_col) = light_gain {
                    rgb[0] = (rgb[0] * l_col[0]).clamp(0.0, 1.0);
                    rgb[1] = (rgb[1] * l_col[1]).clamp(0.0, 1.0);
                    rgb[2] = (rgb[2] * l_col[2]).clamp(0.0, 1.0);
                }
                if let Some(ref mut ab) = alpha_buf {
                    ab[pidx] = (sa + ab[pidx] * (1.0 - sa)).clamp(0.0, 1.0);
                    continue;
                }
                if tri.holdout {
                    if let Some(ref mut rev) = rev_buf {
                        rev[pidx] = (rev[pidx] * (1.0 - sa)).clamp(0.0, 1.0);
                    }
                } else {
                    alpha_over_premul(&mut layer_buf[pidx], rgb, sa);
                    if fill.depth_order_3d && intra_gp_depth && sa >= 0.5 && z < gp_depth[pidx] {
                        gp_depth[pidx] = z;
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn rasterize_segment_item(
    seg: &CpuGpSegmentEx,
    width: u32,
    height: u32,
    view_proj: &[[f32; 4]; 4],
    proj_11: f32,
    cam_right: [f32; 3],
    cam_back: [f32; 3],
    scene_depth: Option<&[f32]>,
    intra_gp_depth: bool,
    lights: &[CpuGpLight],
    stroke_texture: Option<&CpuGpTexture>,
    scratch: &mut RasterScratch,
    write_alpha_only: Option<&mut [f32]>,
) {
    let wf = width as f32;
    let hf = height as f32;
    let iw = width as i32;
    let ih = height as i32;

    let Some((ax, ay, az, aw)) = project_world(seg.a, view_proj, wf, hf) else {
        return;
    };
    let ra = if seg.radius_a > 0.0 {
        (seg.radius_a * proj_11 * (hf * 0.5) / aw.max(1e-4)).max(0.75)
    } else {
        0.0
    };

    if seg.dot_shape != CpuGpDotShape::Line {
        if ra <= 1e-5 {
            return;
        }
        let ar = seg.aspect_ratio.max(1e-3);
        let (rx, ry) = if ar >= 1.0 {
            (ra, ra / ar)
        } else {
            (ra * ar, ra)
        };
        let r_min = rx.min(ry).max(1e-4);

        let proj_b = project_world(seg.b, view_proj, wf, hf);
        let proj_next = seg.next_b.and_then(|p| project_world(p, view_proj, wf, hf));
        let proj_prev = seg.prev_a.and_then(|p| project_world(p, view_proj, wf, hf));

        let mut x_axis = [1.0f32, 0.0f32];
        if let Some((bx, by, _, _)) = proj_b {
            let d = [bx - ax, by - ay];
            let l2 = len_sq2(d);
            if l2 > 1e-6 {
                let inv = 1.0 / l2.sqrt();
                x_axis = [d[0] * inv, d[1] * inv];
            } else if let Some((nx, ny, _, _)) = proj_next {
                let dn = [nx - ax, ny - ay];
                let ln2 = len_sq2(dn);
                if ln2 > 1e-6 {
                    let inv = 1.0 / ln2.sqrt();
                    x_axis = [dn[0] * inv, dn[1] * inv];
                }
            } else if let Some((px, py, _, _)) = proj_prev {
                let dp = [ax - px, ay - py];
                let lp2 = len_sq2(dp);
                if lp2 > 1e-6 {
                    let inv = 1.0 / lp2.sqrt();
                    x_axis = [dp[0] * inv, dp[1] * inv];
                }
            }
        }
        let (sin_r, cos_r) = seg.uv_rotation.sin_cos();
        let rx_axis = [
            x_axis[0] * cos_r - x_axis[1] * sin_r,
            x_axis[0] * sin_r + x_axis[1] * cos_r,
        ];
        let ry_axis = [-rx_axis[1], rx_axis[0]];

        let r_bound = ra + 1.5;
        let min_x = (ax - r_bound).floor().max(0.0) as i32;
        let max_x = (ax + r_bound).ceil().min((iw - 1) as f32) as i32;
        let min_y = (ay - r_bound).floor().max(0.0) as i32;
        let max_y = (ay + r_bound).ceil().min((ih - 1) as f32) as i32;

        let mut rgb = [
            seg.color_a[0].clamp(0.0, 1.0),
            seg.color_a[1].clamp(0.0, 1.0),
            seg.color_a[2].clamp(0.0, 1.0),
        ];
        if !seg.holdout && seg.use_lights && write_alpha_only.is_none() {
            let t_axis = cam_right;
            let mut n = cross3(cross3(t_axis, cam_back), t_axis);
            if dot3(n, n) < 1e-6 {
                n = cam_back;
            }
            let l_col = eval_gp_lighting(seg.a, n, lights);
            rgb[0] = (rgb[0] * l_col[0]).clamp(0.0, 1.0);
            rgb[1] = (rgb[1] * l_col[1]).clamp(0.0, 1.0);
            rgb[2] = (rgb[2] * l_col[2]).clamp(0.0, 1.0);
        }

        let mut alpha_buf = write_alpha_only;
        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let cx = px as f32 + 0.5;
                let cy = py as f32 + 0.5;
                let d = [cx - ax, cy - ay];
                let lx = dot2(d, rx_axis);
                let ly = dot2(d, ry_axis);
                let dist_norm = match seg.dot_shape {
                    CpuGpDotShape::Dot => {
                        let nx = lx / rx;
                        let ny = ly / ry;
                        (nx * nx + ny * ny).sqrt()
                    }
                    CpuGpDotShape::Square => (lx / rx).abs().max((ly / ry).abs()),
                    CpuGpDotShape::Line => unreachable!(),
                };
                let cov = if seg.hardness > 0.999 {
                    ((1.0 - dist_norm) * r_min + 0.5).clamp(0.0, 1.0)
                } else {
                    gp_hardness_mask(dist_norm, seg.hardness)
                };
                if cov <= 1e-4 {
                    continue;
                }
                let pidx = (py as usize) * (width as usize) + (px as usize);
                if seg.depth_order_3d {
                    if let Some(db) = scene_depth {
                        if az > db[pidx] + 1e-4 {
                            continue;
                        }
                    }
                    if intra_gp_depth && az > scratch.gp_depth[pidx] + 1e-4 {
                        continue;
                    }
                }
                let mut sa = (seg.color_a[3] * cov).clamp(0.0, 1.0);
                let mut dot_rgb = rgb;
                if seg.textured {
                    if let Some(tex) = stroke_texture {
                        let du = (lx / (2.0 * rx) + 0.5).clamp(0.0, 1.0);
                        let dv = (ly / (2.0 * ry) + 0.5).clamp(0.0, 1.0);
                        let texel = tex.sample_linear(du, dv, false);
                        let tm = seg.tex_mix.clamp(0.0, 1.0);
                        dot_rgb = [
                            texel[0] + (rgb[0] - texel[0]) * tm,
                            texel[1] + (rgb[1] - texel[1]) * tm,
                            texel[2] + (rgb[2] - texel[2]) * tm,
                        ];
                        sa *= texel[3];
                    }
                }
                if sa <= 1e-5 {
                    continue;
                }
                if let Some(ref mut ab) = alpha_buf {
                    if sa > ab[pidx] {
                        ab[pidx] = sa;
                    }
                    continue;
                }
                if seg.holdout {
                    if scratch.holdout_cov[pidx] == 0.0 {
                        scratch.holdout_touched.push(pidx);
                    }
                    if sa > scratch.holdout_cov[pidx] {
                        scratch.holdout_cov[pidx] = sa;
                    }
                } else {
                    if scratch.stroke_buf[pidx][3] == 0.0 {
                        scratch.stroke_touched.push(pidx);
                    }
                    if sa > scratch.stroke_buf[pidx][3] {
                        scratch.stroke_buf[pidx] = [dot_rgb[0] * sa, dot_rgb[1] * sa, dot_rgb[2] * sa, sa];
                        scratch.stroke_depth[pidx] = az;
                    }
                }
            }
        }
        return;
    }

    let Some((bx, by, bz, bw)) = project_world(seg.b, view_proj, wf, hf) else {
        return;
    };
    let rb = if seg.radius_b > 0.0 {
        (seg.radius_b * proj_11 * (hf * 0.5) / bw.max(1e-4)).max(0.75)
    } else {
        0.0
    };
    if ra <= 1e-5 && rb <= 1e-5 {
        return;
    }

    let p0_ss = seg
        .prev_a
        .and_then(|p| project_world(p, view_proj, wf, hf))
        .map(|(x, y, _, _)| [x, y]);
    let p3_ss = seg
        .next_b
        .and_then(|p| project_world(p, view_proj, wf, hf))
        .map(|(x, y, _, _)| [x, y]);

    let miter_pad = if seg.corner_type == CpuGpCornerType::Sharp {
        3.0
    } else {
        1.0
    };
    let r_max = ra.max(rb) * miter_pad + 1.5;
    let min_x = (ax.min(bx) - r_max).floor().max(0.0) as i32;
    let max_x = (ax.max(bx) + r_max).ceil().min((iw - 1) as f32) as i32;
    let min_y = (ay.min(by) - r_max).floor().max(0.0) as i32;
    let max_y = (ay.max(by) + r_max).ceil().min((ih - 1) as f32) as i32;

    let stroke_norm = if !seg.holdout && seg.use_lights && write_alpha_only.is_none() {
        let mut t_vec = [seg.b[0] - seg.a[0], seg.b[1] - seg.a[1], seg.b[2] - seg.a[2]];
        if dot3(t_vec, t_vec) <= 1e-12 {
            t_vec = cam_right;
        } else {
            t_vec = norm3(t_vec);
        }
        let mut n = cross3(cross3(t_vec, cam_back), t_vec);
        if dot3(n, n) <= 1e-12 {
            n = cam_back;
        } else {
            n = norm3(n);
        }
        Some(n)
    } else {
        None
    };

    let mut alpha_buf = write_alpha_only;
    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let cx = px as f32 + 0.5;
            let cy = py as f32 + 0.5;
            let Some((t, cov, v_coord)) = eval_line_segment_coverage(
                [cx, cy],
                [ax, ay],
                [bx, by],
                p0_ss,
                p3_ss,
                ra,
                rb,
                seg.hardness,
                seg.start_cap_flat,
                seg.end_cap_flat,
                seg.corner_type,
                seg.miter_limit,
            ) else {
                continue;
            };
            let pidx = (py as usize) * (width as usize) + (px as usize);
            let z = az + (bz - az) * t;
            if seg.depth_order_3d {
                if let Some(db) = scene_depth {
                    if z > db[pidx] + 1e-4 {
                        continue;
                    }
                }
                if intra_gp_depth && z > scratch.gp_depth[pidx] + 1e-4 {
                    continue;
                }
            }
            let base_a = seg.color_a[3] + (seg.color_b[3] - seg.color_a[3]) * t;
            let mut rgb = [
                (seg.color_a[0] + (seg.color_b[0] - seg.color_a[0]) * t).clamp(0.0, 1.0),
                (seg.color_a[1] + (seg.color_b[1] - seg.color_a[1]) * t).clamp(0.0, 1.0),
                (seg.color_a[2] + (seg.color_b[2] - seg.color_a[2]) * t).clamp(0.0, 1.0),
            ];
            let mut sa = (base_a * cov).clamp(0.0, 1.0);
            if seg.textured {
                if let Some(tex) = stroke_texture {
                    let u_coord = seg.uv_u[0] + (seg.uv_u[1] - seg.uv_u[0]) * t;
                    let texel = tex.sample_linear(u_coord, v_coord, false);
                    let tm = seg.tex_mix.clamp(0.0, 1.0);
                    rgb = [
                        (texel[0] + (rgb[0] - texel[0]) * tm).clamp(0.0, 1.0),
                        (texel[1] + (rgb[1] - texel[1]) * tm).clamp(0.0, 1.0),
                        (texel[2] + (rgb[2] - texel[2]) * tm).clamp(0.0, 1.0),
                    ];
                    sa *= texel[3];
                }
            }
            if sa <= 1e-5 {
                continue;
            }
            if let Some(ref mut ab) = alpha_buf {
                if sa > ab[pidx] {
                    ab[pidx] = sa;
                }
                continue;
            }
            if seg.holdout {
                if scratch.holdout_cov[pidx] == 0.0 {
                    scratch.holdout_touched.push(pidx);
                }
                if sa > scratch.holdout_cov[pidx] {
                    scratch.holdout_cov[pidx] = sa;
                }
            } else {
                if let Some(n) = stroke_norm {
                    let wpos = [
                        seg.a[0] + (seg.b[0] - seg.a[0]) * t,
                        seg.a[1] + (seg.b[1] - seg.a[1]) * t,
                        seg.a[2] + (seg.b[2] - seg.a[2]) * t,
                    ];
                    let l_col = eval_gp_lighting(wpos, n, lights);
                    rgb[0] = (rgb[0] * l_col[0]).clamp(0.0, 1.0);
                    rgb[1] = (rgb[1] * l_col[1]).clamp(0.0, 1.0);
                    rgb[2] = (rgb[2] * l_col[2]).clamp(0.0, 1.0);
                }
                if scratch.stroke_buf[pidx][3] == 0.0 {
                    scratch.stroke_touched.push(pidx);
                }
                if sa > scratch.stroke_buf[pidx][3] {
                    scratch.stroke_buf[pidx] = [rgb[0] * sa, rgb[1] * sa, rgb[2] * sa, sa];
                    scratch.stroke_depth[pidx] = z;
                }
            }
        }
    }
}

fn convert_legacy_segments(layer: &CpuGpLayer, layer_ex: &CpuGpLayerEx) -> Vec<CpuGpSegmentEx> {
    let segs = &layer.segments;
    let n = segs.len();
    let mut out = Vec::with_capacity(n);
    const EPS_SQ: f32 = 1e-6;
    for (i, s) in segs.iter().enumerate() {
        let prev_a = if i > 0 && dist_sq3(segs[i - 1].b, s.a) < EPS_SQ {
            Some(segs[i - 1].a)
        } else {
            None
        };
        let next_b = if i + 1 < n && dist_sq3(s.b, segs[i + 1].a) < EPS_SQ {
            Some(segs[i + 1].b)
        } else {
            None
        };
        out.push(CpuGpSegmentEx {
            a: s.a,
            b: s.b,
            prev_a,
            next_b,
            color_a: s.color_a,
            color_b: s.color_b,
            radius_a: s.radius_a,
            radius_b: s.radius_b,
            holdout: s.holdout,
            depth_order_3d: layer_ex.depth_order_3d,
            hardness: layer_ex.hardness,
            aspect_ratio: layer_ex.aspect_ratio,
            uv_rotation: layer_ex.uv_rotation,
            start_cap_flat: layer_ex.start_cap_flat,
            end_cap_flat: layer_ex.end_cap_flat,
            corner_type: layer_ex.corner_type,
            miter_limit: layer_ex.miter_limit,
            dot_shape: CpuGpDotShape::Line,
            use_lights: layer_ex.use_lights,
            stroke_id: 0,
            ..Default::default()
        });
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn rasterize_gp_layers_internal(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    view_proj: [[f32; 4]; 4],
    proj_11: f32,
    depth_buffer: Option<&[f32]>,
    layers: &[CpuGpLayerEx],
    lights: &[CpuGpLight],
    intra_gp_depth: bool,
    srgb_output: bool,
) {
    let npx = (width as usize).saturating_mul(height as usize);
    if width == 0 || height == 0 || rgba.len() < npx * 4 {
        return;
    }
    let scene_depth = depth_buffer.filter(|db| db.len() >= npx);
    let bg_rgba = rgba[..npx * 4].to_vec();
    let (cam_right, cam_back) = camera_basis_from_vp(&view_proj);
    let mut scratch = RasterScratch::new(npx);

    for layer_ex in layers {
        let layer_op = layer_ex.layer.opacity.clamp(0.0, 1.0);
        if layer_op <= 1e-5 {
            continue;
        }
        scratch.reset_layer();

        // 1. Fills first.
        if !layer_ex.fills_ex.is_empty() {
            for fill in &layer_ex.fills_ex {
                rasterize_fill_item(
                    fill,
                    width,
                    height,
                    &view_proj,
                    scene_depth,
                    intra_gp_depth,
                    lights,
                    layer_ex.fill_texture.as_ref(),
                    &mut scratch.layer_buf,
                    Some(&mut scratch.revealage),
                    &mut scratch.gp_depth,
                    None,
                );
            }
        } else {
            for tri in &layer_ex.layer.fills {
                let fill = CpuGpFillEx {
                    tri: *tri,
                    depth_order_3d: layer_ex.depth_order_3d,
                    use_lights: layer_ex.use_lights,
                    ..Default::default()
                };
                rasterize_fill_item(
                    &fill,
                    width,
                    height,
                    &view_proj,
                    scene_depth,
                    intra_gp_depth,
                    lights,
                    layer_ex.fill_texture.as_ref(),
                    &mut scratch.layer_buf,
                    Some(&mut scratch.revealage),
                    &mut scratch.gp_depth,
                    None,
                );
            }
        }

        // 2. Stroke segments (grouped by connected stroke to prevent joint double-blend).
        let converted;
        let segs: &[CpuGpSegmentEx] = if !layer_ex.segments_ex.is_empty() {
            &layer_ex.segments_ex
        } else {
            converted = convert_legacy_segments(&layer_ex.layer, layer_ex);
            &converted
        };
        let mut prev_seg: Option<&CpuGpSegmentEx> = None;
        for seg in segs {
            if let Some(prev) = prev_seg {
                if !segs_connected(prev, seg) {
                    if prev.holdout {
                        scratch.flush_holdout_stroke();
                    } else {
                        scratch.flush_stroke(intra_gp_depth && prev.depth_order_3d);
                    }
                }
            }
            rasterize_segment_item(
                seg,
                width,
                height,
                &view_proj,
                proj_11,
                cam_right,
                cam_back,
                scene_depth,
                intra_gp_depth,
                lights,
                layer_ex.stroke_texture.as_ref(),
                &mut scratch,
                None,
            );
            prev_seg = Some(seg);
        }
        if let Some(prev) = prev_seg {
            if prev.holdout {
                scratch.flush_holdout_stroke();
            } else {
                scratch.flush_stroke(intra_gp_depth && prev.depth_order_3d);
            }
        }

        // 3. Multi-mask alpha clipping (if any masks are present on this layer).
        let has_masks = !layer_ex.masks.is_empty();
        if has_masks {
            scratch.mask_combined.fill(1.0);
            for (mask_fills, mask_segs, invert) in &layer_ex.masks {
                scratch.mask_layer.fill(0.0);
                for tri in mask_fills {
                    let fill = CpuGpFillEx {
                        tri: *tri,
                        depth_order_3d: false,
                        use_lights: false,
                        ..Default::default()
                    };
                    let mut dummy_gp_depth: [f32; 0] = [];
                    rasterize_fill_item(
                        &fill,
                        width,
                        height,
                        &view_proj,
                        None,
                        false,
                        &[],
                        None,
                        &mut [],
                        None,
                        &mut dummy_gp_depth,
                        Some(&mut scratch.mask_layer),
                    );
                }
                for mseg in mask_segs {
                    let mut mseg_no_depth = *mseg;
                    mseg_no_depth.depth_order_3d = false;
                    mseg_no_depth.use_lights = false;
                    mseg_no_depth.holdout = false;
                    let mut mask_alpha = std::mem::take(&mut scratch.mask_layer);
                    rasterize_segment_item(
                        &mseg_no_depth,
                        width,
                        height,
                        &view_proj,
                        proj_11,
                        cam_right,
                        cam_back,
                        None,
                        false,
                        &[],
                        None,
                        &mut scratch,
                        Some(&mut mask_alpha),
                    );
                    scratch.mask_layer = mask_alpha;
                }
                for pidx in 0..npx {
                    let ma = scratch.mask_layer[pidx].clamp(0.0, 1.0);
                    let mf = if *invert { 1.0 - ma } else { ma };
                    scratch.mask_combined[pidx] *= mf;
                }
            }
        }

        // 4. Composite accumulated layer buffer once onto `rgba` with isolated holdout revealage.
        for pidx in 0..npx {
            let off = pidx * 4;
            let eff_rev = 1.0 - (1.0 - scratch.revealage[pidx]) * layer_op;
            if eff_rev < 1.0 - 1e-6 {
                attenuate_toward_bg(
                    &mut rgba[off..off + 4],
                    &bg_rgba[off..off + 4],
                    eff_rev,
                    srgb_output,
                );
            }
            let acc = scratch.layer_buf[pidx];
            let pa = acc[3];
            if pa <= 1e-5 {
                continue;
            }
            let mask_f = if has_masks {
                scratch.mask_combined[pidx]
            } else {
                1.0
            };
            let sa = (pa * layer_op * mask_f * eff_rev).clamp(0.0, 1.0);
            if sa <= 1e-5 {
                continue;
            }
            let straight_rgb = [
                (acc[0] / pa).clamp(0.0, 1.0),
                (acc[1] / pa).clamp(0.0, 1.0),
                (acc[2] / pa).clamp(0.0, 1.0),
            ];
            composite_layer_pixel(
                &mut rgba[off..off + 4],
                straight_rgb,
                sa,
                layer_ex.layer.blend_mode,
                srgb_output,
            );
        }
    }
}

/// Rasterizes CPU Grease Pencil layers into an RGBA8 buffer `(width * height * 4)`.
///
/// Uses per-layer accumulation + isolated holdout revealage so overlapping joints
/// do not double-blend and holdouts do not darken the 3D background or upper layers.
pub fn rasterize_gp_layers_rgba(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    view_proj: [[f32; 4]; 4],
    proj_11: f32,
    depth_buffer: Option<&[f32]>,
    layers: &[CpuGpLayer],
) {
    let has_depth = depth_buffer.is_some();
    let ex_layers: Vec<CpuGpLayerEx> = layers
        .iter()
        .map(|l| CpuGpLayerEx {
            layer: l.clone(),
            depth_order_3d: has_depth,
            ..Default::default()
        })
        .collect();
    rasterize_gp_layers_internal(
        rgba,
        width,
        height,
        view_proj,
        proj_11,
        depth_buffer,
        &ex_layers,
        &[],
        false,
        false,
    );
}

/// Extended CPU Grease Pencil rasterizer with full GPU-parity features:
/// `hardness`, flat/round caps, `Dot`/`Square` shapes (`uv_rotation`, `aspect_ratio`),
/// `Bevel`/`Sharp`/`Round` miter joints, scene + intra-GP `depth_order_3d`,
/// multi-mask alpha clipping, and GP lighting.
#[allow(clippy::too_many_arguments)]
pub fn rasterize_gp_layers_rgba_ex(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    view_proj: [[f32; 4]; 4],
    proj_11: f32,
    depth_buffer: Option<&[f32]>,
    layers: &[CpuGpLayerEx],
    lights: &[CpuGpLight],
) {
    rasterize_gp_layers_internal(
        rgba,
        width,
        height,
        view_proj,
        proj_11,
        depth_buffer,
        layers,
        lights,
        true,
        false,
    );
}

/// Display-sRGB variant of `rasterize_gp_layers_rgba_ex`: composites linear GP
/// strokes/fills against an sRGB frame buffer and encodes the output to display
/// sRGB, matching Blender EEVEE `Standard` view transform.
#[allow(clippy::too_many_arguments)]
pub fn rasterize_gp_layers_rgba_srgb_ex(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    view_proj: [[f32; 4]; 4],
    proj_11: f32,
    depth_buffer: Option<&[f32]>,
    layers: &[CpuGpLayerEx],
    lights: &[CpuGpLight],
) {
    rasterize_gp_layers_internal(
        rgba,
        width,
        height,
        view_proj,
        proj_11,
        depth_buffer,
        layers,
        lights,
        true,
        true,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id_vp() -> [[f32; 4]; 4] {
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    #[test]
    fn cpu_gp_rasterizes_stroke_and_fill() {
        let w = 64u32;
        let h = 64u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        let layer = CpuGpLayer {
            opacity: 1.0,
            blend_mode: CpuGpBlendMode::Regular,
            fills: vec![CpuGpFillTriangle {
                p0: [-0.5, -0.5, 0.5],
                p1: [0.5, -0.5, 0.5],
                p2: [0.0, 0.5, 0.5],
                color: [0.0, 1.0, 0.0, 1.0],
                holdout: false,
            }],
            segments: vec![CpuGpStrokeSegment {
                a: [-0.8, 0.0, 0.2],
                b: [0.8, 0.0, 0.2],
                color_a: [1.0, 0.0, 0.0, 1.0],
                color_b: [1.0, 0.0, 0.0, 1.0],
                radius_a: 0.08,
                radius_b: 0.08,
                holdout: false,
            }],
        };
        rasterize_gp_layers_rgba(&mut rgba, w, h, id_vp(), 1.0, None, &[layer]);
        let center = ((32 * w + 32) * 4) as usize;
        assert!(
            rgba[center] > 200 && rgba[center + 3] > 200,
            "expected red stroke at center: {:?}",
            &rgba[center..center + 4]
        );
        let fill_px = ((40 * w + 32) * 4) as usize;
        assert!(
            rgba[fill_px + 1] > 200 && rgba[fill_px + 3] > 200,
            "expected green fill below center: {:?}",
            &rgba[fill_px..fill_px + 4]
        );
    }

    #[test]
    fn cpu_gp_layer_accumulation_no_joint_double_blend() {
        let w = 64u32;
        let h = 64u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        // Two connected semi-transparent segments meeting at origin (pixel ~32, 32).
        let layer = CpuGpLayer {
            opacity: 1.0,
            blend_mode: CpuGpBlendMode::Regular,
            fills: Vec::new(),
            segments: vec![
                CpuGpStrokeSegment {
                    a: [-0.6, 0.0, 0.2],
                    b: [0.0, 0.0, 0.2],
                    color_a: [1.0, 0.0, 0.0, 0.5],
                    color_b: [1.0, 0.0, 0.0, 0.5],
                    radius_a: 0.12,
                    radius_b: 0.12,
                    holdout: false,
                },
                CpuGpStrokeSegment {
                    a: [0.0, 0.0, 0.2],
                    b: [0.6, 0.0, 0.2],
                    color_a: [1.0, 0.0, 0.0, 0.5],
                    color_b: [1.0, 0.0, 0.0, 0.5],
                    radius_a: 0.12,
                    radius_b: 0.12,
                    holdout: false,
                },
            ],
        };
        rasterize_gp_layers_rgba(&mut rgba, w, h, id_vp(), 1.0, None, &[layer]);
        let joint = ((32 * w + 32) * 4) as usize;
        let mid_seg = ((32 * w + 20) * 4) as usize;
        assert_eq!(
            rgba[joint + 3],
            rgba[mid_seg + 3],
            "joint alpha must match mid-segment alpha (no double blend): joint={:?}, mid={:?}",
            &rgba[joint..joint + 4],
            &rgba[mid_seg..mid_seg + 4]
        );
        assert!(
            (rgba[joint + 3] as i32 - 128).abs() <= 2,
            "expected ~0.5 alpha (128), got {}",
            rgba[joint + 3]
        );

        // Also verify layer.opacity = 0.5 applied once over an opaque connected joint.
        let mut rgba2 = vec![0u8; (w * h * 4) as usize];
        let layer_op = CpuGpLayer {
            opacity: 0.5,
            blend_mode: CpuGpBlendMode::Regular,
            fills: Vec::new(),
            segments: vec![
                CpuGpStrokeSegment {
                    a: [-0.6, 0.0, 0.2],
                    b: [0.0, 0.0, 0.2],
                    color_a: [0.0, 0.0, 1.0, 1.0],
                    color_b: [0.0, 0.0, 1.0, 1.0],
                    radius_a: 0.12,
                    radius_b: 0.12,
                    holdout: false,
                },
                CpuGpStrokeSegment {
                    a: [0.0, 0.0, 0.2],
                    b: [0.6, 0.0, 0.2],
                    color_a: [0.0, 0.0, 1.0, 1.0],
                    color_b: [0.0, 0.0, 1.0, 1.0],
                    radius_a: 0.12,
                    radius_b: 0.12,
                    holdout: false,
                },
            ],
        };
        rasterize_gp_layers_rgba(&mut rgba2, w, h, id_vp(), 1.0, None, &[layer_op]);
        assert_eq!(rgba2[joint + 3], rgba2[mid_seg + 3]);
        assert!((rgba2[joint + 3] as i32 - 128).abs() <= 2);
    }

    #[test]
    fn cpu_gp_holdout_isolated_per_layer_preserves_upper_layer() {
        let w = 64u32;
        let h = 64u32;
        // 3D scene background: slate blue [40, 80, 120, 255].
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for px in rgba.chunks_exact_mut(4) {
            px.copy_from_slice(&[40, 80, 120, 255]);
        }

        // Layer 0: full-screen green fill.
        let lower = CpuGpLayer {
            opacity: 1.0,
            blend_mode: CpuGpBlendMode::Regular,
            fills: vec![
                CpuGpFillTriangle {
                    p0: [-1.0, -1.0, 0.5],
                    p1: [1.0, -1.0, 0.5],
                    p2: [1.0, 1.0, 0.5],
                    color: [0.0, 1.0, 0.0, 1.0],
                    holdout: false,
                },
                CpuGpFillTriangle {
                    p0: [-1.0, -1.0, 0.5],
                    p1: [1.0, 1.0, 0.5],
                    p2: [-1.0, 1.0, 0.5],
                    color: [0.0, 1.0, 0.0, 1.0],
                    holdout: false,
                },
            ],
            segments: Vec::new(),
        };

        // Layer 1: holdout band across the middle y in [-0.25, 0.25].
        let holdout_layer = CpuGpLayer {
            opacity: 1.0,
            blend_mode: CpuGpBlendMode::Regular,
            fills: Vec::new(),
            segments: vec![CpuGpStrokeSegment {
                a: [-0.9, 0.0, 0.4],
                b: [0.9, 0.0, 0.4],
                color_a: [0.0, 0.0, 0.0, 1.0],
                color_b: [0.0, 0.0, 0.0, 1.0],
                radius_a: 0.25,
                radius_b: 0.25,
                holdout: true,
            }],
        };

        // Layer 2 (upper): vertical red stroke through x = 0, crossing the holdout band.
        let upper = CpuGpLayer {
            opacity: 1.0,
            blend_mode: CpuGpBlendMode::Regular,
            fills: Vec::new(),
            segments: vec![CpuGpStrokeSegment {
                a: [0.0, -0.8, 0.2],
                b: [0.0, 0.8, 0.2],
                color_a: [1.0, 0.0, 0.0, 1.0],
                color_b: [1.0, 0.0, 0.0, 1.0],
                radius_a: 0.1,
                radius_b: 0.1,
                holdout: false,
            }],
        };

        rasterize_gp_layers_rgba(&mut rgba, w, h, id_vp(), 1.0, None, &[lower, holdout_layer, upper]);

        // Inside holdout (left side, y=0 -> row 32, col 12): lower green is punched out,
        // revealing the exact 3D background [40, 80, 120, 255] without darkening!
        let holdout_px = ((32 * w + 12) * 4) as usize;
        assert_eq!(
            &rgba[holdout_px..holdout_px + 4],
            &[40, 80, 120, 255],
            "holdout must restore 3D background without darkening"
        );

        // Center (row 32, col 32): upper red stroke crosses holdout and MUST remain red!
        let center_px = ((32 * w + 32) * 4) as usize;
        assert!(
            rgba[center_px] > 240 && rgba[center_px + 1] < 15 && rgba[center_px + 3] == 255,
            "upper layer must be preserved over lower holdout: {:?}",
            &rgba[center_px..center_px + 4]
        );

        // Top-left (row 8, col 8): outside holdout and outside upper stroke -> lower green intact.
        let green_px = ((8 * w + 8) * 4) as usize;
        assert!(
            rgba[green_px + 1] > 240 && rgba[green_px] < 15,
            "lower green outside holdout must remain green: {:?}",
            &rgba[green_px..green_px + 4]
        );
    }

    #[test]
    fn cpu_gp_ex_flat_caps_squares_hardness_depth_and_mask() {
        let w = 64u32;
        let h = 64u32;

        // 1. Flat caps vs Round caps: horizontal stroke from x=-0.25..0.25 (px 24..40) with r=0.25 (8px).
        let mk_cap_test = |flat: bool| {
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let l = CpuGpLayerEx {
                segments_ex: vec![CpuGpSegmentEx {
                    a: [-0.25, 0.0, 0.5],
                    b: [0.25, 0.0, 0.5],
                    color_a: [1.0, 1.0, 1.0, 1.0],
                    color_b: [1.0, 1.0, 1.0, 1.0],
                    radius_a: 0.25,
                    radius_b: 0.25,
                    start_cap_flat: flat,
                    end_cap_flat: flat,
                    ..Default::default()
                }],
                ..Default::default()
            };
            rasterize_gp_layers_rgba_ex(&mut buf, w, h, id_vp(), 1.0, None, &[l], &[]);
            buf
        };
        let round_buf = mk_cap_test(false);
        let flat_buf = mk_cap_test(true);
        let cap_ext_px = ((32 * w + 20) * 4) as usize; // x = 20 is 4px before start x=24 (within r=8)
        assert!(round_buf[cap_ext_px + 3] > 200, "round cap extends past endpoint");
        assert_eq!(flat_buf[cap_ext_px + 3], 0, "flat cap must clip at endpoint");

        // 2. Square dot shape with aspect_ratio=2.0 and uv_rotation=0.0 vs PI/2.
        let mut sq_buf = vec![0u8; (w * h * 4) as usize];
        let sq_layer = CpuGpLayerEx {
            segments_ex: vec![CpuGpSegmentEx {
                a: [0.0, 0.0, 0.5],
                b: [0.0, 0.0, 0.5],
                color_a: [0.0, 1.0, 1.0, 1.0],
                color_b: [0.0, 1.0, 1.0, 1.0],
                radius_a: 0.25, // 8px half-width, 4px half-height at aspect_ratio=2.0
                radius_b: 0.25,
                aspect_ratio: 2.0,
                uv_rotation: 0.0,
                dot_shape: CpuGpDotShape::Square,
                ..Default::default()
            }],
            ..Default::default()
        };
        rasterize_gp_layers_rgba_ex(&mut sq_buf, w, h, id_vp(), 1.0, None, &[sq_layer], &[]);
        let sq_wide = ((32 * w + 38) * 4) as usize; // +6px in X (inside 8px half-width)
        let sq_tall = ((38 * w + 32) * 4) as usize; // +6px in Y (outside 4px half-height)
        assert!(sq_buf[sq_wide + 3] > 200, "wide square covers +6px X");
        assert_eq!(sq_buf[sq_tall + 3], 0, "aspect_ratio=2.0 square clips +6px Y");

        // 3. Hardness radial falloff: soft stroke (hardness=0.2) fades away from center.
        let mut hard_buf = vec![0u8; (w * h * 4) as usize];
        let soft_layer = CpuGpLayerEx {
            segments_ex: vec![CpuGpSegmentEx {
                a: [-0.5, 0.0, 0.5],
                b: [0.5, 0.0, 0.5],
                color_a: [1.0, 0.0, 1.0, 1.0],
                color_b: [1.0, 0.0, 1.0, 1.0],
                radius_a: 0.3125, // 10px
                radius_b: 0.3125,
                hardness: 0.2,
                ..Default::default()
            }],
            ..Default::default()
        };
        rasterize_gp_layers_rgba_ex(&mut hard_buf, w, h, id_vp(), 1.0, None, &[soft_layer], &[]);
        let soft_center = ((32 * w + 32) * 4) as usize;
        let soft_mid = ((37 * w + 32) * 4) as usize; // 5px off center (~0.5*r)
        assert!(
            hard_buf[soft_center + 3] > 170 && hard_buf[soft_mid + 3] < 40,
            "hardness=0.2 must fall off strongly at 0.5*r: center={} mid={}",
            hard_buf[soft_center + 3],
            hard_buf[soft_mid + 3]
        );

        // 4. Depth order 3D: scene depth occlusion + intra-GP depth ordering (closer z=0.2 wins over z=0.8).
        let mut depth_buf_scene = vec![0.6f32; (w * h) as usize];
        // Left half scene is at z=0.1 (occludes stroke at z=0.2).
        for py in 0..h {
            for px in 0..(w / 2) {
                depth_buf_scene[(py * w + px) as usize] = 0.1;
            }
        }
        let mut depth_rgba = vec![0u8; (w * h * 4) as usize];
        let depth_layer = CpuGpLayerEx {
            segments_ex: vec![
                // Closer red stroke drawn FIRST at z=0.2.
                CpuGpSegmentEx {
                    a: [-0.8, 0.0, 0.2],
                    b: [0.8, 0.0, 0.2],
                    color_a: [1.0, 0.0, 0.0, 1.0],
                    color_b: [1.0, 0.0, 0.0, 1.0],
                    radius_a: 0.12,
                    radius_b: 0.12,
                    depth_order_3d: true,
                    ..Default::default()
                },
                // Farther blue stroke drawn SECOND at z=0.5 (must NOT overwrite closer z=0.2).
                CpuGpSegmentEx {
                    a: [0.4, -0.5, 0.5],
                    b: [0.4, 0.5, 0.5],
                    color_a: [0.0, 0.0, 1.0, 1.0],
                    color_b: [0.0, 0.0, 1.0, 1.0],
                    radius_a: 0.12,
                    radius_b: 0.12,
                    depth_order_3d: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        rasterize_gp_layers_rgba_ex(
            &mut depth_rgba,
            w,
            h,
            id_vp(),
            1.0,
            Some(&depth_buf_scene),
            &[depth_layer],
            &[],
        );
        // Left side (col 16, row 32): occluded by scene depth 0.1 < 0.2.
        let occluded_px = ((32 * w + 16) * 4) as usize;
        assert_eq!(depth_rgba[occluded_px + 3], 0, "scene depth 0.1 must occlude GP z=0.2");
        // Intersection at x=0.4 (col ~45, row 32): closer z=0.2 red must remain red!
        let inter_px = ((32 * w + 45) * 4) as usize;
        assert!(
            depth_rgba[inter_px] > 200 && depth_rgba[inter_px + 2] < 20,
            "intra-GP closer z=0.2 must occlude later z=0.5: {:?}",
            &depth_rgba[inter_px..inter_px + 4]
        );

        // 5. Multi-mask clipping with invert + GP lighting.
        let mut mask_rgba = vec![0u8; (w * h * 4) as usize];
        let masked_layer = CpuGpLayerEx {
            segments_ex: vec![CpuGpSegmentEx {
                a: [-0.8, 0.0, 0.5],
                b: [0.8, 0.0, 0.5],
                color_a: [1.0, 1.0, 1.0, 1.0],
                color_b: [1.0, 1.0, 1.0, 1.0],
                radius_a: 0.15,
                radius_b: 0.15,
                use_lights: true,
                ..Default::default()
            }],
            masks: vec![
                // Mask 1 (non-inverted): allows x in [-0.5, 0.5] (vertical band).
                (
                    Vec::new(),
                    vec![CpuGpSegmentEx {
                        a: [0.0, -0.8, 0.5],
                        b: [0.0, 0.8, 0.5],
                        color_a: [1.0; 4],
                        color_b: [1.0; 4],
                        radius_a: 0.5,
                        radius_b: 0.5,
                        ..Default::default()
                    }],
                    false,
                ),
                // Mask 2 (inverted): punches out x near 0.25 (radius 0.12).
                (
                    Vec::new(),
                    vec![CpuGpSegmentEx {
                        a: [0.25, -0.5, 0.5],
                        b: [0.25, 0.5, 0.5],
                        color_a: [1.0; 4],
                        color_b: [1.0; 4],
                        radius_a: 0.12,
                        radius_b: 0.12,
                        ..Default::default()
                    }],
                    true,
                ),
            ],
            ..Default::default()
        };
        let sun = CpuGpLight::sun([0.0, 0.0, -1.0], [1.0, 0.5, 0.25], 1.0);
        rasterize_gp_layers_rgba_ex(&mut mask_rgba, w, h, id_vp(), 1.0, None, &[masked_layer], &[sun]);
        let inside_lit = ((32 * w + 32) * 4) as usize; // x=0: inside mask 1, outside mask 2
        let outside_m1 = ((32 * w + 8) * 4) as usize; // x=-0.75: clipped by mask 1
        let punched_m2 = ((32 * w + 40) * 4) as usize; // x=0.25: clipped by inverted mask 2
        assert!(
            mask_rgba[inside_lit] > 240
                && (mask_rgba[inside_lit + 1] as i32 - 128).abs() <= 5
                && mask_rgba[inside_lit + 2] < 80,
            "lit unmasked pixel must match sun tint: {:?}",
            &mask_rgba[inside_lit..inside_lit + 4]
        );
        assert_eq!(mask_rgba[outside_m1 + 3], 0, "clipped outside mask 1");
        assert_eq!(mask_rgba[punched_m2 + 3], 0, "clipped by inverted mask 2");

        // 6. Bevel vs Sharp miter corner at 90-degree turn.
        let mk_corner = |corner_type: CpuGpCornerType| {
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let l = CpuGpLayerEx {
                segments_ex: vec![
                    CpuGpSegmentEx {
                        a: [-0.5, 0.0, 0.5],
                        b: [0.0, 0.0, 0.5],
                        next_b: Some([0.0, 0.5, 0.5]),
                        color_a: [1.0, 1.0, 0.0, 1.0],
                        color_b: [1.0, 1.0, 0.0, 1.0],
                        radius_a: 0.25,
                        radius_b: 0.25,
                        corner_type,
                        miter_limit: 0.5,
                        ..Default::default()
                    },
                    CpuGpSegmentEx {
                        a: [0.0, 0.0, 0.5],
                        b: [0.0, 0.5, 0.5],
                        prev_a: Some([-0.5, 0.0, 0.5]),
                        color_a: [1.0, 1.0, 0.0, 1.0],
                        color_b: [1.0, 1.0, 0.0, 1.0],
                        radius_a: 0.25,
                        radius_b: 0.25,
                        corner_type,
                        miter_limit: 0.5,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            };
            rasterize_gp_layers_rgba_ex(&mut buf, w, h, id_vp(), 1.0, None, &[l], &[]);
            buf
        };
        let sharp_buf = mk_corner(CpuGpCornerType::Sharp);
        let bevel_buf = mk_corner(CpuGpCornerType::Bevel);
        // Outer corner pixel (38, 38) is inside sharp miter (6.5px <= 8px) but cut by bevel.
        let corner_px = ((38 * w + 38) * 4) as usize;
        assert!(sharp_buf[corner_px + 3] > 200, "sharp miter must fill outer corner");
        assert_eq!(bevel_buf[corner_px + 3], 0, "bevel must cut outer corner");
    }

    #[test]
    fn cpu_gp_fill_gradient_and_texture_styles() {
        let (w, h) = (64u32, 64u32);
        let mk_quad = |style: CpuGpFillStyle, tex: Option<CpuGpTexture>| {
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let l = CpuGpLayerEx {
                fills_ex: vec![
                    CpuGpFillEx {
                        tri: CpuGpFillTriangle {
                            p0: [-0.8, -0.8, 0.5],
                            p1: [0.8, -0.8, 0.5],
                            p2: [0.8, 0.8, 0.5],
                            color: [0.0, 0.0, 1.0, 1.0],
                            holdout: false,
                        },
                        uv0: [0.0, 0.0],
                        uv1: [1.0, 0.0],
                        uv2: [1.0, 1.0],
                        fill_style: style,
                        mix_factor: 0.0,
                        mix_color: [1.0, 0.0, 0.0, 1.0],
                        grad_end: [0.0, 1.0, 0.0, 1.0],
                        ..Default::default()
                    },
                    CpuGpFillEx {
                        tri: CpuGpFillTriangle {
                            p0: [-0.8, -0.8, 0.5],
                            p1: [0.8, 0.8, 0.5],
                            p2: [-0.8, 0.8, 0.5],
                            color: [0.0, 0.0, 1.0, 1.0],
                            holdout: false,
                        },
                        uv0: [0.0, 0.0],
                        uv1: [1.0, 1.0],
                        uv2: [0.0, 1.0],
                        fill_style: style,
                        mix_factor: 0.0,
                        mix_color: [1.0, 0.0, 0.0, 1.0],
                        grad_end: [0.0, 1.0, 0.0, 1.0],
                        ..Default::default()
                    },
                ],
                fill_texture: tex,
                ..Default::default()
            };
            rasterize_gp_layers_rgba_ex(&mut buf, w, h, id_vp(), 1.0, None, &[l], &[]);
            buf
        };
        let grad_buf = mk_quad(CpuGpFillStyle::LinearGradient, None);
        let left_px = ((32 * w + 12) * 4) as usize;
        let right_px = ((32 * w + 52) * 4) as usize;
        assert!(grad_buf[left_px] > grad_buf[left_px + 1], "left side redder");
        assert!(grad_buf[right_px + 1] > grad_buf[right_px], "right side greener");

        let tex = CpuGpTexture {
            width: 2,
            height: 2,
            rgba: vec![
                255, 0, 255, 255, 255, 0, 255, 255,
                255, 0, 255, 255, 255, 0, 255, 255,
            ],
        };
        let tex_buf = mk_quad(CpuGpFillStyle::Texture, Some(tex));
        let mid_px = ((32 * w + 32) * 4) as usize;
        assert!(tex_buf[mid_px] > 240 && tex_buf[mid_px + 1] < 10 && tex_buf[mid_px + 2] > 240);
    }
}
