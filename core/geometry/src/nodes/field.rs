//! Scalar field expressions and their per-element context
//! (`geometry::nodes::field`, parity G38 split): `FieldContext`, scalar
//! `FieldExpr`, and the shared scalar helpers they evaluate with.

use super::color_field::ColorFieldExpr;
use super::curve::{curve_handle_type_code, CurveSplineType, CurveTopology};
use super::rotation_field::{quat_to_euler_xyz, RotationFieldExpr};
use super::topology::{MeshTopology, TopologyPickKind};
use super::vector_field::VectorFieldExpr;
use crate::core::math::Vec3;
use serde::{Deserialize, Serialize};

/// Context passed into [`FieldExpr::eval`] for every sample point / vertex.
#[derive(Debug, Clone)]
pub struct FieldContext {
    pub index: usize,
    pub count: usize,
    pub pos: Vec3,
    pub normal: Vec3,
    pub seed: u64,
    /// Face area for face/corner-domain evaluation (0 outside face domains).
    pub face_area: f64,
    /// Dihedral edge angle in degrees for edge-domain evaluation.
    pub edge_angle_deg: f64,
    /// Whether the current face is planar (face/corner domains).
    pub is_planar: bool,
    /// Material index of the current face (face/corner domains).
    pub material_index: i64,
    /// Stable per-element id (defaults to the element index at evaluation sites).
    pub id: i64,
    /// Connected-component (island) index of the current element.
    pub island_id: i64,
    /// UV coordinate of the current corner/face sample (face domains; `[0,0]` elsewhere).
    pub uv: [f64; 2],
    /// Adjacent element count (neighbors by domain at the evaluation site).
    pub neighbor_count: f64,
    /// Whether the current element touches a boundary edge/vertex.
    pub is_boundary: bool,
    /// Shared mesh topology maps for topology fields (Blender mesh-topology
    /// nodes); `None` outside mesh evaluation sites, where topology fields
    /// yield `0.0`.
    pub topology: Option<std::sync::Arc<MeshTopology>>,
    /// Global corner index when evaluating in the corner domain, else `-1`.
    pub corner_index: i64,
    /// Shared curve topology maps for curve fields (Blender curve-topology
    /// nodes); `None` outside curve evaluation sites.
    pub curve_topology: Option<std::sync::Arc<CurveTopology>>,
    /// Spline (curve) index in curve domains, else `-1`.
    pub spline_index: i64,
    /// Point index within its spline in the curve point domain, else `-1`.
    pub point_in_spline: i64,
    /// Points in the current spline (0 outside curve domains).
    pub spline_point_count: usize,
    /// Spline type code of the current spline in curve domains
    /// (0=Poly, 1=Bezier, 2=Nurbs; see [`CurveSplineType`]).
    pub spline_type_code: i64,
    /// Scene time in seconds for `FieldExpr::SceneTime` (K-SIM15);
    /// 0 falls back to the thread-local scope set by graph evaluation.
    pub scene_time_s: f64,
    /// NURBS order of the current spline (curve domains; 0 = unset,
    /// `FieldExpr::NurbsOrder` falls back to the Blender default 4).
    pub nurbs_order: f64,
    /// NURBS weight of the current point (curve point domain).
    pub nurbs_weight: f64,
    /// Spline cyclic flag of the current spline (curve domains).
    pub spline_cyclic: f64,
    /// Point radius of the current curve point (curve point domain;
    /// Blender default 1.0 when no radius attribute is stored).
    pub curve_radius: f64,
    /// Point tilt of the current curve point (curve point domain).
    pub curve_tilt: f64,
    /// Spline resolution_per_segment (curve domains; 0 = unset, the
    /// `SplineResolution` field falls back to Blender spline defaults).
    pub spline_resolution: f64,
    /// Bezier handle positions of the current curve point (zero
    /// outside evaluation sites that carry handles, e.g.
    /// SetCurveHandles; see `VectorFieldExpr::CurveHandleLeft`).
    pub curve_handle_left: Vec3,
    pub curve_handle_right: Vec3,
    /// Float-coerced named attributes of the input geometry (curve &
    /// mesh evaluation sites), shared across elements; `None` outside
    /// those sites, where `NamedFloatAttribute` yields its fallback.
    pub named_float_attributes: Option<std::sync::Arc<std::collections::BTreeMap<String, Vec<f64>>>>,
    /// Vector-coerced named attributes (Float3 / Color RGB) across
    /// mesh & curve evaluation sites (`VectorFieldExpr::NamedVectorAttribute`).
    pub named_vec_attributes: Option<std::sync::Arc<std::collections::BTreeMap<String, Vec<Vec3>>>>,
    /// Color-coerced named attributes (Color / Float3+alpha=1) across
    /// mesh & curve evaluation sites (`ColorFieldExpr::NamedColorAttribute`).
    pub named_color_attributes: Option<std::sync::Arc<std::collections::BTreeMap<String, Vec<[f64; 4]>>>>,
    /// Unit tangent vector at the current element (curve spline tangent
    /// or mesh UV/surface tangent; Blender Curve Tangent / Input Tangent).
    pub tangent: Vec3,
    /// Grease Pencil stroke point color of the current GP point
    /// (white outside GP evaluation sites).
    pub gp_color: [f64; 4],
    /// Grease Pencil fill color of the current GP stroke.
    pub gp_fill_color: [f64; 4],
    /// Grease Pencil stroke opacity (stroke domain).
    pub gp_opacity: f64,
    /// Grease Pencil fill opacity (stroke domain).
    pub gp_fill_opacity: f64,
    /// Grease Pencil point softness of the current GP point.
    pub gp_softness: f64,
    /// Grease Pencil draw time of the current GP point (kernel D6).
    pub gp_draw_time: f64,
    /// Grease Pencil fill id of the current GP stroke (kernel D6).
    pub gp_fill_id: f64,
    /// Grease Pencil stroke visibility 0/1 (kernel D6).
    pub gp_visible: f64,
    /// Grease Pencil material index of the current GP stroke (D6).
    pub gp_material_index: f64,
}

