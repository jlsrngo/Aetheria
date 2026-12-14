//! Grease Pencil stroke rasterization (kernels K-GP1/K-GP2): screen-space
//! segment expansion with miter/bevel/round corners, caps, hardness
//! falloff, and dot/square alignment masks. Pure-leaf port of Blender
//! 5.1.0 `draw_grease_pencil_lib.glsl` (`gpencil_vertex`,
//! `gpencil_stroke_segment_mask`, `gpencil_stroke_hardess_mask`,
//! `gpencil_decode_miter_limit`) adapted to WGSL: the vertex shader
//! expands one quad per segment instance, the fragment shader evaluates
//! the analytic segment mask from screen-space endpoints.
//!
//! Input points are renderer world-space with Blender packed point data
//! (aspect/uv-rotation/hardness/miter in one `i32`, see the `gp_decode_*`
//! functions). The scene bridge owns the Z-up -> Y-up conversion and the
//! datablock radius -> thickness-diameter mapping.

use bytemuck::{Pod, Zeroable};

/// Blender miter sentinel: round corner (`MITER_LIMIT_TYPE_ROUND`).
pub const GP_MITER_ROUND: f32 = -2.0;
/// Blender miter sentinel: bevel corner (`MITER_LIMIT_TYPE_BEVEL`).
pub const GP_MITER_BEVEL: f32 = -1.0;

/// Material flag bits (subset of Blender `gpMaterialFlag` used by the
/// stroke mask): alignment mode lives in the low two bits.
pub const GP_STROKE_ALIGNMENT_STROKE: u32 = 1;
pub const GP_STROKE_ALIGNMENT_OBJECT: u32 = 2;
pub const GP_STROKE_ALIGNMENT_FIXED: u32 = 3;
pub const GP_STROKE_ALIGNMENT: u32 = 0x3;
pub const GP_STROKE_DOTS: u32 = 1 << 6;
pub const GP_STROKE_HOLDOUT: u32 = 1 << 7;
/// Segment participates in 3D scene-depth occlusion (kernel K-GP4).
pub const GP_STROKE_ORDER3D: u32 = 1 << 10;
/// Stroke is lit by the GP light pool (kernel K-GP3).
pub const GP_STROKE_USE_LIGHTS: u32 = 1 << 9;

/// GP light kinds (Blender `gpLightType` order).
pub const GP_LIGHT_POINT: u32 = 0;
pub const GP_LIGHT_SPOT: u32 = 1;
pub const GP_LIGHT_SUN: u32 = 2;
pub const GP_LIGHT_AMBIENT: u32 = 3;
/// Max GP pool lights carried by the pass (upstream allows 128).
pub const GP_LIGHT_MAX: usize = 16;

/// One GP pool light (80 bytes, WGSL-host-shareable): color.rgb + kind,
/// position + spot size cosine, forward (toward light) + spot blend,
/// spot basis right/up.
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct GpLight {
    pub color_type: [f32; 4],
    pub position_spot: [f32; 4],
    pub forward_blend: [f32; 4],
    pub right: [f32; 4],
    pub up: [f32; 4],
}

fn norm3(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-8 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0; 3]
    }
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Upstream `light_power_get` energy-to-radiance factors.
fn gp_light_power(kind: u32) -> f32 {
    match kind {
        GP_LIGHT_POINT | GP_LIGHT_SPOT => 1.0 / (4.0 * std::f32::consts::PI * std::f32::consts::PI),
        GP_LIGHT_SUN => 1.0 / std::f32::consts::PI,
        _ => 1.0,
    }
}

impl GpLight {
    fn blank(kind: u32, color: [f32; 3]) -> Self {
        Self {
            color_type: [color[0], color[1], color[2], kind as f32],
            position_spot: [0.0; 4],
            forward_blend: [0.0; 4],
            right: [0.0; 4],
            up: [0.0; 4],
        }
    }

    pub fn ambient(color: [f32; 3]) -> Self {
        Self::blank(GP_LIGHT_AMBIENT, color)
    }

    /// `to_light` is the direction toward the sun (Blender sun forward).
    pub fn sun(to_light: [f32; 3], color: [f32; 3], intensity: f32) -> Self {
        let f = gp_light_power(GP_LIGHT_SUN) * intensity;
        let mut l = Self::blank(
            GP_LIGHT_SUN,
            [color[0] * f, color[1] * f, color[2] * f],
        );
        let d = norm3(to_light);
        l.forward_blend = [d[0], d[1], d[2], 0.0];
        l
    }

    pub fn point(position: [f32; 3], color: [f32; 3], intensity: f32) -> Self {
        let f = gp_light_power(GP_LIGHT_POINT) * intensity;
        let mut l = Self::blank(
            GP_LIGHT_POINT,
            [color[0] * f, color[1] * f, color[2] * f],
        );
        l.position_spot = [position[0], position[1], position[2], 0.0];
        l
    }

    /// Spot light. `direction` is the emission direction (toward the
    /// scene); stored basis forward points back toward the light so the
    /// upstream shader math (`local_L.z > 0` inside the cone) holds.
    pub fn spot(
        position: [f32; 3],
        direction: [f32; 3],
        up_hint: [f32; 3],
        color: [f32; 3],
        intensity: f32,
        spot_size_cos: f32,
        spot_blend: f32,
    ) -> Self {
        let f = gp_light_power(GP_LIGHT_SPOT) * intensity;
        let mut l = Self::blank(
            GP_LIGHT_SPOT,
            [color[0] * f, color[1] * f, color[2] * f],
        );
        let emit = norm3(direction);
        let to_light = [-emit[0], -emit[1], -emit[2]];
        let mut right = cross3(norm3(up_hint), to_light);
        if (right[0] * right[0] + right[1] * right[1] + right[2] * right[2]) < 1e-8 {
            right = cross3([1.0, 0.0, 0.0], to_light);
        }
        right = norm3(right);
        let up = norm3(cross3(to_light, right));
        l.position_spot = [position[0], position[1], position[2], spot_size_cos];
        l.forward_blend = [to_light[0], to_light[1], to_light[2], spot_blend];
        l.right = [right[0], right[1], right[2], 0.0];
        l.up = [up[0], up[1], up[2], 0.0];
        l
    }
}

/// Pads a light list to the fixed pool size with the `-1` sentinel
/// (upstream pool terminates its list the same way).
pub fn gp_light_array(lights: &[GpLight]) -> [GpLight; GP_LIGHT_MAX] {
    let mut out = [GpLight {
        color_type: [-1.0, 0.0, 0.0, 0.0],
        position_spot: [0.0; 4],
        forward_blend: [0.0; 4],
        right: [0.0; 4],
        up: [0.0; 4],
    }; GP_LIGHT_MAX];
    for (i, l) in lights.iter().take(GP_LIGHT_MAX).enumerate() {
        out[i] = *l;
    }
    out
}

/// Builds the GP light pool from renderer lookdev inputs: IBL ambient,
/// the sun direction, and extra point/spot/area lights (areas become
/// 90-degree spots per upstream). Up to `GP_LIGHT_MAX` lights.
pub fn gp_lights_from_settings(
    to_sun: glam::Vec3,
    settings: Option<&crate::schema::NprV3Settings>,
) -> Vec<GpLight> {
    use crate::schema::GpuLightKind;
    let mut out = Vec::new();
    let ambient = match settings {
        Some(s) => [
            s.ibl_sky_tint[0] * s.ibl_intensity,
            s.ibl_sky_tint[1] * s.ibl_intensity,
            s.ibl_sky_tint[2] * s.ibl_intensity,
        ],
        None => [0.0; 3],
    };
    let extra: &[crate::schema::GpuExtraLight] = match settings {
        Some(s) => &s.extra_lights,
        None => &[],
    };
    if ambient.iter().any(|v| *v > 0.0) {
        out.push(GpLight::ambient(ambient));
    }
    out.push(GpLight::sun(to_sun.to_array(), [1.0, 1.0, 1.0], 1.0));
    for l in extra.iter() {
        if out.len() >= GP_LIGHT_MAX {
            break;
        }
        match l.kind {
            GpuLightKind::Point => out.push(GpLight::point(l.position, l.color, l.intensity)),
            GpuLightKind::Spot => out.push(GpLight::spot(
                l.position,
                l.direction,
                l.up,
                l.color,
                l.intensity,
                l.spot_outer_cos,
                (l.spot_inner_cos - l.spot_outer_cos).max(0.01),
            )),
            GpuLightKind::AreaRect | GpuLightKind::AreaDisk => {
                // Upstream simulates area lights as 90-degree spots
                // (spot_size = cos(pi/2) = 0, blend = 1); the area power
                // factor 1/(4pi) is pi times the spot factor 1/(4pi^2).
                out.push(GpLight::spot(
                    l.position,
                    l.direction,
                    l.up,
                    l.color,
                    l.intensity * std::f32::consts::PI,
                    0.0,
                    1.0,
                ));
            }
        }
    }
    out
}
/// Segment has no previous adjacency point (stroke start).
pub const GP_SEGMENT_START: u32 = 1 << 16;
/// Segment has no next adjacency point (stroke end).
pub const GP_SEGMENT_END: u32 = 1 << 17;

/// Decodes the aspect pair packed in bits 0..9 (`gpencil_decode_aspect`).
pub fn gp_decode_aspect(packed: i32) -> [f32; 2] {
    let asp = ((packed as u32) & 0x1FF) as f32 * (1.0 / 255.0);
    if asp > 1.0 {
        [1.0, asp - 1.0]
    } else {
        [asp, 1.0]
    }
}

/// Decodes the signed UV rotation cosine packed at bit 9 (`gpencil_decode_uvrot`).
pub fn gp_decode_uvrot(packed: i32) -> f32 {
    let udata = packed as u32;
    let uvrot = 1e-8 + ((udata & 0x1FE00) >> 9) as f32 * (1.0 / 255.0);
    if (udata & 0x20000) != 0 {
        -uvrot
    } else {
        uvrot
    }
}

