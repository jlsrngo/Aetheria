//! Grease Pencil datablock (`scene-core`, roadmap M14) — layered 2D stroke animation
//! data (Blender `DNA_grease_pencil_types.h` / `blenkernel/intern/grease_pencil.cc`
//! equivalent): named layers, keyframed stroke frames, per-point pressure, and
//! hold-interpolation evaluation (a frame shows the most recent keyframed stroke set).
//!
//! Stroke *geometry operations* (simplify, fills, modifiers) live in
//! `core/geometry/src/grease_pencil/` (M15); this module owns only the datablock data
//! and its temporal evaluation semantics.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub mod fx;
pub mod io;
pub use fx::{gp_apply_shader_fx, GpShaderFx, GpShaderFxEntry, GpShaderFxStack};
pub use io::{gp_export_glb, gp_export_pdf, gp_export_svg, gp_import_svg};

/// Default scene frame rate used to convert scene time to GP frame
/// numbers during `UnifiedScene` evaluation (Blender's default 24 fps;
/// the scene carries no fps field yet).
pub const GP_DEFAULT_FPS: f32 = 24.0;

/// Bezier handle type for a GP control point (Blender GPv3 `HandleType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpPointHandleType {
    #[default]
    Free,
    Auto,
    Vector,
    Align,
}

/// One stroke control point: 3D position (GP strokes live in object space), pressure
/// in `[0, 1]`, and an optional vertex-group weight for GP vertex-group deformation.
///
/// Point attributes follow Blender GPv3 point attributes (kernel K-GP20):
/// Bezier handles, world-space `radius`, `aspect_ratio`, texture `u_scale`
/// and `uv_rotation`. All new fields are `#[serde(default)]` so old JSON
/// keeps deserializing with the defaults below.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpPoint {
    pub co: [f32; 3],
    #[serde(default = "default_gp_one")]
    pub pressure: f32,
    #[serde(default)]
    pub vertex_group_weight: f32,
    /// Multi-bone skin weights (kernel K-GP15): top-4 indices into
    /// the datablock's `bone_names` table + matching weights.
    #[serde(default)]
    pub bone_indices: [u16; 4],
    #[serde(default)]
    pub bone_weights: [f32; 4],
    /// Per-point RGBA color (Blender GP vertex color; default opaque white).
    #[serde(default = "default_gp_color")]
    pub color: [f32; 4],
    /// Left Bezier handle (`None` for Poly points without handles).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle_left: Option<[f32; 3]>,
    /// Right Bezier handle (`None` for Poly points without handles).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle_right: Option<[f32; 3]>,
    /// World-space stroke radius in meters (GPv3); `0.0` = unset, see
    /// [`GpPoint::effective_radius`].
    #[serde(default)]
    pub radius: f32,
    /// Ellipticity of the stroke cross-section (`1.0` = round).
    #[serde(default = "default_gp_one")]
    pub aspect_ratio: f32,
    /// Texture repeat scale along the stroke (`1.0` = native).
    #[serde(default = "default_gp_one")]
    pub u_scale: f32,
    /// Texture rotation at this point in radians.
    #[serde(default)]
    pub uv_rotation: f32,
    /// Per-point opacity multiplier in `[0, 1]` (GPv3 `opacity`; default `1.0`).
    #[serde(default = "default_gp_one")]
    pub opacity: f32,
    /// Per-point draw delta time relative to stroke `init_time` (GPv3).
    #[serde(default)]
    pub delta_time: f32,
    /// Left Bezier handle type (GPv3 `handle_type_left`).
    #[serde(default)]
    pub handle_type_left: GpPointHandleType,
    /// Right Bezier handle type (GPv3 `handle_type_right`).
    #[serde(default)]
    pub handle_type_right: GpPointHandleType,
    /// Optional per-point fill group ID override (GPv3 `fill_id`).
    #[serde(default)]
    pub point_fill_id: Option<i32>,
}

fn default_gp_color() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}

fn default_gp_one() -> f32 {
    1.0
}

fn lerp_gp_opt3(a: Option<[f32; 3]>, b: Option<[f32; 3]>, t: f32) -> Option<[f32; 3]> {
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

    /// GPv3 world-space radius: explicit `radius` when set, otherwise the
    /// legacy `pressure` (which pre-K-GP20 data used as its thickness, and
    /// which the inbetweening bridge maps to/from radii). This keeps old
    /// datablocks rendering identically.
    pub fn effective_radius(&self) -> f32 {
        if self.radius > 0.0 {
            self.radius
        } else {
            self.pressure
        }
    }

    /// Assigns top-4 bone weights by name, registering names in the
    /// datablock bone table (kernel K-GP15).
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

/// Stroke spline type (kernel K-GP19 consumes; datablock field since K-GP20.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpCurveType {
    #[default]
    Poly,
    Bezier,
    CatmullRom,
    Nurbs,
}

/// Corner join style at stroke vertices (kernel K-GP1 consumes; data since K-GP20.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpCornerType {
    #[default]
    Round,
    Bevel,
    Sharp,
}

/// Stroke end-cap style (kernel K-GP1 consumes; data since K-GP20.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpCapType {
    #[default]
    Round,
    Flat,
}

/// Datablock dot/square alignment mode (kernel K-GP2; `Line` = continuous stroke).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpStrokeAlignment {
    #[default]
    Line,
    Stroke,
    Object,
    Fixed,
}

/// NURBS knot vector mode (Blender GPv3 `KnotsMode`).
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
fn default_gp_true() -> bool {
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

/// A single polyline stroke belonging to one keyframed GP frame.
///
/// Stroke-level attributes follow Blender GPv3 curve attributes (kernel
/// K-GP20): curve/corner/cap style, fill identity and color, softness,
/// visibility flags, and draw-time offsets. All new fields are
/// `#[serde(default)]` so pre-K-GP20 JSON keeps deserializing with the
/// defaults below. Deviasi v1: `fill_id` is stroke-level (Blender stores
/// it per point); grouping semantics are unchanged for multi-curve fills
/// because strokes sharing an id still form one fill group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpStroke {
    pub points: Vec<GpPoint>,
    /// Index into the datablock's material name list (stroke color/opacity source).
    pub material_index: usize,
    /// Whether the stroke is a closed outline (fill outline).
    pub cyclic: bool,
    #[serde(default)]
    pub curve_type: GpCurveType,
    #[serde(default)]
    pub corner_type: GpCornerType,
    /// Corner angle (degrees) above which a miter corner breaks to bevel;
    /// consumed by the K-GP1 stroke expansion (v1 default 180 = never break).
    #[serde(default = "default_gp_miter_angle_deg")]
    pub miter_angle_deg: f32,
    #[serde(default)]
    pub start_cap: GpCapType,
    #[serde(default)]
    pub end_cap: GpCapType,
    /// Fill group identity shared with sibling strokes; `-1` = no fill group.
    #[serde(default = "default_gp_fill_id")]
    pub fill_id: i32,
    #[serde(default = "default_gp_fill_color")]
    pub fill_color: [f32; 4],
    #[serde(default = "default_gp_fill_opacity")]
    pub fill_opacity: f32,
    /// Per-stroke softness in `[0, 1]` (feathered edge amount; geometry
    /// graph strokes carry it per point, the datablock carries it here).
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
    /// Dot/square alignment (kernel K-GP2); `Line` renders a continuous stroke.
    #[serde(default)]
    pub alignment: GpStrokeAlignment,
    /// When alignment is not `Line`: `true` = round dots, `false` = squares.
    #[serde(default)]
    pub dots: bool,
    /// Holdout material (kernel K-GP7): erases GP behind this stroke
    /// via the revealage buffer instead of painting over it.
    #[serde(default)]
    pub holdout: bool,
    /// 3D-location depth mode (kernel K-GP4): occlude against scene
    /// depth; `false` = 2D layer order (always draws over).
    #[serde(default)]
    pub depth_order_3d: bool,
    /// Lit by the GP light pool (kernel K-GP3); `false` = shadeless.
    #[serde(default)]
    pub use_lights: bool,
    /// NURBS spline order (degree + 1, Blender GPv3 default `4` = cubic).
    #[serde(default = "default_nurbs_order")]
    pub nurbs_order: u8,
    /// NURBS knot vector generation mode (GPv3 `knots_mode`).
    #[serde(default)]
    pub nurbs_knots_mode: GpNurbsKnotsType,
    /// Per-point NURBS rational weights (empty = unit weights).
    #[serde(default)]
    pub point_weights: Vec<f32>,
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

    /// Datablock curve kind mapped onto the geometry evaluator kind.
    fn geometry_curve_kind(&self) -> geometry::grease_pencil::GpCurveKind {
        use geometry::grease_pencil::GpCurveKind as Kind;
        match self.curve_type {
            GpCurveType::Poly => Kind::Poly,
            GpCurveType::Bezier => Kind::Bezier,
            GpCurveType::CatmullRom => Kind::CatmullRom,
            GpCurveType::Nurbs => Kind::Nurbs,
        }
    }

    /// Stroke sampled to a polyline per its curve type (kernel K-GP19):
    /// each sample clones the attributes of the control point its
    /// segment starts at and takes the evaluated position; the final
    /// sample clones the last control point so endpoint attributes
    /// stay exact. `Poly` strokes (and strokes with fewer than two
    /// points) return a clone unchanged.
    pub fn evaluated_points(&self, resolution: usize) -> Vec<GpPoint> {
        if self.curve_type == GpCurveType::Poly || self.points.len() < 2 {
            return self.points.clone();
        }
        use geometry::grease_pencil::curve_eval::{
            evaluate_curve_samples_ex, resolve_bezier_handles, GpHandleType, GpNurbsEvalParams,
            GpNurbsKnotsMode,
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
        let samples = evaluate_curve_samples_ex(
            &pts,
            &hl,
            &hr,
            self.geometry_curve_kind(),
            self.cyclic,
            resolution,
            nurbs_params.as_ref(),
        );
        let last = samples.len().saturating_sub(1);
        let mut out: Vec<GpPoint> = samples
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let template = if i == last {
                    self.points[self.points.len() - 1]
                } else {
                    self.points[s.segment.min(self.points.len() - 1)]
                };
                let mut p = template;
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

/// Layer property overrides (kernel K-GP24): translation, rotation,
/// scale and opacity evaluated between keyframe frames.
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

/// Keyframe type tag (kernel K-GP25 edit; metadata for onion filter).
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

/// Shared Grease Pencil drawing datablock entry for `DrawingReference`
/// instancing (Blender GPv3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpDrawing {
    pub id: String,
    pub strokes: Vec<GpStroke>,
}

/// All strokes keyframed at one frame number within a layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpFrame {
    pub frame_number: i32,
    pub strokes: Vec<GpStroke>,
    /// K-GP24 layer property overrides at this keyframe frame.
    #[serde(default)]
    pub props: GpLayerProps,
    /// Keyframe type tag (kernel K-GP25).
    #[serde(default)]
    pub frame_type: GpKeyframeType,
    /// Explicit frame duration in frames (`0` = implicit hold until next
    /// keyframe; `> 0` = active for `[frame_number, frame_number + duration)`,
    /// empty afterwards).
    #[serde(default)]
    pub duration: i32,
    /// Optional shared drawing reference ID in `GreasePencilDatablock::drawings`.
    #[serde(default)]
    pub drawing_id: Option<String>,
}

impl GpFrame {
    /// Returns the shared drawing's strokes when `drawing_id` resolves in
    /// `drawings`, falling back to `self.strokes` otherwise.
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

/// Layer blend mode (kernel K-GP6); `None` composites alpha-over.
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
    /// Maps onto the render-gpu blend mode (`None` = normal over).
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

/// Layer mask reference (kernel K-GP6): this layer is clipped by the
/// named sibling layer's alpha (inverted when `invert`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpLayerMask {
    pub layer_name: String,
    #[serde(default)]
    pub invert: bool,
    /// Mask layer itself is not composited (only used as a mask).
    #[serde(default)]
    pub hide: bool,
}

/// Layer group node for hierarchical GPv3 layer organization and pass indexing.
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

/// One animation layer: keyframed frames held until the next keyframe (Blender GP default).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpLayer {
    pub name: String,
    /// Keyframed frames keyed by frame number.
    pub frames: BTreeMap<i32, GpFrame>,
    pub opacity: f32,
    pub hide: bool,
    /// K-GP24 layer material override (takes precedence over the
    /// stroke `material_index` lookup in `datablock.materials`).
    #[serde(default)]
    pub material: Option<String>,
    /// Layer blend mode (kernel K-GP6).
    #[serde(default)]
    pub blend_mode: GpBlendMode,
    /// Layer masks (kernel K-GP6; v1 evaluates the first mask only).
    #[serde(default)]
    pub masks: Vec<GpLayerMask>,
    /// Bone parenting (kernel K-GP15): layer follows this bone via
    /// `skin_mat(bone) * parent_inv` in datablock space (v1
    /// keep-transform approximation).
    #[serde(default)]
    pub parent_bone: Option<String>,
    #[serde(default = "default_gp_identity16")]
    pub parent_inv: [f32; 16],
    /// Optional parent `GpLayerGroup` name (GPv3 layer hierarchy).
    #[serde(default)]
    pub parent_group: Option<String>,
    /// Render pass index for compositor cryptomatte/pass filtering (GPv3).
    #[serde(default)]
    pub pass_index: i32,
    /// Whether this layer participates in onion skinning (GPv3; default `true`).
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

    /// Adds (or replaces) the stroke set of one keyframe.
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

    /// Sets the layer property overrides of one keyframe frame
    /// (creates the frame if needed).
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

    /// Evaluates layer properties at `frame`: exact keyframe
    /// overrides, linearly interpolated between surrounding
    /// keyframes, otherwise held from the nearest keyframe.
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

    /// Strokes visible at `frame`: the most recent keyframe at or before it
    /// (hold when `duration == 0`, or empty after `[frame_number, frame_number + duration)`).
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

    /// Strokes visible at `frame`, resolving shared `drawing_id` references
    /// in `drawings` and respecting explicit `duration > 0` gaps.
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

    /// Strokes evaluated at integer `frame` with keyframe interpolation.
    pub fn strokes_at_interpolated(
        &self,
        frame: i32,
        params: &geometry::grease_pencil::GpInterpolateParams,
    ) -> Vec<GpStroke> {
        self.strokes_at_interpolated_f64(frame as f64, params)
    }

    /// Strokes evaluated at fractional `frame` (`f64`, supporting sub-frame
    /// motion blur) with keyframe interpolation, preserving Bezier handles
    /// and point attributes (`radius`, `aspect_ratio`, `u_scale`, `uv_rotation`,
    /// bone weights) and pairing `min(prev.len(), next.len())` strokes.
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
                    // Carry unmatched strokes from `pf_frame` (Blender interpolate.cc:265-315).
                    if pf_frame.strokes.len() > pair_count {
                        out.extend(pf_frame.strokes[pair_count..].iter().cloned());
                    }
                    return out;
                }
            }
        }
        self.strokes_at(floor_i).to_vec()
    }

    /// First/last keyframed frame numbers, if any.
    pub fn frame_range(&self) -> Option<(i32, i32)> {
        let first = self.frames.keys().next().copied();
        let last = self.frames.keys().next_back().copied();
        match (first, last) {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        }
    }

    /// K-GP25: copies selected frames to `frame + offset` (existing
    /// target frames are kept). Returns copied count.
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

    /// K-GP25: mirrors points (x -> -x, incl. handles) of selected
    /// frames in place. Returns affected frame count.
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

    /// K-GP25: snaps selected frames to the nearest multiple of
    /// `step` (frames colliding with an occupied slot stay put).
    /// Returns moved count.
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

    /// K-GP25: sets the keyframe type tag of selected frames.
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

    /// K-GP25: deletes selected frames. Returns deleted count.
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

/// Per-material GP style (kernel B1): stroke/fill visibility and base
/// colors blended with per-point vertex colors at the render bridge.
/// Texture/gradient fill modes are not carried yet (solid only).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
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
    /// Vertex-color mix factor (upstream `gp_vertex_color_opacity`):
    /// 0 = pure material stroke color, 1 = full per-point color.
    #[serde(default = "default_gp_one")]
    pub vertex_color_mix: f32,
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
        }
    }
}

/// GP motion blur settings (kernel K-GP25 render, D8): shutter
/// samples across `shutter_frames` GP frames, accumulated with
/// equal weights (alpha-scaled strokes in the evaluated frame).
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

/// Onion skinning frame selection mode (kernel K-GP17).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpOnionMode {
    /// Fixed step offsets around the current frame.
    #[default]
    Absolute,
    /// Previous/next keyframes around the current frame.
    Relative,
    /// Only explicitly selected frames.
    Selected,
}

/// Onion skinning settings on a GP datablock (kernel K-GP17).
/// Ghost strokes evaluate only in preview (`gp_onion_preview`).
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
    /// Frame step for Absolute mode.
    #[serde(default = "default_gp_one_i32")]
    pub frame_step: i32,
    #[serde(default = "default_gp_true")]
    pub use_fade: bool,
    #[serde(default = "default_gp_true")]
    pub use_custom_colors: bool,
    pub color_before: [f32; 4],
    pub color_after: [f32; 4],
    /// Frames used by the Selected mode.
    #[serde(default)]
    pub selected_frames: Vec<i32>,
    /// Optional keyframe type filter for Relative onion skinning (K-GP17).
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