thread_local! {
    static SCENE_TIME_S: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

/// Sets the thread-local scene-time scope used by `FieldExpr::SceneTime`
/// during graph evaluation; returns the previous value.
pub fn set_scene_time_scope(t: f64) -> f64 {
    SCENE_TIME_S.with(|c| {
        let prev = c.get();
        c.set(t);
        prev
    })
}

pub fn scene_time_scope() -> f64 {
    SCENE_TIME_S.with(|c| c.get())
}

impl Default for FieldContext {
    fn default() -> Self {
        Self {
            index: 0,
            count: 0,
            pos: Vec3::new(0.0, 0.0, 0.0),
            normal: Vec3::new(0.0, 0.0, 1.0),
            seed: 0,
            face_area: 0.0,
            edge_angle_deg: 0.0,
            is_planar: false,
            material_index: 0,
            id: 0,
            island_id: 0,
            uv: [0.0, 0.0],
            neighbor_count: 0.0,
            is_boundary: false,
            topology: None,
            corner_index: -1,
            curve_topology: None,
            spline_index: -1,
            point_in_spline: -1,
            spline_point_count: 0,
            spline_type_code: 0,
            scene_time_s: 0.0,
            nurbs_order: 0.0,
            nurbs_weight: 1.0,
            spline_cyclic: 0.0,
            curve_radius: 1.0,
            curve_tilt: 0.0,
            spline_resolution: 0.0,
            curve_handle_left: Vec3::ZERO,
            curve_handle_right: Vec3::ZERO,
            named_float_attributes: None,
            named_vec_attributes: None,
            named_color_attributes: None,
            tangent: Vec3::X,
            gp_color: [1.0; 4],
            gp_fill_color: [1.0; 4],
            gp_opacity: 1.0,
            gp_fill_opacity: 1.0,
            gp_softness: 0.0,
            gp_draw_time: 0.0,
            gp_fill_id: -1.0,
            gp_visible: 1.0,
            gp_material_index: 0.0,
        }
    }
}

fn curve_target_index(field: &Option<Box<FieldExpr>>, ctx: &FieldContext, fallback: f64) -> i64 {
    match field {
        Some(f) => f.eval(ctx).round() as i64,
        None => fallback.round() as i64,
    }
}

fn topology_target_index(field: &Option<Box<FieldExpr>>, ctx: &FieldContext, fallback: f64) -> i64 {
    match field {
        Some(f) => f.eval(ctx).round() as i64,
        None => fallback.round() as i64,
    }
}

fn topology_current_corner(ctx: &FieldContext) -> i64 {
    if ctx.corner_index >= 0 {
        ctx.corner_index
    } else {
        ctx.index as i64
    }
}

/// Composable scalar field expression evaluated per element.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum FieldExpr {
    Const {
        value: f64,
    },
    IndexNorm,
    PosX,
    PosY,
    PosZ,
    DistanceFromOrigin,
    /// Scene time in seconds (Blender Scene Time node, K-SIM15).
    SceneTime,
    /// NURBS order of the current spline (Blender NURBS Order field).
    NurbsOrder,
    /// Weight of the current control point (Blender NURBS Weight field).
    NurbsWeight,
    /// Whether the current spline is cyclic (Blender Input Spline Cyclic).
    SplineCyclic,
    /// Radius of the current curve point (Blender Input Radius field).
    CurveRadius,
    /// Tilt of the current curve point (Blender Input Tilt field).
    CurveTilt,
    /// Opacity of the current Grease Pencil stroke (Blender Grease
    /// Pencil Opacity input field).
    GreasePencilOpacity,
    /// Fill opacity of the current Grease Pencil stroke.
    GreasePencilFillOpacity,
    /// Softness of the current Grease Pencil point (Blender Grease
    /// Pencil Softness input field).
    GreasePencilSoftness,
    /// Draw time of the current Grease Pencil point (kernel D6).
    GreasePencilDrawTime,
    /// Fill id of the current Grease Pencil stroke (kernel D6).
    GreasePencilFillId,
    /// Stroke visibility 0/1 of the current GP stroke (kernel D6).
    GreasePencilStrokeVisibility,
    /// Material index of the current GP stroke (kernel D6).
    GreasePencilMaterialIndex,
    /// Resolution per segment of the current spline (Blender Input
    /// Spline Resolution field).
    SplineResolution,
    /// Named float attribute by name with fallback (Blender Named
    /// Attribute field across curve & mesh domains).
    NamedFloatAttribute {
        name: String,
        fallback: Box<FieldExpr>,
    },
    /// Whether a named attribute exists on the current geometry
    /// (`1.0` if present in float/vector/color maps, else `0.0`;
    /// Blender Named Attribute `Exists` output socket).
    NamedAttributeExists {
        name: String,
    },
    /// Length of the current edge in edge-domain evaluation (`0.0` outside edge domain).
    EdgeLength,
    /// Whether the current edge is smooth-shaded (`1.0` / `0.0`; Blender Input Edge Smooth).
    EdgeSmooth,
    /// Whether the current face is smooth-shaded (`1.0` / `0.0`; Blender Input Face Smooth).
    FaceSmooth,
    /// Components of the current element's unit tangent (`ctx.tangent`).
    TangentX,
    TangentY,
    TangentZ,
    HashNoise {
        #[serde(default = "default_one_f64")]
        scale: f64,
        #[serde(default)]
        seed_offset: u64,
    },
    SinWave {
        #[serde(default = "default_one_f64")]
        freq: f64,
        #[serde(default)]
        phase: f64,
    },
    Add {
        a: Box<FieldExpr>,
        b: Box<FieldExpr>,
    },
    Mul {
        a: Box<FieldExpr>,
        b: Box<FieldExpr>,
    },
    Mix {
        a: Box<FieldExpr>,
        b: Box<FieldExpr>,
        factor: f64,
    },
    Clamp {
        inner: Box<FieldExpr>,
        min: f64,
        max: f64,
    },
    /// Raw element index as float.
    Index,
    /// Per-element normal components.
    NormalX,
    NormalY,
    NormalZ,
    /// Deterministic random value in `[0, 1]` keyed by element index (Blender Random Value by ID).
    RandomById {
        #[serde(default)]
        seed_offset: u64,
    },
    Sub {
        a: Box<FieldExpr>,
        b: Box<FieldExpr>,
    },
    /// Division; zero divisor yields `0.0` (documented, deterministic).
    Div {
        a: Box<FieldExpr>,
        b: Box<FieldExpr>,
    },
    Pow {
        a: Box<FieldExpr>,
        b: Box<FieldExpr>,
    },
    Min {
        a: Box<FieldExpr>,
        b: Box<FieldExpr>,
    },
    Max {
        a: Box<FieldExpr>,
        b: Box<FieldExpr>,
    },
    Abs {
        inner: Box<FieldExpr>,
    },
    Sqrt {
        inner: Box<FieldExpr>,
    },
    /// Euclidean modulo; zero divisor yields `0.0` (documented, deterministic).
    Mod {
        a: Box<FieldExpr>,
        b: Box<FieldExpr>,
    },
    /// Stable element id (falls back to the element index when no explicit id is set).
    Id,
    /// Face area (face/corner domains; 0 elsewhere).
    FaceArea,
    /// Dihedral angle in degrees (edge domain; 0 elsewhere/boundary).
    EdgeAngle,
    /// Whether the current face is planar, as 1.0/0.0 (face/corner domains).
    IsPlanar,
    /// Material index of the current face (face/corner domains).
    MaterialIndex,
    /// Material Selection (Blender material_selection field; audit F40):
    /// 1.0 when the current element's material slot equals the index field.
    MaterialSelection {
        index: Box<FieldExpr>,
    },
    /// Connected-component (island) index of the current element.
    IslandIndex,
    /// Whether the current element is a spline endpoint (index 0 or last).
    IsEndpoint,
    /// Normalized position along the current spline (curve point domains; equals IndexNorm).
    SplineParameter,
    /// U coordinate of the current UV sample.
    UvX,
    /// V coordinate of the current UV sample.
    UvY,
    /// Adjacent-element count at the current element (Blender topology neighbor inputs).
    NeighborCount,
    /// Whether the current element touches a boundary (Blender boundary selections).
    IsBoundary,
    /// Global index of the current corner (corner domain; the element index elsewhere).
    CornerIndex,
    /// Blender *Corners of Face*: a corner of a face chosen by sort index.
    /// `face_index` defaults to the context index; negative sort indices wrap;
    /// `sort_weight` (evaluated in the corner domain) stable-sorts candidates.
    CornersOfFace {
        #[serde(default)]
        face_index: Option<Box<FieldExpr>>,
        #[serde(default)]
        sort_index: Option<Box<FieldExpr>>,
        #[serde(default)]
        sort_weight: Option<Box<FieldExpr>>,
    },
    /// Blender *Corners of Edge*: a corner attached to an edge, chosen by sort index.
    CornersOfEdge {
        #[serde(default)]
        edge_index: Option<Box<FieldExpr>>,
        #[serde(default)]
        sort_index: Option<Box<FieldExpr>>,
        #[serde(default)]
        sort_weight: Option<Box<FieldExpr>>,
    },
    /// Blender *Corners of Vertex*: a corner attached to a vertex, chosen by sort index.
    CornersOfVertex {
        #[serde(default)]
        vertex_index: Option<Box<FieldExpr>>,
        #[serde(default)]
        sort_index: Option<Box<FieldExpr>>,
        #[serde(default)]
        sort_weight: Option<Box<FieldExpr>>,
    },
    /// Blender *Edges of Vertex*: an edge attached to a vertex, chosen by sort index.
    /// `sort_weight` is evaluated in the edge domain.
    EdgesOfVertex {
        #[serde(default)]
        vertex_index: Option<Box<FieldExpr>>,
        #[serde(default)]
        sort_index: Option<Box<FieldExpr>>,
        #[serde(default)]
        sort_weight: Option<Box<FieldExpr>>,
    },
    /// Blender *Corners of Face* `Total` output: corners per face (0 if invalid).
    CornersOfFaceTotal {
        #[serde(default)]
        face_index: Option<Box<FieldExpr>>,
    },
    /// Blender *Corners of Edge* `Total` output: corners per edge (0 if invalid).
    CornersOfEdgeTotal {
        #[serde(default)]
        edge_index: Option<Box<FieldExpr>>,
    },
    /// Blender *Corners of Vertex* `Total` output: corners per vertex (0 if invalid).
    CornersOfVertexTotal {
        #[serde(default)]
        vertex_index: Option<Box<FieldExpr>>,
    },
    /// Blender *Edges of Vertex* `Total` output: edges per vertex (0 if invalid).
    EdgesOfVertexTotal {
        #[serde(default)]
        vertex_index: Option<Box<FieldExpr>>,
    },
    /// Blender *Face Neighbors* `Face Count`: neighbor faces of a face
    /// (faces sharing an edge with it, excluding itself).
    FaceNeighborCount {
        #[serde(default)]
        face_index: Option<Box<FieldExpr>>,
    },
    /// Blender *Edge Neighbors* `Face Count`: faces using an edge.
    EdgeNeighborFaceCount {
        #[serde(default)]
        edge_index: Option<Box<FieldExpr>>,
    },
    /// Blender *Edge Vertices* `Vertex Index 1` (lower endpoint in this
    /// kernel's sorted edge list).
    EdgeVertexIndex1 {
        #[serde(default)]
        edge_index: Option<Box<FieldExpr>>,
    },
    /// Blender *Edge Vertices* `Vertex Index 2` (higher endpoint here).
    EdgeVertexIndex2 {
        #[serde(default)]
        edge_index: Option<Box<FieldExpr>>,
    },
    /// Blender *Edges to Face Groups* `Face Group ID` (face domain;
    /// `boundary_edges` field per edge, default all-boundary).
    FaceGroupId {
        #[serde(default)]
        boundary_edges: Option<Box<FieldExpr>>,
    },
    /// Blender *Face of Corner*: face index of a corner (current corner by default).
    FaceOfCorner {
        #[serde(default)]
        corner_index: Option<Box<FieldExpr>>,
    },
    /// Blender *Face of Corner* `Index in Face` output.
    IndexInFace {
        #[serde(default)]
        corner_index: Option<Box<FieldExpr>>,
    },
    /// Blender *Vertex of Corner*: vertex index of a corner.
    VertexOfCorner {
        #[serde(default)]
        corner_index: Option<Box<FieldExpr>>,
    },
    /// Blender *Edges of Corner* `Next Edge Index` output.
    NextEdgeOfCorner {
        #[serde(default)]
        corner_index: Option<Box<FieldExpr>>,
    },
    /// Blender *Edges of Corner* `Previous Edge Index` output.
    PrevEdgeOfCorner {
        #[serde(default)]
        corner_index: Option<Box<FieldExpr>>,
    },
    /// Blender *Offset Corner in Face*: corner moved by `offset` around its face.
    OffsetCornerInFace {
        #[serde(default)]
        corner_index: Option<Box<FieldExpr>>,
        #[serde(default)]
        offset: Option<Box<FieldExpr>>,
    },
    /// X component of a vector field (Blender Separate Vector / Combine XYZ inverse).
    VecX { inner: Box<VectorFieldExpr> },
    /// Y component of a vector field.
    VecY { inner: Box<VectorFieldExpr> },
    /// Z component of a vector field.
    VecZ { inner: Box<VectorFieldExpr> },
    /// Component of a vector field by index 0..2 (Blender Get Vector Component);
    /// other indices yield `0.0`.
    VecComponent {
        inner: Box<VectorFieldExpr>,
        index: Box<FieldExpr>,
    },
    /// Euclidean length of a vector field.
    VecLength { inner: Box<VectorFieldExpr> },
    /// Dot product of two vector fields.
    VecDot {
        a: Box<VectorFieldExpr>,
        b: Box<VectorFieldExpr>,
    },
    /// Red channel of a color field (Blender Separate Color, RGB mode).
    ColorRed { inner: Box<ColorFieldExpr> },
    /// Green channel of a color field.
    ColorGreen { inner: Box<ColorFieldExpr> },
    /// Blue channel of a color field.
    ColorBlue { inner: Box<ColorFieldExpr> },
    /// Alpha channel of a color field.
    ColorAlpha { inner: Box<ColorFieldExpr> },
    /// X Euler angle (radians) of a rotation field (Blender Separate Rotation).
    RotationEulerX { inner: Box<RotationFieldExpr> },
    /// Y Euler angle (radians) of a rotation field.
    RotationEulerY { inner: Box<RotationFieldExpr> },
    /// Z Euler angle (radians) of a rotation field.
    RotationEulerZ { inner: Box<RotationFieldExpr> },
    /// Spline (curve) index of the current element in curve domains (else -1).
    SplineIndex,
    /// Index of the current point within its spline in the curve point domain.
    PointIndexInSpline,
    /// Spline type code of the current spline in curve domains
    /// (0=Poly, 1=Bezier, 2=Nurbs; 0 outside curve domains).
    SplineType,
    /// Blender *Curve of Point*: spline index of a point (current point by default).
    CurveOfPoint {
        #[serde(default)]
        point_index: Option<Box<FieldExpr>>,
    },
    /// Blender *Curve of Point* `Index in Curve` output.
    IndexInCurve {
        #[serde(default)]
        point_index: Option<Box<FieldExpr>>,
    },
    /// Blender *Points of Curve*: a point of a spline chosen by sort index
    /// (negative wraps; `sort_weight` evaluated in the point domain).
    PointsOfCurve {
        #[serde(default)]
        curve_index: Option<Box<FieldExpr>>,
        #[serde(default)]
        sort_index: Option<Box<FieldExpr>>,
        #[serde(default)]
        sort_weight: Option<Box<FieldExpr>>,
    },
    /// Blender *Points of Curve* `Total` output (0 if invalid).
    PointsOfCurveTotal {
        #[serde(default)]
        curve_index: Option<Box<FieldExpr>>,
    },
    /// Blender *Spline Parameter* `Length` output: distance along the spline
    /// for points; accumulated length before the spline in the curve domain.
    SplineLength,
    /// Blender *Endpoint Selection*: 1.0 for the first `start_size` and last
    /// `end_size` points of each spline (sizes are fields evaluated on the
    /// current spline).
    EndpointSelection {
        start_size: Box<FieldExpr>,
        end_size: Box<FieldExpr>,
    },
    /// Blender *Handle Type Selection*: 1.0 when the current Bezier point's
    /// handle type (`mode`: "left"/"right"/"both") equals `handle_type`
    /// ("free"/"auto"/"vector"/"align"); non-Bezier splines never match.
    HandleTypeSelection {
        handle_type: String,
        #[serde(default = "default_handle_mode_both")]
        mode: String,
    },
    // --- K-SIM19 function nodes (scalar) ---
    /// Blender Boolean Math node as a field (threshold > 0.5).
    BooleanMath {
        a: Box<FieldExpr>,
        #[serde(default)]
        b: Option<Box<FieldExpr>>,
        operation: String,
    },
    /// Blender Compare node as a field.
    Compare {
        a: Box<FieldExpr>,
        b: Box<FieldExpr>,
        operation: String,
        #[serde(default)]
        epsilon: f64,
    },
    /// Blender Integer Math node as a field.
    IntegerMath {
        a: Box<FieldExpr>,
        #[serde(default)]
        b: Option<Box<FieldExpr>>,
        operation: String,
    },
    /// Blender Bit Math node as a field.
    BitMath {
        a: Box<FieldExpr>,
        #[serde(default)]
        b: Option<Box<FieldExpr>>,
        operation: String,
    },
    /// Blender Float to Integer node as a field (`mode`: round/floor/ceil/trunc).
    FloatToInteger {
        inner: Box<FieldExpr>,
        #[serde(default = "default_round_mode")]
        mode: String,
    },
    /// Blender Hash Value node: deterministic hash of a scalar input.
    HashValue {
        value: Box<FieldExpr>,
        #[serde(default)]
        seed_offset: u64,
    },
    /// Blender Map Range node as a field (linear mode).
    MapRange {
        value: Box<FieldExpr>,
        from_min: f64,
        from_max: f64,
        to_min: f64,
        to_max: f64,
        #[serde(default = "default_true_bool_field")]
        clamp_result: bool,
    },
    /// Blender Map Range node with full interpolation modes (`linear`, `stepped`, `smoothstep`, `smootherstep`).
    MapRangeMode {
        value: Box<FieldExpr>,
        from_min: f64,
        from_max: f64,
        to_min: f64,
        to_max: f64,
        #[serde(default)]
        interpolation_type: String,
        #[serde(default = "default_steps_field")]
        steps: f64,
        #[serde(default = "default_true_bool_field")]
        clamp_result: bool,
    },
    /// Blender Noise Texture node (3D/4D FBM value noise with octaves, roughness, lacunarity).
    NoiseTexture {
        #[serde(default = "default_one_f64")]
        scale: f64,
        #[serde(default = "default_noise_detail")]
        detail: f64,
        #[serde(default = "default_half_f64")]
        roughness: f64,
        #[serde(default = "default_two_f64")]
        lacunarity: f64,
        #[serde(default)]
        w: f64,
        #[serde(default)]
        seed_offset: u64,
    },
    /// Voronoi F1 distance field (Blender Voronoi Texture Distance output,
    /// feature points jittered per unit cell by hash).
    VoronoiF1 {
        #[serde(default = "default_one_f64")]
        scale: f64,
        #[serde(default)]
        seed_offset: u64,
    },
}

