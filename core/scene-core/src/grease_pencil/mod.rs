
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

pub fn evaluated_gp_segments(
    strokes: &[crate::unified_scene::EvaluatedGpStroke],
    styles: &BTreeMap<String, GpMaterialStyle>,
    onion_settings: &BTreeMap<String, GpOnionSettings>,
) -> Vec<render_gpu::gp_strokes::GpStrokeSegmentData> {
    let mut out = Vec::new();
    for evaluated in strokes {
        if evaluated.stroke.hide_stroke || evaluated.stroke.is_fill_guide {
            continue;
        }
        let style = gp_style_of(styles, evaluated);
        if style.is_some_and(|s| !s.show_stroke) {
            continue;
        }
        let stroke = &evaluated.stroke;
        let alignment_bits = match stroke.alignment {
            GpStrokeAlignment::Line => 0,
            GpStrokeAlignment::Stroke => render_gpu::gp_strokes::GP_STROKE_ALIGNMENT_STROKE,
            GpStrokeAlignment::Object => render_gpu::gp_strokes::GP_STROKE_ALIGNMENT_OBJECT,
            GpStrokeAlignment::Fixed => render_gpu::gp_strokes::GP_STROKE_ALIGNMENT_FIXED,
        };
        let is_textured_stroke = style.is_some_and(|s| s.stroke_style == GpMaterialPaintStyle::Texture);
        let tex_mix_bits = style.map_or(0, |s| s.mix_stroke_factor.clamp(0.0, 1.0).to_bits());
        let apply_common_flags = |part: &mut [render_gpu::gp_strokes::GpStrokeSegmentData]| {
            for seg in part.iter_mut() {
                if stroke.holdout {
                    seg.flags |= render_gpu::gp_strokes::GP_STROKE_HOLDOUT;
                }
                if stroke.depth_order_3d {
                    seg.flags |= render_gpu::gp_strokes::GP_STROKE_ORDER3D;
                }
                if stroke.use_lights {
                    seg.flags |= render_gpu::gp_strokes::GP_STROKE_USE_LIGHTS;
                }
                if is_textured_stroke {
                    seg.flags |= render_gpu::gp_strokes::GP_STROKE_TEXTURE;
                    seg._pad[0] = tex_mix_bits;
                }
            }
        };
        if alignment_bits != 0 || stroke.points.len() == 1 {
            let placed_stroke;
            let dot_source = if alignment_bits != 0 {
                if let Some(st_style) = style.filter(|s| s.placement_mode != GpMaterialPlacementMode::PerPoint) {
                    placed_stroke = gp_sample_dot_placement(stroke, st_style);
                    &placed_stroke
                } else {
                    stroke
                }
            } else {
                stroke
            };
            let points = gp_stroke_to_render_points(dot_source, &evaluated.props, style);
            let (align, square) = if alignment_bits != 0 {
                (alignment_bits, !stroke.dots)
            } else {
                (render_gpu::gp_strokes::GP_STROKE_ALIGNMENT_FIXED, false)
            };
            let mut part = render_gpu::gp_strokes::gp_dot_segments(
                &points,
                dot_source.cyclic,
                align,
                square,
            );
            apply_common_flags(&mut part);
            gp_apply_onion_tint(&mut part, evaluated, onion_settings);
            out.extend(part);
        } else {
            let points = gp_stroke_to_render_points(stroke, &evaluated.props, style);
            let mut part = render_gpu::gp_strokes::gp_stroke_segments(
                &points,
                stroke.cyclic,
                0,
            );
            if is_textured_stroke && stroke.cyclic && stroke.points.len() >= 2 {
                if let (Some(last_seg), Some(s)) = (part.last_mut(), style) {
                    let closing_len = glam::Vec3::from_array(stroke.points.last().unwrap().co)
                        .distance(glam::Vec3::from_array(stroke.points[0].co));
                    let unit_m = (s.pixel_size.max(1.0) * 0.0022).max(1e-4);
                    last_seg.uv_u[1] = last_seg.uv_u[0] + (closing_len / unit_m);
                }
            }
            apply_common_flags(&mut part);
            gp_apply_onion_tint(&mut part, evaluated, onion_settings);
            out.extend(part);
        }
    }
    out
}

fn gp_sample_dot_placement(stroke: &GpStroke, style: &GpMaterialStyle) -> GpStroke {
    let n = stroke.points.len();
    if n < 2 {
        return stroke.clone();
    }
    let seg_count = if stroke.cyclic { n } else { n - 1 };
    if style.placement_mode == GpMaterialPlacementMode::Radius {
        let spacing_scale = style.placement_radius_spacing.max(1.0) / 100.0;
        let mut out_pts: Vec<GpPoint> = Vec::with_capacity(n * 2);
        let mut next_d = 0.0f32;
        let mut acc_d = 0.0f32;
        for i in 0..seg_count {
            let a = &stroke.points[i];
            let b = &stroke.points[(i + 1) % n];
            let seg_len = glam::Vec3::from_array(a.co).distance(glam::Vec3::from_array(b.co));
            if seg_len <= 1e-6 {
                continue;
            }
            let r_avg = (0.5 * (a.effective_radius() + b.effective_radius())).max(1e-4);
            let spacing = (2.0 * r_avg * spacing_scale).max(1e-4);
            while next_d <= acc_d + seg_len + 1e-5 {
                let t = ((next_d - acc_d) / seg_len).clamp(0.0, 1.0);
                out_pts.push(gp_lerp_gp_point(a, b, t));
                next_d += spacing;
            }
            acc_d += seg_len;
        }
        if out_pts.is_empty() {
            out_pts.push(stroke.points[0]);
        }
        let mut out = stroke.clone();
        out.points = out_pts;
        return out;
    }

    let mut out_pts: Vec<GpPoint> = Vec::with_capacity(n * 2);
    for i in 0..seg_count {
        let a = &stroke.points[i];
        let b = &stroke.points[(i + 1) % n];
        let seg_len = glam::Vec3::from_array(a.co).distance(glam::Vec3::from_array(b.co));
        out_pts.push(*a);
        if seg_len <= 1e-6 {
            continue;
        }
        let steps: usize = match style.placement_mode {
            GpMaterialPlacementMode::PerPoint | GpMaterialPlacementMode::Radius => 1,
            GpMaterialPlacementMode::Count => style.placement_count.max(1) as usize,
            GpMaterialPlacementMode::Density => {
                (seg_len * style.placement_density.max(0.01)).floor().max(1.0) as usize
            }
        };
        for k in 1..steps {
            let t = (k as f32) / (steps as f32);
            out_pts.push(gp_lerp_gp_point(a, b, t));
        }
    }
    if !stroke.cyclic {
        out_pts.push(*stroke.points.last().unwrap());
    }
    let mut out = stroke.clone();
    out.points = out_pts;
    out
}