/// Decodes hardness packed at bit 18 (`gpencil_decode_hardness`).
pub fn gp_decode_hardness(packed: i32) -> f32 {
    (((packed as u32) & 0x3FC0000) >> 18) as f32 * (1.0 / 255.0)
}

/// Decodes the miter limit packed at bit 26 (`gpencil_decode_miter_limit`):
/// `0` = round sentinel, `63` = bevel sentinel, otherwise `cos(angle)`.
pub fn gp_decode_miter_limit(packed: i32) -> f32 {
    let miter_data = ((packed as u32) & 0xFC000000) >> 26;
    if miter_data == 0 {
        GP_MITER_ROUND
    } else if miter_data == 63 {
        GP_MITER_BEVEL
    } else {
        let miter_angle = miter_data as f32 * (std::f32::consts::PI / 62.0);
        miter_angle.cos()
    }
}

fn smoothstep_cpu(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// CPU oracle of `gpencil_stroke_hardess_mask` (note upstream spelling).
pub fn gp_hardness_mask(dist: f32, hardfac: f32) -> f32 {
    let dist = (1.0 - dist).clamp(0.0, 1.0);
    if hardfac > 0.999 {
        if dist > 1e-8 {
            1.0
        } else {
            0.0
        }
    } else {
        let hardness = 1.0 - hardfac;
        let shaped = dist.powf((10.0f32).mul_add(hardness, 0.0));
        smoothstep_cpu(0.0, 1.0, shaped)
    }
}

fn sub2(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot2(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

fn len_sq2(a: [f32; 2]) -> f32 {
    dot2(a, a)
}

fn orth2(a: [f32; 2]) -> [f32; 2] {
    [-a[1], a[0]]
}

/// CPU oracle of `gpencil_stroke_segment_mask`. `frag` is the fragment
/// position in bottom-left screen space (GL `gl_FragCoord.xy`); the WGSL
/// fragment entry converts `@builtin(position)` accordingly.
pub fn gp_segment_mask(
    frag: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    p0: [f32; 2],
    p3: [f32; 2],
    thickness: f32,
    hardfac: f32,
    miter_limit: [f32; 2],
) -> f32 {
    let both_round = miter_limit[0] == GP_MITER_ROUND && miter_limit[1] == GP_MITER_ROUND;
    let is_start = len_sq2(sub2(p0, p1)) < 1e-6;
    let is_end = len_sq2(sub2(p2, p3)) < 1e-6;
    let both_ends = is_start && is_end;

    let radius = thickness * 0.5;
    let pos1 = sub2(frag, p1);
    let line1 = sub2(p2, p1);
    let len_sq1 = len_sq2(line1);
    if len_sq1 <= 1e-12 || radius <= 0.0 {
        // Degenerate segment guard (upstream divides by len_sq1 too).
        let d0 = len_sq2(pos1).sqrt();
        return gp_hardness_mask(d0 / radius.max(1e-8), hardfac);
    }
    let t1 = dot2(pos1, line1) / len_sq1;
    let clamped = [pos1[0] - t1.clamp(0.0, 1.0) * line1[0], pos1[1] - t1.clamp(0.0, 1.0) * line1[1]];
    let mut dist = len_sq2(clamped);

    if both_round || both_ends {
        return gp_hardness_mask(dist.sqrt() / radius, hardfac);
    }

    let line0 = sub2(p1, p0);
    let tan0 = orth2(line0);
    let len_sq0 = len_sq2(line0);
    let pos2 = sub2(frag, p2);
    let line2 = sub2(p3, p2);
    let tan2 = orth2(line2);
    let len_sq2_seg = len_sq2(line2);

    let t0 = dot2(pos1, line0);
    let t2 = dot2(pos2, line2);

    let inv_len0 = if len_sq0 > 1e-12 { 1.0 / len_sq0.sqrt() } else { 0.0 };
    let inv_len1 = 1.0 / len_sq1.sqrt();
    let inv_len2 = if len_sq2_seg > 1e-12 { 1.0 / len_sq2_seg.sqrt() } else { 0.0 };
    let tan_norm0 = [tan0[0] * inv_len0, tan0[1] * inv_len0];
    let tan_norm1 = orth2(line1);
    let tan_norm1 = [tan_norm1[0] * inv_len1, tan_norm1[1] * inv_len1];
    let tan_norm2 = [tan2[0] * inv_len2, tan2[1] * inv_len2];
    let _ = tan_norm2;

    let dist_sq_1 = len_sq2([pos1[0] - t1 * line1[0], pos1[1] - t1 * line1[1]]);

    if t1 <= 0.0 && t0 >= 0.0 && !is_start && miter_limit[0] != GP_MITER_ROUND {
        if miter_limit[0] == GP_MITER_BEVEL {
            let bevel_tan = orth2([tan_norm0[0] - tan_norm1[0], tan_norm0[1] - tan_norm1[1]]);
            let denom = dot2(tan_norm1, bevel_tan);
            let d = if denom.abs() > 1e-12 { dot2(pos1, bevel_tan) / denom } else { 0.0 };
            dist = d * d;
        } else {
            dist = dist_sq_1;
        }
    }

    if t1 >= 1.0 && t2 <= 0.0 && !is_end && miter_limit[1] != GP_MITER_ROUND {
        if miter_limit[1] == GP_MITER_BEVEL {
            let bevel_tan = orth2([tan_norm2[0] - tan_norm1[0], tan_norm2[1] - tan_norm1[1]]);
            let denom = dot2(tan_norm1, bevel_tan);
            let d = if denom.abs() > 1e-12 { dot2(pos2, bevel_tan) / denom } else { 0.0 };
            dist = d * d;
        } else {
            dist = dist_sq_1;
        }
    }

    gp_hardness_mask(dist.sqrt() / radius, hardfac)
}

/// CPU oracle of `gpencil_stroke_thickness_modulate`.
pub fn gp_thickness_modulate(
    thickness: f32,
    model_linear: glam::Mat3,
    winmat_11: f32,
    viewport_h: f32,
) -> f32 {
    let scaled = model_linear * glam::Vec3::splat(thickness * 0.577_350_269f32);
    scaled.length() * winmat_11 * viewport_h
}

/// One decoded GP stroke point (renderer-side input contract).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpPointInput {
    pub co: [f32; 3],
    /// Stroke thickness diameter in world units (Blender `pos.w`); the
    /// sign is preserved for the flat-cap test in the vertex shader.
    pub thickness: f32,
    pub color: [f32; 4],
    /// Stroke strength; the sign encodes cap behaviour upstream.
    pub strength: f32,
    /// Blender packed point data (aspect/uv-rot/hardness/miter).
    pub packed: i32,
    /// Stroke U coordinate (`uv.z` upstream).
    pub uv_u: f32,
}

impl GpPointInput {
    pub fn new(co: [f32; 3], thickness: f32, color: [f32; 4]) -> Self {
        Self {
            co,
            thickness,
            color,
            strength: 1.0,
            packed: 0,
            uv_u: 0.0,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.co.iter().any(|v| !v.is_finite()) || !self.thickness.is_finite() {
            return Err("[CHECK] gp point contains NaN/Inf".into());
        }
        Ok(())
    }
}

/// One GPU segment instance (144 bytes, WGSL-host-shareable layout):
/// adjacency points `p0..p3` (xyz + thickness), endpoint colors, the two
/// packed point records, strengths, U coordinates, and material flags.
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct GpStrokeSegmentData {
    pub p0: [f32; 4],
    pub p1: [f32; 4],
    pub p2: [f32; 4],
    pub p3: [f32; 4],
    pub col1: [f32; 4],
    pub col2: [f32; 4],
    pub packed1: i32,
    pub packed2: i32,
    pub strength: [f32; 2],
    pub uv_u: [f32; 2],
    pub flags: u32,
    pub _pad: [u32; 5],
}

impl GpStrokeSegmentData {
    pub fn validate(&self) -> Result<(), String> {
        for (label, v) in [
            ("p0", self.p0),
            ("p1", self.p1),
            ("p2", self.p2),
            ("p3", self.p3),
            ("col1", self.col1),
            ("col2", self.col2),
        ] {
            if v.iter().any(|x| !x.is_finite()) {
                return Err(format!("[CHECK] gp segment {label} contains NaN/Inf"));
            }
        }
        if self.strength.iter().any(|x| !x.is_finite())
            || self.uv_u.iter().any(|x| !x.is_finite())
        {
            return Err("[CHECK] gp segment strength/uv_u contains NaN/Inf".into());
        }
        Ok(())
    }
}

fn seg_point(p: &GpPointInput) -> [f32; 4] {
    [p.co[0], p.co[1], p.co[2], p.thickness]
}

/// Builds segment instances from one stroke. Open strokes duplicate the
/// endpoint points as missing adjacency (and set `GP_SEGMENT_START` /
/// `GP_SEGMENT_END`); cyclic strokes wrap around. A single point emits
/// one degenerate segment so the dot path can render it.
pub fn gp_stroke_segments(
    points: &[GpPointInput],
    cyclic: bool,
    flags: u32,
) -> Vec<GpStrokeSegmentData> {
    for p in points {
        debug_assert!(p.validate().is_ok());
    }
    if points.is_empty() {
        return Vec::new();
    }
    if points.len() == 1 {
        let p = points[0];
        let v = seg_point(&p);
        return vec![GpStrokeSegmentData {
            p0: v,
            p1: v,
            p2: v,
            p3: v,
            col1: p.color,
            col2: p.color,
            packed1: p.packed,
            packed2: p.packed,
            strength: [p.strength, p.strength],
            uv_u: [p.uv_u, p.uv_u],
            flags: flags | GP_SEGMENT_START | GP_SEGMENT_END,
            _pad: [0; 5],
        }];
    }
    let n = points.len();
    let spans = if cyclic { n } else { n - 1 };
    let idx = |i: isize| -> usize {
        if cyclic {
            i.rem_euclid(n as isize) as usize
        } else {
            i.clamp(0, n as isize - 1) as usize
        }
    };
    let mut out = Vec::with_capacity(spans);
    for s in 0..spans {
        let i1 = idx(s as isize);
        let i2 = idx(s as isize + 1);
        let i0 = idx(s as isize - 1);
        let i3 = idx(s as isize + 2);
        let (a, b) = (&points[i1], &points[i2]);
        let mut seg_flags = flags;
        if !cyclic {
            if s == 0 {
                seg_flags |= GP_SEGMENT_START;
            }
            if s + 1 == spans {
                seg_flags |= GP_SEGMENT_END;
            }
        }
        out.push(GpStrokeSegmentData {
            p0: seg_point(&points[i0]),
            p1: seg_point(a),
            p2: seg_point(b),
            p3: seg_point(&points[i3]),
            col1: a.color,
            col2: b.color,
            packed1: a.packed,
            packed2: b.packed,
            strength: [a.strength, b.strength],
            uv_u: [a.uv_u, b.uv_u],
            flags: seg_flags,
            _pad: [0; 5],
        });
    }
    out
}

/// Builds one dot/square instance per stroke point (kernel K-GP2).
/// Each instance carries the point as `p1` with its neighbours as
/// adjacency (`p0`/`p2`/`p3`) so the vertex shader can derive the
/// STROKE-alignment axis; `alignment` is one of the
/// `GP_STROKE_ALIGNMENT_*` bit patterns, `square` selects squares over
/// round dots. Placement is one quad per control point (Blender GPv3
/// dot-material behaviour); legacy count/density spacing along the
/// curve is not ported (no such sampler exists in upstream 5.1).
pub fn gp_dot_segments(
    points: &[GpPointInput],
    cyclic: bool,
    alignment: u32,
    square: bool,
) -> Vec<GpStrokeSegmentData> {
    if points.is_empty() {
        return Vec::new();
    }
    let n = points.len();
    let idx = |i: isize| -> usize {
        if cyclic && n > 1 {
            i.rem_euclid(n as isize) as usize
        } else {
            i.clamp(0, n as isize - 1) as usize
        }
    };
    let base_flags = (alignment & GP_STROKE_ALIGNMENT)
        | if square { 0 } else { GP_STROKE_DOTS };
    points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let mut flags = base_flags;
            if !cyclic && n > 1 {
                if i == 0 {
                    flags |= GP_SEGMENT_START;
                }
                if i + 1 == n {
                    flags |= GP_SEGMENT_END;
                }
            }
            GpStrokeSegmentData {
                p0: seg_point(&points[idx(i as isize - 1)]),
                p1: seg_point(p),
                p2: seg_point(&points[idx(i as isize + 1)]),
                p3: seg_point(&points[idx(i as isize + 2)]),
                col1: p.color,
                col2: p.color,
                packed1: p.packed,
                packed2: p.packed,
                strength: [p.strength, p.strength],
                uv_u: [p.uv_u, p.uv_u],
                flags,
                _pad: [0; 5],
            }
        })
        .collect()
}

/// One fill vertex (48 bytes): position (+w=1), RGBA premultiplied at
/// draw time, normal xyz + flags packed in w (bit0 use-lights, bit1
/// order-3d depth, bit2 holdout).
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct GpFillVertex {
    pub pos: [f32; 4],
    pub color: [f32; 4],
    pub normal_flags: [f32; 4],
}

/// Fill vertex flag bits (packed into `normal_flags.w`).
pub const GP_FILL_USE_LIGHTS: u32 = 1;
pub const GP_FILL_ORDER3D: u32 = 2;
pub const GP_FILL_HOLDOUT: u32 = 4;

/// Expands indexed triangles into a non-indexed fill vertex soup with
/// flat face normals.
pub fn gp_fill_vertex_soup(
    vertices: &[[f32; 3]],
    triangles: &[[u32; 3]],
    color: [f32; 4],
    flags: u32,
) -> Vec<GpFillVertex> {
    let mut out = Vec::with_capacity(triangles.len() * 3);
    for t in triangles {
        let (a, b, c) = (
            vertices[t[0] as usize],
            vertices[t[1] as usize],
            vertices[t[2] as usize],
        );
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let w = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = norm3(cross3(u, w));
        for p in [a, b, c] {
            out.push(GpFillVertex {
                pos: [p[0], p[1], p[2], 1.0],
                color,
                normal_flags: [n[0], n[1], n[2], flags as f32],
            });
        }
    }
    out
}

pub const GP_FILL_WGSL: &str = r#"
struct FillUniform {
    view_proj: mat4x4<f32>,
    params: vec4<f32>,
};
struct FillVert {
    pos: vec4<f32>,
    color: vec4<f32>,
    normal_flags: vec4<f32>,
};
struct GpLight {
    color_type: vec4<f32>,
    position_spot: vec4<f32>,
    forward_blend: vec4<f32>,
    right_: vec4<f32>,
    up_: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: FillUniform;
@group(0) @binding(1) var<storage, read> verts: array<FillVert>;
@group(0) @binding(2) var<storage, read> gp_lights: array<GpLight, 16>;
@group(0) @binding(3) var gp_scene_depth_tx: texture_depth_2d;
@group(0) @binding(4) var gp_depth_samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) wpos: vec3<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) @interpolate(flat) flags: u32,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    let v = verts[vid];
    var out: VsOut;
    out.pos = u.view_proj * v.pos;
    out.color = v.color;
    out.wpos = v.pos.xyz;
    out.normal = v.normal_flags.xyz;
    out.flags = u32(v.normal_flags.w + 0.5);
    return out;
}

