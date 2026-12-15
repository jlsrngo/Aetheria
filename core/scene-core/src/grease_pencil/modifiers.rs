//! Grease Pencil Modifier Stack (26/26 modifiers, M2 parity):
//! `GpInfluence` (layer/material/vertex-group/layer-pass filters + custom
//! normalized arc-length falloff curve), topology-aware stroke blending,
//! `GpModifier` enum + `GpModifierStack`, and upgraded Generate / Deform /
//! Color / Time modifier kernels.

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

/// Modifier influence filter (kernel D1, M2): enabled flag, blend
/// influence `0..1`, layer/material/vertex-group/layer-pass filters
/// (each with invert), and optional normalized `[0..1]` arc-length
/// falloff curve evaluated per stroke point.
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

    /// Evaluates `custom_falloff_curve` at normalized arc-length `u in [0, 1]`.
    /// Empty curves evaluate to `1.0`.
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

/// Build modifier mode (kernel K-GP13 alignment).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpBuildMode {
    #[default]
    Sequential,
    Concurrent,
    Additive,
    Fade,
}

/// Time modifier remap mode (kernel D4).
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

/// One GP modifier (26/26 Blender GP modifier parity).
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
    },
    LengthTrim {
        max_length: f32,
        #[serde(default)]
        start_factor: f32,
        #[serde(default)]
        end_factor: f32,
    },
    /// Build by frame range; mode selects the reveal curve.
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
    /// View-facing outline loop (kernel K-GP12).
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
    /// Frame remapping (kernel K-GP13 alignment): Regular shift,
    /// Fixed absolute frame, Scale multiply, CustomMap lookup,
    /// Chain cumulative `(start, end, offset)` segment table.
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
    /// Shrinkwrap to a scene entity's mesh (resolved in evaluation).
    Shrinkwrap {
        target_entity: String,
        #[serde(default)]
        mode: GpShrinkwrapModeDb,
        #[serde(default)]
        offset: f32,
    },
    /// Bend-angle weights into a bone channel (kernel D3).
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
    /// Proximity weights into a bone channel (kernel D3).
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
    /// Armature deformation (resolved when bone poses are provided via
    /// [`GpModifierStack::apply_with_poses`]; passthrough in pose-less stack).
    Armature {
        #[serde(default)]
        invert_vertex_group: bool,
        #[serde(default)]
        use_bone_envelopes: bool,
        #[serde(default)]
        preserve_volume: bool,
    },
    /// Scene-level LineArt extraction parameters (26/26 parity).
    LineArt {
        #[serde(default)]
        params: GpLineArtParams,
    },
    /// Arbitrary Geometry Nodes graph evaluated over the GP datablock (parity G34/37).
    GeometryNodes {
        graph_name: String,
        #[serde(default)]
        inline_graph: Option<geometry::nodes::GeometryNodeGraph>,
    },
}

/// A modifier with its influence filter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpModifierEntry {
    pub modifier: GpModifier,
    #[serde(default)]
    pub influence: GpInfluence,
}

/// Ordered GP modifier stack on a datablock (kernel D1).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpModifierStack {
    #[serde(default)]
    pub modifiers: Vec<GpModifierEntry>,
}

fn gp_point_distance(a: &GpPoint, b: &GpPoint) -> f32 {
    glam::Vec3::from_array(a.co).distance(glam::Vec3::from_array(b.co))
}

/// Resamples a stroke's points to `count` evenly spaced arc-length samples.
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
        cum.push(cum.last().unwrap() + gp_point_distance(&w[0], &w[1]));
    }
    let total = *cum.last().unwrap();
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

/// Blends `orig` and `modified` by `t in [0, 1]`. When point counts differ and
/// `0 < t < 1`, both strokes are resampled to `max(len_a, len_b)` arc-length
/// points before interpolating positions, pressure, radius, color, and
/// `fill_opacity`.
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

/// Blends `orig` and `modified` using [`GpInfluence`] scalar `influence` and
/// optional `custom_falloff_curve` over normalized arc-length `u in [0, 1]`.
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

/// Public alias of the stack blend helper (evaluation shrinkwrap).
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

/// Sub-stroke between arc lengths `[from, to]` (endpoints lerped).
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

/// Simplifies a datablock stroke in the selected mode; in `Sample(dist)`,
/// projects each sample onto the original polyline segments and linearly
/// interpolates all point attributes (`pressure`, `radius`, `color`,
/// `uv_rotation`, `u_scale`, `aspect_ratio`, `opacity`, `vertex_group_weight`).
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
        // Matches Blender `MOD_grease_pencil_simplify.cc` `curves_merge_by_distance`:
        // endpoints stay fixed; interior consecutive points within `distance` merge to centroid.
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

/// GP modifier: resamples a stroke to even arc-length spacing (legacy `spacing`
/// path when `levels == 0`), interpolating all point attributes.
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
        out.push(*stroke.points.last().unwrap());
    }
    GpStroke {
        points: out,
        material_index: stroke.material_index,
        cyclic: stroke.cyclic,
        ..stroke.clone()
    }
}

/// GP Subdivide v2: Blender `levels` (`1..=5`, `2^levels` Simple subdivision
/// with optional Catmull-Clark curve smoothing) and `stroke.cyclic` closing
/// segment support. When `levels == 0`, falls back to legacy `spacing`.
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

/// Smooth 3D value noise (cubic Hermite trilinear interpolation over lattice
/// cells of `p`).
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

/// GP Noise modifier aligned (kernel K-GP11, M2): smooth 3D trilinear value
/// noise over `(p * scale)`, frame-step quantization (`frame / step.max(1)`),
/// independent position, radius, opacity, and `uv_rotation` channels.
#[allow(clippy::too_many_arguments)]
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

/// GP Noise modifier aligned (kernel K-GP11): smooth 3D value noise at frame 0.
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

/// GP Outline v2 (kernel K-GP12, M2): handles `stroke.cyclic` closed outline
/// loops (emitting separate outer & inner cyclic loops without cross bridges)
/// and `subdiv > 0` rounded end-caps / Catmull corner smoothing.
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
        // Semicircular end cap around last point from +normal to -normal.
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
        // Semicircular start cap around first point from -normal to +normal.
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

/// GP Outline modifier aligned (kernel K-GP12): single-stroke legacy entry point.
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

/// GP modifier: uniform scale from the stroke centroid (legacy Multiply).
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

/// GP Multiply v2: when `duplicates > 0`, generates parallel normal-offset
/// copies with fading alpha & thickness; when `duplicates == 0`, preserves
/// legacy centroid scale factor.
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

/// GP modifier: mirrors a stroke across the origin plane of `axis` (Blender Mirror).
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

/// GP Mirror v2: mirrors across `axes` (or `axis` when `axes == [false; 3]`),
/// optionally keeping original + mirrored strokes across checked axes.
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

/// GP modifier: duplicates a stroke into an array along `step` (Blender Array).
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

/// GP Array v2: cumulative TRS (`step + relative_offset * bbox`, `rotation_deg`,
/// `scale`) and optional `offset_material` replacement on generated copies.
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

/// GP modifier: splits a stroke into dash sub-strokes by arc length (Blender Dash).
pub fn gp_dash_stroke(stroke: &GpStroke, dash_length: f32, gap_length: f32) -> Vec<GpStroke> {
    gp_dash_stroke_segments(stroke, &[(dash_length, gap_length)], false)
}

/// Dash over a cyclic stroke (kernel D3): pattern continues around
/// the loop; a dash in progress at the wrap merges first+last pieces
/// into one cyclic piece.
pub fn gp_dash_stroke_cyclic(
    stroke: &GpStroke,
    dash_length: f32,
    gap_length: f32,
) -> Vec<GpStroke> {
    gp_dash_stroke_segments(stroke, &[(dash_length, gap_length)], true)
}

/// GP Dash v2: supports multi-segment `(on, off)` dash pattern lists and
/// cyclic stroke wrap-around merging when `cyclic` is true.
/// Point-index Dash modifier matching Blender `MOD_grease_pencil_dash.cc`:
/// `(dash_count, gap_count)` slices integer point ranges sequentially.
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
        let mut last = dashes.pop().unwrap();
        let first = dashes.remove(0);
        last.points.pop();
        last.points.extend(first.points);
        last.cyclic = true;
        dashes.push(last);
    }
    if dashes.is_empty() {
        vec![stroke.clone()]
    } else {
        dashes
    }
}