pub fn gp_pointer_ray(
    camera: &render_gpu::Camera3D,
    aspect: f32,
    ndc: [f32; 2],
) -> (geometry::core::math::Vec3, geometry::core::math::Vec3) {
    let inv = camera.view_proj(aspect).inverse();
    let unproject = |z: f32| {
        let v = inv * glam::Vec4::new(ndc[0], ndc[1], z, 1.0);
        glam::Vec3::new(v.x / v.w, v.y / v.w, v.z / v.w)
    };
    let p0 = unproject(0.0);
    let p1 = unproject(1.0);
    let to_g = |v: glam::Vec3| geometry::core::math::Vec3::new(v.x as f64, v.y as f64, v.z as f64);
    (to_g(camera.eye), to_g(p1 - p0))
}

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
pub fn gp_canvas_point_for_camera(
    camera: &render_gpu::Camera3D,
    aspect: f32,
    ndc: [f32; 2],
    mode: geometry::grease_pencil::GpCanvasMode,
    plane: geometry::grease_pencil::GpCanvasPlane,
    cursor: [f32; 3],
    triangles: &[[f32; 3]],
    stroke_points: &[Vec<[f32; 3]>],
    tolerance: f64,
    surface_offset: f64,
) -> Option<([f32; 3], [f32; 3])> {
    use geometry::core::math::Vec3 as GVec3;
    let (origin, dir) = gp_pointer_ray(camera, aspect, ndc);
    let forward = GVec3::new(
        (camera.target.x - camera.eye.x) as f64,
        (camera.target.y - camera.eye.y) as f64,
        (camera.target.z - camera.eye.z) as f64,
    );
    let to_g = |c: [f32; 3]| GVec3::new(c[0] as f64, c[1] as f64, c[2] as f64);
    let tris: Vec<GVec3> = triangles.iter().map(|c| to_g(*c)).collect();
    let lines: Vec<Vec<GVec3>> = stroke_points
        .iter()
        .map(|l| l.iter().map(|c| to_g(*c)).collect())
        .collect();
    geometry::grease_pencil::gp_canvas_project(
        mode,
        plane,
        origin,
        dir,
        forward,
        to_g(cursor),
        &tris,
        &lines,
        tolerance,
        surface_offset,
    )
    .map(|(p, n)| {
        (
            [p.x as f32, p.y as f32, p.z as f32],
            [n.x as f32, n.y as f32, n.z as f32],
        )
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpSimplifyModeDb {
    #[default]
    Adaptive,
    Fixed { step_exp: u32 },
    Sample { spacing: f32 },
    Merge { distance: f32 },
}

pub fn gp_envelope_deform_blender(stroke: &GpStroke, spread: i32) -> GpStroke {
    let n = stroke.points.len();
    if n < 3 || spread < 1 {
        return stroke.clone();
    }
    let plane_n = {
        let mut pn = glam::Vec3::ZERO;
        for i in 0..n {
            let a = glam::Vec3::from_array(stroke.points[i].co);
            let b = glam::Vec3::from_array(stroke.points[(i + 1) % n].co);
            pn += a.cross(b);
        }
        if pn.length_squared() < 1e-12 {
            glam::Vec3::new(0.0, -1.0, 0.0)
        } else {
            pn.normalize()
        }
    };
    let mut normals = vec![glam::Vec3::Z; n];
    for i in 0..n {
        let prev = if i > 0 {
            glam::Vec3::from_array(stroke.points[i - 1].co)
        } else {
            glam::Vec3::from_array(stroke.points[0].co)
        };
        let curr = glam::Vec3::from_array(stroke.points[i].co);
        let next = if i + 1 < n {
            glam::Vec3::from_array(stroke.points[i + 1].co)
        } else {
            glam::Vec3::from_array(stroke.points[n - 1].co)
        };
        let t0 = (curr - prev).normalize_or_zero();
        let t1 = (next - curr).normalize_or_zero();
        let mut ni = (t0 + t1).normalize_or_zero();
        if ni.length_squared() < 1e-10 {
            ni = t1;
        }
        let mut miter = ni.cross(plane_n);
        if miter.length_squared() < 1e-10 {
            miter = ni.cross(glam::Vec3::Y);
        }
        normals[i] = miter.normalize_or(glam::Vec3::Z);
    }
    let mut best_t = vec![0.0f32; n];
    let mut best_dir = vec![glam::Vec3::ZERO; n];
    let sp = spread as isize;
    for s in -sp..(n as isize) {
        let a = s.max(0) as usize;
        let b = (s + sp + 1).min((n - 1) as isize) as usize;
        if b < a + 2 {
            continue;
        }
        let pa = glam::Vec3::from_array(stroke.points[a].co);
        let pb = glam::Vec3::from_array(stroke.points[b].co);
        let chord = pb - pa;
        if chord.length_squared() < 1e-12 {
            continue;
        }
        let chord_dir = chord.normalize();
        let chord_n = chord_dir.cross(plane_n).normalize_or(glam::Vec3::Z);
        for i in (a + 1)..b {
            let pi = glam::Vec3::from_array(stroke.points[i].co);
            let sdist = (pi - pa).dot(chord_n);
            let dir = if sdist >= 0.0 {
                if normals[i].dot(chord_n) <= 0.0 { normals[i] } else { -normals[i] }
            } else {
                if normals[i].dot(chord_n) >= 0.0 { normals[i] } else { -normals[i] }
            };
            let denom = 1.0 + dir.dot(chord_n).abs();
            let t = sdist.abs() / denom.max(1e-6);
            if t > best_t[i] {
                best_t[i] = t;
                best_dir[i] = dir;
            }
        }
    }
    let mut out = stroke.clone();
    for i in 1..(n - 1) {
        let t = best_t[i];
        if t > 0.0 {
            let p = glam::Vec3::from_array(out.points[i].co) + best_dir[i] * t;
            out.points[i].co = p.to_array();
            let r_base = out.points[i].effective_radius();
            out.points[i].radius = r_base + t;
            out.points[i].pressure = 1.0;
        }
    }
    out
}

pub fn gp_envelope_stroke_v2(
    stroke: &GpStroke,
    amplitude: f32,
    deform: bool,
    segments: bool,
) -> GpStroke {
    let c = stroke_centroid(stroke);
    let n = stroke.points.len().max(1);
    let mut out = stroke.clone();
    for (i, p) in out.points.iter_mut().enumerate() {
        let u = i as f32 / (n - 1).max(1) as f32;
        let scale = 1.0 + amplitude * (std::f32::consts::PI * u).sin();
        if deform {
            p.co = [
                c[0] + (p.co[0] - c[0]) * scale,
                c[1] + (p.co[1] - c[1]) * scale,
                c[2] + (p.co[2] - c[2]) * scale,
            ];
        }
        if segments {
            p.pressure *= scale;
            p.radius *= scale;
        }
    }
    out
}

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
pub fn gp_smooth_stroke_v2(
    stroke: &GpStroke,
    iterations: usize,
    position: bool,
    radius_channel: bool,
    color_channel: bool,
    keep_shape: bool,
    smooth_ends: bool,
) -> GpStroke {
    let mut out = stroke.clone();
    let n = out.points.len();
    if n < 2 || iterations == 0 {
        return out;
    }
    let blend = if keep_shape { 0.5 } else { 1.0 };
    for _ in 0..iterations {
        let src = out.points.clone();
        for i in 0..n {
            let is_end = i == 0 || i + 1 == n;
            let mut co_sum = glam::Vec3::ZERO;
            let mut rad_sum = 0.0f32;
            let mut col_sum = [0.0f32; 4];
            let mut cnt = 0.0f32;
            if i > 0 {
                co_sum += glam::Vec3::from_array(src[i - 1].co);
                rad_sum += src[i - 1].pressure;
                for c in 0..4 {
                    col_sum[c] += src[i - 1].color[c];
                }
                cnt += 1.0;
            }
            if i + 1 < n {
                co_sum += glam::Vec3::from_array(src[i + 1].co);
                rad_sum += src[i + 1].pressure;
                for c in 0..4 {
                    col_sum[c] += src[i + 1].color[c];
                }
                cnt += 1.0;
            }
            if cnt == 0.0 {
                continue;
            }
            if position && (smooth_ends || !is_end) {
                let avg = co_sum / cnt;
                let cur = glam::Vec3::from_array(src[i].co);
                out.points[i].co = (cur + (avg - cur) * blend).to_array();
            }
            if radius_channel && (smooth_ends || !is_end) {
                let avg = rad_sum / cnt;
                out.points[i].pressure += (avg - src[i].pressure) * blend;
                if src[i].radius > 0.0 {
                    let r_prev = if i > 0 { src[i - 1].radius.max(0.0) } else { 0.0 };
                    let r_next = if i + 1 < n { src[i + 1].radius.max(0.0) } else { 0.0 };
                    let r_cnt = (if i > 0 && src[i - 1].radius > 0.0 { 1.0 } else { 0.0 })
                        + (if i + 1 < n && src[i + 1].radius > 0.0 { 1.0 } else { 0.0 });
                    if r_cnt > 0.0 {
                        let r_avg = (r_prev + r_next) / r_cnt;
                        out.points[i].radius = (src[i].radius + (r_avg - src[i].radius) * blend).max(0.0);
                    }
                }
            }
            if color_channel && (smooth_ends || !is_end) {
                for c in 0..4 {
                    let avg = col_sum[c] / cnt;
                    out.points[i].color[c] += (avg - src[i].color[c]) * blend;
                }
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpShrinkwrapModeDb {
    #[default]
    NearestSurface,
    NearestVertex,
}

pub fn gp_shrinkwrap_mode(
    stroke: &GpStroke,
    target: &geometry::core::mesh::PolyMesh,
    mode: GpShrinkwrapModeDb,
) -> GpStroke {
    gp_shrinkwrap_with_offset(stroke, target, mode, 0.0)
}

pub fn gp_shrinkwrap_with_offset(
    stroke: &GpStroke,
    target: &geometry::core::mesh::PolyMesh,
    mode: GpShrinkwrapModeDb,
    offset: f32,
) -> GpStroke {
    let mut out = match mode {
        GpShrinkwrapModeDb::NearestSurface => gp_shrinkwrap(stroke, target),
        GpShrinkwrapModeDb::NearestVertex => {
            let mut out = stroke.clone();
            for p in &mut out.points {
                let mut best: Option<(f32, [f32; 3])> = None;
                for v in &target.verts {
                    let c = [v.x as f32, v.y as f32, v.z as f32];
                    let d = glam::Vec3::from_array(p.co).distance_squared(glam::Vec3::from_array(c));
                    if best.as_ref().is_none_or(|(bd, _)| d < *bd) {
                        best = Some((d, c));
                    }
                }
                if let Some((_, c)) = best {
                    p.co = c;
                }
            }
            out
        }
    };
    if offset.abs() > 1e-6 {
        for (p, orig) in out.points.iter_mut().zip(stroke.points.iter()) {
            let hit = glam::Vec3::from_array(p.co);
            let dir = (glam::Vec3::from_array(orig.co) - hit).normalize_or_zero();
            if dir.length_squared() > 0.5 {
                p.co = (hit + dir * offset).to_array();
            }
        }
    }
    out
}

fn gp_write_weight_channel(
    stroke: &mut GpStroke,
    bone_names: &mut Vec<String>,
    group: &str,
    values: &[f32],
    multiply: bool,
) {
    let idx = match bone_names.iter().position(|n| n == group) {
        Some(i) => i as u16,
        None => {
            bone_names.push(group.to_string());
            (bone_names.len() - 1) as u16
        }
    };
    for (i, p) in stroke.points.iter_mut().enumerate() {
        let Some(&v) = values.get(i) else { continue };
        let mut slot = p.bone_indices.iter().position(|&bi| bi == idx);
        if slot.is_none() {
            slot = p
                .bone_weights
                .iter()
                .position(|w| *w <= 0.0)
                .or_else(|| {
                    p.bone_weights
                        .iter()
                        .enumerate()
                        .min_by(|a, b| a.1.total_cmp(b.1))
                        .map(|(k, _)| k)
                });
        }
        if let Some(k) = slot {
            p.bone_indices[k] = idx;
            p.bone_weights[k] = if multiply {
                p.bone_weights[k] * v
            } else {
                v
            };
        }
    }
}

pub fn gp_weight_angle_channel(
    stroke: &GpStroke,
    bone_names: &mut Vec<String>,
    group: &str,
    power: f32,
    invert: bool,
    multiply: bool,
) -> GpStroke {
    let mut out = stroke.clone();
    let n = out.points.len();
    if n < 3 {
        return out;
    }
    let mut values = vec![0.0f32; n];
    for i in 0..n {
        let a = glam::Vec3::from_array(stroke.points[i.saturating_sub(1)].co);
        let b = glam::Vec3::from_array(stroke.points[i].co);
        let c = glam::Vec3::from_array(stroke.points[(i + 1).min(n - 1)].co);
        let v1 = b - a;
        let v2 = c - b;
        let bend = if v1.length_squared() < 1e-12 || v2.length_squared() < 1e-12 {
            0.0
        } else {
            v1.normalize().dot(v2.normalize()).clamp(-1.0, 1.0).acos() / std::f32::consts::PI
        };
        let base = (1.0 - bend).powf(power.max(0.0));
        values[i] = if invert { 1.0 - base } else { base };
    }
    gp_write_weight_channel(&mut out, bone_names, group, &values, multiply);
    out
}

pub fn gp_weight_proximity_channel(
    stroke: &GpStroke,
    bone_names: &mut Vec<String>,
    group: &str,
    center: [f32; 3],
    radius: f32,
    invert: bool,
    multiply: bool,
) -> GpStroke {
    let mut out = stroke.clone();
    if !(radius > 0.0) {
        return out;
    }
    let values: Vec<f32> = stroke
        .points
        .iter()
        .map(|p| {
            let d = glam::Vec3::from_array(p.co).distance(glam::Vec3::from_array(center));
            let w = if d >= radius {
                0.0
            } else {
                0.5 * (1.0 + (std::f32::consts::PI * d / radius).cos())
            };
            if invert { 1.0 - w } else { w }
        })
        .collect();
    gp_write_weight_channel(&mut out, bone_names, group, &values, multiply);
    out
}

pub fn gp_simplify_stroke(stroke: &GpStroke, tolerance: f32) -> GpStroke {
    let pts = &stroke.points;
    if pts.len() <= 2 || !(tolerance > 0.0) {
        return stroke.clone();
    }
    let coord = |i: usize| -> (f64, f64, f64) {
        let c = pts[i].co;
        (c[0] as f64, c[1] as f64, c[2] as f64)
    };
    let dist = |p: (f64, f64, f64), a: (f64, f64, f64), b: (f64, f64, f64)| -> f64 {
        let ab = (b.0 - a.0, b.1 - a.1, b.2 - a.2);
        let ap = (p.0 - a.0, p.1 - a.1, p.2 - a.2);
        let len2 = ab.0 * ab.0 + ab.1 * ab.1 + ab.2 * ab.2;
        if len2 <= 1e-24 {
            return (ap.0 * ap.0 + ap.1 * ap.1 + ap.2 * ap.2).sqrt();
        }
        let t = ((ap.0 * ab.0 + ap.1 * ab.1 + ap.2 * ab.2) / len2).clamp(0.0, 1.0);
        let dx = ap.0 - ab.0 * t;
        let dy = ap.1 - ab.1 * t;
        let dz = ap.2 - ab.2 * t;
        (dx * dx + dy * dy + dz * dz).sqrt()
    };
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((start, end)) = stack.pop() {
        if end <= start + 1 {
            continue;
        }
        let (a, b) = (coord(start), coord(end));
        let mut max_d = -1.0f64;
        let mut max_i = start;
        for i in (start + 1)..end {
            let d = dist(coord(i), a, b);
            if d > max_d {
                max_d = d;
                max_i = i;
            }
        }
        if max_d > tolerance as f64 {
            keep[max_i] = true;
            stack.push((start, max_i));
            stack.push((max_i, end));
        }
    }
    GpStroke {
        points: pts
            .iter()
            .zip(keep.iter())
            .filter(|(_, k)| **k)
            .map(|(p, _)| *p)
            .collect(),
        material_index: stroke.material_index,
        cyclic: stroke.cyclic,
        ..stroke.clone()
    }
}

pub fn gp_thickness(stroke: &GpStroke, factor: f32) -> GpStroke {
    let mut out = stroke.clone();
    let f = factor.max(0.0);
    for p in &mut out.points {
        p.pressure = (p.pressure * f).max(0.0);
        if p.radius > 0.0 {
            p.radius = (p.radius * f).max(0.0);
        }
    }
    out
}

pub fn gp_time_offset(layer: &mut GpLayer, frame_shift: i32) {
    if frame_shift == 0 {
        return;
    }
    let shifted: std::collections::BTreeMap<i32, GpFrame> = layer
        .frames
        .iter()
        .map(|(f, frame)| {
            (
                f + frame_shift,
                GpFrame {
                    frame_number: f + frame_shift,
                    strokes: frame.strokes.clone(),
                    props: frame.props,
                    frame_type: frame.frame_type,
                    duration: frame.duration,
                    drawing_id: frame.drawing_id.clone(),
                },
            )
        })
        .collect();
    layer.frames = shifted;
}

pub fn gp_length_trim(stroke: &GpStroke, max_length: f32) -> GpStroke {
    if !(max_length > 0.0) || stroke.points.len() < 2 {
        return stroke.clone();
    }
    let mut out: Vec<GpPoint> = vec![stroke.points[0]];
    let mut traveled = 0.0f32;
    for w in stroke.points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let dx = b.co[0] - a.co[0];
        let dy = b.co[1] - a.co[1];
        let dz = b.co[2] - a.co[2];
        let seg = (dx * dx + dy * dy + dz * dz).sqrt();
        if traveled + seg >= max_length {
            let t = if seg > 0.0 { (max_length - traveled) / seg } else { 0.0 };
            out.push(GpPoint {
                co: [
                    a.co[0] + dx * t,
                    a.co[1] + dy * t,
                    a.co[2] + dz * t,
                ],
                pressure: a.pressure + (b.pressure - a.pressure) * t,
                vertex_group_weight: a.vertex_group_weight
                    + (b.vertex_group_weight - a.vertex_group_weight) * t,
                color: [
                    a.color[0] + (b.color[0] - a.color[0]) * t,
                    a.color[1] + (b.color[1] - a.color[1]) * t,
                    a.color[2] + (b.color[2] - a.color[2]) * t,
                    a.color[3] + (b.color[3] - a.color[3]) * t,
                ],
                handle_left: lerp_gp_opt3(a.handle_left, b.handle_left, t),
                handle_right: lerp_gp_opt3(a.handle_right, b.handle_right, t),
                radius: a.radius + (b.radius - a.radius) * t,
                aspect_ratio: a.aspect_ratio + (b.aspect_ratio - a.aspect_ratio) * t,
                u_scale: a.u_scale + (b.u_scale - a.u_scale) * t,
                uv_rotation: a.uv_rotation + (b.uv_rotation - a.uv_rotation) * t,
                opacity: a.opacity + (b.opacity - a.opacity) * t,
                delta_time: a.delta_time + (b.delta_time - a.delta_time) * t,
                ..a
            });
            break;
        }
        traveled += seg;
        out.push(b);
    }
    GpStroke {
        points: out,
        material_index: stroke.material_index,
        cyclic: stroke.cyclic,
        ..stroke.clone()
    }
}

pub fn gp_smooth_stroke(stroke: &GpStroke, iterations: usize) -> GpStroke {
    if stroke.points.len() < 3 || iterations == 0 {
        return stroke.clone();
    }
    let lerp_point = |a: &GpPoint, b: &GpPoint, t: f32| GpPoint {
        co: [
            a.co[0] + (b.co[0] - a.co[0]) * t,
            a.co[1] + (b.co[1] - a.co[1]) * t,
            a.co[2] + (b.co[2] - a.co[2]) * t,
        ],
        pressure: a.pressure + (b.pressure - a.pressure) * t,
        vertex_group_weight: a.vertex_group_weight + (b.vertex_group_weight - a.vertex_group_weight) * t,
        color: [a.color[0] + (b.color[0] - a.color[0]) * t, a.color[1] + (b.color[1] - a.color[1]) * t, a.color[2] + (b.color[2] - a.color[2]) * t, a.color[3] + (b.color[3] - a.color[3]) * t],
        handle_left: lerp_gp_opt3(a.handle_left, b.handle_left, t),
        handle_right: lerp_gp_opt3(a.handle_right, b.handle_right, t),
        radius: a.radius + (b.radius - a.radius) * t,
        aspect_ratio: a.aspect_ratio + (b.aspect_ratio - a.aspect_ratio) * t,
        u_scale: a.u_scale + (b.u_scale - a.u_scale) * t,
        uv_rotation: a.uv_rotation + (b.uv_rotation - a.uv_rotation) * t,
        opacity: a.opacity + (b.opacity - a.opacity) * t,
        delta_time: a.delta_time + (b.delta_time - a.delta_time) * t,
        ..*a
    };
    let mut current: Vec<GpPoint> = stroke.points.clone();
    for _ in 0..iterations {
        let mut next = Vec::with_capacity(current.len() * 2);
        next.push(current[0]);
        for w in current.windows(2) {
            next.push(lerp_point(&w[0], &w[1], 0.25));
            next.push(lerp_point(&w[0], &w[1], 0.75));
        }
        next.push(current[current.len() - 1]);
        current = next;
    }
    GpStroke {
        points: current,
        material_index: stroke.material_index,
        cyclic: stroke.cyclic,
        ..stroke.clone()
    }
}

pub(crate) fn stroke_centroid(stroke: &GpStroke) -> [f32; 3] {
    if stroke.points.is_empty() {
        return [0.0, 0.0, 0.0];
    }
    let mut sum = [0.0f32; 3];
    for p in &stroke.points {
        sum[0] += p.co[0];
        sum[1] += p.co[1];
        sum[2] += p.co[2];
    }
    let n = stroke.points.len() as f32;
    [sum[0] / n, sum[1] / n, sum[2] / n]
}

pub fn gp_envelope_stroke(stroke: &GpStroke, amplitude: f32) -> GpStroke {
    let c = stroke_centroid(stroke);
    let n = stroke.points.len().max(1);
    let mut out = stroke.clone();
    for (i, p) in out.points.iter_mut().enumerate() {
        let u = i as f32 / (n - 1).max(1) as f32;
        let scale = 1.0 + amplitude * (std::f32::consts::PI * u).sin();
        p.co = [
            c[0] + (p.co[0] - c[0]) * scale,
            c[1] + (p.co[1] - c[1]) * scale,
            c[2] + (p.co[2] - c[2]) * scale,
        ];
    }
    out
}

pub fn gp_noise_stroke(stroke: &GpStroke, scale: f32, strength: f32, seed: f32) -> GpStroke {
    let mut out = stroke.clone();
    for (i, p) in out.points.iter_mut().enumerate() {
        let t = i as f32 * scale + seed;
        p.co[0] += strength * (t * 1.7).sin();
        p.co[1] += strength * (t * 2.3 + 1.3).sin();
        p.co[2] += strength * (t * 2.9 + 2.1).sin();
    }
    out
}

pub fn gp_offset_stroke(stroke: &GpStroke, distance: f32) -> GpStroke {
    let pts: Vec<geometry::core::math::Vec3> = stroke
        .points
        .iter()
        .map(|p| geometry::core::math::Vec3::new(p.co[0] as f64, p.co[1] as f64, p.co[2] as f64))
        .collect();
    let offset = geometry::grease_pencil::offset_stroke_xy(&pts, distance as f64);
    let mut out = stroke.clone();
    for (dst, src) in out.points.iter_mut().zip(offset.iter()) {
        dst.co = [src.x as f32, src.y as f32, src.z as f32];
    }
    out
}

pub fn gp_opacity(stroke: &GpStroke, factor: f32) -> GpStroke {
    let mut out = stroke.clone();
    let f = factor.max(0.0);
    out.fill_opacity = (out.fill_opacity * f).clamp(0.0, 1.0);
    for p in &mut out.points {
        p.color[3] = (p.color[3] * f).clamp(0.0, 1.0);
    }
    out
}

pub fn gp_hook_stroke(
    stroke: &GpStroke,
    center: [f32; 3],
    falloff_radius: f32,
    translation: [f32; 3],
) -> GpStroke {
    let mut out = stroke.clone();
    if !(falloff_radius > 0.0) {
        return out;
    }
    for p in &mut out.points {
        let dx = p.co[0] - center[0];
        let dy = p.co[1] - center[1];
        let dz = p.co[2] - center[2];
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        if d >= falloff_radius {
            continue;
        }
        let w = 0.5 * (1.0 + (std::f32::consts::PI * d / falloff_radius).cos());
        p.co = [
            p.co[0] + translation[0] * w,
            p.co[1] + translation[1] * w,
            p.co[2] + translation[2] * w,
        ];
    }
    out
}

pub fn gp_hook_stroke_blender(
    stroke: &GpStroke,
    center: [f32; 3],
    falloff_radius: f32,
    translation: [f32; 3],
) -> GpStroke {
    let mut out = stroke.clone();
    if !(falloff_radius > 0.0) {
        return out;
    }
    for p in &mut out.points {
        let dx = p.co[0] - center[0];
        let dy = p.co[1] - center[1];
        let dz = p.co[2] - center[2];
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        if d >= falloff_radius {
            continue;
        }
        let t = (1.0 - d.sqrt() / falloff_radius).clamp(0.0, 1.0);
        let w = t * t * (3.0 - 2.0 * t);
        p.co = [
            p.co[0] + translation[0] * w,
            p.co[1] + translation[1] * w,
            p.co[2] + translation[2] * w,
        ];
    }
    out
}

pub fn gp_lattice_stroke(stroke: &GpStroke, lattice: &geometry::core::lattice::LatticeObject) -> GpStroke {
    let mut out = stroke.clone();
    for p in &mut out.points {
        let v = lattice.deform_point(geometry::core::math::Vec3::new(
            p.co[0] as f64,
            p.co[1] as f64,
            p.co[2] as f64,
        ));
        p.co = [v.x as f32, v.y as f32, v.z as f32];
    }
    out
}

pub fn gp_weight_angle(stroke: &GpStroke, power: f32) -> GpStroke {
    let mut out = stroke.clone();
    let n = out.points.len();
    if n < 3 {
        return out;
    }
    for i in 1..n - 1 {
        let a = out.points[i - 1].co;
        let b = out.points[i].co;
        let c = out.points[i + 1].co;
        let v1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v2 = [c[0] - b[0], c[1] - b[1], c[2] - b[2]];
        let l1 = (v1[0] * v1[0] + v1[1] * v1[1] + v1[2] * v1[2]).sqrt();
        let l2 = (v2[0] * v2[0] + v2[1] * v2[1] + v2[2] * v2[2]).sqrt();
        if l1 <= 1e-12 || l2 <= 1e-12 {
            continue;
        }
        let cos = ((v1[0] * v2[0] + v1[1] * v2[1] + v1[2] * v2[2]) / (l1 * l2)).clamp(-1.0, 1.0);
        let bend = cos.acos() / std::f32::consts::PI;
        let w = (1.0 - bend).powf(power.max(0.0));
        out.points[i].pressure = stroke.points[i].pressure * w;
        if out.points[i].radius > 0.0 {
            out.points[i].radius *= w;
        }
    }
    out
}

pub fn gp_weight_proximity(stroke: &GpStroke, center: [f32; 3], radius: f32) -> GpStroke {
    let mut out = stroke.clone();
    if !(radius > 0.0) {
        return out;
    }
    for p in &mut out.points {
        let dx = p.co[0] - center[0];
        let dy = p.co[1] - center[1];
        let dz = p.co[2] - center[2];
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        let w = if d >= radius {
            0.0
        } else {
            0.5 * (1.0 + (std::f32::consts::PI * d / radius).cos())
        };
        p.pressure *= w;
        if p.radius > 0.0 {
            p.radius *= w;
        }
    }
    out
}

pub fn gp_color_from_pressure(stroke: &GpStroke, low: [f32; 4], high: [f32; 4]) -> GpStroke {
    let mut out = stroke.clone();
    for p in &mut out.points {
        let t = p.pressure.clamp(0.0, 1.0);
        p.color = [
            low[0] + (high[0] - low[0]) * t,
            low[1] + (high[1] - low[1]) * t,
            low[2] + (high[2] - low[2]) * t,
            low[3] + (high[3] - low[3]) * t,
        ];
    }
    out
}

pub(crate) fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub(crate) fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn closest_on_triangle(p: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let ab = sub3(b, a);
    let ac = sub3(c, a);
    let ap = sub3(p, a);
    let d1 = dot3(ab, ap);
    let d2 = dot3(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub3(p, b);
    let d3 = dot3(ab, bp);
    let d4 = dot3(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [a[0] + ab[0] * v, a[1] + ab[1] * v, a[2] + ab[2] * v];
    }
    let cp = sub3(p, c);
    let d5 = dot3(ab, cp);
    let d6 = dot3(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [a[0] + ac[0] * w, a[1] + ac[1] * w, a[2] + ac[2] * w];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return [b[0] + (c[0] - b[0]) * w, b[1] + (c[1] - b[1]) * w, b[2] + (c[2] - b[2]) * w];
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ]
}

pub fn gp_shrinkwrap(stroke: &GpStroke, target: &geometry::core::mesh::PolyMesh) -> GpStroke {
    let mut out = stroke.clone();
    for p in &mut out.points {
        let mut best: Option<(f32, [f32; 3])> = None;
        for face in &target.faces {
            if face.verts.len() < 3 {
                continue;
            }
            let va = target.verts[face.verts[0]];
            let a = [va.x as f32, va.y as f32, va.z as f32];
            for i in 1..face.verts.len() - 1 {
                let vb = target.verts[face.verts[i]];
                let vc = target.verts[face.verts[i + 1]];
                let b = [vb.x as f32, vb.y as f32, vb.z as f32];
                let c = [vc.x as f32, vc.y as f32, vc.z as f32];
                let cp = closest_on_triangle(p.co, a, b, c);
                let dvec = sub3(p.co, cp);
                let d = dot3(dvec, dvec);
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, cp));
                }
            }
        }
        if let Some((_, cp)) = best {
            p.co = cp;
        }
    }
    out
}

pub fn gp_texture<F: Fn(f32, f32) -> [f32; 4]>(stroke: &GpStroke, scale: f32, sampler: F) -> GpStroke {
    let mut out = stroke.clone();
    for p in &mut out.points {
        let tex = sampler(p.co[0] * scale, p.co[1] * scale);
        p.color = [
            p.color[0] * tex[0],
            p.color[1] * tex[1],
            p.color[2] * tex[2],
            p.color[3] * tex[3],
        ];
    }
    out
}

pub fn gp_texture_checker(stroke: &GpStroke, scale: f32, invert: bool) -> GpStroke {
    gp_texture(stroke, scale, move |u, v| {
        let cell = (u.floor() as i64 + v.floor() as i64).rem_euclid(2) == 0;
        let dark = if invert { cell } else { !cell };
        if dark {
            [0.0, 0.0, 0.0, 1.0]
        } else {
            [1.0, 1.0, 1.0, 1.0]
        }
    })
}

pub fn gp_build_stroke(stroke: &GpStroke, fraction: f32) -> GpStroke {
    let frac = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut out = stroke.clone();
    if frac >= 1.0 || stroke.points.len() < 2 {
        return out;
    }
    if frac <= 0.0 {
        out.points.clear();
        return out;
    }
    let mut total = 0.0f32;
    for w in stroke.points.windows(2) {
        let d = sub3(w[1].co, w[0].co);
        total += dot3(d, d).sqrt();
    }
    let target = frac * total;
    let mut kept: Vec<GpPoint> = vec![stroke.points[0]];
    let mut acc = 0.0f32;
    for w in stroke.points.windows(2) {
        let d = sub3(w[1].co, w[0].co);
        let seg = dot3(d, d).sqrt();
        if acc + seg >= target && seg > 1e-12 {
            let f = ((target - acc) / seg).clamp(0.0, 1.0);
            let mut cut = w[0];
            cut.co = [
                w[0].co[0] + d[0] * f,
                w[0].co[1] + d[1] * f,
                w[0].co[2] + d[2] * f,
            ];
            if kept.len() > 1 || f > 0.0 {
                kept.push(cut);
            }
            break;
        }
        acc += seg;
        kept.push(w[1]);
    }
    out.points = kept;
    out
}

pub fn gp_outline_stroke(stroke: &GpStroke, thickness: f32) -> GpStroke {
    if stroke.points.len() < 2 {
        return stroke.clone();
    }
    let half = (if thickness.is_finite() {
        thickness
    } else {
        0.0
    })
    .max(0.0)
        * 0.5;
    let n = stroke.points.len();
    let mut left: Vec<GpPoint> = Vec::with_capacity(n);
    let mut right: Vec<GpPoint> = Vec::with_capacity(n);
    for i in 0..n {
        let prev = stroke.points[i.saturating_sub(1)].co;
        let next = stroke.points[(i + 1).min(n - 1)].co;
        let (mut dx, mut dy) = (next[0] - prev[0], next[1] - prev[1]);
        let len = (dx * dx + dy * dy).sqrt();
        if len <= 1e-12 {
            dx = 1.0;
            dy = 0.0;
        } else {
            dx /= len;
            dy /= len;
        }
        let (nx, ny) = (-dy, dx);
        let mut lp = stroke.points[i];
        lp.co = [lp.co[0] + nx * half, lp.co[1] + ny * half, lp.co[2]];
        left.push(lp);
        let mut rp = stroke.points[i];
        rp.co = [rp.co[0] - nx * half, rp.co[1] - ny * half, rp.co[2]];
        right.push(rp);
    }
    right.reverse();
    let mut out = stroke.clone();
    out.points = left;
    out.points.extend(right);
    out.cyclic = true;
    out
}

pub fn gp_armature_stroke(stroke: &GpStroke, bone_matrix: &[f32; 16]) -> GpStroke {
    let mut out = stroke.clone();
    for p in &mut out.points {
        let w = p.vertex_group_weight.clamp(0.0, 1.0);
        if w <= 0.0 {
            continue;
        }
        let (x, y, z) = (p.co[0], p.co[1], p.co[2]);
        let transformed = [
            bone_matrix[0] * x + bone_matrix[1] * y + bone_matrix[2] * z + bone_matrix[3],
            bone_matrix[4] * x + bone_matrix[5] * y + bone_matrix[6] * z + bone_matrix[7],
            bone_matrix[8] * x + bone_matrix[9] * y + bone_matrix[10] * z + bone_matrix[11],
        ];
        let bw = bone_matrix[12] * x + bone_matrix[13] * y + bone_matrix[14] * z + bone_matrix[15];
        let transformed = if bw.abs() > 1e-12 && (bw - 1.0).abs() > 1e-12 {
            [transformed[0] / bw, transformed[1] / bw, transformed[2] / bw]
        } else {
            transformed
        };
        p.co = [
            p.co[0] + (transformed[0] - p.co[0]) * w,
            p.co[1] + (transformed[1] - p.co[1]) * w,
            p.co[2] + (transformed[2] - p.co[2]) * w,
        ];
    }
    out
}

pub fn gp_armature_stroke_multibone(
    stroke: &GpStroke,
    bone_names: &[String],
    skin_mats: &BTreeMap<String, rigging::core::Transform>,
    bone_order: &[String],
) -> GpStroke {
    use rigging::core::{Transform, Vec3 as RVec3};
    let index_of: std::collections::HashMap<&str, usize> = bone_order
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i))
        .collect();
    let mats: Vec<Transform> = bone_order
        .iter()
        .map(|n| skin_mats.get(n).copied().unwrap_or_default())
        .collect();
    let row_for = |p: &GpPoint| -> ([u16; 4], [f32; 4]) {
        let mut joints = [0u16; 4];
        let mut weights = [0.0f32; 4];
        let mut k = 0usize;
        for slot in 0..4 {
            let w = p.bone_weights[slot];
            if w <= 0.0 {
                continue;
            }
            let Some(name) = bone_names.get(p.bone_indices[slot] as usize) else {
                continue;
            };
            let Some(&bi) = index_of.get(name.as_str()) else {
                continue;
            };
            joints[k] = bi as u16;
            weights[k] = w;
            k += 1;
        }
        (joints, weights)
    };
    let to_r = |c: [f32; 3]| RVec3::new(c[0] as f64, c[1] as f64, c[2] as f64);
    let mut points: Vec<RVec3> = Vec::new();
    let mut joints: Vec<[u16; 4]> = Vec::new();
    let mut weights: Vec<[f32; 4]> = Vec::new();
    for p in &stroke.points {
        points.push(to_r(p.co));
        let (j, w) = row_for(p);
        joints.push(j);
        weights.push(w);
    }
    let n_points = stroke.points.len();
    let mut handle_rows: Vec<(usize, bool)> = Vec::new();
    for (i, p) in stroke.points.iter().enumerate() {
        if p.handle_left.is_some() {
            points.push(to_r(p.handle_left.unwrap()));
            let (j, w) = row_for(p);
            joints.push(j);
            weights.push(w);
            handle_rows.push((i, false));
        }
        if p.handle_right.is_some() {
            points.push(to_r(p.handle_right.unwrap()));
            let (j, w) = row_for(p);
            joints.push(j);
            weights.push(w);
            handle_rows.push((i, true));
        }
    }
    let deformed = rigging::bind::deform_points_lbs(&points, &joints, &weights, &mats);
    let to_f = |v: RVec3| [v.x as f32, v.y as f32, v.z as f32];
    let mut out = stroke.clone();
    for (i, p) in out.points.iter_mut().enumerate() {
        p.co = to_f(deformed[i]);
    }
    for (ordinal, (point_idx, is_right)) in handle_rows.iter().enumerate() {
        let v = to_f(deformed[n_points + ordinal]);
        if *is_right {
            out.points[*point_idx].handle_right = Some(v);
        } else {
            out.points[*point_idx].handle_left = Some(v);
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GpDatablockEraseMode {
    #[default]
    Hard,
    Soft,
    Stroke,
    KeepCaps,
}

impl GpDatablockEraseMode {
    fn to_geometry(self) -> geometry::grease_pencil::GpEraseMode {
        use geometry::grease_pencil::GpEraseMode as G;
        match self {
            GpDatablockEraseMode::Hard => G::Hard,
            GpDatablockEraseMode::Soft => G::Soft,
            GpDatablockEraseMode::Stroke => G::Stroke,
            GpDatablockEraseMode::KeepCaps => G::KeepCaps,
        }
    }
}

fn gp_stroke_to_geometry_data(stroke: &GpStroke) -> geometry::grease_pencil::GpStrokeData {
    use geometry::core::math::Vec3 as GVec3;
    let points: Vec<GVec3> = stroke
        .points
        .iter()
        .map(|p| GVec3::new(p.co[0] as f64, p.co[1] as f64, p.co[2] as f64))
        .collect();
    let mut data = geometry::grease_pencil::GpStrokeData::with_radii_colors_cyclic(
        points.clone(),
        stroke
            .points
            .iter()
            .map(|p| p.effective_radius() as f64)
            .collect(),
        stroke
            .points
            .iter()
            .map(|p| {
                [
                    p.color[0] as f64,
                    p.color[1] as f64,
                    p.color[2] as f64,
                    p.color[3] as f64,
                ]
            })
            .collect(),
        stroke.cyclic,
    );
    for (i, p) in stroke.points.iter().enumerate() {
        let to_g = |c: [f32; 3]| GVec3::new(c[0] as f64, c[1] as f64, c[2] as f64);
        data.handles_left[i] = p.handle_left.map(to_g).unwrap_or(points[i]);
        data.handles_right[i] = p.handle_right.map(to_g).unwrap_or(points[i]);
    }
    data
}

fn gp_geometry_data_to_stroke(
    template: &GpStroke,
    data: &geometry::grease_pencil::GpStrokeData,
    keep_caps: bool,
) -> GpStroke {
    let has_handles = template.curve_type != GpCurveType::Poly;
    let points: Vec<GpPoint> = data
        .points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let mut gp = GpPoint::new(p.x as f32, p.y as f32, p.z as f32);
            gp.pressure = data.radii.get(i).copied().unwrap_or(1.0) as f32;
            gp.radius = gp.pressure;
            if let Some(c) = data.colors.get(i) {
                gp.color = [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32];
            }
            if has_handles {
                let hl = data.handles_left.get(i).copied().unwrap_or(*p);
                let hr = data.handles_right.get(i).copied().unwrap_or(*p);
                gp.handle_left = Some([hl.x as f32, hl.y as f32, hl.z as f32]);
                gp.handle_right = Some([hr.x as f32, hr.y as f32, hr.z as f32]);
            }
            gp
        })
        .collect();
    let mut out = template.clone();
    out.points = points;
    out.cyclic = data.cyclic;
    if keep_caps {
        out.start_cap = GpCapType::Round;
        out.end_cap = GpCapType::Round;
    }
    out
}

pub fn gp_erase_datablock_stroke(
    stroke: &GpStroke,
    center: [f32; 3],
    radius: f32,
    mode: GpDatablockEraseMode,
) -> Vec<GpStroke> {
    let data = gp_stroke_to_geometry_data(stroke);
    let keep_caps = mode == GpDatablockEraseMode::KeepCaps;
    geometry::grease_pencil::gp_erase_stroke(
        &data,
        geometry::core::math::Vec3::new(
            center[0] as f64,
            center[1] as f64,
            center[2] as f64,
        ),
        radius as f64,
        mode.to_geometry(),
    )
    .iter()
    .map(|d| gp_geometry_data_to_stroke(stroke, d, keep_caps))
    .collect()
}

pub fn gp_sculpt_datablock_stroke(
    stroke: &GpStroke,
    params: &geometry::grease_pencil::GpSculptParams,
) -> GpStroke {
    let data = gp_stroke_to_geometry_data(stroke);
    let out = geometry::grease_pencil::gp_sculpt_stroke(&data, params);
    gp_geometry_data_to_stroke(stroke, &out, false)
}

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
pub fn gp_vertex_paint_datablock_stroke(
    stroke: &GpStroke,
    mode: geometry::grease_pencil::GpVertexPaintMode,
    center: [f32; 3],
    radius: f32,
    color: [f32; 4],
    strength: f32,
) -> GpStroke {
    let data = gp_stroke_to_geometry_data(stroke);
    let out = geometry::grease_pencil::gp_vertex_paint_stroke(
        &data,
        mode,
        geometry::core::math::Vec3::new(
            center[0] as f64,
            center[1] as f64,
            center[2] as f64,
        ),
        radius as f64,
        [
            color[0] as f64,
            color[1] as f64,
            color[2] as f64,
            color[3] as f64,
        ],
        strength as f64,
    );
    gp_geometry_data_to_stroke(stroke, &out, false)
}

impl GpLayer {
    pub fn sculpt_at(
        &mut self,
        frame_number: i32,
        mode: geometry::grease_pencil::GpSculptMode,
        params: &geometry::grease_pencil::GpSculptParams,
    ) -> usize {
        let Some(frame) = self.frames.get_mut(&frame_number) else {
            return 0;
        };
        if mode == geometry::grease_pencil::GpSculptMode::Clone {
            let clones: Vec<GpStroke> = frame
                .strokes
                .iter()
                .map(|s| gp_sculpt_datablock_stroke(s, params))
                .collect();
            frame.strokes.extend(clones);
        } else {
            frame.strokes = frame
                .strokes
                .iter()
                .map(|s| gp_sculpt_datablock_stroke(s, params))
                .collect();
        }
        frame.strokes.len()
    }

    pub fn erase_at(
        &mut self,
        frame_number: i32,
        center: [f32; 3],
        radius: f32,
        mode: GpDatablockEraseMode,
    ) -> usize {
        let Some(frame) = self.frames.get_mut(&frame_number) else {
            return 0;
        };
        let mut out: Vec<GpStroke> = Vec::new();
        for stroke in &frame.strokes {
            out.extend(gp_erase_datablock_stroke(stroke, center, radius, mode));
        }
        let count = out.len();
        frame.strokes = out;
        count
    }
}

pub fn gp_stroke_trim(stroke: &GpStroke) -> GpStroke {
    let n = stroke.points.len();
    if n < 4 {
        return stroke.clone();
    }
    let seg_closest = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| -> Option<(f32, f32, f32)> {
        let u = glam::Vec3::from_array(b) - glam::Vec3::from_array(a);
        let v = glam::Vec3::from_array(d) - glam::Vec3::from_array(c);
        let w0 = glam::Vec3::from_array(a) - glam::Vec3::from_array(c);
        let aa = u.dot(u);
        let bb = u.dot(v);
        let cc = v.dot(v);
        let dd = u.dot(w0);
        let ee = v.dot(w0);
        let denom = aa * cc - bb * bb;
        if denom.abs() < 1e-12 || aa < 1e-12 || cc < 1e-12 {
            return None;
        }
        let s = (bb * ee - cc * dd) / denom;
        let t = (aa * ee - bb * dd) / denom;
        if !(0.0..=1.0).contains(&s) || !(0.0..=1.0).contains(&t) {
            return None;
        }
        let pa = glam::Vec3::from_array(a) + u * s;
        let pc = glam::Vec3::from_array(c) + v * t;
        let dist = pa.distance(pc);
        if dist < 1e-5 {
            Some((s, t, pa.x))
        } else {
            None
        }
    };
    for i in 0..n - 1 {
        for j in (i + 2)..n - 1 {
            if stroke.cyclic && i == 0 && j == n - 2 {
                continue;
            }
            if let Some((s, _t, _)) = seg_closest(
                stroke.points[i].co,
                stroke.points[i + 1].co,
                stroke.points[j].co,
                stroke.points[j + 1].co,
            ) {
                if s <= 1e-9 {
                    continue;
                }
                let hit = gp_lerp_gp_point(&stroke.points[i], &stroke.points[i + 1], s);
                let mut points: Vec<GpPoint> = stroke.points[..=i].to_vec();
                points.push(hit);
                let mut out = stroke.clone();
                out.points = points;
                out.cyclic = false;
                return out;
            }
        }
    }
    stroke.clone()
}

pub(crate) fn gp_lerp_gp_point(a: &GpPoint, b: &GpPoint, t: f32) -> GpPoint {
    let mut p = *a;
    p.co = [
        a.co[0] + (b.co[0] - a.co[0]) * t,
        a.co[1] + (b.co[1] - a.co[1]) * t,
        a.co[2] + (b.co[2] - a.co[2]) * t,
    ];
    p.pressure = a.pressure + (b.pressure - a.pressure) * t;
    p.vertex_group_weight =
        a.vertex_group_weight + (b.vertex_group_weight - a.vertex_group_weight) * t;
    p.radius = a.radius + (b.radius - a.radius) * t;
    p.aspect_ratio = a.aspect_ratio + (b.aspect_ratio - a.aspect_ratio) * t;
    p.u_scale = a.u_scale + (b.u_scale - a.u_scale) * t;
    p.uv_rotation = a.uv_rotation + (b.uv_rotation - a.uv_rotation) * t;
    p.opacity = a.opacity + (b.opacity - a.opacity) * t;
    p.delta_time = a.delta_time + (b.delta_time - a.delta_time) * t;
    p.color = [
        a.color[0] + (b.color[0] - a.color[0]) * t,
        a.color[1] + (b.color[1] - a.color[1]) * t,
        a.color[2] + (b.color[2] - a.color[2]) * t,
        a.color[3] + (b.color[3] - a.color[3]) * t,
    ];
    p.handle_left = lerp_gp_opt3(a.handle_left, b.handle_left, t);
    p.handle_right = lerp_gp_opt3(a.handle_right, b.handle_right, t);
    p
}

pub fn gp_stroke_reorder(strokes: &mut Vec<GpStroke>, from: usize, to: usize) -> bool {
    if from >= strokes.len() || to >= strokes.len() {
        return false;
    }
    let item = strokes.remove(from);
    strokes.insert(to, item);
    true
}

pub fn gp_stroke_reverse(stroke: &GpStroke) -> GpStroke {
    let mut out = stroke.clone();
    out.points.reverse();
    for p in &mut out.points {
        std::mem::swap(&mut p.handle_left, &mut p.handle_right);
    }
    out
}

pub fn gp_stroke_set_start_point(stroke: &GpStroke, index: usize) -> GpStroke {
    let mut out = stroke.clone();
    if !out.points.is_empty() {
        let i = index % out.points.len();
        out.points.rotate_left(i);
    }
    out
}

pub fn gp_stroke_split(stroke: &GpStroke, at: usize) -> (Vec<GpStroke>, Vec<GpStroke>) {
    if at == 0 || at >= stroke.points.len() {
        return (Vec::new(), Vec::new());
    }
    let mut a = stroke.clone();
    let mut b = stroke.clone();
    a.points = stroke.points[..=at].to_vec();
    b.points = stroke.points[at..].to_vec();
    a.cyclic = false;
    b.cyclic = false;
    (vec![a], vec![b])
}

pub fn gp_stroke_clean_loose(stroke: &GpStroke, tolerance: f32) -> GpStroke {
    let mut out = stroke.clone();
    if stroke.points.len() < 3 || !(tolerance > 0.0) {
        return out;
    }
    let mut kept: Vec<GpPoint> = vec![stroke.points[0].clone()];
    for p in &stroke.points[1..stroke.points.len() - 1] {
        let last = kept.last().unwrap();
        let d = glam::Vec3::from_array(p.co).distance(glam::Vec3::from_array(last.co));
        if d >= tolerance {
            kept.push(p.clone());
        }
    }
    kept.push(stroke.points[stroke.points.len() - 1].clone());
    out.points = kept;
    out
}

pub fn gp_merge_strokes_by_distance(strokes: &[GpStroke], tolerance: f32) -> Vec<GpStroke> {
    fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
        glam::Vec3::from_array(a).distance(glam::Vec3::from_array(b))
    }
    let mut pool: Vec<GpStroke> = strokes.to_vec();
    let mut merged: Vec<GpStroke> = Vec::new();
    while let Some(mut cur) = pool.first().cloned() {
        pool.remove(0);
        loop {
            let mut joined = false;
            for idx in 0..pool.len() {
                let cand = &pool[idx];
                if cand.points.is_empty() || cur.points.is_empty() {
                    continue;
                }
                let (cur_end, cand_start, cand_end) = (
                    cur.points[cur.points.len() - 1].co,
                    cand.points[0].co,
                    cand.points[cand.points.len() - 1].co,
                );
                if dist(cur_end, cand_start) <= tolerance {
                    cur.points.extend(cand.points.iter().skip(1).cloned());
                    pool.remove(idx);
                    joined = true;
                    break;
                }
                if dist(cur_end, cand_end) <= tolerance {
                    let mut rev: Vec<GpPoint> = cand.points.iter().rev().cloned().collect();
                    cur.points.extend(rev.drain(1..));
                    pool.remove(idx);
                    joined = true;
                    break;
                }
            }
            if !joined {
                break;
            }
        }
        merged.push(cur);
    }
    merged
}

pub fn gp_stroke_reproject(
    stroke: &GpStroke,
    plane: geometry::grease_pencil::GpCanvasPlane,
    camera_forward: [f32; 3],
    cursor: [f32; 3],
    triangles: &[[f32; 3]],
) -> GpStroke {
    let pts: Vec<geometry::core::math::Vec3> = stroke
        .points
        .iter()
        .map(|p| {
            geometry::core::math::Vec3::new(p.co[0] as f64, p.co[1] as f64, p.co[2] as f64)
        })
        .collect();
    let fwd = geometry::core::math::Vec3::new(
        camera_forward[0] as f64,
        camera_forward[1] as f64,
        camera_forward[2] as f64,
    );
    let cur = geometry::core::math::Vec3::new(
        cursor[0] as f64,
        cursor[1] as f64,
        cursor[2] as f64,
    );
    let tris: Vec<geometry::core::math::Vec3> = triangles
        .iter()
        .map(|c| geometry::core::math::Vec3::new(c[0] as f64, c[1] as f64, c[2] as f64))
        .collect();
    let projected = if tris.is_empty() {
        geometry::grease_pencil::gp_reproject_points(&pts, plane, fwd, cur)
    } else {
        geometry::grease_pencil::gp_reproject_points_surface(&pts, &tris)
    };
    let mut out = stroke.clone();
    for (p, q) in out.points.iter_mut().zip(projected.iter()) {
        p.co = [q.x as f32, q.y as f32, q.z as f32];
    }
    out
}

pub fn gp_boolean_datablock_strokes(
    a: &GpStroke,
    b: &GpStroke,
    op: geometry::grease_pencil::GpBooleanOp,
) -> Vec<GpStroke> {
    let to_g = |s: &GpStroke| -> Vec<geometry::core::math::Vec3> {
        s.points
            .iter()
            .map(|p| {
                geometry::core::math::Vec3::new(p.co[0] as f64, p.co[1] as f64, p.co[2] as f64)
            })
            .collect()
    };
    let loops = geometry::grease_pencil::gp_boolean_loops(&to_g(a), &to_g(b), op);
    let template_point = a.points.first().cloned().unwrap_or_default();
    loops
        .into_iter()
        .filter(|l| l.len() >= 3)
        .map(|l| {
            let mut out = a.clone();
            out.points = l
                .iter()
                .map(|p| {
                    let mut gp = template_point.clone();
                    gp.co = [p.x as f32, p.y as f32, p.z as f32];
                    gp
                })
                .collect();
            out.cyclic = true;
            out
        })
        .collect()
}

pub fn gp_flood_fill_datablock_stroke(
    strokes: &[GpStroke],
    seed: [f32; 3],
    leak_size: f32,
    cell: f32,
    template: &GpStroke,
) -> Option<GpStroke> {
    use geometry::core::math::Vec3 as GVec3;
    let to_g = |c: [f32; 3]| GVec3::new(c[0] as f64, c[1] as f64, c[2] as f64);
    let all: Vec<GVec3> = strokes
        .iter()
        .flat_map(|s| s.points.iter().map(|p| to_g(p.co)))
        .collect();
    if all.len() < 3 {
        return None;
    }
    let mut normal = GVec3::ZERO;
    for i in 0..all.len() {
        normal = normal + all[i].cross(all[(i + 1) % all.len()]);
    }
    if normal.len_sq() < 1e-24 {
        return None;
    }
    let normal = normal.normalized();
    let origin = all[0];
    let seed_g3 = to_g(seed);
    let seed_axis = if normal.z.abs() < 0.9 {
        GVec3::new(0.0, 0.0, 1.0)
    } else {
        GVec3::new(1.0, 0.0, 0.0)
    };
    let u = seed_axis.cross(normal).normalized();
    let v = normal.cross(u);
    let project = |p: GVec3| {
        let rel = p - origin;
        (rel.dot(u), rel.dot(v))
    };
    let lines2d: Vec<Vec<(f64, f64)>> = strokes
        .iter()
        .map(|s| s.points.iter().map(|p| project(to_g(p.co))).collect())
        .collect();
    let refs: Vec<&[(f64, f64)]> = lines2d.iter().map(|l| l.as_slice()).collect();
    let loop2d = geometry::grease_pencil::gp_flood_fill_loop(
        &refs,
        project(seed_g3),
        leak_size as f64,
        cell as f64,
    )?;
    let mut out = template.clone();
    out.points = loop2d
        .iter()
        .map(|&(x, y)| {
            let p = origin + u * x + v * y;
            let mut gp = GpPoint::new(p.x as f32, p.y as f32, p.z as f32);
            gp.radius = template
                .points
                .first()
                .map(|t| t.effective_radius())
                .unwrap_or(0.01);
            gp
        })
        .collect();
    out.cyclic = true;
    Some(out)
}

pub fn gp_trace_image_datablock_strokes(
    pixels: &[Vec<f32>],
    threshold: f32,
    min_area_cells: f64,
    pixel_size: f32,
    template: &GpStroke,
) -> Vec<GpStroke> {
    geometry::grease_pencil::gp_trace_image_loops(pixels, threshold, min_area_cells)
        .into_iter()
        .map(|ring| {
            let mut out = template.clone();
            out.points = ring
                .iter()
                .map(|&(x, y)| {
                    let mut gp = GpPoint::new(
                        (x as f32) * pixel_size,
                        (y as f32) * pixel_size,
                        0.0,
                    );
                    gp.radius = template
                        .points
                        .first()
                        .map(|t| t.effective_radius())
                        .unwrap_or(0.01);
                    gp
                })
                .collect();
            out.cyclic = true;
            out
        })
        .collect()
}

pub fn gp_bake_transform_animation(
    layer: &mut GpLayer,
    base_strokes: &[GpStroke],
    matrices: &[(i32, [f32; 16])],
) -> usize {
    let mut count = 0usize;
    for (frame_number, cols) in matrices {
        let m = glam::Mat4::from_cols_array(cols);
        let strokes: Vec<GpStroke> = base_strokes
            .iter()
            .map(|s| {
                let mut out = s.clone();
                for p in &mut out.points {
                    p.co = m.transform_point3(glam::Vec3::from_array(p.co)).to_array();
                    if let Some(h) = &mut p.handle_left {
                        *h = m.transform_point3(glam::Vec3::from_array(*h)).to_array();
                    }
                    if let Some(h) = &mut p.handle_right {
                        *h = m.transform_point3(glam::Vec3::from_array(*h)).to_array();
                    }
                }
                out
            })
            .collect();
        layer.frames.insert(
            *frame_number,
            GpFrame {
                frame_number: *frame_number,
                strokes,
                props: GpLayerProps::default(),
                frame_type: GpKeyframeType::Keyframe,
                duration: 0,
                drawing_id: None,
            },
        );
        count += 1;
    }
    count
}

pub fn gp_convert_points_to_stroke(
    points: &[[f32; 3]],
    cyclic: bool,
    template: &GpStroke,
) -> GpStroke {
    let mut out = template.clone();
    out.points = points
        .iter()
        .map(|c| {
            let mut gp = GpPoint::new(c[0], c[1], c[2]);
            if let Some(t) = template.points.first() {
                gp.color = t.color;
                gp.radius = t.effective_radius();
                gp.pressure = t.pressure;
            }
            gp
        })
        .collect();
    out.cyclic = cyclic;
    out
}

pub fn gp_convert_mesh_to_strokes(
    mesh: &geometry::core::PolyMesh,
    template: &GpStroke,
) -> Vec<GpStroke> {
    geometry::grease_pencil::gp_mesh_boundary_loops(mesh)
        .iter()
        .map(|loop_pts| {
            let pts: Vec<[f32; 3]> = loop_pts
                .iter()
                .map(|p| [p.x as f32, p.y as f32, p.z as f32])
                .collect();
            gp_convert_points_to_stroke(&pts, true, template)
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpGuidesSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub kind: GpGuideKindDb,
    #[serde(default)]
    pub center: [f32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpGuideKindDb {
    #[default]
    Grid,
    Circular,
    Iso,
    Parallel,
    Radial,
}

impl GpGuidesSettings {
    pub fn snap_point(&self, point: [f32; 3], spacing_or_step: f64) -> [f32; 3] {
        if !self.enabled {
            return point;
        }
        let center = (self.center[0] as f64, self.center[1] as f64);
        let kind = match self.kind {
            GpGuideKindDb::Grid => geometry::grease_pencil::GpGuideKind::Grid {
                spacing: spacing_or_step,
            },
            GpGuideKindDb::Circular => geometry::grease_pencil::GpGuideKind::Circular {
                center,
                step_rad: spacing_or_step.to_radians(),
            },
            GpGuideKindDb::Iso => geometry::grease_pencil::GpGuideKind::Iso,
            GpGuideKindDb::Parallel => geometry::grease_pencil::GpGuideKind::Parallel {
                angle_rad: spacing_or_step.to_radians(),
            },
            GpGuideKindDb::Radial => geometry::grease_pencil::GpGuideKind::Radial {
                center,
                spokes: spacing_or_step.max(1.0) as usize,
            },
        };
        let (x, y) =
            geometry::grease_pencil::gp_snap_to_guide((point[0] as f64, point[1] as f64), &kind);
        [x as f32, y as f32, point[2]]
    }
}


#[cfg(test)]
mod tests;