fn gp_lighting(wpos: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    var light_accum = vec3<f32>(0.0);
    for (var i = 0u; i < 16u; i++) {
        let gl = gp_lights[i];
        if (gl.color_type.x == -1.0) {
            break;
        }
        var L = gl.position_spot.xyz - wpos;
        var vis = 1.0;
        let ltype = u32(gl.color_type.w + 0.5);
        if (ltype == 1u) {
            let rot_scale = mat3x3<f32>(gl.right_.xyz, gl.up_.xyz, gl.forward_blend.xyz);
            var local_L = rot_scale * L;
            let lz = select(1e-6, local_L.z, abs(local_L.z) >= 1e-6);
            local_L /= abs(lz);
            let ellipse = inverseSqrt(dot(local_L, local_L));
            vis *= smoothstep(0.0, 1.0, (ellipse - gl.position_spot.w) / gl.forward_blend.w);
            vis *= step(0.0, local_L.z);
        }
        let L2 = max(dot(L, L), 1e-6);
        if (ltype < 2u) {
            vis /= L2;
        } else {
            L = gl.forward_blend.xyz;
        }
        if (ltype != 3u) {
            L /= sqrt(max(dot(L, L), 1e-6));
            vis *= clamp(dot(normal, L), 0.0, 1.0);
        }
        light_accum += vis * gl.color_type.xyz;
    }
    return clamp(light_accum, vec3<f32>(0.0), vec3<f32>(1e10));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if ((in.flags & 2u) != 0u) {
        let uv = in.pos.xy / u.params.yz;
        let scene_depth = textureSampleLevel(gp_scene_depth_tx, gp_depth_samp, uv, 0);
        if (in.pos.z > scene_depth) {
            discard;
        }
    }
    let a = in.color.a;
    if (a < 0.001) {
        discard;
    }
    if (u.params.x > 0.5) {
        return vec4<f32>(0.0, 0.0, 0.0, a);
    }
    var rgb = in.color.rgb;
    if ((in.flags & 1u) != 0u) {
        let n_len = length(in.normal);
        let n = select(vec3<f32>(0.0, 0.0, 1.0), in.normal / n_len, n_len > 1e-6);
        rgb *= gp_lighting(in.wpos, n);
    }
    return vec4<f32>(rgb * a, a);
}
"#;

/// CPU oracle of `colorspace_scene_to_perceptual` (K-GP28 accumulation).
pub fn gp_scene_to_perceptual(c: [f32; 4]) -> [f32; 4] {
    [
        (c[0].max(0.0) + 0.5).log2(),
        (c[1].max(0.0) + 0.5).log2(),
        (c[2].max(0.0) + 0.5).log2(),
        c[3],
    ]
}

/// CPU oracle of `colorspace_perceptual_to_scene`.
pub fn gp_perceptual_to_scene(c: [f32; 4]) -> [f32; 4] {
    [c[0].exp2() - 0.5, c[1].exp2() - 0.5, c[2].exp2() - 0.5, c[3]]
}

