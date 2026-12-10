//! Procedural Geometry Nodes DAG & Field Evaluator (`geometry::nodes`).
//!
//! Mirrors Blender's `source/blender/nodes/geometry` & `functions` field model on top of
//! [`crate::core::PolyMesh`]:
//! - Typed node sockets (`Mesh`, `Points`, `Curve`, `Instances`)
//! - Declarative per-point/vertex `FieldExpr` evaluator (`Position`, `Index`, `HashNoise`, `SinWave`, math ops)
//! - Deterministic evaluation with cycle rejection (`[CHECK]`) and instance realization (`RealizeInstances` / `JoinGeometry`).

use crate::core::attributes::{AttributeDomain, AttributeStorage, GeometryAttributes, NamedAttribute};
use crate::core::boolean::{boolean_op, BoolOp};
use crate::core::deform::solidify_mesh;
use crate::core::math::Vec3;
use crate::core::ops::subsurf_catmull_clark_creased;
use crate::core::primitives::{make_box, make_sheet, make_sphere};
use crate::core::sweep::make_tapered_curve_sweep;
use crate::core::{Material, PolyMesh};
use serde::{Deserialize, Serialize};
use smallvec::smallvec;
use std::collections::{BTreeMap, BTreeSet};

/// Context passed into [`FieldExpr::eval`] for every sample point / vertex.
#[derive(Debug, Clone, Copy)]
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
        }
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
    /// Connected-component (island) index of the current element.
    IslandIndex,
}

fn default_one_f64() -> f64 {
    1.0
}

fn splitmix64_geo(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

fn hash_unit_f64(seed: u64, idx: usize, salt: u64) -> f64 {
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
            Self::IslandIndex => ctx.island_id as f64,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PointSample {
    pub pos: Vec3,
    pub normal: Vec3,
    pub yaw_rad: f64,
}

#[derive(Debug, Clone)]
pub struct GeoInstance {
    pub mesh: PolyMesh,
    pub pos: Vec3,
    pub normal: Vec3,
    pub yaw_rad: f64,
    pub scale: Vec3,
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
    Instances(Vec<GeoInstance>),
}

/// Procedural Geometry Nodes operator node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GeoNodeKind {
    Grid {
        size_x: f64,
        size_y: f64,
        verts_x: usize,
        verts_y: usize,
        #[serde(default = "default_grid_thick")]
        thickness: f64,
    },
    Cube {
        sx: f64,
        sy: f64,
        sz: f64,
    },
    UvSphere {
        radius: f64,
        u_segs: usize,
        v_segs: usize,
    },
    LineCurve {
        points: Vec<[f64; 3]>,
    },
    ExternalMesh {
        input_key: String,
    },
    Transform {
        input: String,
        #[serde(default)]
        translate: [f64; 3],
        #[serde(default)]
        rotate_deg: [f64; 3],
        #[serde(default = "default_unit_scale")]
        scale: [f64; 3],
    },
    Subdivide {
        input: String,
        levels: u8,
        #[serde(default)]
        crease_sharp: bool,
    },
    Solidify {
        input: String,
        thickness: f64,
        #[serde(default)]
        open_top: bool,
    },
    CurveToMesh {
        curve: String,
        radius: f64,
        #[serde(default = "default_one_f64")]
        tip_scale: f64,
        #[serde(default = "default_radial_segs")]
        radial_segs: usize,
    },
    Boolean {
        a: String,
        b: String,
        op: String,
    },
    DistributePointsOnFaces {
        mesh: String,
        count: usize,
        #[serde(default)]
        seed: u64,
        #[serde(default)]
        density_field: Option<FieldExpr>,
    },
    InstanceOnPoints {
        points: String,
        instance: String,
        #[serde(default = "default_one_f64")]
        base_scale: f64,
        #[serde(default)]
        scale_field: Option<FieldExpr>,
        #[serde(default = "default_true_bool")]
        align_to_normal: bool,
        #[serde(default)]
        seed: u64,
    },
    RealizeInstances {
        instances: String,
    },
    JoinGeometry {
        inputs: Vec<String>,
    },
    SetMaterialColor {
        input: String,
        rgba: [f32; 4],
        #[serde(default)]
        metallic: f32,
        #[serde(default = "default_rough")]
        roughness: f32,
    },
    /// Displaces vertices along their normals by a scalar field (Blender Set Position).
    SetPosition {
        input: String,
        offset_field: Box<FieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Deletes faces whose centroid selection field is > 0.5 (`invert` flips the test).
    DeleteGeometry {
        input: String,
        selection_field: Box<FieldExpr>,
        #[serde(default)]
        invert: bool,
    },
    /// Stores a field as a named mesh attribute (Blender Store Named Attribute).
    StoreNamedAttribute {
        input: String,
        name: String,
        /// `"point"`, `"face"`, or `"edge"`.
        domain: String,
        value_field: Box<FieldExpr>,
    },
    /// Resamples a curve polyline to `count` evenly spaced points.
    ResampleCurve { curve: String, count: usize },
    /// Converts a curve into point samples at its points.
    CurveToPoints { curve: String },
    /// Converts mesh vertices into point samples.
    MeshToPoints { mesh: String },
    /// Picks between two graph inputs by a constant switch.
    Switch {
        switch: bool,
        false_input: String,
        true_input: String,
    },
    /// Circular arc through start/end points around a center (Blender Curve Primitive Arc).
    CurvePrimitiveArc {
        center: [f64; 3],
        start: [f64; 3],
        end: [f64; 3],
        resolution: usize,
    },
    /// Closed circle curve (Blender Curve Primitive Circle).
    CurvePrimitiveCircle { radius: f64, resolution: usize },
    /// Star polygon curve alternating inner/outer radius (Blender Curve Primitive Star).
    CurvePrimitiveStar {
        inner_radius: f64,
        outer_radius: f64,
        points: usize,
        resolution: usize,
    },
    /// Spiral curve from start to end radius over whole rotations (Blender Curve Primitive Spiral).
    CurvePrimitiveSpiral {
        start_radius: f64,
        end_radius: f64,
        rotations: f64,
        steps: usize,
    },
    /// Cubic Bézier segment curve (Blender Curve Primitive Bezier Segment).
    CurvePrimitiveBezierSegment {
        start: [f64; 3],
        start_handle: [f64; 3],
        end_handle: [f64; 3],
        end: [f64; 3],
        resolution: usize,
    },
    /// Filled mesh from a closed curve outline (Blender Fill Curve).
    FillCurve { curve: String },
    /// Rounds polyline corners (Blender Fillet Curve).
    FilletCurve { curve: String, radius: f64 },
    /// Keeps the arc-length fraction `[start_u, end_u]` of a curve (Blender Trim Curve).
    TrimCurve {
        curve: String,
        start_u: f64,
        end_u: f64,
    },
    /// Reverses curve point order (Blender Reverse Curve).
    ReverseCurve { curve: String },
    /// Subdivides each curve segment into `cuts` pieces (Blender Subdivide Curve).
    SubdivideCurve { curve: String, cuts: usize },
    /// Assigns a material index to all faces (Blender Set Material Index).
    SetMaterial {
        input: String,
        material_index: usize,
    },
    /// Stores a field as the point-domain `id` attribute (Blender Set ID).
    SetId {
        input: String,
        id_field: Box<FieldExpr>,
    },
    /// Sets smooth/flat shading via the mesh smooth-angle (Blender Set Shade Smooth).
    SetShadeSmooth { input: String, smooth: bool },
    /// Converts point samples into a verts-only mesh (Blender Points to Vertices).
    PointsToVertices { points: String },
    /// Extrudes boundary edges along an offset vector (Blender Extrude Mesh, simplified).
    ExtrudeMesh {
        input: String,
        offset: [f64; 3],
    },
    /// Deletes vertices by point selection field (Blender Delete Geometry, point domain).
    DeletePoints {
        input: String,
        selection_field: Box<FieldExpr>,
        #[serde(default)]
        invert: bool,
    },
    /// Cone primitive via tube sweep (Blender Mesh Primitive Cone).
    MeshPrimitiveCone {
        radius_bottom: f64,
        radius_top: f64,
        depth: f64,
        vertices: usize,
    },
    /// Cylinder primitive via tube sweep (Blender Mesh Primitive Cylinder).
    MeshPrimitiveCylinder {
        radius: f64,
        depth: f64,
        vertices: usize,
    },
}

fn default_grid_thick() -> f64 {
    0.04
}
fn default_unit_scale() -> [f64; 3] {
    [1.0, 1.0, 1.0]
}
fn default_radial_segs() -> usize {
    10
}
fn default_true_bool() -> bool {
    true
}
fn default_rough() -> f32 {
    0.55
}

pub mod geometry_set_ops;

pub use geometry_set_ops::{
    delete_geometry_faces, distribute_points_on_faces_to_pointcloud, evaluate_on_domain,
    set_position_on_mesh, store_named_attribute, transfer_attribute,
};

/// Directed Acyclic Graph of Geometry Nodes evaluated deterministically into a [`PolyMesh`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeometryNodeGraph {
    pub nodes: BTreeMap<String, GeoNodeKind>,
    pub output_node: String,
}

fn rotate_euler_xyz(v: Vec3, deg: [f64; 3]) -> Vec3 {
    let rx = deg[0].to_radians();
    let ry = deg[1].to_radians();
    let rz = deg[2].to_radians();
    let (sx, cx) = rx.sin_cos();
    let p1 = Vec3::new(v.x, v.y * cx - v.z * sx, v.y * sx + v.z * cx);
    let (sy, cy) = ry.sin_cos();
    let p2 = Vec3::new(p1.x * cy + p1.z * sy, p1.y, -p1.x * sy + p1.z * cy);
    let (sz, cz) = rz.sin_cos();
    Vec3::new(p2.x * cz - p2.y * sz, p2.x * sz + p2.y * cz, p2.z)
}

fn rotate_align_z_to(v: Vec3, n: Vec3) -> Vec3 {
    let dir = if n.len() > 1e-8 { n.normalized() } else { Vec3::Z };
    let z = Vec3::Z;
    let d = z.dot(dir).clamp(-1.0, 1.0);
    if d > 0.9999 {
        return v;
    }
    if d < -0.9999 {
        return Vec3::new(v.x, -v.y, -v.z);
    }
    let axis = z.cross(dir).normalized();
    let angle = d.acos();
    let (sa, ca) = angle.sin_cos();
    v * ca + axis.cross(v) * sa + axis * axis.dot(v) * (1.0 - ca)
}

fn transform_mesh(mesh: &PolyMesh, translate: Vec3, rotate_deg: [f64; 3], scale: Vec3) -> PolyMesh {
    let mut out = mesh.clone();
    for v in &mut out.verts {
        let s = Vec3::new(v.x * scale.x, v.y * scale.y, v.z * scale.z);
        let r = rotate_euler_xyz(s, rotate_deg);
        *v = r + translate;
    }
    if scale.x * scale.y * scale.z < 0.0 {
        for f in &mut out.faces {
            f.verts.reverse();
            if !f.uvs.is_empty() {
                f.uvs.reverse();
            }
        }
    }
    out
}

fn append_mesh(dst: &mut PolyMesh, src: &PolyMesh, op_id: u32) {
    let v_off = dst.verts.len();
    let m_off = dst.materials.len() as u16;
    dst.verts.extend(src.verts.iter().copied());
    if src.materials.is_empty() && dst.materials.is_empty() {
        dst.materials.push(Material::default());
    }
    dst.materials.extend(src.materials.iter().cloned());
    for f in &src.faces {
        let verts: smallvec::SmallVec<[usize; 4]> =
            f.verts.iter().map(|&vi| vi + v_off).collect();
        let fi = dst.add_face(verts, op_id, None);
        let dst_f = &mut dst.faces[fi];
        dst_f.uvs = f.uvs.clone();
        dst_f.mat_id = if src.materials.is_empty() {
            0
        } else {
            f.mat_id + m_off
        };
    }
}

fn distribute_points_on_mesh(
    mesh: &PolyMesh,
    count: usize,
    seed: u64,
    density_field: Option<&FieldExpr>,
) -> Vec<PointSample> {
    if count == 0 || mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Vec::new();
    }
    let mut tris: Vec<([Vec3; 3], Vec3, f64)> = Vec::new();
    let mut total_weight = 0.0f64;
    for face in &mesh.faces {
        if face.verts.len() < 3 {
            continue;
        }
        let v0 = mesh.verts[face.verts[0]];
        for k in 1..(face.verts.len() - 1) {
            let v1 = mesh.verts[face.verts[k]];
            let v2 = mesh.verts[face.verts[k + 1]];
            let c = (v1 - v0).cross(v2 - v0);
            let area = c.len() * 0.5;
            if area > 1e-10 && area.is_finite() {
                let n = c.normalized();
                let center = (v0 + v1 + v2) / 3.0;
                let w_mul = density_field
                    .map(|fe| {
                        fe.eval(&FieldContext {
                            index: tris.len(),
                            count: mesh.faces.len().max(1),
                            pos: center,
                            normal: n,
                            seed,
                        ..Default::default() })
                        .max(0.0)
                    })
                    .unwrap_or(1.0);
                let w = area * w_mul;
                if w > 1e-12 {
                    total_weight += w;
                    tris.push(([v0, v1, v2], n, total_weight));
                }
            }
        }
    }
    if tris.is_empty() || total_weight <= 1e-12 {
        return Vec::new();
    }
    let mut pts = Vec::with_capacity(count);
    for i in 0..count {
        let pick = hash_unit_f64(seed, i, 1) * total_weight;
        let idx = tris
            .partition_point(|t| t.2 < pick)
            .min(tris.len().saturating_sub(1));
        let (tv, n, _) = tris[idx];
        let r1 = hash_unit_f64(seed, i, 2).sqrt();
        let r2 = hash_unit_f64(seed, i, 3);
        let pos = tv[0] * (1.0 - r1) + tv[1] * (r1 * (1.0 - r2)) + tv[2] * (r1 * r2);
        let yaw_rad = hash_unit_f64(seed, i, 4) * std::f64::consts::TAU;
        pts.push(PointSample { pos, normal: n, yaw_rad });
    }
    pts
}

