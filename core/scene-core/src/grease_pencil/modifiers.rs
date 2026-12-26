
use super::{
    default_gp_one, default_gp_true, dot3, gp_armature_stroke_multibone, gp_build_stroke,
    gp_envelope_deform_blender, gp_envelope_stroke_v2, gp_hook_stroke, gp_hook_stroke_blender,
    gp_lattice_stroke, gp_length_trim, gp_lerp_gp_point, gp_offset_stroke, gp_opacity,
    gp_smooth_stroke_v2, gp_texture_checker, gp_thickness, gp_weight_angle_channel,
    gp_weight_proximity_channel, lerp_gp_opt3, stroke_centroid, sub3, GpLineArtParams, GpPoint,
    GpShrinkwrapModeDb, GpSimplifyModeDb, GpStroke,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn default_outline_view_dir() -> [f32; 3] {
    [0.0, -1.0, 0.0]
}

fn default_gp_scale_one() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpInfluence {
    #[serde(default = "default_gp_true")]
    pub enabled: bool,
    #[serde(default = "default_gp_one")]
    pub influence: f32,
    #[serde(default)]
    pub layer_name: Option<String>,
    #[serde(default)]
    pub layer_invert: bool,
    #[serde(default)]
    pub material_index: Option<usize>,
    #[serde(default)]
    pub material_invert: bool,
    #[serde(default)]
    pub vertex_group: Option<String>,
    #[serde(default)]
    pub vertex_group_invert: bool,
    #[serde(default)]
    pub layer_pass: Option<i32>,
    #[serde(default)]
    pub invert_layer_pass: bool,
    #[serde(default)]
    pub invert_layer: bool,
    #[serde(default)]
    pub invert_material: bool,
    #[serde(default)]
    pub invert_vertex_group: bool,
    #[serde(default)]
    pub custom_falloff_curve: Vec<[f32; 2]>,
}

impl Default for GpInfluence {
    fn default() -> Self {
        Self {
            enabled: true,
            influence: 1.0,
            layer_name: None,
            layer_invert: false,
            material_index: None,
            material_invert: false,
            vertex_group: None,
            vertex_group_invert: false,
            layer_pass: None,
            invert_layer_pass: false,
            invert_layer: false,
            invert_material: false,
            invert_vertex_group: false,
            custom_falloff_curve: Vec::new(),
        }
    }
}

impl GpInfluence {
    pub fn passes(
        &self,
        stroke: &GpStroke,
        layer_name: &str,
        bone_names: &[String],
    ) -> bool {
        self.passes_with_pass(stroke, layer_name, 0, bone_names)
    }

    pub fn passes_with_pass(
        &self,
        stroke: &GpStroke,
        layer_name: &str,
        layer_pass: i32,
        bone_names: &[String],
    ) -> bool {
        if !self.enabled || self.influence <= 0.0 {
            return false;
        }
        let inv_layer = self.layer_invert || self.invert_layer;
        if let Some(want) = &self.layer_name {
            if (layer_name == want.as_str()) == inv_layer {
                return false;
            }
        }
        if let Some(want_pass) = self.layer_pass {
            if (layer_pass == want_pass) == self.invert_layer_pass {
                return false;
            }
        }
        let inv_mat = self.material_invert || self.invert_material;
        if let Some(want) = self.material_index {
            if (stroke.material_index == want) == inv_mat {
                return false;
            }
        }
        let inv_vg = self.vertex_group_invert || self.invert_vertex_group;
        if let Some(group) = &self.vertex_group {
            let mut found = false;
            for p in &stroke.points {
                for slot in 0..4 {
                    if p.bone_weights[slot] > 0.0 {
                        if let Some(n) = bone_names.get(p.bone_indices[slot] as usize) {
                            if n == group {
                                found = true;
                            }
                        }
                    }
                }
            }
            if found == inv_vg {
                return false;
            }
        }
        true
    }

    pub fn eval_curve(&self, u: f32) -> f32 {
        if self.custom_falloff_curve.is_empty() {
            return 1.0;
        }
        if self.custom_falloff_curve.len() == 1 {
            return self.custom_falloff_curve[0][1].clamp(0.0, 1.0);
        }
        let mut knots = self.custom_falloff_curve.clone();
        knots.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let u = u.clamp(0.0, 1.0);
        if u <= knots[0][0] {
            return knots[0][1].clamp(0.0, 1.0);
        }
        let last = knots.len() - 1;
        if u >= knots[last][0] {
            return knots[last][1].clamp(0.0, 1.0);
        }
        for w in knots.windows(2) {
            if u >= w[0][0] && u <= w[1][0] {
                let span = w[1][0] - w[0][0];
                let f = if span > 1e-12 {
                    (u - w[0][0]) / span
                } else {
                    0.0
                };
                return (w[0][1] + (w[1][1] - w[0][1]) * f).clamp(0.0, 1.0);
            }
        }
        knots[last][1].clamp(0.0, 1.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpBuildMode {
    #[default]
    Sequential,
    Concurrent,
    Additive,
    Fade,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpTimeModeDb {
    #[default]
    Regular,
    Fixed,
    Scale,
    CustomMap,
    Chain,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum GpModifier {
    Simplify {
        tolerance: f32,
        #[serde(default)]
        mode: GpSimplifyModeDb,
    },
    Thickness {
        factor: f32,
        #[serde(default)]
        use_weight_factor: bool,
    },
    Dash {
        on: f32,
        off: f32,
        #[serde(default)]
        cyclic: bool,
        #[serde(default)]
        segments: Vec<(f32, f32)>,
        #[serde(default)]
        point_mode: bool,
    },
    Subdivide {
        spacing: f32,
        #[serde(default)]
        levels: u8,
        #[serde(default)]
        catmull: bool,
    },
    Smooth {
        iterations: u32,
        #[serde(default = "default_gp_true")]
        position: bool,
        #[serde(default = "default_gp_true")]
        radius_channel: bool,
        #[serde(default = "default_gp_true")]
        color_channel: bool,
        #[serde(default)]
        keep_shape: bool,
        #[serde(default)]
        smooth_ends: bool,
        #[serde(default = "default_gp_one")]
        factor: f32,
        #[serde(default)]
        smooth_opacity: bool,
    },
    Envelope {
        amplitude: f32,
        #[serde(default = "default_gp_true")]
        deform: bool,
        #[serde(default)]
        fills: bool,
        #[serde(default)]
        segments: bool,
        #[serde(default)]
        spread: i32,
    },
    Noise {
        scale: f32,
        strength: f32,
        seed: f32,
        #[serde(default)]
        radius_strength: f32,
        #[serde(default)]
        opacity_strength: f32,
        #[serde(default)]
        step: i32,
        #[serde(default)]
        uv_rotation_strength: f32,
        #[serde(default)]
        blender_mode: bool,
        #[serde(default)]
        seed_salt: u32,
    },
    LengthTrim {
        max_length: f32,
        #[serde(default)]
        start_factor: f32,
        #[serde(default)]
        end_factor: f32,
    },
    Build {
        #[serde(default)]
        mode: GpBuildMode,
        start_frame: i32,
        end_frame: i32,
        #[serde(default)]
        fade: bool,
        #[serde(default)]
        discrete_points: bool,
    },
    Outline {
        thickness: f32,
        #[serde(default)]
        keep_shape: bool,
        #[serde(default = "default_outline_view_dir")]
        view_dir: [f32; 3],
        #[serde(default)]
        subdiv: u8,
        #[serde(default)]
        unified_outline: bool,
    },
    TimeOffset {
        frames: i32,
        #[serde(default)]
        mode: GpTimeModeDb,
        #[serde(default = "default_gp_one")]
        scale: f32,
        #[serde(default)]
        map: Vec<i32>,
        #[serde(default)]
        chain_segments: Vec<[i32; 3]>,
    },
    Shrinkwrap {
        target_entity: String,
        #[serde(default)]
        mode: GpShrinkwrapModeDb,
        #[serde(default)]
        offset: f32,
    },
    WeightAngle {
        power: f32,
        group: String,
        #[serde(default)]
        invert: bool,
        #[serde(default)]
        multiply: bool,
        #[serde(default)]
        min_angle_deg: Option<f32>,
    },
    WeightProximity {
        center: [f32; 3],
        radius: f32,
        group: String,
        #[serde(default)]
        invert: bool,
        #[serde(default)]
        multiply: bool,
        #[serde(default)]
        distance_start: Option<f32>,
    },
    Array {
        count: usize,
        step: [f32; 3],
        #[serde(default)]
        relative_offset: [f32; 3],
        #[serde(default)]
        rotation_deg: [f32; 3],
        #[serde(default = "default_gp_scale_one")]
        scale: [f32; 3],
        #[serde(default)]
        offset_material: Option<usize>,
    },
    Mirror {
        axis: char,
        #[serde(default)]
        keep_original: bool,
        #[serde(default)]
        axes: [bool; 3],
    },
    Multiply {
        factor: f32,
        #[serde(default)]
        duplicates: usize,
        #[serde(default)]
        distance: f32,
        #[serde(default)]
        offset: f32,
        #[serde(default)]
        fading: f32,
        #[serde(default)]
        plane_normal: Option<[f32; 3]>,
        #[serde(default)]
        fade_opacity_radius_only: bool,
    },
    Offset {
        distance: f32,
        #[serde(default)]
        location: Option<[f32; 3]>,
    },
    Opacity {
        factor: f32,
        #[serde(default)]
        additive_factor: bool,
    },
    Hook {
        center: [f32; 3],
        falloff_radius: f32,
        translation: [f32; 3],
        #[serde(default = "default_gp_one")]
        force: f32,
        #[serde(default)]
        smooth_falloff: bool,
    },
    Lattice {
        bounds_min: [f64; 3],
        bounds_max: [f64; 3],
        dims: [usize; 3],
        control_points: Vec<[f64; 3]>,
        #[serde(default)]
        bspline: bool,
    },
    Tint {
        tint: [f32; 4],
        #[serde(default)]
        stops: Vec<(f32, [f32; 4])>,
        #[serde(default)]
        apply_to_fill: bool,
        #[serde(default)]
        preserve_alpha: bool,
    },
    Color {
        color: [f32; 4],
        #[serde(default = "default_gp_one")]
        factor: f32,
        #[serde(default = "default_gp_one")]
        hue_shift: f32,
    },
    Texture {
        scale: f32,
        #[serde(default)]
        invert: bool,
        #[serde(default)]
        uv_offset: Option<f32>,
    },
    Armature {
        #[serde(default)]
        invert_vertex_group: bool,
        #[serde(default)]
        use_bone_envelopes: bool,
        #[serde(default)]
        preserve_volume: bool,
    },
    LineArt {
        #[serde(default)]
        params: GpLineArtParams,
    },
    GeometryNodes {
        graph_name: String,
        #[serde(default)]
        inline_graph: Option<geometry::nodes::GeometryNodeGraph>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpModifierEntry {
    pub modifier: GpModifier,
    #[serde(default)]
    pub influence: GpInfluence,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpModifierStack {
    #[serde(default)]
    pub modifiers: Vec<GpModifierEntry>,
}

fn gp_point_distance(a: &GpPoint, b: &GpPoint) -> f32 {
    glam::Vec3::from_array(a.co).distance(glam::Vec3::from_array(b.co))
}

pub fn gp_resample_points_arc_length(stroke: &GpStroke, count: usize) -> Vec<GpPoint> {
    let n = stroke.points.len();
    if n == 0 || count == 0 {
        return Vec::new();
    }
    if n == count {
        return stroke.points.clone();
    }
    if n == 1 {
        return vec![stroke.points[0]; count];
    }
    let mut cum = Vec::with_capacity(n);
    cum.push(0.0f32);
    for w in stroke.points.windows(2) {
        let prev = cum.last().copied().unwrap_or(0.0);
        cum.push(prev + gp_point_distance(&w[0], &w[1]));
    }
    let total = cum.last().copied().unwrap_or(0.0);
    let mut out = Vec::with_capacity(count);
    if total <= 1e-12 {
        for i in 0..count {
            let u = if count > 1 {
                i as f32 / (count - 1) as f32
            } else {
                0.0
            };
            let fidx = u * (n - 1) as f32;
            let idx = (fidx.floor() as usize).min(n - 2);
            let frac = (fidx - idx as f32).clamp(0.0, 1.0);
            out.push(gp_lerp_gp_point(
                &stroke.points[idx],
                &stroke.points[idx + 1],
                frac,
            ));
        }
        return out;
    }
    for i in 0..count {
        let u = if count > 1 {
            i as f32 / (count - 1) as f32
        } else {
            0.0
        };
        let target = u * total;
        let seg = cum
            .windows(2)
            .position(|w| target <= w[1] + 1e-6)
            .unwrap_or(n - 2);
        let seg_len = cum[seg + 1] - cum[seg];
        let frac = if seg_len > 1e-12 {
            ((target - cum[seg]) / seg_len).clamp(0.0, 1.0)
        } else {
            0.0
        };
        out.push(gp_lerp_gp_point(
            &stroke.points[seg],
            &stroke.points[seg + 1],
            frac,
        ));
    }
    out
}

fn normalized_arc_us(points: &[GpPoint]) -> Vec<f32> {
    let n = points.len();
    if n == 0 {
        return Vec::new();
    }
    let mut us = Vec::with_capacity(n);
    us.push(0.0f32);
    let mut total = 0.0f32;
    for w in points.windows(2) {
        total += gp_point_distance(&w[0], &w[1]);
        us.push(total);
    }
    if total > 1e-12 {
        for u in &mut us {
            *u /= total;
        }
    } else if n > 1 {
        for (i, u) in us.iter_mut().enumerate() {
            *u = i as f32 / (n - 1) as f32;
        }
    }
    us
}

pub(crate) fn gp_blend_stroke_pair(orig: &GpStroke, modified: &GpStroke, t: f32) -> GpStroke {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 1.0 };
    if t <= 0.0 {
        return orig.clone();
    }
    if t >= 1.0 {
        return modified.clone();
    }
    if orig.points.is_empty() || modified.points.is_empty() {
        return if orig.points.len() == modified.points.len() || t >= 0.5 {
            modified.clone()
        } else {
            orig.clone()
        };
    }

    let mut out = modified.clone();
    if orig.points.len() == modified.points.len() {
        out.points = orig
            .points
            .iter()
            .zip(modified.points.iter())
            .map(|(a, b)| gp_lerp_gp_point(a, b, t))
            .collect();
    } else {
        let target_len = orig.points.len().max(modified.points.len()).max(2);
        let orig_pts = gp_resample_points_arc_length(orig, target_len);
        let mod_pts = gp_resample_points_arc_length(modified, target_len);
        out.points = orig_pts
            .iter()
            .zip(mod_pts.iter())
            .map(|(a, b)| gp_lerp_gp_point(a, b, t))
            .collect();
    }
    out.fill_opacity = orig.fill_opacity + (modified.fill_opacity - orig.fill_opacity) * t;
    for c in 0..4 {
        out.fill_color[c] =
            orig.fill_color[c] + (modified.fill_color[c] - orig.fill_color[c]) * t;
    }
    out
}

pub fn gp_blend_stroke_with_influence(
    orig: &GpStroke,
    modified: &GpStroke,
    influence: &GpInfluence,
) -> GpStroke {
    if influence.custom_falloff_curve.is_empty() {
        return gp_blend_stroke_pair(orig, modified, influence.influence);
    }
    let base = if influence.influence.is_finite() {
        influence.influence.clamp(0.0, 1.0)
    } else {
        1.0
    };
    if base <= 0.0 {
        return orig.clone();
    }
    if orig.points.is_empty() || modified.points.is_empty() {
        return gp_blend_stroke_pair(orig, modified, base);
    }
    let (orig_pts, mod_pts) = if orig.points.len() == modified.points.len() {
        (orig.points.clone(), modified.points.clone())
    } else {
        let target_len = orig.points.len().max(modified.points.len()).max(2);
        (
            gp_resample_points_arc_length(orig, target_len),
            gp_resample_points_arc_length(modified, target_len),
        )
    };
    let us = normalized_arc_us(&mod_pts);
    let mut out = modified.clone();
    out.points = orig_pts
        .iter()
        .zip(mod_pts.iter())
        .zip(us.iter())
        .map(|((a, b), &u)| {
            let local_t = (base * influence.eval_curve(u)).clamp(0.0, 1.0);
            gp_lerp_gp_point(a, b, local_t)
        })
        .collect();
    let avg_t = if us.is_empty() {
        base
    } else {
        let sum: f32 = us
            .iter()
            .map(|&u| (base * influence.eval_curve(u)).clamp(0.0, 1.0))
            .sum();
        sum / us.len() as f32
    };
    out.fill_opacity = orig.fill_opacity + (modified.fill_opacity - orig.fill_opacity) * avg_t;
    out
}

pub fn gp_blend_stroke_pair_public(
    orig: &GpStroke,
    modified: &GpStroke,
    t: f32,
) -> GpStroke {
    gp_blend_stroke_pair(orig, modified, t)
}

fn stroke_length_f32(stroke: &GpStroke) -> f32 {
    let mut total = 0.0f32;
    for w in stroke.points.windows(2) {
        total += glam::Vec3::from_array(w[0].co).distance(glam::Vec3::from_array(w[1].co));
    }
    if stroke.cyclic && stroke.points.len() > 2 {
        total += glam::Vec3::from_array(stroke.points[0].co).distance(glam::Vec3::from_array(
            stroke.points[stroke.points.len() - 1].co,
        ));
    }
    total
}

fn gp_arc_range_stroke(stroke: &GpStroke, from: f32, to: f32) -> GpStroke {
    let mut out = stroke.clone();
    let mut points: Vec<GpPoint> = Vec::new();
    let mut traveled = 0.0f32;
    let push_pt = |p: GpPoint, points: &mut Vec<GpPoint>| {
        let dup = points.last().is_some_and(|last| {
            glam::Vec3::from_array(last.co).distance(glam::Vec3::from_array(p.co)) < 1e-9
        });
        if !dup {
            points.push(p);
        }
    };
    for w in stroke.points.windows(2) {
        let seg = glam::Vec3::from_array(w[0].co).distance(glam::Vec3::from_array(w[1].co));
        let seg_start = traveled;
        let seg_end = traveled + seg;
        if seg_end < from || seg_start > to {
            traveled = seg_end;
            continue;
        }
        let t0 = if seg > 0.0 {
            ((from - seg_start) / seg).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let t1 = if seg > 0.0 {
            ((to - seg_start) / seg).clamp(0.0, 1.0)
        } else {
            0.0
        };
        if t0 > 0.0 {
            push_pt(gp_lerp_gp_point(&w[0], &w[1], t0), &mut points);
        }
        if t0 == 0.0 {
            push_pt(w[0], &mut points);
        }
        if t1 < 1.0 {
            push_pt(gp_lerp_gp_point(&w[0], &w[1], t1), &mut points);
            break;
        }
        traveled = seg_end;
    }
    if points.is_empty() {
        points = stroke.points.clone();
    }
    out.points = points;
    out.cyclic = false;
    out
}

pub fn gp_simplify_stroke_mode(
    stroke: &GpStroke,
    mode: GpSimplifyModeDb,
    tolerance: f32,
) -> GpStroke {
    use geometry::core::math::Vec3 as GVec3;
    let pts: Vec<GVec3> = stroke
        .points
        .iter()
        .map(|p| GVec3::new(p.co[0] as f64, p.co[1] as f64, p.co[2] as f64))
        .collect();
    if let GpSimplifyModeDb::Sample { spacing } = mode {
        if stroke.points.len() >= 2 && spacing > 0.0 {
            let total = stroke_length_f32(stroke);
            if total > spacing * 0.5 {
                let n_segs = (total / spacing).floor().max(1.0) as usize;
                let mut out = stroke.clone();
                out.points = gp_resample_points_arc_length(stroke, n_segs + 1);
                return out;
            }
        }
        return stroke.clone();
    }
    if let GpSimplifyModeDb::Merge { distance } = mode {
        let n = stroke.points.len();
        if n <= 2 || !(distance > 0.0) {
            return stroke.clone();
        }
        let mut out_pts = Vec::with_capacity(n);
        out_pts.push(stroke.points[0]);
        let mut i = 1usize;
        let last = n - 1;
        while i < last {
            let anchor = glam::Vec3::from_array(stroke.points[i].co);
            let mut sum_co = anchor;
            let mut count = 1usize;
            while i + count < last
                && glam::Vec3::from_array(stroke.points[i + count].co).distance(anchor) <= distance
            {
                sum_co += glam::Vec3::from_array(stroke.points[i + count].co);
                count += 1;
            }
            let mut merged = stroke.points[i];
            if count > 1 {
                let inv = 1.0 / count as f32;
                merged.co = (sum_co * inv).to_array();
            }
            out_pts.push(merged);
            i += count;
        }
        out_pts.push(stroke.points[last]);
        let mut out = stroke.clone();
        out.points = out_pts;
        return out;
    }
    let gmode = match mode {
        GpSimplifyModeDb::Adaptive => {
            geometry::grease_pencil::GpSimplifyMode::Adaptive(tolerance as f64)
        }
        GpSimplifyModeDb::Fixed { step_exp } => {
            geometry::grease_pencil::GpSimplifyMode::Fixed(step_exp)
        }
        GpSimplifyModeDb::Sample { .. } | GpSimplifyModeDb::Merge { .. } => unreachable!(),
    };
    let simplified = geometry::grease_pencil::simplify_stroke_mode(&pts, gmode);
    let mut out = stroke.clone();
    out.points = simplified
        .iter()
        .map(|q| {
            stroke
                .points
                .iter()
                .min_by(|a, b| {
                    let da = glam::Vec3::from_array(a.co)
                        .distance(glam::Vec3::new(q.x as f32, q.y as f32, q.z as f32));
                    let db = glam::Vec3::from_array(b.co)
                        .distance(glam::Vec3::new(q.x as f32, q.y as f32, q.z as f32));
                    da.total_cmp(&db)
                })
                .cloned()
                .unwrap_or_else(|| GpPoint::new(q.x as f32, q.y as f32, q.z as f32))
        })
        .collect();
    out
}

pub fn gp_subdivide_stroke(stroke: &GpStroke, spacing: f32) -> GpStroke {
    if stroke.points.len() < 2 || !(spacing > 0.0) {
        return stroke.clone();
    }
    let mut out: Vec<GpPoint> = vec![stroke.points[0]];
    let mut next_at = spacing;
    let mut traveled = 0.0f32;
    for w in stroke.points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let seg = gp_point_distance(&a, &b);
        if seg <= 1e-12 {
            continue;
        }
        while next_at < traveled + seg {
            let t = (next_at - traveled) / seg;
            out.push(gp_lerp_gp_point(&a, &b, t));
            next_at += spacing;
        }
        traveled += seg;
        out.push(b);
    }
    if out.len() < 2 {
        if let Some(&last) = stroke.points.last() {
            out.push(last);
        }
    }
    GpStroke {
        points: out,
        material_index: stroke.material_index,
        cyclic: stroke.cyclic,
        ..stroke.clone()
    }
}

pub fn gp_subdivide_stroke_v2(
    stroke: &GpStroke,
    spacing: f32,
    levels: u8,
    catmull: bool,
) -> GpStroke {
    if levels == 0 {
        return gp_subdivide_stroke(stroke, spacing);
    }
    if stroke.points.len() < 2 {
        return stroke.clone();
    }
    let levels = levels.clamp(1, 5);
    let mut pts = stroke.points.clone();
    for _ in 0..levels {
        let n = pts.len();
        let seg_count = if stroke.cyclic { n } else { n - 1 };
        let mut mids = Vec::with_capacity(seg_count);
        for i in 0..seg_count {
            mids.push(gp_lerp_gp_point(&pts[i], &pts[(i + 1) % n], 0.5));
        }
        let smoothed: Vec<GpPoint> = if catmull {
            (0..n)
                .map(|i| {
                    let mut p = pts[i];
                    if !stroke.cyclic && (i == 0 || i + 1 == n) {
                        return p;
                    }
                    let prev = pts[(i + n - 1) % n].co;
                    let cur = pts[i].co;
                    let next = pts[(i + 1) % n].co;
                    p.co = [
                        0.125 * prev[0] + 0.75 * cur[0] + 0.125 * next[0],
                        0.125 * prev[1] + 0.75 * cur[1] + 0.125 * next[1],
                        0.125 * prev[2] + 0.75 * cur[2] + 0.125 * next[2],
                    ];
                    p
                })
                .collect()
        } else {
            pts
        };
        let mut next_pts = Vec::with_capacity(if stroke.cyclic { 2 * n } else { 2 * n - 1 });
        if stroke.cyclic {
            for i in 0..n {
                next_pts.push(smoothed[i]);
                next_pts.push(mids[i]);
            }
        } else {
            for i in 0..(n - 1) {
                next_pts.push(smoothed[i]);
                next_pts.push(mids[i]);
            }
            next_pts.push(smoothed[n - 1]);
        }
        pts = next_pts;
    }
    GpStroke {
        points: pts,
        ..stroke.clone()
    }
}

fn gp_hash3(x: i64, y: i64, z: i64, seed: u64) -> f32 {
    let mut h = seed
        ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (z as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    (((h >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0) as f32
}

fn gp_value_noise3(p: glam::Vec3, seed: u64) -> f32 {
    let ix = p.x.floor() as i64;
    let iy = p.y.floor() as i64;
    let iz = p.z.floor() as i64;
    let fx = p.x - ix as f32;
    let fy = p.y - iy as f32;
    let fz = p.z - iz as f32;
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let sz = fz * fz * (3.0 - 2.0 * fz);

    let c000 = gp_hash3(ix, iy, iz, seed);
    let c100 = gp_hash3(ix + 1, iy, iz, seed);
    let c010 = gp_hash3(ix, iy + 1, iz, seed);
    let c110 = gp_hash3(ix + 1, iy + 1, iz, seed);
    let c001 = gp_hash3(ix, iy, iz + 1, seed);
    let c101 = gp_hash3(ix + 1, iy, iz + 1, seed);
    let c011 = gp_hash3(ix, iy + 1, iz + 1, seed);
    let c111 = gp_hash3(ix + 1, iy + 1, iz + 1, seed);

    let x00 = c000 + (c100 - c000) * sx;
    let x10 = c010 + (c110 - c010) * sx;
    let x01 = c001 + (c101 - c001) * sx;
    let x11 = c011 + (c111 - c011) * sx;

    let y0 = x00 + (x10 - x00) * sy;
    let y1 = x01 + (x11 - x01) * sy;
    y0 + (y1 - y0) * sz
}

fn stroke_plane_normal(stroke: &GpStroke) -> glam::Vec3 {
    let n = stroke.points.len();
    let mut normal = glam::Vec3::ZERO;
    for i in 0..n {
        let a = glam::Vec3::from_array(stroke.points[i].co);
        let b = glam::Vec3::from_array(stroke.points[(i + 1) % n].co);
        normal += a.cross(b);
    }
    if normal.length_squared() > 1e-12 {
        normal.normalize()
    } else {
        glam::Vec3::Z
    }
}

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
pub fn gp_noise_stroke_v3(
    stroke: &GpStroke,
    scale: f32,
    pos_strength: f32,
    radius_strength: f32,
    opacity_strength: f32,
    uv_rotation_strength: f32,
    seed: f32,
    frame: i32,
    step: i32,
) -> GpStroke {
    let mut out = stroke.clone();
    let n = stroke.points.len();
    if n == 0 {
        return out;
    }
    let normal = stroke_plane_normal(stroke);
    let qframe = frame.div_euclid(step.max(1));
    let seed_u = (seed.to_bits() as u64) ^ (qframe as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for i in 0..n {
        let p = glam::Vec3::from_array(stroke.points[i].co);
        let (prev, next) = if stroke.cyclic && n >= 3 {
            (
                glam::Vec3::from_array(stroke.points[(i + n - 1) % n].co),
                glam::Vec3::from_array(stroke.points[(i + 1) % n].co),
            )
        } else {
            (
                glam::Vec3::from_array(stroke.points[i.saturating_sub(1)].co),
                glam::Vec3::from_array(stroke.points[(i + 1).min(n - 1)].co),
            )
        };
        let mut tangent = next - prev;
        if tangent.length_squared() < 1e-12 {
            tangent = glam::Vec3::X;
        }
        tangent = tangent.normalize();
        let binormal = tangent.cross(normal);
        let sp = p * scale;
        let h_pos = gp_value_noise3(sp, seed_u);
        let h_rad = gp_value_noise3(sp, seed_u ^ 0x51_7C_C1_B7);
        let h_opa = gp_value_noise3(sp, seed_u ^ 0x27_D4_EB_2F);
        let h_uv = gp_value_noise3(sp, seed_u ^ 0xA5_A5_5A_5A);
        out.points[i].co = (p + binormal * (h_pos * pos_strength)).to_array();
        let rad_mul = (1.0 + h_rad * radius_strength).max(0.0);
        out.points[i].pressure = (out.points[i].pressure * rad_mul).max(0.0);
        if out.points[i].radius > 0.0 {
            out.points[i].radius = (out.points[i].radius * rad_mul).max(0.0);
        }
        out.points[i].color[3] =
            (out.points[i].color[3] * (1.0 + h_opa * opacity_strength)).clamp(0.0, 1.0);
        out.points[i].uv_rotation += h_uv * uv_rotation_strength;
    }
    out
}

pub fn gp_noise_stroke_aligned(
    stroke: &GpStroke,
    scale: f32,
    pos_strength: f32,
    radius_strength: f32,
    opacity_strength: f32,
    seed: f32,
) -> GpStroke {
    gp_noise_stroke_v3(
        stroke,
        scale,
        pos_strength,
        radius_strength,
        opacity_strength,
        0.0,
        seed,
        0,
        1,
    )
}

pub fn gp_outline_stroke_v2(
    stroke: &GpStroke,
    view_dir: [f32; 3],
    thickness: f32,
    keep_shape: bool,
    subdiv: u8,
) -> Vec<GpStroke> {
    let n = stroke.points.len();
    if n < 2 {
        return vec![stroke.clone()];
    }
    let view = glam::Vec3::from_array(view_dir);
    let view = if view.length_squared() > 1e-12 {
        view.normalize()
    } else {
        glam::Vec3::new(0.0, -1.0, 0.0)
    };
    let pt = |i: usize| glam::Vec3::from_array(stroke.points[i].co);
    let mut left: Vec<GpPoint> = Vec::with_capacity(n);
    let mut right: Vec<GpPoint> = Vec::with_capacity(n);
    let mut normals: Vec<glam::Vec3> = Vec::with_capacity(n);
    let mut halves: Vec<f32> = Vec::with_capacity(n);

    for i in 0..n {
        let (prev_i, next_i) = if stroke.cyclic {
            ((i + n - 1) % n, (i + 1) % n)
        } else {
            (i.saturating_sub(1), (i + 1).min(n - 1))
        };
        let mut tangent = pt(next_i) - pt(prev_i);
        if tangent.length_squared() < 1e-12 {
            tangent = glam::Vec3::X;
        }
        tangent = tangent.normalize();
        let mut normal = tangent.cross(view);
        if normal.length_squared() < 1e-12 {
            normal = tangent.cross(glam::Vec3::Z);
        }
        if normal.length_squared() < 1e-12 {
            normal = glam::Vec3::Y;
        }
        normal = normal.normalize();
        let mut half = thickness.max(0.0) * 0.5;
        if keep_shape && (stroke.cyclic || (i > 0 && i + 1 < n)) {
            let t_in = (pt(i) - pt(prev_i)).normalize_or_zero();
            let t_out = (pt(next_i) - pt(i)).normalize_or_zero();
            let d = t_in.dot(t_out).clamp(-1.0, 1.0);
            half *= ((d + 1.0) * 0.5).sqrt();
        }
        let mut lp = stroke.points[i];
        lp.co = (pt(i) + normal * half).to_array();
        left.push(lp);

        let mut rp = stroke.points[i];
        rp.co = (pt(i) - normal * half).to_array();
        right.push(rp);

        normals.push(normal);
        halves.push(half);
    }

    if stroke.cyclic && n >= 3 {
        let mut outer = GpStroke {
            points: left,
            cyclic: true,
            ..stroke.clone()
        };
        let mut inner = GpStroke {
            points: right,
            cyclic: true,
            ..stroke.clone()
        };
        if subdiv > 0 {
            let lv = subdiv.min(3);
            outer = gp_subdivide_stroke_v2(&outer, 0.0, lv, true);
            inner = gp_subdivide_stroke_v2(&inner, 0.0, lv, true);
        }
        return vec![outer, inner];
    }

    let mut points: Vec<GpPoint> = left;
    if subdiv > 0 {
        let end_pt = pt(n - 1);
        let end_dir = (pt(n - 1) - pt(n - 2)).normalize_or_zero();
        let end_n = normals[n - 1];
        let end_h = halves[n - 1];
        let cap_steps = subdiv as usize;
        for k in 1..=cap_steps {
            let ang = std::f32::consts::PI * (k as f32) / (cap_steps + 1) as f32;
            let offset = end_n * (ang.cos() * end_h) + end_dir * (ang.sin() * end_h);
            let mut gp = stroke.points[n - 1];
            gp.co = (end_pt + offset).to_array();
            points.push(gp);
        }
    }
    points.extend(right.into_iter().rev());
    if subdiv > 0 {
        let start_pt = pt(0);
        let start_dir = (pt(0) - pt(1)).normalize_or_zero();
        let start_n = normals[0];
        let start_h = halves[0];
        let cap_steps = subdiv as usize;
        for k in 1..=cap_steps {
            let ang = std::f32::consts::PI * (k as f32) / (cap_steps + 1) as f32;
            let offset = -start_n * (ang.cos() * start_h) + start_dir * (ang.sin() * start_h);
            let mut gp = stroke.points[0];
            gp.co = (start_pt + offset).to_array();
            points.push(gp);
        }
    }

    let mut out = stroke.clone();
    out.points = points;
    out.cyclic = true;
    if subdiv > 0 && n > 2 {
        out = gp_subdivide_stroke_v2(&out, 0.0, subdiv.min(2), true);
    }
    vec![out]
}

pub fn gp_outline_stroke_aligned(
    stroke: &GpStroke,
    view_dir: [f32; 3],
    thickness: f32,
    keep_shape: bool,
) -> GpStroke {
    gp_outline_stroke_v2(stroke, view_dir, thickness, keep_shape, 0)
        .into_iter()
        .next()
        .unwrap_or_else(|| stroke.clone())
}

pub fn gp_multiply_stroke(stroke: &GpStroke, factor: f32) -> GpStroke {
    let c = stroke_centroid(stroke);
    let mut out = stroke.clone();
    for p in &mut out.points {
        p.co = [
            c[0] + (p.co[0] - c[0]) * factor,
            c[1] + (p.co[1] - c[1]) * factor,
            c[2] + (p.co[2] - c[2]) * factor,
        ];
    }
    out
}

pub fn gp_multiply_stroke_v2(
    stroke: &GpStroke,
    factor: f32,
    duplicates: usize,
    distance: f32,
    offset: f32,
    fading: f32,
) -> Vec<GpStroke> {
    if duplicates == 0 {
        return vec![gp_multiply_stroke(stroke, factor)];
    }
    let n = stroke.points.len();
    if n == 0 {
        return vec![stroke.clone()];
    }
    let dups = duplicates.clamp(1, 128);
    let plane_n = stroke_plane_normal(stroke);
    let normals: Vec<glam::Vec3> = (0..n)
        .map(|i| {
            let (prev, next) = if stroke.cyclic && n >= 3 {
                (
                    glam::Vec3::from_array(stroke.points[(i + n - 1) % n].co),
                    glam::Vec3::from_array(stroke.points[(i + 1) % n].co),
                )
            } else {
                (
                    glam::Vec3::from_array(stroke.points[i.saturating_sub(1)].co),
                    glam::Vec3::from_array(stroke.points[(i + 1).min(n - 1)].co),
                )
            };
            let mut tan = next - prev;
            if tan.length_squared() < 1e-12 {
                tan = glam::Vec3::X;
            }
            let mut bn = tan.normalize().cross(plane_n);
            if bn.length_squared() < 1e-12 {
                bn = tan.normalize().cross(glam::Vec3::Z);
            }
            if bn.length_squared() < 1e-12 {
                bn = glam::Vec3::Y;
            }
            bn.normalize()
        })
        .collect();

    let half = (dups as f32 - 1.0) * 0.5;
    let fade_amt = fading.clamp(0.0, 1.0);
    let mut out = Vec::with_capacity(dups);
    for idx in 0..dups {
        let pos = if dups == 1 {
            offset
        } else {
            (idx as f32 - half) + offset * half
        };
        let shift = pos * distance;
        let rel = if half > 0.0 {
            ((idx as f32 - half).abs() / half).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let fade_mul = (1.0 - fade_amt * rel).clamp(0.0, 1.0);
        let mut copy = stroke.clone();
        copy.fill_opacity = (copy.fill_opacity * fade_mul).clamp(0.0, 1.0);
        for (p, &bn) in copy.points.iter_mut().zip(normals.iter()) {
            let moved = glam::Vec3::from_array(p.co) + bn * shift;
            p.co = moved.to_array();
            p.color[3] = (p.color[3] * fade_mul).clamp(0.0, 1.0);
            p.opacity = (p.opacity * fade_mul).clamp(0.0, 1.0);
            p.pressure = (p.pressure * fade_mul).max(0.0);
            if p.radius > 0.0 {
                p.radius = (p.radius * fade_mul).max(0.0);
            }
        }
        out.push(copy);
    }
    out
}

pub fn gp_mirror_stroke(stroke: &GpStroke, axis: char) -> GpStroke {
    let mut out = stroke.clone();
    let idx = match axis.to_ascii_lowercase() {
        'x' => 0,
        'y' => 1,
        _ => 2,
    };
    for p in &mut out.points {
        p.co[idx] = -p.co[idx];
        if let Some(h) = &mut p.handle_left {
            h[idx] = -h[idx];
        }
        if let Some(h) = &mut p.handle_right {
            h[idx] = -h[idx];
        }
    }
    out
}

pub fn gp_mirror_stroke_v2(
    stroke: &GpStroke,
    axis: char,
    keep_original: bool,
    axes: [bool; 3],
) -> Vec<GpStroke> {
    let active = if axes.iter().any(|&b| b) {
        axes
    } else {
        match axis.to_ascii_lowercase() {
            'x' => [true, false, false],
            'y' => [false, true, false],
            _ => [false, false, true],
        }
    };
    let rx: &[bool] = if active[0] { &[false, true] } else { &[false] };
    let ry: &[bool] = if active[1] { &[false, true] } else { &[false] };
    let rz: &[bool] = if active[2] { &[false, true] } else { &[false] };
    let mut result = Vec::new();
    for &mx in rx {
        for &my in ry {
            for &mz in rz {
                if !mx && !my && !mz && !keep_original {
                    continue;
                }
                let mut s = stroke.clone();
                for p in &mut s.points {
                    if mx {
                        p.co[0] = -p.co[0];
                        if let Some(h) = &mut p.handle_left {
                            h[0] = -h[0];
                        }
                        if let Some(h) = &mut p.handle_right {
                            h[0] = -h[0];
                        }
                    }
                    if my {
                        p.co[1] = -p.co[1];
                        if let Some(h) = &mut p.handle_left {
                            h[1] = -h[1];
                        }
                        if let Some(h) = &mut p.handle_right {
                            h[1] = -h[1];
                        }
                    }
                    if mz {
                        p.co[2] = -p.co[2];
                        if let Some(h) = &mut p.handle_left {
                            h[2] = -h[2];
                        }
                        if let Some(h) = &mut p.handle_right {
                            h[2] = -h[2];
                        }
                    }
                }
                result.push(s);
            }
        }
    }
    if result.is_empty() {
        vec![stroke.clone()]
    } else {
        result
    }
}

pub fn gp_array_stroke(stroke: &GpStroke, count: usize, step: [f32; 3]) -> Vec<GpStroke> {
    let count = count.clamp(1, 256);
    (0..count)
        .map(|i| {
            let mut copy = stroke.clone();
            let s = i as f32;
            for p in &mut copy.points {
                p.co = [
                    p.co[0] + step[0] * s,
                    p.co[1] + step[1] * s,
                    p.co[2] + step[2] * s,
                ];
            }
            copy
        })
        .collect()
}

pub fn gp_array_stroke_v2(
    stroke: &GpStroke,
    count: usize,
    step: [f32; 3],
    relative_offset: [f32; 3],
    rotation_deg: [f32; 3],
    scale: [f32; 3],
    offset_material: Option<usize>,
) -> Vec<GpStroke> {
    let count = count.clamp(1, 256);
    let mut bmin = glam::Vec3::splat(f32::INFINITY);
    let mut bmax = glam::Vec3::splat(f32::NEG_INFINITY);
    for p in &stroke.points {
        let v = glam::Vec3::from_array(p.co);
        bmin = bmin.min(v);
        bmax = bmax.max(v);
    }
    let bbox_size = if stroke.points.is_empty() {
        glam::Vec3::ZERO
    } else {
        bmax - bmin
    };
    let trans =
        glam::Vec3::from_array(step) + glam::Vec3::from_array(relative_offset) * bbox_size;
    let rot = glam::Quat::from_euler(
        glam::EulerRot::XYZ,
        rotation_deg[0].to_radians(),
        rotation_deg[1].to_radians(),
        rotation_deg[2].to_radians(),
    );
    let scl = glam::Vec3::from_array(scale);
    let step_mat = glam::Mat4::from_scale_rotation_translation(scl, rot, trans);

    let mut out = Vec::with_capacity(count);
    let mut cur_mat = glam::Mat4::IDENTITY;
    for i in 0..count {
        let mut copy = stroke.clone();
        if i > 0 {
            cur_mat = step_mat * cur_mat;
            for p in &mut copy.points {
                p.co = cur_mat
                    .transform_point3(glam::Vec3::from_array(p.co))
                    .to_array();
                if let Some(h) = &mut p.handle_left {
                    *h = cur_mat.transform_point3(glam::Vec3::from_array(*h)).to_array();
                }
                if let Some(h) = &mut p.handle_right {
                    *h = cur_mat.transform_point3(glam::Vec3::from_array(*h)).to_array();
                }
            }
            if let Some(mat_idx) = offset_material {
                copy.material_index = mat_idx;
            }
        }
        out.push(copy);
    }
    out
}

pub fn gp_dash_stroke(stroke: &GpStroke, dash_length: f32, gap_length: f32) -> Vec<GpStroke> {
    gp_dash_stroke_segments(stroke, &[(dash_length, gap_length)], false)
}

pub fn gp_dash_stroke_cyclic(
    stroke: &GpStroke,
    dash_length: f32,
    gap_length: f32,
) -> Vec<GpStroke> {
    gp_dash_stroke_segments(stroke, &[(dash_length, gap_length)], true)
}

pub fn gp_dash_point_segments(stroke: &GpStroke, segments: &[(f32, f32)]) -> Vec<GpStroke> {
    let n = stroke.points.len();
    if n < 2 || segments.is_empty() {
        return vec![stroke.clone()];
    }
    let valid: Vec<(usize, usize)> = segments
        .iter()
        .map(|&(d, g)| ((d.round() as isize).max(0) as usize, (g.round() as isize).max(0) as usize))
        .filter(|&(d, g)| d > 0 || g > 0)
        .collect();
    if valid.is_empty() {
        return vec![stroke.clone()];
    }
    let mut out = Vec::new();
    let mut cursor = 0usize;
    let mut seg_idx = 0usize;
    while cursor < n {
        let (dash, gap) = valid[seg_idx];
        let end = (cursor + dash).min(n);
        if end > cursor {
            let mut piece = stroke.clone();
            piece.cyclic = false;
            piece.points = stroke.points[cursor..end].to_vec();
            out.push(piece);
        }
        cursor += dash + gap;
        seg_idx = (seg_idx + 1) % valid.len();
    }
    if out.is_empty() {
        vec![stroke.clone()]
    } else {
        out
    }
}

pub fn gp_dash_stroke_segments(
    stroke: &GpStroke,
    segments: &[(f32, f32)],
    cyclic: bool,
) -> Vec<GpStroke> {
    let valid: Vec<(f32, f32)> = segments
        .iter()
        .copied()
        .filter(|&(on, off)| on > 0.0 && off >= 0.0)
        .collect();
    if stroke.points.len() < 2 || valid.is_empty() {
        return vec![stroke.clone()];
    }
    let is_cyclic = cyclic && stroke.cyclic && stroke.points.len() >= 3;
    let n = stroke.points.len();
    let edge_count = if is_cyclic { n } else { n - 1 };

    let mut dashes: Vec<GpStroke> = Vec::new();
    let mut current: Vec<GpPoint> = Vec::new();
    let mut seg_idx = 0usize;
    let mut in_dash = true;
    let mut phase_left = valid[0].0;
    current.push(stroke.points[0]);

    for wi in 0..edge_count {
        let a = &stroke.points[wi];
        let b = &stroke.points[(wi + 1) % n];
        let seg = gp_point_distance(a, b);
        if seg <= 1e-12 {
            continue;
        }
        let mut consumed = 0.0f32;
        while consumed < seg {
            let step = (seg - consumed).min(phase_left);
            let t = (consumed + step) / seg;
            let point = if step >= seg - consumed {
                *b
            } else {
                gp_lerp_gp_point(a, b, t)
            };
            if in_dash {
                current.push(point);
            }
            consumed += step;
            phase_left -= step;
            if phase_left <= 1e-9 {
                if in_dash && current.len() >= 2 {
                    dashes.push(GpStroke {
                        points: std::mem::take(&mut current),
                        material_index: stroke.material_index,
                        cyclic: false,
                        ..stroke.clone()
                    });
                } else {
                    current.clear();
                }
                if in_dash {
                    let gap = valid[seg_idx].1;
                    if gap <= 1e-9 {
                        seg_idx = (seg_idx + 1) % valid.len();
                        in_dash = true;
                        phase_left = valid[seg_idx].0;
                        current.push(point);
                    } else {
                        in_dash = false;
                        phase_left = gap;
                    }
                } else {
                    seg_idx = (seg_idx + 1) % valid.len();
                    in_dash = true;
                    phase_left = valid[seg_idx].0;
                    current.push(point);
                }
            }
        }
    }
    if in_dash && current.len() >= 2 {
        dashes.push(GpStroke {
            points: current,
            material_index: stroke.material_index,
            cyclic: false,
            ..stroke.clone()
        });
    }
    if is_cyclic && dashes.len() >= 2 && in_dash {
        if let Some(mut last) = dashes.pop() {
            let first = dashes.remove(0);
            last.points.pop();
            last.points.extend(first.points);
            last.cyclic = true;
            dashes.push(last);
        }
    }
    if dashes.is_empty() {
        vec![stroke.clone()]
    } else {
        dashes
    }
}

pub fn gp_tint(stroke: &GpStroke, tint: [f32; 4]) -> GpStroke {
    let mut out = stroke.clone();
    for p in &mut out.points {
        p.color = [
            p.color[0] * tint[0],
            p.color[1] * tint[1],
            p.color[2] * tint[2],
            p.color[3] * tint[3],
        ];
    }
    out
}

pub fn gp_tint_ramp(stroke: &GpStroke, ramp: &[(f32, [f32; 4])]) -> GpStroke {
    let (Some(&(first_p, first_c)), Some(&(last_p, last_c))) = (ramp.first(), ramp.last()) else {
        return stroke.clone();
    };
    if stroke.points.len() < 2 {
        return stroke.clone();
    }
    let mut total = 0.0f32;
    for w in stroke.points.windows(2) {
        let d = sub3(w[1].co, w[0].co);
        total += dot3(d, d).sqrt();
    }
    if !(total > 0.0) {
        return stroke.clone();
    }
    let sample = |t: f32| -> [f32; 4] {
        if t <= first_p {
            return first_c;
        }
        if t >= last_p {
            return last_c;
        }
        for w in ramp.windows(2) {
            let (p0, c0) = w[0];
            let (p1, c1) = w[1];
            if t >= p0 && t <= p1 {
                let f = if p1 > p0 { (t - p0) / (p1 - p0) } else { 0.0 };
                return [
                    c0[0] + (c1[0] - c0[0]) * f,
                    c0[1] + (c1[1] - c0[1]) * f,
                    c0[2] + (c1[2] - c0[2]) * f,
                    c0[3] + (c1[3] - c0[3]) * f,
                ];
            }
        }
        last_c
    };
    let mut out = stroke.clone();
    let mut acc = 0.0f32;
    for (i, p) in out.points.iter_mut().enumerate() {
        if i > 0 {
            let d = sub3(stroke.points[i].co, stroke.points[i - 1].co);
            acc += dot3(d, d).sqrt();
        }
        let tint = sample((acc / total).clamp(0.0, 1.0));
        p.color = [
            p.color[0] * tint[0],
            p.color[1] * tint[1],
            p.color[2] * tint[2],
            p.color[3] * tint[3],
        ];
    }
    out
}

pub fn gp_tint_v2(
    stroke: &GpStroke,
    tint: [f32; 4],
    stops: &[(f32, [f32; 4])],
    apply_to_fill: bool,
) -> GpStroke {
    let mut out = if stops.is_empty() {
        gp_tint(stroke, tint)
    } else {
        let mut sorted = stops.to_vec();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        if stroke.points.len() == 1 {
            gp_tint(stroke, sorted[0].1)
        } else {
            gp_tint_ramp(stroke, &sorted)
        }
    };
    if apply_to_fill {
        let fill_tint = if stops.is_empty() {
            tint
        } else {
            let mut sorted = stops.to_vec();
            sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut sum = [0.0f32; 4];
            for &(_, c) in &sorted {
                for ch in 0..4 {
                    sum[ch] += c[ch];
                }
            }
            let k = sorted.len() as f32;
            [sum[0] / k, sum[1] / k, sum[2] / k, sum[3] / k]
        };
        for c in 0..4 {
            out.fill_color[c] *= fill_tint[c];
        }
    }
    out
}

pub fn gp_color(stroke: &GpStroke, color: [f32; 4]) -> GpStroke {
    let mut out = stroke.clone();
    for p in &mut out.points {
        p.color = color;
    }
    out
}

fn rgb_to_hsv(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let v = max;
    let s = if max > 1e-6 { delta / max } else { 0.0 };
    let h = if delta <= 1e-6 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        ((g - b) / delta).rem_euclid(6.0) / 6.0
    } else if (max - g).abs() <= 1e-6 {
        ((b - r) / delta + 2.0) / 6.0
    } else {
        ((r - g) / delta + 4.0) / 6.0
    };
    [h, s, v]
}

fn hsv_to_rgb(hsv: [f32; 3]) -> [f32; 3] {
    let h = hsv[0].rem_euclid(1.0) * 6.0;
    let s = hsv[1].clamp(0.0, 1.0);
    let v = hsv[2].max(0.0);
    let i = h.floor() as i32;
    let f = h - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i.rem_euclid(6) {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

pub fn gp_color_v2(
    stroke: &GpStroke,
    color: [f32; 4],
    factor: f32,
    hue_shift: f32,
) -> GpStroke {
    let f = factor.clamp(0.0, 1.0);
    let shift = hue_shift.rem_euclid(1.0);
    let mut out = stroke.clone();
    for p in &mut out.points {
        let mut c = [
            p.color[0] + (color[0] - p.color[0]) * f,
            p.color[1] + (color[1] - p.color[1]) * f,
            p.color[2] + (color[2] - p.color[2]) * f,
            p.color[3] + (color[3] - p.color[3]) * f,
        ];
        if shift > 1e-6 && (1.0 - shift) > 1e-6 {
            let mut hsv = rgb_to_hsv([c[0], c[1], c[2]]);
            hsv[0] = (hsv[0] + shift).rem_euclid(1.0);
            let rgb = hsv_to_rgb(hsv);
            c[0] = rgb[0];
            c[1] = rgb[1];
            c[2] = rgb[2];
        }
        p.color = c;
    }
    out
}

pub fn gp_armature_stroke_multibone_opts(
    stroke: &GpStroke,
    bone_names: &[String],
    skin_mats: &BTreeMap<String, rigging::core::Transform>,
    bone_order: &[String],
    invert_vertex_group: bool,
    _use_bone_envelopes: bool,
    preserve_volume: bool,
) -> GpStroke {
    if skin_mats.is_empty() || bone_order.is_empty() {
        return stroke.clone();
    }
    let deformed = if !preserve_volume {
        gp_armature_stroke_multibone(stroke, bone_names, skin_mats, bone_order)
    } else {
        use rigging::core::{Quat, Transform, Vec3 as RVec3};
        let index_of: std::collections::HashMap<&str, usize> = bone_order
            .iter()
            .enumerate()
            .map(|(i, n)| (n.as_str(), i))
            .collect();
        let mats: Vec<Transform> = bone_order
            .iter()
            .map(|n| skin_mats.get(n).copied().unwrap_or_default())
            .collect();
        let dqs: Vec<(Quat, Quat)> = mats
            .iter()
            .map(|tf| {
                let qr = tf.rot.normalize();
                let tq = Quat::from_xyzw(tf.pos.x, tf.pos.y, tf.pos.z, 0.0);
                let qd = tq.mul(qr);
                let qd = Quat::from_xyzw(0.5 * qd.x, 0.5 * qd.y, 0.5 * qd.z, 0.5 * qd.w);
                (qr, qd)
            })
            .collect();
        let deform_dqs_pt = |c: [f32; 3], p: &GpPoint| -> [f32; 3] {
            let mut joints = [0usize; 4];
            let mut weights = [0.0f64; 4];
            let mut k = 0usize;
            for slot in 0..4 {
                let w = p.bone_weights[slot] as f64;
                if w <= 0.0 {
                    continue;
                }
                let Some(name) = bone_names.get(p.bone_indices[slot] as usize) else {
                    continue;
                };
                let Some(&bi) = index_of.get(name.as_str()) else {
                    continue;
                };
                joints[k] = bi;
                weights[k] = w;
                k += 1;
            }
            if k == 0 {
                return c;
            }
            let ref_q = dqs[joints[0]].0;
            let mut br = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
            let mut bd = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
            for slot in 0..k {
                let w = weights[slot];
                let (qr, qd) = dqs[joints[slot]];
                let s = if qr.dot(ref_q) < 0.0 { -w } else { w };
                br.x += s * qr.x;
                br.y += s * qr.y;
                br.z += s * qr.z;
                br.w += s * qr.w;
                bd.x += s * qd.x;
                bd.y += s * qd.y;
                bd.z += s * qd.z;
                bd.w += s * qd.w;
            }
            let norm = br.norm().max(1e-12);
            let qr = Quat::from_xyzw(br.x / norm, br.y / norm, br.z / norm, br.w / norm);
            let qd = Quat::from_xyzw(bd.x / norm, bd.y / norm, bd.z / norm, bd.w / norm);
            let tq = qd.mul(qr.conjugate());
            let t = RVec3::new(2.0 * tq.x, 2.0 * tq.y, 2.0 * tq.z);
            let rv = RVec3::new(c[0] as f64, c[1] as f64, c[2] as f64);
            let out_v = qr.rotate_vec3(rv) + t;
            [out_v.x as f32, out_v.y as f32, out_v.z as f32]
        };
        let mut out = stroke.clone();
        for (orig_p, dst_p) in stroke.points.iter().zip(out.points.iter_mut()) {
            dst_p.co = deform_dqs_pt(orig_p.co, orig_p);
            if let Some(h) = orig_p.handle_left {
                dst_p.handle_left = Some(deform_dqs_pt(h, orig_p));
            }
            if let Some(h) = orig_p.handle_right {
                dst_p.handle_right = Some(deform_dqs_pt(h, orig_p));
            }
        }
        out
    };

    if !invert_vertex_group {
        return deformed;
    }

    let mut out = stroke.clone();
    for (i, (orig_p, def_p)) in stroke.points.iter().zip(deformed.points.iter()).enumerate() {
        let vg = if orig_p.vertex_group_weight > 0.0 {
            orig_p.vertex_group_weight.clamp(0.0, 1.0)
        } else {
            orig_p.bone_weights.iter().sum::<f32>().clamp(0.0, 1.0)
        };
        let mask = 1.0 - vg;
        out.points[i].co = [
            orig_p.co[0] + (def_p.co[0] - orig_p.co[0]) * mask,
            orig_p.co[1] + (def_p.co[1] - orig_p.co[1]) * mask,
            orig_p.co[2] + (def_p.co[2] - orig_p.co[2]) * mask,
        ];
        out.points[i].handle_left = lerp_gp_opt3(orig_p.handle_left, def_p.handle_left, mask);
        out.points[i].handle_right = lerp_gp_opt3(orig_p.handle_right, def_p.handle_right, mask);
    }
    out
}

#[path = "modifiers_stack.rs"]
mod modifiers_stack;
pub use self::modifiers_stack::*;

#[cfg(test)]
#[path = "modifiers_tests.rs"]
mod tests;