pub const GP_STROKE_WGSL: &str = r#"
struct Seg {
    p0: vec4<f32>,
    p1: vec4<f32>,
    p2: vec4<f32>,
    p3: vec4<f32>,
    col1: vec4<f32>,
    col2: vec4<f32>,
    packed1: i32,
    packed2: i32,
    strength: vec2<f32>,
    uv_u: vec2<f32>,
    flags: u32,
    _pad: array<u32, 5>,
};
struct GpUniform {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    viewport_res: vec4<f32>,
    params: vec4<f32>,
    cam_right: vec4<f32>,
    cam_back: vec4<f32>,
};
struct GpLight {
    color_type: vec4<f32>,
    position_spot: vec4<f32>,
    forward_blend: vec4<f32>,
    right_: vec4<f32>,
    up_: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: GpUniform;
@group(0) @binding(1) var<storage, read> segs: array<Seg>;
@group(0) @binding(2) var gp_scene_depth_tx: texture_depth_2d;
@group(0) @binding(3) var gp_depth_samp: sampler;
@group(0) @binding(4) var<storage, read> gp_lights: array<GpLight, 16>;

const GP_MITER_ROUND: f32 = -2.0;
const GP_MITER_BEVEL: f32 = -1.0;
const GP_SEGMENT_START: u32 = 65536u;
const GP_SEGMENT_END: u32 = 131072u;
const GP_STROKE_ORDER3D: u32 = 1024u;
const GP_STROKE_USE_LIGHTS: u32 = 512u;

fn saturate(x: f32) -> f32 { return clamp(x, 0.0, 1.0); }
fn orthogonal(v: vec2<f32>) -> vec2<f32> { return vec2<f32>(-v.y, v.x); }
fn safe_normalize(v: vec2<f32>) -> vec2<f32> {
    let l = length(v);
    if (l > 1e-8) { return v / l; }
    return vec2<f32>(0.0);
}
fn decode_aspect(packed: i32) -> vec2<f32> {
    let asp = f32(bitcast<u32>(packed) & 0x1FFu) * (1.0 / 255.0);
    if (asp > 1.0) { return vec2<f32>(1.0, asp - 1.0); }
    return vec2<f32>(asp, 1.0);
}
fn decode_uvrot(packed: i32) -> f32 {
    let udata = bitcast<u32>(packed);
    var uvrot = 1e-8 + f32((udata & 0x1FE00u) >> 9u) * (1.0 / 255.0);
    if ((udata & 0x20000u) != 0u) { uvrot = -uvrot; }
    return uvrot;
}
fn decode_miter_limit(packed: i32) -> f32 {
    let miter_data = (bitcast<u32>(packed) & 0xFC000000u) >> 26u;
    if (miter_data == 0u) { return GP_MITER_ROUND; }
    if (miter_data == 63u) { return GP_MITER_BEVEL; }
    let angle = f32(miter_data) * (3.14159265 / 62.0);
    return cos(angle);
}
fn hardness_mask(dist_in: f32, hardfac: f32) -> f32 {
    var dist = clamp(1.0 - dist_in, 0.0, 1.0);
    if (hardfac > 0.999) {
        return select(0.0, 1.0, dist > 1e-8);
    }
    let hardness = 1.0 - hardfac;
    dist = pow(dist, mix(0.0, 10.0, hardness));
    return smoothstep(0.0, 1.0, dist);
}
fn segment_mask(frag: vec2<f32>, p1: vec2<f32>, p2: vec2<f32>, p0: vec2<f32>, p3: vec2<f32>,
                thickness: f32, hardfac: f32, miter_limit: vec2<f32>) -> f32 {
    let both_round = (miter_limit.x == GP_MITER_ROUND) && (miter_limit.y == GP_MITER_ROUND);
    let is_start = dot(p0 - p1, p0 - p1) < 1e-6;
    let is_end = dot(p2 - p3, p2 - p3) < 1e-6;
    let both_ends = is_start && is_end;
    let radius = thickness * 0.5;
    let pos1 = frag - p1;
    let line1 = p2 - p1;
    let tan1 = orthogonal(line1);
    let len_sq1 = dot(line1, line1);
    if (len_sq1 < 1e-12 || radius <= 1e-6) {
        return 0.0;
    }
    let t1 = dot(pos1, line1) / len_sq1;
    var dist = dot(pos1 - saturate(t1) * line1, pos1 - saturate(t1) * line1);
    if (both_round || both_ends) {
        return hardness_mask(sqrt(dist) / radius, hardfac);
    }
    let line0 = p1 - p0;
    let tan0 = orthogonal(line0);
    let len_sq0 = dot(line0, line0);
    let pos2 = frag - p2;
    let line2 = p3 - p2;
    let tan2 = orthogonal(line2);
    let len_sq2 = dot(line2, line2);
    let t0 = dot(pos1, line0);
    let t2 = dot(pos2, line2);
    let tan_norm0 = select(vec2<f32>(0.0), tan0 / sqrt(max(len_sq0, 1e-12)), len_sq0 > 1e-12);
    let tan_norm1 = tan1 / sqrt(len_sq1);
    let tan_norm2 = select(vec2<f32>(0.0), tan2 / sqrt(max(len_sq2, 1e-12)), len_sq2 > 1e-12);
    let dist_sq_1 = dot(pos1 - t1 * line1, pos1 - t1 * line1);
    if (t1 <= 0.0 && t0 >= 0.0 && !is_start && miter_limit.x != GP_MITER_ROUND) {
        if (miter_limit.x == GP_MITER_BEVEL && len_sq0 > 1e-12) {
            let bevel_tan = orthogonal(tan_norm0 - tan_norm1);
            let denom = dot(tan_norm1, bevel_tan);
            if (abs(denom) > 1e-12) {
                dist = dot(pos1, bevel_tan) / denom;
                dist = dist * dist;
            } else {
                dist = dist_sq_1;
            }
        } else {
            dist = dist_sq_1;
        }
    }
    if (t1 >= 1.0 && t2 <= 0.0 && !is_end && miter_limit.y != GP_MITER_ROUND) {
        if (miter_limit.y == GP_MITER_BEVEL && len_sq2 > 1e-12) {
            let bevel_tan = orthogonal(tan_norm2 - tan_norm1);
            let denom = dot(tan_norm1, bevel_tan);
            if (abs(denom) > 1e-12) {
                dist = dot(pos2, bevel_tan) / denom;
                dist = dist * dist;
            } else {
                dist = dist_sq_1;
            }
        } else {
            dist = dist_sq_1;
        }
    }
    return hardness_mask(sqrt(dist) / radius, hardfac);
}
fn stroke_mask(p1: vec2<f32>, p2: vec2<f32>, p0: vec2<f32>, p3: vec2<f32>, uv: vec2<f32>,
               flags: u32, thickness: f32, hardfac: f32, miter_limit: vec2<f32>,
               frag: vec2<f32>) -> f32 {
    if ((flags & 3u) != 0u) {
        var u2 = uv * 2.0 - 1.0;
        if ((flags & 64u) != 0u) {
            return hardness_mask(length(u2), hardfac);
        }
        u2 = abs(u2);
        return hardness_mask(max(u2.x, u2.y), hardfac);
    }
    return segment_mask(frag, p1, p2, p0, p3, thickness, hardfac, miter_limit);
}
fn project_ss(v: vec4<f32>) -> vec2<f32> {
    let safe_w = select(v.w, 1e-4, v.w <= 1e-4);
    return ((v.xy / safe_w) * 0.5 + 0.5) * u.viewport_res.xy;
}
fn thickness_modulate(thickness: f32) -> f32 {
    let m3 = mat3x3<f32>(u.model[0].xyz, u.model[1].xyz, u.model[2].xyz);
    var t = length(m3 * vec3<f32>(thickness * 0.577350269));
    t *= u.params.x * u.viewport_res.y;
    return t;
}

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) sspos: vec4<f32>,
    @location(2) sspos_adj: vec4<f32>,
    @location(3) @interpolate(linear) thickness: vec4<f32>,
    @location(4) @interpolate(linear) hardness: f32,
    @location(5) uv: vec2<f32>,
    @location(6) @interpolate(flat) flags: u32,
    @location(7) wpos: vec3<f32>,
    @location(8) normal: vec3<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> VsOut {
    var corners = array<vec4<f32>, 6>(
        vec4<f32>(-1.0, -1.0, 1.0, 0.0), vec4<f32>(-1.0, 1.0, 1.0, 0.0),
        vec4<f32>(1.0, 1.0, 0.0, 0.0), vec4<f32>(-1.0, -1.0, 1.0, 0.0),
        vec4<f32>(1.0, 1.0, 0.0, 0.0), vec4<f32>(1.0, -1.0, 0.0, 0.0),
    );
    let c = corners[vid % 6u];
    let x = c.x;
    let y = c.y;
    let s = segs[iid];
    let is_dot = ((s.flags & 3u) != 0u);
    let is_squares = ((s.flags & 64u) == 0u);
    let seg_start = ((s.flags & GP_SEGMENT_START) != 0u);
    let seg_end = ((s.flags & GP_SEGMENT_END) != 0u);
    let use_curr = is_dot || (c.z > 0.5);

    let wpos0 = (u.model * vec4<f32>(s.p0.xyz, 1.0)).xyz;
    let wpos1 = (u.model * vec4<f32>(s.p1.xyz, 1.0)).xyz;
    let wpos2 = (u.model * vec4<f32>(s.p2.xyz, 1.0)).xyz;
    let wpos3 = (u.model * vec4<f32>(s.p3.xyz, 1.0)).xyz;
    let ndc0 = u.view_proj * vec4<f32>(wpos0, 1.0);
    let ndc1 = u.view_proj * vec4<f32>(wpos1, 1.0);
    let ndc2 = u.view_proj * vec4<f32>(wpos2, 1.0);
    let ndc3 = u.view_proj * vec4<f32>(wpos3, 1.0);

    let ss0 = project_ss(ndc0);
    let ss1 = project_ss(ndc1);
    let ss2 = project_ss(ndc2);
    let ss3 = project_ss(ndc3);

    let line = safe_normalize(ss2 - ss1);
    let line1 = safe_normalize(ss1 - ss0);
    let line2 = safe_normalize(ss3 - ss2);
    let line_adj = select(line2, line1, use_curr);

    let thick_raw = select(s.p2.w, s.p1.w, use_curr);
    let thickness = thickness_modulate(abs(thick_raw));
    let clamped_thickness = max(thickness, 0.0);

    var out: VsOut;
    var out_ndc = select(ndc2, ndc1, use_curr);
    out.uv = vec2<f32>(x, y) * 0.5 + 0.5;
    out.hardness = select(
        f32((bitcast<u32>(s.packed2) & 0x3FC0000u) >> 18u) * (1.0 / 255.0),
        f32((bitcast<u32>(s.packed1) & 0x3FC0000u) >> 18u) * (1.0 / 255.0),
        use_curr);
    out.sspos = vec4<f32>(ss1, ss2);
    out.sspos_adj = vec4<f32>(select(ss1, ss0, !seg_start), select(ss2, ss3, !seg_end));
    out.flags = s.flags;

    if (is_dot) {
        let alignment_mode = s.flags & 3u;
        var x_axis: vec2<f32>;
        if (alignment_mode == 1u) {
            x_axis = select(line_adj, line, !seg_end);
        } else if (alignment_mode == 3u) {
            x_axis = vec2<f32>(1.0, 0.0);
        } else {
            let wx = wpos1 + u.model[0].xyz;
            let ndc_x = u.view_proj * vec4<f32>(wx, 1.0);
            let ss_x = project_ss(ndc_x);
            x_axis = safe_normalize(ss_x - ss1);
        }
        let uv_rot = decode_uvrot(s.packed1);
        let rot_sin = sqrt(max(0.0, 1.0 - uv_rot * uv_rot)) * sign(uv_rot);
        let rot_cos = abs(uv_rot);
        let rot_m = mat2x2<f32>(vec2<f32>(rot_cos, -rot_sin), vec2<f32>(rot_sin, rot_cos));
        x_axis = rot_m * x_axis;
        let align_m = mat2x2<f32>(vec2<f32>(u.params.y, -u.params.z), vec2<f32>(u.params.z, u.params.y));
        x_axis = align_m * x_axis;
        let y_axis = vec2<f32>(-x_axis.y, x_axis.x);
        let aspect = decode_aspect(s.packed1);
        let ax = x * aspect.x;
        let ay = y * aspect.y;
        out_ndc = vec4<f32>(out_ndc.xy + (ax * x_axis + ay * y_axis) * u.viewport_res.zw * clamped_thickness, out_ndc.zw);
        let big = 1e18;
        out.thickness = vec4<f32>(
            select(big, clamped_thickness / out_ndc.w, !is_squares),
            select(1e20, thickness / out_ndc.w, !is_squares),
            GP_MITER_ROUND, GP_MITER_ROUND);
    } else {
        let is_stroke_start = seg_start && (x < 0.0);
        let is_stroke_end = seg_end && (x > 0.0);
        let miter_limit1 = decode_miter_limit(s.packed1);
        let miter_limit2 = decode_miter_limit(s.packed2);
        let cos_angle1 = -dot(line, line1);
        let cos_angle2 = -dot(line, line2);
        var out_z = miter_limit1;
        var out_w = miter_limit2;
        if (cos_angle1 > miter_limit1 && miter_limit1 != GP_MITER_ROUND) { out_z = GP_MITER_BEVEL; }
        if (cos_angle2 > miter_limit2 && miter_limit2 != GP_MITER_ROUND) { out_w = GP_MITER_BEVEL; }
        var miter_limit = select(miter_limit2, miter_limit1, use_curr);
        if (miter_limit == GP_MITER_BEVEL || miter_limit == GP_MITER_ROUND) { miter_limit = 0.5; }
        miter_limit = max(miter_limit, 0.5);
        var miter_tan = safe_normalize(line_adj + line);
        let miter_dot = dot(miter_tan, line_adj);
        let cos_angle_adj = select(cos_angle2, cos_angle1, use_curr);
        let miter_break = cos_angle_adj > miter_limit;
        if (miter_break || is_stroke_start || is_stroke_end || abs(miter_dot) < 1e-6) {
            miter_tan = line;
        } else {
            miter_tan = miter_tan / miter_dot;
        }
        let miter = vec2<f32>(-miter_tan.y, miter_tan.x);
        var screen_ofs = miter * y;
        if ((is_stroke_start && s.strength.x > 0.0) || (is_stroke_end && s.p2.w > 0.0) ||
            (miter_break && !is_stroke_start && !is_stroke_end)) {
            screen_ofs += line * x;
        }
        out_ndc = vec4<f32>(out_ndc.xy + screen_ofs * u.viewport_res.zw * clamped_thickness, out_ndc.zw);
        let safe_ndc_w = select(out_ndc.w, 1e-4, abs(out_ndc.w) <= 1e-4);
        out.thickness = vec4<f32>(clamped_thickness / safe_ndc_w, thickness / safe_ndc_w, out_z, out_w);
        out.uv = vec2<f32>(select(s.uv_u.y, s.uv_u.x, use_curr), out.uv.y);
    }

    let col = select(s.col2, s.col1, use_curr);
    let str = abs(select(s.strength.y, s.strength.x, use_curr));
    out.color = vec4<f32>(col.rgb * col.a * str, col.a * str);
    out.pos = out_ndc;

    // K-GP3: stroke world position + camera-facing normal (upstream:
    // N = normalize(cross(cross(T, cam_z), T)); dots shade as billboards).
    var T: vec3<f32>;
    if (is_dot) {
        T = u.cam_right.xyz;
    } else if (use_curr && !seg_start) {
        T = wpos1 - wpos0;
    } else {
        T = wpos2 - wpos1;
    }
    let Tl = length(T);
    if (Tl > 1e-8) { T /= Tl; } else { T = u.cam_right.xyz; }
    var N = cross(cross(T, u.cam_back.xyz), T);
    let Nl = length(N);
    if (Nl > 1e-8) { N /= Nl; } else { N = u.cam_back.xyz; }
    out.wpos = select(wpos2, wpos1, use_curr);
    out.normal = N;
    return out;
}

