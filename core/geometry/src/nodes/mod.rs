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
        }
    }
}

/// Spline type of a curve (Blender `CurveType` subset, parity G33).
/// Codes match the `spline_type` curve attribute and [`FieldContext::spline_type_code`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CurveSplineType {
    #[default]
    Poly,
    Bezier,
    Nurbs,
}

impl CurveSplineType {
    pub fn code(&self) -> i64 {
        match self {
            Self::Poly => 0,
            Self::Bezier => 1,
            Self::Nurbs => 2,
        }
    }
    pub fn from_code(code: i64) -> Self {
        match code {
            1 => Self::Bezier,
            2 => Self::Nurbs,
            _ => Self::Poly,
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "poly" => Some(Self::Poly),
            "bezier" => Some(Self::Bezier),
            "nurbs" => Some(Self::Nurbs),
            _ => None,
        }
    }
}

/// Bezier handle type codes (Blender `BEZIER_HANDLE_*`: Free=0, Auto=1,
/// Vector=2, Align=3), used by the `handle_type_left/right` curve attributes.
pub fn curve_handle_type_code(name: &str) -> Option<i64> {
    match name.trim().to_ascii_lowercase().as_str() {
        "free" => Some(0),
        "auto" => Some(1),
        "vector" => Some(2),
        "align" => Some(3),
        _ => None,
    }
}

/// Curve topology maps backing the Blender curve-topology field nodes
/// (*Curve of Point*, *Points of Curve*, *Spline Parameter*, *Endpoint
/// Selection*), parity G33. Points are flattened in spline order.
#[derive(Debug, Clone)]
pub struct CurveTopology {
    /// Flattened point positions in spline order.
    pub positions: Vec<Vec3>,
    /// Point offsets per spline (`len == splines + 1`).
    pub spline_start: Vec<usize>,
    /// Spline index of every point.
    pub point_spline: Vec<usize>,
    /// Index of every point within its spline.
    pub point_index_in_spline: Vec<usize>,
    /// Polyline arc length of every spline.
    pub spline_lengths: Vec<f64>,
    /// Accumulated length before every spline.
    pub spline_length_start: Vec<f64>,
    /// Total arc length over all splines.
    pub total_length: f64,
    /// Distance from spline start to every point (arc length prefix).
    pub point_length_prefix: Vec<f64>,
    /// Centroid of every spline.
    pub spline_centroids: Vec<Vec3>,
    /// Spline type code per spline (0=Poly default).
    pub spline_type_codes: Vec<i64>,
    /// Left handle type code per point (0=Free default).
    pub handle_type_left: Vec<i64>,
    /// Right handle type code per point (0=Free default).
    pub handle_type_right: Vec<i64>,
}

impl CurveTopology {
    /// Topology for plain polyline splines (all Poly, Free handles).
    pub fn from_curves(curves: &[Vec<Vec3>]) -> Self {
        let n = curves.len();
        Self::with_types(
            curves,
            vec![CurveSplineType::Poly.code(); n],
            Vec::new(),
            Vec::new(),
        )
    }

    /// Topology with explicit per-spline types and per-point handle types
    /// (empty/short handle vecs pad with Free=0; short type vecs pad Poly).
    pub fn with_types(
        curves: &[Vec<Vec3>],
        spline_type_codes: Vec<i64>,
        handle_type_left: Vec<i64>,
        handle_type_right: Vec<i64>,
    ) -> Self {
        let total: usize = curves.iter().map(|c| c.len()).sum();
        let mut positions = Vec::with_capacity(total);
        let mut spline_start = vec![0usize];
        let mut point_spline = Vec::with_capacity(total);
        let mut point_index_in_spline = Vec::with_capacity(total);
        let mut point_length_prefix = Vec::with_capacity(total);
        let mut spline_lengths = Vec::with_capacity(curves.len());
        let mut spline_length_start = Vec::with_capacity(curves.len());
        let mut spline_centroids = Vec::with_capacity(curves.len());
        let mut acc = 0.0f64;
        for (si, spline) in curves.iter().enumerate() {
            spline_length_start.push(acc);
            let mut prefix = 0.0f64;
            for (pi, p) in spline.iter().enumerate() {
                if pi > 0 {
                    prefix += (*p - spline[pi - 1]).len();
                }
                positions.push(*p);
                point_spline.push(si);
                point_index_in_spline.push(pi);
                point_length_prefix.push(prefix);
            }
            spline_lengths.push(prefix);
            acc += prefix;
            let centroid = if spline.is_empty() {
                Vec3::ZERO
            } else {
                spline.iter().fold(Vec3::ZERO, |a, p| a + *p) * (1.0 / spline.len() as f64)
            };
            spline_centroids.push(centroid);
            spline_start.push(positions.len());
        }
        let mut spline_type_codes = spline_type_codes;
        spline_type_codes.resize(curves.len(), CurveSplineType::Poly.code());
        let mut handle_type_left = handle_type_left;
        handle_type_left.resize(total, 0);
        handle_type_left.truncate(total);
        let mut handle_type_right = handle_type_right;
        handle_type_right.resize(total, 0);
        handle_type_right.truncate(total);
        Self {
            positions,
            spline_start,
            point_spline,
            point_index_in_spline,
            spline_lengths,
            spline_length_start,
            total_length: acc,
            point_length_prefix,
            spline_centroids,
            spline_type_codes,
            handle_type_left,
            handle_type_right,
        }
    }

    pub fn spline_count(&self) -> usize {
        self.spline_lengths.len()
    }

    pub fn point_context(&self, global: usize, parent: &FieldContext) -> FieldContext {
        let spline = self.point_spline[global];
        FieldContext {
            index: global,
            count: self.positions.len(),
            pos: self.positions[global],
            normal: Vec3::Z,
            seed: parent.seed,
            id: global as i64,
            curve_topology: parent.curve_topology.clone(),
            spline_index: spline as i64,
            point_in_spline: self.point_index_in_spline[global] as i64,
            spline_point_count: self.spline_start[spline + 1] - self.spline_start[spline],
            spline_type_code: self.spline_type_codes[spline],
            ..Default::default()
        }
    }

    pub fn curve_context(&self, spline: usize, parent: &FieldContext) -> FieldContext {
        FieldContext {
            index: spline,
            count: self.spline_count(),
            pos: self.spline_centroids[spline],
            normal: Vec3::Z,
            seed: parent.seed,
            id: spline as i64,
            curve_topology: parent.curve_topology.clone(),
            spline_index: spline as i64,
            point_in_spline: -1,
            spline_point_count: self.spline_start[spline + 1] - self.spline_start[spline],
            spline_type_code: self.spline_type_codes[spline],
            ..Default::default()
        }
    }

