
use geometry::measure::AnchorRule;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RoleBinding {
    Single(String),
    Group(Vec<String>),
}

impl RoleBinding {
    pub fn as_parts(&self) -> Vec<String> {
        match self {
            Self::Single(s) => vec![s.clone()],
            Self::Group(v) => v.clone(),
        }
    }

    pub fn first_part(&self) -> Option<&str> {
        match self {
            Self::Single(s) => Some(s.as_str()),
            Self::Group(v) => v.first().map(|s| s.as_str()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnchorDef {
    pub part: String,
    pub rule: AnchorRule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToleranceLevel {
    #[serde(alias = "strict")]
    Ketat,
    #[default]
    Normal,
    #[serde(alias = "loose")]
    Longgar,
}

impl ToleranceLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ketat => "ketat",
            Self::Normal => "normal",
            Self::Longgar => "longgar",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackRef {
    pub name: String,
    #[serde(default)]
    pub role_map: BTreeMap<String, RoleBinding>,
    #[serde(default)]
    pub scale_role: Option<String>,
    #[serde(default)]
    pub tolerance_level: Option<ToleranceLevel>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConstructionIr {
    pub object_id: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_unit")]
    pub unit: String,
    #[serde(default)]
    pub overall_bounds: Option<[f64; 3]>,
    #[serde(default)]
    pub overall_bounds_tolerance: Option<[f64; 2]>,
    #[serde(default)]
    pub reference_hints: Option<ImageReferenceHints>,
    #[serde(default)]
    pub materials: BTreeMap<String, MaterialSpec>,
    #[serde(default)]
    pub roles: BTreeMap<String, RoleBinding>,
    #[serde(default)]
    pub anchors: BTreeMap<String, AnchorDef>,
    #[serde(default)]
    pub packs: Vec<PackRef>,
    pub components: Vec<ComponentNode>,
    #[serde(default)]
    pub constraints: Vec<SemanticConstraint>,
}

impl Default for ConstructionIr {
    fn default() -> Self {
        Self {
            object_id: String::new(),
            description: String::new(),
            unit: default_unit(),
            overall_bounds: None,
            overall_bounds_tolerance: None,
            reference_hints: None,
            materials: BTreeMap::new(),
            roles: BTreeMap::new(),
            anchors: BTreeMap::new(),
            packs: Vec::new(),
            components: Vec::new(),
            constraints: Vec::new(),
        }
    }
}

fn default_unit() -> String {
    "m".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageReferenceHints {
    #[serde(default)]
    pub silhouette_aspect_ratio: Option<f64>,
    #[serde(default)]
    pub bilateral_symmetry: bool,
    #[serde(default)]
    pub dominant_palette: Vec<[f64; 3]>,
    #[serde(default)]
    pub estimated_component_count: Option<usize>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialSpec {
    pub color: [f64; 3],
    #[serde(default = "default_metallic")]
    pub metallic: f64,
    #[serde(default = "default_roughness")]
    pub roughness: f64,
    #[serde(default = "default_alpha")]
    pub alpha: f64,
    #[serde(default)]
    pub double_sided: bool,
}

fn default_metallic() -> f64 {
    0.05
}
fn default_roughness() -> f64 {
    0.55
}
fn default_alpha() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentNode {
    pub id: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub parent: Option<String>,
    pub geometry: GeometryIntent,
    #[serde(default)]
    pub modifiers: Vec<ModifierOp>,
    #[serde(default)]
    pub placement: SpatialRelation,
    #[serde(default)]
    pub material: Option<String>,
    #[serde(default)]
    pub rig_group: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PrimitiveKind {
    Box,
    Cylinder,
    Cone {
        top_ratio: f64,
    },
    Sphere,
    Torus {
        minor_ratio: f64,
    },
    Pipe {
        inner_ratio: f64,
    },
    Gear {
        teeth: usize,
        module: f64,
        bore_ratio: f64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoftSectionSpec {
    Ellipse {
        z: f64,
        rx: f64,
        ry: f64,
        #[serde(default)]
        cx: f64,
        #[serde(default)]
        cy: f64,
    },
    Polygon { z: f64, points: Vec<[f64; 2]> },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BooleanOpKind {
    Union,
    Subtract,
    Intersect,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum GeometryIntent {
    Primitive {
        primitive: PrimitiveKind,
        dims: [f64; 3],
        #[serde(default)]
        segments: Option<usize>,
    },
    Revolve {
        profile_2d: Vec<[f64; 2]>,
        #[serde(default)]
        segments: Option<usize>,
    },
    Loft {
        sections: Vec<LoftSectionSpec>,
        #[serde(default)]
        segments: Option<usize>,
        #[serde(default)]
        thickness: Option<f64>,
        #[serde(default)]
        smooth: Option<bool>,
    },
    Sweep {
        #[serde(default)]
        profile_2d: Vec<[f64; 2]>,
        #[serde(default)]
        profiles: Option<Vec<Vec<[f64; 2]>>>,
        path_3d: Vec<[f64; 3]>,
        #[serde(default)]
        scale_end: Option<f64>,
        #[serde(default)]
        scales: Option<Vec<[f64; 2]>>,
        #[serde(default)]
        twist_deg: Option<f64>,
        #[serde(default)]
        closed: Option<bool>,
    },
    SurfaceSheet {
        grid_rows: Vec<Vec<[f64; 3]>>,
        #[serde(default = "default_sheet_thickness")]
        thickness: f64,
        #[serde(default)]
        wrap_u: Option<bool>,
        #[serde(default)]
        smooth: Option<bool>,
    },
    BooleanCombine {
        op: BooleanOpKind,
        base: Box<GeometryIntent>,
        tool: Box<GeometryIntent>,
        #[serde(default)]
        tool_offset: [f64; 3],
    },
    SdfBlend {
        op: BooleanOpKind,
        base: Box<GeometryIntent>,
        tool: Box<GeometryIntent>,
        #[serde(default)]
        tool_offset: [f64; 3],
        blend_radius: f64,
        #[serde(default)]
        voxel_size: Option<f64>,
    },
    SdfHalfspace {
        planes: Vec<([f64; 3], f64)>,
        blend_k: f64,
        bounds_min: [f64; 3],
        bounds_max: [f64; 3],
        voxel_size: f64,
        #[serde(default)]
        smooth_iters: Option<usize>,
    },
    UnionAll {
        items: Vec<GeometryIntent>,
    },
    DynamicRibbon {
        nodes: Vec<[f64; 3]>,
        widths: Vec<f64>,
        thickness: f64,
        #[serde(default)]
        ref_normal: Option<[f64; 3]>,
    },
    ConformalPatch {
        radius: f64,
        yaw_half_deg: f64,
        pitch_half_deg: f64,
        #[serde(default)]
        segs_u: Option<usize>,
        #[serde(default)]
        segs_v: Option<usize>,
        #[serde(default)]
        radial_scale: Option<f64>,
        #[serde(default)]
        thickness: Option<f64>,
    },
    TaperedCapsule {
        r_bottom: f64,
        r_top: f64,
        length: f64,
        #[serde(default)]
        segments: Option<usize>,
        #[serde(default)]
        hemi_rings: Option<usize>,
    },
    OpenSheet {
        grid_rows: Vec<Vec<[f64; 3]>>,
        #[serde(default)]
        wrap_u: Option<bool>,
        #[serde(default)]
        thickness: Option<f64>,
    },
    #[serde(alias = "animeStroke")]
    StrokeFx {
        points: Vec<geometry::stroke_fx::StrokePoint>,
        #[serde(default)]
        radial_sides: Option<usize>,
        #[serde(default)]
        color: Option<[f32; 4]>,
        #[serde(default)]
        emissive: Option<[f32; 3]>,
    },
    SlashArc {
        origin: [f64; 3],
        radius: f64,
        start_deg: f64,
        end_deg: f64,
        max_width: f64,
        #[serde(default)]
        segments: Option<usize>,
        #[serde(default)]
        color: Option<[f32; 4]>,
    },
    ParametricSpec {
        builder: String,
        spec: serde_json::Value,
        #[serde(default)]
        include_attachments: Option<bool>,
    },
    TwoViewContourLoft {
        slices: Vec<geometry::core::contour_fit::ContourSlice2View>,
        z_min: f64,
        z_max: f64,
        #[serde(default)]
        segments: Option<usize>,
    },
}

fn default_sheet_thickness() -> f64 {
    0.015
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeformKind {
    Taper,
    Twist,
    Bend,
    Bulge,
    Stretch,
    Wave,
    Ripple,
    Shear,
}

impl DeformKind {
    pub fn as_forma_str(self) -> &'static str {
        match self {
            DeformKind::Taper => "taper",
            DeformKind::Twist => "twist",
            DeformKind::Bend => "bend",
            DeformKind::Bulge => "bulge",
            DeformKind::Stretch => "stretch",
            DeformKind::Wave => "wave",
            DeformKind::Ripple => "ripple",
            DeformKind::Shear => "shear",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SculptBrushKind {
    Inflate,
    Grab,
    Pinch,
    Flatten,
    Crease,
    Smooth,
}

impl SculptBrushKind {
    pub fn as_forma_str(self) -> &'static str {
        match self {
            SculptBrushKind::Inflate => "inflate",
            SculptBrushKind::Grab => "grab",
            SculptBrushKind::Pinch => "pinch",
            SculptBrushKind::Flatten => "flatten",
            SculptBrushKind::Crease => "crease",
            SculptBrushKind::Smooth => "smooth",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "camelCase")]
pub enum ConditioningStage {
    Repair {
        #[serde(default = "default_weld_eps")]
        weld_eps: f64,
        #[serde(default = "default_max_hole_edges")]
        max_hole_edges: usize,
    },
    Fair {
        #[serde(default = "default_fair_lambda")]
        lambda: f64,
        #[serde(default = "default_crease_angle")]
        crease_angle_deg: f64,
        #[serde(default = "default_true")]
        preserve_boundary: bool,
    },
    SmoothSubsurf {
        #[serde(default = "default_subsurf_levels")]
        levels: usize,
        #[serde(default = "default_fair_lambda")]
        fair_lambda: f64,
        #[serde(default = "default_crease_angle")]
        crease_angle_deg: f64,
    },
    IsotropicRemesh {
        target_tris: usize,
        #[serde(default = "default_remesh_iters")]
        iters: usize,
    },
    VoxelRemesh {
        resolution: usize,
        #[serde(default)]
        smooth_iters: usize,
        #[serde(default = "default_true")]
        project: bool,
    },
    Quadrify {
        #[serde(default = "default_quad_angle")]
        max_angle_deg: f64,
    },
    SimplifyPlanar {
        #[serde(default = "default_simplify_angle")]
        max_angle_deg: f64,
        #[serde(default = "default_simplify_dev")]
        max_dev_ratio: f64,
    },
}

impl ConditioningStage {
    pub fn to_hullyeah_op(self) -> crate::bridges::hullyeah_bridge::ConditioningOp {
        use crate::bridges::hullyeah_bridge::ConditioningOp;
        match self {
            ConditioningStage::Repair {
                weld_eps,
                max_hole_edges,
            } => ConditioningOp::Repair {
                weld_eps,
                max_hole_edges,
            },
            ConditioningStage::Fair {
                lambda,
                crease_angle_deg,
                preserve_boundary,
            } => ConditioningOp::Fair {
                lambda,
                crease_angle_deg,
                preserve_boundary,
            },
            ConditioningStage::SmoothSubsurf {
                levels,
                fair_lambda,
                crease_angle_deg,
            } => ConditioningOp::SmoothSubsurf {
                levels,
                fair_lambda,
                crease_angle_deg,
            },
            ConditioningStage::IsotropicRemesh { target_tris, iters } => {
                ConditioningOp::IsotropicRemesh { target_tris, iters }
            }
            ConditioningStage::VoxelRemesh {
                resolution,
                smooth_iters,
                project,
            } => ConditioningOp::VoxelRemesh {
                resolution,
                smooth_iters,
                project,
            },
            ConditioningStage::Quadrify { max_angle_deg } => {
                ConditioningOp::Quadrify { max_angle_deg }
            }
            ConditioningStage::SimplifyPlanar {
                max_angle_deg,
                max_dev_ratio,
            } => ConditioningOp::SimplifyPlanar {
                max_angle_deg,
                max_dev_ratio,
            },
        }
    }
}

fn default_weld_eps() -> f64 {
    1e-4
}
fn default_max_hole_edges() -> usize {
    16
}
fn default_fair_lambda() -> f64 {
    0.0007
}
fn default_crease_angle() -> f64 {
    44.0
}
fn default_subsurf_levels() -> usize {
    1
}
fn default_remesh_iters() -> usize {
    3
}
fn default_quad_angle() -> f64 {
    35.0
}
fn default_simplify_angle() -> f64 {
    1.5
}
fn default_simplify_dev() -> f64 {
    0.002
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum ModifierOp {
    Bevel {
        #[serde(default = "default_bevel_edges")]
        edges: String,
        width: f64,
        #[serde(default)]
        segments: Option<usize>,
    },
    Shell {
        thickness: f64,
        #[serde(default)]
        open_top: Option<bool>,
    },
    Solidify {
        thickness: f64,
    },
    Subsurf {
        levels: usize,
    },
    Smooth {
        iterations: usize,
        #[serde(default)]
        lambda: Option<f64>,
    },
    Deform {
        kind: DeformKind,
        amount: f64,
        #[serde(default = "default_axis_z")]
        axis: String,
    },
    Sculpt {
        mode: SculptBrushKind,
        center: [f64; 3],
        radius: f64,
        strength: f64,
        #[serde(default)]
        direction: [f64; 3],
        #[serde(default)]
        subdivs: Option<usize>,
    },
    NoiseDisplace {
        scale: f64,
        amp: f64,
        #[serde(default)]
        octaves: Option<usize>,
        #[serde(default)]
        seed: Option<u64>,
        #[serde(default)]
        subdivs: Option<usize>,
    },
    WorleyDisplace {
        scale: f64,
        amp: f64,
        #[serde(default)]
        ridge: bool,
        #[serde(default)]
        seed: Option<u64>,
        #[serde(default)]
        subdivs: Option<usize>,
    },
    VertexColor {
        #[serde(default)]
        color: Option<[f64; 3]>,
        #[serde(default)]
        low: Option<[f64; 3]>,
        #[serde(default)]
        high: Option<[f64; 3]>,
        #[serde(default)]
        axis: Option<String>,
        #[serde(default)]
        ao: Option<f64>,
        #[serde(default)]
        sun: Option<[f64; 3]>,
        #[serde(default)]
        faces: Option<String>,
    },
    Pivot {
        #[serde(default)]
        mode: Option<String>,
        #[serde(default)]
        at: Option<[f64; 3]>,
    },
    SmoothNormals {
        angle_deg: f64,
        #[serde(default)]
        weighted: bool,
    },
    FlatNormals,
    Condition {
        #[serde(flatten)]
        stage: ConditioningStage,
    },
    Mirror {
        #[serde(default = "default_axis_x")]
        axis: String,
        #[serde(default = "default_true")]
        merge: bool,
    },
    LinearArray {
        count: usize,
        step: [f64; 3],
    },
    RadialArray {
        count: usize,
        #[serde(default = "default_axis_z")]
        axis: String,
    },
    Remesh {
        voxel_size: f64,
    },
    Scale {
        factors: [f64; 3],
    },
    Rotate {
        euler_deg: [f64; 3],
    },
    Stack {
        modifiers: Vec<geometry::modifiers::ModifierEntry>,
    },
    ContourFit {
        slices: Vec<geometry::core::contour_fit::ContourSlice2View>,
        #[serde(default)]
        strength: Option<f64>,
        #[serde(default)]
        smooth_iters: Option<usize>,
        #[serde(default)]
        preserve_sharp_deg: Option<f64>,
    },
    SharpFair {
        iterations: usize,
        #[serde(default)]
        crease_deg: Option<f64>,
    },
}

fn default_bevel_edges() -> String {
    "all".to_string()
}
fn default_axis_z() -> String {
    "z".to_string()
}
fn default_axis_x() -> String {
    "x".to_string()
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum SpatialRelation {
    Absolute {
        #[serde(default)]
        position: [f64; 3],
    },
    RelativeTo {
        target: String,
        #[serde(default)]
        offset: [f64; 3],
    },
    OnTopOf {
        target: String,
        #[serde(default)]
        gap: f64,
        #[serde(default)]
        xy_offset: [f64; 2],
    },
    FlushWith {
        target: String,
        axis: String,
        side: String,
        #[serde(default)]
        gap: f64,
        #[serde(default)]
        offset: [f64; 3],
    },
    SymmetricPair {
        mirror_of: String,
        #[serde(default = "default_axis_x")]
        axis: String,
    },
}

impl Default for SpatialRelation {
    fn default() -> Self {
        Self::Absolute {
            position: [0.0, 0.0, 0.0],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SemanticConstraint {
    Contact {
        a: String,
        b: String,
        #[serde(default = "default_contact_gap")]
        max_gap: f64,
    },
    Grounded {
        part: String,
        #[serde(default = "default_ground_tol")]
        max_z_offset: f64,
    },
    Symmetry {
        left: String,
        right: String,
        #[serde(default = "default_axis_x")]
        axis: String,
        #[serde(default = "default_sym_tol")]
        tolerance: f64,
    },
    ProportionRatio {
        a: String,
        b: String,
        axis: String,
        min_ratio: f64,
        max_ratio: f64,
    },
    Distance {
        #[serde(default)]
        id: Option<String>,
        a: String,
        b: String,
        #[serde(default)]
        axis: Option<String>,
        min: f64,
        max: f64,
    },
    RatioOfDistances {
        #[serde(default)]
        id: Option<String>,
        num: [String; 2],
        den: [String; 2],
        #[serde(default)]
        axis: Option<String>,
        min: f64,
        max: f64,
    },
    Count {
        #[serde(default)]
        id: Option<String>,
        role: String,
        min: usize,
        max: usize,
    },
    Regularity {
        #[serde(default)]
        id: Option<String>,
        group: String,
        axis: String,
        #[serde(rename = "maxCv", alias = "max_cv")]
        max_cv: f64,
    },
    Attachment {
        #[serde(default)]
        id: Option<String>,
        #[serde(rename = "childAnchor", alias = "child_anchor")]
        child_anchor: String,
        #[serde(rename = "parentPart", alias = "parent_part")]
        parent_part: String,
        #[serde(rename = "maxGap", alias = "max_gap", default = "default_contact_gap")]
        max_gap: f64,
    },
}

fn default_contact_gap() -> f64 {
    0.015
}
fn default_ground_tol() -> f64 {
    0.02
}
fn default_sym_tol() -> f64 {
    0.02
}