fn gp_lighting(wpos: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    var light_accum = vec3<f32>(0.0);
    for (var i = 0u; i < 16u; i++) {
        let gl = gp_lights[i];
        if (gl.color_type.x == -1.0) {
            break;
        }
        var L = gl.position_spot.xyz - wpos;
        var vis = 1.0;
        let ltype = u32(gl.color_type.w + 0.5);
        if (ltype == 1u) {
            let rot_scale = mat3x3<f32>(gl.right_.xyz, gl.up_.xyz, gl.forward_blend.xyz);
            var local_L = rot_scale * L;
            let lz = select(1e-6, local_L.z, abs(local_L.z) >= 1e-6);
            local_L /= abs(lz);
            let ellipse = inverseSqrt(dot(local_L, local_L));
            vis *= smoothstep(0.0, 1.0, (ellipse - gl.position_spot.w) / gl.forward_blend.w);
            vis *= step(0.0, local_L.z);
        }
        let L2 = max(dot(L, L), 1e-6);
        if (ltype < 2u) {
            vis /= L2;
        } else {
            L = gl.forward_blend.xyz;
        }
        if (ltype != 3u) {
            L /= sqrt(max(dot(L, L), 1e-6));
            vis *= clamp(dot(normal, L), 0.0, 1.0);
        }
        light_accum += vis * gl.color_type.xyz;
    }
    return clamp(light_accum, vec3<f32>(0.0), vec3<f32>(1e10));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let frag_gl = vec2<f32>(in.pos.x, u.viewport_res.y - in.pos.y);
    // K-GP4: 3D-location mode occludes against scene depth (manual test).
    if ((in.flags & GP_STROKE_ORDER3D) != 0u) {
        let uv = in.pos.xy / u.viewport_res.xy;
        let scene_depth = textureSampleLevel(gp_scene_depth_tx, gp_depth_samp, uv, 0);
        if (in.pos.z > scene_depth) {
            discard;
        }
    }
    let mask = stroke_mask(in.sspos.xy, in.sspos.zw, in.sspos_adj.xy, in.sspos_adj.zw,
                           in.uv, in.flags, in.thickness.x, in.hardness,
                           in.thickness.zw, frag_gl);
    let aa = smoothstep(0.0, 1.0, in.thickness.y);
    let a = in.color.a * mask * aa;
    if (a < 0.001) {
        discard;
    }
    if (u.params.w > 0.5) {
        return vec4<f32>(0.0, 0.0, 0.0, a);
    }
    var rgb = in.color.rgb * mask * aa;
    if ((in.flags & GP_STROKE_USE_LIGHTS) != 0u) {
        rgb *= gp_lighting(in.wpos, normalize(in.normal));
    }
    return vec4<f32>(rgb, a);
}
"#;

/// Per-layer GP blend mode (kernel K-GP6), applied when compositing a
/// layer's premultiplied accumulation over the frame (`None`/`Add` map
/// to normal-over / additive variants in the composite shader).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GpBlendMode {
    #[default]
    Normal,
    Add,
    Subtract,
    Multiply,
    Divide,
    HardLight,
}

impl GpBlendMode {
    pub fn code(self) -> f32 {
        match self {
            GpBlendMode::Normal => 0.0,
            GpBlendMode::Add => 1.0,
            GpBlendMode::Subtract => 2.0,
            GpBlendMode::Multiply => 3.0,
            GpBlendMode::Divide => 4.0,
            GpBlendMode::HardLight => 5.0,
        }
    }
}

/// K-GP7 composite: premultiplied GP accumulation modulated by
/// `(1 - reveal)` over the resolved frame. K-GP28: when the GP
/// accumulation target is supersampled, the 2x2 subpixels are averaged
/// in perceptual space (upstream accumulation shader math). K-GP6:
/// `comp_u.w` selects the layer blend operation against a copy of the
/// destination frame (replace blending; the copy breaks the feedback
/// loop of sampling the attachment being written).
pub const GP_COMPOSITE_WGSL: &str = r#"
@group(0) @binding(0) var gp_tx: texture_2d<f32>;
@group(0) @binding(1) var reveal_tx: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var<uniform> comp_u: vec4<f32>;
@group(0) @binding(4) var dst_tx: texture_2d<f32>;
@group(0) @binding(5) var mask_tx: texture_2d<f32>;
@group(0) @binding(6) var<uniform> mask_u: vec4<f32>;

