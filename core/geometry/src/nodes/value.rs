//! Graph value types (`geometry::nodes::value`, parity G38 split):
//! point samples, instances, Grease Pencil stroke values, and `GeoValue`.

use super::curve::CurveSplineType;
use crate::core::attributes::GeometryAttributes;
use crate::core::math::Vec3;
use crate::core::PolyMesh;

#[derive(Debug, Clone, PartialEq)]
pub struct PointSample {
    pub pos: Vec3,
    pub normal: Vec3,
    pub yaw_rad: f64,
}

/// One Grease Pencil stroke in graph space (Blender GP component equivalent,
/// parity G34). Per-point vecs are kept parallel to `points` by constructors
/// and node evaluation (shorter vecs pad with defaults at read time).
#[derive(Debug, Clone, PartialEq)]
pub struct GeoGpStroke {
    pub points: Vec<Vec3>,
    pub pressures: Vec<f32>,
    pub colors: Vec<[f32; 4]>,
    pub softness: Vec<f32>,
    pub opacity: f32,
    pub fill_color: [f32; 4],
    pub fill_opacity: f32,
    pub cyclic: bool,
    pub material_index: usize,
    /// Fill group identity (kernel D6); `-1` = no group.
    pub fill_id: i32,
    /// Per-stroke draw time factor (kernel D6; per-point draw times
    /// live in `draw_times` parallel to `points`).
    pub draw_time: f32,
    pub draw_times: Vec<f32>,
    /// Stroke visibility (kernel D6).
    pub visible: bool,
    /// Owning layer name (kernel D6; empty = unlayered).
    pub layer: String,
}

impl GeoGpStroke {
    pub fn new(points: Vec<Vec3>) -> Self {
        let n = points.len();
        Self {
            points,
            pressures: vec![1.0; n],
            colors: vec![[1.0; 4]; n],
            softness: vec![0.0; n],
            opacity: 1.0,
            fill_color: [1.0; 4],
            fill_opacity: 1.0,
            cyclic: false,
            material_index: 0,
            fill_id: -1,
            draw_time: 0.0,
            draw_times: vec![0.0; n],
            visible: true,
            layer: String::new(),
        }
    }

    /// Pads/truncates per-point vecs to `points.len()` with defaults.
    pub fn normalize_lengths(&mut self) {
        let n = self.points.len();
        self.pressures.resize(n, 1.0);
        self.pressures.truncate(n);
        self.colors.resize(n, [1.0; 4]);
        self.colors.truncate(n);
        self.softness.resize(n, 0.0);
        self.softness.truncate(n);
        self.draw_times.resize(n, 0.0);
        self.draw_times.truncate(n);
    }
}

/// Grease Pencil component value: strokes plus datablock-level depth order
/// (Blender `GREASE_PENCIL_STROKE_ORDER_3D` flag; false = 2D layers order).
#[derive(Debug, Clone, PartialEq)]
pub struct GeoGreasePencil {
    pub strokes: Vec<GeoGpStroke>,
    pub depth_order_3d: bool,
}

#[derive(Debug, Clone)]
pub struct GeoInstance {
    pub mesh: PolyMesh,
    pub pos: Vec3,
    pub normal: Vec3,
    pub yaw_rad: f64,
    pub rot_deg: [f64; 3],
    pub scale: Vec3,
}

/// Image datablock properties carried by [`GeoValue::Image`]
/// (Blender Image Info inputs; pixels are intentionally not carried).
#[derive(Debug, Clone, PartialEq)]
pub struct ImageInfoData {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub has_alpha: bool,
    pub is_float: bool,
    pub is_hdr: bool,
    pub is_tiled: bool,
}

#[derive(Debug, Clone)]
pub enum GeoValue {
    Mesh(PolyMesh),
    /// Mesh plus named attributes (Store Named Attribute output; transforms that
    /// reshape topology drop back to plain `Mesh` at their boundary).
    Attributed {
        mesh: PolyMesh,
        attributes: GeometryAttributes,
    },
    Points(Vec<PointSample>),
    Curve(Vec<Vec3>),
    /// Curve with per-point handles, spline type, and named attributes
    /// (Blender curve component extended with handle/radius graph values,
    /// parity G33). Plain `Curve` remains the attribute-free polyline form;
    /// curve-consuming nodes accept both (attributes drop at their boundary,
    /// mirroring `Attributed` mesh handling).
    AttributedCurve {
        points: Vec<Vec3>,
        handles_left: Vec<Vec3>,
        handles_right: Vec<Vec3>,
        spline_type: CurveSplineType,
        attributes: GeometryAttributes,
    },
    Instances(Vec<GeoInstance>),
    /// Grease Pencil strokes (Blender GP component; scene-core owns the
    /// keyframed datablock, graph GP values are unkeyframed stroke sets).
    GreasePencil(GeoGreasePencil),
    Volume(crate::core::model::geometry_set::VolumeGrid),
    /// OpenVDB-style 8x8x8 sparse brick volume grid (§1C).
    SparseVolume(crate::core::model::geometry_set::SparseVolumeGrid),
    /// Scalar field reduction result (Field Average/Min/Max nodes).
    Float(f64),
    /// Text value (K-SIM19 string suite).
    Str(String),
    /// 4x4 matrix, row-major (K-SIM19 matrix nodes).
    Matrix([f64; 16]),
    /// Heterogeneous key-value geometry bundle (Blender Bundle / Bundle Ops, §1C).
    Bundle(std::collections::BTreeMap<String, GeoValue>),
    /// Ordered heterogeneous value list (Blender List / Combine List, §1C).
    List(Vec<GeoValue>),
    /// Image datablock reference (metadata only; pixel data lives in the
    /// material/compositor image types, not in graph values).
    Image(ImageInfoData),
    /// Captured subgraph closure evaluated lazily via `EvaluateClosure` (§1C).
    Closure {
        input_param: String,
        body_nodes: std::collections::BTreeMap<String, super::graph::GeoNodeKind>,
        output_node: String,
    },
}

/// Builds an [`GeoValue::AttributedCurve`] with handles on the points and no attributes.
pub fn attributed_curve_value(points: Vec<Vec3>, spline_type: CurveSplineType) -> GeoValue {
    GeoValue::AttributedCurve {
        handles_left: points.clone(),
        handles_right: points.clone(),
        points,
        spline_type,
        attributes: GeometryAttributes::new(),
    }
}
