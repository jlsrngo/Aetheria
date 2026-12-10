//! Procedural Geometry Nodes DAG & Field Evaluator (`geometry::nodes`).
//!
//! Mirrors Blender's `source/blender/nodes/geometry` & `functions` field model on top of
//! [`crate::core::PolyMesh`]:
//! - Typed node sockets (`Mesh`, `Points`, `Curve`, `Instances`)
//! - Declarative per-point/vertex `FieldExpr` evaluator (`Position`, `Index`, `HashNoise`, `SinWave`, math ops)
//! - Deterministic evaluation with cycle rejection (`[CHECK]`) and instance realization (`RealizeInstances` / `JoinGeometry`).

use crate::core::boolean::{boolean_op, BoolOp};
use crate::core::deform::solidify_mesh;
use crate::core::math::Vec3;
use crate::core::ops::subsurf_catmull_clark_creased;
use crate::core::primitives::{make_box, make_sheet, make_sphere};
use crate::core::sweep::make_tapered_curve_sweep;
use crate::core::{Material, PolyMesh};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Context passed into [`FieldExpr::eval`] for every sample point / vertex.
#[derive(Debug, Clone, Copy)]
pub struct FieldContext {
    pub index: usize,
    pub count: usize,
    pub pos: Vec3,
    pub normal: Vec3,
    pub seed: u64,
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
                        })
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
                                })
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
}