fn scene_to_perceptual(c: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(log2(max(c.rgb, vec3<f32>(0.0)) + 0.5), c.a);
}
fn perceptual_to_scene(c: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(exp2(c.rgb) - 0.5, c.a);
}

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var pts = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0),
    );
    let p = pts[vid % 3u];
    var out: VsOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let scale = u32(comp_u.z + 0.5);
    var gp: vec4<f32>;
    var rev_a: f32;
    if (scale >= 2u) {
        let out_dims = vec2<f32>(comp_u.x, comp_u.y);
        let base = floor(in.uv * out_dims) * 2.0;
        var acc = vec4<f32>(0.0);
        var racc = 0.0;
        for (var dy = 0.0; dy < 2.0; dy += 1.0) {
            for (var dx = 0.0; dx < 2.0; dx += 1.0) {
                let suv = (base + vec2<f32>(dx, dy) + 0.5) / (out_dims * 2.0);
                acc += scene_to_perceptual(textureSample(gp_tx, samp, suv));
                racc += textureSample(reveal_tx, samp, suv).a;
            }
        }
        gp = perceptual_to_scene(acc * 0.25);
        gp.a = acc.a * 0.25;
        rev_a = racc * 0.25;
    } else {
        gp = textureSample(gp_tx, samp, in.uv);
        rev_a = textureSample(reveal_tx, samp, in.uv).a;
    }
    let f = 1.0 - rev_a;
    var s = vec4<f32>(gp.rgb * f, gp.a * f);
    // K-GP6: layer mask alpha (mask_u.x = has mask, .y = invert flag).
    if (mask_u.x > 0.5) {
        let ma = textureSample(mask_tx, samp, in.uv).a;
        let mf = mix(ma, 1.0 - ma, mask_u.y);
        s = vec4<f32>(s.rgb * mf, s.a * mf);
    }
    let dst = textureSample(dst_tx, samp, in.uv);
    let da = dst.a;
    let dp = dst.rgb * da;
    let src_straight = select(vec3<f32>(1.0), s.rgb / max(s.a, 1e-4), s.a > 1e-4);
    let mode = u32(comp_u.w + 0.5);
    var out_p: vec3<f32>;
    var out_a: f32;
    if (mode == 1u) {
        out_p = dp + s.rgb;
        out_a = clamp(da + s.a, 0.0, 1.0);
    } else if (mode == 2u) {
        let b = max(dp - s.rgb, vec3<f32>(0.0));
        out_p = mix(s.rgb, b, step(1e-4, da));
        out_a = max(da, s.a);
    } else if (mode == 3u) {
        let b = mix(dp, dst.rgb * src_straight * da, s.a);
        out_p = mix(s.rgb, b, step(1e-4, da));
        out_a = max(da, s.a);
    } else if (mode == 4u) {
        let blended = dst.rgb / max(src_straight, vec3<f32>(1e-4));
        let b = mix(dp, blended * da, s.a);
        out_p = mix(s.rgb, b, step(1e-4, da));
        out_a = max(da, s.a);
    } else if (mode == 5u) {
        let hl = select(
            1.0 - 2.0 * (1.0 - dst.rgb) * (1.0 - src_straight),
            2.0 * dst.rgb * src_straight,
            src_straight < vec3<f32>(0.5),
        );
        let b = mix(dp, hl * da, s.a);
        out_p = mix(s.rgb, b, step(1e-4, da));
        out_a = max(da, s.a);
    } else {
        out_p = s.rgb + dp * (1.0 - s.a);
        out_a = s.a + da * (1.0 - s.a);
    }
    let out_rgb = out_p / max(out_a, 1e-4);
    return vec4<f32>(clamp(out_rgb, vec3<f32>(0.0), vec3<f32>(1.0)), clamp(out_a, 0.0, 1.0));
}
"#;

/// GP pass uniform (160 bytes): view-projection, model matrix,
/// viewport resolution (+ reciprocal), and params
/// (`x` = projection `[1][1]`, `yz` = alignment rotation cos/sin).
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct GpStrokeUniform {
    pub view_proj: [[f32; 4]; 4],
    pub model: [[f32; 4]; 4],
    pub viewport_res: [f32; 4],
    pub params: [f32; 4],
    /// Camera right/backward axes (inverse-view columns) for normals.
    pub cam_right: [f32; 4],
    pub cam_back: [f32; 4],
}

/// Fill pass uniform (80 bytes): view-projection + params
/// (`x` = holdout mode, `yz` = viewport size for depth sampling).
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct GpFillUniform {
    pub view_proj: [[f32; 4]; 4],
    pub params: [f32; 4],
}