pub(super) fn compute_island_ids(mesh: &PolyMesh) -> Vec<usize> {
    let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); mesh.verts.len()];
    for face in &mesh.faces {
        let n = face.verts.len();
        for i in 0..n {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % n];
            if a < adjacency.len() && b < adjacency.len() {
                adjacency[a].push(b);
                adjacency[b].push(a);
            }
        }
    }
    let mut ids = vec![usize::MAX; mesh.verts.len()];
    let mut next_id = 0usize;
    for start in 0..mesh.verts.len() {
        if ids[start] != usize::MAX {
            continue;
        }
        let mut stack = vec![start];
        ids[start] = next_id;
        while let Some(v) = stack.pop() {
            for &nb in &adjacency[v] {
                if ids[nb] == usize::MAX {
                    ids[nb] = next_id;
                    stack.push(nb);
                }
            }
        }
        next_id += 1;
    }
    ids
}

fn vertex_normals(mesh: &PolyMesh) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; mesh.verts.len()];
    for face in &mesh.faces {
        if face.verts.len() < 3 {
            continue;
        }
        let a = mesh.verts[face.verts[0]];
        let b = mesh.verts[face.verts[1]];
        let c = mesh.verts[face.verts[2]];
        let n = (b - a).cross(c - a);
        for &vi in &face.verts {
            normals[vi] = normals[vi] + n;
        }
    }
    normals
        .iter()
        .map(|n| {
            let len = n.len();
            if len > 1e-12 {
                *n * (1.0 / len)
            } else {
                Vec3::Z
            }
        })
        .collect()
}

fn face_centroid_normal(mesh: &PolyMesh, face_idx: usize) -> (Vec3, Vec3) {
    let face = &mesh.faces[face_idx];
    let mut centroid = Vec3::ZERO;
    for &vi in &face.verts {
        centroid = centroid + mesh.verts[vi];
    }
    if !face.verts.is_empty() {
        centroid = centroid * (1.0 / face.verts.len() as f64);
    }
    let normal = if face.verts.len() >= 3 {
        let a = mesh.verts[face.verts[0]];
        let b = mesh.verts[face.verts[1]];
        let c = mesh.verts[face.verts[2]];
        let n = (b - a).cross(c - a);
        let len = n.len();
        if len > 1e-12 {
            n * (1.0 / len)
        } else {
            Vec3::Z
        }
    } else {
        Vec3::Z
    };
    (centroid, normal)
}