/// GP modifier: multiplies stroke colors by a tint color (Blender Tint).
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

/// GP modifier: tints points by a color ramp over arc-length position
/// (Blender Tint modifier, color-based variant, parity G34).
pub fn gp_tint_ramp(stroke: &GpStroke, ramp: &[(f32, [f32; 4])]) -> GpStroke {
    if ramp.is_empty() || stroke.points.len() < 2 {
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
        if t <= ramp.first().unwrap().0 {
            return ramp.first().unwrap().1;
        }
        if t >= ramp.last().unwrap().0 {
            return ramp.last().unwrap().1;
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
        ramp.last().unwrap().1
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

/// GP Tint v2: uses `gp_tint_ramp` when `stops` is non-empty (sorting stops
/// by position), otherwise uniform `gp_tint`, plus optional `apply_to_fill`.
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

/// GP modifier: assigns one color to every stroke point.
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

/// GP Color v2: blends point colors toward `color` by `factor` and applies
/// periodic `hue_shift` (`0.0` or `1.0` = no shift) in HSV space.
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

/// Multi-bone GP armature deformation with M2 modifier flags
/// (`invert_vertex_group`, `use_bone_envelopes`, `preserve_volume` DQS).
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

impl GpModifierStack {
    /// Maps a frame through enabled `TimeOffset` entries in stack order
    /// (kernel D4 time modes + M2 cumulative `Chain` table).
    pub fn mapped_frame(&self, frame: i32) -> i32 {
        let mut f = frame;
        for e in &self.modifiers {
            if !e.influence.enabled || e.influence.influence <= 0.0 {
                continue;
            }
            if let GpModifier::TimeOffset {
                frames,
                mode,
                scale,
                map,
                chain_segments,
            } = &e.modifier
            {
                f = match mode {
                    GpTimeModeDb::Regular => f + *frames,
                    GpTimeModeDb::Chain => {
                        if chain_segments.is_empty() {
                            f + *frames
                        } else {
                            let mut cum_offset = 0i32;
                            for &[seg_start, seg_end, seg_offset] in chain_segments {
                                let (lo, hi) = if seg_start <= seg_end {
                                    (seg_start, seg_end)
                                } else {
                                    (seg_end, seg_start)
                                };
                                if f >= lo {
                                    cum_offset += seg_offset;
                                    if f <= hi {
                                        break;
                                    }
                                }
                            }
                            f + cum_offset + *frames
                        }
                    }
                    GpTimeModeDb::Fixed => *frames,
                    GpTimeModeDb::Scale => (f as f32 * *scale) as i32 + *frames,
                    GpTimeModeDb::CustomMap => {
                        if map.is_empty() {
                            f + *frames
                        } else {
                            let idx = f.clamp(0, map.len() as i32 - 1) as usize;
                            map[idx]
                        }
                    }
                };
            }
        }
        f
    }

    /// Total frame shift from enabled `TimeOffset` entries (Regular semantics;
    /// retained for simple callers).
    pub fn time_offset_total(&self) -> i32 {
        self.mapped_frame(0)
    }

    fn apply_build_with_frac(
        stroke: &GpStroke,
        mode: GpBuildMode,
        frac: f32,
        fade: bool,
    ) -> Vec<GpStroke> {
        let frac = frac.clamp(0.0, 1.0);
        let mut out_vec = match mode {
            GpBuildMode::Sequential => vec![gp_build_stroke(stroke, frac)],
            GpBuildMode::Concurrent => {
                let n = stroke.points.len();
                if n == 0 {
                    return Vec::new();
                }
                let mut out = stroke.clone();
                if frac <= 0.0 {
                    out.points.clear();
                    return vec![out];
                }
                let keep = ((frac * (n - 1) as f32).ceil() as usize).min(n - 1);
                out.points.truncate(keep + 1);
                vec![out]
            }
            GpBuildMode::Additive => {
                let total = stroke_length_f32(stroke);
                if frac <= 0.0 {
                    let mut out = stroke.clone();
                    out.points.clear();
                    vec![out]
                } else if total <= 0.0 || frac >= 1.0 {
                    vec![stroke.clone()]
                } else {
                    let cut = total * (1.0 - frac) * 0.5;
                    vec![gp_arc_range_stroke(stroke, cut, total - cut)]
                }
            }
            GpBuildMode::Fade => {
                let mut out = stroke.clone();
                for p in &mut out.points {
                    p.color[3] *= frac;
                    p.pressure *= frac;
                    if p.radius > 0.0 {
                        p.radius *= frac;
                    }
                }
                vec![out]
            }
        };
        if fade && mode != GpBuildMode::Fade {
            for s in &mut out_vec {
                s.fill_opacity *= frac;
                for p in &mut s.points {
                    p.color[3] *= frac;
                    p.opacity *= frac;
                }
            }
        }
        out_vec
    }

    fn apply_one(
        &self,
        stroke: &GpStroke,
        modifier: &GpModifier,
        frame: i32,
        bone_names: &mut Vec<String>,
        vg_filter: Option<&str>,
    ) -> Vec<GpStroke> {
        match modifier {
            GpModifier::Simplify { tolerance, mode } => {
                vec![gp_simplify_stroke_mode(stroke, *mode, *tolerance)]
            }
            GpModifier::Thickness {
                factor,
                use_weight_factor,
            } => {
                if *use_weight_factor {
                    let mut out = stroke.clone();
                    let group_idx = vg_filter
                        .and_then(|g| bone_names.iter().position(|n| n == g));
                    for p in &mut out.points {
                        let w = if let Some(gi) = group_idx {
                            (0..4)
                                .find(|&slot| p.bone_indices[slot] as usize == gi)
                                .map_or(p.vertex_group_weight, |slot| p.bone_weights[slot])
                        } else if p.vertex_group_weight > 0.0 {
                            p.vertex_group_weight
                        } else {
                            p.bone_weights.iter().sum::<f32>()
                        }
                        .clamp(0.0, 1.0);
                        p.radius = (p.radius * w).max(0.0);
                        if p.radius <= 0.0 {
                            p.pressure = 0.0;
                        }
                    }
                    vec![out]
                } else {
                    vec![gp_thickness(stroke, *factor)]
                }
            }
            GpModifier::Dash {
                on,
                off,
                cyclic,
                segments,
                point_mode,
            } => {
                if *point_mode {
                    let segs: Vec<(f32, f32)> = if segments.is_empty() {
                        vec![(*on, *off)]
                    } else {
                        segments.clone()
                    };
                    gp_dash_point_segments(stroke, &segs)
                } else if !segments.is_empty() {
                    gp_dash_stroke_segments(stroke, segments, *cyclic)
                } else if *cyclic {
                    gp_dash_stroke_cyclic(stroke, *on, *off)
                } else {
                    gp_dash_stroke(stroke, *on, *off)
                }
            }
            GpModifier::Subdivide {
                spacing,
                levels,
                catmull,
            } => vec![gp_subdivide_stroke_v2(stroke, *spacing, *levels, *catmull)],
            GpModifier::Smooth {
                iterations,
                position,
                radius_channel,
                color_channel,
                keep_shape,
                smooth_ends,
                factor,
                smooth_opacity,
            } => {
                if *smooth_opacity || (*factor - 1.0).abs() > 1e-4 {
                    let mut out = stroke.clone();
                    let n = out.points.len();
                    let inf = factor.clamp(0.0, 1.0) as f64;
                    let iters = (*iterations as i64).max(0);
                    if n >= 2 && iters > 0 && inf > 0.0 {
                        // Matches Blender `geometry::gaussian_blur_1D` (`smooth_curves.cc`).
                        let n_half = if *keep_shape {
                            (iters * iters) / 8 + iters
                        } else {
                            (iters * iters) / 4 + 2 * iters + 12
                        };
                        let mut w = if *keep_shape { 2.0_f64 } else { 1.0_f64 };
                        let mut w2 = if *keep_shape {
                            (1.0 / 3.0_f64.sqrt())
                                * ((2 * iters * iters) as f64 / ((n_half * 3) as f64)).exp()
                        } else {
                            0.0
                        };
                        let last_pt = n as i64 - 1;
                        let is_cyclic = stroke.cyclic;
                        let is_fixed = |idx: usize| -> bool {
                            !*smooth_ends && !is_cyclic && (idx == 0 || idx == n - 1)
                        };
                        let mut total_w = vec![0.0_f64; n];
                        let mut acc_co = vec![glam::DVec3::ZERO; n];
                        let mut acc_rad = vec![0.0_f64; n];
                        let mut acc_op = vec![0.0_f64; n];
                        let mut acc_col = vec![[0.0_f64; 4]; n];
                        let src = &stroke.points;

                        for step in 0..iters {
                            let offset = iters - step;
                            for i in 0..n {
                                if is_fixed(i) {
                                    continue;
                                }
                                let mut w_before = w - w2;
                                let mut w_after = w - w2;
                                let mut before = i as i64 - offset;
                                let mut after = i as i64 + offset;
                                if is_cyclic {
                                    let nn = n as i64;
                                    before = ((before % nn) + nn) % nn;
                                    after = after % nn;
                                } else {
                                    if !*smooth_ends && before < 0 {
                                        w_before *= (-before) as f64 / (i as f64);
                                    }
                                    before = before.max(0);
                                    if !*smooth_ends && after > last_pt {
                                        w_after *=
                                            (after - last_pt) as f64 / ((last_pt - i as i64) as f64);
                                    }
                                    after = after.min(last_pt);
                                }
                                let bi = before as usize;
                                let ai = after as usize;
                                total_w[i] += w_before + w_after;
                                if *position {
                                    let b = glam::DVec3::new(
                                        src[bi].co[0] as f64,
                                        src[bi].co[1] as f64,
                                        src[bi].co[2] as f64,
                                    );
                                    let a = glam::DVec3::new(
                                        src[ai].co[0] as f64,
                                        src[ai].co[1] as f64,
                                        src[ai].co[2] as f64,
                                    );
                                    let c = glam::DVec3::new(
                                        src[i].co[0] as f64,
                                        src[i].co[1] as f64,
                                        src[i].co[2] as f64,
                                    );
                                    acc_co[i] += (b - c) * w_before + (a - c) * w_after;
                                }
                                if *radius_channel {
                                    let c = src[i].radius as f64;
                                    acc_rad[i] += (src[bi].radius as f64 - c) * w_before
                                        + (src[ai].radius as f64 - c) * w_after;
                                }
                                if *smooth_opacity {
                                    let c = src[i].opacity as f64;
                                    acc_op[i] += (src[bi].opacity as f64 - c) * w_before
                                        + (src[ai].opacity as f64 - c) * w_after;
                                } else if *color_channel {
                                    for c in 0..4 {
                                        let cv = src[i].color[c] as f64;
                                        acc_col[i][c] += (src[bi].color[c] as f64 - cv) * w_before
                                            + (src[ai].color[c] as f64 - cv) * w_after;
                                    }
                                }
                            }
                            w *= (n_half + offset) as f64 / (n_half + 1 - offset) as f64;
                            w2 *= (n_half * 3 + offset) as f64 / (n_half * 3 + 1 - offset) as f64;
                        }
                        for i in 0..n {
                            if is_fixed(i) {
                                continue;
                            }
                            let tw = (total_w[i] + (w - w2)).max(1e-12);
                            if *position {
                                let p = glam::DVec3::new(
                                    src[i].co[0] as f64,
                                    src[i].co[1] as f64,
                                    src[i].co[2] as f64,
                                ) + acc_co[i] * (inf / tw);
                                out.points[i].co = [p.x as f32, p.y as f32, p.z as f32];
                            }
                            if *radius_channel {
                                out.points[i].radius =
                                    ((src[i].radius as f64 + acc_rad[i] * (inf / tw)) as f32)
                                        .max(0.0);
                            }
                            if *smooth_opacity {
                                out.points[i].opacity =
                                    ((src[i].opacity as f64 + acc_op[i] * (inf / tw)) as f32)
                                        .clamp(0.0, 1.0);
                            } else if *color_channel {
                                for c in 0..4 {
                                    out.points[i].color[c] = ((src[i].color[c] as f64
                                        + acc_col[i][c] * (inf / tw))
                                        as f32)
                                        .clamp(0.0, 1.0);
                                }
                            }
                        }
                    }
                    vec![out]
                } else {
                    vec![gp_smooth_stroke_v2(
                        stroke,
                        *iterations as usize,
                        *position,
                        *radius_channel,
                        *color_channel,
                        *keep_shape,
                        *smooth_ends,
                    )]
                }
            }
            GpModifier::Envelope {
                amplitude,
                deform,
                fills,
                segments,
                spread,
            } => {
                let mut out = if *deform && *spread > 0 {
                    gp_envelope_deform_blender(stroke, *spread)
                } else {
                    gp_envelope_stroke_v2(stroke, *amplitude, *deform, *segments)
                };
                if *fills && out.points.len() >= 3 {
                    out.cyclic = true;
                }
                vec![out]
            }
            GpModifier::Noise {
                scale,
                strength,
                seed,
                radius_strength,
                opacity_strength,
                step,
                uv_rotation_strength,
                blender_mode,
            } => {
                if *blender_mode {
                    vec![gp_noise_stroke_blender(
                        stroke,
                        *scale,
                        *strength,
                        *radius_strength,
                        *opacity_strength,
                        *uv_rotation_strength,
                        *seed,
                        frame,
                        *step,
                    )]
                } else {
                    vec![gp_noise_stroke_v3(
                        stroke,
                        *scale,
                        *strength,
                        *radius_strength,
                        *opacity_strength,
                        *uv_rotation_strength,
                        *seed,
                        frame,
                        *step,
                    )]
                }
            }
            GpModifier::LengthTrim {
                max_length,
                start_factor,
                end_factor,
            } => {
                if *start_factor != 0.0 || *end_factor != 0.0 {
                    let n = stroke.points.len();
                    if n < 2 {
                        vec![stroke.clone()]
                    } else {
                        let total = stroke_length_f32(stroke);
                        let mut out = stroke.clone();
                        if *start_factor > 0.0 {
                            let d0 = (glam::Vec3::from_array(out.points[0].co)
                                - glam::Vec3::from_array(out.points[1].co))
                            .normalize_or_zero();
                            let p0 = glam::Vec3::from_array(out.points[0].co)
                                + d0 * (*start_factor * total);
                            out.points[0].co = p0.to_array();
                        }
                        if *end_factor > 0.0 {
                            let d1 = (glam::Vec3::from_array(out.points[n - 1].co)
                                - glam::Vec3::from_array(out.points[n - 2].co))
                            .normalize_or_zero();
                            let p1 = glam::Vec3::from_array(out.points[n - 1].co)
                                + d1 * (*end_factor * total);
                            out.points[n - 1].co = p1.to_array();
                        }
                        vec![out]
                    }
                } else {
                    vec![gp_length_trim(stroke, *max_length)]
                }
            }
            GpModifier::Build {
                mode,
                start_frame,
                end_frame,
                fade,
                discrete_points,
            } => {
                let global_frac = if *end_frame > *start_frame {
                    ((frame - *start_frame) as f32 / (end_frame - start_frame) as f32)
                        .clamp(0.0, 1.0)
                } else if frame >= *start_frame {
                    1.0
                } else {
                    0.0
                };
                if *discrete_points && *mode == GpBuildMode::Sequential {
                    let n = stroke.points.len();
                    let keep = ((n as f32) * global_frac).floor() as usize;
                    let mut out = stroke.clone();
                    out.cyclic = false;
                    out.points.truncate(keep.min(n));
                    vec![out]
                } else {
                    let frac = if *mode == GpBuildMode::Sequential
                        && (stroke.delta_time > 0 || stroke.init_time != 0)
                    {
                        let s_start = (*start_frame + stroke.init_time) as f32;
                        let s_end = if stroke.delta_time > 0 {
                            (s_start + stroke.delta_time as f32).min(*end_frame as f32)
                        } else {
                            *end_frame as f32
                        };
                        if s_end > s_start {
                            ((frame as f32 - s_start) / (s_end - s_start)).clamp(0.0, 1.0)
                        } else if (frame as f32) >= s_start {
                            1.0
                        } else {
                            0.0
                        }
                    } else {
                        global_frac
                    };
                    Self::apply_build_with_frac(stroke, *mode, frac, *fade)
                }
            }
            GpModifier::Outline {
                thickness,
                keep_shape,
                view_dir,
                subdiv,
                unified_outline,
            } => {
                if *unified_outline {
                    gp_outline_blender_exact(stroke, *view_dir, *thickness, *keep_shape, *subdiv)
                } else {
                    gp_outline_stroke_v2(stroke, *view_dir, *thickness, *keep_shape, *subdiv)
                }
            }
            GpModifier::TimeOffset { .. }
            | GpModifier::Shrinkwrap { .. }
            | GpModifier::Armature { .. }
            | GpModifier::LineArt { .. }
            | GpModifier::GeometryNodes { .. } => {
                vec![stroke.clone()]
            }
            GpModifier::WeightAngle {
                power,
                group,
                invert,
                multiply,
                min_angle_deg,
            } => {
                if let Some(deg) = min_angle_deg {
                    // Matches Blender MOD_grease_pencil_weight_angle.cc (default Y axis, z_up rotated by angle-90deg).
                    let mut out = stroke.clone();
                    let n = out.points.len();
                    if n >= 2 {
                        let rad = deg.to_radians();
                        let vec_ref = glam::Vec2::new(-rad.cos(), rad.sin()).normalize_or_zero();
                        let mut values = vec![1.0f32; n];
                        for i in 1..n {
                            let p1 = out.points[i].co;
                            let p2 = out.points[i - 1].co;
                            let v = glam::Vec2::new(p2[0] - p1[0], p2[2] - p1[2]).normalize_or_zero();
                            let angle = if v.length_squared() < 1e-12 {
                                rad
                            } else {
                                vec_ref.dot(v).clamp(-1.0, 1.0).acos()
                            };
                            let mut w = (1.0 - angle.sin()).clamp(0.0, 1.0);
                            if *invert {
                                w = 1.0 - w;
                            }
                            values[i] = w;
                        }
                        values[0] = values[1];
                        let gi = match bone_names.iter().position(|n| n == group) {
                            Some(idx) => idx,
                            None => {
                                bone_names.push(group.clone());
                                bone_names.len() - 1
                            }
                        };
                        for (p, &val) in out.points.iter_mut().zip(values.iter()) {
                            let mut slot = (0..4).find(|&s| p.bone_indices[s] as usize == gi && p.bone_weights[s] > 0.0);
                            if slot.is_none() {
                                slot = (0..4).find(|&s| p.bone_weights[s] <= 0.0);
                            }
                            if let Some(s) = slot {
                                p.bone_indices[s] = gi as u16;
                                p.bone_weights[s] = if *multiply { p.bone_weights[s] * val } else { val };
                            }
                        }
                    }
                    vec![out]
                } else {
                    vec![gp_weight_angle_channel(
                        stroke,
                        bone_names,
                        group,
                        *power,
                        *invert,
                        *multiply,
                    )]
                }
            }
            GpModifier::WeightProximity {
                center,
                radius,
                group,
                invert,
                multiply,
                distance_start,
            } => {
                if let Some(d_start) = distance_start {
                    // Matches Blender MOD_grease_pencil_weight_proximity.cc linear ramp.
                    let mut out = stroke.clone();
                    let span = (*radius - *d_start).abs().max(1e-4);
                    let values: Vec<f32> = out
                        .points
                        .iter()
                        .map(|p| {
                            let d = glam::Vec3::from_array(p.co)
                                .distance(glam::Vec3::from_array(*center));
                            let w = if *radius >= *d_start {
                                if d >= *radius {
                                    1.0
                                } else if d <= *d_start {
                                    0.0
                                } else {
                                    (d - *d_start) / span
                                }
                            } else if d <= *radius {
                                1.0
                            } else if d >= *d_start {
                                0.0
                            } else {
                                (*d_start - d) / span
                            };
                            if *invert { 1.0 - w } else { w }
                        })
                        .collect();
                    let gi = match bone_names.iter().position(|n| n == group) {
                        Some(idx) => idx,
                        None => {
                            bone_names.push(group.clone());
                            bone_names.len() - 1
                        }
                    };
                    for (p, &val) in out.points.iter_mut().zip(values.iter()) {
                        let mut slot = (0..4).find(|&s| p.bone_indices[s] as usize == gi && p.bone_weights[s] > 0.0);
                        if slot.is_none() {
                            slot = (0..4).find(|&s| p.bone_weights[s] <= 0.0);
                        }
                        if let Some(s) = slot {
                            p.bone_indices[s] = gi as u16;
                            p.bone_weights[s] = if *multiply { p.bone_weights[s] * val } else { val };
                        }
                    }
                    vec![out]
                } else {
                    vec![gp_weight_proximity_channel(
                        stroke,
                        bone_names,
                        group,
                        *center,
                        *radius,
                        *invert,
                        *multiply,
                    )]
                }
            }
            GpModifier::Array {
                count,
                step,
                relative_offset,
                rotation_deg,
                scale,
                offset_material,
            } => gp_array_stroke_v2(
                stroke,
                *count,
                *step,
                *relative_offset,
                *rotation_deg,
                *scale,
                *offset_material,
            ),
            GpModifier::Mirror {
                axis,
                keep_original,
                axes,
            } => gp_mirror_stroke_v2(stroke, *axis, *keep_original, *axes),
            GpModifier::Multiply {
                factor,
                duplicates,
                distance,
                offset,
                fading,
                plane_normal,
                fade_opacity_radius_only,
            } => {
                if plane_normal.is_some() || *fade_opacity_radius_only {
                    let dups = (*duplicates).max(1);
                    let n = stroke.points.len();
                    let pnorm = plane_normal
                        .map(glam::Vec3::from_array)
                        .unwrap_or_else(|| stroke_plane_normal(stroke))
                        .normalize_or_zero();
                    let miters: Vec<glam::Vec3> = (0..n)
                        .map(|i| {
                            let prev = glam::Vec3::from_array(stroke.points[i.saturating_sub(1)].co);
                            let next = glam::Vec3::from_array(stroke.points[(i + 1).min(n - 1)].co);
                            let tan = (next - prev).normalize_or_zero();
                            pnorm.cross(tan) * *distance
                        })
                        .collect();
                    let mut out = Vec::with_capacity(dups);
                    for idx in 0..dups {
                        let fac = if dups == 1 {
                            0.5 + *offset
                        } else {
                            let u = idx as f32 / (dups - 1) as f32;
                            1.0 - u + *offset
                        };
                        let offset_fac = if dups == 1 {
                            0.5
                        } else {
                            1.0 - (idx as f32 / (dups - 1) as f32)
                        };
                        let fade_fac = (offset_fac - 0.5).abs();
                        let op_mul = 1.0 - fade_fac * fading.clamp(0.0, 1.0);
                        let rad_mul = if *fading > 0.0 { 1.0 - fade_fac * 0.5 } else { 1.0 };
                        let mut copy = stroke.clone();
                        for (p, &m) in copy.points.iter_mut().zip(miters.iter()) {
                            let c = glam::Vec3::from_array(p.co);
                            let l = c + m;
                            let r = c - m;
                            p.co = l.lerp(r, fac).to_array();
                            if *fade_opacity_radius_only {
                                p.opacity = (p.opacity * op_mul).clamp(0.0, 1.0);
                                if p.radius > 0.0 {
                                    p.radius = (p.radius * rad_mul).max(0.0);
                                }
                            } else {
                                p.color[3] = (p.color[3] * op_mul).clamp(0.0, 1.0);
                            }
                        }
                        out.push(copy);
                    }
                    out
                } else {
                    gp_multiply_stroke_v2(
                        stroke,
                        *factor,
                        *duplicates,
                        *distance,
                        *offset,
                        *fading,
                    )
                }
            }
            GpModifier::Offset { distance, location } => {
                if let Some(loc) = location {
                    let mut out = stroke.clone();
                    for p in &mut out.points {
                        p.co[0] += loc[0];
                        p.co[1] += loc[1];
                        p.co[2] += loc[2];
                        if let Some(h) = &mut p.handle_left {
                            h[0] += loc[0];
                            h[1] += loc[1];
                            h[2] += loc[2];
                        }
                        if let Some(h) = &mut p.handle_right {
                            h[0] += loc[0];
                            h[1] += loc[1];
                            h[2] += loc[2];
                        }
                    }
                    vec![out]
                } else {
                    vec![gp_offset_stroke(stroke, *distance)]
                }
            }
            GpModifier::Opacity {
                factor,
                additive_factor,
            } => {
                if *additive_factor {
                    let mut out = stroke.clone();
                    for p in &mut out.points {
                        p.opacity = (p.opacity + (*factor - 1.0)).clamp(0.0, 1.0);
                    }
                    vec![out]
                } else {
                    vec![gp_opacity(stroke, *factor)]
                }
            }
            GpModifier::Hook {
                center,
                falloff_radius,
                translation,
                force,
                smooth_falloff,
            } => {
                let t = [
                    translation[0] * *force,
                    translation[1] * *force,
                    translation[2] * *force,
                ];
                if *smooth_falloff {
                    vec![gp_hook_stroke_blender(stroke, *center, *falloff_radius, t)]
                } else {
                    vec![gp_hook_stroke(stroke, *center, *falloff_radius, t)]
                }
            }
            GpModifier::Lattice {
                bounds_min,
                bounds_max,
                dims,
                control_points,
                bspline,
            } => {
                let bmin =
                    geometry::core::math::Vec3::new(bounds_min[0], bounds_min[1], bounds_min[2]);
                let bmax =
                    geometry::core::math::Vec3::new(bounds_max[0], bounds_max[1], bounds_max[2]);
                match geometry::core::lattice::LatticeObject::new("gp_lattice", *dims, bmin, bmax)
                {
                    Ok(mut lat) => {
                        if *bspline {
                            lat = lat.with_interpolation(
                                geometry::core::lattice::LatticeInterpolation::BSpline,
                            );
                        }
                        if control_points.len() == lat.points.len() {
                            lat.points = control_points
                                .iter()
                                .map(|p| geometry::core::math::Vec3::new(p[0], p[1], p[2]))
                                .collect();
                        }
                        vec![gp_lattice_stroke(stroke, &lat)]
                    }
                    Err(_) => vec![stroke.clone()],
                }
            }
            GpModifier::Tint {
                tint,
                stops,
                apply_to_fill,
                preserve_alpha,
            } => {
                if *preserve_alpha && stops.is_empty() {
                    let mut out = stroke.clone();
                    let f = tint[3].clamp(0.0, 1.0);
                    for p in &mut out.points {
                        p.color[0] += (tint[0] - p.color[0]) * f;
                        p.color[1] += (tint[1] - p.color[1]) * f;
                        p.color[2] += (tint[2] - p.color[2]) * f;
                    }
                    if *apply_to_fill {
                        out.fill_color[0] += (tint[0] - out.fill_color[0]) * f;
                        out.fill_color[1] += (tint[1] - out.fill_color[1]) * f;
                        out.fill_color[2] += (tint[2] - out.fill_color[2]) * f;
                    }
                    vec![out]
                } else {
                    vec![gp_tint_v2(stroke, *tint, stops, *apply_to_fill)]
                }
            }
            GpModifier::Color {
                color,
                factor,
                hue_shift,
            } => vec![gp_color_v2(stroke, *color, *factor, *hue_shift)],
            GpModifier::Texture {
                scale,
                invert,
                uv_offset,
            } => {
                if let Some(off) = uv_offset {
                    let mut out = stroke.clone();
                    let _ = off;
                    for p in &mut out.points {
                        p.u_scale *= *scale;
                    }
                    vec![out]
                } else {
                    vec![gp_texture_checker(stroke, *scale, *invert)]
                }
            }
        }
    }
}

/// Evaluates Blender 5.3's GP Noise modifier (`factor * 0.1` displacement in stroke-view plane,
/// 1D random table indexed by `i * noise_scale` with linear interpolation).
#[allow(clippy::too_many_arguments)]
fn gp_noise_stroke_blender(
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
    let plane_n = {
        let mut pn = glam::Vec3::ZERO;
        for i in 0..n {
            let a = glam::Vec3::from_array(stroke.points[i].co);
            let b = glam::Vec3::from_array(stroke.points[(i + 1) % n].co);
            pn += a.cross(b);
        }
        // Straight lines lie in the XZ view plane (`view = -Y`) rather than XY.
        if pn.length_squared() < 1e-12 {
            glam::Vec3::new(0.0, -1.0, 0.0)
        } else {
            pn.normalize()
        }
    };
    let qframe = frame.div_euclid(step.max(1));
    let seed_u = (seed.to_bits() as u64) ^ (qframe as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let sample_1d = |x: f32, s_salt: u64| -> f32 {
        let lo = x.floor();
        let t = x - lo;
        let h = |idx: i64| -> f32 {
            let mut z = (idx as u64)
                .wrapping_add(0x9E37_79B9_7F4A_7C15)
                ^ seed_u
                ^ s_salt;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            let u = ((z >> 40) as f32) / ((1u32 << 24) as f32);
            u * 2.0 - 1.0
        };
        let a = h(lo as i64);
        let b = h(lo as i64 + 1);
        a + (b - a) * t
    };
    let ns = scale.max(1e-4);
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
        let tangent = (next - prev).normalize_or(glam::Vec3::X);
        let binormal = tangent.cross(plane_n).normalize_or(glam::Vec3::Z);
        let coord = (i as f32) * ns;
        let h_pos = sample_1d(coord, 0);
        let h_rad = sample_1d(coord, 0x51_7C_C1_B7);
        let h_opa = sample_1d(coord, 0x27_D4_EB_2F);
        let h_uv = sample_1d(coord, 0xA5_A5_5A_5A);
        out.points[i].co = (p + binormal * (h_pos * pos_strength * 0.1)).to_array();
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

/// Exact Blender 5.3 GP Outline modifier (`GREASE_PENCIL_OUTLINE`):
/// emits start cap (`2<<subdiv`+1 pts), inner miter / outer corner arc forward,
/// end cap (`2<<subdiv`+1 pts), and outer corner arc / inner miter backward.
fn gp_outline_blender_exact(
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
    let view = glam::Vec3::from_array(view_dir).normalize_or(glam::Vec3::new(0.0, -1.0, 0.0));
    let pt = |i: usize| glam::Vec3::from_array(stroke.points[i].co);
    let cap_steps = 2usize << (subdiv.min(4) as usize);
    let r_off = |i: usize| {
        if keep_shape {
            (stroke.points[i].effective_radius() - thickness).max(0.0)
        } else {
            stroke.points[i].effective_radius()
        }
    };
    let seg_count = if stroke.cyclic { n } else { n - 1 };
    let mut tangents = Vec::with_capacity(seg_count);
    let mut left_ns = Vec::with_capacity(seg_count);
    for s in 0..seg_count {
        let a = pt(s);
        let b = pt((s + 1) % n);
        let t = (b - a).normalize_or(glam::Vec3::X);
        let mut ln = view.cross(t);
        if ln.length_squared() < 1e-10 {
            ln = glam::Vec3::Z.cross(t);
        }
        let ln = ln.normalize_or(glam::Vec3::Z);
        tangents.push(t);
        left_ns.push(ln);
    }
    let push_pt = |pts: &mut Vec<GpPoint>, template: &GpPoint, pos: glam::Vec3| {
        let mut p = *template;
        p.co = pos.to_array();
        p.radius = thickness;
        p.pressure = 1.0;
        pts.push(p);
    };
    let push_corner = |pts: &mut Vec<GpPoint>,
                       template: &GpPoint,
                       center: glam::Vec3,
                       n_from: glam::Vec3,
                       n_to: glam::Vec3,
                       r: f32,
                       is_outer: bool| {
        if r <= 1e-7 {
            push_pt(pts, template, center);
            return;
        }
        if is_outer {
            let angle = n_from.dot(n_to).clamp(-1.0, 1.0).acos();
            let steps = ((angle * cap_steps as f32 / std::f32::consts::PI).floor() as usize)
                .saturating_sub(1)
                .max(1);
            let mut axis = n_from.cross(n_to);
            if axis.length_squared() < 1e-10 {
                axis = view;
            } else {
                axis = axis.normalize();
            }
            for k in 0..=steps {
                let a = angle * (k as f32) / (steps as f32);
                let dir = glam::Quat::from_axis_angle(axis, a) * n_from;
                push_pt(pts, template, center + dir * r);
            }
        } else {
            let mid = (n_from + n_to).normalize_or_zero();
            if mid.length_squared() < 1e-8 {
                push_pt(pts, template, center + n_from * r);
            } else {
                let d = mid.dot(n_from).abs().max(0.25);
                push_pt(pts, template, center + mid * (r / d));
            }
        }
    };

    if stroke.cyclic && n >= 3 {
        let mut left_ring = Vec::new();
        let mut right_ring = Vec::new();
        for i in 0..n {
            let s_prev = (i + n - 1) % n;
            let s_next = i;
            let cross_v = tangents[s_prev].cross(tangents[s_next]).dot(view);
            let ri = r_off(i);
            push_corner(&mut left_ring, &stroke.points[i], pt(i), left_ns[s_prev], left_ns[s_next], ri, cross_v < 0.0);
            push_corner(&mut right_ring, &stroke.points[i], pt(i), -left_ns[s_prev], -left_ns[s_next], ri, cross_v > 0.0);
        }
        let mut out_l = stroke.clone();
        out_l.points = left_ring;
        out_l.cyclic = true;
        let mut out_r = stroke.clone();
        out_r.points = right_ring;
        out_r.cyclic = true;
        return vec![out_l, out_r];
    }

    let mut pts_out = Vec::new();
    // 1. Start cap around P0 from left_ns[0] through -tangents[0] to -left_ns[0].
    let r0 = r_off(0);
    for k in 0..=cap_steps {
        let a = std::f32::consts::PI * (k as f32) / (cap_steps as f32);
        let dir = left_ns[0] * a.cos() - tangents[0] * a.sin();
        push_pt(&mut pts_out, &stroke.points[0], pt(0) + dir * r0);
    }
    // 2. Right side forward: interior points 1..n-1.
    for i in 1..(n - 1) {
        let cross_v = tangents[i - 1].cross(tangents[i]).dot(view);
        push_corner(
            &mut pts_out,
            &stroke.points[i],
            pt(i),
            -left_ns[i - 1],
            -left_ns[i],
            r_off(i),
            cross_v > 0.0,
        );
    }
    // 3. End cap around P_{n-1} from -left_ns[n-2] through +tangents[n-2] to +left_ns[n-2].
    let rn = r_off(n - 1);
    for k in 0..=cap_steps {
        let a = std::f32::consts::PI * (k as f32) / (cap_steps as f32);
        let dir = -left_ns[n - 2] * a.cos() + tangents[n - 2] * a.sin();
        push_pt(&mut pts_out, &stroke.points[n - 1], pt(n - 1) + dir * rn);
    }
    // 4. Left side backward: interior points n-2..=1.
    for i in (1..(n - 1)).rev() {
        let cross_v = tangents[i - 1].cross(tangents[i]).dot(view);
        push_corner(
            &mut pts_out,
            &stroke.points[i],
            pt(i),
            left_ns[i],
            left_ns[i - 1],
            r_off(i),
            cross_v < 0.0,
        );
    }
    let mut out = stroke.clone();
    out.points = pts_out;
    out.cyclic = true;
    vec![out]
}

/// Evaluates an arbitrary `GeometryNodeGraph` over evaluated GP strokes (`GpModifier::GeometryNodes`),
/// bridging `GpStroke` <-> `geometry::nodes::GeoGreasePencil`.
pub fn gp_evaluate_geometry_nodes(
    strokes: &[GpStroke],
    layer_name: &str,
    depth_order_3d: bool,
    graph: &geometry::nodes::GeometryNodeGraph,
    external_meshes: &BTreeMap<String, geometry::core::PolyMesh>,
    scene_time_s: f64,
) -> Result<Vec<GpStroke>, String> {
    use geometry::core::math::Vec3 as GVec3;
    use geometry::nodes::{GeoGpStroke, GeoGreasePencil};

    let geo_strokes: Vec<GeoGpStroke> = strokes
        .iter()
        .map(|s| GeoGpStroke {
            points: s
                .points
                .iter()
                .map(|p| GVec3::new(p.co[0] as f64, p.co[1] as f64, p.co[2] as f64))
                .collect(),
            pressures: s.points.iter().map(|p| p.effective_radius()).collect(),
            colors: s.points.iter().map(|p| p.color).collect(),
            softness: vec![s.softness; s.points.len()],
            opacity: s.points.first().map(|p| p.opacity).unwrap_or(1.0),
            fill_color: s.fill_color,
            fill_opacity: s.fill_opacity,
            cyclic: s.cyclic,
            material_index: s.material_index,
            fill_id: s.fill_id,
            draw_time: 0.0,
            draw_times: vec![0.0; s.points.len()],
            visible: !s.hide_stroke,
            layer: layer_name.to_string(),
        })
        .collect();
    let input_gp = GeoGreasePencil {
        strokes: geo_strokes,
        depth_order_3d,
    };
    let mut ext_gp = BTreeMap::new();
    ext_gp.insert("Geometry".to_string(), input_gp.clone());
    ext_gp.insert(layer_name.to_string(), input_gp.clone());
    ext_gp.insert("gp".to_string(), input_gp);

    let result = graph.evaluate_gp_with_inputs(external_meshes, &ext_gp, scene_time_s)?;
    let mut out = Vec::with_capacity(result.strokes.len());
    for (si, gs) in result.strokes.into_iter().enumerate() {
        let tmpl = strokes.get(si).cloned().unwrap_or_default();
        let mut points = Vec::with_capacity(gs.points.len());
        for (pi, p) in gs.points.iter().enumerate() {
            let mut gp = tmpl.points.get(pi).copied().unwrap_or_default();
            gp.co = [p.x as f32, p.y as f32, p.z as f32];
            if let Some(&r) = gs.pressures.get(pi) {
                gp.radius = r.max(0.0);
                gp.pressure = 1.0;
            }
            if let Some(&c) = gs.colors.get(pi) {
                gp.color = c;
            }
            gp.opacity = gs.opacity;
            points.push(gp);
        }
        let mut st = tmpl;
        st.points = points;
        st.cyclic = gs.cyclic;
        st.material_index = gs.material_index;
        st.fill_color = gs.fill_color;
        st.fill_opacity = gs.fill_opacity;
        st.fill_id = gs.fill_id;
        st.hide_stroke = !gs.visible;
        st.softness = gs.softness.first().copied().unwrap_or(st.softness);
        out.push(st);
    }
    Ok(out)
}

impl GpModifierStack {
    /// Applies the stack to one stroke (influence-filtered, blended by
    /// influence factor and optional `custom_falloff_curve`).
    pub fn apply(
        &self,
        stroke: &GpStroke,
        frame: i32,
        layer_name: &str,
        bone_names: &mut Vec<String>,
    ) -> Vec<GpStroke> {
        self.apply_with_layer_pass(stroke, frame, layer_name, 0, bone_names)
    }

    /// Applies the stack to one stroke, filtering `layer_pass` as well.
    pub fn apply_with_layer_pass(
        &self,
        stroke: &GpStroke,
        frame: i32,
        layer_name: &str,
        layer_pass: i32,
        bone_names: &mut Vec<String>,
    ) -> Vec<GpStroke> {
        let mut current = vec![stroke.clone()];
        for entry in &self.modifiers {
            if matches!(
                entry.modifier,
                GpModifier::TimeOffset { .. }
                    | GpModifier::Shrinkwrap { .. }
                    | GpModifier::Armature { .. }
                    | GpModifier::LineArt { .. }
                    | GpModifier::GeometryNodes { .. }
            ) {
                continue;
            }
            let mut next: Vec<GpStroke> = Vec::new();
            for s in &current {
                if !entry
                    .influence
                    .passes_with_pass(s, layer_name, layer_pass, bone_names)
                {
                    next.push(s.clone());
                    continue;
                }
                for piece in self.apply_one(
                    s,
                    &entry.modifier,
                    frame,
                    bone_names,
                    entry.influence.vertex_group.as_deref(),
                ) {
                    next.push(gp_blend_stroke_with_influence(s, &piece, &entry.influence));
                }
            }
            current = next;
            if current.is_empty() {
                break;
            }
        }
        current
    }

    /// Applies the stack to one stroke with scene armature poses so
    /// [`GpModifier::Armature`] entries execute in stack order.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_with_poses(
        &self,
        stroke: &GpStroke,
        frame: i32,
        layer_name: &str,
        bone_names: &mut Vec<String>,
        skin_mats: &BTreeMap<String, rigging::core::Transform>,
        bone_order: &[String],
    ) -> Vec<GpStroke> {
        let mut current = vec![stroke.clone()];
        for entry in &self.modifiers {
            if matches!(
                entry.modifier,
                GpModifier::TimeOffset { .. }
                    | GpModifier::Shrinkwrap { .. }
                    | GpModifier::LineArt { .. }
            ) {
                continue;
            }
            let mut next: Vec<GpStroke> = Vec::new();
            for s in &current {
                if !entry.influence.passes(s, layer_name, bone_names) {
                    next.push(s.clone());
                    continue;
                }
                let pieces = match &entry.modifier {
                    GpModifier::Armature {
                        invert_vertex_group,
                        use_bone_envelopes,
                        preserve_volume,
                    } => vec![gp_armature_stroke_multibone_opts(
                        s,
                        bone_names,
                        skin_mats,
                        bone_order,
                        *invert_vertex_group,
                        *use_bone_envelopes,
                        *preserve_volume,
                    )],
                    other => self.apply_one(
                        s,
                        other,
                        frame,
                        bone_names,
                        entry.influence.vertex_group.as_deref(),
                    ),
                };
                for piece in pieces {
                    next.push(gp_blend_stroke_with_influence(s, &piece, &entry.influence));
                }
            }
            current = next;
            if current.is_empty() {
                break;
            }
        }
        current
    }

    /// Applies the stack over a slice of strokes in a frame so `Build` in
    /// `Sequential` mode reveals strokes in stroke-by-stroke arc-length order.
    pub fn apply_frame(
        &self,
        strokes: &[GpStroke],
        frame: i32,
        layer_name: &str,
        bone_names: &mut Vec<String>,
    ) -> Vec<GpStroke> {
        let mut current = strokes.to_vec();
        for entry in &self.modifiers {
            if matches!(
                entry.modifier,
                GpModifier::TimeOffset { .. }
                    | GpModifier::Shrinkwrap { .. }
                    | GpModifier::Armature { .. }
                    | GpModifier::LineArt { .. }
                    | GpModifier::GeometryNodes { .. }
            ) {
                continue;
            }
            if let GpModifier::Build {
                mode: GpBuildMode::Sequential,
                start_frame,
                end_frame,
                fade,
                discrete_points: _,
            } = &entry.modifier
            {
                let global_frac = if *end_frame > *start_frame {
                    ((frame - *start_frame) as f32 / (end_frame - start_frame) as f32)
                        .clamp(0.0, 1.0)
                } else if frame >= *start_frame {
                    1.0
                } else {
                    0.0
                };
                let passing_indices: Vec<usize> = current
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| entry.influence.passes(s, layer_name, bone_names))
                    .map(|(i, _)| i)
                    .collect();
                let weights: Vec<f32> = passing_indices
                    .iter()
                    .map(|&i| stroke_length_f32(&current[i]).max(1e-3))
                    .collect();
                let total_w: f32 = weights.iter().sum::<f32>().max(1e-6);
                let mut windows: std::collections::HashMap<usize, (f32, f32)> =
                    std::collections::HashMap::new();
                let mut acc = 0.0f32;
                for (&idx, &w) in passing_indices.iter().zip(weights.iter()) {
                    let u0 = acc / total_w;
                    acc += w;
                    let u1 = acc / total_w;
                    windows.insert(idx, (u0, u1));
                }
                let mut next = Vec::new();
                for (i, s) in current.iter().enumerate() {
                    let Some(&(u0, u1)) = windows.get(&i) else {
                        next.push(s.clone());
                        continue;
                    };
                    let span = (u1 - u0).max(1e-6);
                    let local_frac = ((global_frac - u0) / span).clamp(0.0, 1.0);
                    for piece in
                        Self::apply_build_with_frac(s, GpBuildMode::Sequential, local_frac, *fade)
                    {
                        next.push(gp_blend_stroke_with_influence(s, &piece, &entry.influence));
                    }
                }
                current = next;
            } else {
                let mut next = Vec::new();
                for s in &current {
                    if !entry.influence.passes(s, layer_name, bone_names) {
                        next.push(s.clone());
                        continue;
                    }
                    for piece in self.apply_one(
                        s,
                        &entry.modifier,
                        frame,
                        bone_names,
                        entry.influence.vertex_group.as_deref(),
                    ) {
                        next.push(gp_blend_stroke_with_influence(s, &piece, &entry.influence));
                    }
                }
                current = next;
            }
            if current.is_empty() {
                break;
            }
        }
        current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_entry(modifier: GpModifier) -> GpModifierEntry {
        GpModifierEntry {
            modifier,
            influence: GpInfluence::default(),
        }
    }

    #[test]
    fn topology_blend_influence_resamples_and_lerps_attributes() {
        let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
        p0.pressure = 0.2;
        p0.radius = 0.1;
        p0.color = [1.0, 0.0, 0.0, 1.0];
        let mut p1 = GpPoint::new(4.0, 0.0, 0.0);
        p1.pressure = 0.2;
        p1.radius = 0.1;
        p1.color = [1.0, 0.0, 0.0, 1.0];
        let mut orig = GpStroke::new(vec![p0, p1]);
        orig.fill_opacity = 0.2;

        let mut m0 = GpPoint::new(0.0, 2.0, 0.0);
        m0.pressure = 0.8;
        m0.radius = 0.5;
        m0.color = [0.0, 0.0, 1.0, 1.0];
        let m1 = GpPoint::new(2.0, 2.0, 0.0);
        let mut m2 = GpPoint::new(4.0, 2.0, 0.0);
        m2.pressure = 0.8;
        m2.radius = 0.5;
        m2.color = [0.0, 0.0, 1.0, 1.0];
        let mut modified = GpStroke::new(vec![m0, m1, m2]);
        modified.fill_opacity = 0.8;

        let blended = gp_blend_stroke_pair_public(&orig, &modified, 0.5);
        assert_eq!(blended.points.len(), 3, "resampled to max(2, 3) points");
        assert!((blended.points[1].co[0] - 2.0).abs() < 1e-5);
        assert!((blended.points[1].co[1] - 1.0).abs() < 1e-5);
        assert!((blended.points[0].pressure - 0.5).abs() < 1e-5);
        assert!((blended.points[0].radius - 0.3).abs() < 1e-5);
        assert!((blended.points[0].color[0] - 0.5).abs() < 1e-5);
        assert!((blended.points[0].color[2] - 0.5).abs() < 1e-5);
        assert!((blended.fill_opacity - 0.5).abs() < 1e-5);
    }

    #[test]
    fn influence_layer_pass_inverts_and_custom_falloff_curve() {
        let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
        p0.pressure = 1.0;
        let mut p1 = GpPoint::new(2.0, 0.0, 0.0);
        p1.pressure = 1.0;
        let stroke = GpStroke::new(vec![p0, p1]);

        let mut stack = GpModifierStack::default();
        stack.modifiers.push(GpModifierEntry {
            modifier: GpModifier::Thickness {
                factor: 0.0,
                use_weight_factor: false,
            },
            influence: GpInfluence {
                layer_pass: Some(2),
                invert_layer_pass: false,
                custom_falloff_curve: vec![[0.0, 0.0], [1.0, 1.0]],
                ..Default::default()
            },
        });
        let skipped = stack.apply_with_layer_pass(&stroke, 0, "ink", 1, &mut Vec::new());
        assert!((skipped[0].points[0].pressure - 1.0).abs() < 1e-6);
        assert!((skipped[0].points[1].pressure - 1.0).abs() < 1e-6);

        let applied = stack.apply_with_layer_pass(&stroke, 0, "ink", 2, &mut Vec::new());
        assert!((applied[0].points[0].pressure - 1.0).abs() < 1e-6, "u=0 curve=0 keeps orig");
        assert!((applied[0].points[1].pressure - 0.0).abs() < 1e-6, "u=1 curve=1 applies full");
    }

    #[test]
    fn smooth_noise_step_and_uv_rotation() {
        let s = GpStroke::new(vec![
            GpPoint::new(0.1, 0.0, 0.0),
            GpPoint::new(0.12, 0.0, 0.0),
            GpPoint::new(1.5, 0.0, 0.0),
        ]);
        let mut stack = GpModifierStack::default();
        stack.modifiers.push(mk_entry(GpModifier::Noise {
            scale: 1.0,
            strength: 0.5,
            seed: 42.0,
            radius_strength: 0.0,
            opacity_strength: 0.0,
            step: 4,
            uv_rotation_strength: 0.75,
            blender_mode: false,
        }));
        let f0 = stack.apply(&s, 0, "ink", &mut Vec::new());
        let f3 = stack.apply(&s, 3, "ink", &mut Vec::new());
        let f4 = stack.apply(&s, 4, "ink", &mut Vec::new());
        assert_eq!(f0[0].points[0].co, f3[0].points[0].co, "step=4 holds frames 0..3");
        assert_ne!(f0[0].points[0].co, f4[0].points[0].co, "step=4 changes at frame 4");
        assert!(f0[0].points.iter().any(|p| p.uv_rotation.abs() > 1e-6));
        // Smoothness: nearby points (0.1 and 0.12) must differ slightly, not jump identically or randomly.
        let dy = (f0[0].points[0].co[1] - f0[0].points[1].co[1]).abs();
        assert!(dy > 1e-5 && dy < 0.05, "smooth noise gradient dy={dy}");
    }

    #[test]
    fn simplify_sample_lerps_all_attributes() {
        let mut a = GpPoint::new(0.0, 0.0, 0.0);
        a.pressure = 0.2;
        a.radius = 0.1;
        a.uv_rotation = 0.0;
        a.u_scale = 1.0;
        a.aspect_ratio = 1.0;
        a.opacity = 0.2;
        a.vertex_group_weight = 0.0;
        let mut b = GpPoint::new(2.0, 0.0, 0.0);
        b.pressure = 0.8;
        b.radius = 0.5;
        b.uv_rotation = 1.0;
        b.u_scale = 3.0;
        b.aspect_ratio = 2.0;
        b.opacity = 1.0;
        b.vertex_group_weight = 1.0;
        let s = GpStroke::new(vec![a, b]);
        let res = gp_simplify_stroke_mode(&s, GpSimplifyModeDb::Sample { spacing: 1.0 }, 0.0);
        assert_eq!(res.points.len(), 3);
        let mid = &res.points[1];
        assert!((mid.pressure - 0.5).abs() < 1e-5);
        assert!((mid.radius - 0.3).abs() < 1e-5);
        assert!((mid.uv_rotation - 0.5).abs() < 1e-5);
        assert!((mid.u_scale - 2.0).abs() < 1e-5);
        assert!((mid.aspect_ratio - 1.5).abs() < 1e-5);
        assert!((mid.opacity - 0.6).abs() < 1e-5);
        assert!((mid.vertex_group_weight - 0.5).abs() < 1e-5);
    }

    #[test]
    fn subdivide_levels_cyclic_and_catmull() {
        let mut sq = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(2.0, 0.0, 0.0),
            GpPoint::new(2.0, 2.0, 0.0),
            GpPoint::new(0.0, 2.0, 0.0),
        ]);
        sq.cyclic = true;
        let sub2 = gp_subdivide_stroke_v2(&sq, 0.0, 2, false);
        assert_eq!(sub2.points.len(), 4 * 4, "4 * 2^2 = 16 cyclic points");
        let smooth2 = gp_subdivide_stroke_v2(&sq, 0.0, 1, true);
        assert_eq!(smooth2.points.len(), 8);
        assert!(smooth2.points[0].co[0] > 0.0 && smooth2.points[0].co[1] > 0.0, "corners rounded inward");
    }

    #[test]
    fn multiply_parallel_copies_mirror_array_build_dash_tint_color_outline_time() {
        let line = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(2.0, 0.0, 0.0),
        ]);
        let mut stack = GpModifierStack::default();

        // Multiply parallel copies with fading.
        let mult = gp_multiply_stroke_v2(&line, 1.0, 3, 0.5, 0.0, 0.5);
        assert_eq!(mult.len(), 3);
        assert!((mult[0].points[0].co[1].abs() - 0.5).abs() < 1e-5);
        assert!((mult[1].points[0].co[1]).abs() < 1e-5);
        assert!((mult[0].points[0].color[3] - 0.5).abs() < 1e-5);
        assert!((mult[1].points[0].color[3] - 1.0).abs() < 1e-5);

        // Mirror keep_original + multi-axes.
        let shifted = GpStroke::new(vec![
            GpPoint::new(1.0, 1.0, 0.0),
            GpPoint::new(2.0, 1.0, 0.0),
        ]);
        let mir = gp_mirror_stroke_v2(&shifted, 'x', true, [true, true, false]);
        assert_eq!(mir.len(), 4, "orig + x + y + xy");

        // Array with relative_offset + scale + offset_material.
        let arr = gp_array_stroke_v2(
            &line,
            3,
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
            Some(2),
        );
        assert_eq!(arr.len(), 3);
        assert_eq!(arr[0].material_index, 0);
        assert_eq!(arr[1].material_index, 2);
        assert!((arr[1].points[0].co[0] - 2.0).abs() < 1e-5);

        // Build Concurrent preserves 0-point trim when frac <= 0.0.
        stack.modifiers.push(mk_entry(GpModifier::Build {
            mode: GpBuildMode::Concurrent,
            start_frame: 10,
            end_frame: 20,
            fade: true,
            discrete_points: false,
        }));
        let trimmed0 = stack.apply(&line, 0, "ink", &mut Vec::new());
        assert_eq!(trimmed0[0].points.len(), 0);

        // Build Sequential across 2 strokes in apply_frame.
        let mut seq_stack = GpModifierStack::default();
        seq_stack.modifiers.push(mk_entry(GpModifier::Build {
            mode: GpBuildMode::Sequential,
            start_frame: 0,
            end_frame: 10,
            fade: false,
            discrete_points: false,
        }));
        let s1 = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0), GpPoint::new(1.0, 0.0, 0.0)]);
        let s2 = GpStroke::new(vec![GpPoint::new(0.0, 1.0, 0.0), GpPoint::new(1.0, 1.0, 0.0)]);
        let built = seq_stack.apply_frame(&[s1, s2], 5, "ink", &mut Vec::new());
        assert_eq!(built[0].points.len(), 2, "first stroke completed at midpoint");
        assert_eq!(built[1].points.len(), 0, "second stroke has not started yet");

        // Dash multi-segment.
        let long = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0), GpPoint::new(10.0, 0.0, 0.0)]);
        let dashes = gp_dash_stroke_segments(&long, &[(2.0, 1.0), (1.0, 1.0)], false);
        assert!(dashes.len() >= 3);

        // Tint ramp + fill tinting.
        let mut filled = line.clone();
        filled.fill_color = [1.0, 1.0, 1.0, 1.0];
        let tinted = gp_tint_v2(
            &filled,
            [1.0, 1.0, 1.0, 1.0],
            &[(0.0, [1.0, 0.0, 0.0, 1.0]), (1.0, [0.0, 0.0, 1.0, 1.0])],
            true,
        );
        assert!((tinted.points[0].color[0] - 1.0).abs() < 1e-5);
        assert!((tinted.points[1].color[2] - 1.0).abs() < 1e-5);
        assert!((tinted.fill_color[0] - 0.5).abs() < 1e-5);

        // Color factor + hue_shift.
        let mut red = line.clone();
        red.points[0].color = [1.0, 0.0, 0.0, 1.0];
        let green = gp_color_v2(&red, [1.0, 0.0, 0.0, 1.0], 1.0, 1.0 / 3.0);
        assert!(green.points[0].color[1] > 0.99 && green.points[0].color[0] < 0.01);

        // Outline cyclic + subdiv.
        let mut sq = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(2.0, 0.0, 0.0),
            GpPoint::new(2.0, 0.0, 2.0),
            GpPoint::new(0.0, 0.0, 2.0),
        ]);
        sq.cyclic = true;
        let out_loops = gp_outline_stroke_v2(&sq, [0.0, -1.0, 0.0], 0.4, false, 1);
        assert_eq!(out_loops.len(), 2, "cyclic outline produces outer & inner loops");
        assert!(out_loops[0].cyclic && out_loops[1].cyclic);
        assert_eq!(out_loops[0].points.len(), 8);

        // TimeOffset Chain cumulative table.
        let mut tstack = GpModifierStack::default();
        tstack.modifiers.push(mk_entry(GpModifier::TimeOffset {
            frames: 0,
            mode: GpTimeModeDb::Chain,
            scale: 1.0,
            map: vec![],
            chain_segments: vec![[0, 4, 2], [5, 9, 3]],
        }));
        assert_eq!(tstack.mapped_frame(2), 4);
        assert_eq!(tstack.mapped_frame(7), 12);
        assert_eq!(tstack.mapped_frame(12), 17);

        // Armature & LineArt variants roundtrip JSON & Armature apply_with_poses runs.
        let arm = GpModifier::Armature {
            invert_vertex_group: false,
            use_bone_envelopes: false,
            preserve_volume: true,
        };
        let la = GpModifier::LineArt {
            params: GpLineArtParams::default(),
        };
        let j_arm = serde_json::to_string(&arm).unwrap();
        let j_la = serde_json::to_string(&la).unwrap();
        assert_eq!(serde_json::from_str::<GpModifier>(&j_arm).unwrap(), arm);
        assert_eq!(serde_json::from_str::<GpModifier>(&j_la).unwrap(), la);
    }
}
