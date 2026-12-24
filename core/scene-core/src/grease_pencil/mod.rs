
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub mod fx;
pub mod io;
pub mod lineart;
pub mod modifiers;
pub use fx::{gp_apply_shader_fx, GpShaderFx, GpShaderFxEntry, GpShaderFxStack};
pub use io::{gp_export_glb, gp_export_pdf, gp_export_svg, gp_import_svg};
pub use lineart::*;
pub use modifiers::*;

pub const GP_DEFAULT_FPS: f32 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpPointHandleType {
    #[default]
    Free,
    Auto,
    Vector,
    Align,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpPoint {
    pub co: [f32; 3],
    #[serde(default = "default_gp_one")]
    pub pressure: f32,
    #[serde(default)]
    pub vertex_group_weight: f32,
    #[serde(default)]
    pub bone_indices: [u16; 4],
    #[serde(default)]
    pub bone_weights: [f32; 4],
    #[serde(default = "default_gp_color")]
    pub color: [f32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle_left: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle_right: Option<[f32; 3]>,
    #[serde(default)]
    pub radius: f32,
    #[serde(default = "default_gp_one")]
    pub aspect_ratio: f32,
    #[serde(default = "default_gp_one")]
    pub u_scale: f32,
    #[serde(default)]
    pub uv_rotation: f32,
    #[serde(default = "default_gp_one")]
    pub opacity: f32,
    #[serde(default)]
    pub delta_time: f32,
    #[serde(default)]
    pub handle_type_left: GpPointHandleType,
    #[serde(default)]
    pub handle_type_right: GpPointHandleType,
    #[serde(default)]
    pub point_fill_id: Option<i32>,
}

fn default_gp_color() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}

pub(crate) fn default_gp_one() -> f32 {
    1.0
}

pub(crate) fn lerp_gp_opt3(a: Option<[f32; 3]>, b: Option<[f32; 3]>, t: f32) -> Option<[f32; 3]> {
    match (a, b) {
        (Some([ax, ay, az]), Some([bx, by, bz])) => Some([
            ax + (bx - ax) * t,
            ay + (by - ay) * t,
            az + (bz - az) * t,
        ]),
        _ => None,
    }
}

impl Default for GpPoint {
    fn default() -> Self {
        Self::new(0.0, 0.0, 0.0)
    }
}

impl GpPoint {
    pub fn new(x: f32, y: f32, z: f32) -> Self {
        Self {
            co: [x, y, z],
            pressure: 1.0,
            vertex_group_weight: 0.0,
            bone_indices: [0; 4],
            bone_weights: [0.0; 4],
            color: [1.0, 1.0, 1.0, 1.0],
            handle_left: None,
            handle_right: None,
            radius: 0.0,
            aspect_ratio: 1.0,
            u_scale: 1.0,
            uv_rotation: 0.0,
            opacity: 1.0,
            delta_time: 0.0,
            handle_type_left: GpPointHandleType::Free,
            handle_type_right: GpPointHandleType::Free,
            point_fill_id: None,
        }
    }

    pub fn effective_radius(&self) -> f32 {
        if self.radius > 0.0 {
            self.radius
        } else {
            self.pressure
        }
    }

    pub fn with_bone_weights(
        mut self,
        bone_names: &mut Vec<String>,
        weights: &[(String, f32)],
    ) -> Self {
        let mut pairs: Vec<(String, f32)> = weights
            .iter()
            .filter(|(_, w)| *w > 0.0)
            .cloned()
            .collect();
        pairs.sort_by(|a, b| b.1.total_cmp(&a.1));
        pairs.truncate(4);
        self.bone_indices = [0; 4];
        self.bone_weights = [0.0; 4];
        for (k, (name, w)) in pairs.iter().enumerate() {
            let idx = match bone_names.iter().position(|n| n == name) {
                Some(i) => i,
                None => {
                    bone_names.push(name.clone());
                    bone_names.len() - 1
                }
            };
            self.bone_indices[k] = idx as u16;
            self.bone_weights[k] = *w;
        }
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpCurveType {
    #[default]
    Poly,
    Bezier,
    CatmullRom,
    Nurbs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpCornerType {
    #[default]
    Round,
    Bevel,
    Sharp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpCapType {
    #[default]
    Round,
    Flat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpStrokeAlignment {
    #[default]
    Line,
    Stroke,
    Object,
    Fixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpNurbsKnotsType {
    #[default]
    Endpoint,
    Normal,
    Bezier,
}

fn default_nurbs_order() -> u8 {
    4
}

fn default_gp_fill_color() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}
fn default_gp_fill_opacity() -> f32 {
    1.0
}
pub(crate) fn default_gp_true() -> bool {
    true
}
fn default_gp_identity16() -> [f32; 16] {
    glam::Mat4::IDENTITY.to_cols_array()
}
fn default_gp_miter_angle_deg() -> f32 {
    180.0
}
fn default_gp_fill_id() -> i32 {
    -1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpStroke {
    pub points: Vec<GpPoint>,
    pub material_index: usize,
    pub cyclic: bool,
    #[serde(default)]
    pub curve_type: GpCurveType,
    #[serde(default)]
    pub corner_type: GpCornerType,
    #[serde(default = "default_gp_miter_angle_deg")]
    pub miter_angle_deg: f32,
    #[serde(default)]
    pub start_cap: GpCapType,
    #[serde(default)]
    pub end_cap: GpCapType,
    #[serde(default = "default_gp_fill_id")]
    pub fill_id: i32,
    #[serde(default = "default_gp_fill_color")]
    pub fill_color: [f32; 4],
    #[serde(default = "default_gp_fill_opacity")]
    pub fill_opacity: f32,
    #[serde(default)]
    pub softness: f32,
    #[serde(default)]
    pub hide_stroke: bool,
    #[serde(default)]
    pub is_fill_guide: bool,
    #[serde(default)]
    pub init_time: i32,
    #[serde(default)]
    pub delta_time: i32,
    #[serde(default)]
    pub alignment: GpStrokeAlignment,
    #[serde(default)]
    pub dots: bool,
    #[serde(default)]
    pub holdout: bool,
    #[serde(default)]
    pub depth_order_3d: bool,
    #[serde(default)]
    pub use_lights: bool,
    #[serde(default = "default_nurbs_order")]
    pub nurbs_order: u8,
    #[serde(default)]
    pub nurbs_knots_mode: GpNurbsKnotsType,
    #[serde(default)]
    pub point_weights: Vec<f32>,
    #[serde(default)]
    pub curve_resolution: Option<u8>,
}

impl Default for GpStroke {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            material_index: 0,
            cyclic: false,
            curve_type: GpCurveType::Poly,
            corner_type: GpCornerType::Round,
            miter_angle_deg: default_gp_miter_angle_deg(),
            start_cap: GpCapType::Round,
            end_cap: GpCapType::Round,
            fill_id: default_gp_fill_id(),
            fill_color: default_gp_fill_color(),
            fill_opacity: default_gp_fill_opacity(),
            softness: 0.0,
            hide_stroke: false,
            is_fill_guide: false,
            init_time: 0,
            delta_time: 0,
            alignment: GpStrokeAlignment::Line,
            dots: false,
            holdout: false,
            depth_order_3d: false,
            use_lights: false,
            nurbs_order: default_nurbs_order(),
            nurbs_knots_mode: GpNurbsKnotsType::Endpoint,
            point_weights: Vec::new(),
            curve_resolution: None,
        }
    }
}

impl GpStroke {
    pub fn new(points: Vec<GpPoint>) -> Self {
        Self {
            points,
            ..Default::default()
        }
    }

    fn geometry_curve_kind(&self) -> geometry::grease_pencil::GpCurveKind {
        use geometry::grease_pencil::GpCurveKind as Kind;
        match self.curve_type {
            GpCurveType::Poly => Kind::Poly,
            GpCurveType::Bezier => Kind::Bezier,
            GpCurveType::CatmullRom => Kind::CatmullRom,
            GpCurveType::Nurbs => Kind::Nurbs,
        }
    }

    pub fn evaluated_points(&self, resolution: usize) -> Vec<GpPoint> {
        self.evaluated_points_with_mode(resolution, false)
    }

    pub fn evaluated_points_smooth(&self, resolution: usize) -> Vec<GpPoint> {
        self.evaluated_points_with_mode(resolution, true)
    }

    fn evaluated_points_with_mode(
        &self,
        resolution: usize,
        interpolate_attrs: bool,
    ) -> Vec<GpPoint> {
        if self.curve_type == GpCurveType::Poly || self.points.len() < 2 {
            return self.points.clone();
        }
        use geometry::grease_pencil::curve_eval::{
            eval_nurbs_full, evaluate_curve_samples_ex, resolve_bezier_handles, GpHandleType,
            GpNurbsEvalParams, GpNurbsKnotsMode,
        };
        let to_vec3 = |c: [f32; 3]| {
            geometry::core::math::Vec3::new(c[0] as f64, c[1] as f64, c[2] as f64)
        };
        let pts: Vec<geometry::core::math::Vec3> =
            self.points.iter().map(|p| to_vec3(p.co)).collect();
        let handles =
            |which: fn(&GpPoint) -> Option<[f32; 3]>| -> Vec<geometry::core::math::Vec3> {
                self.points
                    .iter()
                    .map(|p| which(p).map(to_vec3).unwrap_or_else(|| to_vec3(p.co)))
                    .collect()
            };
        let mut hl = handles(|p| p.handle_left);
        let mut hr = handles(|p| p.handle_right);
        if self.curve_type == GpCurveType::Bezier
            && self.points.iter().any(|p| {
                p.handle_type_left != GpPointHandleType::Free
                    || p.handle_type_right != GpPointHandleType::Free
            })
        {
            let map_ht = |t: GpPointHandleType| match t {
                GpPointHandleType::Free => GpHandleType::Free,
                GpPointHandleType::Auto => GpHandleType::Auto,
                GpPointHandleType::Vector => GpHandleType::Vector,
                GpPointHandleType::Align => GpHandleType::Align,
            };
            let types_left: Vec<GpHandleType> =
                self.points.iter().map(|p| map_ht(p.handle_type_left)).collect();
            let types_right: Vec<GpHandleType> =
                self.points.iter().map(|p| map_ht(p.handle_type_right)).collect();
            let (resolved_l, resolved_r) =
                resolve_bezier_handles(&pts, &hl, &hr, &types_left, &types_right, self.cyclic);
            hl = resolved_l;
            hr = resolved_r;
        }
        let n = self.points.len();
        if interpolate_attrs
            && self.curve_type == GpCurveType::Nurbs
            && self.cyclic
            && self.nurbs_knots_mode == GpNurbsKnotsType::Endpoint
            && n >= self.nurbs_order.clamp(2, 8) as usize
        {
            let order = self.nurbs_order.clamp(2, 8) as usize;
            let degree = order - 1;
            let mut closed_pts = pts;
            closed_pts.push(closed_pts[0]);
            let mut closed_w: Vec<f64> = (0..n)
                .map(|i| self.point_weights.get(i).copied().unwrap_or(1.0) as f64)
                .collect();
            closed_w.push(closed_w[0]);
            let spans = (closed_pts.len() - degree).max(1);
            let segs = (resolution.clamp(1, 128) * spans).clamp(4, 2048);
            let params_open = GpNurbsEvalParams {
                order: order as u8,
                knots_mode: GpNurbsKnotsMode::Endpoint,
                weights: closed_w,
            };
            let sampled_pts = eval_nurbs_full(&closed_pts, false, segs, &params_open);
            let count = sampled_pts.len().saturating_sub(1).max(1);
            let mut out = Vec::with_capacity(count);
            for (i, v) in sampled_pts.into_iter().take(count).enumerate() {
                let u = (i as f32 / count as f32) * (n as f32);
                let s0 = (u.floor() as usize) % n;
                let s1 = (s0 + 1) % n;
                let t = u - u.floor();
                let mut p = gp_lerp_gp_point(&self.points[s0], &self.points[s1], t);
                p.co = [v.x as f32, v.y as f32, v.z as f32];
                out.push(p);
            }
            return out;
        }
        let nurbs_params = if self.curve_type == GpCurveType::Nurbs {
            let knots_mode = match self.nurbs_knots_mode {
                GpNurbsKnotsType::Endpoint => GpNurbsKnotsMode::Endpoint,
                GpNurbsKnotsType::Normal => GpNurbsKnotsMode::Normal,
                GpNurbsKnotsType::Bezier => GpNurbsKnotsMode::Bezier,
            };
            Some(GpNurbsEvalParams {
                order: self.nurbs_order,
                knots_mode,
                weights: self.point_weights.iter().map(|&w| w as f64).collect(),
            })
        } else {
            None
        };
        let res = resolution.clamp(1, 128);
        let samples = evaluate_curve_samples_ex(
            &pts,
            &hl,
            &hr,
            self.geometry_curve_kind(),
            self.cyclic,
            res,
            nurbs_params.as_ref(),
        );
        let last = samples.len().saturating_sub(1);
        let mut out: Vec<GpPoint> = samples
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let mut p = if interpolate_attrs {
                    if !self.cyclic && i == last {
                        self.points[n - 1]
                    } else if self.curve_type == GpCurveType::Nurbs {
                        let span_len = if self.cyclic { n } else { n - 1 };
                        let u = (i as f32 / last.max(1) as f32) * (span_len as f32);
                        let s0 = (u.floor() as usize).min(n - 1);
                        let s1 = if self.cyclic {
                            (s0 + 1) % n
                        } else {
                            (s0 + 1).min(n - 1)
                        };
                        gp_lerp_gp_point(&self.points[s0], &self.points[s1], u - u.floor())
                    } else if i == 0 {
                        self.points[0]
                    } else {
                        let seg = (i - 1) / res;
                        let k = (i - 1) % res + 1;
                        let s0 = seg.min(n - 1);
                        let s1 = if self.cyclic {
                            (s0 + 1) % n
                        } else {
                            (s0 + 1).min(n - 1)
                        };
                        gp_lerp_gp_point(
                            &self.points[s0],
                            &self.points[s1],
                            k as f32 / res as f32,
                        )
                    }
                } else {
                    if i == last {
                        self.points[n - 1]
                    } else {
                        self.points[s.segment.min(n - 1)]
                    }
                };
                p.co = [s.point.x as f32, s.point.y as f32, s.point.z as f32];
                p
            })
            .collect();
        if self.cyclic && out.len() > 2 {
            match self.geometry_curve_kind() {
                geometry::grease_pencil::GpCurveKind::Bezier
                | geometry::grease_pencil::GpCurveKind::CatmullRom => {
                    out.pop();
                }
                geometry::grease_pencil::GpCurveKind::Nurbs => {
                    let first = glam::Vec3::from_array(out[0].co);
                    let end = glam::Vec3::from_array(out[out.len() - 1].co);
                    if (first - end).length() < 1e-4 {
                        out.pop();
                    }
                }
                geometry::grease_pencil::GpCurveKind::Poly => {}
            }
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpLayerProps {
    pub translation: [f32; 3],
    pub rotation_deg: f32,
    pub scale: [f32; 3],
    pub opacity: f32,
}

impl Default for GpLayerProps {
    fn default() -> Self {
        Self {
            translation: [0.0; 3],
            rotation_deg: 0.0,
            scale: [1.0; 3],
            opacity: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpKeyframeType {
    #[default]
    Keyframe,
    Extreme,
    Breakdown,
    Jitter,
    MoveHold,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpDrawing {
    pub id: String,
    pub strokes: Vec<GpStroke>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpFrame {
    pub frame_number: i32,
    pub strokes: Vec<GpStroke>,
    #[serde(default)]
    pub props: GpLayerProps,
    #[serde(default)]
    pub frame_type: GpKeyframeType,
    #[serde(default)]
    pub duration: i32,
    #[serde(default)]
    pub drawing_id: Option<String>,
}

impl GpFrame {
    pub fn resolved_strokes<'a>(
        &'a self,
        drawings: &'a BTreeMap<String, GpDrawing>,
    ) -> &'a [GpStroke] {
        self.drawing_id
            .as_ref()
            .and_then(|id| drawings.get(id))
            .map(|d| d.strokes.as_slice())
            .unwrap_or(&self.strokes)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpBlendMode {
    #[default]
    None,
    Add,
    Subtract,
    Multiply,
    Divide,
    HardLight,
}

impl GpBlendMode {
    pub fn to_render(self) -> render_gpu::gp_strokes::GpBlendMode {
        use render_gpu::gp_strokes::GpBlendMode as R;
        match self {
            GpBlendMode::None => R::Normal,
            GpBlendMode::Add => R::Add,
            GpBlendMode::Subtract => R::Subtract,
            GpBlendMode::Multiply => R::Multiply,
            GpBlendMode::Divide => R::Divide,
            GpBlendMode::HardLight => R::HardLight,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpLayerMask {
    pub layer_name: String,
    #[serde(default)]
    pub invert: bool,
    #[serde(default)]
    pub hide: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpLayerGroup {
    pub name: String,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default = "default_gp_one")]
    pub opacity: f32,
    #[serde(default)]
    pub hide: bool,
    #[serde(default)]
    pub lock: bool,
    #[serde(default)]
    pub pass_index: i32,
}

impl Default for GpLayerGroup {
    fn default() -> Self {
        Self {
            name: String::new(),
            parent: None,
            opacity: 1.0,
            hide: false,
            lock: false,
            pass_index: 0,
        }
    }
}

impl GpLayerGroup {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpLayer {
    pub name: String,
    pub frames: BTreeMap<i32, GpFrame>,
    pub opacity: f32,
    pub hide: bool,
    #[serde(default)]
    pub material: Option<String>,
    #[serde(default)]
    pub blend_mode: GpBlendMode,
    #[serde(default)]
    pub masks: Vec<GpLayerMask>,
    #[serde(default)]
    pub parent_bone: Option<String>,
    #[serde(default = "default_gp_identity16")]
    pub parent_inv: [f32; 16],
    #[serde(default)]
    pub parent_group: Option<String>,
    #[serde(default)]
    pub pass_index: i32,
    #[serde(default = "default_gp_true")]
    pub use_onion_skinning: bool,
}

impl GpLayer {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            frames: BTreeMap::new(),
            opacity: 1.0,
            hide: false,
            material: None,
            blend_mode: GpBlendMode::None,
            masks: Vec::new(),
            parent_bone: None,
            parent_inv: default_gp_identity16(),
            parent_group: None,
            pass_index: 0,
            use_onion_skinning: true,
        }
    }

    pub fn add_stroke(&mut self, frame_number: i32, stroke: GpStroke) {
        self.frames
            .entry(frame_number)
            .or_insert_with(|| GpFrame {
                frame_number,
                strokes: Vec::new(),
                props: GpLayerProps::default(),
                frame_type: GpKeyframeType::Keyframe,
                duration: 0,
                drawing_id: None,
            })
            .strokes
            .push(stroke);
    }

    pub fn set_layer_props(&mut self, frame_number: i32, props: GpLayerProps) {
        self.frames
            .entry(frame_number)
            .or_insert_with(|| GpFrame {
                frame_number,
                strokes: Vec::new(),
                props: GpLayerProps::default(),
                frame_type: GpKeyframeType::Keyframe,
                duration: 0,
                drawing_id: None,
            })
            .props = props;
    }

    pub fn layer_props_at(&self, frame: i32) -> GpLayerProps {
        if self.frames.is_empty() {
            return GpLayerProps {
                opacity: self.opacity,
                ..Default::default()
            };
        }
        if let Some(exact) = self.frames.get(&frame) {
            return exact.props;
        }
        let prev = self.frames.range(..frame).next_back();
        let next = self.frames.range((frame + 1)..).next();
        match (prev, next) {
            (Some((&pf, pf_frame)), Some((&nf, nf_frame))) => {
                let t = (frame - pf) as f64 / (nf - pf) as f64;
                lerp_layer_props(&pf_frame.props, &nf_frame.props, t)
            }
            (Some((_pf, pf_frame)), None) => pf_frame.props,
            (None, Some((_nf, nf_frame))) => nf_frame.props,
            (None, None) => GpLayerProps::default(),
        }
    }

    pub fn strokes_at(&self, frame: i32) -> &[GpStroke] {
        if self.hide {
            return &[];
        }
        match self.frames.range(..=frame).next_back() {
            Some((_, gp_frame)) => {
                if gp_frame.duration > 0
                    && frame >= gp_frame.frame_number.saturating_add(gp_frame.duration)
                {
                    return &[];
                }
                &gp_frame.strokes
            }
            None => &[],
        }
    }

    pub fn strokes_at_with_drawings<'a>(
        &'a self,
        frame: i32,
        drawings: &'a BTreeMap<String, GpDrawing>,
    ) -> &'a [GpStroke] {
        if self.hide {
            return &[];
        }
        match self.frames.range(..=frame).next_back() {
            Some((_, gp_frame)) => {
                if gp_frame.duration > 0
                    && frame >= gp_frame.frame_number.saturating_add(gp_frame.duration)
                {
                    return &[];
                }
                gp_frame.resolved_strokes(drawings)
            }
            None => &[],
        }
    }

    pub fn strokes_at_interpolated(
        &self,
        frame: i32,
        params: &geometry::grease_pencil::GpInterpolateParams,
    ) -> Vec<GpStroke> {
        self.strokes_at_interpolated_f64(frame as f64, params)
    }

    pub fn strokes_at_interpolated_f64(
        &self,
        frame: f64,
        params: &geometry::grease_pencil::GpInterpolateParams,
    ) -> Vec<GpStroke> {
        if self.hide {
            return Vec::new();
        }
        let nearest_i = frame.round() as i32;
        if (frame - nearest_i as f64).abs() < 1e-6 {
            if let Some(exact) = self.frames.get(&nearest_i) {
                return exact.strokes.clone();
            }
        }
        let floor_i = frame.floor() as i32;
        let prev = self.frames.range(..=floor_i).next_back();
        let next = self.frames.range((floor_i + 1)..).next();
        if let (Some((&pf, pf_frame)), Some((&nf, nf_frame))) = (prev, next) {
            let pair_count = pf_frame.strokes.len().min(nf_frame.strokes.len());
            if nf > pf && pair_count > 0 {
                let to_geom_data = |strokes: &[GpStroke]| -> Vec<geometry::grease_pencil::GpStrokeData> {
                    strokes
                        .iter()
                        .map(|s| {
                            let pts: Vec<geometry::core::math::Vec3> = s
                                .points
                                .iter()
                                .map(|p| geometry::core::math::Vec3::new(p.co[0] as f64, p.co[1] as f64, p.co[2] as f64))
                                .collect();
                            let handles_left = s
                                .points
                                .iter()
                                .zip(pts.iter())
                                .map(|(p, &pt)| match p.handle_left {
                                    Some(h) => geometry::core::math::Vec3::new(h[0] as f64, h[1] as f64, h[2] as f64),
                                    None => pt,
                                })
                                .collect();
                            let handles_right = s
                                .points
                                .iter()
                                .zip(pts.iter())
                                .map(|(p, &pt)| match p.handle_right {
                                    Some(h) => geometry::core::math::Vec3::new(h[0] as f64, h[1] as f64, h[2] as f64),
                                    None => pt,
                                })
                                .collect();
                            let radii = s.points.iter().map(|p| p.effective_radius() as f64).collect();
                            let colors = s
                                .points
                                .iter()
                                .map(|p| [p.color[0] as f64, p.color[1] as f64, p.color[2] as f64, p.color[3] as f64])
                                .collect();
                            geometry::grease_pencil::GpStrokeData {
                                points: pts,
                                handles_left,
                                handles_right,
                                radii,
                                colors,
                                cyclic: s.cyclic,
                            }
                        })
                        .collect()
                };
                let t = ((frame - pf as f64) / (nf - pf) as f64).clamp(0.0, 1.0);
                if let Ok(inbetweens) = geometry::grease_pencil::interpolate_strokes_between_frames(
                    &to_geom_data(&pf_frame.strokes[..pair_count]),
                    &to_geom_data(&nf_frame.strokes[..pair_count]),
                    t,
                    params,
                ) {
                    let tf = t as f32;
                    let mut out: Vec<GpStroke> = inbetweens
                        .into_iter()
                        .enumerate()
                        .map(|(si, gs)| {
                            let src_p = &pf_frame.strokes[si];
                            let src_n = &nf_frame.strokes[si];
                            let use_explicit_radius = src_p.points.iter().any(|p| p.radius > 0.0)
                                || src_n.points.iter().any(|p| p.radius > 0.0);
                            let material_index = src_p.material_index;
                            let points = gs
                                .points
                                .iter()
                                .enumerate()
                                .map(|(pi, &p)| {
                                    let interp_rad = gs.radii.get(pi).copied().unwrap_or(1.0) as f32;
                                    let c = gs.colors.get(pi).copied().unwrap_or([1.0, 1.0, 1.0, 1.0]);
                                    let pa = src_p.points.get(pi).or_else(|| src_p.points.last());
                                    let pb = src_n.points.get(pi).or_else(|| src_n.points.last());
                                    let lerp_f = |a: f32, b: f32| a + (b - a) * tf;
                                    let (pressure, radius) = if use_explicit_radius {
                                        (
                                            pa.zip(pb).map_or(1.0, |(a, b)| lerp_f(a.pressure, b.pressure)),
                                            interp_rad.max(0.0),
                                        )
                                    } else {
                                        (interp_rad.max(0.0), 0.0)
                                    };
                                    GpPoint {
                                        co: [p.x as f32, p.y as f32, p.z as f32],
                                        pressure,
                                        vertex_group_weight: pa.zip(pb).map_or(0.0, |(a, b)| lerp_f(a.vertex_group_weight, b.vertex_group_weight)),
                                        color: [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32],
                                        handle_left: gs
                                            .handles_left
                                            .get(pi)
                                            .map(|h| [h.x as f32, h.y as f32, h.z as f32]),
                                        handle_right: gs
                                            .handles_right
                                            .get(pi)
                                            .map(|h| [h.x as f32, h.y as f32, h.z as f32]),
                                        radius,
                                        aspect_ratio: pa.zip(pb).map_or(1.0, |(a, b)| lerp_f(a.aspect_ratio, b.aspect_ratio)),
                                        u_scale: pa.zip(pb).map_or(1.0, |(a, b)| lerp_f(a.u_scale, b.u_scale)),
                                        uv_rotation: pa.zip(pb).map_or(0.0, |(a, b)| lerp_f(a.uv_rotation, b.uv_rotation)),
                                        bone_indices: pa.map_or([0; 4], |a| a.bone_indices),
                                        bone_weights: pa.map_or([0.0; 4], |a| a.bone_weights),
                                        opacity: pa.zip(pb).map_or(1.0, |(a, b)| lerp_f(a.opacity, b.opacity)),
                                        delta_time: pa.zip(pb).map_or(0.0, |(a, b)| lerp_f(a.delta_time, b.delta_time)),
                                        handle_type_left: pa.map_or(GpPointHandleType::Free, |a| a.handle_type_left),
                                        handle_type_right: pa.map_or(GpPointHandleType::Free, |a| a.handle_type_right),
                                        point_fill_id: pa.and_then(|a| a.point_fill_id),
                                    }
                                })
                                .collect();
                            GpStroke {
                                points,
                                material_index,
                                cyclic: gs.cyclic,
                                ..src_p.clone()
                            }
                        })
                        .collect();
                    if pf_frame.strokes.len() > pair_count {
                        out.extend(pf_frame.strokes[pair_count..].iter().cloned());
                    }
                    return out;
                }
            }
        }
        self.strokes_at(floor_i).to_vec()
    }

    pub fn frame_range(&self) -> Option<(i32, i32)> {
        let first = self.frames.keys().next().copied();
        let last = self.frames.keys().next_back().copied();
        match (first, last) {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        }
    }

    pub fn duplicate_frames(&mut self, frames: &[i32], offset: i32) -> usize {
        let mut copied = 0usize;
        for &f in frames {
            let Some(src) = self.frames.get(&f).cloned() else {
                continue;
            };
            let target = f + offset;
            if self.frames.contains_key(&target) {
                continue;
            }
            let mut copy = src;
            copy.frame_number = target;
            self.frames.insert(target, copy);
            copied += 1;
        }
        copied
    }

    pub fn mirror_frames(&mut self, frames: &[i32]) -> usize {
        let mut count = 0usize;
        for &f in frames {
            if let Some(frame) = self.frames.get_mut(&f) {
                for stroke in &mut frame.strokes {
                    for p in &mut stroke.points {
                        p.co[0] = -p.co[0];
                        if let Some(h) = &mut p.handle_left {
                            h[0] = -h[0];
                        }
                        if let Some(h) = &mut p.handle_right {
                            h[0] = -h[0];
                        }
                    }
                }
                count += 1;
            }
        }
        count
    }

    pub fn snap_frames(&mut self, frames: &[i32], step: i32) -> usize {
        if step <= 0 {
            return 0;
        }
        let mut moved = 0usize;
        for &f in frames {
            let Some(mut frame) = self.frames.remove(&f) else {
                continue;
            };
            let target = ((f as f64 / step as f64).round() * step as f64) as i32;
            if target == f || self.frames.contains_key(&target) {
                self.frames.insert(f, frame);
                continue;
            }
            frame.frame_number = target;
            self.frames.insert(target, frame);
            moved += 1;
        }
        moved
    }

    pub fn set_frames_type(&mut self, frames: &[i32], frame_type: GpKeyframeType) -> usize {
        let mut count = 0usize;
        for &f in frames {
            if let Some(frame) = self.frames.get_mut(&f) {
                frame.frame_type = frame_type;
                count += 1;
            }
        }
        count
    }

    pub fn delete_frames(&mut self, frames: &[i32]) -> usize {
        let mut count = 0usize;
        for &f in frames {
            if self.frames.remove(&f).is_some() {
                count += 1;
            }
        }
        count
    }
}

fn lerp_component(a: f32, b: f32, t: f64) -> f32 {
    a + (b - a) * t as f32
}

fn lerp_vec3(a: &[f32; 3], b: &[f32; 3], t: f64) -> [f32; 3] {
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = lerp_component(a[i], b[i], t);
    }
    out
}

fn lerp_layer_props(a: &GpLayerProps, b: &GpLayerProps, t: f64) -> GpLayerProps {
    GpLayerProps {
        translation: lerp_vec3(&a.translation, &b.translation, t),
        rotation_deg: lerp_component(a.rotation_deg, b.rotation_deg, t),
        scale: lerp_vec3(&a.scale, &b.scale, t),
        opacity: lerp_component(a.opacity, b.opacity, t),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpMaterialPaintStyle {
    #[default]
    Solid,
    Gradient,
    Texture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpMaterialGradientType {
    #[default]
    Linear,
    Radial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpMaterialPlacementMode {
    #[default]
    PerPoint,
    Radius,
    Count,
    Density,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpTextureImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn default_gp_mix_color() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

fn default_gp_half() -> f32 {
    0.5
}

fn default_gp_tex_scale() -> [f32; 2] {
    [1.0, 1.0]
}

fn default_gp_pixel_size() -> f32 {
    100.0
}

fn default_gp_placement_count() -> u32 {
    1
}

fn default_gp_placement_density() -> f32 {
    10.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpMaterialStyle {
    #[serde(default = "default_gp_true")]
    pub show_stroke: bool,
    #[serde(default = "default_gp_true")]
    pub show_fill: bool,
    #[serde(default = "default_gp_color")]
    pub stroke_color: [f32; 4],
    #[serde(default = "default_gp_color")]
    pub fill_color: [f32; 4],
    #[serde(default = "default_gp_fill_opacity")]
    pub fill_opacity: f32,
    #[serde(default = "default_gp_one")]
    pub vertex_color_mix: f32,
    #[serde(default)]
    pub stroke_style: GpMaterialPaintStyle,
    #[serde(default)]
    pub fill_style: GpMaterialPaintStyle,
    #[serde(default)]
    pub gradient_type: GpMaterialGradientType,
    #[serde(default = "default_gp_mix_color")]
    pub mix_color: [f32; 4],
    #[serde(default = "default_gp_half")]
    pub mix_factor: f32,
    #[serde(default)]
    pub mix_stroke_factor: f32,
    #[serde(default)]
    pub gradient_start: Option<[f32; 4]>,
    #[serde(default)]
    pub gradient_end: Option<[f32; 4]>,
    #[serde(default)]
    pub texture_offset: [f32; 2],
    #[serde(default = "default_gp_tex_scale")]
    pub texture_scale: [f32; 2],
    #[serde(default)]
    pub texture_angle: f32,
    #[serde(default)]
    pub texture_clamp: bool,
    #[serde(default = "default_gp_pixel_size")]
    pub pixel_size: f32,
    #[serde(default)]
    pub placement_mode: GpMaterialPlacementMode,
    #[serde(default = "default_gp_pixel_size")]
    pub placement_radius_spacing: f32,
    #[serde(default = "default_gp_placement_count")]
    pub placement_count: u32,
    #[serde(default = "default_gp_placement_density")]
    pub placement_density: f32,
    #[serde(default)]
    pub stroke_texture: Option<GpTextureImage>,
    #[serde(default)]
    pub fill_texture: Option<GpTextureImage>,
}

impl Default for GpMaterialStyle {
    fn default() -> Self {
        Self {
            show_stroke: true,
            show_fill: true,
            stroke_color: default_gp_color(),
            fill_color: default_gp_color(),
            fill_opacity: 1.0,
            vertex_color_mix: 1.0,
            stroke_style: GpMaterialPaintStyle::Solid,
            fill_style: GpMaterialPaintStyle::Solid,
            gradient_type: GpMaterialGradientType::Linear,
            mix_color: default_gp_mix_color(),
            mix_factor: 0.5,
            mix_stroke_factor: 0.0,
            gradient_start: None,
            gradient_end: None,
            texture_offset: [0.0, 0.0],
            texture_scale: [1.0, 1.0],
            texture_angle: 0.0,
            texture_clamp: false,
            pixel_size: 100.0,
            placement_mode: GpMaterialPlacementMode::PerPoint,
            placement_radius_spacing: 100.0,
            placement_count: 1,
            placement_density: 10.0,
            stroke_texture: None,
            fill_texture: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpMotionBlurSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_gp_one")]
    pub shutter_frames: f32,
    #[serde(default = "default_gp_mb_steps")]
    pub steps: u32,
}

fn default_gp_mb_steps() -> u32 {
    3
}

impl Default for GpMotionBlurSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            shutter_frames: 1.0,
            steps: 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpOnionMode {
    #[default]
    Absolute,
    Relative,
    Selected,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpOnionSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub mode: GpOnionMode,
    #[serde(default = "default_gp_onion_count")]
    pub num_before: i32,
    #[serde(default = "default_gp_onion_count")]
    pub num_after: i32,
    #[serde(default = "default_gp_one_i32")]
    pub frame_step: i32,
    #[serde(default = "default_gp_true")]
    pub use_fade: bool,
    #[serde(default = "default_gp_true")]
    pub use_custom_colors: bool,
    pub color_before: [f32; 4],
    pub color_after: [f32; 4],
    #[serde(default)]
    pub selected_frames: Vec<i32>,
    #[serde(default)]
    pub keyframe_type_filter: Option<GpKeyframeType>,
}

fn default_gp_onion_count() -> i32 {
    1
}
fn default_gp_one_i32() -> i32 {
    1
}

impl Default for GpOnionSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: GpOnionMode::Absolute,
            num_before: 1,
            num_after: 1,
            frame_step: 1,
            use_fade: true,
            use_custom_colors: true,
            color_before: [0.2, 0.8, 0.2, 1.0],
            color_after: [0.8, 0.2, 0.2, 1.0],
            selected_frames: Vec::new(),
            keyframe_type_filter: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GreasePencilDatablock {
    pub name: String,
    pub layers: Vec<GpLayer>,
    pub materials: Vec<String>,
    #[serde(default)]
    pub material_styles: BTreeMap<String, GpMaterialStyle>,
    #[serde(default)]
    pub armature_entity: Option<String>,
    #[serde(default)]
    pub modifier_stack: GpModifierStack,
    #[serde(default)]
    pub shader_fx: fx::GpShaderFxStack,
    #[serde(default)]
    pub bone_names: Vec<String>,
    #[serde(default)]
    pub onion: GpOnionSettings,
    #[serde(default)]
    pub motion_blur: GpMotionBlurSettings,
    #[serde(default)]
    pub drawings: BTreeMap<String, GpDrawing>,
    #[serde(default)]
    pub layer_groups: Vec<GpLayerGroup>,
}

impl GreasePencilDatablock {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            layers: Vec::new(),
            materials: vec!["pencil".to_string()],
            material_styles: BTreeMap::new(),
            armature_entity: None,
            bone_names: Vec::new(),
            onion: GpOnionSettings::default(),
            motion_blur: GpMotionBlurSettings::default(),
            modifier_stack: GpModifierStack::default(),
            shader_fx: fx::GpShaderFxStack::default(),
            drawings: BTreeMap::new(),
            layer_groups: Vec::new(),
        }
    }

    pub fn add_layer(&mut self, layer: GpLayer) {
        self.layers.push(layer);
    }

    pub fn layer(&self, name: &str) -> Option<&GpLayer> {
        self.layers.iter().find(|l| l.name == name)
    }

    pub fn layer_mut(&mut self, name: &str) -> Option<&mut GpLayer> {
        self.layers.iter_mut().find(|l| l.name == name)
    }

    pub fn add_shared_drawing(&mut self, id: impl Into<String>, strokes: Vec<GpStroke>) {
        let id = id.into();
        self.drawings.insert(id.clone(), GpDrawing { id, strokes });
    }

    pub fn effective_layer_visibility_and_opacity(&self, layer_index: usize) -> (bool, f32) {
        let Some(layer) = self.layers.get(layer_index) else {
            return (false, 0.0);
        };
        let mut visible = !layer.hide;
        let mut opacity = layer.opacity.clamp(0.0, 1.0);
        let mut visited: std::collections::HashSet<&str> = std::collections::HashSet::new();
        let mut cur = layer.parent_group.as_deref();
        while let Some(group_name) = cur {
            if !visited.insert(group_name) {
                break;
            }
            let Some(group) = self.layer_groups.iter().find(|g| g.name == group_name) else {
                break;
            };
            if group.hide {
                visible = false;
            }
            opacity *= group.opacity.clamp(0.0, 1.0);
            cur = group.parent.as_deref();
        }
        (visible, opacity)
    }

    pub fn resolve_layer_strokes_at(&self, layer_index: usize, frame: i32) -> &[GpStroke] {
        let Some(layer) = self.layers.get(layer_index) else {
            return &[];
        };
        let (visible, _) = self.effective_layer_visibility_and_opacity(layer_index);
        if !visible {
            return &[];
        }
        layer.strokes_at_with_drawings(frame, &self.drawings)
    }

    pub fn strokes_at(&self, frame: i32) -> Vec<(usize, &GpStroke)> {
        let mut out = Vec::new();
        for idx in 0..self.layers.len() {
            for stroke in self.resolve_layer_strokes_at(idx, frame) {
                out.push((idx, stroke));
            }
        }
        out
    }

    pub fn frame_range(&self) -> Option<(i32, i32)> {
        let mut first: Option<i32> = None;
        let mut last: Option<i32> = None;
        for layer in &self.layers {
            if let Some((a, b)) = layer.frame_range() {
                first = Some(first.map_or(a, |f| f.min(a)));
                last = Some(last.map_or(b, |l| l.max(b)));
            }
        }
        match (first, last) {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        }
    }

    pub fn total_strokes(&self) -> usize {
        self.layers
            .iter()
            .flat_map(|l| l.frames.values())
            .map(|f| f.strokes.len())
            .sum()
    }
}

fn gp_unit_uchar(x: f32) -> i32 {
    (x.clamp(0.0, 1.0) * 255.0).round() as i32
}

pub fn gp_pack_point_data(
    rot_rad: f32,
    aspect: f32,
    softness: f32,
    miter_angle_rad: f32,
) -> i32 {
    let mut packed: i32 = 0;
    let mut asp_normalized = if aspect > 1.0 { 1.0 / aspect } else { aspect };
    if asp_normalized <= 0.0 {
        asp_normalized = 1.0;
    }
    packed |= gp_unit_uchar(asp_normalized);
    if aspect > 1.0 {
        packed |= 1 << 8;
    }
    packed |= gp_unit_uchar(rot_rad.cos()) << 9;
    if rot_rad < 0.0 {
        packed |= 1 << 17;
    }
    packed |= gp_unit_uchar(1.0 - softness) << 18;
    if miter_angle_rad <= 0.0 {
    } else if miter_angle_rad >= std::f32::consts::PI {
        packed |= 63 << 26;
    } else {
        let bits = ((miter_angle_rad / std::f32::consts::PI) * 62.0) as i32;
        packed |= bits.clamp(1, 62) << 26;
    }
    packed
}

fn gp_stroke_miter_angle_rad(stroke: &GpStroke) -> f32 {
    match stroke.corner_type {
        GpCornerType::Round => 0.0,
        GpCornerType::Bevel => std::f32::consts::PI,
        GpCornerType::Sharp => stroke.miter_angle_deg.clamp(0.0, 179.9).to_radians(),
    }
}

pub fn gp_stroke_to_render_points(
    stroke: &GpStroke,
    props: &GpLayerProps,
    style: Option<&GpMaterialStyle>,
) -> Vec<render_gpu::gp_strokes::GpPointInput> {
    use render_gpu::gp_strokes::GpPointInput;
    let n = stroke.points.len();
    let mut us = vec![0.0f32; n];
    let mut total = 0.0f32;
    for i in 1..n {
        let d = glam::Vec3::from_array(stroke.points[i].co)
            .distance(glam::Vec3::from_array(stroke.points[i - 1].co));
        total += d;
        us[i] = total;
    }
    if let Some(s) = style.filter(|st| st.stroke_style == GpMaterialPaintStyle::Texture) {
        let unit_m = (s.pixel_size.max(1.0) * 0.0022).max(1e-4);
        for u in &mut us {
            *u /= unit_m;
        }
    } else if total > 0.0 {
        for u in &mut us {
            *u /= total;
        }
    }
    let miter_rad = gp_stroke_miter_angle_rad(stroke);
    let rot = props.rotation_deg.to_radians();
    let (sin_r, cos_r) = rot.sin_cos();
    let thick_scale = ((props.scale[0].abs() + props.scale[1].abs()) * 0.5).max(0.0);
    let end_sign = if stroke.end_cap == GpCapType::Round { 1.0 } else { -1.0 };
    let start_sign = if stroke.start_cap == GpCapType::Round { 1.0 } else { -1.0 };
    stroke
        .points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let sx = p.co[0] * props.scale[0];
            let sy = p.co[1] * props.scale[1];
            let sz = p.co[2] * props.scale[2];
            let rx = sx * cos_r - sy * sin_r;
            let ry = sx * sin_r + sy * cos_r;
            let zup = [
                rx + props.translation[0],
                ry + props.translation[1],
                sz + props.translation[2],
            ];
            let yup = [zup[0], zup[2], -zup[1]];
            let radius = p.effective_radius().max(0.0) * thick_scale;
            let point_opacity = p.opacity.clamp(0.0, 1.0);
            let layer_opacity = props.opacity.clamp(0.0, 1.0);
            let color = match style {
                Some(s) => {
                    let mixf = (p.color[3] * s.vertex_color_mix).clamp(0.0, 1.0);
                    let alpha = if p.color == [0.0; 4] {
                        s.stroke_color[3] * point_opacity * layer_opacity
                    } else {
                        s.stroke_color[3] * p.color[3] * point_opacity * layer_opacity
                    };
                    [
                        s.stroke_color[0] * (1.0 - mixf) + p.color[0] * mixf,
                        s.stroke_color[1] * (1.0 - mixf) + p.color[1] * mixf,
                        s.stroke_color[2] * (1.0 - mixf) + p.color[2] * mixf,
                        alpha,
                    ]
                }
                None => [
                    p.color[0],
                    p.color[1],
                    p.color[2],
                    p.color[3] * point_opacity * layer_opacity,
                ],
            };
            GpPointInput {
                co: yup,
                thickness: end_sign * radius,
                color,
                strength: start_sign,
                packed: gp_pack_point_data(
                    p.uv_rotation,
                    p.aspect_ratio,
                    stroke.softness,
                    miter_rad,
                ),
                uv_u: us[i],
            }
        })
        .collect()
}

fn gp_style_of<'a>(
    styles: &'a BTreeMap<String, GpMaterialStyle>,
    evaluated: &'a crate::unified_scene::EvaluatedGpStroke,
) -> Option<&'a GpMaterialStyle> {
    evaluated
        .material
        .as_ref()
        .and_then(|name| styles.get(name))
}

pub fn evaluated_gp_fill_vertices(
    strokes: &[crate::unified_scene::EvaluatedGpStroke],
    styles: &BTreeMap<String, GpMaterialStyle>,
    onion_settings: &BTreeMap<String, GpOnionSettings>,
) -> Vec<render_gpu::gp_strokes::GpFillVertex> {
    use render_gpu::gp_strokes::{
        gp_fill_vertex_soup_styled, GpFillVertex, GP_FILL_HOLDOUT, GP_FILL_ORDER3D,
        GP_FILL_STYLE_GRADIENT_LINEAR, GP_FILL_STYLE_GRADIENT_RADIAL, GP_FILL_STYLE_SOLID,
        GP_FILL_STYLE_TEXTURE, GP_FILL_TEX_CLAMP, GP_FILL_USE_LIGHTS,
    };
    let mut inputs: Vec<geometry::grease_pencil::GpFillCurveInput> = Vec::new();
    let mut first_by_fill_id: std::collections::BTreeMap<i32, usize> =
        std::collections::BTreeMap::new();
    let mut singleton_indices: Vec<usize> = Vec::new();
    let mut points_by_stroke: std::collections::BTreeMap<usize, Vec<[f32; 3]>> =
        std::collections::BTreeMap::new();
    for (si, evaluated) in strokes.iter().enumerate() {
        let stroke = &evaluated.stroke;
        if !stroke.cyclic || stroke.fill_opacity <= 0.0 {
            continue;
        }
        let style = gp_style_of(styles, evaluated);
        if style.is_some_and(|s| !s.show_fill) {
            continue;
        }
        let render_points = gp_stroke_to_render_points(stroke, &evaluated.props, style);
        let points: Vec<geometry::core::math::Vec3> = render_points
            .iter()
            .map(|p| {
                geometry::core::math::Vec3::new(
                    p.co[0] as f64,
                    p.co[1] as f64,
                    p.co[2] as f64,
                )
            })
            .collect();
        if points.len() < 3 {
            continue;
        }
        points_by_stroke.insert(
            si,
            render_points.iter().map(|p| p.co).collect(),
        );
        if stroke.fill_id < 0 {
            singleton_indices.push(si);
        } else {
            first_by_fill_id.entry(stroke.fill_id).or_insert(si);
        }
        inputs.push(geometry::grease_pencil::GpFillCurveInput {
            points,
            fill_id: stroke.fill_id,
        });
    }
    let meshes = geometry::grease_pencil::triangulate_fill_groups(&inputs);
    let mut singleton_cursor = 0usize;
    let mut out: Vec<GpFillVertex> = Vec::new();
    for mesh in &meshes {
        let si = if mesh.fill_id < 0 {
            let idx = singleton_indices.get(singleton_cursor).copied();
            singleton_cursor += 1;
            let Some(i) = idx else { continue; };
            i
        } else {
            let Some(&i) = first_by_fill_id.get(&mesh.fill_id) else {
                continue;
            };
            i
        };
        let evaluated = &strokes[si];
        let stroke = &evaluated.stroke;
        let style = gp_style_of(styles, evaluated);
        let mut flags = 0u32;
        if stroke.use_lights {
            flags |= GP_FILL_USE_LIGHTS;
        }
        if stroke.depth_order_3d {
            flags |= GP_FILL_ORDER3D;
        }
        if stroke.holdout {
            flags |= GP_FILL_HOLDOUT;
        }
        if style.is_some_and(|s| s.texture_clamp) {
            flags |= GP_FILL_TEX_CLAMP;
        }
        let mut color = match style {
            Some(s) => [
                s.fill_color[0],
                s.fill_color[1],
                s.fill_color[2],
                (s.fill_color[3]
                    * s.fill_opacity
                    * stroke.fill_opacity
                    * evaluated.props.opacity.clamp(0.0, 1.0))
                    .clamp(0.0, 1.0),
            ],
            None => [
                stroke.fill_color[0],
                stroke.fill_color[1],
                stroke.fill_color[2],
                (stroke.fill_color[3]
                    * stroke.fill_opacity
                    * evaluated.props.opacity.clamp(0.0, 1.0))
                    .clamp(0.0, 1.0),
            ],
        };
        if evaluated.onion_fade.is_some() || evaluated.alpha_scale < 1.0 {
            let fade = evaluated.onion_fade.unwrap_or(1.0);
            color[3] = (color[3] * fade * evaluated.alpha_scale).clamp(0.0, 1.0);
            if evaluated.onion_fade.is_some() {
                if let Some(o) = onion_settings.get(&evaluated.datablock) {
                    if o.use_custom_colors {
                        let tint = if evaluated.onion_before {
                            o.color_before
                        } else {
                            o.color_after
                        };
                        let m = if (fade - 1.0).abs() < 1e-4 { 0.5 } else { (1.0 - fade) * 0.7 };
                        for c in 0..3 {
                            color[c] = color[c] * (1.0 - m) + tint[c] * m;
                        }
                    }
                }
            }
        }
        let soup_vertices: Vec<[f32; 3]> = mesh
            .vertices
            .iter()
            .map(|v| [v.x as f32, v.y as f32, v.z as f32])
            .collect();
        let (fill_style_code, mix_factor, mix_color, grad_end, uvs) = match style {
            Some(s) if s.fill_style != GpMaterialPaintStyle::Solid => {
                let fstyle = match s.fill_style {
                    GpMaterialPaintStyle::Gradient => match s.gradient_type {
                        GpMaterialGradientType::Linear => GP_FILL_STYLE_GRADIENT_LINEAR,
                        GpMaterialGradientType::Radial => GP_FILL_STYLE_GRADIENT_RADIAL,
                    },
                    GpMaterialPaintStyle::Texture => GP_FILL_STYLE_TEXTURE,
                    GpMaterialPaintStyle::Solid => GP_FILL_STYLE_SOLID,
                };
                let origin = points_by_stroke
                    .get(&si)
                    .and_then(|pts| pts.first().copied())
                    .or_else(|| soup_vertices.first().copied())
                    .unwrap_or([0.0; 3]);
                let mut normal = glam::Vec3::ZERO;
                if let Some(pts) = points_by_stroke.get(&si) {
                    for i in 0..pts.len() {
                        let a = glam::Vec3::from_array(pts[i]);
                        let b = glam::Vec3::from_array(pts[(i + 1) % pts.len()]);
                        normal += a.cross(b);
                    }
                }
                if normal.length_squared() < 1e-10 {
                    normal = glam::Vec3::Z;
                } else {
                    normal = normal.normalize();
                }
                let mut u_axis = glam::Vec3::Y.cross(normal);
                if u_axis.length_squared() < 1e-8 {
                    u_axis = glam::Vec3::X;
                } else {
                    u_axis = u_axis.normalize();
                }
                let v_axis = normal.cross(u_axis).normalize_or(glam::Vec3::Y);
                let orig_v = glam::Vec3::from_array(origin);
                let (sin_a, cos_a) = s.texture_angle.sin_cos();
                let inv_sx = if s.texture_scale[0].abs() > 1e-6 {
                    1.0 / s.texture_scale[0]
                } else {
                    1.0
                };
                let inv_sy = if s.texture_scale[1].abs() > 1e-6 {
                    1.0 / s.texture_scale[1]
                } else {
                    1.0
                };
                let uvs: Vec<[f32; 2]> = soup_vertices
                    .iter()
                    .map(|p| {
                        let d = glam::Vec3::from_array(*p) - orig_v;
                        let px = d.dot(u_axis);
                        let py = d.dot(v_axis);
                        let rx = px * cos_a - py * sin_a;
                        let ry = px * sin_a + py * cos_a;
                        let sx = (rx + s.texture_offset[0]) * inv_sx;
                        let sy = (ry + s.texture_offset[1]) * inv_sy;
                        if fstyle == GP_FILL_STYLE_GRADIENT_RADIAL {
                            [sx, sy]
                        } else if fstyle == GP_FILL_STYLE_TEXTURE {
                            [sx + 0.5, 1.0 - (sy + 0.5)]
                        } else {
                            [sx + 0.5, sy + 0.5]
                        }
                    })
                    .collect();
                let mut g0 = s.gradient_start.unwrap_or(s.fill_color);
                let mut g1 = s.gradient_end.unwrap_or(s.mix_color);
                let alpha_mul =
                    s.fill_opacity * stroke.fill_opacity * evaluated.props.opacity.clamp(0.0, 1.0);
                g0[3] = (g0[3] * alpha_mul).clamp(0.0, 1.0);
                g1[3] = (g1[3] * alpha_mul).clamp(0.0, 1.0);
                (fstyle, s.mix_factor.clamp(0.0, 1.0), g0, g1, uvs)
            }
            _ => (GP_FILL_STYLE_SOLID, 0.0, [0.0; 4], [1.0; 4], Vec::new()),
        };
        out.extend(gp_fill_vertex_soup_styled(
            &soup_vertices,
            &mesh.triangles,
            &uvs,
            color,
            flags,
            fill_style_code,
            mix_factor,
            mix_color,
            grad_end,
        ));
    }
    out
}

fn gp_apply_onion_tint(
    part: &mut [render_gpu::gp_strokes::GpStrokeSegmentData],
    evaluated: &crate::unified_scene::EvaluatedGpStroke,
    onion_settings: &BTreeMap<String, GpOnionSettings>,
) {
    let fade = evaluated.onion_fade.unwrap_or(1.0) * evaluated.alpha_scale;
    let tint = if evaluated.onion_fade.is_some() {
        onion_settings
            .get(&evaluated.datablock)
            .filter(|o| o.use_custom_colors)
            .map(|o| {
                if evaluated.onion_before {
                    o.color_before
                } else {
                    o.color_after
                }
            })
    } else {
        None
    };
    for seg in part.iter_mut() {
        for col in [&mut seg.col1, &mut seg.col2] {
            col[3] = (col[3] * fade).clamp(0.0, 1.0);
            if let Some(t) = tint {
                let m = if (fade - 1.0).abs() < 1e-4 { 0.5 } else { (1.0 - fade) * 0.7 };
                for c in 0..3 {
                    col[c] = col[c] * (1.0 - m) + t[c] * m;
                }
            }
        }
    }
}

mod ops;
pub use self::ops::*;

#[cfg(test)]
mod tests;