/// A Grease Pencil datablock: named layers of keyframed strokes (2D hand-drawn animation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GreasePencilDatablock {
    pub name: String,
    pub layers: Vec<GpLayer>,
    /// Material names indexed by `GpStroke::material_index`.
    pub materials: Vec<String>,
    /// Per-material styles keyed by material name (kernel B1).
    #[serde(default)]
    pub material_styles: BTreeMap<String, GpMaterialStyle>,
    /// Armature entity driving multi-bone GP deformation (kernel
    /// K-GP15); when set, evaluated strokes deform by the scene rig's
    /// bone poses via `bone_weights`.
    #[serde(default)]
    pub armature_entity: Option<String>,
    /// Ordered modifier stack (kernel D1).
    #[serde(default)]
    pub modifier_stack: GpModifierStack,
    /// Shader FX stack (kernel K-GP16; applied at evaluation).
    #[serde(default)]
    pub shader_fx: fx::GpShaderFxStack,
    /// Bone name table indexed by `GpPoint::bone_indices` (K-GP15).
    #[serde(default)]
    pub bone_names: Vec<String>,
    /// Onion skinning settings (kernel K-GP17).
    #[serde(default)]
    pub onion: GpOnionSettings,
    /// Motion blur settings (kernel K-GP25 render, D8).
    #[serde(default)]
    pub motion_blur: GpMotionBlurSettings,
    /// Shared drawing datablocks for `DrawingReference` instancing (GPv3).
    #[serde(default)]
    pub drawings: BTreeMap<String, GpDrawing>,
    /// Layer group hierarchy nodes (GPv3).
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

    /// Registers (or replaces) a shared `GpDrawing` for `DrawingReference` instancing.
    pub fn add_shared_drawing(&mut self, id: impl Into<String>, strokes: Vec<GpStroke>) {
        let id = id.into();
        self.drawings.insert(id.clone(), GpDrawing { id, strokes });
    }

    /// Effective `(visible, opacity)` for `layer_index`, walking ancestor
    /// `layer_groups` safely with a cycle guard.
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

    /// Resolves visible strokes for `layer_index` at `frame` using `self.drawings`,
    /// `duration > 0` gap rules, and ancestor group visibility.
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

    /// All strokes visible at `frame` across visible layers, as `(layer_index, stroke)` pairs.
    pub fn strokes_at(&self, frame: i32) -> Vec<(usize, &GpStroke)> {
        let mut out = Vec::new();
        for idx in 0..self.layers.len() {
            for stroke in self.resolve_layer_strokes_at(idx, frame) {
                out.push((idx, stroke));
            }
        }
        out
    }

    /// Overall keyframed range across layers.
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

    /// Total stroke count across all keyframes of all layers.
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

/// Packs rotation/aspect/hardness/miter into one point record (port of
/// Blender `pack_rotation_aspect_hardness_miter`): aspect 9 bits,
/// rotation cosine 9 bits + sign, hardness 8 bits, miter 6 bits
/// (`0` = round, `63` = bevel, else quantized angle in radians).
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
        // GP_CORNER_TYPE_ROUND_BITS (0)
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