    /// Picks a point of `spline` by sort index (negative wraps), optionally
    /// stable-sorted ascending by `weight` evaluated in the point domain.
    fn pick_point(
        &self,
        spline: usize,
        sort_index: i64,
        weight: Option<&FieldExpr>,
        parent: &FieldContext,
    ) -> f64 {
        if spline >= self.spline_count() {
            return 0.0;
        }
        let candidates: Vec<usize> =
            (self.spline_start[spline]..self.spline_start[spline + 1]).collect();
        if candidates.is_empty() {
            return 0.0;
        }
        let wrapped = sort_index.rem_euclid(candidates.len() as i64) as usize;
        if let Some(field) = weight {
            let weights: Vec<f64> = candidates
                .iter()
                .map(|&g| field.eval(&self.point_context(g, parent)))
                .collect();
            let mut order: Vec<usize> = (0..candidates.len()).collect();
            order.sort_by(|&x, &y| {
                weights[x]
                    .partial_cmp(&weights[y])
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            candidates[order[wrapped]] as f64
        } else {
            candidates[wrapped] as f64
        }
    }
}

fn curve_target_index(field: &Option<Box<FieldExpr>>, ctx: &FieldContext, fallback: f64) -> i64 {
    match field {
        Some(f) => f.eval(ctx).round() as i64,
        None => fallback.round() as i64,
    }
}

/// Mesh topology maps backing the Blender mesh-topology field nodes
/// (`Corners of Face/Edge/Vertex`, `Edges of Vertex`, `Face/Vertex of Corner`,
/// `Edges of Corner`, `Offset Corner in Face`), parity G31.
///
/// Corners are numbered globally in face order (all corners of face 0, then
/// face 1, ...), matching `AttributeDomain::FaceCorner` element order.
/// Out-of-range lookups return the documented defaults (`0` for picked
/// indices/totals, mirroring Blender's invalid-index behavior).
#[derive(Debug, Clone)]
pub struct MeshTopology {
    /// Undirected edge list (each undirected edge once, sorted endpoints).
    pub edges: Vec<(usize, usize)>,
    /// Face index of every corner.
    pub corner_face: Vec<usize>,
    /// Index of every corner within its face.
    pub corner_in_face: Vec<usize>,
    /// Vertex index of every corner.
    pub corner_vertex: Vec<usize>,
    /// Edge after every corner in its face (`-1` when the corner has no edge).
    pub corner_next_edge: Vec<i64>,
    /// Edge before every corner in its face (`-1` when none).
    pub corner_prev_edge: Vec<i64>,
    /// Corner offsets per face (`len == faces + 1`).
    pub face_corner_start: Vec<usize>,
    /// Global corner indices touching each vertex, in corner order.
    pub vert_corners: Vec<Vec<usize>>,
    /// Edge indices incident to each vertex, ascending.
    pub vert_edges: Vec<Vec<usize>>,
    /// Global corner indices on each edge, in corner (face winding) order.
    pub edge_corners: Vec<Vec<usize>>,
    verts: Vec<Vec3>,
    normals: Vec<Vec3>,
    face_areas: Vec<f64>,
    face_planar: Vec<bool>,
    face_materials: Vec<i64>,
    corner_uvs: Vec<[f64; 2]>,
    edge_angles_deg: Vec<f64>,
    edge_face_count: Vec<usize>,
    vert_boundary: Vec<bool>,
    face_boundary: Vec<bool>,
    edge_boundary: Vec<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TopologyPickKind {
    Corner,
    Edge,
}

impl MeshTopology {
    /// Builds all topology maps from a mesh in one pass over its faces.
    pub fn from_mesh(mesh: &PolyMesh) -> Self {
        let edges = crate::core::attributes::mesh_edge_list(mesh);
        let mut edge_index: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        for (ei, e) in edges.iter().enumerate() {
            edge_index.insert(*e, ei);
        }
        let total_corners: usize = mesh.faces.iter().map(|f| f.verts.len()).sum();
        let mut corner_face = Vec::with_capacity(total_corners);
        let mut corner_in_face = Vec::with_capacity(total_corners);
        let mut corner_vertex = Vec::with_capacity(total_corners);
        let mut corner_next_edge = Vec::with_capacity(total_corners);
        let mut corner_prev_edge = Vec::with_capacity(total_corners);
        let mut corner_uvs = Vec::with_capacity(total_corners);
        let mut face_corner_start = vec![0usize];
        let mut vert_corners: Vec<Vec<usize>> = vec![Vec::new(); mesh.verts.len()];
        let mut edge_corners: Vec<Vec<usize>> = vec![Vec::new(); edges.len()];
        let mut edge_face_count = vec![0usize; edges.len()];
        let mut edge_faces: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut face_areas = Vec::with_capacity(mesh.faces.len());
        let mut face_planar = Vec::with_capacity(mesh.faces.len());
        let mut face_materials = Vec::with_capacity(mesh.faces.len());
        let mut face_normals = Vec::with_capacity(mesh.faces.len());
        for (fi, face) in mesh.faces.iter().enumerate() {
            let (centroid, normal) = face_centroid_normal(mesh, fi);
            face_normals.push(normal);
            face_areas.push(geometry_set_ops::face_area_of(mesh, fi));
            face_planar.push(geometry_set_ops::face_is_planar(mesh, fi, centroid, normal));
            face_materials.push(face.mat_id as i64);
            let m = face.verts.len();
            for (ci, &vi) in face.verts.iter().enumerate() {
                let corner = corner_face.len();
                corner_face.push(fi);
                corner_in_face.push(ci);
                corner_vertex.push(vi);
                if vi < vert_corners.len() {
                    vert_corners[vi].push(corner);
                }
                let uv_c = face.uvs.get(ci).copied().unwrap_or([0.0, 0.0]);
                corner_uvs.push([uv_c[0] as f64, uv_c[1] as f64]);
                let next_v = face.verts[(ci + 1) % m];
                let prev_v = face.verts[(ci + m - 1) % m];
                let next_key = if vi < next_v { (vi, next_v) } else { (next_v, vi) };
                let prev_key = if prev_v < vi { (prev_v, vi) } else { (vi, prev_v) };
                let next_ei = if vi == next_v {
                    None
                } else {
                    edge_index.get(&next_key).copied()
                };
                let prev_ei = if prev_v == vi {
                    None
                } else {
                    edge_index.get(&prev_key).copied()
                };
                corner_next_edge.push(next_ei.map(|e| e as i64).unwrap_or(-1));
                corner_prev_edge.push(prev_ei.map(|e| e as i64).unwrap_or(-1));
                if let Some(ei) = next_ei {
                    edge_corners[ei].push(corner);
                    edge_face_count[ei] += 1;
                    edge_faces.entry(ei).or_default().push(fi);
                }
            }
            face_corner_start.push(corner_face.len());
        }
        let mut vert_edges: Vec<Vec<usize>> = vec![Vec::new(); mesh.verts.len()];
        for (ei, &(a, b)) in edges.iter().enumerate() {
            if a < vert_edges.len() {
                vert_edges[a].push(ei);
            }
            if b < vert_edges.len() {
                vert_edges[b].push(ei);
            }
        }
        let edge_boundary: Vec<bool> = edge_face_count.iter().map(|&c| c == 1).collect();
        let mut vert_boundary = vec![false; mesh.verts.len()];
        for (ei, &(a, b)) in edges.iter().enumerate() {
            if edge_boundary[ei] {
                if a < vert_boundary.len() {
                    vert_boundary[a] = true;
                }
                if b < vert_boundary.len() {
                    vert_boundary[b] = true;
                }
            }
        }
        let face_boundary: Vec<bool> = (0..mesh.faces.len())
            .map(|fi| {
                let (s, e) = (face_corner_start[fi], face_corner_start[fi + 1]);
                (s..e).any(|c| {
                    corner_next_edge[c] >= 0 && edge_boundary[corner_next_edge[c] as usize]
                })
            })
            .collect();
        let edge_angles_deg: Vec<f64> = edges
            .iter()
            .enumerate()
            .map(|(ei, _)| {
                let faces = edge_faces.get(&ei);
                match faces {
                    Some(fs) if fs.len() >= 2 => face_normals[fs[0]]
                        .dot(face_normals[fs[1]])
                        .clamp(-1.0, 1.0)
                        .acos()
                        .to_degrees(),
                    _ => 0.0,
                }
            })
            .collect();
        Self {
            edges,
            corner_face,
            corner_in_face,
            corner_vertex,
            corner_next_edge,
            corner_prev_edge,
            face_corner_start,
            vert_corners,
            vert_edges,
            edge_corners,
            verts: mesh.verts.clone(),
            normals: vertex_normals(mesh),
            face_areas,
            face_planar,
            face_materials,
            corner_uvs,
            edge_angles_deg,
            edge_face_count,
            vert_boundary,
            face_boundary,
            edge_boundary,
        }
    }

    pub fn total_corners(&self) -> usize {
        self.corner_face.len()
    }

    fn corner_context(&self, corner: usize, parent: &FieldContext) -> FieldContext {
        let vi = self.corner_vertex[corner];
        let fi = self.corner_face[corner];
        FieldContext {
            index: corner,
            count: self.total_corners(),
            pos: self.verts.get(vi).copied().unwrap_or(Vec3::ZERO),
            normal: self.normals.get(vi).copied().unwrap_or(Vec3::Z),
            seed: parent.seed,
            face_area: self.face_areas.get(fi).copied().unwrap_or(0.0),
            is_planar: self.face_planar.get(fi).copied().unwrap_or(false),
            material_index: self.face_materials.get(fi).copied().unwrap_or(0),
            corner_index: corner as i64,
            uv: self.corner_uvs.get(corner).copied().unwrap_or([0.0, 0.0]),
            neighbor_count: self.vert_edges.get(vi).map(|v| v.len()).unwrap_or(0) as f64,
            is_boundary: self.vert_boundary.get(vi).copied().unwrap_or(false)
                || self.face_boundary.get(fi).copied().unwrap_or(false),
            topology: parent.topology.clone(),
            ..Default::default()
        }
    }

    fn edge_context(&self, edge: usize, parent: &FieldContext) -> FieldContext {
        let (a, b) = self.edges[edge];
        FieldContext {
            index: edge,
            count: self.edges.len(),
            pos: (self.verts.get(a).copied().unwrap_or(Vec3::ZERO)
                + self.verts.get(b).copied().unwrap_or(Vec3::ZERO))
                * 0.5,
            normal: (self.normals.get(a).copied().unwrap_or(Vec3::Z)
                + self.normals.get(b).copied().unwrap_or(Vec3::Z))
                * 0.5,
            seed: parent.seed,
            edge_angle_deg: self.edge_angles_deg.get(edge).copied().unwrap_or(0.0),
            neighbor_count: self.edge_face_count.get(edge).copied().unwrap_or(0) as f64,
            is_boundary: self.edge_boundary.get(edge).copied().unwrap_or(false),
            topology: parent.topology.clone(),
            ..Default::default()
        }
    }

    /// Picks `candidates[sort_index]` (negative indices wrap), optionally
    /// stable-sorted ascending by `weight` evaluated in the candidate domain.
    fn pick(
        &self,
        candidates: &[usize],
        sort_index: i64,
        weight: Option<&FieldExpr>,
        parent: &FieldContext,
        kind: TopologyPickKind,
    ) -> Option<usize> {
        if candidates.is_empty() {
            return None;
        }
        let wrapped = sort_index.rem_euclid(candidates.len() as i64) as usize;
        if let Some(field) = weight {
            let weights: Vec<f64> = candidates
                .iter()
                .map(|&cand| match kind {
                    TopologyPickKind::Corner => field.eval(&self.corner_context(cand, parent)),
                    TopologyPickKind::Edge => field.eval(&self.edge_context(cand, parent)),
                })
                .collect();
            let mut order: Vec<usize> = (0..candidates.len()).collect();
            order.sort_by(|&x, &y| {
                weights[x]
                    .partial_cmp(&weights[y])
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            Some(candidates[order[wrapped]])
        } else {
            Some(candidates[wrapped])
        }
    }

    fn pick_corner(
        &self,
        candidates: &[usize],
        sort_index: i64,
        weight: Option<&FieldExpr>,
        parent: &FieldContext,
    ) -> f64 {
        self.pick(candidates, sort_index, weight, parent, TopologyPickKind::Corner)
            .map(|c| c as f64)
            .unwrap_or(0.0)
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

/// Quaternion `[w, x, y, z]` helpers (Blender rotation fields, parity G32).
/// Multiplication `a ⊗ b` applies `b` first, then `a` (Hamilton convention).
fn quat_normalize(q: [f64; 4]) -> [f64; 4] {
    let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if len > 1e-15 {
        [q[0] / len, q[1] / len, q[2] / len, q[3] / len]
    } else {
        [1.0, 0.0, 0.0, 0.0]
    }
}

fn quat_mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (aw, ax, ay, az) = (a[0], a[1], a[2], a[3]);
    let (bw, bx, by, bz) = (b[0], b[1], b[2], b[3]);
    [
        aw * bw - ax * bx - ay * by - az * bz,
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
    ]
}

fn quat_from_axis_angle(axis: Vec3, angle: f64) -> [f64; 4] {
    let n = axis.normalized();
    if n.len() <= 1e-15 {
        return [1.0, 0.0, 0.0, 0.0];
    }
    let half = angle * 0.5;
    let (s, c) = half.sin_cos();
    quat_normalize([c, n.x * s, n.y * s, n.z * s])
}

/// Euler XYZ (radians) to quaternion, matching Blender `EulerXYZ`:
/// `R = Rz·Ry·Rx`, i.e. `q = qz ⊗ qy ⊗ qx`.
fn quat_from_euler_xyz(e: Vec3) -> [f64; 4] {
    let qx = quat_from_axis_angle(Vec3::X, e.x);
    let qy = quat_from_axis_angle(Vec3::Y, e.y);
    let qz = quat_from_axis_angle(Vec3::Z, e.z);
    quat_normalize(quat_mul(qz, quat_mul(qy, qx)))
}

/// Quaternion to Euler XYZ (radians), inverse of [`quat_from_euler_xyz`].
/// Gimbal-lock cases pin `z = 0` (documented simplification).
fn quat_to_euler_xyz(q_in: [f64; 4]) -> Vec3 {
    let [w, x, y, z] = quat_normalize(q_in);
    // Rotation matrix entries for R = Rz·Ry·Rx: m[2][0] = -sin(y).
    let m20 = 2.0 * (x * z - w * y);
    let ey = (-m20).clamp(-1.0, 1.0).asin();
    let cy = ey.cos();
    let (ex, ez) = if cy.abs() > 1e-8 {
        let ex = (2.0 * (y * z + w * x)).atan2(1.0 - 2.0 * (x * x + y * y));
        let ez = (2.0 * (x * y + w * z)).atan2(1.0 - 2.0 * (y * y + z * z));
        (ex, ez)
    } else {
        // sin(y) = ±1: only (x ∓ z) is observable; pin z = 0.
        let ex = (2.0 * (y * z + w * x)).atan2(1.0 - 2.0 * (x * x + y * y));
        (ex, 0.0)
    };
    Vec3::new(ex, ey, ez)
}

fn quat_rotate_vec(q_in: [f64; 4], v: Vec3) -> Vec3 {
    let q = quat_normalize(q_in);
    let qv = Vec3::new(q[1], q[2], q[3]);
    let t = qv.cross(v) * 2.0;
    v + t * q[0] + qv.cross(t)
}

/// Composable vector field expression (Blender Vector socket fields:
/// Combine XYZ, Separate Vector inputs, Vector Math subset), parity G32.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum VectorFieldExpr {
    ConstVec { value: [f64; 3] },
    /// Current element position.
    Position,
    /// Current element normal.
    Normal,
    /// Vector from three scalar fields (Blender Combine XYZ / Combine Vector).
    CombineXYZ {
        x: Box<FieldExpr>,
        y: Box<FieldExpr>,
        z: Box<FieldExpr>,
    },
    AddVec {
        a: Box<VectorFieldExpr>,
        b: Box<VectorFieldExpr>,
    },
    SubVec {
        a: Box<VectorFieldExpr>,
        b: Box<VectorFieldExpr>,
    },
    ScaleVec {
        inner: Box<VectorFieldExpr>,
        factor: Box<FieldExpr>,
    },
    NegVec { inner: Box<VectorFieldExpr> },
    CrossVec {
        a: Box<VectorFieldExpr>,
        b: Box<VectorFieldExpr>,
    },
    /// Unit-length copy; the zero vector stays zero (Blender Normalize).
    NormalizeVec { inner: Box<VectorFieldExpr> },
    MixVec {
        a: Box<VectorFieldExpr>,
        b: Box<VectorFieldExpr>,
        factor: Box<FieldExpr>,
    },
    /// Color as vector: RGB channels, alpha dropped (Blender socket conversion).
    FromColor { inner: Box<ColorFieldExpr> },
    /// Euler XYZ triple of a rotation field.
    RotationToEuler { inner: Box<RotationFieldExpr> },
    /// Vector rotated by a rotation field (Blender Rotate Vector).
    RotateByRotation {
        vector: Box<VectorFieldExpr>,
        rotation: Box<RotationFieldExpr>,
    },
}

impl VectorFieldExpr {
    pub fn eval_vec(&self, ctx: &FieldContext) -> Vec3 {
        match self {
            Self::ConstVec { value } => Vec3::new(value[0], value[1], value[2]),
            Self::Position => ctx.pos,
            Self::Normal => ctx.normal,
            Self::CombineXYZ { x, y, z } => Vec3::new(x.eval(ctx), y.eval(ctx), z.eval(ctx)),
            Self::AddVec { a, b } => a.eval_vec(ctx) + b.eval_vec(ctx),
            Self::SubVec { a, b } => a.eval_vec(ctx) - b.eval_vec(ctx),
            Self::ScaleVec { inner, factor } => inner.eval_vec(ctx) * factor.eval(ctx),
            Self::NegVec { inner } => -inner.eval_vec(ctx),
            Self::CrossVec { a, b } => a.eval_vec(ctx).cross(b.eval_vec(ctx)),
            Self::NormalizeVec { inner } => inner.eval_vec(ctx).normalized(),
            Self::MixVec { a, b, factor } => {
                let t = factor.eval(ctx).clamp(0.0, 1.0);
                a.eval_vec(ctx) * (1.0 - t) + b.eval_vec(ctx) * t
            }
            Self::FromColor { inner } => {
                let c = inner.eval_color(ctx);
                Vec3::new(c[0], c[1], c[2])
            }
            Self::RotationToEuler { inner } => quat_to_euler_xyz(inner.eval_rotation(ctx)),
            Self::RotateByRotation { vector, rotation } => {
                quat_rotate_vec(rotation.eval_rotation(ctx), vector.eval_vec(ctx))
            }
        }
    }
}

/// Composable color field expression (Blender Color socket fields), parity G32.
/// Colors are `[r, g, b, a]` and are stored unclamped (HDR allowed), matching
/// Blender float colors; only mix factors clamp to `[0, 1]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ColorFieldExpr {
    ConstColor { value: [f64; 4] },
    /// Color from four scalar fields (Blender Combine Color, RGB mode).
    CombineColor {
        r: Box<FieldExpr>,
        g: Box<FieldExpr>,
        b: Box<FieldExpr>,
        a: Box<FieldExpr>,
    },
    /// Vector as color: RGB = XYZ, alpha = 1 (Blender socket conversion).
    FromVector { inner: Box<VectorFieldExpr> },
    MixColor {
        a: Box<ColorFieldExpr>,
        b: Box<ColorFieldExpr>,
        factor: Box<FieldExpr>,
    },
}

impl ColorFieldExpr {
    pub fn eval_color(&self, ctx: &FieldContext) -> [f64; 4] {
        match self {
            Self::ConstColor { value } => *value,
            Self::CombineColor { r, g, b, a } => {
                [r.eval(ctx), g.eval(ctx), b.eval(ctx), a.eval(ctx)]
            }
            Self::FromVector { inner } => {
                let v = inner.eval_vec(ctx);
                [v.x, v.y, v.z, 1.0]
            }
            Self::MixColor { a, b, factor } => {
                let t = factor.eval(ctx).clamp(0.0, 1.0);
                let ca = a.eval_color(ctx);
                let cb = b.eval_color(ctx);
                [
                    ca[0] * (1.0 - t) + cb[0] * t,
                    ca[1] * (1.0 - t) + cb[1] * t,
                    ca[2] * (1.0 - t) + cb[2] * t,
                    ca[3] * (1.0 - t) + cb[3] * t,
                ]
            }
        }
    }
}

/// Composable rotation field expression (Blender Rotation socket = unit
/// quaternion `[w, x, y, z]`), parity G32. Every evaluation normalizes;
/// the zero quaternion evaluates to identity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum RotationFieldExpr {
    ConstRotation { value: [f64; 4] },
    /// Euler XYZ in radians to rotation (Blender Combine Rotation / Euler to Rotation).
    EulerToRotation { euler: Box<VectorFieldExpr> },
    /// Axis-angle to rotation (Blender Axis Angle to Rotation); angle in radians.
    AxisAngleToRotation {
        axis: Box<VectorFieldExpr>,
        angle: Box<FieldExpr>,
    },
    /// Quaternion product `a ⊗ b` (applies `b` first, then `a`).
    MulRotation {
        a: Box<RotationFieldExpr>,
        b: Box<RotationFieldExpr>,
    },
    /// Inverse rotation (Blender Invert Rotation).
    InvertRotation { inner: Box<RotationFieldExpr> },
}

impl RotationFieldExpr {
    pub fn eval_rotation(&self, ctx: &FieldContext) -> [f64; 4] {
        match self {
            Self::ConstRotation { value } => quat_normalize(*value),
            Self::EulerToRotation { euler } => quat_from_euler_xyz(euler.eval_vec(ctx)),
            Self::AxisAngleToRotation { axis, angle } => {
                quat_from_axis_angle(axis.eval_vec(ctx), angle.eval(ctx))
            }
            Self::MulRotation { a, b } => {
                quat_normalize(quat_mul(a.eval_rotation(ctx), b.eval_rotation(ctx)))
            }
            Self::InvertRotation { inner } => {
                let q = inner.eval_rotation(ctx);
                [q[0], -q[1], -q[2], -q[3]]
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
    /// Scalar field reduction result (Field Average/Min/Max nodes).
    Float(f64),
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

/// Reads an Int curve attribute as codes (Single broadcasts; missing/wrong
/// storage yields `default` everywhere), used for handle-type attributes.
fn curve_int_attribute(
    attributes: &GeometryAttributes,
    name: &str,
    expected: usize,
    default: i64,
) -> Vec<i64> {
    match attributes.get(name).map(|a| &a.storage) {
        Some(AttributeStorage::Int(v)) if v.len() == expected => v.clone(),
        Some(AttributeStorage::Single(inner)) => match &**inner {
            AttributeStorage::Int(v) => vec![v.first().copied().unwrap_or(default); expected],
            _ => vec![default; expected],
        },
        _ => vec![default; expected],
    }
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
    /// Renames a named attribute (Blender Rename Attribute).
    RenameAttribute {
        input: String,
        old_name: String,
        new_name: String,
    },
    /// Removes a named attribute (Blender Remove Attribute).
    RemoveAttribute { input: String, name: String },
    /// Laplacian-blurs a point Float attribute over mesh neighbors (Blender Blur Attribute).
    BlurAttribute {
        input: String,
        name: String,
        iterations: usize,
    },
    /// Interpolates a named attribute to another domain (Blender Evaluate on Domain).
    EvaluateOnDomain {
        input: String,
        attribute: String,
        domain: String,
    },
    /// Transfers a named attribute from a source graph input (Blender Transfer Attributes).
    TransferAttributeNode {
        input: String,
        source: String,
        attribute: String,
    },
    /// Gathers a Float attribute by per-element index field (Blender Sample Index).
    SampleIndexAttribute {
        input: String,
        source_attribute: String,
        dest_attribute: String,
        index_field: Box<FieldExpr>,
    },
    /// Evaluates a field on the same mesh at per-element indices and stores the
    /// result (Blender Evaluate at Index, materialized as an attribute).
    EvaluateAtIndex {
        input: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        index_field: Box<FieldExpr>,
        value_field: Box<FieldExpr>,
        #[serde(default)]
        clamp: bool,
    },
    /// Evaluates a field on a separate source geometry at per-element indices
    /// and stores the result on the destination (Blender Sample Index).
    SampleIndex {
        input: String,
        geometry: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        index_field: Box<FieldExpr>,
        value_field: Box<FieldExpr>,
        #[serde(default)]
        clamp: bool,
    },
    /// Stores a vector field as a Float3 named attribute (Blender Store Named Attribute, vector).
    StoreVectorAttribute {
        input: String,
        name: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        value_field: Box<VectorFieldExpr>,
    },
    /// Stores a color field as a Color named attribute (Blender Store Named Attribute, color).
    StoreColorAttribute {
        input: String,
        name: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        value_field: Box<ColorFieldExpr>,
    },
    /// Stores a rotation field as a Quaternion named attribute (Blender Store Named Attribute, rotation).
    StoreRotationAttribute {
        input: String,
        name: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        value_field: Box<RotationFieldExpr>,
    },
    /// Displaces vertices by a vector field (Blender Set Position vector offset).
    SetPositionVector {
        input: String,
        offset_field: Box<VectorFieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Stores a vector field's X/Y/Z components as three Float attributes
    /// (Blender Separate Vector; a Scale socket field separates identically).
    SeparateVector {
        input: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        vector_field: Box<VectorFieldExpr>,
        dest_x: String,
        dest_y: String,
        dest_z: String,
    },
    /// Stores a vector built from three scalar fields as Float3
    /// (Blender Combine Vector / Combine XYZ; scale likewise).
    CombineVector {
        input: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        x_field: Box<FieldExpr>,
        y_field: Box<FieldExpr>,
        z_field: Box<FieldExpr>,
    },
    /// Alias shape of SeparateVector for scale fields (Blender scales are Vector sockets).
    SeparateScale {
        input: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        vector_field: Box<VectorFieldExpr>,
        dest_x: String,
        dest_y: String,
        dest_z: String,
    },
    /// Alias shape of CombineVector for scale fields.
    CombineScale {
        input: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        x_field: Box<FieldExpr>,
        y_field: Box<FieldExpr>,
        z_field: Box<FieldExpr>,
    },
    /// Stores a color field's RGBA channels as four Float attributes
    /// (Blender Separate Color; `mode` accepts only `"rgb"` — HSV/HSL are
    /// rejected with `[CHECK]` in this batch, documented simplification).
    SeparateColor {
        input: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        color_field: Box<ColorFieldExpr>,
        dest_r: String,
        dest_g: String,
        dest_b: String,
        dest_a: String,
        #[serde(default = "default_color_mode_rgb")]
        mode: String,
    },
    /// Stores a color built from scalar fields as Color
    /// (Blender Combine Color, RGB mode; alpha defaults to 1 when omitted).
    CombineColor {
        input: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        red_field: Box<FieldExpr>,
        green_field: Box<FieldExpr>,
        blue_field: Box<FieldExpr>,
        #[serde(default)]
        alpha_field: Option<Box<FieldExpr>>,
    },
    /// Stores a rotation field's Euler XYZ components (radians) as three
    /// Float attributes (Blender Separate Rotation).
    SeparateRotation {
        input: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        rotation_field: Box<RotationFieldExpr>,
        dest_x: String,
        dest_y: String,
        dest_z: String,
    },
    /// Stores a rotation built from Euler XYZ scalar fields (radians) as
    /// Quaternion (Blender Combine Rotation).
    CombineRotation {
        input: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        x_field: Box<FieldExpr>,
        y_field: Box<FieldExpr>,
        z_field: Box<FieldExpr>,
    },
    /// Stores a scalar field as a curve attribute (Blender Store Named Attribute
    /// on curves; `domain`: "point" or "curve"), parity G33.
    StoreCurveAttribute {
        curve: String,
        name: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        value_field: Box<FieldExpr>,
    },
    /// Sets per-point handle types ("free"/"auto"/"vector"/"align") for the
    /// left/right/both handles of selected points (Blender Set Curve Handle Type).
    SetCurveHandleType {
        curve: String,
        handle_type: String,
        #[serde(default = "default_handle_mode_both")]
        mode: String,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Sets left or right handle positions from a vector field plus optional
    /// offset for selected points (Blender Set Curve Handles).
    SetCurveHandles {
        curve: String,
        mode: String,
        position_field: Box<VectorFieldExpr>,
        #[serde(default)]
        offset_field: Option<Box<VectorFieldExpr>>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Sets the spline type ("poly"/"bezier"/"nurbs") of the curve
    /// (Blender Spline Type node; single-spline selection in the curve domain).
    SetCurveSplineType {
        curve: String,
        spline_type: String,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Converts a curve into a single-stroke Grease Pencil (Blender Curves to Grease Pencil).
    CurvesToGreasePencil { curve: String },
    /// Converts one GP stroke (`stroke_index`, default first) into a curve
    /// polyline (Blender Grease Pencil to Curves, single-stroke boundary).
    GreasePencilToCurves {
        grease_pencil: String,
        #[serde(default)]
        stroke_index: usize,
    },
    /// Sets GP stroke point colors (mode "stroke", per-point color/opacity
    /// fields) or fill color/opacity per stroke (mode "fill")
    /// (Blender Set Grease Pencil Color).
    SetGreasePencilColor {
        grease_pencil: String,
        #[serde(default = "default_gp_color_mode_stroke")]
        mode: String,
        color_field: Box<ColorFieldExpr>,
        #[serde(default)]
        opacity_field: Option<Box<FieldExpr>>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Sets per-stroke opacity from a field evaluated per stroke
    /// (Blender Set Grease Pencil Opacity equivalent).
    SetGreasePencilOpacity {
        grease_pencil: String,
        opacity_field: Box<FieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Sets per-point softness from a point-domain field
    /// (Blender Set Grease Pencil Softness).
    SetGreasePencilSoftness {
        grease_pencil: String,
        softness_field: Box<FieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Sets GP depth order: "layers_2d" (default order) or "location_3d"
    /// (Blender Set Grease Pencil Depth Mode).
    SetGreasePencilDepthMode {
        grease_pencil: String,
        mode: String,
    },
    /// Mean of a field over mesh points (Blender Field Average equivalent).
    FieldAverage { input: String, field: Box<FieldExpr> },
    /// Minimum of a field over mesh points.
    FieldMin { input: String, field: Box<FieldExpr> },
    /// Maximum of a field over mesh points.
    FieldMax { input: String, field: Box<FieldExpr> },
    /// Quadratic Bézier segment curve (Blender Curve Primitive Quadratic Bezier).
    CurvePrimitiveQuadraticBezier {
        start: [f64; 3],
        handle: [f64; 3],
        end: [f64; 3],
        resolution: usize,
    },
    /// Icosphere primitive (Blender Mesh Primitive Ico Sphere).
    MeshPrimitiveIcoSphere {
        radius: f64,
        subdivisions: usize,
    },
    /// Disc primitive: center fan mesh (Blender Mesh Primitive Circle).
    MeshPrimitiveCircle { radius: f64, vertices: usize },
    /// Single-edge line primitive (Blender Mesh Primitive Line).
    MeshPrimitiveLine {
        start: [f64; 3],
        end: [f64; 3],
    },
    /// Regular grid of points inside a mesh volume (Blender Distribute Points in Grid).
    DistributePointsInGrid {
        mesh: String,
        grid_resolution: [usize; 3],
    },
    /// Random points inside a mesh volume (Blender Distribute Points in Volume).
    DistributePointsInVolume {
        mesh: String,
        count: usize,
        seed: u64,
    },
    /// Connects point samples into a polyline curve (Blender Points to Curves).
    PointsToCurves { points: String },
    /// Extracts the longest boundary loop of a mesh as a curve (Blender Mesh to Curve).
    MeshToCurve { mesh: String },
    /// Wraps geometry as a single instance at the origin (Blender Geometry to Instance).
    GeometryToInstance { geometry: String },
    /// Voxelizes a mesh interior into a density volume (Blender Mesh to Volume).
    MeshToVolume { mesh: String, voxel_size: f64 },
    /// Extracts a mesh from a volume density threshold (Blender Volume to Mesh).
    VolumeToMesh { volume: String, threshold: f64 },
    /// Splats point samples into a density volume (Blender Points to Volume).
    PointsToVolume { points: String, voxel_size: f64 },
    /// Density volume of an analytic sphere SDF (Blender SDF Grid primitive equivalent).
    SdfSphereVolume {
        center: [f64; 3],
        radius: f64,
        voxel_size: f64,
        #[serde(default = "default_sdf_padding")]
        padding: f64,
    },
    /// Density volume of an analytic box SDF (Blender SDF Grid primitive equivalent).
    SdfBoxVolume {
        min: [f64; 3],
        max: [f64; 3],
        voxel_size: f64,
        #[serde(default = "default_sdf_padding")]
        padding: f64,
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
fn default_sdf_padding() -> f64 {
    0.5
}
fn default_true_bool() -> bool {
    true
}
fn default_rough() -> f32 {
    0.55
}
fn default_point_domain() -> String {
    "point".to_string()
}
fn default_color_mode_rgb() -> String {
    "rgb".to_string()
}
fn default_handle_mode_both() -> String {
    "both".to_string()
}
fn default_gp_color_mode_stroke() -> String {
    "stroke".to_string()
}

pub mod geometry_set_ops;

pub use geometry_set_ops::{
    delete_geometry_faces, distribute_points_on_faces_to_pointcloud, evaluate_at_index,
    evaluate_color_on_domain, evaluate_on_domain, evaluate_rotation_on_domain,
    evaluate_vector_on_domain, sample_index, set_position_on_mesh, store_named_attribute,
    transfer_attribute,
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

pub(super) struct NeighborInfo {
    pub vert_counts: Vec<usize>,
    pub vert_boundary: Vec<bool>,
    pub face_counts: Vec<usize>,
    pub face_boundary: Vec<bool>,
    pub edge_boundary: Vec<bool>,
    pub edge_counts: Vec<usize>,
}

pub(super) fn compute_neighbor_info(mesh: &PolyMesh) -> NeighborInfo {
    let mut vert_neighbors: Vec<std::collections::BTreeSet<usize>> =
        vec![std::collections::BTreeSet::new(); mesh.verts.len()];
    let mut edge_faces: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    let mut face_neighbors: Vec<std::collections::BTreeSet<usize>> =
        vec![std::collections::BTreeSet::new(); mesh.faces.len()];
    for (fi, face) in mesh.faces.iter().enumerate() {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a != b && a < vert_neighbors.len() && b < vert_neighbors.len() {
                vert_neighbors[a].insert(b);
                vert_neighbors[b].insert(a);
            }
            let key = if a < b { (a, b) } else { (b, a) };
            edge_faces.entry(key).or_default().push(fi);
        }
    }
    let mut vert_boundary = vec![false; mesh.verts.len()];
    let mut edge_boundary_map: BTreeMap<(usize, usize), bool> = BTreeMap::new();
    for ((a, b), faces) in &edge_faces {
        let boundary = faces.len() == 1;
        edge_boundary_map.insert((*a, *b), boundary);
        if boundary {
            vert_boundary[*a] = true;
            vert_boundary[*b] = true;
        }
    }
    for faces in edge_faces.values() {
        if faces.len() >= 2 {
            for &f in faces {
                for &g in faces {
                    if f != g {
                        face_neighbors[f].insert(g);
                    }
                }
            }
        }
    }
    let edges = crate::core::attributes::mesh_edge_list(mesh);
    let edge_boundary = edges.iter().map(|e| edge_boundary_map.get(e).copied().unwrap_or(false)).collect();
    let edge_counts = edges
        .iter()
        .map(|e| edge_faces.get(e).map(|f| f.len()).unwrap_or(0))
        .collect();
    NeighborInfo {
        vert_counts: vert_neighbors.iter().map(|s| s.len()).collect(),
        vert_boundary,
        face_counts: face_neighbors.iter().map(|s| s.len()).collect(),
        face_boundary: mesh
            .faces
            .iter()
            .enumerate()
            .map(|(fi, face)| {
                let m = face.verts.len();
                (0..m).any(|i| {
                    let a = face.verts[i];
                    let b = face.verts[(i + 1) % m];
                    let key = if a < b { (a, b) } else { (b, a) };
                    edge_boundary_map.get(&key).copied().unwrap_or(false)
                })
            })
            .collect(),
        edge_boundary,
        edge_counts,
    }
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

fn icosphere_mesh(radius: f64, subdivisions: usize) -> PolyMesh {
    let t = (1.0 + 5.0f64.sqrt()) * 0.5;
    let mut verts: Vec<Vec3> = [
        (-1.0, t, 0.0),
        (1.0, t, 0.0),
        (-1.0, -t, 0.0),
        (1.0, -t, 0.0),
        (0.0, -1.0, t),
        (0.0, 1.0, t),
        (0.0, -1.0, -t),
        (0.0, 1.0, -t),
        (t, 0.0, -1.0),
        (t, 0.0, 1.0),
        (-t, 0.0, -1.0),
        (-t, 0.0, 1.0),
    ]
    .iter()
    .map(|&(x, y, z)| Vec3::new(x, y, z).normalized() * radius)
    .collect();
    let mut faces: Vec<[usize; 3]> = vec![
        [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11],
        [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
        [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9],
        [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
    ];
    for _ in 0..subdivisions.min(5) {
        let mut cache: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut midpoint = |a: usize, b: usize, verts: &mut Vec<Vec3>| -> usize {
            let key = if a < b { (a, b) } else { (b, a) };
            if let Some(&idx) = cache.get(&key) {
                return idx;
            }
            let mid = ((verts[a] + verts[b]) * 0.5).normalized() * radius;
            verts.push(mid);
            let idx = verts.len() - 1;
            cache.insert(key, idx);
            idx
        };
        let mut next_faces: Vec<[usize; 3]> = Vec::with_capacity(faces.len() * 4);
        for [a, b, c] in faces.iter().copied() {
            let ab = midpoint(a, b, &mut verts);
            let bc = midpoint(b, c, &mut verts);
            let ca = midpoint(c, a, &mut verts);
            next_faces.push([a, ab, ca]);
            next_faces.push([b, bc, ab]);
            next_faces.push([c, ca, bc]);
            next_faces.push([ab, bc, ca]);
        }
        faces = next_faces;
    }
    let mut mesh = PolyMesh::new();
    mesh.verts = verts;
    for [a, b, c] in faces {
        mesh.faces.push(crate::core::mesh::Face {
            verts: smallvec![a, b, c],
            lineage: crate::core::mesh::LineageId::default(),
            tags: Default::default(),
            op_id: 1,
            mat_id: 0,
            uvs: Vec::new(),
            colors: Vec::new(),
            surface: None,
        });
    }
    mesh
}

fn ray_triangle_hit(origin: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> bool {
    // Möller–Trumbore, front/back faces both count for parity tests.
    let e1 = b - a;
    let e2 = c - a;
    let h = dir.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-12 {
        return false;
    }
    let inv = 1.0 / det;
    let s = origin - a;
    let u = s.dot(h) * inv;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = s.cross(e1);
    let v = dir.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    let t = e2.dot(q) * inv;
    t > 1e-9
}

fn point_in_mesh(mesh: &PolyMesh, p: Vec3) -> bool {
    let mut crossings = 0usize;
    for face in &mesh.faces {
        if face.verts.len() < 3 {
            continue;
        }
        let a = mesh.verts[face.verts[0]];
        for i in 1..face.verts.len() - 1 {
            let b = mesh.verts[face.verts[i]];
            let c = mesh.verts[face.verts[i + 1]];
            if ray_triangle_hit(p, Vec3::X, a, b, c) {
                crossings += 1;
            }
        }
    }
    crossings % 2 == 1
}

fn mesh_bounds(mesh: &PolyMesh) -> Option<(Vec3, Vec3)> {
    let first = mesh.verts.first()?;
    let mut min = *first;
    let mut max = *first;
    for v in &mesh.verts {
        min.x = min.x.min(v.x);
        min.y = min.y.min(v.y);
        min.z = min.z.min(v.z);
        max.x = max.x.max(v.x);
        max.y = max.y.max(v.y);
        max.z = max.z.max(v.z);
    }
    Some((min, max))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FieldReduction {
    Average,
    Min,
    Max,
}

pub(super) fn reduce_field_over_mesh(
    graph: &GeometryNodeGraph,
    input: &str,
    field: &FieldExpr,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
    reduction: FieldReduction,
) -> Result<f64, String> {
    let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
    if mesh.verts.is_empty() {
        return Err("[CHECK] Field reduction needs a non-empty mesh".into());
    }
    let normals = vertex_normals(&mesh);
    let islands = compute_island_ids(&mesh);
    let neighbors = compute_neighbor_info(&mesh);
    let topology = std::sync::Arc::new(MeshTopology::from_mesh(&mesh));
    let mut acc = match reduction {
        FieldReduction::Min => f64::INFINITY,
        FieldReduction::Max => f64::NEG_INFINITY,
        FieldReduction::Average => 0.0,
    };
    for (i, pos) in mesh.verts.iter().enumerate() {
        let v = field.eval(&FieldContext {
            index: i,
            count: mesh.verts.len(),
            pos: *pos,
            normal: normals[i],
            seed: 0,
            id: i as i64,
            island_id: islands[i] as i64,
            neighbor_count: neighbors.vert_counts[i] as f64,
            is_boundary: neighbors.vert_boundary[i],
            topology: Some(topology.clone()),
            ..Default::default()
        });
        acc = match reduction {
            FieldReduction::Average => acc + v,
            FieldReduction::Min => acc.min(v),
            FieldReduction::Max => acc.max(v),
        };
    }
    Ok(match reduction {
        FieldReduction::Average => acc / mesh.verts.len() as f64,
        _ => acc,
    })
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

    /// Extracts polyline points from `Curve` or `AttributedCurve` values.
    fn curve_points_of(val: GeoValue) -> Result<Vec<Vec3>, String> {
        match val {
            GeoValue::Curve(pts) => Ok(pts),
            GeoValue::AttributedCurve { points, .. } => Ok(points),
            other => Err(format!(
                "[CHECK] expected Curve input, got {:?}",
                std::mem::discriminant(&other)
            )),
        }
    }

    /// Evaluates a curve input into attributed form: plain curves gain
    /// point handles, `Poly` type, and empty attributes (parity G33).
    fn eval_curve_attributed(
        &self,
        input: &str,
        external: &BTreeMap<String, PolyMesh>,
        visiting: &mut BTreeSet<String>,
        cache: &mut BTreeMap<String, GeoValue>,
    ) -> Result<(Vec<Vec3>, Vec<Vec3>, Vec<Vec3>, CurveSplineType, GeometryAttributes), String>
    {
        match self.eval_node(input, external, visiting, cache)? {
            GeoValue::AttributedCurve {
                points,
                handles_left,
                handles_right,
                spline_type,
                attributes,
            } => Ok((points, handles_left, handles_right, spline_type, attributes)),
            GeoValue::Curve(points) => {
                let handles = points.clone();
                Ok((
                    points,
                    handles.clone(),
                    handles,
                    CurveSplineType::Poly,
                    GeometryAttributes::new(),
                ))
            }
            other => Err(format!(
                "[CHECK] expected Curve input, got {:?}",
                std::mem::discriminant(&other)
            )),
        }
    }

    fn eval_grease_pencil(
        &self,
        input: &str,
        external: &BTreeMap<String, PolyMesh>,
        visiting: &mut BTreeSet<String>,
        cache: &mut BTreeMap<String, GeoValue>,
    ) -> Result<GeoGreasePencil, String> {
        match self.eval_node(input, external, visiting, cache)? {
            GeoValue::GreasePencil(mut gp) => {
                for stroke in &mut gp.strokes {
                    stroke.normalize_lengths();
                }
                Ok(gp)
            }
            other => Err(format!(
                "[CHECK] expected Grease Pencil input, got {:?}",
                std::mem::discriminant(&other)
            )),
        }
    }

    fn eval_mesh_attributed(
        &self,
        input: &str,
        external: &BTreeMap<String, PolyMesh>,
        visiting: &mut BTreeSet<String>,
        cache: &mut BTreeMap<String, GeoValue>,
    ) -> Result<(PolyMesh, GeometryAttributes), String> {
        match self.eval_node(input, external, visiting, cache)? {
            GeoValue::Attributed { mesh, attributes } => Ok((mesh, attributes)),
            other => Ok((Self::coerce_to_mesh(other)?, GeometryAttributes::new())),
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
                let pts = Self::curve_points_of(self.eval_node(curve, external, visiting, cache)?)
                    .map_err(|_| format!("[CHECK] CurveToMesh '{node_id}' expected Curve input"))?;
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
                let neighbors = compute_neighbor_info(&mesh);
                let topology = std::sync::Arc::new(MeshTopology::from_mesh(&mesh));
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
                        neighbor_count: neighbors.vert_counts[i] as f64,
                        is_boundary: neighbors.vert_boundary[i],
                        topology: Some(topology.clone()),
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
                let topology = std::sync::Arc::new(MeshTopology::from_mesh(&mesh));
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
                        topology: Some(topology.clone()),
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
                    "corner" | "facecorner" | "face_corner" => AttributeDomain::FaceCorner,
                    other => {
                        return Err(format!(
                            "[CHECK] StoreNamedAttribute '{node_id}' unsupported domain '{other}'"
                        ))
                    }
                };
                let topology = std::sync::Arc::new(MeshTopology::from_mesh(&mesh));
                let values: Vec<f64> = match dom {
                    AttributeDomain::Point => {
                        let normals = vertex_normals(&mesh);
                        let islands = compute_island_ids(&mesh);
                let neighbors = compute_neighbor_info(&mesh);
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
                        neighbor_count: neighbors.vert_counts[i] as f64,
                        is_boundary: neighbors.vert_boundary[i],
                                    topology: Some(topology.clone()),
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
                                topology: Some(topology.clone()),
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
                                    topology: Some(topology.clone()),
                                ..Default::default() })
                            })
                            .collect()
                    }
                    AttributeDomain::FaceCorner => {
                        let normals = vertex_normals(&mesh);
                        let total: usize = mesh.faces.iter().map(|f| f.verts.len()).sum();
                        let mut corner_values = Vec::with_capacity(total);
                        let mut corner = 0usize;
                        for (fi, face) in mesh.faces.iter().enumerate() {
                            let (centroid, normal) = face_centroid_normal(&mesh, fi);
                            let area = geometry_set_ops::face_area_of(&mesh, fi);
                            let planar =
                                geometry_set_ops::face_is_planar(&mesh, fi, centroid, normal);
                            for (ci, &vi) in face.verts.iter().enumerate() {
                                let uv_c = face.uvs.get(ci).copied().unwrap_or([0.0, 0.0]);
                                corner_values.push(value_field.eval(&FieldContext {
                                    index: corner,
                                    count: total,
                                    pos: mesh.verts[vi],
                                    normal: normals[vi],
                                    seed: 0,
                                    face_area: area,
                                    is_planar: planar,
                                    material_index: face.mat_id as i64,
                                    id: corner as i64,
                                    uv: [uv_c[0] as f64, uv_c[1] as f64],
                                    corner_index: corner as i64,
                                    topology: Some(topology.clone()),
                                ..Default::default() }));
                                corner += 1;
                            }
                        }
                        corner_values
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
                let pts = Self::curve_points_of(self.eval_node(curve, external, visiting, cache)?)
                    .map_err(|_| format!("[CHECK] ResampleCurve '{node_id}' expected Curve input"))?;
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
                let pts = Self::curve_points_of(self.eval_node(curve, external, visiting, cache)?)
                    .map_err(|_| format!("[CHECK] CurveToPoints '{node_id}' expected Curve input"))?;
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
                attributed_curve_value(
                    crate::core::curves::eval_bezier_3d(&ctrl, (*resolution).clamp(1, 4096))?,
                    CurveSplineType::Bezier,
                )
            }
            GeoNodeKind::FillCurve { curve } => {
                let pts = Self::curve_points_of(self.eval_node(curve, external, visiting, cache)?)
                    .map_err(|_| format!("[CHECK] FillCurve '{node_id}' expected Curve input"))?;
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
                let pts = Self::curve_points_of(self.eval_node(curve, external, visiting, cache)?)
                    .map_err(|_| format!("[CHECK] FilletCurve '{node_id}' expected Curve input"))?;
                GeoValue::Curve(fillet_polyline(&pts, *radius))
            }
            GeoNodeKind::TrimCurve {
                curve,
                start_u,
                end_u,
            } => {
                let pts = Self::curve_points_of(self.eval_node(curve, external, visiting, cache)?)
                    .map_err(|_| format!("[CHECK] TrimCurve '{node_id}' expected Curve input"))?;
                let trimmed = trim_polyline(&pts, *start_u, *end_u);
                if trimmed.len() < 2 {
                    return Err("[CHECK] TrimCurve range produced fewer than 2 points".into());
                }
                GeoValue::Curve(trimmed)
            }
            GeoNodeKind::ReverseCurve { curve } => {
                let mut pts = Self::curve_points_of(self.eval_node(curve, external, visiting, cache)?)
                    .map_err(|_| format!("[CHECK] ReverseCurve '{node_id}' expected Curve input"))?;
                pts.reverse();
                GeoValue::Curve(pts)
            }
            GeoNodeKind::SubdivideCurve { curve, cuts } => {
                let pts = Self::curve_points_of(self.eval_node(curve, external, visiting, cache)?)
                    .map_err(|_| format!("[CHECK] SubdivideCurve '{node_id}' expected Curve input"))?;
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
                let neighbors = compute_neighbor_info(&mesh);
                let topology = std::sync::Arc::new(MeshTopology::from_mesh(&mesh));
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
                        neighbor_count: neighbors.vert_counts[i] as f64,
                        is_boundary: neighbors.vert_boundary[i],
                            topology: Some(topology.clone()),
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
                let neighbors = compute_neighbor_info(&mesh);
                let topology = std::sync::Arc::new(MeshTopology::from_mesh(&mesh));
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
                        neighbor_count: neighbors.vert_counts[i] as f64,
                        is_boundary: neighbors.vert_boundary[i],
                        topology: Some(topology.clone()),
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
            GeoNodeKind::MeshPrimitiveIcoSphere {
                radius,
                subdivisions,
            } => GeoValue::Mesh(icosphere_mesh(*radius, *subdivisions)),
            GeoNodeKind::MeshPrimitiveCircle { radius, vertices } => {
                let segs = (*vertices).clamp(3, 4096);
                let mut mesh = PolyMesh::new();
                mesh.verts.push(Vec3::ZERO);
                for i in 0..segs {
                    let a = std::f64::consts::TAU * i as f64 / segs as f64;
                    mesh.verts.push(Vec3::new(radius * a.cos(), radius * a.sin(), 0.0));
                }
                for i in 0..segs {
                    let a = 1 + i;
                    let b = 1 + (i + 1) % segs;
                    mesh.faces.push(crate::core::mesh::Face {
                        verts: smallvec![0, a, b],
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
            GeoNodeKind::MeshPrimitiveLine { start, end } => {
                let mut mesh = PolyMesh::new();
                mesh.verts = vec![
                    Vec3::new(start[0], start[1], start[2]),
                    Vec3::new(end[0], end[1], end[2]),
                ];
                GeoValue::Mesh(mesh)
            }
            GeoNodeKind::DistributePointsInGrid {
                mesh,
                grid_resolution,
            } => {
                let m = Self::coerce_to_mesh(self.eval_node(mesh, external, visiting, cache)?)?;
                let Some((min, max)) = mesh_bounds(&m) else {
                    return Err("[CHECK] DistributePointsInGrid needs a non-empty mesh".into());
                };
                let [nx, ny, nz] = *grid_resolution;
                let mut samples = Vec::new();
                for iz in 0..nz.max(1) {
                    for iy in 0..ny.max(1) {
                        for ix in 0..nx.max(1) {
                            let p = Vec3::new(
                                min.x + (max.x - min.x) * (ix as f64 + 0.5) / nx.max(1) as f64,
                                min.y + (max.y - min.y) * (iy as f64 + 0.5) / ny.max(1) as f64,
                                min.z + (max.z - min.z) * (iz as f64 + 0.5) / nz.max(1) as f64,
                            );
                            if point_in_mesh(&m, p) {
                                samples.push(PointSample {
                                    pos: p,
                                    normal: Vec3::Z,
                                    yaw_rad: 0.0,
                                });
                            }
                        }
                    }
                }
                GeoValue::Points(samples)
            }
            GeoNodeKind::DistributePointsInVolume { mesh, count, seed } => {
                let m = Self::coerce_to_mesh(self.eval_node(mesh, external, visiting, cache)?)?;
                let Some((min, max)) = mesh_bounds(&m) else {
                    return Err("[CHECK] DistributePointsInVolume needs a non-empty mesh".into());
                };
                let mut samples = Vec::new();
                let max_tries = (*count).saturating_mul(50).max(1);
                for i in 0..max_tries {
                    if samples.len() >= *count {
                        break;
                    }
                    let p = Vec3::new(
                        min.x + (max.x - min.x) * hash_unit_f64(*seed, i, 1),
                        min.y + (max.y - min.y) * hash_unit_f64(*seed, i, 2),
                        min.z + (max.z - min.z) * hash_unit_f64(*seed, i, 3),
                    );
                    if point_in_mesh(&m, p) {
                        samples.push(PointSample {
                            pos: p,
                            normal: Vec3::Z,
                            yaw_rad: 0.0,
                        });
                    }
                }
                GeoValue::Points(samples)
            }
            GeoNodeKind::PointsToCurves { points } => {
                let GeoValue::Points(samples) = self.eval_node(points, external, visiting, cache)? else {
                    return Err(format!("[CHECK] PointsToCurves '{node_id}' expected Points input"));
                };
                GeoValue::Curve(samples.iter().map(|s| s.pos).collect())
            }
            GeoNodeKind::MeshToCurve { mesh } => {
                let m = Self::coerce_to_mesh(self.eval_node(mesh, external, visiting, cache)?)?;
                // Boundary edges (single adjacent face) walked into the longest loop.
                let mut edge_faces: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
                for (fi, face) in m.faces.iter().enumerate() {
                    let n = face.verts.len();
                    for i in 0..n {
                        let a = face.verts[i];
                        let b = face.verts[(i + 1) % n];
                        let key = if a < b { (a, b) } else { (b, a) };
                        edge_faces.entry(key).or_default().push(fi);
                    }
                }
                let mut adjacency: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
                for ((a, b), faces_here) in &edge_faces {
                    if faces_here.len() == 1 {
                        adjacency.entry(*a).or_default().push(*b);
                        adjacency.entry(*b).or_default().push(*a);
                    }
                }
                if adjacency.is_empty() {
                    return Err("[CHECK] MeshToCurve found no boundary edges (closed mesh?)".into());
                }
                for v in adjacency.values_mut() {
                    v.sort_unstable();
                }
                let start = *adjacency.keys().next().unwrap();
                let mut visited: BTreeSet<usize> = BTreeSet::new();
                let mut curve_pts = Vec::new();
                let mut current = start;
                loop {
                    curve_pts.push(m.verts[current]);
                    visited.insert(current);
                    let next = adjacency
                        .get(&current)
                        .and_then(|ns| ns.iter().copied().find(|n| !visited.contains(n)));
                    match next {
                        Some(n) if n != start => current = n,
                        _ => break,
                    }
                }
                GeoValue::Curve(curve_pts)
            }
            GeoNodeKind::GeometryToInstance { geometry } => {
                let mesh = Self::coerce_to_mesh(self.eval_node(geometry, external, visiting, cache)?)?;
                GeoValue::Instances(vec![GeoInstance {
                    mesh,
                    pos: Vec3::ZERO,
                    normal: Vec3::Z,
                    yaw_rad: 0.0,
                    scale: Vec3::new(1.0, 1.0, 1.0),
                }])
            }
            GeoNodeKind::RenameAttribute {
                input,
                old_name,
                new_name,
            } => {
                let (mesh, mut attributes) = match self.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (Self::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                let Some(mut attr) = attributes.remove(old_name) else {
                    return Err(format!("[CHECK] RenameAttribute '{node_id}': attribute '{old_name}' not found"));
                };
                attr.name = new_name.clone();
                attributes.set(&mesh, 0, attr)?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::RemoveAttribute { input, name } => {
                let (mesh, mut attributes) = match self.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (Self::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                attributes.remove(name);
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::BlurAttribute {
                input,
                name,
                iterations,
            } => {
                let (mesh, mut attributes) = match self.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (Self::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                let Some(attr) = attributes.get(name).cloned() else {
                    return Err(format!("[CHECK] BlurAttribute '{node_id}': attribute '{name}' not found"));
                };
                if attr.domain != AttributeDomain::Point {
                    return Err(format!("[CHECK] BlurAttribute '{node_id}' only supports Point domain (got {:?})", attr.domain));
                }
                let AttributeStorage::Float(mut values) = attr.storage.clone() else {
                    return Err("[CHECK] BlurAttribute requires Float storage".into());
                };
                // Neighbor adjacency from faces.
                let mut neighbors: Vec<std::collections::BTreeSet<usize>> =
                    vec![std::collections::BTreeSet::new(); mesh.verts.len()];
                for face in &mesh.faces {
                    let m = face.verts.len();
                    for i in 0..m {
                        let a = face.verts[i];
                        let b = face.verts[(i + 1) % m];
                        if a != b {
                            neighbors[a].insert(b);
                            neighbors[b].insert(a);
                        }
                    }
                }
                for _ in 0..(*iterations).clamp(1, 64) {
                    let prev = values.clone();
                    for (i, ns) in neighbors.iter().enumerate() {
                        if ns.is_empty() {
                            continue;
                        }
                        let avg: f64 = ns.iter().map(|&ni| prev[ni]).sum::<f64>() / ns.len() as f64;
                        values[i] = (prev[i] + avg) * 0.5;
                    }
                }
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(name.clone(), AttributeDomain::Point, AttributeStorage::Float(values)),
                )?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::EvaluateOnDomain {
                input,
                attribute,
                domain,
            } => {
                let (mesh, mut attributes) = match self.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (Self::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                let target = match domain.trim().to_ascii_lowercase().as_str() {
                    "point" => AttributeDomain::Point,
                    "face" => AttributeDomain::Face,
                    "edge" => AttributeDomain::Edge,
                    "corner" | "facecorner" | "face_corner" => AttributeDomain::FaceCorner,
                    other => {
                        return Err(format!(
                            "[CHECK] EvaluateOnDomain '{node_id}' unsupported domain '{other}'"
                        ))
                    }
                };
                let converted = attributes.interpolate_domain(&mesh, attribute, target)?;
                attributes.set(&mesh, 0, converted)?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::TransferAttributeNode {
                input,
                source,
                attribute,
            } => {
                let (mesh, mut attributes) = match self.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (Self::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                let (src_mesh, src_attrs) = match self.eval_node(source, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (Self::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                let copied = src_attrs
                    .get(attribute)
                    .cloned()
                    .ok_or_else(|| format!("[CHECK] TransferAttribute '{node_id}': source has no '{attribute}'"))?;
                copied.validate_on_mesh(&mesh, 0).map_err(|e| {
                    format!("[CHECK] TransferAttribute '{node_id}': {e} (source mesh assumed same topology; source verts={})", src_mesh.verts.len())
                })?;
                attributes.set(&mesh, 0, copied)?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::SampleIndexAttribute {
                input,
                source_attribute,
                dest_attribute,
                index_field,
            } => {
                let (mesh, mut attributes) = match self.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (Self::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                let source_values: Vec<f64> = {
                    let attr = attributes
                        .get(source_attribute)
                        .ok_or_else(|| format!("[CHECK] SampleIndex '{node_id}': no attribute '{source_attribute}'"))?;
                    match &attr.storage {
                        AttributeStorage::Float(v) => v.clone(),
                        AttributeStorage::Single(inner) => match &**inner {
                            AttributeStorage::Float(v) => {
                                vec![v.first().copied().unwrap_or(0.0); mesh.verts.len()]
                            }
                            _ => {
                                return Err(format!(
                                    "[CHECK] SampleIndex '{node_id}': source attribute must be Float or Single(Float)"
                                ))
                            }
                        },
                        _ => {
                            return Err(format!(
                                "[CHECK] SampleIndex '{node_id}': source attribute must be Float storage"
                            ))
                        }
                    }
                };
                if source_values.is_empty() {
                    return Err(format!(
                        "[CHECK] SampleIndex '{node_id}': source attribute '{source_attribute}' is empty"
                    ));
                }
                let normals = vertex_normals(&mesh);
                let islands = compute_island_ids(&mesh);
                let neighbors = compute_neighbor_info(&mesh);
                let topology = std::sync::Arc::new(MeshTopology::from_mesh(&mesh));
                let dest_values: Vec<f64> = mesh
                    .verts
                    .iter()
                    .enumerate()
                    .map(|(i, pos)| {
                        let ctx = FieldContext {
                            index: i,
                            count: mesh.verts.len(),
                            pos: *pos,
                            normal: normals[i],
                            seed: 0,
                            id: i as i64,
                            island_id: islands[i] as i64,
                            neighbor_count: neighbors.vert_counts[i] as f64,
                            is_boundary: neighbors.vert_boundary[i],
                            topology: Some(topology.clone()),
                            ..Default::default()
                        };
                        let idx = index_field.eval(&ctx).round() as i64;
                        let clamped = idx.clamp(0, source_values.len().saturating_sub(1) as i64) as usize;
                        source_values[clamped]
                    })
                    .collect();
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(
                        dest_attribute.clone(),
                        AttributeDomain::Point,
                        AttributeStorage::Float(dest_values),
                    ),
                )?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::EvaluateAtIndex {
                input,
                dest_attribute,
                domain,
                index_field,
                value_field,
                clamp,
            } => {
                let (mesh, mut attributes) = match self.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (Self::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                let dom = geometry_set_ops::parse_domain(domain).map_err(|e| {
                    format!("[CHECK] EvaluateAtIndex '{node_id}': {e}")
                })?;
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_at_index(
                    &set,
                    dom,
                    index_field,
                    value_field,
                    *clamp,
                )
                .map_err(|e| format!("[CHECK] EvaluateAtIndex '{node_id}': {e}"))?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(
                        dest_attribute.clone(),
                        dom,
                        AttributeStorage::Float(values),
                    ),
                )?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::SampleIndex {
                input,
                geometry,
                dest_attribute,
                domain,
                index_field,
                value_field,
                clamp,
            } => {
                let (mesh, mut attributes) = match self.eval_node(input, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (Self::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                let (src_mesh, _) = match self.eval_node(geometry, external, visiting, cache)? {
                    GeoValue::Attributed { mesh, attributes } => (mesh, attributes),
                    other => (Self::coerce_to_mesh(other)?, GeometryAttributes::new()),
                };
                let dom = geometry_set_ops::parse_domain(domain).map_err(|e| {
                    format!("[CHECK] SampleIndex '{node_id}': {e}")
                })?;
                let dst_set =
                    crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let src_set =
                    crate::core::model::geometry_set::GeometrySet::with_mesh(src_mesh);
                let values = geometry_set_ops::sample_index(
                    &dst_set,
                    &src_set,
                    dom,
                    index_field,
                    value_field,
                    *clamp,
                )
                .map_err(|e| format!("[CHECK] SampleIndex '{node_id}': {e}"))?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(
                        dest_attribute.clone(),
                        dom,
                        AttributeStorage::Float(values),
                    ),
                )?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::StoreVectorAttribute {
                input,
                name,
                domain,
                value_field,
            } => {
                let (mesh, mut attributes) =
                    self.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] StoreVectorAttribute '{node_id}': {e}"))?;
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_vector_on_domain(
                    &set, "mesh", dom, value_field, 0,
                )
                .map_err(|e| format!("[CHECK] StoreVectorAttribute '{node_id}': {e}"))?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(name.clone(), dom, AttributeStorage::Float3(values)),
                )?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::StoreColorAttribute {
                input,
                name,
                domain,
                value_field,
            } => {
                let (mesh, mut attributes) =
                    self.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] StoreColorAttribute '{node_id}': {e}"))?;
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_color_on_domain(
                    &set, "mesh", dom, value_field, 0,
                )
                .map_err(|e| format!("[CHECK] StoreColorAttribute '{node_id}': {e}"))?;
                let colors: Vec<[f32; 4]> = values
                    .iter()
                    .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32])
                    .collect();
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(name.clone(), dom, AttributeStorage::Color(colors)),
                )?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::StoreRotationAttribute {
                input,
                name,
                domain,
                value_field,
            } => {
                let (mesh, mut attributes) =
                    self.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] StoreRotationAttribute '{node_id}': {e}"))?;
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_rotation_on_domain(
                    &set, "mesh", dom, value_field, 0,
                )
                .map_err(|e| format!("[CHECK] StoreRotationAttribute '{node_id}': {e}"))?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(name.clone(), dom, AttributeStorage::Quaternion(values)),
                )?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::SetPositionVector {
                input,
                offset_field,
                selection_field,
            } => {
                let (mut mesh, attributes) =
                    self.eval_mesh_attributed(input, external, visiting, cache)?;
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let offsets = geometry_set_ops::evaluate_vector_on_domain(
                    &set,
                    "mesh",
                    AttributeDomain::Point,
                    offset_field,
                    0,
                )
                .map_err(|e| format!("[CHECK] SetPositionVector '{node_id}': {e}"))?;
                let selections: Option<Vec<f64>> = match selection_field {
                    Some(sel) => Some(
                        geometry_set_ops::evaluate_on_domain(
                            &set,
                            "mesh",
                            AttributeDomain::Point,
                            sel,
                            0,
                        )
                        .map_err(|e| format!("[CHECK] SetPositionVector '{node_id}': {e}"))?,
                    ),
                    None => None,
                };
                for (i, off) in offsets.iter().enumerate() {
                    let selected = selections
                        .as_ref()
                        .map(|s| s.get(i).copied().unwrap_or(0.0) > 0.5)
                        .unwrap_or(true);
                    if selected && i < mesh.verts.len() {
                        mesh.verts[i] = mesh.verts[i] + *off;
                    }
                }
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::SeparateVector {
                input,
                domain,
                vector_field,
                dest_x,
                dest_y,
                dest_z,
            }
            | GeoNodeKind::SeparateScale {
                input,
                domain,
                vector_field,
                dest_x,
                dest_y,
                dest_z,
            } => {
                let (mesh, mut attributes) =
                    self.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] SeparateVector '{node_id}': {e}"))?;
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_vector_on_domain(
                    &set, "mesh", dom, vector_field, 0,
                )
                .map_err(|e| format!("[CHECK] SeparateVector '{node_id}': {e}"))?;
                let xs: Vec<f64> = values.iter().map(|v| v.x).collect();
                let ys: Vec<f64> = values.iter().map(|v| v.y).collect();
                let zs: Vec<f64> = values.iter().map(|v| v.z).collect();
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_x.clone(), dom, AttributeStorage::Float(xs)),
                )?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_y.clone(), dom, AttributeStorage::Float(ys)),
                )?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_z.clone(), dom, AttributeStorage::Float(zs)),
                )?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::CombineVector {
                input,
                dest_attribute,
                domain,
                x_field,
                y_field,
                z_field,
            }
            | GeoNodeKind::CombineScale {
                input,
                dest_attribute,
                domain,
                x_field,
                y_field,
                z_field,
            } => {
                let (mesh, mut attributes) =
                    self.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] CombineVector '{node_id}': {e}"))?;
                let combined = VectorFieldExpr::CombineXYZ {
                    x: x_field.clone(),
                    y: y_field.clone(),
                    z: z_field.clone(),
                };
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_vector_on_domain(
                    &set, "mesh", dom, &combined, 0,
                )
                .map_err(|e| format!("[CHECK] CombineVector '{node_id}': {e}"))?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(
                        dest_attribute.clone(),
                        dom,
                        AttributeStorage::Float3(values),
                    ),
                )?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::SeparateColor {
                input,
                domain,
                color_field,
                dest_r,
                dest_g,
                dest_b,
                dest_a,
                mode,
            } => {
                let mode_lc = mode.trim().to_ascii_lowercase();
                if mode_lc != "rgb" {
                    return Err(format!(
                        "[CHECK] SeparateColor '{node_id}' mode '{mode_lc}' unsupported (only rgb in parity G32)"
                    ));
                }
                let (mesh, mut attributes) =
                    self.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] SeparateColor '{node_id}': {e}"))?;
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_color_on_domain(
                    &set, "mesh", dom, color_field, 0,
                )
                .map_err(|e| format!("[CHECK] SeparateColor '{node_id}': {e}"))?;
                let rs: Vec<f64> = values.iter().map(|c| c[0]).collect();
                let gs: Vec<f64> = values.iter().map(|c| c[1]).collect();
                let bs: Vec<f64> = values.iter().map(|c| c[2]).collect();
                let als: Vec<f64> = values.iter().map(|c| c[3]).collect();
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_r.clone(), dom, AttributeStorage::Float(rs)),
                )?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_g.clone(), dom, AttributeStorage::Float(gs)),
                )?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_b.clone(), dom, AttributeStorage::Float(bs)),
                )?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_a.clone(), dom, AttributeStorage::Float(als)),
                )?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::CombineColor {
                input,
                dest_attribute,
                domain,
                red_field,
                green_field,
                blue_field,
                alpha_field,
            } => {
                let (mesh, mut attributes) =
                    self.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] CombineColor '{node_id}': {e}"))?;
                let combined = ColorFieldExpr::CombineColor {
                    r: red_field.clone(),
                    g: green_field.clone(),
                    b: blue_field.clone(),
                    a: alpha_field
                        .clone()
                        .unwrap_or_else(|| Box::new(FieldExpr::Const { value: 1.0 })),
                };
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_color_on_domain(
                    &set, "mesh", dom, &combined, 0,
                )
                .map_err(|e| format!("[CHECK] CombineColor '{node_id}': {e}"))?;
                let colors: Vec<[f32; 4]> = values
                    .iter()
                    .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32])
                    .collect();
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(
                        dest_attribute.clone(),
                        dom,
                        AttributeStorage::Color(colors),
                    ),
                )?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::SeparateRotation {
                input,
                domain,
                rotation_field,
                dest_x,
                dest_y,
                dest_z,
            } => {
                let (mesh, mut attributes) =
                    self.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] SeparateRotation '{node_id}': {e}"))?;
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_rotation_on_domain(
                    &set, "mesh", dom, rotation_field, 0,
                )
                .map_err(|e| format!("[CHECK] SeparateRotation '{node_id}': {e}"))?;
                let eulers: Vec<Vec3> = values.iter().map(|q| quat_to_euler_xyz(*q)).collect();
                let xs: Vec<f64> = eulers.iter().map(|v| v.x).collect();
                let ys: Vec<f64> = eulers.iter().map(|v| v.y).collect();
                let zs: Vec<f64> = eulers.iter().map(|v| v.z).collect();
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_x.clone(), dom, AttributeStorage::Float(xs)),
                )?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_y.clone(), dom, AttributeStorage::Float(ys)),
                )?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(dest_z.clone(), dom, AttributeStorage::Float(zs)),
                )?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::CombineRotation {
                input,
                dest_attribute,
                domain,
                x_field,
                y_field,
                z_field,
            } => {
                let (mesh, mut attributes) =
                    self.eval_mesh_attributed(input, external, visiting, cache)?;
                let dom = geometry_set_ops::parse_domain(domain)
                    .map_err(|e| format!("[CHECK] CombineRotation '{node_id}': {e}"))?;
                let combined = RotationFieldExpr::EulerToRotation {
                    euler: Box::new(VectorFieldExpr::CombineXYZ {
                        x: x_field.clone(),
                        y: y_field.clone(),
                        z: z_field.clone(),
                    }),
                };
                let set = crate::core::model::geometry_set::GeometrySet::with_mesh(mesh.clone());
                let values = geometry_set_ops::evaluate_rotation_on_domain(
                    &set, "mesh", dom, &combined, 0,
                )
                .map_err(|e| format!("[CHECK] CombineRotation '{node_id}': {e}"))?;
                attributes.set(
                    &mesh,
                    0,
                    NamedAttribute::new(
                        dest_attribute.clone(),
                        dom,
                        AttributeStorage::Quaternion(values),
                    ),
                )?;
                GeoValue::Attributed { mesh, attributes }
            }
            GeoNodeKind::StoreCurveAttribute {
                curve,
                name,
                domain,
                value_field,
            } => {
                if name.trim().is_empty() {
                    return Err(format!(
                        "[CHECK] StoreCurveAttribute '{node_id}': attribute name must not be empty"
                    ));
                }
                let (points, handles_left, handles_right, spline_type, mut attributes) =
                    self.eval_curve_attributed(curve, external, visiting, cache)
                        .map_err(|e| format!("[CHECK] StoreCurveAttribute '{node_id}': {e}"))?;
                let dom = match domain.trim().to_ascii_lowercase().as_str() {
                    "point" => AttributeDomain::Point,
                    "curve" => AttributeDomain::Curve,
                    other => {
                        return Err(format!(
                            "[CHECK] StoreCurveAttribute '{node_id}' unsupported domain '{other}'"
                        ))
                    }
                };
                let spline_type_codes = vec![spline_type.code()];
                let left_codes =
                    curve_int_attribute(&attributes, "handle_type_left", points.len(), 0);
                let right_codes =
                    curve_int_attribute(&attributes, "handle_type_right", points.len(), 0);
                let topo = std::sync::Arc::new(CurveTopology::with_types(
                    std::slice::from_ref(&points),
                    spline_type_codes,
                    left_codes,
                    right_codes,
                ));
                let parent = FieldContext {
                    curve_topology: Some(topo.clone()),
                    ..Default::default()
                };
                let values: Vec<f64> = match dom {
                    AttributeDomain::Point => (0..points.len())
                        .map(|gi| value_field.eval(&topo.point_context(gi, &parent)))
                        .collect(),
                    _ => vec![value_field.eval(&topo.curve_context(0, &parent))],
                };
                attributes.attributes.insert(
                    name.clone(),
                    NamedAttribute::new(name.clone(), dom, AttributeStorage::Float(values)),
                );
                GeoValue::AttributedCurve {
                    points,
                    handles_left,
                    handles_right,
                    spline_type,
                    attributes,
                }
            }
            GeoNodeKind::SetCurveHandleType {
                curve,
                handle_type,
                mode,
                selection_field,
            } => {
                let Some(code) = curve_handle_type_code(handle_type) else {
                    return Err(format!(
                        "[CHECK] SetCurveHandleType '{node_id}': unknown handle_type '{handle_type}'"
                    ));
                };
                let mode_lc = mode.trim().to_ascii_lowercase();
                if !matches!(mode_lc.as_str(), "left" | "right" | "both") {
                    return Err(format!(
                        "[CHECK] SetCurveHandleType '{node_id}': unknown mode '{mode}'"
                    ));
                }
                let (points, handles_left, handles_right, spline_type, mut attributes) =
                    self.eval_curve_attributed(curve, external, visiting, cache)
                        .map_err(|e| format!("[CHECK] SetCurveHandleType '{node_id}': {e}"))?;
                let mut left_codes =
                    curve_int_attribute(&attributes, "handle_type_left", points.len(), 0);
                let mut right_codes =
                    curve_int_attribute(&attributes, "handle_type_right", points.len(), 0);
                let parent = FieldContext {
                    curve_topology: Some(std::sync::Arc::new(CurveTopology::with_types(
                        std::slice::from_ref(&points),
                        vec![spline_type.code()],
                        left_codes.clone(),
                        right_codes.clone(),
                    ))),
                    ..Default::default()
                };
                let topo = parent.curve_topology.clone().unwrap();
                for gi in 0..points.len() {
                    let selected = match selection_field {
                        Some(sel) => sel.eval(&topo.point_context(gi, &parent)) > 0.5,
                        None => true,
                    };
                    if selected {
                        if mode_lc != "right" {
                            left_codes[gi] = code;
                        }
                        if mode_lc != "left" {
                            right_codes[gi] = code;
                        }
                    }
                }
                attributes.attributes.insert(
                    "handle_type_left".to_string(),
                    NamedAttribute::new(
                        "handle_type_left",
                        AttributeDomain::Point,
                        AttributeStorage::Int(left_codes),
                    ),
                );
                attributes.attributes.insert(
                    "handle_type_right".to_string(),
                    NamedAttribute::new(
                        "handle_type_right",
                        AttributeDomain::Point,
                        AttributeStorage::Int(right_codes),
                    ),
                );
                GeoValue::AttributedCurve {
                    points,
                    handles_left,
                    handles_right,
                    spline_type,
                    attributes,
                }
            }
            GeoNodeKind::SetCurveHandles {
                curve,
                mode,
                position_field,
                offset_field,
                selection_field,
            } => {
                let mode_lc = mode.trim().to_ascii_lowercase();
                if !matches!(mode_lc.as_str(), "left" | "right") {
                    return Err(format!(
                        "[CHECK] SetCurveHandles '{node_id}': mode must be left or right, got '{mode}'"
                    ));
                }
                let (points, mut handles_left, mut handles_right, spline_type, attributes) =
                    self.eval_curve_attributed(curve, external, visiting, cache)
                        .map_err(|e| format!("[CHECK] SetCurveHandles '{node_id}': {e}"))?;
                let left_codes =
                    curve_int_attribute(&attributes, "handle_type_left", points.len(), 0);
                let right_codes =
                    curve_int_attribute(&attributes, "handle_type_right", points.len(), 0);
                let topo = std::sync::Arc::new(CurveTopology::with_types(
                    std::slice::from_ref(&points),
                    vec![spline_type.code()],
                    left_codes,
                    right_codes,
                ));
                let parent = FieldContext {
                    curve_topology: Some(topo.clone()),
                    ..Default::default()
                };
                for gi in 0..points.len() {
                    let ctx = topo.point_context(gi, &parent);
                    let selected = match selection_field {
                        Some(sel) => sel.eval(&ctx) > 0.5,
                        None => true,
                    };
                    if !selected {
                        continue;
                    }
                    let target = position_field.eval_vec(&ctx)
                        + offset_field
                            .as_ref()
                            .map(|f| f.eval_vec(&ctx))
                            .unwrap_or(Vec3::ZERO);
                    if mode_lc == "left" {
                        if gi < handles_left.len() {
                            handles_left[gi] = target;
                        }
                    } else if gi < handles_right.len() {
                        handles_right[gi] = target;
                    }
                }
                GeoValue::AttributedCurve {
                    points,
                    handles_left,
                    handles_right,
                    spline_type,
                    attributes,
                }
            }
            GeoNodeKind::SetCurveSplineType {
                curve,
                spline_type,
                selection_field,
            } => {
                let Some(new_type) = CurveSplineType::from_name(spline_type) else {
                    return Err(format!(
                        "[CHECK] SetCurveSplineType '{node_id}': unknown spline_type '{spline_type}'"
                    ));
                };
                let (points, handles_left, handles_right, spline_type, attributes) =
                    self.eval_curve_attributed(curve, external, visiting, cache)
                        .map_err(|e| format!("[CHECK] SetCurveSplineType '{node_id}': {e}"))?;
                let selected = match selection_field {
                    Some(sel) => {
                        let topo = std::sync::Arc::new(CurveTopology::with_types(
                            std::slice::from_ref(&points),
                            vec![spline_type.code()],
                            Vec::new(),
                            Vec::new(),
                        ));
                        let parent = FieldContext {
                            curve_topology: Some(topo.clone()),
                            ..Default::default()
                        };
                        sel.eval(&topo.curve_context(0, &parent)) > 0.5
                    }
                    None => true,
                };
                GeoValue::AttributedCurve {
                    points,
                    handles_left,
                    handles_right,
                    spline_type: if selected { new_type } else { spline_type },
                    attributes,
                }
            }
            GeoNodeKind::CurvesToGreasePencil { curve } => {
                let pts = Self::curve_points_of(self.eval_node(curve, external, visiting, cache)?)
                    .map_err(|_| format!("[CHECK] CurvesToGreasePencil '{node_id}' expected Curve input"))?;
                GeoValue::GreasePencil(GeoGreasePencil {
                    strokes: vec![GeoGpStroke::new(pts)],
                    depth_order_3d: false,
                })
            }
            GeoNodeKind::GreasePencilToCurves {
                grease_pencil,
                stroke_index,
            } => {
                let gp = self
                    .eval_grease_pencil(grease_pencil, external, visiting, cache)
                    .map_err(|e| format!("[CHECK] GreasePencilToCurves '{node_id}': {e}"))?;
                let stroke = gp.strokes.get(*stroke_index).ok_or_else(|| {
                    format!(
                        "[CHECK] GreasePencilToCurves '{node_id}': stroke_index {stroke_index} out of range ({} strokes)",
                        gp.strokes.len()
                    )
                })?;
                GeoValue::Curve(stroke.points.clone())
            }
            GeoNodeKind::SetGreasePencilColor {
                grease_pencil,
                mode,
                color_field,
                opacity_field,
                selection_field,
            } => {
                let mode_lc = mode.trim().to_ascii_lowercase();
                if !matches!(mode_lc.as_str(), "stroke" | "fill") {
                    return Err(format!(
                        "[CHECK] SetGreasePencilColor '{node_id}': mode must be stroke or fill, got '{mode}'"
                    ));
                }
                let mut gp = self
                    .eval_grease_pencil(grease_pencil, external, visiting, cache)
                    .map_err(|e| format!("[CHECK] SetGreasePencilColor '{node_id}': {e}"))?;
                let splines: Vec<Vec<Vec3>> =
                    gp.strokes.iter().map(|s| s.points.clone()).collect();
                let topo = std::sync::Arc::new(CurveTopology::with_types(
                    &splines,
                    vec![CurveSplineType::Poly.code(); splines.len()],
                    Vec::new(),
                    Vec::new(),
                ));
                let parent = FieldContext {
                    curve_topology: Some(topo.clone()),
                    ..Default::default()
                };
                if mode_lc == "stroke" {
                    let mut global = 0usize;
                    for stroke in &mut gp.strokes {
                        for pi in 0..stroke.points.len() {
                            let ctx = topo.point_context(global, &parent);
                            global += 1;
                            let selected = match selection_field {
                                Some(sel) => sel.eval(&ctx) > 0.5,
                                None => true,
                            };
                            if selected {
                                let c = color_field.eval_color(&ctx);
                                let alpha = opacity_field
                                    .as_ref()
                                    .map(|f| f.eval(&ctx).clamp(0.0, 1.0))
                                    .unwrap_or(c[3].clamp(0.0, 1.0));
                                stroke.colors[pi] = [c[0] as f32, c[1] as f32, c[2] as f32, alpha as f32];
                            }
                        }
                    }
                } else {
                    for (si, stroke) in gp.strokes.iter_mut().enumerate() {
                        let ctx = topo.curve_context(si, &parent);
                        let selected = match selection_field {
                            Some(sel) => sel.eval(&ctx) > 0.5,
                            None => true,
                        };
                        if selected {
                            let c = color_field.eval_color(&ctx);
                            // Fill color and fill opacity are separate attributes
                            // (Blender Set Grease Pencil Color): the opacity field
                            // never overwrites the color's alpha channel.
                            let opacity = opacity_field
                                .as_ref()
                                .map(|f| f.eval(&ctx).clamp(0.0, 1.0))
                                .unwrap_or(c[3].clamp(0.0, 1.0));
                            stroke.fill_color = [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32];
                            stroke.fill_opacity = opacity as f32;
                        }
                    }
                }
                GeoValue::GreasePencil(gp)
            }
            GeoNodeKind::SetGreasePencilOpacity {
                grease_pencil,
                opacity_field,
                selection_field,
            } => {
                let mut gp = self
                    .eval_grease_pencil(grease_pencil, external, visiting, cache)
                    .map_err(|e| format!("[CHECK] SetGreasePencilOpacity '{node_id}': {e}"))?;
                let splines: Vec<Vec<Vec3>> =
                    gp.strokes.iter().map(|s| s.points.clone()).collect();
                let topo = std::sync::Arc::new(CurveTopology::with_types(
                    &splines,
                    vec![CurveSplineType::Poly.code(); splines.len()],
                    Vec::new(),
                    Vec::new(),
                ));
                let parent = FieldContext {
                    curve_topology: Some(topo.clone()),
                    ..Default::default()
                };
                for (si, stroke) in gp.strokes.iter_mut().enumerate() {
                    let ctx = topo.curve_context(si, &parent);
                    let selected = match selection_field {
                        Some(sel) => sel.eval(&ctx) > 0.5,
                        None => true,
                    };
                    if selected {
                        stroke.opacity = opacity_field.eval(&ctx).clamp(0.0, 1.0) as f32;
                    }
                }
                GeoValue::GreasePencil(gp)
            }
            GeoNodeKind::SetGreasePencilSoftness {
                grease_pencil,
                softness_field,
                selection_field,
            } => {
                let mut gp = self
                    .eval_grease_pencil(grease_pencil, external, visiting, cache)
                    .map_err(|e| format!("[CHECK] SetGreasePencilSoftness '{node_id}': {e}"))?;
                let splines: Vec<Vec<Vec3>> =
                    gp.strokes.iter().map(|s| s.points.clone()).collect();
                let topo = std::sync::Arc::new(CurveTopology::with_types(
                    &splines,
                    vec![CurveSplineType::Poly.code(); splines.len()],
                    Vec::new(),
                    Vec::new(),
                ));
                let parent = FieldContext {
                    curve_topology: Some(topo.clone()),
                    ..Default::default()
                };
                let mut global = 0usize;
                for stroke in &mut gp.strokes {
                    for pi in 0..stroke.points.len() {
                        let ctx = topo.point_context(global, &parent);
                        global += 1;
                        let selected = match selection_field {
                            Some(sel) => sel.eval(&ctx) > 0.5,
                            None => true,
                        };
                        if selected {
                            stroke.softness[pi] = softness_field.eval(&ctx).max(0.0) as f32;
                        }
                    }
                }
                GeoValue::GreasePencil(gp)
            }
            GeoNodeKind::SetGreasePencilDepthMode { grease_pencil, mode } => {
                let depth_3d = match mode.trim().to_ascii_lowercase().as_str() {
                    "layers_2d" => false,
                    "location_3d" => true,
                    other => {
                        return Err(format!(
                            "[CHECK] SetGreasePencilDepthMode '{node_id}': unknown mode '{other}' (expected layers_2d or location_3d)"
                        ))
                    }
                };
                let mut gp = self
                    .eval_grease_pencil(grease_pencil, external, visiting, cache)
                    .map_err(|e| format!("[CHECK] SetGreasePencilDepthMode '{node_id}': {e}"))?;
                gp.depth_order_3d = depth_3d;
                GeoValue::GreasePencil(gp)
            }
            GeoNodeKind::FieldAverage { input, field } => {
                GeoValue::Float(reduce_field_over_mesh(
                    self,
                    input,
                    field,
                    external,
                    visiting,
                    cache,
                    FieldReduction::Average,
                )?)
            }
            GeoNodeKind::FieldMin { input, field } => {
                GeoValue::Float(reduce_field_over_mesh(
                    self,
                    input,
                    field,
                    external,
                    visiting,
                    cache,
                    FieldReduction::Min,
                )?)
            }
            GeoNodeKind::FieldMax { input, field } => {
                GeoValue::Float(reduce_field_over_mesh(
                    self,
                    input,
                    field,
                    external,
                    visiting,
                    cache,
                    FieldReduction::Max,
                )?)
            }
            GeoNodeKind::CurvePrimitiveQuadraticBezier {
                start,
                handle,
                end,
                resolution,
            } => {
                let s = Vec3::new(start[0], start[1], start[2]);
                let h = Vec3::new(handle[0], handle[1], handle[2]);
                let e = Vec3::new(end[0], end[1], end[2]);
                // Quadratic -> cubic conversion: c1 = s + 2/3 (h-s), c2 = e + 2/3 (h-e).
                let c1 = s + (h - s) * (2.0 / 3.0);
                let c2 = e + (h - e) * (2.0 / 3.0);
                attributed_curve_value(
                    crate::core::curves::eval_bezier_3d(&[s, c1, c2, e], (*resolution).clamp(1, 4096))?,
                    CurveSplineType::Bezier,
                )
            }
            GeoNodeKind::MeshToVolume { mesh, voxel_size } => {
                let m = Self::coerce_to_mesh(self.eval_node(mesh, external, visiting, cache)?)?;
                let voxel = (*voxel_size).clamp(0.01, 10.0);
                let (min, max) = mesh_bounds(&m)
                    .ok_or("[CHECK] MeshToVolume needs a non-empty mesh")?;
                let dims = [
                    (((max.x - min.x) / voxel).ceil() as usize).clamp(1, 64),
                    (((max.y - min.y) / voxel).ceil() as usize).clamp(1, 64),
                    (((max.z - min.z) / voxel).ceil() as usize).clamp(1, 64),
                ];
                let mut density = Vec::with_capacity(dims[0] * dims[1] * dims[2]);
                for iz in 0..dims[2] {
                    for iy in 0..dims[1] {
                        for ix in 0..dims[0] {
                            let p = Vec3::new(
                                min.x + (ix as f64 + 0.5) * voxel,
                                min.y + (iy as f64 + 0.5) * voxel,
                                min.z + (iz as f64 + 0.5) * voxel,
                            );
                            density.push(if point_in_mesh(&m, p) { 1.0 } else { 0.0 });
                        }
                    }
                }
                GeoValue::Volume(
                    crate::core::model::geometry_set::VolumeGrid::new(min, voxel, dims, density)?,
                )
            }
            GeoNodeKind::VolumeToMesh { volume, threshold } => {
                let GeoValue::Volume(grid) = self.eval_node(volume, external, visiting, cache)? else {
                    return Err(format!("[CHECK] VolumeToMesh '{node_id}' expected Volume input"));
                };
                let max_corner = Vec3::new(
                    grid.origin.x + grid.dims[0] as f64 * grid.voxel_size,
                    grid.origin.y + grid.dims[1] as f64 * grid.voxel_size,
                    grid.origin.z + grid.dims[2] as f64 * grid.voxel_size,
                );
                let sample_grid = grid.clone();
                let thr = *threshold;
                GeoValue::Mesh(crate::core::sdf::extract_sdf_field(
                    grid.origin,
                    max_corner,
                    grid.voxel_size,
                    move |p| thr - sample_grid.sample(p) as f64,
                    1,
                    1,
                )?)
            }
            GeoNodeKind::PointsToVolume { points, voxel_size } => {
                let GeoValue::Points(samples) = self.eval_node(points, external, visiting, cache)? else {
                    return Err(format!("[CHECK] PointsToVolume '{node_id}' expected Points input"));
                };
                if samples.is_empty() {
                    return Err("[CHECK] PointsToVolume needs at least one point".into());
                }
                let voxel = (*voxel_size).clamp(0.01, 10.0);
                let mut min = samples[0].pos;
                let mut max = samples[0].pos;
                for s in &samples {
                    min.x = min.x.min(s.pos.x);
                    min.y = min.y.min(s.pos.y);
                    min.z = min.z.min(s.pos.z);
                    max.x = max.x.max(s.pos.x);
                    max.y = max.y.max(s.pos.y);
                    max.z = max.z.max(s.pos.z);
                }
                let origin = Vec3::new(
                    (min.x / voxel).floor() * voxel,
                    (min.y / voxel).floor() * voxel,
                    (min.z / voxel).floor() * voxel,
                );
                let dims = [
                    (((max.x - origin.x) / voxel).ceil() as usize).clamp(1, 64),
                    (((max.y - origin.y) / voxel).ceil() as usize).clamp(1, 64),
                    (((max.z - origin.z) / voxel).ceil() as usize).clamp(1, 64),
                ];
                let mut density = vec![0.0f32; dims[0] * dims[1] * dims[2]];
                for s in &samples {
                    let ix = (((s.pos.x - origin.x) / voxel).floor() as usize).min(dims[0] - 1);
                    let iy = (((s.pos.y - origin.y) / voxel).floor() as usize).min(dims[1] - 1);
                    let iz = (((s.pos.z - origin.z) / voxel).floor() as usize).min(dims[2] - 1);
                    density[ix + dims[0] * (iy + dims[1] * iz)] += 1.0;
                }
                GeoValue::Volume(
                    crate::core::model::geometry_set::VolumeGrid::new(origin, voxel, dims, density)?,
                )
            }
            GeoNodeKind::SdfSphereVolume {
                center,
                radius,
                voxel_size,
                padding,
            } => {
                let voxel = (*voxel_size).clamp(0.005, 10.0);
                let r = (*radius).max(1e-6);
                let c = Vec3::new(center[0], center[1], center[2]);
                let pad = (*padding).max(0.0);
                let origin = Vec3::new(c.x - r - pad, c.y - r - pad, c.z - r - pad);
                let dims = [
                    (((2.0 * (r + pad)) / voxel).ceil() as usize).clamp(1, 64),
                    (((2.0 * (r + pad)) / voxel).ceil() as usize).clamp(1, 64),
                    (((2.0 * (r + pad)) / voxel).ceil() as usize).clamp(1, 64),
                ];
                let mut density = Vec::with_capacity(dims[0] * dims[1] * dims[2]);
                for iz in 0..dims[2] {
                    for iy in 0..dims[1] {
                        for ix in 0..dims[0] {
                            let p = Vec3::new(
                                origin.x + (ix as f64 + 0.5) * voxel,
                                origin.y + (iy as f64 + 0.5) * voxel,
                                origin.z + (iz as f64 + 0.5) * voxel,
                            );
                            let d = (p - c).len() - r;
                            let t = (0.5 - d / (2.0 * voxel)).clamp(0.0, 1.0);
                            density.push((t * t * (3.0 - 2.0 * t)) as f32);
                        }
                    }
                }
                GeoValue::Volume(
                    crate::core::model::geometry_set::VolumeGrid::new(origin, voxel, dims, density)?,
                )
            }
            GeoNodeKind::SdfBoxVolume {
                min,
                max,
                voxel_size,
                padding,
            } => {
                let voxel = (*voxel_size).clamp(0.005, 10.0);
                let bmin = Vec3::new(min[0], min[1], min[2]);
                let bmax = Vec3::new(max[0], max[1], max[2]);
                let pad = (*padding).max(0.0);
                let origin = Vec3::new(bmin.x - pad, bmin.y - pad, bmin.z - pad);
                let span = bmax - bmin + Vec3::new(pad * 2.0, pad * 2.0, pad * 2.0);
                let dims = [
                    ((span.x / voxel).ceil() as usize).clamp(1, 64),
                    ((span.y / voxel).ceil() as usize).clamp(1, 64),
                    ((span.z / voxel).ceil() as usize).clamp(1, 64),
                ];
                let half = (bmax - bmin) * 0.5;
                let center = (bmin + bmax) * 0.5;
                let mut density = Vec::with_capacity(dims[0] * dims[1] * dims[2]);
                for iz in 0..dims[2] {
                    for iy in 0..dims[1] {
                        for ix in 0..dims[0] {
                            let p = Vec3::new(
                                origin.x + (ix as f64 + 0.5) * voxel,
                                origin.y + (iy as f64 + 0.5) * voxel,
                                origin.z + (iz as f64 + 0.5) * voxel,
                            );
                            // Axis-aligned box SDF.
                            let q = Vec3::new(
                                (p.x - center.x).abs() - half.x,
                                (p.y - center.y).abs() - half.y,
                                (p.z - center.z).abs() - half.z,
                            );
                            let outside = Vec3::new(q.x.max(0.0), q.y.max(0.0), q.z.max(0.0)).len();
                            let inside = q.x.max(q.y).max(q.z).min(0.0);
                            let d = outside + inside;
                            let t = (0.5 - d / (2.0 * voxel)).clamp(0.0, 1.0);
                            density.push((t * t * (3.0 - 2.0 * t)) as f32);
                        }
                    }
                }
                GeoValue::Volume(
                    crate::core::model::geometry_set::VolumeGrid::new(origin, voxel, dims, density)?,
                )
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

    #[test]
    fn ico_circle_line_distribute_and_conversions_work() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "ico".into(),
            GeoNodeKind::MeshPrimitiveIcoSphere { radius: 2.0, subdivisions: 1 },
        );
        nodes.insert(
            "disc".into(),
            GeoNodeKind::MeshPrimitiveCircle { radius: 1.5, vertices: 8 },
        );
        nodes.insert(
            "line".into(),
            GeoNodeKind::MeshPrimitiveLine { start: [0.0, 0.0, 0.0], end: [1.0, 2.0, 3.0] },
        );
        nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
        nodes.insert(
            "grid_pts".into(),
            GeoNodeKind::DistributePointsInGrid {
                mesh: "cube".into(),
                grid_resolution: [4, 4, 4],
            },
        );
        nodes.insert(
            "vol_pts".into(),
            GeoNodeKind::DistributePointsInVolume {
                mesh: "cube".into(),
                count: 8,
                seed: 5,
            },
        );
        nodes.insert(
            "curve_pts".into(),
            GeoNodeKind::PointsToCurves { points: "vol_pts".into() },
        );
        nodes.insert(
            "inst".into(),
            GeoNodeKind::GeometryToInstance { geometry: "cube".into() },
        );
        nodes.insert(
            "realized".into(),
            GeoNodeKind::RealizeInstances { instances: "inst".into() },
        );

        let eval = |id: &str| {
            GeometryNodeGraph {
                nodes: nodes.clone(),
                output_node: id.into(),
            }
            .evaluate_mesh(&BTreeMap::new())
            .unwrap()
        };

        let ico = eval("ico");
        assert!(ico.verts.len() >= 42, "icosphere subdiv1 verts {}", ico.verts.len());
        for v in &ico.verts {
            assert!((v.len() - 2.0).abs() < 1e-6, "ico vertex on sphere: {v:?}");
        }

        let disc = eval("disc");
        assert_eq!(disc.verts.len(), 9);
        assert_eq!(disc.faces.len(), 8);

        let line = eval("line");
        assert_eq!(line.verts.len(), 2);
        assert!(line.faces.is_empty());

        // Grid distribution inside the 2x2x2 cube keeps interior points only.
        let grid_graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "grid_pts".into(),
        };
        // Points output cannot coerce to mesh; use PointsToCurves wrapper to observe.
        let mut wrap_nodes = nodes.clone();
        wrap_nodes.insert(
            "grid_curve".into(),
            GeoNodeKind::PointsToCurves { points: "grid_pts".into() },
        );
        wrap_nodes.insert(
            "grid_fill".into(),
            GeoNodeKind::FillCurve { curve: "grid_curve".into() },
        );
        let grid_mesh = GeometryNodeGraph {
            nodes: wrap_nodes,
            output_node: "grid_fill".into(),
        }
        .evaluate_mesh(&BTreeMap::new())
        .unwrap();
        assert!(grid_mesh.verts.len() > 10, "grid points inside cube: {}", grid_mesh.verts.len());
        for v in &grid_mesh.verts {
            assert!(v.x.abs() <= 1.0 + 1e-9 && v.y.abs() <= 1.0 + 1e-9 && v.z.abs() <= 1.0 + 1e-9);
        }
        let _ = grid_graph;

        let realized = eval("realized");
        assert!(!realized.verts.is_empty() && !realized.faces.is_empty());

        // MeshToCurve on an open disc (fan mesh has a boundary ring).
        let mut sheet_nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        sheet_nodes.insert(
            "disc".into(),
            GeoNodeKind::MeshPrimitiveCircle { radius: 1.0, vertices: 8 },
        );
        sheet_nodes.insert(
            "bcurve".into(),
            GeoNodeKind::MeshToCurve { mesh: "disc".into() },
        );
        sheet_nodes.insert(
            "bfill".into(),
            GeoNodeKind::FillCurve { curve: "bcurve".into() },
        );
        let sheet_mesh = GeometryNodeGraph {
            nodes: sheet_nodes,
            output_node: "bfill".into(),
        }
        .evaluate_mesh(&BTreeMap::new())
        .unwrap();
        assert!(!sheet_mesh.faces.is_empty());
    }

    #[test]
    fn attribute_nodes_rename_remove_blur_evaluate_transfer_and_quad_bezier() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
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
            "blurred".into(),
            GeoNodeKind::BlurAttribute { input: "store".into(), name: "px".into(), iterations: 2 },
        );
        nodes.insert(
            "renamed".into(),
            GeoNodeKind::RenameAttribute {
                input: "blurred".into(),
                old_name: "px".into(),
                new_name: "wx".into(),
            },
        );
        nodes.insert(
            "onface".into(),
            GeoNodeKind::EvaluateOnDomain {
                input: "renamed".into(),
                attribute: "wx".into(),
                domain: "face".into(),
            },
        );
        nodes.insert(
            "quad".into(),
            GeoNodeKind::CurvePrimitiveQuadraticBezier {
                start: [0.0, 0.0, 0.0],
                handle: [0.5, 1.0, 0.0],
                end: [1.0, 0.0, 0.0],
                resolution: 8,
            },
        );
        nodes.insert(
            "quad_fill".into(),
            GeoNodeKind::FillCurve { curve: "quad".into() },
        );
        let graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "onface".into(),
        };
        let mesh = graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!mesh.faces.is_empty());

        let quad_graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "quad_fill".into(),
        };
        let quad_mesh = quad_graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!quad_mesh.faces.is_empty());

        // TransferAttributeNode: copy wx from the "onface" branch into a fresh cube.
        let mut tnodes = nodes.clone();
        tnodes.insert(
            "tx".into(),
            GeoNodeKind::TransferAttributeNode {
                input: "cube".into(),
                source: "onface".into(),
                attribute: "wx".into(),
            },
        );
        let tgraph = GeometryNodeGraph {
            nodes: tnodes,
            output_node: "tx".into(),
        };
        assert!(tgraph.evaluate_mesh(&BTreeMap::new()).is_ok());

        let mut rnodes = nodes.clone();
        rnodes.insert(
            "rm".into(),
            GeoNodeKind::RemoveAttribute { input: "renamed".into(), name: "wx".into() },
        );
        let rgraph = GeometryNodeGraph {
            nodes: rnodes,
            output_node: "rm".into(),
        };
        assert!(rgraph.evaluate_mesh(&BTreeMap::new()).is_ok());
    }

    #[test]
    fn volume_roundtrip_and_uv_fields_work() {
        // UV fields via evaluate_on_domain on a set whose face carries UVs.
        let mut set = crate::core::model::geometry_set::GeometrySet::with_mesh(
            crate::core::model::primitives::make_box(2.0, 2.0, 2.0, 1),
        );
        set.mesh.as_mut().unwrap().faces[0].uvs = vec![[0.25, 0.75]; 4];
        let uxs = super::geometry_set_ops::evaluate_on_domain(
            &set,
            "mesh",
            crate::core::attributes::AttributeDomain::FaceCorner,
            &FieldExpr::UvX,
            0,
        )
        .unwrap();
        assert!(uxs.iter().take(4).all(|v| (*v - 0.25).abs() < 1e-9), "face0 corner uvs: {uxs:?}");

        // Cube -> MeshToVolume -> VolumeToMesh roundtrip produces a closed-ish mesh.
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
        nodes.insert(
            "vol".into(),
            GeoNodeKind::MeshToVolume { mesh: "cube".into(), voxel_size: 0.4 },
        );
        nodes.insert(
            "back".into(),
            GeoNodeKind::VolumeToMesh { volume: "vol".into(), threshold: 0.5 },
        );
        nodes.insert(
            "pts".into(),
            GeoNodeKind::MeshToPoints { mesh: "cube".into() },
        );
        nodes.insert(
            "pvol".into(),
            GeoNodeKind::PointsToVolume { points: "pts".into(), voxel_size: 0.5 },
        );
        let graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "back".into(),
        };
        let roundtrip = graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!roundtrip.faces.is_empty() && !roundtrip.verts.is_empty());
        let span = roundtrip.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max)
            - roundtrip.verts.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
        assert!(span > 1.0 && span < 3.6, "roundtrip x span {span}");

        // PointsToVolume alone errors at the mesh sink (volume cannot coerce) but parses.
        let pvol_graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "pvol".into(),
        };
        assert!(pvol_graph.evaluate_mesh(&BTreeMap::new()).is_err());
    }