impl crate::pipeline::gbuffer_pass::GbufferPipeline {
    /// Uploads (or replaces) a GP stroke segment set under `key`
    /// (K-GP1). Segments flagged `GP_STROKE_HOLDOUT` go to the reveal
    /// set (K-GP7); the rest render into the GP accumulation target.
    pub(crate) fn upload_gp_strokes(
        &mut self,
        device: &wgpu::Device,
        key: u64,
        segments: &[GpStrokeSegmentData],
    ) -> Result<(), String> {
        for s in segments {
            s.validate()?;
        }
        use wgpu::util::DeviceExt;
        let upload = |device: &wgpu::Device,
                          map: &mut std::collections::HashMap<u64, (wgpu::Buffer, u32)>,
                          part: Vec<GpStrokeSegmentData>| {
            if part.is_empty() {
                map.remove(&key);
                return;
            }
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("nprv3-gp-strokes"),
                contents: bytemuck::cast_slice(&part),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            });
            map.insert(key, (buffer, part.len() as u32));
        };
        let (normal, holdout): (Vec<_>, Vec<_>) = segments
            .iter()
            .copied()
            .partition(|s| (s.flags & GP_STROKE_HOLDOUT) == 0);
        upload(device, &mut self.gp_stroke_sets, normal);
        upload(device, &mut self.gp_holdout_sets, holdout);
        Ok(())
    }

    pub(crate) fn remove_gp_strokes(&mut self, key: u64) {
        self.gp_stroke_sets.remove(&key);
        self.gp_holdout_sets.remove(&key);
    }

    pub(crate) fn gp_stroke_count(&self, key: u64) -> u32 {
        self.gp_stroke_sets.get(&key).map(|(_, n)| *n).unwrap_or(0)
            + self.gp_holdout_sets.get(&key).map(|(_, n)| *n).unwrap_or(0)
    }

    /// K-GP3: replaces the GP light pool used by lit strokes.
    pub(crate) fn set_gp_lights(&mut self, lights: &[GpLight]) {
        self.gp_lights = lights.to_vec();
    }

    /// K-GP5: uploads (or replaces) a GP fill vertex set under `key`.
    /// Vertices flagged `GP_FILL_HOLDOUT` go to the reveal set.
    pub(crate) fn upload_gp_fills(
        &mut self,
        device: &wgpu::Device,
        key: u64,
        verts: &[GpFillVertex],
    ) -> Result<(), String> {
        use wgpu::util::DeviceExt;
        let upload = |map: &mut std::collections::HashMap<u64, (wgpu::Buffer, u32)>,
                          part: Vec<GpFillVertex>| {
            if part.is_empty() {
                map.remove(&key);
                return;
            }
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("nprv3-gp-fills"),
                contents: bytemuck::cast_slice(&part),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            });
            map.insert(key, (buffer, part.len() as u32));
        };
        let (normal, holdout): (Vec<_>, Vec<_>) = verts.iter().copied().partition(|v| {
            (v.normal_flags[3] as u32 & GP_FILL_HOLDOUT) == 0
        });
        upload(&mut self.gp_fill_sets, normal);
        upload(&mut self.gp_fill_holdout_sets, holdout);
        Ok(())
    }

    pub(crate) fn remove_gp_fills(&mut self, key: u64) {
        self.gp_fill_sets.remove(&key);
        self.gp_fill_holdout_sets.remove(&key);
    }

    /// K-GP6: uploads one layer's segments + fills under `key` with a
    /// blend mode (drawn in key order, composited per layer).
    pub(crate) fn upload_gp_layer(
        &mut self,
        device: &wgpu::Device,
        key: u64,
        segments: &[GpStrokeSegmentData],
        fills: &[GpFillVertex],
        blend: GpBlendMode,
    ) -> Result<(), String> {
        self.upload_gp_strokes(device, key, segments)?;
        self.upload_gp_fills(device, key, fills)?;
        self.gp_layer_blends.insert(key, blend);
        Ok(())
    }

    pub(crate) fn remove_gp_layer(&mut self, key: u64) {
        self.remove_gp_strokes(key);
        self.remove_gp_fills(key);
        self.gp_layer_blends.remove(&key);
        self.gp_layer_masks.remove(&key);
    }

    /// K-GP6: uploads a mask source set (segments + fills) rendered
    /// into the mask target on demand; never composited directly.
    pub(crate) fn upload_gp_mask_source(
        &mut self,
        device: &wgpu::Device,
        key: u64,
        segments: &[GpStrokeSegmentData],
        fills: &[GpFillVertex],
    ) -> Result<(), String> {
        use wgpu::util::DeviceExt;
        let mk = |label: &str, bytes: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            })
        };
        if segments.is_empty() {
            self.gp_mask_stroke_sets.remove(&key);
        } else {
            let b = mk("nprv3-gp-mask-strokes", bytemuck::cast_slice(segments));
            self.gp_mask_stroke_sets
                .insert(key, (b, segments.len() as u32));
        }
        if fills.is_empty() {
            self.gp_mask_fill_sets.remove(&key);
        } else {
            let b = mk("nprv3-gp-mask-fills", bytemuck::cast_slice(fills));
            self.gp_mask_fill_sets
                .insert(key, (b, fills.len() as u32));
        }
        Ok(())
    }

    pub(crate) fn remove_gp_mask_source(&mut self, key: u64) {
        self.gp_mask_stroke_sets.remove(&key);
        self.gp_mask_fill_sets.remove(&key);
    }

    /// K-GP6: uploads a layer with a mask reference `(source_key, invert)`.
    pub(crate) fn upload_gp_layer_masked(
        &mut self,
        device: &wgpu::Device,
        key: u64,
        segments: &[GpStrokeSegmentData],
        fills: &[GpFillVertex],
        blend: GpBlendMode,
        mask: Option<(u64, bool)>,
    ) -> Result<(), String> {
        self.upload_gp_layer(device, key, segments, fills, blend)?;
        match mask {
            Some(m) => {
                self.gp_layer_masks.insert(key, m);
            }
            None => {
                self.gp_layer_masks.remove(&key);
            }
        }
        Ok(())
    }

    pub(crate) fn gp_fill_count(&self, key: u64) -> u32 {
        self.gp_fill_sets.get(&key).map(|(_, n)| *n).unwrap_or(0)
            + self.gp_fill_holdout_sets.get(&key).map(|(_, n)| *n).unwrap_or(0)
    }

    /// Draws all GP stroke sets (sorted by key): normal strokes into
    /// the GP accumulation target, holdout strokes into the reveal
    /// target (K-GP7), then composites premultiplied GP modulated by
    /// `(1 - reveal)` over the resolved frame. Points are renderer
    /// world-space; the model matrix is identity (per-set transforms
    /// are baked into the uploaded points by the bridge).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_gp_strokes(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        targets: &crate::pipeline::gbuffer_pass::GbufferTargets,
        view_proj: glam::Mat4,
        winmat_11: f32,
        cam_right: glam::Vec3,
        cam_back: glam::Vec3,
        width: u32,
        height: u32,
    ) {
        if (self.gp_stroke_sets.is_empty()
            && self.gp_holdout_sets.is_empty()
            && self.gp_fill_sets.is_empty()
            && self.gp_fill_holdout_sets.is_empty())
            || width == 0
            || height == 0
        {
            return;
        }
        let gp_w = width * targets.gp_scale;
        let gp_h = height * targets.gp_scale;
        let make_uniform = |holdout_mode: f32| GpStrokeUniform {
            view_proj: view_proj.to_cols_array_2d(),
            model: glam::Mat4::IDENTITY.to_cols_array_2d(),
            viewport_res: [
                gp_w as f32,
                gp_h as f32,
                1.0 / gp_w as f32,
                1.0 / gp_h as f32,
            ],
            params: [winmat_11, 1.0, 0.0, holdout_mode],
            cam_right: [cam_right.x, cam_right.y, cam_right.z, 0.0],
            cam_back: [cam_back.x, cam_back.y, cam_back.z, 0.0],
        };
        queue.write_buffer(
            &self.gp_stroke_uniform_buf,
            0,
            bytemuck::bytes_of(&make_uniform(0.0)),
        );
        queue.write_buffer(
            &self.gp_holdout_uniform_buf,
            0,
            bytemuck::bytes_of(&make_uniform(1.0)),
        );
        queue.write_buffer(
            &self.gp_light_buf,
            0,
            bytemuck::cast_slice(&gp_light_array(&self.gp_lights)),
        );
        let make_fill_uniform = |holdout_mode: f32| GpFillUniform {
            view_proj: view_proj.to_cols_array_2d(),
            params: [holdout_mode, gp_w as f32, gp_h as f32, 0.0],
        };
        queue.write_buffer(
            &self.gp_fill_uniform_buf,
            0,
            bytemuck::bytes_of(&make_fill_uniform(0.0)),
        );
        queue.write_buffer(
            &self.gp_fill_holdout_uniform_buf,
            0,
            bytemuck::bytes_of(&make_fill_uniform(1.0)),
        );

        // K-GP6: layer keys in draw order (union of all set maps).
        let mut layer_keys: Vec<u64> = Vec::new();
        for k in self
            .gp_stroke_sets
            .keys()
            .chain(self.gp_holdout_sets.keys())
            .chain(self.gp_fill_sets.keys())
            .chain(self.gp_fill_holdout_sets.keys())
            .chain(self.gp_layer_blends.keys())
        {
            if !layer_keys.contains(k) {
                layer_keys.push(*k);
            }
        }
        layer_keys.sort_unstable();
        // One composite uniform slot (16 B) per layer at 256-byte stride.
        {
            let mut slots = [[0.0f32; 4]; 64 * 16];
            for (i, key) in layer_keys.iter().take(64).enumerate() {
                let blend = self
                    .gp_layer_blends
                    .get(key)
                    .copied()
                    .unwrap_or_default();
                slots[i * 16] = [
                    width as f32,
                    height as f32,
                    targets.gp_scale as f32,
                    blend.code(),
                ];
            }
            queue.write_buffer(
                &self.gp_composite_uniform_buf,
                0,
                bytemuck::cast_slice(&slots),
            );
            let mut mslots = [[0.0f32; 4]; 64 * 16];
            for (i, key) in layer_keys.iter().take(64).enumerate() {
                if let Some(&(_mk, invert)) = self.gp_layer_masks.get(key) {
                    mslots[i * 16] = [1.0, if invert { 1.0 } else { 0.0 }, 0.0, 0.0];
                }
            }
            queue.write_buffer(
                &self.gp_mask_uniform_buf,
                0,
                bytemuck::cast_slice(&mslots),
            );
        }

        let draw_sets = |encoder: &mut wgpu::CommandEncoder,
                         pipeline: &wgpu::RenderPipeline,
                         uniform_buf: &wgpu::Buffer,
                         sets: &std::collections::HashMap<u64, (wgpu::Buffer, u32)>,
                         keys: &[u64],
                         view: &wgpu::TextureView,
                         clear: bool,
                         label: &str| {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: if clear {
                            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            rpass.set_pipeline(pipeline);
            for key in keys {
                let Some((buffer, count)) = sets.get(key) else {
                    continue;
                };
                if *count == 0 {
                    continue;
                }
                let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("nprv3-gp-stroke-bg"),
                    layout: &self.gp_stroke_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: uniform_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&targets.depth_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::Sampler(&self.gp_depth_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: self.gp_light_buf.as_entire_binding(),
                        },
                    ],
                });
                rpass.set_bind_group(0, &bg, &[]);
                rpass.draw(0..6, 0..*count);
            }
        };

        // K-GP5 fills first within each layer (upstream draws fill under
        // stroke), clearing both GP targets; strokes accumulate on top.
        let draw_fill_sets = |encoder: &mut wgpu::CommandEncoder,
                              pipeline: &wgpu::RenderPipeline,
                              uniform_buf: &wgpu::Buffer,
                              sets: &std::collections::HashMap<u64, (wgpu::Buffer, u32)>,
                              keys: &[u64],
                              view: &wgpu::TextureView,
                              label: &str| {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            rpass.set_pipeline(pipeline);
            for key in keys {
                let Some((buffer, count)) = sets.get(key) else {
                    continue;
                };
                if *count == 0 {
                    continue;
                }
                let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("nprv3-gp-fill-bg"),
                    layout: &self.gp_fill_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: uniform_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: self.gp_light_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(&targets.depth_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::Sampler(&self.gp_depth_sampler),
                        },
                    ],
                });
                rpass.set_bind_group(0, &bg, &[]);
                rpass.draw(0..*count, 0..1);
            }
        };

        // K-GP7: holdout revealage is global across layers (upstream
        // single-pass semantics): render every holdout set first, then
        // each layer's composite modulates by the combined reveal.
        draw_fill_sets(
            encoder,
            &self.gp_fill_holdout_pipeline,
            &self.gp_fill_holdout_uniform_buf,
            &self.gp_fill_holdout_sets,
            &layer_keys,
            &targets.reveal_view,
            "nprv3-gp-fill-reveal-pass",
        );
        draw_sets(
            encoder,
            &self.gp_holdout_pipeline,
            &self.gp_holdout_uniform_buf,
            &self.gp_holdout_sets,
            &layer_keys,
            &targets.reveal_view,
            false,
            "nprv3-gp-reveal-pass",
        );

        for (layer_idx, key) in layer_keys.iter().take(64).enumerate() {
            let one = [*key];
            draw_fill_sets(
                encoder,
                &self.gp_fill_pipeline,
                &self.gp_fill_uniform_buf,
                &self.gp_fill_sets,
                &one,
                &targets.gp_view,
                "nprv3-gp-fill-pass",
            );
            draw_sets(
                encoder,
                &self.gp_stroke_pipeline,
                &self.gp_stroke_uniform_buf,
                &self.gp_stroke_sets,
                &one,
                &targets.gp_view,
                false,
                "nprv3-gp-accum-pass",
            );

            // K-GP6: render this layer's mask source into the mask target.
            if let Some(&(mask_key, _invert)) = self.gp_layer_masks.get(key) {
                let mone = [mask_key];
                draw_fill_sets(
                    encoder,
                    &self.gp_fill_pipeline,
                    &self.gp_fill_uniform_buf,
                    &self.gp_mask_fill_sets,
                    &mone,
                    &targets.mask_view,
                    "nprv3-gp-mask-fill-pass",
                );
                draw_sets(
                    encoder,
                    &self.gp_stroke_pipeline,
                    &self.gp_stroke_uniform_buf,
                    &self.gp_mask_stroke_sets,
                    &mone,
                    &targets.mask_view,
                    false,
                    "nprv3-gp-mask-stroke-pass",
                );
            }

            // K-GP6: snapshot destination, then composite this layer.
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &targets.final_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &targets.final_copy_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            let composite_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("nprv3-gp-composite-bg"),
                layout: &self.gp_composite_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&targets.gp_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&targets.reveal_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.gp_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.gp_composite_uniform_buf,
                            offset: (layer_idx * 256) as u64,
                            size: std::num::NonZeroU64::new(16),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&targets.final_copy_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(&targets.mask_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.gp_mask_uniform_buf,
                            offset: (layer_idx * 256) as u64,
                            size: std::num::NonZeroU64::new(16),
                        }),
                    },
                ],
            });
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-gp-composite-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.final_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            rpass.set_pipeline(&self.gp_composite_pipeline);
            rpass.set_bind_group(0, &composite_bg, &[]);
            rpass.draw(0..3, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(x: f32, y: f32, thickness: f32) -> GpPointInput {
        GpPointInput::new([x, y, 0.0], thickness, [0.0, 0.0, 0.0, 1.0])
    }

    #[test]
    fn gp_packed_decode_matches_blender_bit_layout() {
        // miter bits 31 (cos(pi/2) ~ 0), hardness raw 255, uvrot raw 128, aspect raw 255.
        let packed = ((31u32 << 26) | (255u32 << 18) | (128u32 << 9) | 255u32) as i32;
        assert_eq!(gp_decode_aspect(packed), [1.0, 1.0]);
        assert!((gp_decode_uvrot(packed) - (128.0 / 255.0)).abs() < 1e-6);
        assert!((gp_decode_hardness(packed) - 1.0).abs() < 1e-6);
        assert!(gp_decode_miter_limit(packed).abs() < 1e-6, "cos(pi/2)");
        assert_eq!(gp_decode_miter_limit(0), GP_MITER_ROUND);
        let bevel = (63u32 << 26) as i32;
        assert_eq!(gp_decode_miter_limit(bevel), GP_MITER_BEVEL);
        let negative_uvrot = ((1u32 << 17) | (64u32 << 9)) as i32;
        assert!(gp_decode_uvrot(negative_uvrot) < 0.0);
        assert!((gp_decode_uvrot(negative_uvrot).abs() - (1e-8 + 64.0 / 255.0)).abs() < 1e-6);
    }

    #[test]
    fn gp_hardness_mask_hard_step_and_soft_falloff() {
        assert_eq!(gp_hardness_mask(0.0, 1.0), 1.0);
        assert_eq!(gp_hardness_mask(0.5, 1.0), 1.0);
        assert_eq!(gp_hardness_mask(1.0, 1.0), 0.0);
        assert_eq!(gp_hardness_mask(1.5, 1.0), 0.0);
        assert_eq!(gp_hardness_mask(0.0, 0.0), 1.0);
        let soft = gp_hardness_mask(0.5, 0.0);
        assert!(soft > 0.0 && soft < 0.001, "soft={soft}");
    }

    #[test]
    fn gp_segment_mask_round_caps_and_miter_bevel_difference() {
        // Round caps (both ends): centre covered, beyond radius empty.
        let m = gp_segment_mask(
            [5.0, 0.0],
            [0.0, 0.0],
            [10.0, 0.0],
            [0.0, 0.0],
            [10.0, 0.0],
            10.0,
            1.0,
            [GP_MITER_ROUND, GP_MITER_ROUND],
        );
        assert_eq!(m, 1.0);
        let outside = gp_segment_mask(
            [5.0, 6.0],
            [0.0, 0.0],
            [10.0, 0.0],
            [0.0, 0.0],
            [10.0, 0.0],
            10.0,
            1.0,
            [GP_MITER_ROUND, GP_MITER_ROUND],
        );
        assert_eq!(outside, 0.0);

        // Right-angle corner at p1=(0,0): at (4,-1) a miter join stays
        // covered (dist 4/5) while a bevel join is cut (dist 5/5).
        let args = |frag: [f32; 2], miter1: f32| {
            gp_segment_mask(
                frag,
                [0.0, 0.0],
                [0.0, 10.0],
                [-10.0, 0.0],
                [0.0, 20.0],
                10.0,
                1.0,
                [miter1, GP_MITER_ROUND],
            )
        };
        assert_eq!(args([4.0, -1.0], 0.5), 1.0, "miter keeps the corner");
        assert_eq!(args([4.0, -1.0], GP_MITER_BEVEL), 0.0, "bevel cuts the corner");
    }

    #[test]
    fn gp_thickness_modulate_scales_by_model_and_projection() {
        let identity = gp_thickness_modulate(0.02, glam::Mat3::IDENTITY, 2.0, 1000.0);
        assert!((identity - 40.0).abs() < 1e-3, "identity={identity}");
        let scaled = gp_thickness_modulate(0.02, glam::Mat3::from_diagonal(glam::Vec3::splat(2.0)), 2.0, 1000.0);
        assert!((scaled - 80.0).abs() < 1e-3, "scaled={scaled}");
    }

    #[test]
    fn gp_stroke_segments_open_cyclic_and_single() {
        let pts = vec![pt(0.0, 0.0, 0.1), pt(1.0, 0.0, 0.1), pt(1.0, 1.0, 0.1)];
        let open = gp_stroke_segments(&pts, false, 0);
        assert_eq!(open.len(), 2);
        assert_eq!(open[0].p0, open[0].p1, "first segment duplicates start adjacency");
        assert_ne!(open[0].flags & GP_SEGMENT_START, 0);
        assert_eq!(open[1].p3, open[1].p2, "last segment duplicates end adjacency");
        assert_ne!(open[1].flags & GP_SEGMENT_END, 0);
        assert_eq!(open[0].p2, open[1].p1, "shared middle point");

        let cyclic = gp_stroke_segments(&pts, true, 0);
        assert_eq!(cyclic.len(), 3);
        assert_eq!(cyclic[2].p2, cyclic[0].p1, "cyclic closes on first point");
        assert_eq!(cyclic[0].flags & (GP_SEGMENT_START | GP_SEGMENT_END), 0);

        let single = gp_stroke_segments(&pts[..1], false, GP_STROKE_DOTS);
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].p1, single[0].p2);

        assert!(gp_stroke_segments(&[], false, 0).is_empty());
        assert!(open.iter().all(|s| s.validate().is_ok()));
        assert_eq!(std::mem::size_of::<GpStrokeSegmentData>(), 144);
    }

    #[test]
    fn gp_dot_segments_per_point_flags_and_adjacency() {
        let pts = vec![pt(0.0, 0.0, 0.1), pt(1.0, 0.0, 0.1), pt(2.0, 0.0, 0.1)];
        let dots = gp_dot_segments(&pts, false, GP_STROKE_ALIGNMENT_FIXED, false);
        assert_eq!(dots.len(), 3);
        assert_eq!(dots[1].p1[0], 1.0);
        assert_eq!(dots[1].p2[0], 2.0);
        assert_eq!(dots[1].p0[0], 0.0);
        assert_ne!(dots[0].flags & GP_STROKE_DOTS, 0);
        assert_eq!(dots[0].flags & GP_STROKE_ALIGNMENT, GP_STROKE_ALIGNMENT_FIXED);
        assert_ne!(dots[0].flags & GP_SEGMENT_START, 0);
        assert_ne!(dots[2].flags & GP_SEGMENT_END, 0);

        let squares = gp_dot_segments(&pts, false, GP_STROKE_ALIGNMENT_STROKE, true);
        assert_eq!(squares[0].flags & GP_STROKE_DOTS, 0, "square mode clears DOTS");
        assert_eq!(squares[0].flags & GP_STROKE_ALIGNMENT, GP_STROKE_ALIGNMENT_STROKE);

        let cyclic = gp_dot_segments(&pts, true, GP_STROKE_ALIGNMENT_FIXED, false);
        assert_eq!(cyclic[0].p0[0], 2.0, "cyclic previous wraps to last point");
        assert_eq!(cyclic[0].flags & (GP_SEGMENT_START | GP_SEGMENT_END), 0);

        let single = gp_dot_segments(&pts[..1], false, GP_STROKE_ALIGNMENT_FIXED, false);
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].p0, single[0].p1);
        assert!(gp_dot_segments(&[], false, 0, false).is_empty());
    }

    #[test]
    fn gp_light_builders_and_pool_padding() {
        use crate::schema::{GpuExtraLight, GpuLightKind, NprV3Settings};
        let mut settings = NprV3Settings::default();
        settings.ibl_sky_tint = [0.2, 0.3, 0.4];
        settings.ibl_intensity = 0.5;
        settings.extra_lights = vec![
            GpuExtraLight {
                kind: GpuLightKind::Point,
                position: [0.0, 0.0, 2.0],
                color: [1.0, 0.5, 0.25],
                intensity: 4.0,
                ..Default::default()
            },
            GpuExtraLight {
                kind: GpuLightKind::AreaRect,
                position: [0.0, 1.0, 2.0],
                direction: [0.0, 0.0, -1.0],
                color: [1.0; 3],
                intensity: 2.0,
                ..Default::default()
            },
        ];
        let lights = gp_lights_from_settings(glam::Vec3::new(0.0, 3.0, 4.0), Some(&settings));
        // ambient, sun, point, area->spot
        assert_eq!(lights.len(), 4);
        assert_eq!(lights[0].color_type[3], GP_LIGHT_AMBIENT as f32);
        assert!((lights[0].color_type[0] - 0.1).abs() < 1e-6);
        assert_eq!(lights[1].color_type[3], GP_LIGHT_SUN as f32);
        // Sun forward normalized (0, 3, 4) -> len 5.
        assert!((lights[1].forward_blend[1] - 0.6).abs() < 1e-6);
        assert!((lights[1].forward_blend[2] - 0.8).abs() < 1e-6);
        assert_eq!(lights[2].color_type[3], GP_LIGHT_POINT as f32);
        assert_eq!(lights[2].position_spot[2], 2.0);
        assert_eq!(lights[3].color_type[3], GP_LIGHT_SPOT as f32);
        assert_eq!(lights[3].position_spot[3], 0.0, "area spot_size = cos(pi/2)");
        assert_eq!(lights[3].forward_blend[3], 1.0, "area spot_blend = 1");
        // Spot forward stored toward the light (+z here).
        assert!((lights[3].forward_blend[2] - 1.0).abs() < 1e-6);

        let padded = gp_light_array(&lights[..2]);
        assert_eq!(padded[0].color_type[3], GP_LIGHT_AMBIENT as f32);
        assert_eq!(padded[2].color_type[0], -1.0, "sentinel terminates the pool");
        assert_eq!(std::mem::size_of::<GpLight>(), 80);
    }

    #[test]
    fn gp_perceptual_roundtrip_and_known_values() {
        for c in [[0.0, 0.0, 0.0, 1.0], [1.0, 0.5, 0.25, 0.75], [3.0, 0.1, 2.0, 0.0]] {
            let back = gp_perceptual_to_scene(gp_scene_to_perceptual(c));
            for i in 0..4 {
                assert!((back[i] - c[i]).abs() < 1e-5, "roundtrip {c:?} -> {back:?}");
            }
        }
        // log2(0.5 + 0.5) = 0 and exp2(0) - 0.5 = 0.5.
        assert!((gp_scene_to_perceptual([0.5, 0.0, 0.0, 1.0])[0]).abs() < 1e-6);
        assert!((gp_perceptual_to_scene([0.0, 0.0, 0.0, 1.0])[0] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn gp_stroke_wgsl_validates_with_naga() {
        let module = naga::front::wgsl::parse_str(GP_STROKE_WGSL)
            .expect("gp_stroke WGSL must parse cleanly");
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        );
        validator
            .validate(&module)
            .expect("gp_stroke WGSL must pass Naga validation");
        let composite = naga::front::wgsl::parse_str(GP_COMPOSITE_WGSL)
            .expect("gp composite WGSL must parse cleanly");
        validator
            .validate(&composite)
            .expect("gp composite WGSL must pass Naga validation");
        let fill = naga::front::wgsl::parse_str(GP_FILL_WGSL)
            .expect("gp fill WGSL must parse cleanly");
        validator
            .validate(&fill)
            .expect("gp fill WGSL must pass Naga validation");
    }
}