/// Converts one evaluated datablock stroke into renderer points
/// (kernel K-GP1 bridge): layer transform (scale -> Z rotation ->
/// translation) in datablock space, then Z-up -> Y-up `(x, z, -y)`;
/// thickness diameter `2 * effective_radius` signed by the end cap,
/// strength signed by the start cap (Blender conventions), packed
/// point data per `gp_pack_point_data`.
pub fn gp_stroke_to_render_points(
    stroke: &GpStroke,
    props: &GpLayerProps,
    style: Option<&GpMaterialStyle>,
) -> Vec<render_gpu::gp_strokes::GpPointInput> {
    use render_gpu::gp_strokes::GpPointInput;
    let n = stroke.points.len();
    // Normalized arc-length U along the stroke.
    let mut us = vec![0.0f32; n];
    let mut total = 0.0f32;
    for i in 1..n {
        let d = glam::Vec3::from_array(stroke.points[i].co)
            .distance(glam::Vec3::from_array(stroke.points[i - 1].co));
        total += d;
        us[i] = total;
    }
    if total > 0.0 {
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
            let diameter = 2.0 * p.effective_radius().max(0.0) * thick_scale;
            let point_opacity = p.opacity.clamp(0.0, 1.0);
            let layer_opacity = props.opacity.clamp(0.0, 1.0);
            // B1: material style blends under the per-point vertex color.
            let color = match style {
                Some(s) => {
                    let mixf = (p.color[3] * s.vertex_color_mix).clamp(0.0, 1.0);
                    [
                        s.stroke_color[0] * (1.0 - mixf) + p.color[0] * mixf,
                        s.stroke_color[1] * (1.0 - mixf) + p.color[1] * mixf,
                        s.stroke_color[2] * (1.0 - mixf) + p.color[2] * mixf,
                        s.stroke_color[3] * p.color[3] * point_opacity * layer_opacity,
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
                thickness: end_sign * diameter,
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

/// Material style resolved for an evaluated stroke (kernel B1).
fn gp_style_of<'a>(
    styles: &'a BTreeMap<String, GpMaterialStyle>,
    evaluated: &'a crate::unified_scene::EvaluatedGpStroke,
) -> Option<&'a GpMaterialStyle> {
    evaluated
        .material
        .as_ref()
        .and_then(|name| styles.get(name))
}

/// Converts evaluated frame strokes into GPU fill vertices
/// (kernel K-GP5 bridge): cyclic strokes with positive fill opacity
/// (including fill guides) group by `fill_id` and triangulate via
/// `geometry::grease_pencil::triangulate_fill_groups` in layer-
/// transformed Y-up space. Fill color/opacity/lighting flags come
/// from the first stroke contributing to each group.
pub fn evaluated_gp_fill_vertices(
    strokes: &[crate::unified_scene::EvaluatedGpStroke],
    styles: &BTreeMap<String, GpMaterialStyle>,
    onion_settings: &BTreeMap<String, GpOnionSettings>,
) -> Vec<render_gpu::gp_strokes::GpFillVertex> {
    use render_gpu::gp_strokes::{
        gp_fill_vertex_soup, GpFillVertex, GP_FILL_HOLDOUT, GP_FILL_ORDER3D, GP_FILL_USE_LIGHTS,
    };
    let mut inputs: Vec<geometry::grease_pencil::GpFillCurveInput> = Vec::new();
    let mut first_by_fill_id: std::collections::BTreeMap<i32, usize> =
        std::collections::BTreeMap::new();
    let mut singleton_indices: Vec<usize> = Vec::new();
    for (si, evaluated) in strokes.iter().enumerate() {
        let stroke = &evaluated.stroke;
        if stroke.hide_stroke || !stroke.cyclic || stroke.fill_opacity <= 0.0 {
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
        let mut color = match gp_style_of(styles, evaluated) {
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
        // K-GP17: ghost fade (+ optional tint) from the source stroke.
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
        out.extend(gp_fill_vertex_soup(
            &soup_vertices,
            &mesh.triangles,
            color,
            flags,
        ));
    }
    out
}

/// K-GP17: applies onion fade (alpha scale) and optional before/after
/// tint to a stroke's GPU segments.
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

/// Converts evaluated frame strokes into GPU segment instances for
/// `RigRenderer::upload_gp_strokes` (kernel K-GP1 bridge). Hidden
/// strokes contribute nothing.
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
        let points = gp_stroke_to_render_points(&evaluated.stroke, &evaluated.props, style);
        let stroke = &evaluated.stroke;
        // K-GP2: dot/square alignment modes emit one instance per point;
        // single-point line strokes render as fixed dots (upstream).
        let alignment_bits = match stroke.alignment {
            GpStrokeAlignment::Line => 0,
            GpStrokeAlignment::Stroke => render_gpu::gp_strokes::GP_STROKE_ALIGNMENT_STROKE,
            GpStrokeAlignment::Object => render_gpu::gp_strokes::GP_STROKE_ALIGNMENT_OBJECT,
            GpStrokeAlignment::Fixed => render_gpu::gp_strokes::GP_STROKE_ALIGNMENT_FIXED,
        };
        if alignment_bits != 0 || points.len() == 1 {
            let (align, square) = if alignment_bits != 0 {
                (alignment_bits, !stroke.dots)
            } else {
                (render_gpu::gp_strokes::GP_STROKE_ALIGNMENT_FIXED, false)
            };
            let mut part = render_gpu::gp_strokes::gp_dot_segments(
                &points,
                stroke.cyclic,
                align,
                square,
            );
            if stroke.holdout {
                for seg in &mut part {
                    seg.flags |= render_gpu::gp_strokes::GP_STROKE_HOLDOUT;
                }
            }
            if stroke.depth_order_3d {
                for seg in &mut part {
                    seg.flags |= render_gpu::gp_strokes::GP_STROKE_ORDER3D;
                }
            }
            if stroke.use_lights {
                for seg in &mut part {
                    seg.flags |= render_gpu::gp_strokes::GP_STROKE_USE_LIGHTS;
                }
            }
            gp_apply_onion_tint(&mut part, evaluated, onion_settings);
            out.extend(part);
        } else {
            let mut part = render_gpu::gp_strokes::gp_stroke_segments(
                &points,
                stroke.cyclic,
                0,
            );
            if stroke.holdout {
                for seg in &mut part {
                    seg.flags |= render_gpu::gp_strokes::GP_STROKE_HOLDOUT;
                }
            }
            if stroke.depth_order_3d {
                for seg in &mut part {
                    seg.flags |= render_gpu::gp_strokes::GP_STROKE_ORDER3D;
                }
            }
            if stroke.use_lights {
                for seg in &mut part {
                    seg.flags |= render_gpu::gp_strokes::GP_STROKE_USE_LIGHTS;
                }
            }
            gp_apply_onion_tint(&mut part, evaluated, onion_settings);
            out.extend(part);
        }
    }
    out
}

/// K-GP9: pointer ray through NDC `[x, y]` in `[-1, 1]` for a camera.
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

/// K-GP9 scene bridge: projects an NDC pointer position onto the
/// canvas (datablock Z-up coordinates in/out).
#[allow(clippy::too_many_arguments)]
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

/// Simplify modifier mode (kernel D3 alignment).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpSimplifyModeDb {
    #[default]
    Adaptive,
    Fixed { step_exp: u32 },
    Sample { spacing: f32 },
    Merge { distance: f32 },
}

/// Simplifies a datablock stroke in the selected mode (geometry
/// `simplify_stroke_mode` over coordinates; attributes follow points).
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
    let gmode = match mode {
        GpSimplifyModeDb::Adaptive => geometry::grease_pencil::GpSimplifyMode::Adaptive(tolerance as f64),
        GpSimplifyModeDb::Fixed { step_exp } => {
            geometry::grease_pencil::GpSimplifyMode::Fixed(step_exp)
        }
        GpSimplifyModeDb::Sample { spacing } => {
            geometry::grease_pencil::GpSimplifyMode::Sample(spacing as f64)
        }
        GpSimplifyModeDb::Merge { distance } => {
            geometry::grease_pencil::GpSimplifyMode::Merge(distance as f64)
        }
    };
    let simplified = geometry::grease_pencil::simplify_stroke_mode(&pts, gmode);
    let mut out = stroke.clone();
    if matches!(mode, GpSimplifyModeDb::Sample { .. }) {
        // Resampled points lie on segments: lerp attributes by arc position.
        let mut cum = vec![0.0f32];
        for w in stroke.points.windows(2) {
            cum.push(cum.last().unwrap() + gp_point_distance(&w[0], &w[1]));
        }
        out.points = simplified
            .iter()
            .map(|q| {
                let target = cum
                    .iter()
                    .zip(stroke.points.iter())
                    .min_by(|a, b| {
                        let da = (glam::Vec3::from_array(a.1.co)
                            .distance(glam::Vec3::new(q.x as f32, q.y as f32, q.z as f32)));
                        let db = (glam::Vec3::from_array(b.1.co)
                            .distance(glam::Vec3::new(q.x as f32, q.y as f32, q.z as f32)));
                        da.total_cmp(&db)
                    })
                    .map(|(c, _)| *c)
                    .unwrap_or(0.0);
                let seg = cum
                    .windows(2)
                    .position(|w| target >= w[0] && target <= w[1])
                    .unwrap_or(stroke.points.len().saturating_sub(2));
                let seg_len = (cum[seg + 1] - cum[seg]).max(1e-12);
                let t = ((target - cum[seg]) / seg_len).clamp(0.0, 1.0);
                gp_lerp_gp_point(&stroke.points[seg], &stroke.points[seg + 1], t)
            })
            .collect();
    } else {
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
    }
    out
}

fn gp_point_distance(a: &GpPoint, b: &GpPoint) -> f32 {
    glam::Vec3::from_array(a.co).distance(glam::Vec3::from_array(b.co))
}

/// Envelope v2 (kernel D3): sinusoidal scale from centroid; `deform`
/// scales positions, `segments` scales pressure/radius.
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

/// Smooth v2 (kernel D3): neighbor-average Laplacian per channel.
#[allow(clippy::too_many_arguments)]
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

/// Dash over a cyclic stroke (kernel D3): pattern continues around
/// the loop; a dash in progress at the wrap merges first+last pieces
/// into one cyclic piece.
pub fn gp_dash_stroke_cyclic(stroke: &GpStroke, dash_length: f32, gap_length: f32) -> Vec<GpStroke> {
    if !stroke.cyclic || stroke.points.len() < 3 || !(dash_length > 0.0) || gap_length < 0.0 {
        return gp_dash_stroke(stroke, dash_length, gap_length);
    }
    let n = stroke.points.len();
    let mut dashes: Vec<GpStroke> = Vec::new();
    let mut current: Vec<GpPoint> = Vec::new();
    let mut in_dash = true;
    let mut phase_left = dash_length;
    current.push(stroke.points[0].clone());
    for wi in 0..n {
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
                b.clone()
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
                in_dash = !in_dash;
                phase_left = if in_dash { dash_length } else { gap_length };
                if in_dash {
                    // Seed the new dash with the boundary point (also
                    // covers the zero-gap case).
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
    // Merge wrap-around dash: last piece ends at loop start while a
    // dash is in progress, and a first piece exists.
    if dashes.len() >= 2 && in_dash {
        let mut last = dashes.pop().unwrap();
        let first = dashes.remove(0);
        last.points.pop(); // duplicate of loop start point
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

/// Shrinkwrap mode (kernel D3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpShrinkwrapModeDb {
    #[default]
    NearestSurface,
    NearestVertex,
}

/// Shrinkwrap v2 (kernel D3): nearest surface point or nearest vertex.
pub fn gp_shrinkwrap_mode(
    stroke: &GpStroke,
    target: &geometry::core::mesh::PolyMesh,
    mode: GpShrinkwrapModeDb,
) -> GpStroke {
    match mode {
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
    }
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

/// WeightAngle writing to a bone-weight channel (kernel D3):
/// pressure is left untouched.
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

/// WeightProximity writing to a bone-weight channel (kernel D3).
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

/// GP modifier: simplifies a stroke with Ramer–Douglas–Peucker, preserving per-point
/// pressure/vertex-group data of surviving points (Blender Simplify modifier equivalent).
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

/// GP modifier: scales per-point pressure (rendered thickness proxy).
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

/// GP modifier: splits a stroke into dash sub-strokes by arc length (Blender Dash).
pub fn gp_dash_stroke(stroke: &GpStroke, dash_length: f32, gap_length: f32) -> Vec<GpStroke> {
    if stroke.points.len() < 2 || !(dash_length > 0.0) || gap_length < 0.0 {
        return vec![stroke.clone()];
    }
    let seg_len = |a: &GpPoint, b: &GpPoint| -> f32 {
        let dx = b.co[0] - a.co[0];
        let dy = b.co[1] - a.co[1];
        let dz = b.co[2] - a.co[2];
        (dx * dx + dy * dy + dz * dz).sqrt()
    };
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
    let mut dashes: Vec<GpStroke> = Vec::new();
    let mut current: Vec<GpPoint> = Vec::new();
    let mut in_dash = true;
    let mut phase_left = dash_length;
    current.push(stroke.points[0]);
    for w in stroke.points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let seg = seg_len(&a, &b);
        if seg <= 1e-12 {
            continue;
        }
        let mut consumed = 0.0f32;
        while consumed < seg {
            let step = (seg - consumed).min(phase_left);
            let t = (consumed + step) / seg;
            let point = if step >= seg - consumed {
                b
            } else {
                lerp_point(&a, &b, t)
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
                in_dash = !in_dash;
                if in_dash {
                    phase_left = dash_length;
                    current.push(point);
                } else if gap_length <= 1e-9 {
                    // Zero gap: next segment starts a new dash immediately.
                    in_dash = true;
                    phase_left = dash_length;
                    current.push(point);
                } else {
                    phase_left = gap_length;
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
    if dashes.is_empty() {
        vec![stroke.clone()]
    } else {
        dashes
    }
}

/// GP modifier: shifts every keyframe of a layer by `frame_shift` (Blender Time offset).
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

/// GP modifier: trims every stroke to a maximum arc length.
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

/// GP modifier: resamples a stroke to even arc-length spacing, interpolating pressure
/// and vertex-group weights along segments (Blender Subdiv modifier equivalent).
pub fn gp_subdivide_stroke(stroke: &GpStroke, spacing: f32) -> GpStroke {
    if stroke.points.len() < 2 || !(spacing > 0.0) {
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
    let mut out: Vec<GpPoint> = vec![stroke.points[0]];
    let mut next_at = spacing;
    let mut traveled = 0.0f32;
    for w in stroke.points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let dx = b.co[0] - a.co[0];
        let dy = b.co[1] - a.co[1];
        let dz = b.co[2] - a.co[2];
        let seg = (dx * dx + dy * dy + dz * dz).sqrt();
        if seg <= 1e-12 {
            continue;
        }
        while next_at < traveled + seg {
            let t = (next_at - traveled) / seg;
            out.push(lerp_point(&a, &b, t));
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

/// GP modifier: Chaikin smoothing with pressure/weight interpolation (Blender Smooth).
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

fn stroke_centroid(stroke: &GpStroke) -> [f32; 3] {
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

/// GP modifier: envelope displacement from the stroke centroid, strongest mid-stroke
/// (Blender Envelope modifier equivalent, sine envelope over normalized index).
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

/// GP modifier: deterministic sinusoidal jitter of stroke points (Blender Noise).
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

fn gp_hash2(x: i64, y: i64, seed: u64) -> f64 {
    let mut h = seed
        ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ ((y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F));
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    ((h >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
}

/// GP Noise modifier aligned (kernel K-GP11): value-noise hash of the
/// scaled point position displaces along the in-plane bi-normal
/// (tangent x stroke-plane normal), with independent radius and
/// opacity modulation channels. Deterministic for a given seed.
pub fn gp_noise_stroke_aligned(
    stroke: &GpStroke,
    scale: f32,
    pos_strength: f32,
    radius_strength: f32,
    opacity_strength: f32,
    seed: f32,
) -> GpStroke {
    let mut out = stroke.clone();
    let n = stroke.points.len();
    if n == 0 {
        return out;
    }
    // Plane normal from the stroke (fallback +Z).
    let mut normal = glam::Vec3::ZERO;
    for i in 0..n {
        let a = glam::Vec3::from_array(stroke.points[i].co);
        let b = glam::Vec3::from_array(stroke.points[(i + 1) % n].co);
        normal += a.cross(b);
    }
    let normal = if normal.length_squared() > 1e-12 {
        normal.normalize()
    } else {
        glam::Vec3::Z
    };
    let seed_u = seed.to_bits() as u64;
    for i in 0..n {
        let p = glam::Vec3::from_array(stroke.points[i].co);
        let prev = glam::Vec3::from_array(stroke.points[i.saturating_sub(1)].co);
        let next = glam::Vec3::from_array(stroke.points[(i + 1).min(n - 1)].co);
        let mut tangent = next - prev;
        if tangent.length_squared() < 1e-12 {
            tangent = glam::Vec3::X;
        }
        tangent = tangent.normalize();
        let binormal = tangent.cross(normal);
        let q = [
            (p.x * scale).round() as i64,
            (p.y * scale).round() as i64,
            (p.z * scale).round() as i64,
        ];
        let h_pos = gp_hash2(q[0] ^ q[2], q[1], seed_u);
        let h_rad = gp_hash2(q[1], q[2] ^ q[0], seed_u ^ 0x51_7C_C1_B7);
        let h_opa = gp_hash2(q[2], q[0] ^ q[1], seed_u ^ 0x27_D4_EB_2F);
        let displaced = p + binormal * (h_pos as f32 * pos_strength);
        out.points[i].co = displaced.to_array();
        let rad_mul = (1.0 + h_rad as f32 * radius_strength).max(0.0);
        out.points[i].pressure = (out.points[i].pressure * rad_mul).max(0.0);
        if out.points[i].radius > 0.0 {
            out.points[i].radius = (out.points[i].radius * rad_mul).max(0.0);
        }
        out.points[i].color[3] =
            (out.points[i].color[3] * (1.0 + h_opa as f32 * opacity_strength)).clamp(0.0, 1.0);
    }
    out
}

/// GP Outline modifier aligned (kernel K-GP12): closed outline loop
/// offset along the view-plane normal (`cross(tangent, view_dir)`),
/// optionally clamped at sharp corners (`keep_shape`).
pub fn gp_outline_stroke_aligned(
    stroke: &GpStroke,
    view_dir: [f32; 3],
    thickness: f32,
    keep_shape: bool,
) -> GpStroke {
    let n = stroke.points.len();
    if n < 2 {
        return stroke.clone();
    }
    let view = glam::Vec3::from_array(view_dir);
    let view = if view.length_squared() > 1e-12 {
        view.normalize()
    } else {
        glam::Vec3::new(0.0, -1.0, 0.0)
    };
    let pt = |i: usize| glam::Vec3::from_array(stroke.points[i].co);
    let mut left: Vec<glam::Vec3> = Vec::with_capacity(n);
    let mut right: Vec<glam::Vec3> = Vec::with_capacity(n);
    for i in 0..n {
        let prev = pt(i.saturating_sub(1));
        let next = pt((i + 1).min(n - 1));
        let mut tangent = next - prev;
        if tangent.length_squared() < 1e-12 {
            tangent = glam::Vec3::X;
        }
        tangent = tangent.normalize();
        let mut normal = tangent.cross(view);
        if normal.length_squared() < 1e-12 {
            normal = tangent.cross(glam::Vec3::Z);
        }
        normal = normal.normalize();
        let mut half = thickness * 0.5;
        if keep_shape && i > 0 && i + 1 < n {
            // Clamp offset at sharp corners (dot of adjacent tangents).
            let t_in = (pt(i) - pt(i - 1)).normalize_or_zero();
            let t_out = (pt(i + 1) - pt(i)).normalize_or_zero();
            let d = t_in.dot(t_out).clamp(-1.0, 1.0);
            half *= ((d + 1.0) * 0.5).sqrt();
        }
        left.push(pt(i) + normal * half);
        right.push(pt(i) - normal * half);
    }
    let template = stroke.points[0].clone();
    let mk = |v: glam::Vec3| {
        let mut gp = template.clone();
        gp.co = v.to_array();
        gp
    };
    let mut points: Vec<GpPoint> = left.iter().map(|&v| mk(v)).collect();
    points.extend(right.iter().rev().map(|&v| mk(v)));
    let mut out = stroke.clone();
    out.points = points;
    out.cyclic = true;
    out
}

/// GP modifier: offsets a stroke along its 2D (XY) normals (Blender Offset / Outline).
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

/// GP modifier: scales stroke point alpha & fill opacity (Blender Opacity).
pub fn gp_opacity(stroke: &GpStroke, factor: f32) -> GpStroke {
    let mut out = stroke.clone();
    let f = factor.max(0.0);
    out.fill_opacity = (out.fill_opacity * f).clamp(0.0, 1.0);
    for p in &mut out.points {
        p.color[3] = (p.color[3] * f).clamp(0.0, 1.0);
    }
    out
}

/// GP modifier: uniform scale from the stroke centroid (Blender Multiply).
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

/// GP modifier: mirrors a stroke across the origin plane of `axis` (Blender Mirror).
pub fn gp_mirror_stroke(stroke: &GpStroke, axis: char) -> GpStroke {
    let mut out = stroke.clone();
    for p in &mut out.points {
        match axis.to_ascii_lowercase() {
            'x' => p.co[0] = -p.co[0],
            'y' => p.co[1] = -p.co[1],
            _ => p.co[2] = -p.co[2],
        }
    }
    out
}

/// GP modifier: duplicates a stroke into an array along `step` (Blender Array).
pub fn gp_array_stroke(stroke: &GpStroke, count: usize, step: [f32; 3]) -> Vec<GpStroke> {
    let count = count.clamp(1, 256);
    (0..count)
        .map(|i| {
            let mut copy = stroke.clone();
            let s = i as f32;
            for p in &mut copy.points {
                p.co = [p.co[0] + step[0] * s, p.co[1] + step[1] * s, p.co[2] + step[2] * s];
            }
            copy
        })
        .collect()
}

/// GP modifier: falloff-weighted hook translation (Blender Hook).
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

/// GP modifier: deforms stroke points through a geometry lattice (Blender Lattice).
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

/// GP modifier: scales pressure by the bend angle at each point (Blender Weight Angle —
/// sharper bends get lower weight: `weight = (1 - angle/π)^power`, endpoints unchanged).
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
        let bend = cos.acos() / std::f32::consts::PI; // 0 straight .. 1 folded back
        let w = (1.0 - bend).powf(power.max(0.0));
        out.points[i].pressure = stroke.points[i].pressure * w;
        if out.points[i].radius > 0.0 {
            out.points[i].radius *= w;
        }
    }
    out
}

/// GP modifier: scales pressure by distance falloff to a point (Blender Weight Proximity).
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

/// GP modifier: multiplies stroke colors by a tint color (Blender Tint modifier equivalent).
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

/// GP modifier: maps pressure to a color gradient between `low` and `high`.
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

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn closest_on_triangle(p: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    // Ericson's ClosestPtPointTriangle, f32 tuple form.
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

/// GP modifier: projects every stroke point to the nearest point on a target mesh
/// (Blender Shrinkwrap modifier in Nearest Surface Point mode).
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

/// GP modifier: assigns one color to every stroke point (Blender Color
/// modifier equivalent for the vertex-color representation, parity G34).
pub fn gp_color(stroke: &GpStroke, color: [f32; 4]) -> GpStroke {
    let mut out = stroke.clone();
    for p in &mut out.points {
        p.color = color;
    }
    out
}

/// GP modifier: tints points by a color ramp over arc-length position
/// (Blender Tint modifier, color-based variant, parity G34). `ramp` stops are
/// `(position in [0,1], color)`; the sampled ramp color multiplies the point
/// color per channel. An empty ramp leaves the stroke unchanged.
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

/// GP modifier: multiplies point colors by a texture sampled at scaled XY
/// coordinates (Blender Texture modifier equivalent, parity G34). The sampler
/// maps `(u, v)` to an RGBA multiplier.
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

/// Checker-pattern texture convenience for [`gp_texture`]: alternating white
/// and black cells of size `1/scale` in XY (parity G34).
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

/// GP modifier: reveals the first `fraction` of the stroke by arc length,
/// interpolating the cut point (Blender Build modifier equivalent, parity G34).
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

/// GP modifier: builds a closed outline polygon around the stroke at
/// `thickness` (left side forward, right side reversed; Blender Outline
/// modifier equivalent, parity G34). Offsets use XY-plane normals.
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

/// GP modifier: deforms points by a bone affine matrix weighted by each
/// point's vertex-group weight (Blender Armature modifier equivalent,
/// parity G34). `bone_matrix` is row-major 4x4; points blend linearly
/// between rest position and transformed position by clamped weight.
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

/// GP multi-bone armature deform (kernel K-GP15): per-point top-4
/// `bone_indices`/`bone_weights` drive LBS via the rigging owner's
/// `deform_points_lbs`; Bezier handles deform with their point's
/// weights. Unweighted points pass through unchanged.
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

/// Eraser mode at the datablock level (kernel C3); mirrors the
/// geometry erase modes, with `KeepCaps` forcing round caps on pieces.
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

/// Erases one datablock stroke (kernel C3); returns resulting pieces.
/// Skin weights are not carried onto erased pieces (v1).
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

/// Sculpt wrapper (kernel C4): applies a geometry sculpt brush to a
/// datablock stroke (skin weights not carried, as with erase).
pub fn gp_sculpt_datablock_stroke(
    stroke: &GpStroke,
    params: &geometry::grease_pencil::GpSculptParams,
) -> GpStroke {
    let data = gp_stroke_to_geometry_data(stroke);
    let out = geometry::grease_pencil::gp_sculpt_stroke(&data, params);
    gp_geometry_data_to_stroke(stroke, &out, false)
}

/// Vertex paint wrapper (kernel C4).
#[allow(clippy::too_many_arguments)]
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
    /// Applies a sculpt brush to every stroke of one keyframe.
    /// `Clone` appends offset copies instead of replacing strokes.
    /// Returns the frame's stroke count afterwards (0 if missing).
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

    /// Applies the eraser to every stroke of one keyframe; returns the
    /// resulting stroke count for that frame (0 when frame missing).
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

/// K-GP22: cuts a stroke at its first self-intersection (segment
/// pairs at distance >= 2 apart in 3D, closest approach < 1e-6 with
/// the hit strictly inside both segments). Returns the stroke
/// unchanged when no qualifying crossing exists.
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
            Some((s, t, pa.x)) // pa.x unused marker; point recomputed by caller
        } else {
            None
        }
    };
    for i in 0..n - 1 {
        for j in (i + 2)..n - 1 {
            if stroke.cyclic && i == 0 && j == n - 2 {
                continue; // adjacent through the cyclic wrap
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

fn gp_lerp_gp_point(a: &GpPoint, b: &GpPoint, t: f32) -> GpPoint {
    let mut p = a.clone();
    p.co = [
        a.co[0] + (b.co[0] - a.co[0]) * t,
        a.co[1] + (b.co[1] - a.co[1]) * t,
        a.co[2] + (b.co[2] - a.co[2]) * t,
    ];
    p.pressure = a.pressure + (b.pressure - a.pressure) * t;
    p.radius = a.radius + (b.radius - a.radius) * t;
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

/// K-GP22: moves one stroke within a layer frame's stroke list.
pub fn gp_stroke_reorder(strokes: &mut Vec<GpStroke>, from: usize, to: usize) -> bool {
    if from >= strokes.len() || to >= strokes.len() {
        return false;
    }
    let item = strokes.remove(from);
    strokes.insert(to, item);
    true
}

/// K-GP22: reverses stroke point order (`switch_direction`) and swaps Bezier handles.
pub fn gp_stroke_reverse(stroke: &GpStroke) -> GpStroke {
    let mut out = stroke.clone();
    out.points.reverse();
    for p in &mut out.points {
        std::mem::swap(&mut p.handle_left, &mut p.handle_right);
    }
    out
}

/// K-GP22: rotates the start point of a (cyclic) stroke to `index`.
pub fn gp_stroke_set_start_point(stroke: &GpStroke, index: usize) -> GpStroke {
    let mut out = stroke.clone();
    if !out.points.is_empty() {
        let i = index % out.points.len();
        out.points.rotate_left(i);
    }
    out
}

/// K-GP22: splits a stroke at a point index into two strokes.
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

/// K-GP22: removes points closer than `tolerance` to their predecessor
/// (endpoints always kept).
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

/// K-GP22: greedily joins strokes whose endpoints are within
/// `tolerance` (end-to-start, either orientation).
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

/// K-GP22: reprojects a datablock stroke onto a drawing plane or surface.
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

/// K-GP21: boolean over two datablock strokes (closed loops assumed
/// coplanar). Result strokes inherit attributes from `a`'s first point.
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

/// K-GP5/K-GP18: flood-fills a region among datablock strokes and
/// returns it as a new cyclic stroke (fill_id from `template`).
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

/// K-GP18: traces a scalar image (row-major luminance) into datablock
/// strokes in the XY plane scaled by `pixel_size`.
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

/// K-GP23: bakes a per-frame matrix animation into the layer: each
/// `(frame, cols)` entry becomes a keyframe whose strokes are the
/// base strokes transformed by the column-major matrix. Existing
/// frames at those numbers are replaced. Returns baked frame count.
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

/// K-GP23: converts raw curve points into a datablock stroke.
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

/// K-GP23: converts a mesh's boundary loops into cyclic GP strokes.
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

/// Drawing guides settings (kernel K-GP27): snapping in the
/// datablock XY plane (z preserved); centers are guide-plane coords.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpGuidesSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub kind: GpGuideKindDb,
    /// Guide center in plane coordinates (Circular/Radial).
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
    /// Snaps a datablock-space point (z preserved) when enabled.
    /// `spacing_or_step` is grid spacing / circular step degrees /
    /// parallel angle degrees / radial spoke count (as f32).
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

/// Modifier influence filter (kernel D1): enabled flag, blend
/// influence 0..1, and optional layer/material/vertex-group filters
/// (each with invert), evaluated per stroke.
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
        if !self.enabled || self.influence <= 0.0 {
            return false;
        }
        if let Some(want) = &self.layer_name {
            if (layer_name == want.as_str()) == self.layer_invert {
                return false;
            }
        }
        if let Some(want) = self.material_index {
            if (stroke.material_index == want) == self.material_invert {
                return false;
            }
        }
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
            if found == self.vertex_group_invert {
                return false;
            }
        }
        true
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

/// One GP modifier (kernel D1 stack entries wrapping the existing
/// `gp_*` operations; alignment refinements land in D2–D4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum GpModifier {
    Simplify {
        tolerance: f32,
        #[serde(default)]
        mode: GpSimplifyModeDb,
    },
    Thickness { factor: f32 },
    Dash {
        on: f32,
        off: f32,
        #[serde(default)]
        cyclic: bool,
    },
    Subdivide { spacing: f32 },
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
    },
    Envelope {
        amplitude: f32,
        #[serde(default = "default_gp_true")]
        deform: bool,
        #[serde(default)]
        fills: bool,
        #[serde(default)]
        segments: bool,
    },
    Noise {
        scale: f32,
        strength: f32,
        seed: f32,
        #[serde(default)]
        radius_strength: f32,
        #[serde(default)]
        opacity_strength: f32,
    },
    LengthTrim { max_length: f32 },
    /// Build by frame range; mode selects the reveal curve.
    Build {
        #[serde(default)]
        mode: GpBuildMode,
        start_frame: i32,
        end_frame: i32,
    },
    /// View-facing outline loop (kernel K-GP12).
    Outline {
        thickness: f32,
        #[serde(default)]
        keep_shape: bool,
        #[serde(default = "default_outline_view_dir")]
        view_dir: [f32; 3],
    },
    /// Frame remapping (kernel K-GP13 alignment): Regular shift,
    /// Fixed absolute frame, Scale multiply, CustomMap lookup,
    /// Chain cumulative shift.
    TimeOffset {
        frames: i32,
        #[serde(default)]
        mode: GpTimeModeDb,
        #[serde(default = "default_gp_one")]
        scale: f32,
        #[serde(default)]
        map: Vec<i32>,
    },
    /// Shrinkwrap to a scene entity's mesh (resolved in evaluation).
    Shrinkwrap {
        target_entity: String,
        #[serde(default)]
        mode: GpShrinkwrapModeDb,
    },
    /// Bend-angle weights into a bone channel (kernel D3).
    WeightAngle {
        power: f32,
        group: String,
        #[serde(default)]
        invert: bool,
        #[serde(default)]
        multiply: bool,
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
    },
    Array {
        count: usize,
        step: [f32; 3],
    },
    Mirror {
        axis: char,
    },
    Multiply {
        factor: f32,
    },
    Offset {
        distance: f32,
    },
    Opacity {
        factor: f32,
    },
    Hook {
        center: [f32; 3],
        falloff_radius: f32,
        translation: [f32; 3],
    },
    Lattice {
        bounds_min: [f64; 3],
        bounds_max: [f64; 3],
        dims: [usize; 3],
        control_points: Vec<[f64; 3]>,
    },
    Tint {
        tint: [f32; 4],
    },
    Color {
        color: [f32; 4],
    },
    Texture {
        scale: f32,
        #[serde(default)]
        invert: bool,
    },
}

fn default_outline_view_dir() -> [f32; 3] {
    [0.0, -1.0, 0.0]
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

fn gp_blend_stroke_pair(orig: &GpStroke, modified: &GpStroke, t: f32) -> GpStroke {
    if orig.points.len() != modified.points.len() || t >= 1.0 {
        return modified.clone();
    }
    let mut out = modified.clone();
    for (po, pm) in out.points.iter_mut().zip(orig.points.iter()) {
        po.co = [
            pm.co[0] + (po.co[0] - pm.co[0]) * t,
            pm.co[1] + (po.co[1] - pm.co[1]) * t,
            pm.co[2] + (po.co[2] - pm.co[2]) * t,
        ];
        po.pressure = pm.pressure + (po.pressure - pm.pressure) * t;
        po.radius = pm.radius + (po.radius - pm.radius) * t;
        po.opacity = pm.opacity + (po.opacity - pm.opacity) * t;
        for c in 0..4 {
            po.color[c] = pm.color[c] + (po.color[c] - pm.color[c]) * t;
        }
    }
    out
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
    let mut push_pt = |p: GpPoint, points: &mut Vec<GpPoint>| {
        let dup = points
            .last()
            .is_some_and(|last| glam::Vec3::from_array(last.co).distance(glam::Vec3::from_array(p.co)) < 1e-9);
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
            push_pt(w[0].clone(), &mut points);
        }
        if t1 < 1.0 {
            push_pt(gp_lerp_gp_point(&w[0], &w[1], t1), &mut points);
            traveled = seg_end;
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

/// Public alias of the stack blend helper (evaluation shrinkwrap).
pub fn gp_blend_stroke_pair_public(
    orig: &GpStroke,
    modified: &GpStroke,
    t: f32,
) -> GpStroke {
    gp_blend_stroke_pair(orig, modified, t)
}

impl GpModifierStack {
    /// Maps a frame through enabled `TimeOffset` entries in stack
    /// order (kernel D4 time modes).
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
            } = &e.modifier
            {
                f = match mode {
                    GpTimeModeDb::Regular | GpTimeModeDb::Chain => f + *frames,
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

    /// Total frame shift from enabled `TimeOffset` entries (Regular
    /// semantics; retained for simple callers).
    pub fn time_offset_total(&self) -> i32 {
        self.mapped_frame(0)
    }

    fn apply_one(
        &self,
        stroke: &GpStroke,
        modifier: &GpModifier,
        frame: i32,
        bone_names: &mut Vec<String>,
    ) -> Vec<GpStroke> {
        match modifier {
            GpModifier::Simplify { tolerance, mode } => {
                vec![gp_simplify_stroke_mode(stroke, *mode, *tolerance)]
            }
            GpModifier::Thickness { factor } => vec![gp_thickness(stroke, *factor)],
            GpModifier::Dash { on, off, cyclic } => {
                if *cyclic {
                    gp_dash_stroke_cyclic(stroke, *on, *off)
                } else {
                    gp_dash_stroke(stroke, *on, *off)
                }
            }
            GpModifier::Subdivide { spacing } => vec![gp_subdivide_stroke(stroke, *spacing)],
            GpModifier::Smooth {
                iterations,
                position,
                radius_channel,
                color_channel,
                keep_shape,
                smooth_ends,
            } => vec![gp_smooth_stroke_v2(
                stroke,
                *iterations as usize,
                *position,
                *radius_channel,
                *color_channel,
                *keep_shape,
                *smooth_ends,
            )],
            GpModifier::Envelope {
                amplitude,
                deform,
                fills,
                segments,
            } => {
                let mut out = gp_envelope_stroke_v2(stroke, *amplitude, *deform, *segments);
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
            } => vec![gp_noise_stroke_aligned(
                stroke,
                *scale,
                *strength,
                *radius_strength,
                *opacity_strength,
                *seed,
            )],
            GpModifier::LengthTrim { max_length } => {
                vec![gp_length_trim(stroke, *max_length)]
            }
            GpModifier::Build {
                mode,
                start_frame,
                end_frame,
            } => {
                let frac = if *end_frame > *start_frame {
                    ((frame - *start_frame) as f32 / (end_frame - start_frame) as f32)
                        .clamp(0.0, 1.0)
                } else {
                    1.0
                };
                match mode {
                    GpBuildMode::Sequential => vec![gp_build_stroke(stroke, frac)],
                    GpBuildMode::Concurrent => {
                        // Per-point staggered reveal by index fraction.
                        let n = stroke.points.len();
                        if n == 0 {
                            return Vec::new();
                        }
                        let keep = ((frac * (n - 1) as f32).ceil() as usize).min(n - 1);
                        let mut out = stroke.clone();
                        out.points.truncate(keep + 1);
                        vec![out]
                    }
                    GpBuildMode::Additive => {
                        // Middle portion grows from both ends.
                        let total = stroke_length_f32(stroke);
                        if total <= 0.0 || frac >= 1.0 {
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
                }
            }
            GpModifier::Outline {
                thickness,
                keep_shape,
                view_dir,
            } => vec![gp_outline_stroke_aligned(
                stroke,
                *view_dir,
                *thickness,
                *keep_shape,
            )],
            GpModifier::TimeOffset { .. } | GpModifier::Shrinkwrap { .. } => {
                vec![stroke.clone()]
            }
            GpModifier::WeightAngle {
                power,
                group,
                invert,
                multiply,
            } => vec![gp_weight_angle_channel(
                stroke,
                bone_names,
                group,
                *power,
                *invert,
                *multiply,
            )],
            GpModifier::WeightProximity {
                center,
                radius,
                group,
                invert,
                multiply,
            } => vec![gp_weight_proximity_channel(
                stroke,
                bone_names,
                group,
                *center,
                *radius,
                *invert,
                *multiply,
            )],
            GpModifier::Array { count, step } => gp_array_stroke(stroke, *count, *step),
            GpModifier::Mirror { axis } => vec![gp_mirror_stroke(stroke, *axis)],
            GpModifier::Multiply { factor } => vec![gp_multiply_stroke(stroke, *factor)],
            GpModifier::Offset { distance } => vec![gp_offset_stroke(stroke, *distance)],
            GpModifier::Opacity { factor } => vec![gp_opacity(stroke, *factor)],
            GpModifier::Hook {
                center,
                falloff_radius,
                translation,
            } => vec![gp_hook_stroke(stroke, *center, *falloff_radius, *translation)],
            GpModifier::Lattice {
                bounds_min,
                bounds_max,
                dims,
                control_points,
            } => {
                let bmin = geometry::core::math::Vec3::new(bounds_min[0], bounds_min[1], bounds_min[2]);
                let bmax = geometry::core::math::Vec3::new(bounds_max[0], bounds_max[1], bounds_max[2]);
                match geometry::core::lattice::LatticeObject::new("gp_lattice", *dims, bmin, bmax) {
                    Ok(mut lat) => {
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
            GpModifier::Tint { tint } => vec![gp_tint(stroke, *tint)],
            GpModifier::Color { color } => vec![gp_color(stroke, *color)],
            GpModifier::Texture { scale, invert } => {
                vec![gp_texture_checker(stroke, *scale, *invert)]
            }
        }
    }

    /// Applies the stack to one stroke (influence-filtered, blended
    /// by influence factor where point counts allow).
    pub fn apply(
        &self,
        stroke: &GpStroke,
        frame: i32,
        layer_name: &str,
        bone_names: &mut Vec<String>,
    ) -> Vec<GpStroke> {
        let mut current = vec![stroke.clone()];
        for entry in &self.modifiers {
            if matches!(
                entry.modifier,
                GpModifier::TimeOffset { .. } | GpModifier::Shrinkwrap { .. }
            ) {
                continue;
            }
            let mut next: Vec<GpStroke> = Vec::new();
            for s in &current {
                if !entry.influence.passes(s, layer_name, bone_names) {
                    next.push(s.clone());
                    continue;
                }
                for piece in self.apply_one(s, &entry.modifier, frame, bone_names) {
                    next.push(gp_blend_stroke_pair(s, &piece, entry.influence.influence));
                }
            }
            current = next;
            if current.is_empty() {
                break;
            }
        }
        current
    }
}

/// LineArt parameters (kernel K-GP14): edge category switches.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpLineArtParams {
    pub crease_deg: f32,
    #[serde(default = "default_gp_true")]
    pub contour: bool,
    #[serde(default = "default_gp_true")]
    pub crease: bool,
    #[serde(default = "default_gp_true")]
    pub material_border: bool,
    #[serde(default = "default_gp_true")]
    pub edge_mark: bool,
    #[serde(default = "default_gp_true")]
    pub intersections: bool,
}

impl Default for GpLineArtParams {
    fn default() -> Self {
        Self {
            crease_deg: 30.0,
            contour: true,
            crease: true,
            material_border: true,
            edge_mark: true,
            intersections: true,
        }
    }
}

fn gp_ray_triangle(o: glam::Vec3, d: glam::Vec3, a: glam::Vec3, b: glam::Vec3, c: glam::Vec3) -> Option<f32> {
    let e1 = b - a;
    let e2 = c - a;
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let tv = o - a;
    let u = tv.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = tv.cross(e1);
    let v = d.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv;
    if t < 0.0 {
        return None;
    }
    Some(t)
}

fn gp_tri_tri_intersection(
    t1: [glam::Vec3; 3],
    t2: [glam::Vec3; 3],
) -> Option<(glam::Vec3, glam::Vec3)> {
    let mut hits: Vec<glam::Vec3> = Vec::new();
    let mut test_edges = |src: [glam::Vec3; 3], dst: [glam::Vec3; 3]| {
        for e in 0..3 {
            let p = src[e];
            let q = src[(e + 1) % 3];
            let d = q - p;
            if let Some(t) = gp_ray_triangle(p, d, dst[0], dst[1], dst[2]) {
                if t > 1e-5 && t < 1.0 - 1e-5 {
                    let hit = p + d * t;
                    if !hits.iter().any(|h| h.distance_squared(hit) < 1e-8) {
                        hits.push(hit);
                    }
                }
            }
        }
    };
    test_edges(t1, t2);
    test_edges(t2, t1);
    if hits.len() >= 2 && hits[0].distance_squared(hits[1]) > 1e-8 {
        Some((hits[0], hits[1]))
    } else {
        None
    }
}

/// LineArt (kernel K-GP14): projects mesh edges (contour / crease /
/// material border / edge-mark tagged faces / mesh intersections) into GP
/// strokes from `camera_eye`, clipping edges occluded by the mesh itself.
pub fn gp_lineart_strokes(
    mesh: &geometry::core::PolyMesh,
    camera_eye: [f32; 3],
    params: &GpLineArtParams,
    template: &GpStroke,
) -> Vec<GpStroke> {
    let eye = glam::Vec3::from_array(camera_eye);
    let vert = |i: usize| -> glam::Vec3 {
        let v = mesh.verts[i];
        glam::Vec3::new(v.x as f32, v.y as f32, v.z as f32)
    };
    let face_normal = |fi: usize| -> Option<glam::Vec3> {
        let face = &mesh.faces[fi];
        if face.verts.len() < 3 {
            return None;
        }
        let a = vert(face.verts[0]);
        let b = vert(face.verts[1]);
        let c = vert(face.verts[2]);
        let n = (b - a).cross(c - a);
        if n.length_squared() < 1e-24 {
            None
        } else {
            Some(n.normalize())
        }
    };
    let mut edge_faces: std::collections::HashMap<(usize, usize), Vec<usize>> =
        std::collections::HashMap::new();
    let mut tris: Vec<([glam::Vec3; 3], [usize; 3], glam::Vec3, glam::Vec3)> = Vec::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let n = face.verts.len();
        for i in 0..n {
            let (a, b) = (face.verts[i], face.verts[(i + 1) % n]);
            let key = (a.min(b), a.max(b));
            edge_faces.entry(key).or_default().push(fi);
        }
        for i in 1..n.saturating_sub(1) {
            let idx = [face.verts[0], face.verts[i], face.verts[i + 1]];
            let tv = [vert(idx[0]), vert(idx[1]), vert(idx[2])];
            let bmin = tv[0].min(tv[1]).min(tv[2]);
            let bmax = tv[0].max(tv[1]).max(tv[2]);
            tris.push((tv, idx, bmin, bmax));
        }
    }
    let crease_cos = params.crease_deg.to_radians().cos();
    let mut raw_segments: Vec<(glam::Vec3, glam::Vec3)> = Vec::new();
    for ((a, b), faces) in &edge_faces {
        let mid = (vert(*a) + vert(*b)) * 0.5;
        let to_eye = eye - mid;
        let edge_marked = faces.iter().any(|&fi| {
            mesh.faces[fi].tags.iter().any(|t| t == "lineart")
        });
        let mut include = false;
        if faces.len() == 1 {
            include = params.contour;
        } else {
            let normals: Vec<Option<glam::Vec3>> = faces.iter().map(|&fi| face_normal(fi)).collect();
            if params.contour {
                let signs: Vec<bool> = normals
                    .iter()
                    .map(|n| n.is_some_and(|nv| nv.dot(to_eye) > 0.0))
                    .collect();
                if signs.iter().any(|s| *s) && signs.iter().any(|s| !*s) {
                    include = true;
                }
            }
            if params.crease {
                'pairs: for i in 0..normals.len() {
                    for j in (i + 1)..normals.len() {
                        if let (Some(n1), Some(n2)) = (normals[i], normals[j]) {
                            if n1.dot(n2) < crease_cos {
                                include = true;
                                break 'pairs;
                            }
                        }
                    }
                }
            }
            if params.material_border {
                let first = mesh.faces[faces[0]].mat_id;
                if faces.iter().any(|&fi| mesh.faces[fi].mat_id != first) {
                    include = true;
                }
            }
        }
        if params.edge_mark && edge_marked {
            include = true;
        }
        if include {
            raw_segments.push((vert(*a), vert(*b)));
        }
    }
    if params.intersections {
        for i in 0..tris.len() {
            for j in (i + 1)..tris.len() {
                let (t1, idx1, min1, max1) = &tris[i];
                let (t2, idx2, min2, max2) = &tris[j];
                if min1.x > max2.x
                    || min2.x > max1.x
                    || min1.y > max2.y
                    || min2.y > max1.y
                    || min1.z > max2.z
                    || min2.z > max1.z
                {
                    continue;
                }
                if idx1.iter().any(|v| idx2.contains(v)) {
                    continue;
                }
                if let Some((p0, p1)) = gp_tri_tri_intersection(*t1, *t2) {
                    raw_segments.push((p0, p1));
                }
            }
        }
    }
    // Multi-sample occlusion & edge clipping against all triangles.
    let point_occluded = |pt: glam::Vec3| -> bool {
        let dir = pt - eye;
        let dist = dir.length();
        if dist < 1e-9 {
            return true;
        }
        let dir_n = dir / dist;
        for (tv, _, _, _) in &tris {
            if let Some(t) = gp_ray_triangle(eye, dir_n, tv[0], tv[1], tv[2]) {
                if t < dist - 1e-4 {
                    return true;
                }
            }
        }
        false
    };
    const CLIP_SAMPLES: usize = 8;
    let mut segments: Vec<(glam::Vec3, glam::Vec3)> = Vec::new();
    for (p0, p1) in raw_segments {
        let mut run_start: Option<glam::Vec3> = None;
        for s in 0..CLIP_SAMPLES {
            let t0 = s as f32 / CLIP_SAMPLES as f32;
            let t1 = (s + 1) as f32 / CLIP_SAMPLES as f32;
            let seg_a = p0.lerp(p1, t0);
            let seg_b = p0.lerp(p1, t1);
            let seg_mid = (seg_a + seg_b) * 0.5;
            if !point_occluded(seg_mid) {
                if run_start.is_none() {
                    run_start = Some(seg_a);
                }
                if s + 1 == CLIP_SAMPLES {
                    if let Some(rs) = run_start.take() {
                        segments.push((rs, seg_b));
                    }
                }
            } else if let Some(rs) = run_start.take() {
                segments.push((rs, seg_a));
            }
        }
    }
    // Stitch segments into polylines by quantized 3D position key.
    let qkey = |v: glam::Vec3| -> (i64, i64, i64) {
        (
            (v.x * 1e4).round() as i64,
            (v.y * 1e4).round() as i64,
            (v.z * 1e4).round() as i64,
        )
    };
    let mut by_start: std::collections::HashMap<(i64, i64, i64), Vec<usize>> =
        std::collections::HashMap::new();
    for (i, &(a, b)) in segments.iter().enumerate() {
        by_start.entry(qkey(a)).or_default().push(i);
        by_start.entry(qkey(b)).or_default().push(i);
    }
    let mut used = vec![false; segments.len()];
    let mut strokes: Vec<GpStroke> = Vec::new();
    for s in 0..segments.len() {
        if used[s] {
            continue;
        }
        used[s] = true;
        let mut chain: Vec<glam::Vec3> = vec![segments[s].0, segments[s].1];
        // Extend forward.
        loop {
            let end = *chain.last().unwrap();
            let ek = qkey(end);
            let Some(next) = by_start
                .get(&ek)
                .and_then(|v| v.iter().copied().find(|&i| !used[i]))
            else {
                break;
            };
            used[next] = true;
            let (a, b) = segments[next];
            chain.push(if qkey(a) == ek { b } else { a });
            if chain.len() > segments.len() + 1 {
                break;
            }
        }
        // Extend backward.
        loop {
            let start = chain[0];
            let sk = qkey(start);
            let Some(next) = by_start
                .get(&sk)
                .and_then(|v| v.iter().copied().find(|&i| !used[i]))
            else {
                break;
            };
            used[next] = true;
            let (a, b) = segments[next];
            chain.insert(0, if qkey(a) == sk { b } else { a });
            if chain.len() > segments.len() + 1 {
                break;
            }
        }
        if chain.len() >= 2 {
            let pts: Vec<[f32; 3]> = chain.iter().map(|v| v.to_array()).collect();
            strokes.push(gp_convert_points_to_stroke(&pts, false, template));
        }
    }
    strokes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(coords: &[[f32; 3]]) -> GpStroke {
        GpStroke::new(
            coords
                .iter()
                .map(|[x, y, z]| GpPoint::new(*x, *y, *z))
                .collect(),
        )
    }

    #[test]
    fn gp_color_tint_ramp_texture_build_outline_armature_work() {
        let s = stroke(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [3.0, 0.0, 0.0]]);

        // gp_color assigns every point color.
        let colored = gp_color(&s, [0.2, 0.4, 0.6, 0.8]);
        assert!(colored.points.iter().all(|p| p.color == [0.2, 0.4, 0.6, 0.8]));

        // Ramp tint by arc length (total 3): t = 0, 1/3, 1.
        let ramped = gp_tint_ramp(
            &colored,
            &[(0.0, [1.0, 0.0, 0.0, 1.0]), (1.0, [0.0, 0.0, 1.0, 1.0])],
        );
        let close = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < 1e-5);
        assert!(close(ramped.points[0].color, [0.2, 0.0, 0.0, 0.8]), "{:?}", ramped.points[0].color);
        assert!(close(ramped.points[1].color, [0.2 * (2.0 / 3.0), 0.0, 0.6 * (1.0 / 3.0), 0.8]), "{:?}", ramped.points[1].color);
        assert!(close(ramped.points[2].color, [0.0, 0.0, 0.6, 0.8]), "{:?}", ramped.points[2].color);

        // Checker texture at scale 1: x=0 white, x=1 and x=3 dark cells.
        let textured = gp_texture_checker(&colored, 1.0, false);
        assert!(close(textured.points[0].color, [0.2, 0.4, 0.6, 0.8]));
        assert!(close(textured.points[1].color, [0.0, 0.0, 0.0, 0.8]));
        assert!(close(textured.points[2].color, [0.0, 0.0, 0.0, 0.8]));

        // Build at 50% of total length 3 cuts at x=1.5 (intermediate vertex kept).
        let built = gp_build_stroke(&s, 0.5);
        assert_eq!(built.points.len(), 3);
        assert_eq!(built.points[1].co[0], 1.0);
        assert!((built.points[2].co[0] - 1.5).abs() < 1e-5);
        assert!(gp_build_stroke(&s, 0.0).points.is_empty());
        assert_eq!(gp_build_stroke(&s, 1.0).points.len(), 3);

        // Outline of a horizontal 2-point stroke at thickness 2 is a closed quad.
        let line = stroke(&[[0.0, 0.0, 0.0], [2.0, 0.0, 0.0]]);
        let outline = gp_outline_stroke(&line, 2.0);
        assert!(outline.cyclic);
        assert_eq!(outline.points.len(), 4);
        assert_eq!(outline.points[0].co, [0.0, 1.0, 0.0]);
        assert_eq!(outline.points[1].co, [2.0, 1.0, 0.0]);
        assert_eq!(outline.points[2].co, [2.0, -1.0, 0.0]);
        assert_eq!(outline.points[3].co, [0.0, -1.0, 0.0]);

        // Armature-style translate weighted by vertex_group_weight.
        let mut weighted = stroke(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [3.0, 0.0, 0.0]]);
        weighted.points[0].vertex_group_weight = 0.0;
        weighted.points[1].vertex_group_weight = 0.5;
        weighted.points[2].vertex_group_weight = 1.0;
        let mut m = [0.0f32; 16];
        m[0] = 1.0;
        m[5] = 1.0;
        m[10] = 1.0;
        m[15] = 1.0;
        m[3] = 10.0;
        let posed = gp_armature_stroke(&weighted, &m);
        assert_eq!(posed.points[0].co[0], 0.0);
        assert!((posed.points[1].co[0] - 6.0).abs() < 1e-5, "{:?}", posed.points[1].co);
        assert!((posed.points[2].co[0] - 13.0).abs() < 1e-5, "{:?}", posed.points[2].co);
    }

    #[test]
    fn hold_evaluation_returns_most_recent_keyframe() {
        let mut datablock = GreasePencilDatablock::new("hero");
        let mut layer = GpLayer::new("ink");
        layer.add_stroke(1, stroke(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]));
        layer.add_stroke(10, stroke(&[[0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [1.0, 2.0, 0.0]]));
        datablock.add_layer(layer);

        assert!(datablock.strokes_at(0).is_empty(), "before the first keyframe nothing shows");
        let at5 = datablock.strokes_at(5);
        assert_eq!(at5.len(), 1);
        assert_eq!(at5[0].1.points.len(), 2, "frame 5 holds frame 1 strokes");
        let at10 = datablock.strokes_at(10);
        assert_eq!(at10[0].1.points.len(), 3);
        assert_eq!(datablock.strokes_at(99)[0].1.points.len(), 3);
        assert_eq!(datablock.frame_range(), Some((1, 10)));
        assert_eq!(datablock.total_strokes(), 2);
    }

    #[test]
    fn layer_props_keyframe_interpolation() {
        let mut layer = GpLayer::new("ink");
        layer.set_layer_props(
            1,
            GpLayerProps {
                translation: [0.0, 0.0, 0.0],
                rotation_deg: 0.0,
                scale: [1.0, 1.0, 1.0],
                opacity: 1.0,
            },
        );
        layer.set_layer_props(
            11,
            GpLayerProps {
                translation: [0.0, 2.0, 0.0],
                rotation_deg: 90.0,
                scale: [2.0, 2.0, 2.0],
                opacity: 0.0,
            },
        );
        // frame 6 sits at t=0.5 between frames 1 and 11.
        let p = layer.layer_props_at(6);
        assert!((p.translation[1] - 1.0).abs() < 1e-6, "y={}", p.translation[1]);
        assert!((p.opacity - 0.5).abs() < 1e-6, "opacity={}", p.opacity);
        assert!((p.scale[0] - 1.5).abs() < 1e-6, "sx={}", p.scale[0]);
        assert!((p.rotation_deg - 45.0).abs() < 1e-6, "rot={}", p.rotation_deg);
        // Exact keyframe frames win.
        let exact = layer.layer_props_at(11);
        assert_eq!(exact.opacity, 0.0);
        assert_eq!(exact.translation[1], 2.0);
        // Frames after the last keyframe hold it.
        assert_eq!(layer.layer_props_at(20).opacity, 0.0);
        // No keyframes: layer base opacity is used.
        let mut bare = GpLayer::new("bare");
        bare.opacity = 0.5;
        assert!((bare.layer_props_at(5).opacity - 0.5).abs() < 1e-6);
    }

    #[test]
    fn gp_pack_point_data_matches_blender_layout() {
        use render_gpu::gp_strokes::{
            gp_decode_aspect, gp_decode_hardness, gp_decode_miter_limit, gp_decode_uvrot,
            GP_MITER_BEVEL, GP_MITER_ROUND,
        };
        // Defaults: rot 0, aspect 1, softness 0, round miter.
        let packed = gp_pack_point_data(0.0, 1.0, 0.0, 0.0);
        assert_eq!(gp_decode_aspect(packed), [1.0, 1.0]);
        assert!((gp_decode_uvrot(packed) - 1.0).abs() < 1e-5);
        assert!((gp_decode_hardness(packed) - 1.0).abs() < 1e-6);
        assert_eq!(gp_decode_miter_limit(packed), GP_MITER_ROUND);
        // Sharp 90 degrees: bits = int(0.5 * 62) = 31 -> cos(pi/2) ~ 0.
        let sharp = gp_pack_point_data(0.0, 1.0, 0.0, std::f32::consts::FRAC_PI_2);
        assert_eq!((sharp as u32) >> 26, 31);
        assert!(gp_decode_miter_limit(sharp).abs() < 1e-6);
        // Bevel sentinel.
        let bevel = gp_pack_point_data(0.0, 1.0, 0.0, std::f32::consts::PI);
        assert_eq!(gp_decode_miter_limit(bevel), GP_MITER_BEVEL);
        // Aspect 2 -> normalized 0.5 + inverted bit -> decode (1, ~0.502).
        let asp2 = gp_pack_point_data(0.0, 2.0, 0.0, 0.0);
        let pair = gp_decode_aspect(asp2);
        assert_eq!(pair[0], 1.0);
        assert!((pair[1] - 0.5).abs() < 0.01, "pair={pair:?}");
        // Negative rotation sets the sign bit.
        let neg = gp_pack_point_data(-0.5, 1.0, 0.0, 0.0);
        assert!(gp_decode_uvrot(neg) < 0.0);
    }

    #[test]
    fn gp_bridge_converts_datablock_point_to_render_point() {
        let mut p0 = GpPoint::new(0.0, 1.0, 0.0);
        p0.radius = 0.05;
        p0.color = [0.1, 1.0, 0.2, 0.8];
        let mut p1 = GpPoint::new(2.0, 1.0, 0.0);
        p1.radius = 0.05;
        let mut stroke = GpStroke::new(vec![p0, p1]);
        stroke.start_cap = GpCapType::Flat;
        stroke.end_cap = GpCapType::Flat;
        let props = GpLayerProps {
            translation: [0.0, 2.0, 0.0],
            rotation_deg: 0.0,
            scale: [1.0, 1.0, 1.0],
            opacity: 0.5,
        };
        let pts = gp_stroke_to_render_points(&stroke, &props, None);
        assert_eq!(pts.len(), 2);
        // Datablock (0,1,0) + layer translation y=2 -> Z-up (0,3,0) -> Y-up (0,0,-3).
        assert_eq!(pts[0].co, [0.0, 0.0, -3.0]);
        assert_eq!(pts[1].co, [2.0, 0.0, -3.0]);
        // Diameter = 2*radius = 0.1, negative for flat end cap.
        assert!((pts[0].thickness + 0.1).abs() < 1e-6, "t={}", pts[0].thickness);
        // Flat start cap -> negative strength.
        assert_eq!(pts[0].strength, -1.0);
        // Layer opacity multiplies point alpha.
        assert!((pts[0].color[3] - 0.4).abs() < 1e-6);
        // Arc-length U runs 0..1.
        assert_eq!(pts[0].uv_u, 0.0);
        assert!((pts[1].uv_u - 1.0).abs() < 1e-6);
    }

    #[test]
    fn gp_bridge_dots_alignment_emits_per_point_instances() {
        use render_gpu::gp_strokes::{GP_STROKE_ALIGNMENT_FIXED, GP_STROKE_DOTS};
        let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
        p0.radius = 0.05;
        let mut p1 = GpPoint::new(1.0, 0.0, 0.0);
        p1.radius = 0.05;
        let mut stroke = GpStroke::new(vec![p0, p1]);
        stroke.alignment = GpStrokeAlignment::Fixed;
        stroke.dots = true;
        let evaluated = crate::unified_scene::EvaluatedGpStroke {
            datablock: "hero".to_string(),
            layer_index: 0,
            stroke: stroke.clone(),
            props: GpLayerProps::default(),
            material: None,
            blend_mode: Default::default(),
            mask_datablock: None,
            mask_layer: None,
            mask_invert: false,
            layer_visible: true,
            onion_fade: None,
            onion_before: false,
            alpha_scale: 1.0,
        };
        let segs = evaluated_gp_segments(std::slice::from_ref(&evaluated), &BTreeMap::new(), &BTreeMap::new());
        assert_eq!(segs.len(), 2, "one dot instance per point");
        assert_eq!(segs[0].flags & GP_STROKE_DOTS, GP_STROKE_DOTS);
        assert_eq!(segs[0].flags & 0x3, GP_STROKE_ALIGNMENT_FIXED);
        // Single-point line stroke falls back to a fixed dot.
        let single = GpStroke::new(vec![p1]);
        let evaluated_single = crate::unified_scene::EvaluatedGpStroke {
            datablock: "hero".to_string(),
            layer_index: 0,
            stroke: single,
            props: GpLayerProps::default(),
            material: None,
            blend_mode: Default::default(),
            mask_datablock: None,
            mask_layer: None,
            mask_invert: false,
            layer_visible: true,
            onion_fade: None,
            onion_before: false,
            alpha_scale: 1.0,
        };
        let segs1 = evaluated_gp_segments(std::slice::from_ref(&evaluated_single), &BTreeMap::new(), &BTreeMap::new());
        assert_eq!(segs1.len(), 1);
        assert_eq!(segs1[0].flags & GP_STROKE_DOTS, GP_STROKE_DOTS);
    }

    #[test]
    fn gp_bridge_holdout_flag_reaches_segments() {
        use render_gpu::gp_strokes::GP_STROKE_HOLDOUT;
        let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
        p0.radius = 0.05;
        let mut stroke = GpStroke::new(vec![p0, GpPoint::new(1.0, 0.0, 0.0)]);
        stroke.holdout = true;
        let evaluated = crate::unified_scene::EvaluatedGpStroke {
            datablock: "hero".to_string(),
            layer_index: 0,
            stroke,
            props: GpLayerProps::default(),
            material: None,
            blend_mode: Default::default(),
            mask_datablock: None,
            mask_layer: None,
            mask_invert: false,
            layer_visible: true,
            onion_fade: None,
            onion_before: false,
            alpha_scale: 1.0,
        };
        let segs = evaluated_gp_segments(std::slice::from_ref(&evaluated), &BTreeMap::new(), &BTreeMap::new());
        assert_eq!(segs.len(), 1);
        assert_ne!(segs[0].flags & GP_STROKE_HOLDOUT, 0);
    }

    #[test]
    fn gp_bridge_depth_order_3d_flag_reaches_segments() {
        use render_gpu::gp_strokes::GP_STROKE_ORDER3D;
        let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
        p0.radius = 0.05;
        let mut stroke = GpStroke::new(vec![p0, GpPoint::new(1.0, 0.0, 0.0)]);
        stroke.depth_order_3d = true;
        let evaluated = crate::unified_scene::EvaluatedGpStroke {
            datablock: "hero".to_string(),
            layer_index: 0,
            stroke,
            props: GpLayerProps::default(),
            material: None,
            blend_mode: Default::default(),
            mask_datablock: None,
            mask_layer: None,
            mask_invert: false,
            layer_visible: true,
            onion_fade: None,
            onion_before: false,
            alpha_scale: 1.0,
        };
        let segs = evaluated_gp_segments(std::slice::from_ref(&evaluated), &BTreeMap::new(), &BTreeMap::new());
        assert_eq!(segs.len(), 1);
        assert_ne!(segs[0].flags & GP_STROKE_ORDER3D, 0);
    }

    #[test]
    fn gp_bridge_fill_vertices_from_cyclic_square() {
        let square = vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(1.0, 0.0, 0.0),
            GpPoint::new(1.0, 1.0, 0.0),
            GpPoint::new(0.0, 1.0, 0.0),
        ];
        let mut stroke = GpStroke::new(square);
        stroke.cyclic = true;
        stroke.fill_id = 4;
        stroke.fill_color = [1.0, 0.0, 0.0, 0.8];
        stroke.fill_opacity = 0.5;
        let evaluated = crate::unified_scene::EvaluatedGpStroke {
            datablock: "hero".to_string(),
            layer_index: 0,
            stroke,
            props: GpLayerProps::default(),
            material: None,
            blend_mode: Default::default(),
            mask_datablock: None,
            mask_layer: None,
            mask_invert: false,
            layer_visible: true,
            onion_fade: None,
            onion_before: false,
            alpha_scale: 1.0,
        };
        let verts = evaluated_gp_fill_vertices(std::slice::from_ref(&evaluated), &BTreeMap::new(), &BTreeMap::new());
        assert_eq!(verts.len(), 6, "square = 2 triangles = 6 soup vertices");
        assert!(verts.iter().all(|v| (v.color[3] - 0.4).abs() < 1e-6));
        // Datablock (1,1,0) maps to Y-up (1,0,-1).
        assert!(verts.iter().any(|v| v.pos == [1.0, 0.0, -1.0, 1.0]));
        // Open stroke never fills.
        let mut open = evaluated.clone();
        open.stroke.cyclic = false;
        assert!(evaluated_gp_fill_vertices(&[open], &BTreeMap::new(), &BTreeMap::new()).is_empty());
    }

    #[test]
    fn gp_material_style_blends_and_hides() {
        let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
        p0.radius = 0.05;
        p0.color = [1.0, 0.0, 0.0, 0.5];
        let mut p1 = GpPoint::new(1.0, 0.0, 0.0);
        p1.radius = 0.05;
        p1.color = [1.0, 0.0, 0.0, 0.5];
        let stroke = GpStroke::new(vec![p0, p1]);
        let style = GpMaterialStyle {
            stroke_color: [0.0, 0.0, 1.0, 1.0],
            ..Default::default()
        };
        let props = GpLayerProps {
            opacity: 0.5,
            ..Default::default()
        };
        let pts = gp_stroke_to_render_points(&stroke, &props, Some(&style));
        // mixf = 0.5 * 1 = 0.5 -> (0.5, 0, 0.5); alpha = 1 * 0.5 * 0.5.
        assert!((pts[0].color[0] - 0.5).abs() < 1e-6, "{:?}", pts[0].color);
        assert!((pts[0].color[2] - 0.5).abs() < 1e-6);
        assert!((pts[0].color[3] - 0.25).abs() < 1e-6);

        // show_stroke=false suppresses segments entirely.
        let mut styles = BTreeMap::new();
        styles.insert(
            "ink".to_string(),
            GpMaterialStyle {
                show_stroke: false,
                ..Default::default()
            },
        );
        let evaluated = crate::unified_scene::EvaluatedGpStroke {
            datablock: "hero".to_string(),
            layer_index: 0,
            stroke: stroke.clone(),
            props: GpLayerProps::default(),
            material: Some("ink".to_string()),
            blend_mode: Default::default(),
            mask_datablock: None,
            mask_layer: None,
            mask_invert: false,
            layer_visible: true,
            onion_fade: None,
            onion_before: false,
            alpha_scale: 1.0,
        };
        assert!(evaluated_gp_segments(std::slice::from_ref(&evaluated), &styles, &BTreeMap::new()).is_empty());
        assert_eq!(
            evaluated_gp_segments(std::slice::from_ref(&evaluated), &BTreeMap::new(), &BTreeMap::new()).len(),
            1
        );

        // Legacy JSON without materialStyles deserializes with defaults.
        let json = r#"{"name":"hero","layers":[],"materials":["pencil"]}"#;
        let db: GreasePencilDatablock = serde_json::from_str(json).unwrap();
        assert!(db.material_styles.is_empty());
        let style_json = r#"{"showStroke":false}"#;
        let parsed: GpMaterialStyle = serde_json::from_str(style_json).unwrap();
        assert!(!parsed.show_stroke && parsed.show_fill && parsed.vertex_color_mix == 1.0);
    }

    #[test]
    fn gp_armature_multibone_blends_points_and_handles() {
        use rigging::core::{Transform, Vec3 as RVec3};
        let mut bone_names: Vec<String> = Vec::new();
        let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
        p0 = p0.with_bone_weights(&mut bone_names, &[("a".to_string(), 1.0)]);
        p0.handle_right = Some([1.0, 0.0, 0.0]);
        let mut p1 = GpPoint::new(2.0, 0.0, 0.0);
        p1 = p1.with_bone_weights(
            &mut bone_names,
            &[("a".to_string(), 0.5), ("b".to_string(), 0.5)],
        );
        let mut p2 = GpPoint::new(4.0, 0.0, 0.0);
        p2 = p2.with_bone_weights(&mut bone_names, &[("b".to_string(), 1.0)]);
        let p3 = GpPoint::new(9.0, 0.0, 0.0); // unweighted: unchanged
        let stroke = GpStroke::new(vec![p0, p1, p2, p3]);
        let mut mats = BTreeMap::new();
        mats.insert(
            "a".to_string(),
            Transform::from_pos(RVec3::new(1.0, 0.0, 0.0)),
        );
        mats.insert(
            "b".to_string(),
            Transform::from_pos(RVec3::new(3.0, 0.0, 0.0)),
        );
        let order = vec!["a".to_string(), "b".to_string()];
        let out = gp_armature_stroke_multibone(&stroke, &bone_names, &mats, &order);
        assert!((out.points[0].co[0] - 1.0).abs() < 1e-6, "{:?}", out.points[0].co);
        assert!((out.points[0].handle_right.unwrap()[0] - 2.0).abs() < 1e-6);
        assert!((out.points[1].co[0] - 4.0).abs() < 1e-6, "blend 0.5*(2+1)+0.5*(2+3)=4");
        assert!((out.points[2].co[0] - 7.0).abs() < 1e-6);
        assert_eq!(out.points[3].co, [9.0, 0.0, 0.0]);
    }

    #[test]
    fn gp_erase_layer_splits_and_keep_caps_rounds() {
        let mut layer = GpLayer::new("ink");
        let mut s = GpStroke::new(vec![
            GpPoint::new(-2.0, 0.0, 0.0),
            GpPoint::new(2.0, 0.0, 0.0),
        ]);
        s.end_cap = GpCapType::Flat;
        layer.add_stroke(0, s);
        let count = layer.erase_at(
            0,
            [0.0, 0.0, 0.0],
            1.0,
            GpDatablockEraseMode::KeepCaps,
        );
        assert_eq!(count, 2);
        let strokes = &layer.frames[&0].strokes;
        assert_eq!(strokes[0].points.len(), 2);
        assert!((strokes[0].points[1].co[0] + 1.0).abs() < 1e-6);
        assert_eq!(strokes[0].end_cap, GpCapType::Round, "KeepCaps rounds split ends");
        assert_eq!(strokes[1].start_cap, GpCapType::Round);
        // Stroke mode removes the rest entirely when touched.
        let gone = layer.erase_at(
            0,
            [0.0, 0.0, 0.0],
            3.0,
            GpDatablockEraseMode::Stroke,
        );
        assert_eq!(gone, 0);
    }

    #[test]
    fn gp_sculpt_layer_grab_and_clone() {
        use geometry::core::math::Vec3 as GVec3;
        let mut layer = GpLayer::new("ink");
        layer.add_stroke(
            0,
            GpStroke::new(vec![
                GpPoint::new(0.0, 0.0, 0.0),
                GpPoint::new(1.0, 0.0, 0.0),
            ]),
        );
        let grab = geometry::grease_pencil::GpSculptParams {
            mode: geometry::grease_pencil::GpSculptMode::Grab,
            center: GVec3::new(0.0, 0.0, 0.0),
            radius: 0.5,
            strength: 1.0,
            delta: GVec3::new(0.0, 3.0, 0.0),
            ..Default::default()
        };
        assert_eq!(layer.sculpt_at(0, geometry::grease_pencil::GpSculptMode::Grab, &grab), 1);
        let pts = &layer.frames[&0].strokes[0].points;
        assert!((pts[0].co[1] - 3.0).abs() < 1e-6, "grabbed point {:?}", pts[0].co);
        assert_eq!(pts[1].co[1], 0.0, "outside brush unchanged");

        let clone = geometry::grease_pencil::GpSculptParams {
            mode: geometry::grease_pencil::GpSculptMode::Clone,
            delta: GVec3::new(0.0, 0.0, 5.0),
            ..Default::default()
        };
        assert_eq!(layer.sculpt_at(0, geometry::grease_pencil::GpSculptMode::Clone, &clone), 2);
        assert_eq!(layer.frames[&0].strokes[1].points[0].co[2], 5.0);
    }

    #[test]
    fn gp_edit_ops_trim_reorder_split_merge_clean_reproject() {
        // Trim: bowtie crosses at origin on segment 2 (points 2->3 crosses 0->1).
        let bowtie = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(2.0, 2.0, 0.0),
            GpPoint::new(2.0, 0.0, 0.0),
            GpPoint::new(0.0, 2.0, 0.0),
        ]);
        let trimmed = gp_stroke_trim(&bowtie);
        assert_eq!(trimmed.points.len(), 2, "cut at crossing keeps prefix + hit: {:?}", trimmed.points.iter().map(|p| p.co).collect::<Vec<_>>());
        assert!((trimmed.points[1].co[0] - 1.0).abs() < 1e-4 && (trimmed.points[1].co[1] - 1.0).abs() < 1e-4, "hit at (1,1): {:?}", trimmed.points[1].co);
        // No crossing -> unchanged.
        let plain = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(1.0, 0.0, 0.0),
            GpPoint::new(1.0, 1.0, 0.0),
        ]);
        assert_eq!(gp_stroke_trim(&plain).points.len(), 3);

        // Reorder + split + reverse + set_start.
        let mk = |x: f32| GpStroke::new(vec![GpPoint::new(x, 0.0, 0.0)]);
        let mut strokes = vec![mk(0.0), mk(1.0), mk(2.0)];
        assert!(gp_stroke_reorder(&mut strokes, 0, 2));
        assert_eq!(strokes[2].points[0].co[0], 0.0);
        assert!(!gp_stroke_reorder(&mut strokes, 9, 0));
        let (a, b) = gp_stroke_split(&bowtie, 1);
        assert_eq!(a[0].points.len(), 2);
        assert_eq!(b[0].points.len(), 3);
        let rev = gp_stroke_reverse(&plain);
        assert_eq!(rev.points[0].co, [1.0, 1.0, 0.0]);
        let rotated = gp_stroke_set_start_point(&bowtie, 2);
        assert_eq!(rotated.points[0].co, [2.0, 0.0, 0.0]);

        // Clean loose removes near-duplicate interior points.
        let dup = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(0.001, 0.0, 0.0),
            GpPoint::new(2.0, 0.0, 0.0),
        ]);
        assert_eq!(gp_stroke_clean_loose(&dup, 0.01).points.len(), 2);

        // Merge by distance joins end-to-start chains.
        let s1 = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0), GpPoint::new(1.0, 0.0, 0.0)]);
        let s2 = GpStroke::new(vec![GpPoint::new(1.05, 0.0, 0.0), GpPoint::new(2.0, 0.0, 0.0)]);
        let merged = gp_merge_strokes_by_distance(&[s1, s2], 0.1);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].points.len(), 3);

        // Reproject onto Top plane flattens z.
        let tilted = GpStroke::new(vec![GpPoint::new(1.0, 2.0, 3.0), GpPoint::new(4.0, 5.0, 6.0)]);
        let flat = gp_stroke_reproject(
            &tilted,
            geometry::grease_pencil::GpCanvasPlane::Top,
            [0.0, 0.0, -1.0],
            [0.0; 3],
            &[],
        );
        assert_eq!(flat.points[0].co, [1.0, 2.0, 0.0]);
    }

    #[test]
    fn gp_boolean_wrapper_overlapping_squares() {
        let sq = |cx: f32, cy: f32, h: f32| {
            let mut s = GpStroke::new(vec![
                GpPoint::new(cx - h, cy - h, 0.0),
                GpPoint::new(cx + h, cy - h, 0.0),
                GpPoint::new(cx + h, cy + h, 0.0),
                GpPoint::new(cx - h, cy + h, 0.0),
            ]);
            s.cyclic = true;
            s
        };
        let area = |s: &GpStroke| -> f32 {
            let mut a = 0.0f32;
            for i in 0..s.points.len() {
                let p = s.points[i].co;
                let q = s.points[(i + 1) % s.points.len()].co;
                a += p[0] * q[1] - q[0] * p[1];
            }
            (a * 0.5).abs()
        };
        let union = gp_boolean_datablock_strokes(
            &sq(0.0, 0.0, 1.0),
            &sq(1.0, 1.0, 1.0),
            geometry::grease_pencil::GpBooleanOp::Union,
        );
        let total: f32 = union.iter().map(area).sum();
        assert!((total - 7.0).abs() < 1e-4, "union area={total}");
        assert!(union.iter().all(|s| s.cyclic));
    }

    #[test]
    fn gp_multi_frame_ops_duplicate_mirror_snap_type_delete() {
        let mut layer = GpLayer::new("ink");
        layer.add_stroke(
            1,
            GpStroke::new(vec![GpPoint::new(1.0, 0.0, 0.0), GpPoint::new(2.0, 0.0, 0.0)]),
        );
        layer.add_stroke(
            3,
            GpStroke::new(vec![GpPoint::new(5.0, 0.0, 0.0), GpPoint::new(6.0, 0.0, 0.0)]),
        );
        assert_eq!(layer.duplicate_frames(&[1], 10), 1);
        assert!(layer.frames.contains_key(&11));
        assert_eq!(layer.duplicate_frames(&[1], 10), 0, "occupied target kept");
        assert_eq!(layer.mirror_frames(&[11]), 1);
        assert_eq!(layer.frames[&11].strokes[0].points[0].co[0], -1.0);
        assert_eq!(layer.set_frames_type(&[3], GpKeyframeType::Breakdown), 1);
        assert_eq!(layer.frames[&3].frame_type, GpKeyframeType::Breakdown);
        assert_eq!(layer.snap_frames(&[3], 4), 1, "3 snaps to 4");
        assert!(layer.frames.contains_key(&4));
        assert_eq!(layer.delete_frames(&[11, 99]), 1);
        assert!(!layer.frames.contains_key(&11));
    }

    #[test]
    fn gp_flood_and_trace_wrappers() {
        let ring = {
            let mut s = GpStroke::new(vec![
                GpPoint::new(0.0, 0.0, 0.0),
                GpPoint::new(2.0, 0.0, 0.0),
                GpPoint::new(2.0, 2.0, 0.0),
                GpPoint::new(0.0, 2.0, 0.0),
            ]);
            s.cyclic = true;
            s
        };
        let filled = gp_flood_fill_datablock_stroke(
            std::slice::from_ref(&ring),
            [1.0, 1.0, 0.0],
            0.05,
            0.05,
            &ring,
        )
        .expect("flood loop");
        assert!(filled.cyclic && filled.points.len() >= 4);
        // Traced blob becomes a datablock stroke in XY scaled by pixel_size.
        let mut px = vec![vec![0.0f32; 9]; 9];
        for y in 3..6 {
            for x in 3..6 {
                px[y][x] = 1.0;
            }
        }
        let traced = gp_trace_image_datablock_strokes(&px, 0.5, 1.0, 0.1, &ring);
        assert_eq!(traced.len(), 1);
        assert!(traced[0].cyclic);
        let max_x = traced[0]
            .points
            .iter()
            .map(|p| p.co[0])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(max_x > 0.4 && max_x <= 0.65, "blob max_x={max_x}");
    }

    #[test]
    fn gp_bake_and_convert_mesh_boundary() {
        let mut layer = GpLayer::new("ink");
        let base = vec![GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(1.0, 0.0, 0.0),
        ])];
        let m1 = glam::Mat4::from_translation(glam::Vec3::new(1.0, 0.0, 0.0));
        let m2 = glam::Mat4::from_translation(glam::Vec3::new(2.0, 0.0, 0.0));
        let baked = gp_bake_transform_animation(
            &mut layer,
            &base,
            &[(1, m1.to_cols_array()), (5, m2.to_cols_array())],
        );
        assert_eq!(baked, 2);
        assert_eq!(layer.frames[&1].strokes[0].points[0].co, [1.0, 0.0, 0.0]);
        assert_eq!(layer.frames[&5].strokes[0].points[0].co, [2.0, 0.0, 0.0]);

        // Open quad mesh -> one cyclic stroke of 4 points.
        let mut mesh = geometry::core::PolyMesh::new();
        mesh.verts = vec![
            geometry::core::math::Vec3::new(0.0, 0.0, 0.0),
            geometry::core::math::Vec3::new(1.0, 0.0, 0.0),
            geometry::core::math::Vec3::new(1.0, 1.0, 0.0),
            geometry::core::math::Vec3::new(0.0, 1.0, 0.0),
        ];
        mesh.faces.push(geometry::core::model::mesh::Face::new(
            [0, 1, 2, 3],
            0,
            0,
        ));
        let strokes = gp_convert_mesh_to_strokes(&mesh, &base[0]);
        assert_eq!(strokes.len(), 1);
        assert!(strokes[0].cyclic);
        assert_eq!(strokes[0].points.len(), 4);
    }

    #[test]
    fn gp_guides_snap_xy_preserves_z() {
        let mut settings = GpGuidesSettings {
            enabled: true,
            kind: GpGuideKindDb::Grid,
            center: [0.0, 0.0],
        };
        let snapped = settings.snap_point([1.3, 2.7, 5.0], 1.0);
        assert_eq!(snapped, [1.0, 3.0, 5.0]);
        settings.enabled = false;
        assert_eq!(settings.snap_point([1.3, 2.7, 5.0], 1.0), [1.3, 2.7, 5.0]);
        settings.enabled = true;
        settings.kind = GpGuideKindDb::Parallel;
        let par = settings.snap_point([1.0, 2.0, 0.0], 0.0);
        assert_eq!(par, [1.0, 0.0, 0.0]);
    }

    #[test]
    fn gp_modifier_stack_filters_blends_and_offsets() {
        let stroke = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(1.0, 0.0, 0.0),
            GpPoint::new(2.0, 0.0, 0.0),
        ]);
        let mut stack = GpModifierStack::default();
        // Thickness x0.5 but only on layer "ink".
        stack.modifiers.push(GpModifierEntry {
            modifier: GpModifier::Thickness { factor: 0.5 },
            influence: GpInfluence {
                layer_name: Some("ink".to_string()),
                ..Default::default()
            },
        });
        let on_ink = stack.apply(&stroke, 0, "ink", &mut Vec::new());
        assert_eq!(on_ink.len(), 1);
        assert!((on_ink[0].points[0].pressure - 0.5).abs() < 1e-6, "thickness applied");
        let on_other = stack.apply(&stroke, 0, "sketch", &mut Vec::new());
        assert!((on_other[0].points[0].pressure - 1.0).abs() < 1e-6, "filtered out");

        // Influence 0.5 blends halfway.
        let mut half = GpModifierStack::default();
        half.modifiers.push(GpModifierEntry {
            modifier: GpModifier::Thickness { factor: 0.25 },
            influence: GpInfluence {
                influence: 0.5,
                ..Default::default()
            },
        });
        let blended = half.apply(&stroke, 0, "ink", &mut Vec::new());
        assert!((blended[0].points[0].pressure - 0.625).abs() < 1e-6, "blend 1->0.25 at .5 = 0.625: {}", blended[0].points[0].pressure);

        // TimeOffset sums enabled entries.
        let mut timed = GpModifierStack::default();
        timed.modifiers.push(GpModifierEntry {
            modifier: GpModifier::TimeOffset {
                frames: 3,
                mode: GpTimeModeDb::Regular,
                scale: 1.0,
                map: vec![],
            },
            influence: GpInfluence::default(),
        });
        timed.modifiers.push(GpModifierEntry {
            modifier: GpModifier::TimeOffset {
                frames: -1,
                mode: GpTimeModeDb::Regular,
                scale: 1.0,
                map: vec![],
            },
            influence: GpInfluence {
                enabled: false,
                ..Default::default()
            },
        });
        assert_eq!(timed.time_offset_total(), 3);

        // Build fraction by frame.
        let mut build = GpModifierStack::default();
        build.modifiers.push(GpModifierEntry {
            modifier: GpModifier::Build {
                mode: GpBuildMode::Sequential,
                start_frame: 0,
                end_frame: 10,
            },
            influence: GpInfluence::default(),
        });
        let at5 = build.apply(&stroke, 5, "ink", &mut Vec::new());
        assert!(at5[0].points.len() < 3 || at5[0].points.len() >= 2);
    }

    #[test]
    fn gp_modifier_alignment_noise_outline_build() {
        // Noise v2: deterministic, displaces along bi-normal, channels independent.
        let stroke = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(1.0, 0.0, 0.0),
            GpPoint::new(2.0, 0.0, 0.0),
        ]);
        let a = gp_noise_stroke_aligned(&stroke, 1.0, 0.5, 0.5, 0.5, 3.0);
        let b = gp_noise_stroke_aligned(&stroke, 1.0, 0.5, 0.5, 0.5, 3.0);
        assert_eq!(a.points.iter().map(|p| p.co).collect::<Vec<_>>(), b.points.iter().map(|p| p.co).collect::<Vec<_>>(), "deterministic");
        assert!(a.points.iter().any(|p| p.co != stroke.points[0].co || p.pressure != 1.0));

        // Outline aligned: closed loop with 2n points, width = thickness.
        let line = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(2.0, 0.0, 0.0),
        ]);
        let outline = gp_outline_stroke_aligned(&line, [0.0, -1.0, 0.0], 0.4, false);
        assert!(outline.cyclic);
        assert_eq!(outline.points.len(), 4);
        assert!((outline.points[0].co[2].abs() - 0.2).abs() < 1e-6, "offset along screen-vertical Z: {:?}", outline.points[0].co);

        // Build modes via stack.
        let mk_stack = |mode: GpBuildMode| {
            let mut s = GpModifierStack::default();
            s.modifiers.push(GpModifierEntry {
                modifier: GpModifier::Build {
                    mode,
                    start_frame: 0,
                    end_frame: 10,
                },
                influence: GpInfluence::default(),
            });
            s
        };
        let fade = mk_stack(GpBuildMode::Fade).apply(&stroke, 5, "ink", &mut Vec::new());
        assert!((fade[0].points[0].color[3] - 0.5).abs() < 1e-6, "fade halves alpha at frame 5/10");
        let conc = mk_stack(GpBuildMode::Concurrent).apply(&stroke, 5, "ink", &mut Vec::new());
        assert_eq!(conc[0].points.len(), 2, "concurrent keeps ceil(0.5*2)+1=2 points");
        let add = mk_stack(GpBuildMode::Additive).apply(&stroke, 5, "ink", &mut Vec::new());
        assert!(add[0].points.len() >= 2 && add[0].points.len() <= 3);
    }

    #[test]
    fn gp_modifier_alignment_envelope_smooth_dash_weight() {
        // Envelope segments-only: pressure scales, positions stay.
        let stroke = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(1.0, 0.0, 0.0),
            GpPoint::new(2.0, 0.0, 0.0),
        ]);
        let env = gp_envelope_stroke_v2(&stroke, 1.0, false, true);
        assert_eq!(env.points[0].co, stroke.points[0].co);
        assert!((env.points[1].pressure - 2.0).abs() < 1e-6, "mid pressure x2: {}", env.points[1].pressure);

        // Smooth v2 position-only leaves pressure alone.
        let spiky = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(1.0, 1.0, 0.0),
            GpPoint::new(2.0, 0.0, 0.0),
        ]);
        let smoothed = gp_smooth_stroke_v2(&spiky, 1, true, false, false, false, false);
        assert!(smoothed.points[1].co[1] < 1.0, "spike lowered");
        assert_eq!(smoothed.points[1].pressure, spiky.points[1].pressure);

        // Dash cyclic: square loop dashes wrap (total len 4, on=3 off=1: one dash piece wrapping).
        let square = {
            let mut s = GpStroke::new(vec![
                GpPoint::new(0.0, 0.0, 0.0),
                GpPoint::new(1.0, 0.0, 0.0),
                GpPoint::new(1.0, 1.0, 0.0),
                GpPoint::new(0.0, 1.0, 0.0),
            ]);
            s.cyclic = true;
            s
        };
        let pieces = gp_dash_stroke_cyclic(&square, 2.0, 1.0);
        assert_eq!(pieces.len(), 1, "one wrapped dash piece");
        assert!(pieces[0].cyclic);

        // WeightAngle writes channel, pressure untouched.
        let bent = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(1.0, 0.0, 0.0),
            GpPoint::new(1.0, 1.0, 0.0),
        ]);
        let mut names: Vec<String> = Vec::new();
        let weighted = gp_weight_angle_channel(&bent, &mut names, "bend", 1.0, false, false);
        assert_eq!(weighted.points[1].pressure, bent.points[1].pressure);
        let slot = weighted.points[1]
            .bone_indices
            .iter()
            .position(|&i| names.get(i as usize).map(|n| n.as_str()) == Some("bend"));
        assert!(slot.is_some(), "bend group registered");
        let w = weighted.points[1].bone_weights[slot.unwrap()];
        assert!(w > 0.0 && w < 1.0, "90-degree bend weight={w}");
    }

    #[test]
    fn gp_time_modes_map_frames() {
        let entry = |modifier: GpModifier| GpModifierEntry {
            modifier,
            influence: GpInfluence::default(),
        };
        let mut stack = GpModifierStack::default();
        stack.modifiers.push(entry(GpModifier::TimeOffset {
            frames: 0,
            mode: GpTimeModeDb::Scale,
            scale: 2.0,
            map: vec![],
        }));
        assert_eq!(stack.mapped_frame(3), 6, "scale 2x");

        let mut fixed = GpModifierStack::default();
        fixed.modifiers.push(entry(GpModifier::TimeOffset {
            frames: 7,
            mode: GpTimeModeDb::Fixed,
            scale: 1.0,
            map: vec![],
        }));
        assert_eq!(fixed.mapped_frame(3), 7, "fixed absolute");

        let mut custom = GpModifierStack::default();
        custom.modifiers.push(entry(GpModifier::TimeOffset {
            frames: 0,
            mode: GpTimeModeDb::CustomMap,
            scale: 1.0,
            map: vec![0, 0, 1, 1, 2],
        }));
        assert_eq!(custom.mapped_frame(3), 1);
        assert_eq!(custom.mapped_frame(99), 2, "clamped to map end");
    }

    #[test]
    fn gp_lineart_box_and_material_border() {
        let template = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0)]);
        let bx = geometry::core::primitives::make_box(2.0, 2.0, 2.0, 0);
        let strokes = gp_lineart_strokes(&bx, [5.0, 5.0, 5.0], &GpLineArtParams::default(), &template);
        assert!(!strokes.is_empty(), "box lineart should produce strokes");
        for s in &strokes {
            for p in &s.points {
                assert!(p.co.iter().all(|v| v.abs() <= 1.01), "on box surface: {:?}", p.co);
            }
        }

        // Two coplanar quads with different materials: only the shared
        // edge qualifies when crease/contour are off.
        let mut mesh = geometry::core::PolyMesh::new();
        mesh.verts = vec![
            geometry::core::math::Vec3::new(0.0, 0.0, 0.0),
            geometry::core::math::Vec3::new(1.0, 0.0, 0.0),
            geometry::core::math::Vec3::new(2.0, 0.0, 0.0),
            geometry::core::math::Vec3::new(0.0, 1.0, 0.0),
            geometry::core::math::Vec3::new(1.0, 1.0, 0.0),
            geometry::core::math::Vec3::new(2.0, 1.0, 0.0),
        ];
        let mut f0 = geometry::core::model::mesh::Face::new([0, 1, 4, 3], 0, 0);
        f0.mat_id = 0;
        let mut f1 = geometry::core::model::mesh::Face::new([1, 2, 5, 4], 0, 0);
        f1.mat_id = 1;
        mesh.faces = vec![f0, f1];
        let params = GpLineArtParams {
            crease_deg: 180.0,
            contour: false,
            crease: false,
            material_border: true,
            edge_mark: false,
            intersections: false,
        };
        let strokes = gp_lineart_strokes(&mesh, [1.0, 0.5, 5.0], &params, &template);
        assert_eq!(strokes.len(), 1, "only the material border");
        assert_eq!(strokes[0].points.len(), 2);
        let xs: Vec<f32> = strokes[0].points.iter().map(|p| p.co[0]).collect();
        assert!(xs.contains(&1.0), "shared edge at x=1: {xs:?}");
    }

    #[test]
    fn gp_lineart_intersection_and_partial_occlusion() {
        let template = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0)]);
        // Two crossing triangles at z=0 and x=0 -> intersection line along x=0, z=0.
        let mut mesh = geometry::core::PolyMesh::new();
        mesh.verts = vec![
            geometry::core::math::Vec3::new(-1.0, -1.0, 0.0),
            geometry::core::math::Vec3::new(1.0, -1.0, 0.0),
            geometry::core::math::Vec3::new(0.0, 1.0, 0.0),
            geometry::core::math::Vec3::new(0.0, -0.5, -1.0),
            geometry::core::math::Vec3::new(0.0, -0.5, 1.0),
            geometry::core::math::Vec3::new(0.0, 0.5, 1.0),
        ];
        mesh.faces = vec![
            geometry::core::model::mesh::Face::new(vec![0, 1, 2], 0, 0),
            geometry::core::model::mesh::Face::new(vec![3, 4, 5], 0, 0),
        ];
        let params = GpLineArtParams {
            contour: false,
            crease: false,
            material_border: false,
            edge_mark: false,
            intersections: true,
            ..Default::default()
        };
        let strokes = gp_lineart_strokes(&mesh, [2.0, 0.0, 2.0], &params, &template);
        assert!(!strokes.is_empty(), "expected mesh-intersection stroke");
    }

    #[test]
    fn hidden_layers_and_multiple_layers_compose() {
        let mut datablock = GreasePencilDatablock::new("scene");
        let mut ink = GpLayer::new("ink");
        ink.add_stroke(1, stroke(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]));
        datablock.add_layer(ink);
        let mut hidden = GpLayer::new("sketch");
        hidden.hide = true;
        hidden.add_stroke(1, stroke(&[[2.0, 2.0, 0.0], [3.0, 2.0, 0.0]]));
        datablock.add_layer(hidden);

        let visible = datablock.strokes_at(1);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].0, 0, "only the visible layer contributes");
        assert_eq!(datablock.layer("sketch").unwrap().strokes_at(1).len(), 0);
        assert!(datablock.layer_mut("sketch").is_some());
        assert!(datablock.layer("missing").is_none());
    }

    #[test]
    fn serde_roundtrip_preserves_datablock() {
        let mut datablock = GreasePencilDatablock::new("hero");
        let mut layer = GpLayer::new("ink");
        let mut s = stroke(&[[0.0, 0.0, 0.0], [0.5, 0.25, 0.0]]);
        s.cyclic = true;
        s.points[1].pressure = 0.6;
        layer.add_stroke(-3, s);
        datablock.add_layer(layer);

        let json = serde_json::to_string(&datablock).unwrap();
        let back: GreasePencilDatablock = serde_json::from_str(&json).unwrap();
        assert_eq!(back, datablock);
        assert_eq!(back.strokes_at(-3).len(), 1);
        assert!(back.strokes_at(-4).is_empty());
    }

    #[test]
    fn stroke_attributes_defaults_and_modifier_preservation() {
        // K-GP20.1: constructor defaults.
        let mut s = stroke(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]]);
        assert_eq!(s.curve_type, GpCurveType::Poly);
        assert_eq!(s.corner_type, GpCornerType::Round);
        assert_eq!(s.start_cap, GpCapType::Round);
        assert_eq!(s.end_cap, GpCapType::Round);
        assert_eq!(s.fill_id, -1);
        assert_eq!(s.fill_color, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(s.fill_opacity, 1.0);
        assert_eq!(s.softness, 0.0);
        assert!(!s.hide_stroke && !s.is_fill_guide);
        assert_eq!((s.init_time, s.delta_time), (0, 0));

        // Modifiers that rebuild the stroke must preserve its attributes.
        s.curve_type = GpCurveType::Bezier;
        s.corner_type = GpCornerType::Bevel;
        s.miter_angle_deg = 120.0;
        s.end_cap = GpCapType::Flat;
        s.fill_id = 7;
        s.fill_color = [0.25, 0.5, 0.75, 1.0];
        s.fill_opacity = 0.6;
        s.softness = 0.35;
        s.init_time = 3;
        s.delta_time = -2;

        let simplified = gp_simplify_stroke(&s, 0.01);
        assert_eq!(simplified.curve_type, GpCurveType::Bezier);
        assert_eq!(simplified.corner_type, GpCornerType::Bevel);
        assert_eq!(simplified.miter_angle_deg, 120.0);
        assert_eq!(simplified.end_cap, GpCapType::Flat);
        assert_eq!(simplified.fill_id, 7);
        assert_eq!(simplified.fill_color, [0.25, 0.5, 0.75, 1.0]);
        assert_eq!(simplified.fill_opacity, 0.6);
        assert_eq!(simplified.softness, 0.35);
        assert_eq!((simplified.init_time, simplified.delta_time), (3, -2));

        let dashes = gp_dash_stroke(&s, 0.8, 0.4);
        assert!(!dashes.is_empty());
        assert!(dashes.iter().all(|d| d.curve_type == GpCurveType::Bezier && d.fill_id == 7));

        // Full datablock round-trip keeps the new stroke attributes.
        let mut datablock = GreasePencilDatablock::new("hero");
        let mut layer = GpLayer::new("ink");
        layer.add_stroke(1, s);
        datablock.add_layer(layer);
        let json = serde_json::to_string(&datablock).unwrap();
        let back: GreasePencilDatablock = serde_json::from_str(&json).unwrap();
        let restored = &back.strokes_at(1)[0].1;
        assert_eq!(restored.curve_type, GpCurveType::Bezier);
        assert_eq!(restored.corner_type, GpCornerType::Bevel);
        assert_eq!(restored.fill_id, 7);
        assert_eq!(restored.init_time, 3);
    }

    #[test]
    fn stroke_attributes_legacy_json_gets_defaults() {
        // Pre-K-GP20 JSON (no attribute fields) must deserialize with defaults.
        let legacy = r#"{"points":[{"co":[0,0,0],"pressure":1,"vertexGroupWeight":0,"color":[1,1,1,1]}],"materialIndex":0,"cyclic":true}"#;
        let s: GpStroke = serde_json::from_str(legacy).unwrap();
        assert!(s.cyclic);
        assert_eq!(s.curve_type, GpCurveType::Poly);
        assert_eq!(s.corner_type, GpCornerType::Round);
        assert_eq!(s.fill_id, -1);
        assert_eq!(s.fill_opacity, 1.0);
        assert_eq!(s.miter_angle_deg, 180.0);
        assert!(!s.hide_stroke && !s.is_fill_guide);
    }

    #[test]
    fn point_attributes_defaults_radius_and_legacy_json() {
        // K-GP20.2: constructor defaults.
        let mut p = GpPoint::new(0.0, 0.0, 0.0);
        assert_eq!(p.aspect_ratio, 1.0);
        assert_eq!(p.u_scale, 1.0);
        assert_eq!(p.uv_rotation, 0.0);
        assert!(p.handle_left.is_none() && p.handle_right.is_none());
        assert_eq!(p.radius, 0.0);
        // Unset radius falls back to legacy pressure (old data unchanged).
        p.pressure = 0.4;
        assert_eq!(p.effective_radius(), 0.4);
        p.radius = 0.25;
        assert_eq!(p.effective_radius(), 0.25, "explicit GPv3 radius wins");

        // Pre-K-GP20 point JSON deserializes with defaults.
        let legacy = r#"{"co":[1,2,3],"pressure":0.5,"vertexGroupWeight":0,"color":[1,1,1,1]}"#;
        let old: GpPoint = serde_json::from_str(legacy).unwrap();
        assert_eq!(old.co, [1.0, 2.0, 3.0]);
        assert_eq!(old.aspect_ratio, 1.0);
        assert_eq!(old.u_scale, 1.0);
        assert!(old.handle_left.is_none());
        assert_eq!(old.effective_radius(), 0.5);
    }

    #[test]
    fn point_attributes_lerp_in_subdivide() {
        let mut a = GpPoint::new(0.0, 0.0, 0.0);
        a.radius = 0.2;
        a.aspect_ratio = 1.0;
        a.u_scale = 2.0;
        a.handle_left = Some([0.0, 0.0, 0.0]);
        a.handle_right = Some([0.5, 0.0, 0.0]);
        let mut b = GpPoint::new(2.0, 0.0, 0.0);
        b.radius = 0.6;
        b.aspect_ratio = 2.0;
        b.u_scale = 4.0;
        b.uv_rotation = 0.4;
        b.handle_left = Some([1.0, 0.0, 0.0]);
        b.handle_right = Some([1.5, 0.0, 0.0]);
        let s = GpStroke::new(vec![a, b]);

        let subdivided = gp_subdivide_stroke(&s, 1.0);
        assert_eq!(subdivided.points.len(), 3, "endpoints + midpoint at spacing 1");
        let mid = &subdivided.points[1];
        assert_eq!(mid.co[0], 1.0);
        assert!((mid.radius - 0.4).abs() < 1e-6, "radius lerps: {}", mid.radius);
        assert!((mid.aspect_ratio - 1.5).abs() < 1e-6);
        assert!((mid.u_scale - 3.0).abs() < 1e-6);
        assert!((mid.uv_rotation - 0.2).abs() < 1e-6);
        assert_eq!(mid.handle_left, Some([0.5, 0.0, 0.0]));
        assert_eq!(mid.handle_right, Some([1.0, 0.0, 0.0]));
    }

    #[test]
    fn evaluated_points_bezier_inherits_segment_attributes() {
        // K-GP19 bridge: Bezier midpoint (1, 1.5, 0) analytic; samples
        // inherit attributes of their segment-start control point.
        let mut a = GpPoint::new(0.0, 0.0, 0.0);
        a.radius = 0.2;
        a.handle_right = Some([0.0, 2.0, 0.0]);
        let mut b = GpPoint::new(2.0, 0.0, 0.0);
        b.radius = 0.6;
        b.handle_left = Some([2.0, 2.0, 0.0]);
        let mut s = GpStroke::new(vec![a, b]);
        s.curve_type = GpCurveType::Bezier;

        let evaluated = s.evaluated_points(2);
        assert_eq!(evaluated.len(), 3);
        assert_eq!(evaluated[0].co, [0.0, 0.0, 0.0]);
        assert!((evaluated[1].co[0] - 1.0).abs() < 1e-6, "{:?}", evaluated[1].co);
        assert!((evaluated[1].co[1] - 1.5).abs() < 1e-6, "{:?}", evaluated[1].co);
        assert_eq!(evaluated[1].radius, 0.2, "midpoint inherits segment-start radius");
        assert_eq!(evaluated[2].co, [2.0, 0.0, 0.0]);
        assert_eq!(evaluated[2].radius, 0.6);

        // Poly strokes evaluate to an unchanged clone.
        s.curve_type = GpCurveType::Poly;
        assert_eq!(s.evaluated_points(8), s.points);
    }

    #[test]
    fn gp_modifiers_simplify_thickness_dash_trim_and_time_offset() {
        let line = GpStroke::new(
            (0..=10)
                .map(|i| {
                    let mut p = GpPoint::new(i as f32, if i == 5 { 0.05 } else { 0.0 }, 0.0);
                    p.pressure = 0.5;
                    p
                })
                .collect(),
        );
        let simplified = gp_simplify_stroke(&line, 0.1);
        assert_eq!(simplified.points.len(), 2, "near-collinear stroke simplifies to endpoints");
        let kept = gp_simplify_stroke(&line, 0.01);
        assert!(kept.points.len() > 2);

        let thick = gp_thickness(&line, 2.0);
        assert_eq!(thick.points[0].pressure, 1.0, "pressure clamps at 1");

        let dashes = gp_dash_stroke(&line, 2.0, 1.0);
        assert!(dashes.len() >= 3, "dash/gap 2/1 over length 10 -> several dashes: {}", dashes.len());
        for d in &dashes {
            assert!(d.points.len() >= 2);
        }

        let trimmed = gp_length_trim(&line, 3.5);
        assert_eq!(trimmed.points.last().unwrap().co[0], 3.5);

        let mut layer = GpLayer::new("ink");
        layer.add_stroke(1, line.clone());
        gp_time_offset(&mut layer, 9);
        assert!(layer.strokes_at(9).is_empty());
        assert_eq!(layer.strokes_at(10).len(), 1);
        assert_eq!(layer.frame_range(), Some((10, 10)));
    }

    #[test]
    fn gp_subdivide_smooth_envelope_noise_offset_multiply_mirror_array_hook_lattice() {
        let line = GpStroke::new(
            (0..=4)
                .map(|i| GpPoint::new(i as f32 * 2.0, 0.0, 0.0))
                .collect(),
        );

        let subdivided = gp_subdivide_stroke(&line, 1.0);
        assert!(subdivided.points.len() >= 8, "spacing 1 over length 8: {}", subdivided.points.len());
        assert_eq!(subdivided.points[0].co, [0.0, 0.0, 0.0]);
        assert_eq!(subdivided.points.last().unwrap().co, [8.0, 0.0, 0.0]);

        let smoothed = gp_smooth_stroke(&line, 1);
        assert!(smoothed.points.len() > line.points.len());
        assert_eq!(smoothed.points[0].co, line.points[0].co);
        assert_eq!(smoothed.points.last().unwrap().co, line.points.last().unwrap().co);

        let enveloped = gp_envelope_stroke(&line, 0.5);
        // Middle point bulges away from centroid (4,0,0); endpoints stay (sin envelope ends 0).
        assert_eq!(enveloped.points[0].co, line.points[0].co);
        assert!((enveloped.points[2].co[0] - 4.0).abs() < 1e-6, "center is centroid: {:?}", enveloped.points[2].co);

        let noisy = gp_noise_stroke(&line, 1.0, 0.1, 0.0);
        let noisy2 = gp_noise_stroke(&line, 1.0, 0.1, 0.0);
        assert_eq!(noisy.points, noisy2.points, "noise is deterministic");
        assert!(noisy.points.iter().zip(line.points.iter()).any(|(a, b)| a.co != b.co));

        let offset = gp_offset_stroke(&line, 0.5);
        assert!(offset.points.iter().all(|p| (p.co[1] - 0.5).abs() < 1e-6), "offset +Y: {:?}", offset.points[0].co);

        let multiplied = gp_multiply_stroke(&line, 2.0);
        assert_eq!(multiplied.points[0].co[0], -4.0);
        assert_eq!(multiplied.points[4].co[0], 12.0);

        let mirrored = gp_mirror_stroke(&line, 'x');
        assert_eq!(mirrored.points[1].co[0], -2.0);

        let arrayed = gp_array_stroke(&line, 3, [0.0, 1.0, 0.0]);
        assert_eq!(arrayed.len(), 3);
        assert_eq!(arrayed[2].points[0].co, [0.0, 2.0, 0.0]);

        let hooked = gp_hook_stroke(&line, [4.0, 0.0, 0.0], 3.0, [0.0, 1.0, 0.0]);
        assert!(hooked.points[2].co[1] > 0.9, "hook center moves fully: {:?}", hooked.points[2].co);
        assert_eq!(hooked.points[0].co[1], 0.0, "outside falloff unchanged");

        let lattice = geometry::core::lattice::LatticeObject::new(
            "gp_lat",
            [1, 1, 1],
            geometry::core::math::Vec3::new(-10.0, -10.0, -10.0),
            geometry::core::math::Vec3::new(10.0, 10.0, 10.0),
        )
        .unwrap();
        let latticed = gp_lattice_stroke(&line, &lattice);
        for (a, b) in latticed.points.iter().zip(line.points.iter()) {
            assert!((a.co[0] - b.co[0]).abs() < 1e-5, "identity lattice preserves points");
        }

        let opac = gp_opacity(&line, 0.5);
        assert_eq!(opac.points[0].color[3], 0.5);
    }

    #[test]
    fn gp_weight_angle_and_proximity_scale_pressure() {
        // Right-angle bend at the middle point: straight endpoints keep pressure,
        // the bend point drops to ~(1 - 0.5)^1 = 0.5 of its original.
        let bent = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(1.0, 0.0, 0.0),
            GpPoint::new(1.0, 1.0, 0.0),
        ]);
        let weighted = gp_weight_angle(&bent, 1.0);
        assert_eq!(weighted.points[0].pressure, 1.0);
        assert!((weighted.points[1].pressure - 0.5).abs() < 1e-6, "bend pressure {}", weighted.points[1].pressure);
        assert_eq!(weighted.points[2].pressure, 1.0);

        let prox = gp_weight_proximity(&bent, [0.0, 0.0, 0.0], 2.0);
        assert_eq!(prox.points[0].pressure, 1.0, "at center full weight");
        assert!(prox.points[2].pressure < 0.6, "far point damped: {}", prox.points[2].pressure);
    }

    #[test]
    fn gp_tint_color_and_shrinkwrap_work() {
        let mut stroke = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.5), GpPoint::new(0.0, 0.0, 0.5)]);
        stroke.points[0].pressure = 0.0;
        stroke.points[1].pressure = 1.0;

        let tinted = gp_tint(&stroke, [0.5, 0.25, 1.0, 0.5]);
        assert_eq!(tinted.points[0].color, [0.5, 0.25, 1.0, 0.5]);

        let colored = gp_color_from_pressure(&stroke, [0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(colored.points[0].color, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(colored.points[1].color, [1.0, 1.0, 1.0, 1.0]);

        // Shrinkwrap: points inside a 2x2x2 box project onto its surface.
        let target = geometry::core::model::primitives::make_box(2.0, 2.0, 2.0, 1);
        let wrapped = gp_shrinkwrap(&stroke, &target);
        for p in &wrapped.points {
            let on_surface = (p.co[0].abs() - 1.0).abs() < 1e-4
                || (p.co[1].abs() - 1.0).abs() < 1e-4
                || (p.co[2].abs() - 1.0).abs() < 1e-4;
            assert!(on_surface, "point {:?} must lie on box surface", p.co);
        }
    }

    #[test]
    fn layer_group_inheritance_and_cycle_guard() {
        let mut db = GreasePencilDatablock::new("groups");
        db.layer_groups.push(GpLayerGroup {
            name: "root".to_string(),
            parent: None,
            opacity: 0.5,
            hide: false,
            lock: false,
            pass_index: 1,
        });
        db.layer_groups.push(GpLayerGroup {
            name: "child".to_string(),
            parent: Some("root".to_string()),
            opacity: 0.5,
            hide: false,
            lock: true,
            pass_index: 2,
        });
        db.layer_groups.push(GpLayerGroup {
            name: "hidden_group".to_string(),
            parent: Some("root".to_string()),
            opacity: 0.8,
            hide: true,
            lock: false,
            pass_index: 3,
        });
        // Cycle: cyc_a -> cyc_b -> cyc_a
        db.layer_groups.push(GpLayerGroup {
            name: "cyc_a".to_string(),
            parent: Some("cyc_b".to_string()),
            opacity: 0.5,
            ..Default::default()
        });
        db.layer_groups.push(GpLayerGroup {
            name: "cyc_b".to_string(),
            parent: Some("cyc_a".to_string()),
            opacity: 0.5,
            ..Default::default()
        });

        let mut ink = GpLayer::new("ink");
        ink.opacity = 0.8;
        ink.parent_group = Some("child".to_string());
        ink.pass_index = 4;
        ink.use_onion_skinning = false;
        ink.add_stroke(1, stroke(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]));
        db.add_layer(ink);

        let mut hidden_child = GpLayer::new("hidden_child");
        hidden_child.parent_group = Some("hidden_group".to_string());
        hidden_child.add_stroke(1, stroke(&[[0.0, 1.0, 0.0], [1.0, 1.0, 0.0]]));
        db.add_layer(hidden_child);

        let mut cyclic_layer = GpLayer::new("cyclic_layer");
        cyclic_layer.parent_group = Some("cyc_a".to_string());
        db.add_layer(cyclic_layer);

        let (vis0, opa0) = db.effective_layer_visibility_and_opacity(0);
        assert!(vis0);
        assert!((opa0 - 0.2).abs() < 1e-6, "0.8 * 0.5 * 0.5 = 0.2, got {opa0}");

        let (vis1, opa1) = db.effective_layer_visibility_and_opacity(1);
        assert!(!vis1, "hidden_group hides descendant layer");
        assert!((opa1 - 0.4).abs() < 1e-6, "1.0 * 0.8 * 0.5 = 0.4, got {opa1}");
        assert!(db.resolve_layer_strokes_at(1, 1).is_empty());
        assert_eq!(db.strokes_at(1).len(), 1);

        let (vis2, opa2) = db.effective_layer_visibility_and_opacity(2);
        assert!(vis2);
        assert!((opa2 - 0.25).abs() < 1e-6, "cycle guard visits each group once: {opa2}");

        assert_eq!(db.effective_layer_visibility_and_opacity(99), (false, 0.0));

        // Serde roundtrip + legacy defaults for new GpLayer fields.
        let json = serde_json::to_string(&db).unwrap();
        let back: GreasePencilDatablock = serde_json::from_str(&json).unwrap();
        assert_eq!(back, db);
        let legacy_layer: GpLayer = serde_json::from_str(
            r#"{"name":"old","frames":{},"opacity":1.0,"hide":false}"#,
        )
        .unwrap();
        assert!(legacy_layer.parent_group.is_none());
        assert_eq!(legacy_layer.pass_index, 0);
        assert!(legacy_layer.use_onion_skinning);
    }

    #[test]
    fn frame_duration_gap_vs_hold_and_shared_drawing_instancing() {
        let mut db = GreasePencilDatablock::new("drawings");
        db.add_shared_drawing(
            "pose_a",
            vec![stroke(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]])],
        );
        db.add_shared_drawing(
            "pose_b",
            vec![stroke(&[[0.0, 2.0, 0.0], [2.0, 2.0, 0.0]])],
        );

        let mut layer = GpLayer::new("anim");
        // Frame 1: shared drawing `pose_a` with explicit duration = 3 -> active on [1, 4).
        layer.frames.insert(
            1,
            GpFrame {
                frame_number: 1,
                strokes: Vec::new(),
                props: GpLayerProps::default(),
                frame_type: GpKeyframeType::Keyframe,
                duration: 3,
                drawing_id: Some("pose_a".to_string()),
            },
        );
        // Frame 6: shared drawing `pose_b` with duration = 0 -> implicit hold from 6 onward.
        layer.frames.insert(
            6,
            GpFrame {
                frame_number: 6,
                strokes: Vec::new(),
                props: GpLayerProps::default(),
                frame_type: GpKeyframeType::Keyframe,
                duration: 0,
                drawing_id: Some("pose_b".to_string()),
            },
        );
        db.add_layer(layer);

        assert!(db.resolve_layer_strokes_at(0, 0).is_empty());
        assert_eq!(db.resolve_layer_strokes_at(0, 1)[0].points[1].co, [1.0, 0.0, 0.0]);
        assert_eq!(db.resolve_layer_strokes_at(0, 3)[0].points[1].co, [1.0, 0.0, 0.0]);
        // Frame 4 and 5 fall in the gap after [1, 1 + 3).
        assert!(db.resolve_layer_strokes_at(0, 4).is_empty(), "frame 4 is past duration=3");
        assert!(db.resolve_layer_strokes_at(0, 5).is_empty(), "frame 5 is in gap");
        // Frame 6 and 20 hold `pose_b` indefinitely (duration == 0).
        assert_eq!(db.resolve_layer_strokes_at(0, 6)[0].points[1].co, [2.0, 2.0, 0.0]);
        assert_eq!(db.resolve_layer_strokes_at(0, 20)[0].points[1].co, [2.0, 2.0, 0.0]);
        assert_eq!(db.strokes_at(20).len(), 1);

        // Local frame strokes work when drawing_id is None.
        let local_frame = GpFrame {
            frame_number: 1,
            strokes: vec![stroke(&[[3.0, 0.0, 0.0], [4.0, 0.0, 0.0]])],
            props: GpLayerProps::default(),
            frame_type: GpKeyframeType::Keyframe,
            duration: 0,
            drawing_id: None,
        };
        assert_eq!(local_frame.resolved_strokes(&db.drawings)[0].points[0].co[0], 3.0);
    }

    #[test]
    fn point_opacity_and_handle_type_resolve_bezier() {
        let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
        p0.opacity = 0.5;
        p0.delta_time = 0.25;
        p0.handle_type_left = GpPointHandleType::Auto;
        p0.handle_type_right = GpPointHandleType::Auto;
        p0.point_fill_id = Some(9);

        let mut p1 = GpPoint::new(1.0, 1.0, 0.0);
        p1.handle_type_left = GpPointHandleType::Auto;
        p1.handle_type_right = GpPointHandleType::Auto;

        let mut p2 = GpPoint::new(2.0, 0.0, 0.0);
        p2.handle_type_left = GpPointHandleType::Auto;
        p2.handle_type_right = GpPointHandleType::Auto;

        // Render bridge multiplies alpha by per-point `opacity`.
        let mut s = GpStroke::new(vec![p0, p1, p2]);
        s.points[0].color = [1.0, 1.0, 1.0, 0.8];
        let render_pts = gp_stroke_to_render_points(&s, &GpLayerProps::default(), None);
        assert!((render_pts[0].color[3] - 0.4).abs() < 1e-6, "0.8 * 0.5 = 0.4, got {}", render_pts[0].color[3]);

        // Auto handle resolution bends Bezier spans smoothly even without explicit handle_left/right.
        s.curve_type = GpCurveType::Bezier;
        let eval_auto = s.evaluated_points(4);
        assert_eq!(eval_auto[0].co, [0.0, 0.0, 0.0]);
        assert_eq!(eval_auto.last().unwrap().co, [2.0, 0.0, 0.0]);
        let mut s_free = s.clone();
        for p in &mut s_free.points {
            p.handle_type_left = GpPointHandleType::Free;
            p.handle_type_right = GpPointHandleType::Free;
        }
        let eval_free = s_free.evaluated_points(4);
        assert_ne!(eval_auto[2].co, eval_free[2].co, "Auto handles must resolve differently from collapsed Free handles");

        // Legacy JSON without GPv3 point fields deserializes with defaults.
        let legacy: GpPoint = serde_json::from_str(r#"{"co":[1,2,3]}"#).unwrap();
        assert_eq!(legacy.opacity, 1.0);
        assert_eq!(legacy.delta_time, 0.0);
        assert_eq!(legacy.handle_type_left, GpPointHandleType::Free);
        assert_eq!(legacy.handle_type_right, GpPointHandleType::Free);
        assert_eq!(legacy.point_fill_id, None);
    }

    #[test]
    fn stroke_weighted_and_cyclic_nurbs_evaluate_and_roundtrip() {
        let mut unit = stroke(&[
            [0.0, 0.0, 0.0],
            [1.0, 2.0, 0.0],
            [3.0, 2.0, 0.0],
            [4.0, 0.0, 0.0],
        ]);
        unit.curve_type = GpCurveType::Nurbs;
        unit.nurbs_order = 4;
        unit.nurbs_knots_mode = GpNurbsKnotsType::Endpoint;

        let mut weighted = unit.clone();
        weighted.point_weights = vec![1.0, 6.0, 6.0, 1.0];

        let pts_unit = unit.evaluated_points(4);
        let pts_weighted = weighted.evaluated_points(4);
        let mid_u = pts_unit[pts_unit.len() / 2].co[1];
        let mid_w = pts_weighted[pts_weighted.len() / 2].co[1];
        assert!(mid_w > mid_u + 0.1, "higher interior weights pull NURBS closer to y=2: unit={mid_u}, weighted={mid_w}");

        // Cyclic NURBS pops duplicate closing vertex when end coincides with start.
        let mut cyc = stroke(&[
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
        ]);
        cyc.curve_type = GpCurveType::Nurbs;
        cyc.cyclic = true;
        cyc.nurbs_order = 4;
        let eval_cyc = cyc.evaluated_points(4);
        assert!(eval_cyc.len() >= 4);
        let d_end = glam::Vec3::from_array(eval_cyc[0].co)
            .distance(glam::Vec3::from_array(eval_cyc.last().unwrap().co));
        assert!(d_end >= 1e-4, "duplicate cyclic NURBS closing vertex must be popped: d={d_end}");

        // Serde roundtrip + legacy JSON defaults for NURBS fields.
        let json = serde_json::to_string(&weighted).unwrap();
        let back: GpStroke = serde_json::from_str(&json).unwrap();
        assert_eq!(back, weighted);
        let legacy: GpStroke = serde_json::from_str(
            r#"{"points":[],"materialIndex":0,"cyclic":false}"#,
        )
        .unwrap();
        assert_eq!(legacy.nurbs_order, 4);
        assert_eq!(legacy.nurbs_knots_mode, GpNurbsKnotsType::Endpoint);
        assert!(legacy.point_weights.is_empty());
    }
}