fn default_round_mode() -> String {
    "round".to_string()
}
fn default_true_bool_field() -> bool {
    true
}
fn default_steps_field() -> f64 {
    4.0
}
fn default_noise_detail() -> f64 {
    2.0
}
fn default_half_f64() -> f64 {
    0.5
}
fn default_two_f64() -> f64 {
    2.0
}

fn value_noise_4d_fbm(p: Vec3, w: f64, scale: f64, detail: f64, roughness: f64, lacunarity: f64, seed: u64) -> f64 {
    let sc = if scale.is_finite() { scale.max(1e-4) } else { 1.0 };
    let octs = detail.clamp(0.0, 15.0);
    let n_full = (octs.floor() as usize).saturating_add(1).min(15);
    let rem = octs - octs.floor();
    let rough = roughness.clamp(0.0, 1.0);
    let lac = lacunarity.clamp(0.1, 8.0);
    let mut sp = p * sc;
    let mut sw = w * sc;
    let mut amp = 1.0;
    let mut sum = 0.0;
    let mut max_amp = 0.0;
    for oct in 0..=n_full {
        let oct_seed = seed ^ (oct as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let iw0 = sw.floor() as i64;
        let fw = sw - iw0 as f64;
        let uw = fw * fw * (3.0 - 2.0 * fw);
        let v0 = value_noise_3d(sp, oct_seed ^ (iw0 as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93));
        let v1 = if uw.abs() > 1e-12 {
            value_noise_3d(sp, oct_seed ^ ((iw0 + 1) as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93))
        } else {
            v0
        };
        let sample = v0 + (v1 - v0) * uw;
        let w_oct = if oct < n_full { amp } else { amp * rem };
        if w_oct > 1e-12 {
            sum += sample * w_oct;
            max_amp += w_oct;
        }
        sp = sp * lac;
        sw *= lac;
        amp *= rough;
    }
    if max_amp > 1e-12 { sum / max_amp } else { 0.5 }
}

fn voronoi_f1(p: Vec3, seed: u64) -> f64 {
    let cell = [p.x.floor() as i64, p.y.floor() as i64, p.z.floor() as i64];
    let mut best = f64::INFINITY;
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let c = [cell[0] + dx, cell[1] + dy, cell[2] + dz];
                let mut h = seed
                    ^ (c[0] as u64).wrapping_mul(0x9E3779B97F4A7C15)
                    ^ (c[1] as u64).wrapping_mul(0xC2B2AE3D27D4EB4F)
                    ^ (c[2] as u64).wrapping_mul(0x165667B19E3779F9);
                let mut jit = [0.0f64; 3];
                for k in 0..3 {
                    h = splitmix64_geo(h);
                    jit[k] = ((h >> 11) as f64) / ((1u64 << 53) as f64);
                }
                let fp = Vec3::new(c[0] as f64 + jit[0], c[1] as f64 + jit[1], c[2] as f64 + jit[2]);
                best = best.min((p - fp).len());
            }
        }
    }
    best
}