fn arc_points(center: Vec3, start: Vec3, end: Vec3, resolution: usize) -> Vec<Vec3> {
    let res = resolution.clamp(2, 4096);
    let v_start = start - center;
    let v_end = end - center;
    let r_start = v_start.len().max(1e-9);
    let r_end = v_end.len().max(1e-9);
    let cross_z = v_start.cross(v_end).z;
    let dot = (v_start.dot(v_end) / (r_start * r_end)).clamp(-1.0, 1.0);
    let mut angle = dot.acos();
    if cross_z < 0.0 {
        angle = -angle;
    }
    (0..=res)
        .map(|i| {
            let t = i as f64 / res as f64;
            let rotated = rotate_about_axis_g(v_start, Vec3::Z, angle * t);
            let r = r_start + (r_end - r_start) * t;
            center + rotated * (r / r_start.max(1e-9))
        })
        .collect()
}

fn rotate_about_axis_g(p: Vec3, axis: Vec3, angle: f64) -> Vec3 {
    let (s, c) = angle.sin_cos();
    p * c + axis.cross(p) * s + axis * (p.dot(axis) * (1.0 - c))
}

fn fillet_polyline(points: &[Vec3], radius: f64) -> Vec<Vec3> {
    if points.len() < 3 || !(radius > 0.0) {
        return points.to_vec();
    }
    let mut out = vec![points[0]];
    for i in 1..points.len() - 1 {
        let prev = points[i - 1];
        let curr = points[i];
        let next = points[i + 1];
        let d_prev = {
            let seg = curr - prev;
            seg.len()
        };
        let d_next = {
            let seg = next - curr;
            seg.len()
        };
        let cut = radius.min(0.5 * d_prev.min(d_next));
        if cut <= 1e-12 {
            out.push(curr);
            continue;
        }
        let p_in = curr - (curr - prev) * (cut / d_prev.max(1e-12));
        let p_out = curr + (next - curr) * (cut / d_next.max(1e-12));
        out.push(p_in);
        // Quadratic corner arc through the corner point.
        for step in 1..4 {
            let t = step as f64 / 4.0;
            out.push(p_in * (1.0 - t) * (1.0 - t) + curr * (2.0 * (1.0 - t) * t) + p_out * (t * t));
        }
        out.push(p_out);
    }
    out.push(points[points.len() - 1]);
    out
}

fn trim_polyline(points: &[Vec3], start_u: f64, end_u: f64) -> Vec<Vec3> {
    if points.len() < 2 || end_u <= start_u {
        return Vec::new();
    }
    // Arc-length crop: walk segments accumulating distance.
    let total: f64 = points.windows(2).map(|w| (w[1] - w[0]).len()).sum();
    let lo = start_u.clamp(0.0, 1.0) * total;
    let hi = end_u.clamp(0.0, 1.0) * total;
    let mut out = Vec::new();
    let mut acc = 0.0f64;
    let push_at = |p: Vec3, out: &mut Vec<Vec3>| {
        if out.last().is_none_or(|l: &Vec3| (*l - p).len() > 1e-12) {
            out.push(p);
        }
    };
    for w in points.windows(2) {
        let seg_len = (w[1] - w[0]).len();
        let seg_end = acc + seg_len;
        // Entry point inside this segment.
        if hi >= acc && lo <= seg_end && seg_len > 1e-12 {
            let t0 = ((lo.max(acc) - acc) / seg_len).clamp(0.0, 1.0);
            let t1 = ((hi.min(seg_end) - acc) / seg_len).clamp(0.0, 1.0);
            if t0 > 0.0 {
                push_at(w[0] + (w[1] - w[0]) * t0, &mut out);
            }
            if t0 == 0.0 {
                push_at(w[0], &mut out);
            }
            if t1 < 1.0 {
                push_at(w[0] + (w[1] - w[0]) * t1, &mut out);
            }
            if t1 == 1.0 {
                push_at(w[1], &mut out);
            }
        }
        acc = seg_end;
    }
    if out.is_empty() {
        out.push(points[0]);
    }
    out
}

fn subdivide_polyline(points: &[Vec3], cuts: usize) -> Vec<Vec3> {
    if points.len() < 2 || cuts <= 1 {
        return points.to_vec();
    }
    let mut out = Vec::new();
    for w in points.windows(2) {
        for s in 0..cuts {
            out.push(w[0] + (w[1] - w[0]) * (s as f64 / cuts as f64));
        }
    }
    out.push(points[points.len() - 1]);
    out
}

impl GeometryNodeGraph {
    /// Evaluates the DAG bottom-up starting at `output_node`, rejecting cycles with `[CHECK]`.
    pub fn evaluate_mesh(
        &self,
        external_inputs: &BTreeMap<String, PolyMesh>,
    ) -> Result<PolyMesh, String> {
        let mut cache: BTreeMap<String, GeoValue> = BTreeMap::new();
        let mut visiting: BTreeSet<String> = BTreeSet::new();
        let val = self.eval_node(&self.output_node, external_inputs, &mut visiting, &mut cache)?;
        Self::coerce_to_mesh(val)
    }

    fn coerce_to_mesh(val: GeoValue) -> Result<PolyMesh, String> {
        match val {
            GeoValue::Mesh(m) => Ok(m),
            GeoValue::Attributed { mesh, .. } => Ok(mesh),
            GeoValue::Instances(list) => {
                let mut combined = PolyMesh::new();
                for (idx, inst) in list.iter().enumerate() {
                    let mut m = inst.mesh.clone();
                    m.verts = inst
                        .mesh
                        .verts
                        .iter()
                        .map(|&v| {
                            let s = Vec3::new(
                                v.x * inst.scale.x,
                                v.y * inst.scale.y,
                                v.z * inst.scale.z,
                            );
                            let (sy, cy) = inst.yaw_rad.sin_cos();
                            let rz = Vec3::new(s.x * cy - s.y * sy, s.x * sy + s.y * cy, s.z);
                            rotate_align_z_to(rz, inst.normal) + inst.pos
                        })
                        .collect();
                    if inst.scale.x * inst.scale.y * inst.scale.z < 0.0 {
                        for f in &mut m.faces {
                            f.verts.reverse();
                        }
                    }
                    append_mesh(&mut combined, &m, (idx as u32) + 1);
                }
                Ok(combined)
            }
            other => Err(format!(
                "[CHECK] GeometryNodeGraph output expected Mesh/Instances, got {:?}",
                std::mem::discriminant(&other)
            )),
        }
    }