    #[test]
    fn field_reduction_nodes_average_min_max_and_topology_fields() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
        nodes.insert(
            "avg".into(),
            GeoNodeKind::FieldAverage {
                input: "cube".into(),
                field: Box::new(FieldExpr::PosX),
            },
        );
        nodes.insert(
            "maxx".into(),
            GeoNodeKind::FieldMax {
                input: "cube".into(),
                field: Box::new(FieldExpr::PosX),
            },
        );
        nodes.insert(
            "minnc".into(),
            GeoNodeKind::FieldMin {
                input: "cube".into(),
                field: Box::new(FieldExpr::NeighborCount),
            },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "avg".into(),
        };
        let eval_float = |id: &str| -> f64 {
            let val = graph
                .eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
                .unwrap();
            match val {
                GeoValue::Float(v) => v,
                _ => panic!("expected Float for {id}"),
            }
        };
        assert!(eval_float("avg").abs() < 1e-9, "symmetric box PosX average is 0");
        assert!((eval_float("maxx") - 1.0).abs() < 1e-9);
        assert!((eval_float("minnc") - 3.0).abs() < 1e-9, "shared box corners have degree 3");
    }

    #[test]
    fn topology_fields_and_cross_geometry_sample_evaluate_nodes_work() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
        nodes.insert(
            "linesrc".into(),
            GeoNodeKind::MeshPrimitiveLine { start: [10.0, 0.0, 0.0], end: [20.0, 0.0, 0.0] },
        );
        nodes.insert(
            "fof".into(),
            GeoNodeKind::StoreNamedAttribute {
                input: "cube".into(),
                name: "fof".into(),
                domain: "corner".into(),
                value_field: Box::new(FieldExpr::FaceOfCorner { corner_index: None }),
            },
        );
        nodes.insert(
            "voc".into(),
            GeoNodeKind::StoreNamedAttribute {
                input: "cube".into(),
                name: "voc".into(),
                domain: "corner".into(),
                value_field: Box::new(FieldExpr::VertexOfCorner { corner_index: None }),
            },
        );
        nodes.insert(
            "covt".into(),
            GeoNodeKind::StoreNamedAttribute {
                input: "cube".into(),
                name: "covt".into(),
                domain: "point".into(),
                value_field: Box::new(FieldExpr::CornersOfVertexTotal { vertex_index: None }),
            },
        );
        nodes.insert(
            "sampled".into(),
            GeoNodeKind::SampleIndex {
                input: "cube".into(),
                geometry: "linesrc".into(),
                dest_attribute: "sx".into(),
                domain: "point".into(),
                index_field: Box::new(FieldExpr::Mod {
                    a: Box::new(FieldExpr::Index),
                    b: Box::new(FieldExpr::Const { value: 2.0 }),
                }),
                value_field: Box::new(FieldExpr::PosX),
                clamp: false,
            },
        );
        nodes.insert(
            "sampled_oob".into(),
            GeoNodeKind::SampleIndex {
                input: "cube".into(),
                geometry: "linesrc".into(),
                dest_attribute: "sx".into(),
                domain: "point".into(),
                index_field: Box::new(FieldExpr::Const { value: 99.0 }),
                value_field: Box::new(FieldExpr::PosX),
                clamp: false,
            },
        );
        nodes.insert(
            "sampled_clamp".into(),
            GeoNodeKind::SampleIndex {
                input: "cube".into(),
                geometry: "linesrc".into(),
                dest_attribute: "sx".into(),
                domain: "point".into(),
                index_field: Box::new(FieldExpr::Const { value: 99.0 }),
                value_field: Box::new(FieldExpr::PosX),
                clamp: true,
            },
        );
        nodes.insert(
            "reversed".into(),
            GeoNodeKind::EvaluateAtIndex {
                input: "cube".into(),
                dest_attribute: "rev".into(),
                domain: "point".into(),
                index_field: Box::new(FieldExpr::Sub {
                    a: Box::new(FieldExpr::Const { value: 7.0 }),
                    b: Box::new(FieldExpr::Index),
                }),
                value_field: Box::new(FieldExpr::PosX),
                clamp: false,
            },
        );
        nodes.insert(
            "facearea".into(),
            GeoNodeKind::EvaluateAtIndex {
                input: "cube".into(),
                dest_attribute: "fa".into(),
                domain: "face".into(),
                index_field: Box::new(FieldExpr::Const { value: 0.0 }),
                value_field: Box::new(FieldExpr::FaceArea),
                clamp: false,
            },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "fof".into(),
        };
        let eval_attr = |id: &str, name: &str| -> Vec<f64> {
            match graph
                .eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
                .unwrap()
            {
                GeoValue::Attributed { attributes, .. } => match &attributes.get(name).unwrap().storage {
                    AttributeStorage::Float(v) => v.clone(),
                    other => panic!("expected Float attribute {name}, got {other:?}"),
                },
                other => panic!("expected Attributed for {id}, got {:?}", std::mem::discriminant(&other)),
            }
        };

        // Corner-domain topology stores (24 corners of the box).
        let fof = eval_attr("fof", "fof");
        assert_eq!(fof.len(), 24);
        assert_eq!(&fof[0..4], &[0.0, 0.0, 0.0, 0.0]);
        assert_eq!(&fof[20..24], &[5.0, 5.0, 5.0, 5.0]);
        let voc = eval_attr("voc", "voc");
        let cube_mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let expected_voc: Vec<f64> = cube_mesh
            .faces
            .iter()
            .flat_map(|f| f.verts.iter().map(|&v| v as f64))
            .collect();
        assert_eq!(voc, expected_voc);

        // Point-domain totals.
        let covt = eval_attr("covt", "covt");
        assert_eq!(covt, vec![3.0; cube_mesh.verts.len()]);

        // Cross-geometry SampleIndex by source PosX.
        assert_eq!(eval_attr("sampled", "sx"), vec![10.0, 20.0, 10.0, 20.0, 10.0, 20.0, 10.0, 20.0]);
        assert!(eval_attr("sampled_oob", "sx").iter().all(|&v| v == 0.0));
        assert!(eval_attr("sampled_clamp", "sx").iter().all(|&v| v == 20.0));

        // Same-mesh EvaluateAtIndex (reversed point PosX, face-domain area gather).
        let expected_rev: Vec<f64> = cube_mesh.verts.iter().rev().map(|v| v.x).collect();
        assert_eq!(eval_attr("reversed", "rev"), expected_rev);
        assert_eq!(eval_attr("facearea", "fa"), vec![4.0; 6]);
    }

    #[test]
    fn vector_color_rotation_field_expressions_work() {
        let ctx = FieldContext {
            index: 0,
            count: 1,
            pos: Vec3::new(3.0, 4.0, 0.0),
            normal: Vec3::Z,
            seed: 0,
            ..Default::default()
        };
        let const_vec = |x: f64, y: f64, z: f64| {
            Box::new(VectorFieldExpr::ConstVec { value: [x, y, z] })
        };
        // Combine / separate roundtrip and basic vector math.
        let combined = VectorFieldExpr::CombineXYZ {
            x: Box::new(FieldExpr::PosX),
            y: Box::new(FieldExpr::PosY),
            z: Box::new(FieldExpr::Const { value: 7.0 }),
        };
        assert_eq!(FieldExpr::VecX { inner: Box::new(combined.clone()) }.eval(&ctx), 3.0);
        assert_eq!(FieldExpr::VecY { inner: Box::new(combined.clone()) }.eval(&ctx), 4.0);
        assert_eq!(FieldExpr::VecZ { inner: Box::new(combined) }.eval(&ctx), 7.0);
        assert_eq!(
            FieldExpr::VecComponent {
                inner: Box::new(VectorFieldExpr::Position),
                index: Box::new(FieldExpr::Const { value: 1.0 }),
            }
            .eval(&ctx),
            4.0
        );
        assert_eq!(
            FieldExpr::VecComponent {
                inner: Box::new(VectorFieldExpr::Position),
                index: Box::new(FieldExpr::Const { value: 9.0 }),
            }
            .eval(&ctx),
            0.0,
            "out-of-range component index yields 0"
        );
        assert_eq!(FieldExpr::VecLength { inner: Box::new(VectorFieldExpr::Position) }.eval(&ctx), 5.0);
        assert_eq!(
            FieldExpr::VecDot {
                a: Box::new(VectorFieldExpr::Position),
                b: const_vec(1.0, 0.0, 0.0),
            }
            .eval(&ctx),
            3.0
        );
        let cross_z = VectorFieldExpr::CrossVec { a: const_vec(1.0, 0.0, 0.0), b: const_vec(0.0, 1.0, 0.0) };
        assert_eq!(cross_z.eval_vec(&ctx), Vec3::Z);
        let normalized_len = VectorFieldExpr::NormalizeVec { inner: Box::new(VectorFieldExpr::Position) };
        assert!((normalized_len.eval_vec(&ctx).len() - 1.0).abs() < 1e-12);
        let zero_norm = VectorFieldExpr::NormalizeVec { inner: const_vec(0.0, 0.0, 0.0) };
        assert_eq!(zero_norm.eval_vec(&ctx), Vec3::ZERO);

        // Color combine/separate and vector<->color conversions.
        let color = ColorFieldExpr::CombineColor {
            r: Box::new(FieldExpr::Const { value: 0.25 }),
            g: Box::new(FieldExpr::Const { value: 0.5 }),
            b: Box::new(FieldExpr::Const { value: 0.75 }),
            a: Box::new(FieldExpr::Const { value: 0.125 }),
        };
        assert_eq!(FieldExpr::ColorRed { inner: Box::new(color.clone()) }.eval(&ctx), 0.25);
        assert_eq!(FieldExpr::ColorBlue { inner: Box::new(color.clone()) }.eval(&ctx), 0.75);
        assert_eq!(FieldExpr::ColorAlpha { inner: Box::new(color.clone()) }.eval(&ctx), 0.125);
        let from_color = VectorFieldExpr::FromColor { inner: Box::new(color) };
        assert_eq!(from_color.eval_vec(&ctx), Vec3::new(0.25, 0.5, 0.75));
        let alpha_of_vec = ColorFieldExpr::FromVector { inner: Box::new(VectorFieldExpr::Position) };
        assert_eq!(FieldExpr::ColorAlpha { inner: Box::new(alpha_of_vec) }.eval(&ctx), 1.0);

        // Rotation: Euler XYZ -> quaternion -> rotate vector -> back to Euler.
        let half_pi = std::f64::consts::FRAC_PI_2;
        let z90 = RotationFieldExpr::EulerToRotation {
            euler: Box::new(VectorFieldExpr::CombineXYZ {
                x: Box::new(FieldExpr::Const { value: 0.0 }),
                y: Box::new(FieldExpr::Const { value: 0.0 }),
                z: Box::new(FieldExpr::Const { value: half_pi }),
            }),
        };
        assert!((FieldExpr::RotationEulerZ { inner: Box::new(z90.clone()) }.eval(&ctx) - half_pi).abs() < 1e-9);
        let rotated = VectorFieldExpr::RotateByRotation {
            vector: const_vec(1.0, 0.0, 0.0),
            rotation: Box::new(z90.clone()),
        };
        let rv = rotated.eval_vec(&ctx);
        assert!(rv.x.abs() < 1e-9 && (rv.y - 1.0).abs() < 1e-9 && rv.z.abs() < 1e-9, "rotated X is Y: {rv:?}");
        let axis_angle = RotationFieldExpr::AxisAngleToRotation {
            axis: const_vec(0.0, 0.0, 2.0),
            angle: Box::new(FieldExpr::Const { value: half_pi }),
        };
        let aa_q = axis_angle.eval_rotation(&ctx);
        let z90_q = z90.eval_rotation(&ctx);
        assert!(
            aa_q.iter().zip(z90_q.iter()).all(|(a, b)| (a - b).abs() < 1e-9),
            "axis-angle Z90 matches Euler Z90: {aa_q:?} vs {z90_q:?}"
        );
        // General Euler roundtrip.
        let euler = VectorFieldExpr::CombineXYZ {
            x: Box::new(FieldExpr::Const { value: 0.3 }),
            y: Box::new(FieldExpr::Const { value: -0.5 }),
            z: Box::new(FieldExpr::Const { value: 1.0 }),
        };
        let back = VectorFieldExpr::RotationToEuler {
            inner: Box::new(RotationFieldExpr::EulerToRotation { euler: Box::new(euler) }),
        };
        let bv = back.eval_vec(&ctx);
        assert!((bv.x - 0.3).abs() < 1e-9 && (bv.y + 0.5).abs() < 1e-9 && (bv.z - 1.0).abs() < 1e-9, "euler roundtrip: {bv:?}");
        // Inverse rotation cancels: q ⊗ q^-1 = identity quaternion.
        let ident = RotationFieldExpr::MulRotation {
            a: Box::new(z90.clone()),
            b: Box::new(RotationFieldExpr::InvertRotation { inner: Box::new(z90) }),
        };
        let iq = ident.eval_rotation(&ctx);
        assert!(iq[0].abs() > 0.999999 && iq[1].abs() < 1e-9 && iq[2].abs() < 1e-9 && iq[3].abs() < 1e-9, "q * q^-1 identity: {iq:?}");
    }

    #[test]
    fn vector_color_rotation_graph_nodes_work() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
        nodes.insert(
            "store_vec".into(),
            GeoNodeKind::StoreVectorAttribute {
                input: "cube".into(),
                name: "pos_copy".into(),
                domain: "point".into(),
                value_field: Box::new(VectorFieldExpr::Position),
            },
        );
        nodes.insert(
            "store_rot".into(),
            GeoNodeKind::StoreRotationAttribute {
                input: "cube".into(),
                name: "zrot".into(),
                domain: "point".into(),
                value_field: Box::new(RotationFieldExpr::EulerToRotation {
                    euler: Box::new(VectorFieldExpr::CombineXYZ {
                        x: Box::new(FieldExpr::Const { value: 0.0 }),
                        y: Box::new(FieldExpr::Const { value: 0.0 }),
                        z: Box::new(FieldExpr::Const { value: std::f64::consts::FRAC_PI_2 }),
                    }),
                }),
            },
        );
        nodes.insert(
            "sep_vec".into(),
            GeoNodeKind::SeparateVector {
                input: "cube".into(),
                domain: "point".into(),
                vector_field: Box::new(VectorFieldExpr::Position),
                dest_x: "sx".into(),
                dest_y: "sy".into(),
                dest_z: "sz".into(),
            },
        );
        nodes.insert(
            "comb_vec".into(),
            GeoNodeKind::CombineVector {
                input: "cube".into(),
                dest_attribute: "vx".into(),
                domain: "point".into(),
                x_field: Box::new(FieldExpr::PosX),
                y_field: Box::new(FieldExpr::Const { value: 0.0 }),
                z_field: Box::new(FieldExpr::Const { value: 0.0 }),
            },
        );
        nodes.insert(
            "sep_scale".into(),
            GeoNodeKind::SeparateScale {
                input: "cube".into(),
                domain: "point".into(),
                vector_field: Box::new(VectorFieldExpr::ConstVec { value: [2.0, 3.0, 4.0] }),
                dest_x: "scx".into(),
                dest_y: "scy".into(),
                dest_z: "scz".into(),
            },
        );
        nodes.insert(
            "sep_color".into(),
            GeoNodeKind::SeparateColor {
                input: "cube".into(),
                domain: "point".into(),
                color_field: Box::new(ColorFieldExpr::ConstColor { value: [0.25, 0.5, 0.75, 1.0] }),
                dest_r: "cr".into(),
                dest_g: "cg".into(),
                dest_b: "cb".into(),
                dest_a: "ca".into(),
                mode: "rgb".into(),
            },
        );
        nodes.insert(
            "sep_color_hsv".into(),
            GeoNodeKind::SeparateColor {
                input: "cube".into(),
                domain: "point".into(),
                color_field: Box::new(ColorFieldExpr::ConstColor { value: [1.0, 0.0, 0.0, 1.0] }),
                dest_r: "cr".into(),
                dest_g: "cg".into(),
                dest_b: "cb".into(),
                dest_a: "ca".into(),
                mode: "hsv".into(),
            },
        );
        nodes.insert(
            "comb_color".into(),
            GeoNodeKind::CombineColor {
                input: "cube".into(),
                dest_attribute: "col".into(),
                domain: "point".into(),
                red_field: Box::new(FieldExpr::Const { value: 1.0 }),
                green_field: Box::new(FieldExpr::Const { value: 0.5 }),
                blue_field: Box::new(FieldExpr::Const { value: 0.0 }),
                alpha_field: None,
            },
        );
        nodes.insert(
            "sep_rot".into(),
            GeoNodeKind::SeparateRotation {
                input: "cube".into(),
                domain: "point".into(),
                rotation_field: Box::new(RotationFieldExpr::AxisAngleToRotation {
                    axis: Box::new(VectorFieldExpr::ConstVec { value: [0.0, 0.0, 1.0] }),
                    angle: Box::new(FieldExpr::Const { value: std::f64::consts::FRAC_PI_2 }),
                }),
                dest_x: "rx".into(),
                dest_y: "ry".into(),
                dest_z: "rz".into(),
            },
        );
        nodes.insert(
            "comb_rot".into(),
            GeoNodeKind::CombineRotation {
                input: "cube".into(),
                dest_attribute: "rot".into(),
                domain: "point".into(),
                x_field: Box::new(FieldExpr::Const { value: 0.0 }),
                y_field: Box::new(FieldExpr::Const { value: 0.0 }),
                z_field: Box::new(FieldExpr::Const { value: std::f64::consts::FRAC_PI_2 }),
            },
        );
        nodes.insert(
            "lifted".into(),
            GeoNodeKind::SetPositionVector {
                input: "cube".into(),
                offset_field: Box::new(VectorFieldExpr::CombineXYZ {
                    x: Box::new(FieldExpr::Const { value: 0.0 }),
                    y: Box::new(FieldExpr::Const { value: 0.0 }),
                    z: Box::new(FieldExpr::Const { value: 0.5 }),
                }),
                selection_field: None,
            },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "store_vec".into(),
        };
        let eval_value = |id: &str| -> GeoValue {
            graph
                .eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
                .unwrap()
        };
        let attrs_of = |id: &str| -> GeometryAttributes {
            match eval_value(id) {
                GeoValue::Attributed { attributes, .. } => attributes,
                other => panic!("expected Attributed for {id}, got {:?}", std::mem::discriminant(&other)),
            }
        };
        let float_attr = |id: &str, name: &str| -> Vec<f64> {
            match &attrs_of(id).get(name).unwrap().storage {
                AttributeStorage::Float(v) => v.clone(),
                other => panic!("expected Float {name}, got {other:?}"),
            }
        };
        let cube_mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);

        // StoreVectorAttribute(Position) equals the vertices.
        match &attrs_of("store_vec").get("pos_copy").unwrap().storage {
            AttributeStorage::Float3(v) => assert_eq!(*v, cube_mesh.verts),
            other => panic!("expected Float3 pos_copy, got {other:?}"),
        }
        // StoreRotationAttribute(Z90) is [cos45, 0, 0, sin45] everywhere.
        let s45 = (std::f64::consts::FRAC_PI_4).sin_cos();
        match &attrs_of("store_rot").get("zrot").unwrap().storage {
            AttributeStorage::Quaternion(v) => assert!(
                v.iter().all(|q| (q[0] - s45.1).abs() < 1e-9 && q[1].abs() < 1e-9 && q[2].abs() < 1e-9 && (q[3] - s45.0).abs() < 1e-9),
                "zrot quats: {v:?}"
            ),
            other => panic!("expected Quaternion zrot, got {other:?}"),
        }
        // SeparateVector(Position) components match vertex coordinates.
        let expected_xs: Vec<f64> = cube_mesh.verts.iter().map(|v| v.x).collect();
        assert_eq!(float_attr("sep_vec", "sx"), expected_xs);
        // CombineVector(PosX,0,0) stores (x,0,0) triples.
        match &attrs_of("comb_vec").get("vx").unwrap().storage {
            AttributeStorage::Float3(v) => assert!(
                v.iter().zip(cube_mesh.verts.iter()).all(|(t, p)| t.x == p.x && t.y == 0.0 && t.z == 0.0),
                "combined vx: {v:?}"
            ),
            other => panic!("expected Float3 vx, got {other:?}"),
        }
        // SeparateScale(2,3,4) components are constant.
        assert!(float_attr("sep_scale", "scy").iter().all(|&v| v == 3.0));
        assert!(float_attr("sep_scale", "scz").iter().all(|&v| v == 4.0));
        // SeparateColor RGB components; HSV mode rejected.
        assert!(float_attr("sep_color", "cr").iter().all(|&v| v == 0.25));
        assert!(float_attr("sep_color", "ca").iter().all(|&v| v == 1.0));
        assert!(graph
            .eval_node("sep_color_hsv", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap_err()
            .contains("[CHECK]"));
        // CombineColor stores Color with default alpha 1.
        match &attrs_of("comb_color").get("col").unwrap().storage {
            AttributeStorage::Color(v) => assert!(
                v.iter().all(|c| c == &[1.0f32, 0.5, 0.0, 1.0]),
                "combined color: {v:?}"
            ),
            other => panic!("expected Color col, got {other:?}"),
        }
        // SeparateRotation(axis Z, 90deg) gives euler z = pi/2.
        assert!(float_attr("sep_rot", "rz")
            .iter()
            .all(|&v| (v - std::f64::consts::FRAC_PI_2).abs() < 1e-9));
        assert!(float_attr("sep_rot", "rx").iter().all(|&v| v.abs() < 1e-9));
        // CombineRotation(0,0,pi/2) stores quaternion attr.
        match &attrs_of("comb_rot").get("rot").unwrap().storage {
            AttributeStorage::Quaternion(v) => assert!(
                v.iter().all(|q| (q[0] - s45.1).abs() < 1e-9 && (q[3] - s45.0).abs() < 1e-9),
                "combined rotation: {v:?}"
            ),
            other => panic!("expected Quaternion rot, got {other:?}"),
        }
        // SetPositionVector lifts the box by +0.5 in Z.
        match eval_value("lifted") {
            GeoValue::Attributed { mesh, .. } => {
                let max_z = mesh.verts.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
                assert!((max_z - 1.5).abs() < 1e-9, "lifted max z {max_z}");
            }
            other => panic!("expected Attributed lifted, got {:?}", std::mem::discriminant(&other)),
        }
    }

    #[test]
    fn curve_topology_and_handle_graph_nodes_work() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "line".into(),
            GeoNodeKind::LineCurve {
                points: vec![[0.0, 0.0, 0.0], [3.0, 0.0, 0.0], [3.0, 4.0, 0.0]],
            },
        );
        nodes.insert(
            "store_sp".into(),
            GeoNodeKind::StoreCurveAttribute {
                curve: "line".into(),
                name: "sp".into(),
                domain: "point".into(),
                value_field: Box::new(FieldExpr::SplineParameter),
            },
        );
        nodes.insert(
            "store_idx".into(),
            GeoNodeKind::StoreCurveAttribute {
                curve: "line".into(),
                name: "idx".into(),
                domain: "point".into(),
                value_field: Box::new(FieldExpr::IndexInCurve { point_index: None }),
            },
        );
        nodes.insert(
            "store_radius".into(),
            GeoNodeKind::StoreCurveAttribute {
                curve: "line".into(),
                name: "radius".into(),
                domain: "point".into(),
                value_field: Box::new(FieldExpr::Const { value: 0.25 }),
            },
        );
        nodes.insert(
            "typed".into(),
            GeoNodeKind::SetCurveSplineType {
                curve: "line".into(),
                spline_type: "bezier".into(),
                selection_field: None,
            },
        );
        nodes.insert(
            "store_st".into(),
            GeoNodeKind::StoreCurveAttribute {
                curve: "typed".into(),
                name: "st".into(),
                domain: "point".into(),
                value_field: Box::new(FieldExpr::SplineType),
            },
        );
        nodes.insert(
            "bez".into(),
            GeoNodeKind::CurvePrimitiveBezierSegment {
                start: [0.0, 0.0, 0.0],
                start_handle: [0.0, 1.0, 0.0],
                end_handle: [1.0, 1.0, 0.0],
                end: [1.0, 0.0, 0.0],
                resolution: 4,
            },
        );
        nodes.insert(
            "handle_types".into(),
            GeoNodeKind::SetCurveHandleType {
                curve: "bez".into(),
                handle_type: "vector".into(),
                mode: "both".into(),
                selection_field: None,
            },
        );
        nodes.insert(
            "handles_moved".into(),
            GeoNodeKind::SetCurveHandles {
                curve: "bez".into(),
                mode: "left".into(),
                position_field: Box::new(VectorFieldExpr::ConstVec { value: [9.0, 9.0, 9.0] }),
                offset_field: None,
                selection_field: None,
            },
        );
        nodes.insert(
            "tube".into(),
            GeoNodeKind::CurveToMesh {
                curve: "store_radius".into(),
                radius: 0.1,
                tip_scale: 1.0,
                radial_segs: 6,
            },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "store_sp".into(),
        };
        let eval_value = |id: &str| -> GeoValue {
            graph
                .eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
                .unwrap()
        };
        let curve_attr = |id: &str, name: &str| -> Vec<f64> {
            match eval_value(id) {
                GeoValue::AttributedCurve { attributes, .. } => {
                    match &attributes.get(name).unwrap().storage {
                        AttributeStorage::Float(v) => v.clone(),
                        other => panic!("expected Float {name}, got {other:?}"),
                    }
                }
                other => panic!("expected AttributedCurve for {id}, got {:?}", std::mem::discriminant(&other)),
            }
        };

        // SplineParameter by arc length over the 3-4-5 polyline.
        let sp = curve_attr("store_sp", "sp");
        assert!((sp[0]).abs() < 1e-12 && (sp[1] - 3.0 / 7.0).abs() < 1e-12 && (sp[2] - 1.0).abs() < 1e-12, "sp: {sp:?}");
        assert_eq!(curve_attr("store_idx", "idx"), vec![0.0, 1.0, 2.0]);
        assert_eq!(curve_attr("store_radius", "radius"), vec![0.25, 0.25, 0.25]);
        // Spline type graph value: Bezier code 1 after SetCurveSplineType.
        match eval_value("typed") {
            GeoValue::AttributedCurve { spline_type, .. } => assert_eq!(spline_type, CurveSplineType::Bezier),
            other => panic!("expected AttributedCurve typed, got {:?}", std::mem::discriminant(&other)),
        }
        assert_eq!(curve_attr("store_st", "st"), vec![1.0, 1.0, 1.0]);
        // Bezier primitive carries Bezier type; handle types set for all points.
        match eval_value("handle_types") {
            GeoValue::AttributedCurve { spline_type, attributes, points, .. } => {
                assert_eq!(spline_type, CurveSplineType::Bezier);
                for side in ["handle_type_left", "handle_type_right"] {
                    match &attributes.get(side).unwrap().storage {
                        AttributeStorage::Int(v) => {
                            assert_eq!(v.len(), points.len());
                            assert!(v.iter().all(|&c| c == 2), "{side} all Vector(2): {v:?}");
                        }
                        other => panic!("expected Int {side}, got {other:?}"),
                    }
                }
            }
            other => panic!("expected AttributedCurve handle_types, got {:?}", std::mem::discriminant(&other)),
        }
        // SetCurveHandles left moves every left handle to (9,9,9).
        match eval_value("handles_moved") {
            GeoValue::AttributedCurve { handles_left, handles_right, points, .. } => {
                assert!(handles_left.iter().all(|h| *h == Vec3::new(9.0, 9.0, 9.0)), "left handles moved: {handles_left:?}");
                assert_eq!(handles_right, points, "right handles untouched");
            }
            other => panic!("expected AttributedCurve handles_moved, got {:?}", std::mem::discriminant(&other)),
        }
        // AttributedCurve still sweeps to mesh via coerce (attributes drop at boundary).
        let tube = GeometryNodeGraph {
            nodes: graph.nodes.clone(),
            output_node: "tube".into(),
        }
        .evaluate_mesh(&BTreeMap::new())
        .unwrap();
        assert!(!tube.faces.is_empty());
    }

    #[test]
    fn grease_pencil_geo_nodes_work() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "line".into(),
            GeoNodeKind::LineCurve {
                points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
            },
        );
        nodes.insert(
            "gp".into(),
            GeoNodeKind::CurvesToGreasePencil { curve: "line".into() },
        );
        nodes.insert(
            "colored".into(),
            GeoNodeKind::SetGreasePencilColor {
                grease_pencil: "gp".into(),
                mode: "stroke".into(),
                color_field: Box::new(ColorFieldExpr::CombineColor {
                    r: Box::new(FieldExpr::PosX),
                    g: Box::new(FieldExpr::Const { value: 0.0 }),
                    b: Box::new(FieldExpr::Const { value: 0.0 }),
                    a: Box::new(FieldExpr::Const { value: 1.0 }),
                }),
                opacity_field: None,
                selection_field: None,
            },
        );
        nodes.insert(
            "filled".into(),
            GeoNodeKind::SetGreasePencilColor {
                grease_pencil: "gp".into(),
                mode: "fill".into(),
                color_field: Box::new(ColorFieldExpr::ConstColor { value: [0.0, 1.0, 0.0, 1.0] }),
                opacity_field: Some(Box::new(FieldExpr::Const { value: 0.25 })),
                selection_field: None,
            },
        );
        nodes.insert(
            "soft".into(),
            GeoNodeKind::SetGreasePencilSoftness {
                grease_pencil: "gp".into(),
                softness_field: Box::new(FieldExpr::Index),
                selection_field: None,
            },
        );
        nodes.insert(
            "opaque".into(),
            GeoNodeKind::SetGreasePencilOpacity {
                grease_pencil: "gp".into(),
                opacity_field: Box::new(FieldExpr::Const { value: 0.5 }),
                selection_field: None,
            },
        );
        nodes.insert(
            "depth".into(),
            GeoNodeKind::SetGreasePencilDepthMode {
                grease_pencil: "gp".into(),
                mode: "location_3d".into(),
            },
        );
        nodes.insert(
            "back".into(),
            GeoNodeKind::GreasePencilToCurves {
                grease_pencil: "colored".into(),
                stroke_index: 0,
            },
        );
        nodes.insert(
            "bad_stroke".into(),
            GeoNodeKind::GreasePencilToCurves {
                grease_pencil: "gp".into(),
                stroke_index: 7,
            },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "gp".into(),
        };
        let eval_gp = |id: &str| -> GeoGreasePencil {
            match graph
                .eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
                .unwrap()
            {
                GeoValue::GreasePencil(gp) => gp,
                other => panic!("expected GreasePencil for {id}, got {:?}", std::mem::discriminant(&other)),
            }
        };

        let gp = eval_gp("gp");
        assert_eq!(gp.strokes.len(), 1);
        assert_eq!(gp.strokes[0].points.len(), 3);
        assert!(!gp.depth_order_3d);
        let colored = eval_gp("colored");
        assert_eq!(colored.strokes[0].colors[0], [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(colored.strokes[0].colors[1], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(colored.strokes[0].colors[2], [2.0, 0.0, 0.0, 1.0]);
        let filled = eval_gp("filled");
        assert_eq!(filled.strokes[0].fill_color, [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(filled.strokes[0].fill_opacity, 0.25);
        let soft = eval_gp("soft");
        assert_eq!(soft.strokes[0].softness, vec![0.0, 1.0, 2.0]);
        let opaque = eval_gp("opaque");
        assert_eq!(opaque.strokes[0].opacity, 0.5);
        let depth = eval_gp("depth");
        assert!(depth.depth_order_3d);
        // Roundtrip back to curve points.
        match graph
            .eval_node("back", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap()
        {
            GeoValue::Curve(pts) => {
                assert_eq!(pts, vec![Vec3::ZERO, Vec3::X, Vec3::new(2.0, 0.0, 0.0)]);
            }
            other => panic!("expected Curve back, got {:?}", std::mem::discriminant(&other)),
        }
        assert!(graph
            .eval_node("bad_stroke", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap_err()
            .contains("[CHECK]"));
    }

    #[test]
    fn sdf_volume_primitives_convert_to_mesh() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "sdf".into(),
            GeoNodeKind::SdfSphereVolume {
                center: [0.0, 0.0, 0.0],
                radius: 1.0,
                voxel_size: 0.25,
                padding: 0.5,
            },
        );
        nodes.insert(
            "back".into(),
            GeoNodeKind::VolumeToMesh { volume: "sdf".into(), threshold: 0.5 },
        );
        nodes.insert(
            "boxvol".into(),
            GeoNodeKind::SdfBoxVolume {
                min: [-0.5, -0.5, -0.5],
                max: [0.5, 0.5, 0.5],
                voxel_size: 0.25,
                padding: 0.25,
            },
        );
        nodes.insert(
            "boxback".into(),
            GeoNodeKind::VolumeToMesh { volume: "boxvol".into(), threshold: 0.5 },
        );
        let sphere_graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "back".into(),
        };
        let sphere_mesh = sphere_graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!sphere_mesh.faces.is_empty());
        let max_r = sphere_mesh.verts.iter().map(|v| v.len()).fold(0.0f64, f64::max);
        assert!(max_r > 0.8 && max_r < 1.4, "sphere volume mesh radius {max_r}");

        let box_graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "boxback".into(),
        };
        let box_mesh = box_graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!box_mesh.faces.is_empty());
    }
}