pub(crate) fn default_one_f64() -> f64 {
    1.0
}

fn default_handle_mode_both() -> String {
    "both".to_string()
}

pub(crate) fn splitmix64_geo(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

pub(crate) fn hash_unit_f64(seed: u64, idx: usize, salt: u64) -> f64 {
    let h = splitmix64_geo(seed ^ (idx as u64).wrapping_mul(0x517cc1b727220a95) ^ salt);
    ((h >> 11) as f64) / ((1u64 << 53) as f64)
}

fn value_noise_3d(p: Vec3, seed: u64) -> f64 {
    let ix = p.x.floor() as i64;
    let iy = p.y.floor() as i64;
    let iz = p.z.floor() as i64;
    let fx = p.x - ix as f64;
    let fy = p.y - iy as f64;
    let fz = p.z - iz as f64;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let uz = fz * fz * (3.0 - 2.0 * fz);
    let corner = |dx: i64, dy: i64, dz: i64| -> f64 {
        let kx = (ix + dx) as u64;
        let ky = (iy + dy) as u64;
        let kz = (iz + dz) as u64;
        let h = splitmix64_geo(
            seed ^ kx.wrapping_mul(0x9e3779b185ebca87)
                ^ ky.wrapping_mul(0xc2b2ae3d27d4eb4f)
                ^ kz.wrapping_mul(0x165667b19e3779f9),
        );
        ((h >> 11) as f64) / ((1u64 << 53) as f64)
    };
    let c000 = corner(0, 0, 0);
    let c100 = corner(1, 0, 0);
    let c010 = corner(0, 1, 0);
    let c110 = corner(1, 1, 0);
    let c001 = corner(0, 0, 1);
    let c101 = corner(1, 0, 1);
    let c011 = corner(0, 1, 1);
    let c111 = corner(1, 1, 1);
    let x00 = c000 + (c100 - c000) * ux;
    let x10 = c010 + (c110 - c010) * ux;
    let x01 = c001 + (c101 - c001) * ux;
    let x11 = c011 + (c111 - c011) * ux;
    let y0 = x00 + (x10 - x00) * uy;
    let y1 = x01 + (x11 - x01) * uy;
    y0 + (y1 - y0) * uz
}

impl FieldExpr {
    pub fn eval(&self, ctx: &FieldContext) -> f64 {
        match self {
            Self::Const { value } => *value,
            Self::IndexNorm => {
                if ctx.count <= 1 {
                    0.0
                } else {
                    (ctx.index as f64) / ((ctx.count - 1) as f64)
                }
            }
            Self::SplineParameter => {
                // Blender Spline Parameter Factor: arc-length portion along the
                // spline (points) or accumulated-length portion (curve domain).
                // Falls back to IndexNorm outside curve contexts (legacy behavior).
                match &ctx.curve_topology {
                    Some(topo) if ctx.point_in_spline >= 0 && ctx.spline_index >= 0 => {
                        let s = ctx.spline_index as usize;
                        let len = topo.spline_lengths.get(s).copied().unwrap_or(0.0);
                        if len > 1e-15 && ctx.index < topo.point_length_prefix.len() {
                            topo.point_length_prefix[ctx.index] / len
                        } else {
                            0.0
                        }
                    }
                    Some(topo) if ctx.spline_index >= 0 => {
                        let s = ctx.spline_index as usize;
                        if topo.total_length > 1e-15 {
                            topo.spline_length_start.get(s).copied().unwrap_or(0.0)
                                / topo.total_length
                        } else if topo.spline_count() > 1 {
                            (s as f64) / ((topo.spline_count() - 1) as f64)
                        } else {
                            0.0
                        }
                    }
                    _ => {
                        if ctx.count <= 1 {
                            0.0
                        } else {
                            (ctx.index as f64) / ((ctx.count - 1) as f64)
                        }
                    }
                }
            }
            Self::SceneTime => {
                if ctx.scene_time_s != 0.0 {
                    ctx.scene_time_s
                } else {
                    scene_time_scope()
                }
            }
            Self::NurbsOrder => {
                if ctx.spline_type_code == 2 {
                    if ctx.nurbs_order > 0.0 { ctx.nurbs_order } else { 4.0 }
                } else {
                    0.0
                }
            }
            Self::NurbsWeight => ctx.nurbs_weight,
            Self::SplineCyclic => ctx.spline_cyclic,
            Self::CurveRadius => ctx.curve_radius,
            Self::CurveTilt => ctx.curve_tilt,
            Self::GreasePencilOpacity => ctx.gp_opacity,
            Self::GreasePencilFillOpacity => ctx.gp_fill_opacity,
            Self::GreasePencilSoftness => ctx.gp_softness,
            Self::GreasePencilDrawTime => ctx.gp_draw_time,
            Self::GreasePencilFillId => ctx.gp_fill_id,
            Self::GreasePencilStrokeVisibility => ctx.gp_visible,
            Self::GreasePencilMaterialIndex => ctx.gp_material_index,
            Self::NamedFloatAttribute { name, fallback } => {
                match &ctx.named_float_attributes {
                    Some(map) => match map.get(name) {
                        Some(values) => values
                            .get(ctx.index)
                            .or_else(|| values.first())
                            .copied()
                            .unwrap_or_else(|| fallback.eval(ctx)),
                        None => fallback.eval(ctx),
                    },
                    None => fallback.eval(ctx),
                }
            }
            Self::NamedAttributeExists { name } => {
                let in_f = ctx.named_float_attributes.as_ref().is_some_and(|m| m.contains_key(name));
                let in_v = ctx.named_vec_attributes.as_ref().is_some_and(|m| m.contains_key(name));
                let in_c = ctx.named_color_attributes.as_ref().is_some_and(|m| m.contains_key(name));
                if in_f || in_v || in_c { 1.0 } else { 0.0 }
            }
            Self::EdgeLength => match &ctx.topology {
                Some(topo) => match topo.edges.get(ctx.index) {
                    Some(&(a, b)) => (topo.vert_pos(b) - topo.vert_pos(a)).len(),
                    None => 0.0,
                },
                None => 0.0,
            },
            Self::EdgeSmooth => match &ctx.topology {
                Some(topo) if topo.edge_is_smooth(ctx.index) => 1.0,
                Some(_) => 0.0,
                None => 1.0,
            },
            Self::FaceSmooth => match &ctx.topology {
                Some(topo) if topo.face_is_smooth(ctx.index) => 1.0,
                Some(_) => 0.0,
                None => 1.0,
            },
            Self::TangentX => ctx.tangent.x,
            Self::TangentY => ctx.tangent.y,
            Self::TangentZ => ctx.tangent.z,
            Self::SplineResolution => {
                if ctx.spline_resolution > 0.0 {
                    ctx.spline_resolution
                } else if ctx.spline_type_code == 1 || ctx.spline_type_code == 2 {
                    12.0 // Blender default resolution_u for bezier/nurbs splines
                } else {
                    1.0 // poly splines are not subdivided
                }
            }
            Self::BooleanMath { a, b, operation } => {
                let av = a.eval(ctx) > 0.5;
                let bv = b.as_ref().map(|x| x.eval(ctx) > 0.5).unwrap_or(false);
                let r = match operation.as_str() {
                    "and" => av && bv,
                    "or" => av || bv,
                    "xor" => av ^ bv,
                    "nand" => !(av && bv),
                    "nor" => !(av || bv),
                    "xnor" => !(av ^ bv),
                    "not" => !av,
                    _ => av && bv,
                };
                if r { 1.0 } else { 0.0 }
            }
            Self::Compare { a, b, operation, epsilon } => {
                let (x, y) = (a.eval(ctx), b.eval(ctx));
                let r = match operation.as_str() {
                    "less_than" => x < y,
                    "less_equal" => x <= y,
                    "greater_than" => x > y,
                    "greater_equal" => x >= y,
                    "equal" => (x - y).abs() <= *epsilon,
                    "not_equal" => (x - y).abs() > *epsilon,
                    _ => x < y,
                };
                if r { 1.0 } else { 0.0 }
            }
            Self::IntegerMath { a, b, operation } => {
                let x = a.eval(ctx).round() as i64;
                let y = b.as_ref().map(|v| v.eval(ctx).round() as i64).unwrap_or(0);
                let r: i64 = match operation.as_str() {
                    "add" => x.wrapping_add(y),
                    "subtract" => x.wrapping_sub(y),
                    "multiply" => x.wrapping_mul(y),
                    "divide" => if y == 0 { 0 } else { x / y },
                    "modulo" => if y == 0 { 0 } else { x % y },
                    "power" => {
                        if y < 0 { 0 } else { x.checked_pow(y.min(62) as u32).unwrap_or(i64::MAX) }
                    }
                    "minimum" => x.min(y),
                    "maximum" => x.max(y),
                    "absolute" => x.abs(),
                    _ => x.wrapping_add(y),
                };
                r as f64
            }
            Self::BitMath { a, b, operation } => {
                let x = a.eval(ctx).round() as i64;
                let y = b.as_ref().map(|v| v.eval(ctx).round() as i64).unwrap_or(0);
                let r: i64 = match operation.as_str() {
                    "bitwise_and" | "and" => x & y,
                    "bitwise_or" | "or" => x | y,
                    "bitwise_xor" | "xor" => x ^ y,
                    "bitwise_not" | "not" => !x,
                    "shift_left" => x.wrapping_shl((y & 63) as u32),
                    "shift_right" => x.wrapping_shr((y & 63) as u32),
                    _ => x & y,
                };
                r as f64
            }
            Self::FloatToInteger { inner, mode } => {
                let v = inner.eval(ctx);
                match mode.as_str() {
                    "floor" => v.floor(),
                    "ceil" => v.ceil(),
                    "trunc" => v.trunc(),
                    _ => v.round(),
                }
            }
            Self::HashValue { value, seed_offset } => {
                let v = value.eval(ctx);
                let h = splitmix64_geo(
                    v.to_bits() ^ (ctx.index as u64).wrapping_mul(0x9E3779B97F4A7C15) ^ seed_offset ^ ctx.seed,
                );
                ((h >> 11) as f64) / ((1u64 << 53) as f64)
            }
            Self::MapRange { value, from_min, from_max, to_min, to_max, clamp_result } => {
                let denom = from_max - from_min;
                let mut t = if denom.abs() < 1e-30 { 0.0 } else { (value.eval(ctx) - from_min) / denom };
                if *clamp_result {
                    t = t.clamp(0.0, 1.0);
                }
                to_min + t * (to_max - to_min)
            }
            Self::MapRangeMode {
                value,
                from_min,
                from_max,
                to_min,
                to_max,
                interpolation_type,
                steps,
                clamp_result,
            } => {
                let denom = from_max - from_min;
                let mut t = if denom.abs() < 1e-30 { 0.0 } else { (value.eval(ctx) - from_min) / denom };
                if *clamp_result {
                    t = t.clamp(0.0, 1.0);
                }
                let mapped = match interpolation_type.trim().to_ascii_lowercase().as_str() {
                    "stepped" | "step" => {
                        let n = steps.round().max(1.0);
                        (t.clamp(0.0, 1.0) * n).floor() / n
                    }
                    "smoothstep" => {
                        let u = t.clamp(0.0, 1.0);
                        u * u * (3.0 - 2.0 * u)
                    }
                    "smootherstep" => {
                        let u = t.clamp(0.0, 1.0);
                        u * u * u * (u * (u * 6.0 - 15.0) + 10.0)
                    }
                    _ => t,
                };
                to_min + mapped * (to_max - to_min)
            }
            Self::NoiseTexture {
                scale,
                detail,
                roughness,
                lacunarity,
                w,
                seed_offset,
            } => value_noise_4d_fbm(
                ctx.pos,
                *w,
                *scale,
                *detail,
                *roughness,
                *lacunarity,
                ctx.seed ^ *seed_offset,
            ),
            Self::VoronoiF1 { scale, seed_offset } => {
                voronoi_f1(ctx.pos * scale.max(1e-4), *seed_offset ^ ctx.seed)
            }
            Self::PosX => ctx.pos.x,
            Self::PosY => ctx.pos.y,
            Self::PosZ => ctx.pos.z,
            Self::DistanceFromOrigin => ctx.pos.len(),
            Self::HashNoise { scale, seed_offset } => {
                value_noise_3d(ctx.pos * scale.max(1e-4), ctx.seed ^ *seed_offset)
            }
            Self::SinWave { freq, phase } => (ctx.pos.len() * *freq + *phase).sin() * 0.5 + 0.5,
            Self::Add { a, b } => a.eval(ctx) + b.eval(ctx),
            Self::Mul { a, b } => a.eval(ctx) * b.eval(ctx),
            Self::Mix { a, b, factor } => {
                let t = factor.clamp(0.0, 1.0);
                a.eval(ctx) * (1.0 - t) + b.eval(ctx) * t
            }
            Self::Clamp { inner, min, max } => {
                let lo = min.min(*max);
                let hi = min.max(*max);
                inner.eval(ctx).clamp(lo, hi)
            }
            Self::Index => ctx.index as f64,
            Self::NormalX => ctx.normal.x,
            Self::NormalY => ctx.normal.y,
            Self::NormalZ => ctx.normal.z,
            Self::RandomById { seed_offset } => {
                hash_unit_f64(ctx.seed ^ *seed_offset, ctx.index, 77)
            }
            Self::Sub { a, b } => a.eval(ctx) - b.eval(ctx),
            Self::Div { a, b } => {
                let divisor = b.eval(ctx);
                if divisor == 0.0 {
                    0.0
                } else {
                    a.eval(ctx) / divisor
                }
            }
            Self::Pow { a, b } => a.eval(ctx).powf(b.eval(ctx)),
            Self::Min { a, b } => a.eval(ctx).min(b.eval(ctx)),
            Self::Max { a, b } => a.eval(ctx).max(b.eval(ctx)),
            Self::Abs { inner } => inner.eval(ctx).abs(),
            Self::Sqrt { inner } => inner.eval(ctx).max(0.0).sqrt(),
            Self::Mod { a, b } => {
                let divisor = b.eval(ctx);
                if divisor == 0.0 {
                    0.0
                } else {
                    a.eval(ctx).rem_euclid(divisor)
                }
            }
            Self::Id => {
                if ctx.id != 0 {
                    ctx.id as f64
                } else {
                    ctx.index as f64
                }
            }
            Self::FaceArea => ctx.face_area,
            Self::EdgeAngle => ctx.edge_angle_deg,
            Self::IsPlanar => {
                if ctx.is_planar {
                    1.0
                } else {
                    0.0
                }
            }
            Self::MaterialIndex => ctx.material_index as f64,
            Self::MaterialSelection { index } => {
                if ctx.material_index as f64 == index.eval(ctx).round() {
                    1.0
                } else {
                    0.0
                }
            }
            Self::IslandIndex => ctx.island_id as f64,
            Self::IsEndpoint => {
                // Spline-local endpoint test when curve contexts are present
                // (multi-spline correct); legacy element-index test otherwise.
                let endpoint = if ctx.curve_topology.is_some()
                    && ctx.point_in_spline >= 0
                    && ctx.spline_point_count > 0
                {
                    ctx.point_in_spline == 0
                        || ctx.point_in_spline + 1 >= ctx.spline_point_count as i64
                } else {
                    ctx.count > 0 && (ctx.index == 0 || ctx.index + 1 >= ctx.count)
                };
                if endpoint {
                    1.0
                } else {
                    0.0
                }
            }
            Self::UvX => ctx.uv[0],
            Self::UvY => ctx.uv[1],
            Self::NeighborCount => ctx.neighbor_count,
            Self::IsBoundary => {
                if ctx.is_boundary {
                    1.0
                } else {
                    0.0
                }
            }
            Self::CornerIndex => topology_current_corner(ctx) as f64,
            Self::CornersOfFace {
                face_index,
                sort_index,
                sort_weight,
            } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let face = topology_target_index(face_index, ctx, ctx.index as f64);
                let sort = topology_target_index(sort_index, ctx, 0.0);
                if face < 0 || (face as usize) >= topo.face_corner_start.len() - 1 {
                    return 0.0;
                }
                let fi = face as usize;
                let candidates: Vec<usize> =
                    (topo.face_corner_start[fi]..topo.face_corner_start[fi + 1]).collect();
                topo.pick_corner(&candidates, sort, sort_weight.as_deref(), ctx)
            }
            Self::CornersOfEdge {
                edge_index,
                sort_index,
                sort_weight,
            } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let edge = topology_target_index(edge_index, ctx, ctx.index as f64);
                let sort = topology_target_index(sort_index, ctx, 0.0);
                if edge < 0 || (edge as usize) >= topo.edge_corners.len() {
                    return 0.0;
                }
                let candidates = topo.edge_corners[edge as usize].clone();
                topo.pick_corner(&candidates, sort, sort_weight.as_deref(), ctx)
            }
            Self::CornersOfVertex {
                vertex_index,
                sort_index,
                sort_weight,
            } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let vertex = topology_target_index(vertex_index, ctx, ctx.index as f64);
                let sort = topology_target_index(sort_index, ctx, 0.0);
                if vertex < 0 || (vertex as usize) >= topo.vert_corners.len() {
                    return 0.0;
                }
                let candidates = topo.vert_corners[vertex as usize].clone();
                topo.pick_corner(&candidates, sort, sort_weight.as_deref(), ctx)
            }
            Self::EdgesOfVertex {
                vertex_index,
                sort_index,
                sort_weight,
            } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let vertex = topology_target_index(vertex_index, ctx, ctx.index as f64);
                let sort = topology_target_index(sort_index, ctx, 0.0);
                if vertex < 0 || (vertex as usize) >= topo.vert_edges.len() {
                    return 0.0;
                }
                let candidates = topo.vert_edges[vertex as usize].clone();
                topo.pick(&candidates, sort, sort_weight.as_deref(), ctx, TopologyPickKind::Edge)
                    .map(|e| e as f64)
                    .unwrap_or(0.0)
            }
            Self::CornersOfFaceTotal { face_index } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let face = topology_target_index(face_index, ctx, ctx.index as f64);
                if face < 0 || (face as usize) >= topo.face_corner_start.len() - 1 {
                    0.0
                } else {
                    let fi = face as usize;
                    (topo.face_corner_start[fi + 1] - topo.face_corner_start[fi]) as f64
                }
            }
            Self::CornersOfEdgeTotal { edge_index } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let edge = topology_target_index(edge_index, ctx, ctx.index as f64);
                if edge < 0 || (edge as usize) >= topo.edge_corners.len() {
                    0.0
                } else {
                    topo.edge_corners[edge as usize].len() as f64
                }
            }
            Self::CornersOfVertexTotal { vertex_index } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let vertex = topology_target_index(vertex_index, ctx, ctx.index as f64);
                if vertex < 0 || (vertex as usize) >= topo.vert_corners.len() {
                    0.0
                } else {
                    topo.vert_corners[vertex as usize].len() as f64
                }
            }
            Self::EdgesOfVertexTotal { vertex_index } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let vertex = topology_target_index(vertex_index, ctx, ctx.index as f64);
                if vertex < 0 || (vertex as usize) >= topo.vert_edges.len() {
                    0.0
                } else {
                    topo.vert_edges[vertex as usize].len() as f64
                }
            }
            Self::FaceNeighborCount { face_index } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let face = topology_target_index(face_index, ctx, ctx.index as f64);
                if face < 0 {
                    0.0
                } else {
                    topo.face_neighbor_count(face as usize) as f64
                }
            }
            Self::EdgeNeighborFaceCount { edge_index } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let edge = topology_target_index(edge_index, ctx, ctx.index as f64);
                if edge < 0 || (edge as usize) >= topo.edge_corners.len() {
                    0.0
                } else {
                    topo.edge_corners[edge as usize].len() as f64
                }
            }
            Self::EdgeVertexIndex1 { edge_index } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let edge = topology_target_index(edge_index, ctx, ctx.index as f64);
                if edge < 0 {
                    0.0
                } else {
                    topo.edges.get(edge as usize).map(|e| e.0 as f64).unwrap_or(0.0)
                }
            }
            Self::EdgeVertexIndex2 { edge_index } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let edge = topology_target_index(edge_index, ctx, ctx.index as f64);
                if edge < 0 {
                    0.0
                } else {
                    topo.edges.get(edge as usize).map(|e| e.1 as f64).unwrap_or(0.0)
                }
            }
            Self::FaceGroupId { boundary_edges } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let groups = topo.face_group_ids(boundary_edges.as_deref(), ctx);
                groups.get(ctx.index).copied().map(|g| g as f64).unwrap_or(0.0)
            }
            Self::FaceOfCorner { corner_index } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let corner =
                    topology_target_index(corner_index, ctx, topology_current_corner(ctx) as f64);
                if corner < 0 {
                    0.0
                } else {
                    topo.corner_face
                        .get(corner as usize)
                        .map(|&f| f as f64)
                        .unwrap_or(0.0)
                }
            }
            Self::IndexInFace { corner_index } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let corner =
                    topology_target_index(corner_index, ctx, topology_current_corner(ctx) as f64);
                if corner < 0 {
                    0.0
                } else {
                    topo.corner_in_face
                        .get(corner as usize)
                        .map(|&f| f as f64)
                        .unwrap_or(0.0)
                }
            }
            Self::VertexOfCorner { corner_index } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let corner =
                    topology_target_index(corner_index, ctx, topology_current_corner(ctx) as f64);
                if corner < 0 {
                    0.0
                } else {
                    topo.corner_vertex
                        .get(corner as usize)
                        .map(|&f| f as f64)
                        .unwrap_or(0.0)
                }
            }
            Self::NextEdgeOfCorner { corner_index } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let corner =
                    topology_target_index(corner_index, ctx, topology_current_corner(ctx) as f64);
                if corner < 0 {
                    0.0
                } else {
                    topo.corner_next_edge
                        .get(corner as usize)
                        .map(|&e| if e < 0 { 0.0 } else { e as f64 })
                        .unwrap_or(0.0)
                }
            }
            Self::PrevEdgeOfCorner { corner_index } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let corner =
                    topology_target_index(corner_index, ctx, topology_current_corner(ctx) as f64);
                if corner < 0 {
                    0.0
                } else {
                    topo.corner_prev_edge
                        .get(corner as usize)
                        .map(|&e| if e < 0 { 0.0 } else { e as f64 })
                        .unwrap_or(0.0)
                }
            }
            Self::OffsetCornerInFace {
                corner_index,
                offset,
            } => {
                let Some(topo) = &ctx.topology else {
                    return 0.0;
                };
                let corner =
                    topology_target_index(corner_index, ctx, topology_current_corner(ctx) as f64);
                let off = topology_target_index(offset, ctx, 0.0);
                if corner < 0 || (corner as usize) >= topo.corner_face.len() {
                    return 0.0;
                }
                let c = corner as usize;
                let fi = topo.corner_face[c];
                let (start, size) = (
                    topo.face_corner_start[fi],
                    topo.face_corner_start[fi + 1] - topo.face_corner_start[fi],
                );
                if size == 0 {
                    return 0.0;
                }
                let in_face = (topo.corner_in_face[c] as i64 + off).rem_euclid(size as i64);
                (start as i64 + in_face) as f64
            }
            Self::VecX { inner } => inner.eval_vec(ctx).x,
            Self::VecY { inner } => inner.eval_vec(ctx).y,
            Self::VecZ { inner } => inner.eval_vec(ctx).z,
            Self::VecComponent { inner, index } => {
                let v = inner.eval_vec(ctx);
                match index.eval(ctx).round() as i64 {
                    0 => v.x,
                    1 => v.y,
                    2 => v.z,
                    _ => 0.0,
                }
            }
            Self::VecLength { inner } => inner.eval_vec(ctx).len(),
            Self::VecDot { a, b } => a.eval_vec(ctx).dot(b.eval_vec(ctx)),
            Self::ColorRed { inner } => inner.eval_color(ctx)[0],
            Self::ColorGreen { inner } => inner.eval_color(ctx)[1],
            Self::ColorBlue { inner } => inner.eval_color(ctx)[2],
            Self::ColorAlpha { inner } => inner.eval_color(ctx)[3],
            Self::RotationEulerX { inner } => {
                quat_to_euler_xyz(inner.eval_rotation(ctx)).x
            }
            Self::RotationEulerY { inner } => {
                quat_to_euler_xyz(inner.eval_rotation(ctx)).y
            }
            Self::RotationEulerZ { inner } => {
                quat_to_euler_xyz(inner.eval_rotation(ctx)).z
            }
            Self::SplineIndex => ctx.spline_index as f64,
            Self::PointIndexInSpline => ctx.point_in_spline as f64,
            Self::SplineType => {
                if ctx.curve_topology.is_some() {
                    ctx.spline_type_code as f64
                } else {
                    0.0
                }
            }
            Self::CurveOfPoint { point_index } => {
                let Some(topo) = &ctx.curve_topology else {
                    return 0.0;
                };
                let point = curve_target_index(point_index, ctx, ctx.index as f64);
                if point < 0 {
                    0.0
                } else {
                    topo.point_spline
                        .get(point as usize)
                        .map(|&s| s as f64)
                        .unwrap_or(0.0)
                }
            }
            Self::IndexInCurve { point_index } => {
                let Some(topo) = &ctx.curve_topology else {
                    return 0.0;
                };
                let point = curve_target_index(point_index, ctx, ctx.index as f64);
                if point < 0 {
                    0.0
                } else {
                    topo.point_index_in_spline
                        .get(point as usize)
                        .map(|&s| s as f64)
                        .unwrap_or(0.0)
                }
            }
            Self::PointsOfCurve {
                curve_index,
                sort_index,
                sort_weight,
            } => {
                let Some(topo) = &ctx.curve_topology else {
                    return 0.0;
                };
                let fallback = if ctx.spline_index >= 0 {
                    ctx.spline_index as f64
                } else {
                    ctx.index as f64
                };
                let curve = curve_target_index(curve_index, ctx, fallback);
                let sort = curve_target_index(sort_index, ctx, 0.0);
                if curve < 0 {
                    0.0
                } else {
                    topo.pick_point(curve as usize, sort, sort_weight.as_deref(), ctx)
                }
            }
            Self::PointsOfCurveTotal { curve_index } => {
                let Some(topo) = &ctx.curve_topology else {
                    return 0.0;
                };
                let fallback = if ctx.spline_index >= 0 {
                    ctx.spline_index as f64
                } else {
                    ctx.index as f64
                };
                let curve = curve_target_index(curve_index, ctx, fallback);
                if curve < 0 || (curve as usize) >= topo.spline_count() {
                    0.0
                } else {
                    let c = curve as usize;
                    (topo.spline_start[c + 1] - topo.spline_start[c]) as f64
                }
            }
            Self::SplineLength => {
                let Some(topo) = &ctx.curve_topology else {
                    return 0.0;
                };
                if ctx.point_in_spline >= 0 {
                    topo.point_length_prefix
                        .get(ctx.index)
                        .copied()
                        .unwrap_or(0.0)
                } else if ctx.spline_index >= 0 {
                    topo.spline_length_start
                        .get(ctx.spline_index as usize)
                        .copied()
                        .unwrap_or(0.0)
                } else {
                    0.0
                }
            }
            Self::EndpointSelection {
                start_size,
                end_size,
            } => {
                let (Some(topo), pin, count) = (
                    &ctx.curve_topology,
                    ctx.point_in_spline,
                    ctx.spline_point_count,
                ) else {
                    return if start_size.eval(ctx) >= 1.0 || end_size.eval(ctx) >= 1.0 {
                        // No curve context: fall back to element endpoints when sizes cover them.
                        if ctx.count > 0 && (ctx.index == 0 || ctx.index + 1 >= ctx.count) {
                            1.0
                        } else {
                            0.0
                        }
                    } else {
                        0.0
                    };
                };
                if pin < 0 || count == 0 || ctx.spline_index < 0 {
                    return 0.0;
                }
                let curve_ctx = topo.curve_context(ctx.spline_index as usize, ctx);
                let start = start_size.eval(&curve_ctx).round().max(0.0) as i64;
                let end = end_size.eval(&curve_ctx).round().max(0.0) as i64;
                if pin < start || pin + 1 > count as i64 - end {
                    1.0
                } else {
                    0.0
                }
            }
            Self::HandleTypeSelection { handle_type, mode } => {
                let Some(topo) = &ctx.curve_topology else {
                    return 0.0;
                };
                if ctx.point_in_spline < 0 || ctx.spline_type_code != CurveSplineType::Bezier.code() {
                    return 0.0;
                }
                let Some(target) = curve_handle_type_code(handle_type) else {
                    return 0.0;
                };
                let g = ctx.index;
                let left = topo.handle_type_left.get(g).copied().unwrap_or(0) == target;
                let right = topo.handle_type_right.get(g).copied().unwrap_or(0) == target;
                let selected = match mode.trim().to_ascii_lowercase().as_str() {
                    "left" => left,
                    "right" => right,
                    _ => left || right,
                };
                if selected {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }
}
