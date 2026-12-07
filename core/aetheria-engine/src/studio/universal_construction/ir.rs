//! Universal Construction Intermediate Representation (`ConstructionIr`).
//!
//! Domain-agnostic, structured representation produced by AI / object-understanding layers.
//! Never contains raw vertex buffers or hardcoded per-object templates — describes object
//! hierarchy, dimensions, profiles, curves, surfaces, volumes, modifiers, spatial relationships,
//! semantic constraints, materials, and optional reference-image hints compiled into Forma-Pipe.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Top-level universal construction specification for any 3D object or assembly.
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
    pub reference_hints: Option<ImageReferenceHints>,
    #[serde(default)]
    pub materials: BTreeMap<String, MaterialSpec>,
    pub components: Vec<ComponentNode>,
    #[serde(default)]
    pub constraints: Vec<SemanticConstraint>,
}

fn default_unit() -> String {
    "m".to_string()
}

/// Optional structured hints extracted from a reference image for Image-to-3D decomposition.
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

/// Physically-based / cel-compatible material parameters mapped to Forma `mat(...)`.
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

/// A single component or subcomponent in the object's compositional DAG.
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
    /// Elliptical / circular cross-section `(z, rx, ry)` with optional XY offset.
    Ellipse {
        z: f64,
        rx: f64,
        ry: f64,
        #[serde(default)]
        cx: f64,
        #[serde(default)]
        cy: f64,
    },
    /// Arbitrary 2D polygon cross-section placed at height `z`.
    Polygon { z: f64, points: Vec<[f64; 2]> },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BooleanOpKind {
    Union,
    Subtract,
    Intersect,
}

/// Domain-agnostic geometric intent mapped by `ConstructionGrammar` to Forma kernel operations.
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

/// Composable topological, shaping, and symmetry modifiers compiled onto a Forma pipeline.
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

/// Declarative spatial relationship between a component and the scene or another component.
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

/// Semantic geometric constraints verified post-build against actual Forma `PolyMesh` geometry.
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