    fn eval_node(
        &self,
        node_id: &str,
        external: &BTreeMap<String, PolyMesh>,
        visiting: &mut BTreeSet<String>,
        cache: &mut BTreeMap<String, GeoValue>,
    ) -> Result<GeoValue, String> {
        if let Some(cached) = cache.get(node_id) {
            return Ok(cached.clone());
        }
        if !visiting.insert(node_id.to_string()) {
            return Err(format!(
                "[CHECK] cycle detected in GeometryNodeGraph at node '{node_id}'"
            ));
        }
        let kind = self
            .nodes
            .get(node_id)
            .ok_or_else(|| format!("[CHECK] unknown GeometryNodeGraph node '{node_id}'"))?;

        let result = match kind {
            GeoNodeKind::Grid {
                size_x,
                size_y,
                verts_x,
                verts_y,
                thickness,
            } => {
                let nx = (*verts_x).clamp(2, 128);
                let ny = (*verts_y).clamp(2, 128);
                let mut rows = Vec::with_capacity(ny);
                for iy in 0..ny {
                    let v = (iy as f64 / (ny - 1) as f64) - 0.5;
                    let mut row = Vec::with_capacity(nx);
                    for ix in 0..nx {
                        let u = (ix as f64 / (nx - 1) as f64) - 0.5;
                        row.push(Vec3::new(u * size_x.max(1e-3), v * size_y.max(1e-3), 0.0));
                    }
                    rows.push(row);
                }
                GeoValue::Mesh(make_sheet(&rows, thickness.max(1e-4), false, 1)?)
            }
            GeoNodeKind::Cube { sx, sy, sz } => GeoValue::Mesh(make_box(*sx, *sy, *sz, 1)),
            GeoNodeKind::UvSphere {
                radius,
                u_segs,
                v_segs,
            } => GeoValue::Mesh(make_sphere(*radius, *u_segs, *v_segs, 1)),
            GeoNodeKind::LineCurve { points } => {
                GeoValue::Curve(points.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect())
            }
            GeoNodeKind::ExternalMesh { input_key } => {
                let m = external.get(input_key).ok_or_else(|| {
                    format!("[CHECK] missing external mesh '{input_key}' for GeometryNodeGraph")
                })?;
                GeoValue::Mesh(m.clone())
            }
            GeoNodeKind::Transform {
                input,
                translate,
                rotate_deg,
                scale,
            } => {
                let val = self.eval_node(input, external, visiting, cache)?;
                let mesh = Self::coerce_to_mesh(val)?;
                GeoValue::Mesh(transform_mesh(
                    &mesh,
                    Vec3::new(translate[0], translate[1], translate[2]),
                    *rotate_deg,
                    Vec3::new(scale[0], scale[1], scale[2]),
                ))
            }
            GeoNodeKind::Subdivide {
                input,
                levels,
                crease_sharp,
            } => {
                let mesh = Self::coerce_to_mesh(self.eval_node(input, external, visiting, cache)?)?;
                GeoValue::Mesh(subsurf_catmull_clark_creased(
                    &mesh,
                    (*levels).into(),
                    (*crease_sharp).then_some(35.0),
                    1,
                ))
            }
            GeoNodeKind::Solidify {
                input,
                thickness,
                open_top,
            } => {
                let mesh = Self::coerce_to_mesh(self.eval_node(input, external, visiting, cache)?)?;
                GeoValue::Mesh(solidify_mesh(&mesh, *thickness, 0.0, *open_top, 1)?)
            }
            GeoNodeKind::CurveToMesh {
                curve,
                radius,
                tip_scale,
                radial_segs,
            } => {
                let val = self.eval_node(curve, external, visiting, cache)?;
                let GeoValue::Curve(pts) = val else {
                    return Err(format!("[CHECK] CurveToMesh '{node_id}' expected Curve input"));
                };
                if pts.len() < 2 {
                    return Err("[CHECK] CurveToMesh requires >= 2 control points".into());
                }
                let segs = (*radial_segs).clamp(4, 32);
                let r = radius.max(1e-4);
                let profile: Vec<(f64, f64)> = (0..segs)
                    .map(|i| {
                        let a = std::f64::consts::TAU * (i as f64) / (segs as f64);
                        (r * a.cos(), r * a.sin())
                    })
                    .collect();
                let scales = [(0.0, 1.0), (1.0, tip_scale.max(0.01))];
                GeoValue::Mesh(make_tapered_curve_sweep(&profile, &pts, &scales, 0.0, false, 1)?)
            }
            GeoNodeKind::Boolean { a, b, op } => {
                let ma = Self::coerce_to_mesh(self.eval_node(a, external, visiting, cache)?)?;
                let mb = Self::coerce_to_mesh(self.eval_node(b, external, visiting, cache)?)?;
                let kind = match op.trim().to_ascii_lowercase().as_str() {
                    "difference" | "diff" | "sub" => BoolOp::Difference,
                    "intersect" => BoolOp::Intersect,
                    _ => BoolOp::Union,
                };
                GeoValue::Mesh(boolean_op(&ma, &mb, kind, Some(b), 1)?)
            }
            GeoNodeKind::DistributePointsOnFaces {
                mesh,
                count,
                seed,
                density_field,
            } => {
                let m = Self::coerce_to_mesh(self.eval_node(mesh, external, visiting, cache)?)?;
                GeoValue::Points(distribute_points_on_mesh(
                    &m,
                    *count,
                    *seed,
                    density_field.as_ref(),
                ))
            }
            GeoNodeKind::InstanceOnPoints {
                points,
                instance,
                base_scale,
                scale_field,
                align_to_normal,
                seed,
            } => {
                let GeoValue::Points(pts) = self.eval_node(points, external, visiting, cache)?
                else {
                    return Err(format!(
                        "[CHECK] InstanceOnPoints '{node_id}' expected Points input"
                    ));
                };
                let inst_mesh =
                    Self::coerce_to_mesh(self.eval_node(instance, external, visiting, cache)?)?;
                let total = pts.len().max(1);
                let out: Vec<GeoInstance> = pts
                    .into_iter()
                    .enumerate()
                    .map(|(i, pt)| {
                        let s_mul = scale_field
                            .as_ref()
                            .map(|fe| {
                                fe.eval(&FieldContext {
                                    index: i,
                                    count: total,
                                    pos: pt.pos,
                                    normal: pt.normal,
                                    seed: *seed,
                                ..Default::default() })
                                .max(0.01)
                            })
                            .unwrap_or(1.0);
                        let sc = (base_scale * s_mul).max(0.01);
                        GeoInstance {
                            mesh: inst_mesh.clone(),
                            pos: pt.pos,
                            normal: if *align_to_normal { pt.normal } else { Vec3::Z },
                            yaw_rad: pt.yaw_rad,
                            scale: Vec3::splat(sc),
                        }
                    })
                    .collect();
                GeoValue::Instances(out)
            }
            GeoNodeKind::RealizeInstances { instances } => {
                let v = self.eval_node(instances, external, visiting, cache)?;
                GeoValue::Mesh(Self::coerce_to_mesh(v)?)
            }
            GeoNodeKind::JoinGeometry { inputs } => {
                let mut combined = PolyMesh::new();
                for (idx, inp) in inputs.iter().enumerate() {
                    let v = self.eval_node(inp, external, visiting, cache)?;
                    let m = Self::coerce_to_mesh(v)?;
                    append_mesh(&mut combined, &m, (idx as u32) + 1);
                }
                GeoValue::Mesh(combined)
            }
            GeoNodeKind::SetMaterialColor {
                input,
                rgba,
                metallic,
                roughness,
            } => {
                let mut m = Self::coerce_to_mesh(self.eval_node(input, external, visiting, cache)?)?;
                let mat = Material {
                    name: format!("node_{node_id}"),
                    color: *rgba,
                    metallic: metallic.clamp(0.0, 1.0),
                    roughness: roughness.clamp(0.04, 1.0),
                    ..Default::default()
                };
                if m.materials.is_empty() {
                    m.materials.push(mat);
                } else {
                    for slot in &mut m.materials {
                        *slot = mat.clone();
                    }
                }
                GeoValue::Mesh(m)
            }
            GeoNodeKind::SetPosition {
                input,
                offset_field,
                selection_field,
            } => {
                let (mut mesh, attributes) = match self.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (Self::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                let normals = vertex_normals(&mesh);
                let islands = compute_island_ids(&mesh);
                let count = mesh.verts.len();
                for i in 0..count {
                    let ctx = FieldContext {
                        index: i,
                        count,
                        pos: mesh.verts[i],
                        normal: normals[i],
                        seed: 0,
                        id: i as i64,
                        island_id: islands[i] as i64,
                    ..Default::default() };
                    let selected = selection_field
                        .as_ref()
                        .map(|f| f.eval(&ctx) > 0.5)
                        .unwrap_or(true);
                    if selected {
                        mesh.verts[i] = mesh.verts[i] + normals[i] * offset_field.eval(&ctx);
                    }
                }
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::DeleteGeometry {
                input,
                selection_field,
                invert,
            } => {
                let mesh = Self::coerce_to_mesh(self.eval_node(input, external, visiting, cache)?)?;
                let mut kept_faces: Vec<crate::core::mesh::Face> = Vec::new();
                let mut remap: BTreeMap<usize, usize> = BTreeMap::new();
                let mut verts: Vec<Vec3> = Vec::new();
                for (fi, face) in mesh.faces.iter().enumerate() {
                    let (centroid, normal) = face_centroid_normal(&mesh, fi);
                    let ctx = FieldContext {
                        index: fi,
                        count: mesh.faces.len(),
                        pos: centroid,
                        normal,
                        seed: 0,
                        face_area: geometry_set_ops::face_area_of(&mesh, fi),
                        is_planar: geometry_set_ops::face_is_planar(&mesh, fi, centroid, normal),
                        material_index: face.mat_id as i64,
                        id: fi as i64,
                    ..Default::default() };
                    let selected = selection_field.eval(&ctx) > 0.5;
                    if selected == *invert {
                        let mut new_face = face.clone();
                        new_face.verts = face
                            .verts
                            .iter()
                            .map(|&vi| {
                                let next = verts.len();
                                *remap.entry(vi).or_insert_with(|| {
                                    verts.push(mesh.verts[vi]);
                                    next
                                })
                            })
                            .collect();
                        kept_faces.push(new_face);
                    }
                }
                let mut out = PolyMesh::new();
                out.verts = verts;
                out.faces = kept_faces;
                out.materials = mesh.materials.clone();
                GeoValue::Mesh(out)
            }
            GeoNodeKind::StoreNamedAttribute {
                input,
                name,
                domain,
                value_field,
            } => {
                let (mesh, mut attributes) = match self.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (Self::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                let dom = match domain.trim().to_ascii_lowercase().as_str() {
                    "point" => AttributeDomain::Point,
                    "face" => AttributeDomain::Face,
                    "edge" => AttributeDomain::Edge,
                    other => {
                        return Err(format!(
                            "[CHECK] StoreNamedAttribute '{node_id}' unsupported domain '{other}'"
                        ))
                    }
                };
                let values: Vec<f64> = match dom {
                    AttributeDomain::Point => {
                        let normals = vertex_normals(&mesh);
                        let islands = compute_island_ids(&mesh);
                        mesh.verts
                            .iter()
                            .enumerate()
                            .map(|(i, pos)| {
                                value_field.eval(&FieldContext {
                                    index: i,
                                    count: mesh.verts.len(),
                                    pos: *pos,
                                    normal: normals[i],
                                    seed: 0,
                                    id: i as i64,
                                    island_id: islands[i] as i64,
                                ..Default::default() })
                            })
                            .collect()
                    }
                    AttributeDomain::Face => (0..mesh.faces.len())
                        .map(|fi| {
                            let (centroid, normal) = face_centroid_normal(&mesh, fi);
                            value_field.eval(&FieldContext {
                                index: fi,
                                count: mesh.faces.len(),
                                pos: centroid,
                                normal,
                                seed: 0,
                                face_area: geometry_set_ops::face_area_of(&mesh, fi),
                                is_planar: geometry_set_ops::face_is_planar(&mesh, fi, centroid, normal),
                                material_index: mesh.faces[fi].mat_id as i64,
                                id: fi as i64,
                            ..Default::default() })
                        })
                        .collect(),
                    AttributeDomain::Edge => {
                        let normals = vertex_normals(&mesh);
                        crate::core::attributes::mesh_edge_list(&mesh)
                            .iter()
                            .enumerate()
                            .map(|(ei, &(a, b))| {
                                value_field.eval(&FieldContext {
                                    index: ei,
                                    count: crate::core::attributes::mesh_edge_list(&mesh).len(),
                                    pos: (mesh.verts[a] + mesh.verts[b]) * 0.5,
                                    normal: (normals[a] + normals[b]) * 0.5,
                                    seed: 0,
                                    id: ei as i64,
                                ..Default::default() })
                            })
                            .collect()
                    }
                    _ => unreachable!(),
                };
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(name.clone(), dom, AttributeStorage::Float(values)),
                )?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::ResampleCurve { curve, count } => {
                if *count < 2 {
                    return Err("[CHECK] ResampleCurve count must be >= 2".into());
                }
                let GeoValue::Curve(pts) = self.eval_node(curve, external, visiting, cache)? else {
                    return Err(format!("[CHECK] ResampleCurve '{node_id}' expected Curve input"));
                };
                if pts.is_empty() {
                    return Err("[CHECK] ResampleCurve input has no points".into());
                }
                let total: f64 = pts.windows(2).map(|w| (w[1] - w[0]).len()).sum();
                let spacing = total / (*count - 1) as f64;
                let out = if spacing <= 1e-12 {
                    vec![pts[0].clone(); *count]
                } else {
                    crate::grease_pencil::resample_stroke(&pts, spacing)
                };
                GeoValue::Curve(out)
            }
            GeoNodeKind::CurveToPoints { curve } => {
                let GeoValue::Curve(pts) = self.eval_node(curve, external, visiting, cache)? else {
                    return Err(format!("[CHECK] CurveToPoints '{node_id}' expected Curve input"));
                };
                let samples: Vec<PointSample> = pts
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let prev = pts[i.saturating_sub(1)];
                        let next = pts[(i + 1).min(pts.len() - 1)];
                        let tangent = next - prev;
                        let normal = tangent.cross(Vec3::Z);
                        let normal = if normal.len() > 1e-9 {
                            normal.normalized()
                        } else {
                            Vec3::Z
                        };
                        PointSample {
                            pos: *p,
                            normal,
                            yaw_rad: 0.0,
                        }
                    })
                    .collect();
                GeoValue::Points(samples)
            }
            GeoNodeKind::MeshToPoints { mesh } => {
                let mesh = Self::coerce_to_mesh(self.eval_node(mesh, external, visiting, cache)?)?;
                let normals = vertex_normals(&mesh);
                let samples: Vec<PointSample> = mesh
                    .verts
                    .iter()
                    .enumerate()
                    .map(|(i, p)| PointSample {
                        pos: *p,
                        normal: normals[i],
                        yaw_rad: 0.0,
                    })
                    .collect();
                GeoValue::Points(samples)
            }
            GeoNodeKind::Switch {
                switch,
                false_input,
                true_input,
            } => {
                let chosen = if *switch { true_input } else { false_input };
                self.eval_node(chosen, external, visiting, cache)?
            }
            GeoNodeKind::CurvePrimitiveArc {
                center,
                start,
                end,
                resolution,
            } => GeoValue::Curve(arc_points(
                Vec3::new(center[0], center[1], center[2]),
                Vec3::new(start[0], start[1], start[2]),
                Vec3::new(end[0], end[1], end[2]),
                *resolution,
            )),
            GeoNodeKind::CurvePrimitiveCircle { radius, resolution } => {
                let res = (*resolution).clamp(3, 4096);
                GeoValue::Curve(
                    (0..res)
                        .map(|i| {
                            let a = std::f64::consts::TAU * i as f64 / res as f64;
                            Vec3::new(radius * a.cos(), radius * a.sin(), 0.0)
                        })
                        .collect(),
                )
            }
            GeoNodeKind::CurvePrimitiveStar {
                inner_radius,
                outer_radius,
                points,
                resolution,
            } => {
                let spikes = (*points).clamp(2, 512);
                let per_spike = (*resolution).clamp(1, 64);
                let mut pts = Vec::new();
                let total_steps = spikes * 2 * per_spike;
                for i in 0..=total_steps {
                    let phase = i as f64 / per_spike as f64; // 0..2*spikes
                    let sector = phase.floor() as usize % (spikes * 2);
                    let frac = phase - phase.floor();
                    let (r0, r1) = if sector % 2 == 0 {
                        (*outer_radius, *inner_radius)
                    } else {
                        (*inner_radius, *outer_radius)
                    };
                    let r = r0 + (r1 - r0) * frac;
                    let a = std::f64::consts::TAU * i as f64 / total_steps as f64;
                    pts.push(Vec3::new(r * a.cos(), r * a.sin(), 0.0));
                }
                GeoValue::Curve(pts)
            }
            GeoNodeKind::CurvePrimitiveSpiral {
                start_radius,
                end_radius,
                rotations,
                steps,
            } => {
                let n = (*steps).clamp(2, 8192);
                GeoValue::Curve(
                    (0..=n)
                        .map(|i| {
                            let t = i as f64 / n as f64;
                            let a = std::f64::consts::TAU * rotations * t;
                            let r = start_radius + (end_radius - start_radius) * t;
                            Vec3::new(r * a.cos(), r * a.sin(), 0.0)
                        })
                        .collect(),
                )
            }
            GeoNodeKind::CurvePrimitiveBezierSegment {
                start,
                start_handle,
                end_handle,
                end,
                resolution,
            } => {
                let ctrl = [
                    Vec3::new(start[0], start[1], start[2]),
                    Vec3::new(start_handle[0], start_handle[1], start_handle[2]),
                    Vec3::new(end_handle[0], end_handle[1], end_handle[2]),
                    Vec3::new(end[0], end[1], end[2]),
                ];
                GeoValue::Curve(crate::core::curves::eval_bezier_3d(
                    &ctrl,
                    (*resolution).clamp(1, 4096),
                )?)
            }
            GeoNodeKind::FillCurve { curve } => {
                let GeoValue::Curve(pts) = self.eval_node(curve, external, visiting, cache)? else {
                    return Err(format!("[CHECK] FillCurve '{node_id}' expected Curve input"));
                };
                if pts.len() < 3 {
                    return Err("[CHECK] FillCurve needs at least 3 points".into());
                }
                let centroid = pts.iter().fold(Vec3::ZERO, |acc, p| acc + *p)
                    * (1.0 / pts.len() as f64);
                let mut mesh = PolyMesh::new();
                mesh.verts = pts.clone();
                mesh.verts.push(centroid);
                let center_idx = mesh.verts.len() - 1;
                for i in 0..pts.len() {
                    let a = i;
                    let b = (i + 1) % pts.len();
                    mesh.faces.push(crate::core::mesh::Face {
                        verts: smallvec![center_idx, a, b],
                        lineage: crate::core::mesh::LineageId::default(),
                        tags: Default::default(),
                        op_id: 1,
                        mat_id: 0,
                        uvs: Vec::new(),
                        colors: Vec::new(),
                        surface: None,
                    });
                }
                GeoValue::Mesh(mesh)
            }
            GeoNodeKind::FilletCurve { curve, radius } => {
                let GeoValue::Curve(pts) = self.eval_node(curve, external, visiting, cache)? else {
                    return Err(format!("[CHECK] FilletCurve '{node_id}' expected Curve input"));
                };
                GeoValue::Curve(fillet_polyline(&pts, *radius))
            }
            GeoNodeKind::TrimCurve {
                curve,
                start_u,
                end_u,
            } => {
                let GeoValue::Curve(pts) = self.eval_node(curve, external, visiting, cache)? else {
                    return Err(format!("[CHECK] TrimCurve '{node_id}' expected Curve input"));
                };
                let trimmed = trim_polyline(&pts, *start_u, *end_u);
                if trimmed.len() < 2 {
                    return Err("[CHECK] TrimCurve range produced fewer than 2 points".into());
                }
                GeoValue::Curve(trimmed)
            }
            GeoNodeKind::ReverseCurve { curve } => {
                let GeoValue::Curve(mut pts) = self.eval_node(curve, external, visiting, cache)? else {
                    return Err(format!("[CHECK] ReverseCurve '{node_id}' expected Curve input"));
                };
                pts.reverse();
                GeoValue::Curve(pts)
            }
            GeoNodeKind::SubdivideCurve { curve, cuts } => {
                let GeoValue::Curve(pts) = self.eval_node(curve, external, visiting, cache)? else {
                    return Err(format!("[CHECK] SubdivideCurve '{node_id}' expected Curve input"));
                };
                GeoValue::Curve(subdivide_polyline(&pts, (*cuts).clamp(1, 64)))
            }
            GeoNodeKind::SetMaterial {
                input,
                material_index,
            } => {
                let (mut mesh, attributes) = match self.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (Self::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                let idx = (*material_index).min(u16::MAX as usize) as u16;
                for face in &mut mesh.faces {
                    face.mat_id = idx;
                }
                if attributes.is_empty() {
                    GeoValue::Mesh(mesh)
                } else {
                    GeoValue::Attributed { mesh, attributes }
                }
            }
            GeoNodeKind::SetId { input, id_field } => {
                let (mesh, mut attributes) = match self.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (Self::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                let normals = vertex_normals(&mesh);
                let islands = compute_island_ids(&mesh);
                let values: Vec<f64> = mesh
                    .verts
                    .iter()
                    .enumerate()
                    .map(|(i, pos)| {
                        id_field.eval(&FieldContext {
                            index: i,
                            count: mesh.verts.len(),
                            pos: *pos,
                            normal: normals[i],
                            seed: 0,
                            id: i as i64,
                            island_id: islands[i] as i64,
                        ..Default::default() })
                    })
                    .collect();
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new("id", AttributeDomain::Point, AttributeStorage::Float(values)),
                )?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::SetShadeSmooth { input, smooth } => {
                let (mut mesh, attributes) = match self.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (Self::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                mesh.smooth_angle_deg = if *smooth { Some(180.0) } else { None };
                if attributes.is_empty() {
                    GeoValue::Mesh(mesh)
                } else {
                    GeoValue::Attributed { mesh, attributes }
                }
            }
            GeoNodeKind::PointsToVertices { points } => {
                let GeoValue::Points(samples) = self.eval_node(points, external, visiting, cache)? else {
                    return Err(format!("[CHECK] PointsToVertices '{node_id}' expected Points input"));
                };
                let mut mesh = PolyMesh::new();
                mesh.verts = samples.iter().map(|s| s.pos).collect();
                GeoValue::Mesh(mesh)
            }
            GeoNodeKind::ExtrudeMesh { input, offset } => {
                let mesh = Self::coerce_to_mesh(self.eval_node(input, external, visiting, cache)?)?;
                let off = Vec3::new(offset[0], offset[1], offset[2]);
                // Boundary edges: exactly one adjacent face.
                let mut edge_faces: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
                for (fi, face) in mesh.faces.iter().enumerate() {
                    let m = face.verts.len();
                    for i in 0..m {
                        let a = face.verts[i];
                        let b = face.verts[(i + 1) % m];
                        let key = if a < b { (a, b) } else { (b, a) };
                        edge_faces.entry(key).or_default().push(fi);
                    }
                }
                let base_offset = mesh.verts.len();
                let mut out = mesh.clone();
                for v in &mesh.verts {
                    out.verts.push(*v + off);
                }
                for ((a, b), faces_here) in &edge_faces {
                    if faces_here.len() != 1 {
                        continue;
                    }
                    let src_face = &mesh.faces[faces_here[0]];
                    let mut wall = src_face.clone();
                    wall.verts = smallvec![*a, *b, base_offset + b, base_offset + a];
                    out.faces.push(wall);
                }
                GeoValue::Mesh(out)
            }
            GeoNodeKind::DeletePoints {
                input,
                selection_field,
                invert,
            } => {
                let mesh = Self::coerce_to_mesh(self.eval_node(input, external, visiting, cache)?)?;
                let normals = vertex_normals(&mesh);
                let islands = compute_island_ids(&mesh);
                let mut remap: BTreeMap<usize, usize> = BTreeMap::new();
                let mut verts: Vec<Vec3> = Vec::new();
                for (i, pos) in mesh.verts.iter().enumerate() {
                    let ctx = FieldContext {
                        index: i,
                        count: mesh.verts.len(),
                        pos: *pos,
                        normal: normals[i],
                        seed: 0,
                        id: i as i64,
                        island_id: islands[i] as i64,
                    ..Default::default() };
                    let selected = selection_field.eval(&ctx) > 0.5;
                    if selected == *invert {
                        remap.insert(i, verts.len());
                        verts.push(*pos);
                    }
                }
                let mut out = PolyMesh::new();
                out.materials = mesh.materials.clone();
                out.verts = verts;
                for face in &mesh.faces {
                    if face.verts.iter().all(|vi| remap.contains_key(vi)) {
                        let mut nf = face.clone();
                        nf.verts = face.verts.iter().map(|vi| remap[vi]).collect();
                        out.faces.push(nf);
                    }
                }
                GeoValue::Mesh(out)
            }
            GeoNodeKind::MeshPrimitiveCone {
                radius_bottom,
                radius_top,
                depth,
                vertices,
            } => {
                let segs = (*vertices).clamp(3, 256);
                let profile: Vec<(f64, f64)> = (0..segs)
                    .map(|i| {
                        let a = std::f64::consts::TAU * i as f64 / segs as f64;
                        (a.cos(), a.sin())
                    })
                    .collect();
                let centers = [Vec3::ZERO, Vec3::new(0.0, 0.0, *depth)];
                let radii = [*radius_bottom, *radius_top];
                GeoValue::Mesh(crate::core::curves::make_curve_tube(
                    &centers,
                    &radii,
                    &profile,
                    &crate::core::curves::CurveBevelSpec::default(),
                    false,
                    1,
                )?)
            }
            GeoNodeKind::MeshPrimitiveCylinder {
                radius,
                depth,
                vertices,
            } => {
                let segs = (*vertices).clamp(3, 256);
                let profile: Vec<(f64, f64)> = (0..segs)
                    .map(|i| {
                        let a = std::f64::consts::TAU * i as f64 / segs as f64;
                        (a.cos(), a.sin())
                    })
                    .collect();
                let centers = [Vec3::ZERO, Vec3::new(0.0, 0.0, *depth)];
                GeoValue::Mesh(crate::core::curves::make_curve_tube(
                    &centers,
                    &[*radius, *radius],
                    &profile,
                    &crate::core::curves::CurveBevelSpec::default(),
                    false,
                    1,
                )?)
            }
        };

        visiting.remove(node_id);
        cache.insert(node_id.to_string(), result.clone());
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invariants::MeshInvariants;

    #[test]
    fn geometry_nodes_dag_scatter_instance_curve_and_cycle_guard_work() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "ground".into(),
            GeoNodeKind::Grid {
                size_x: 2.0,
                size_y: 2.0,
                verts_x: 4,
                verts_y: 4,
                thickness: 0.05,
            },
        );
        nodes.insert(
            "pts".into(),
            GeoNodeKind::DistributePointsOnFaces {
                mesh: "ground".into(),
                count: 6,
                seed: 42,
                density_field: Some(FieldExpr::Const { value: 1.0 }),
            },
        );
        nodes.insert(
            "pillar_curve".into(),
            GeoNodeKind::LineCurve {
                points: vec![[0.0, 0.0, 0.0], [0.0, 0.0, 0.12], [0.02, 0.0, 0.25]],
            },
        );
        nodes.insert(
            "pillar".into(),
            GeoNodeKind::CurveToMesh {
                curve: "pillar_curve".into(),
                radius: 0.04,
                tip_scale: 0.5,
                radial_segs: 6,
            },
        );
        nodes.insert(
            "inst".into(),
            GeoNodeKind::InstanceOnPoints {
                points: "pts".into(),
                instance: "pillar".into(),
                base_scale: 1.0,
                scale_field: Some(FieldExpr::Add {
                    a: Box::new(FieldExpr::Const { value: 0.7 }),
                    b: Box::new(FieldExpr::Mul {
                        a: Box::new(FieldExpr::HashNoise {
                            scale: 3.0,
                            seed_offset: 7,
                        }),
                        b: Box::new(FieldExpr::Const { value: 0.6 }),
                    }),
                }),
                align_to_normal: true,
                seed: 9,
            },
        );
        nodes.insert(
            "realized".into(),
            GeoNodeKind::RealizeInstances {
                instances: "inst".into(),
            },
        );
        nodes.insert(
            "joined".into(),
            GeoNodeKind::JoinGeometry {
                inputs: vec!["ground".into(), "realized".into()],
            },
        );

        let graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "joined".into(),
        };
        let out = graph.evaluate_mesh(&BTreeMap::new()).expect("node graph eval");
        assert!(out.faces.len() > 80);
        let inv = MeshInvariants::compute(&out);
        assert!(inv.volume > 0.05);

        // Cycle guard
        let mut cyc = nodes;
        cyc.insert(
            "joined".into(),
            GeoNodeKind::Transform {
                input: "joined".into(),
                translate: [0.0, 0.0, 0.0],
                rotate_deg: [0.0, 0.0, 0.0],
                scale: [1.0, 1.0, 1.0],
            },
        );
        let bad = GeometryNodeGraph {
            nodes: cyc,
            output_node: "joined".into(),
        };
        assert!(bad
            .evaluate_mesh(&BTreeMap::new())
            .unwrap_err()
            .contains("[CHECK]"));
    }

    #[test]
    fn extended_fields_set_position_delete_and_store_attribute_work() {
        // Field math: sub/div/pow/min/max/abs/sqrt/mod/normal/random-by-id.
        let ctx = FieldContext {
            index: 3,
            count: 10,
            pos: Vec3::new(1.0, 2.0, 2.0),
            normal: Vec3::new(0.0, 0.0, 1.0),
            seed: 7,
        ..Default::default() };
        assert_eq!(FieldExpr::NormalZ.eval(&ctx), 1.0);
        assert_eq!(FieldExpr::Index.eval(&ctx), 3.0);
        assert!((FieldExpr::DistanceFromOrigin.eval(&ctx) - 3.0).abs() < 1e-12);
        let sub = FieldExpr::Sub {
            a: Box::new(FieldExpr::PosX),
            b: Box::new(FieldExpr::Const { value: 0.5 }),
        };
        assert_eq!(sub.eval(&ctx), 0.5);
        let div0 = FieldExpr::Div {
            a: Box::new(FieldExpr::Const { value: 1.0 }),
            b: Box::new(FieldExpr::Const { value: 0.0 }),
        };
        assert_eq!(div0.eval(&ctx), 0.0);
        let pow = FieldExpr::Pow {
            a: Box::new(FieldExpr::Const { value: 2.0 }),
            b: Box::new(FieldExpr::Const { value: 3.0 }),
        };
        assert_eq!(pow.eval(&ctx), 8.0);
        let rnd = FieldExpr::RandomById { seed_offset: 0 };
        let r1 = rnd.eval(&ctx);
        let r2 = rnd.eval(&ctx);
        assert_eq!(r1, r2);
        assert!((0.0..=1.0).contains(&r1));

        // Graph: Cube -> StoreNamedAttribute(px) -> SetPosition(+0.1 along normal) -> DeleteGeometry(none selected).
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "cube".into(),
            GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 },
        );
        nodes.insert(
            "store".into(),
            GeoNodeKind::StoreNamedAttribute {
                input: "cube".into(),
                name: "px".into(),
                domain: "point".into(),
                value_field: Box::new(FieldExpr::PosX),
            },
        );
        nodes.insert(
            "grow".into(),
            GeoNodeKind::SetPosition {
                input: "store".into(),
                offset_field: Box::new(FieldExpr::Const { value: 0.1 }),
                selection_field: None,
            },
        );
        nodes.insert(
            "keep".into(),
            GeoNodeKind::DeleteGeometry {
                input: "grow".into(),
                selection_field: Box::new(FieldExpr::Const { value: 0.0 }),
                invert: false,
            },
        );
        let graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "keep".into(),
        };
        let out = graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!out.faces.is_empty());
        // Box half-extent 1.0 grows by 0.1 along normals at corners -> max coord ~1.1 (diagonal corner < sqrt(3)*0.1 more).
        let max_coord = out
            .verts
            .iter()
            .map(|v| v.x.max(v.y).max(v.z))
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(max_coord > 1.05 && max_coord < 1.25, "max_coord={max_coord}");

        // Deleting everything (selection 1) yields an empty mesh, not an error.
        let mut nodes2 = nodes.clone();
        nodes2.insert(
            "gone".into(),
            GeoNodeKind::DeleteGeometry {
                input: "cube".into(),
                selection_field: Box::new(FieldExpr::Const { value: 1.0 }),
                invert: false,
            },
        );
        let gone = GeometryNodeGraph {
            nodes: nodes2,
            output_node: "gone".into(),
        };
        let empty = gone.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(empty.faces.is_empty());

        // Curve chain: LineCurve -> ResampleCurve(5) -> CurveToPoints, then Switch picks counts.
        let mut cnodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        cnodes.insert(
            "line".into(),
            GeoNodeKind::LineCurve {
                points: vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
            },
        );
        cnodes.insert(
            "resampled".into(),
            GeoNodeKind::ResampleCurve {
                curve: "line".into(),
                count: 5,
            },
        );
        cnodes.insert(
            "pts".into(),
            GeoNodeKind::CurveToPoints { curve: "resampled".into() },
        );
        cnodes.insert(
            "pick".into(),
            GeoNodeKind::Switch {
                switch: true,
                false_input: "line".into(),
                true_input: "pts".into(),
            },
        );
        let cgraph = GeometryNodeGraph {
            nodes: cnodes,
            output_node: "pick".into(),
        };
        // Points output cannot coerce to Mesh: switching to points must error at the sink.
        assert!(cgraph.evaluate_mesh(&BTreeMap::new()).is_err());
        let mut cnodes2 = cgraph.nodes.clone();
        cnodes2.insert(
            "to_mesh".into(),
            GeoNodeKind::CurveToMesh {
                curve: "resampled".into(),
                radius: 0.1,
                tip_scale: 1.0,
                radial_segs: 6,
            },
        );
        let cgraph2 = GeometryNodeGraph {
            nodes: cnodes2,
            output_node: "to_mesh".into(),
        };
        let tube = cgraph2.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!tube.faces.is_empty());
    }

    #[test]
    fn curve_primitives_and_curve_ops_work() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "arc".into(),
            GeoNodeKind::CurvePrimitiveArc {
                center: [0.0, 0.0, 0.0],
                start: [1.0, 0.0, 0.0],
                end: [0.0, 1.0, 0.0],
                resolution: 4,
            },
        );
        nodes.insert(
            "circle".into(),
            GeoNodeKind::CurvePrimitiveCircle { radius: 2.0, resolution: 8 },
        );
        nodes.insert(
            "star".into(),
            GeoNodeKind::CurvePrimitiveStar {
                inner_radius: 0.5,
                outer_radius: 1.0,
                points: 5,
                resolution: 2,
            },
        );
        nodes.insert(
            "spiral".into(),
            GeoNodeKind::CurvePrimitiveSpiral {
                start_radius: 0.5,
                end_radius: 1.5,
                rotations: 2.0,
                steps: 16,
            },
        );
        nodes.insert(
            "bez".into(),
            GeoNodeKind::CurvePrimitiveBezierSegment {
                start: [0.0, 0.0, 0.0],
                start_handle: [0.0, 1.0, 0.0],
                end_handle: [1.0, 1.0, 0.0],
                end: [1.0, 0.0, 0.0],
                resolution: 8,
            },
        );

        let eval_curve = |id: &str| -> Vec<Vec3> {
            let graph = GeometryNodeGraph {
                nodes: nodes.clone(),
                output_node: id.into(),
            };
            // Curve outputs cannot coerce to Mesh; verify via a FillCurve wrapper instead.
            let mut with_fill = nodes.clone();
            with_fill.insert(
                "fill".into(),
                GeoNodeKind::FillCurve { curve: id.into() },
            );
            let fill_graph = GeometryNodeGraph {
                nodes: with_fill,
                output_node: "fill".into(),
            };
            let mesh = fill_graph.evaluate_mesh(&BTreeMap::new()).unwrap();
            assert!(!mesh.faces.is_empty(), "fill of {id} must produce faces");
            mesh.verts
        };

        let arc_pts = eval_curve("arc");
        assert!(arc_pts.len() >= 5);
        for p in arc_pts.iter().take(5) {
            assert!((p.len() - 1.0).abs() < 1e-6, "arc points stay on unit circle: {p:?}");
        }

        let circle_pts = eval_curve("circle");
        assert!(circle_pts.len() >= 8);

        let star_pts = eval_curve("star");
        let max_r = star_pts.iter().map(|p| p.len()).fold(0.0f64, f64::max);
        let min_r = star_pts.iter().map(|p| p.len()).fold(f64::INFINITY, f64::min);
        assert!(max_r > 0.99 && min_r < 0.51, "star radii span {min_r}..{max_r}");

        let spiral_pts = eval_curve("spiral");
        assert!(spiral_pts.len() >= 17);

        // Fillet/trim/reverse/subdivide on a polyline graph.
        let mut cnodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        cnodes.insert(
            "corner".into(),
            GeoNodeKind::LineCurve {
                points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            },
        );
        cnodes.insert(
            "filleted".into(),
            GeoNodeKind::FilletCurve { curve: "corner".into(), radius: 0.3 },
        );
        cnodes.insert(
            "trimmed".into(),
            GeoNodeKind::TrimCurve {
                curve: "corner".into(),
                start_u: 0.25,
                end_u: 0.75,
            },
        );
        cnodes.insert(
            "reversed".into(),
            GeoNodeKind::ReverseCurve { curve: "corner".into() },
        );
        cnodes.insert(
            "subdiv".into(),
            GeoNodeKind::SubdivideCurve { curve: "corner".into(), cuts: 4 },
        );
        cnodes.insert(
            "filled".into(),
            GeoNodeKind::FillCurve { curve: "filleted".into() },
        );
        let cgraph = GeometryNodeGraph {
            nodes: cnodes.clone(),
            output_node: "filled".into(),
        };
        assert!(!cgraph.evaluate_mesh(&BTreeMap::new()).unwrap().faces.is_empty());

        // Direct helper checks for trim/reverse/subdivide counts via Fillet output verts.
        let filleted = fillet_polyline(
            &[Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 0.0)],
            0.3,
        );
        assert!(filleted.len() > 3);
        assert!(!filleted.iter().any(|p| (p.x - 1.0).abs() < 1e-9 && p.y.abs() < 1e-9), "sharp corner cut away");
        let trimmed = trim_polyline(
            &[Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)],
            0.25,
            0.75,
        );
        assert_eq!(trimmed.len(), 2);
        assert!((trimmed[0].x - 0.5).abs() < 1e-9 && (trimmed[1].x - 1.5).abs() < 1e-9);
        let subdiv = subdivide_polyline(&[Vec3::ZERO, Vec3::X], 4);
        assert_eq!(subdiv.len(), 5);
    }

    #[test]
    fn set_ops_extrude_delete_points_and_primitives_work() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 1.0, sy: 1.0, sz: 1.0 });
        nodes.insert(
            "mat".into(),
            GeoNodeKind::SetMaterial { input: "cube".into(), material_index: 3 },
        );
        nodes.insert(
            "shade".into(),
            GeoNodeKind::SetShadeSmooth { input: "mat".into(), smooth: true },
        );
        nodes.insert(
            "idattr".into(),
            GeoNodeKind::SetId {
                input: "shade".into(),
                id_field: Box::new(FieldExpr::IslandIndex),
            },
        );
        nodes.insert(
            "extruded".into(),
            GeoNodeKind::ExtrudeMesh { input: "idattr".into(), offset: [0.0, 0.0, 0.5] },
        );
        let graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "extruded".into(),
        };
        let out = graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(out.faces.iter().all(|f| f.mat_id == 3));
        assert_eq!(out.smooth_angle_deg, Some(180.0));
        let z_span = out.verts.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max)
            - out.verts.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
        assert!(z_span > 1.4, "extrude +Z by 0.5 grows span: {z_span}");

        // Cylinder primitive: verts on radius 2, z in [0, 3].
        let mut cyl_nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        cyl_nodes.insert(
            "cyl".into(),
            GeoNodeKind::MeshPrimitiveCylinder { radius: 2.0, depth: 3.0, vertices: 8 },
        );
        let cyl_graph = GeometryNodeGraph {
            nodes: cyl_nodes,
            output_node: "cyl".into(),
        };
        let cyl = cyl_graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        for v in &cyl.verts {
            let r = (v.x * v.x + v.y * v.y).sqrt();
            assert!(r < 2.01 && v.z >= -1e-9 && v.z <= 3.0 + 1e-9, "v={v:?}");
        }

        // DeletePoints removes half the verts (selection by X>0 keeps x<=0 side... use Const via PosX field inverted).
        let mut del_nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        del_nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
        del_nodes.insert(
            "del".into(),
            GeoNodeKind::DeletePoints {
                input: "cube".into(),
                selection_field: Box::new(FieldExpr::PosX),
                invert: false,
            },
        );
        let del_graph = GeometryNodeGraph {
            nodes: del_nodes,
            output_node: "del".into(),
        };
        let kept = del_graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(kept.verts.iter().all(|v| v.x <= 0.0 + 1e-9), "only x<=0 verts survive PosX>0.5 selection delete");

        // PointsToVertices via MeshToPoints chain.
        let mut chain: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        chain.insert("cube".into(), GeoNodeKind::Cube { sx: 1.0, sy: 1.0, sz: 1.0 });
        chain.insert("pts".into(), GeoNodeKind::MeshToPoints { mesh: "cube".into() });
        chain.insert("verts".into(), GeoNodeKind::PointsToVertices { points: "pts".into() });
        let chain_graph = GeometryNodeGraph {
            nodes: chain,
            output_node: "verts".into(),
        };
        let verts_only = chain_graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!verts_only.verts.is_empty() && verts_only.faces.is_empty());
    }
}
