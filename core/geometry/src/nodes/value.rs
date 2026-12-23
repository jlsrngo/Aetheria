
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
    pub fill_id: i32,
    pub draw_time: f32,
    pub draw_times: Vec<f32>,
    pub visible: bool,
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
    Attributed {
        mesh: PolyMesh,
        attributes: GeometryAttributes,
    },
    Points(Vec<PointSample>),
    Curve(Vec<Vec3>),
    AttributedCurve {
        points: Vec<Vec3>,
        handles_left: Vec<Vec3>,
        handles_right: Vec<Vec3>,
        spline_type: CurveSplineType,
        attributes: GeometryAttributes,
    },
    Instances(Vec<GeoInstance>),
    GreasePencil(GeoGreasePencil),
    Volume(crate::core::model::geometry_set::VolumeGrid),
    SparseVolume(crate::core::model::geometry_set::SparseVolumeGrid),
    Float(f64),
    Str(String),
    Matrix([f64; 16]),
    Bundle(std::collections::BTreeMap<String, GeoValue>),
    List(Vec<GeoValue>),
    Image(ImageInfoData),
    Closure {
        input_param: String,
        body_nodes: std::collections::BTreeMap<String, super::graph::GeoNodeKind>,
        output_node: String,
    },
}

pub fn attributed_curve_value(points: Vec<Vec3>, spline_type: CurveSplineType) -> GeoValue {
    GeoValue::AttributedCurve {
        handles_left: points.clone(),
        handles_right: points.clone(),
        points,
        spline_type,
        attributes: GeometryAttributes::new(),
    }
}
