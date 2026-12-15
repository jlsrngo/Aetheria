//! Mesh topology maps for topology fields (`geometry::nodes::topology`,
//! parity G38 split): `MeshTopology`, neighbor/boundary info, island ids,
//! and the shared vertex/face normal helpers.

use super::field::{FieldContext, FieldExpr};
use crate::core::math::Vec3;
use crate::core::PolyMesh;
use std::collections::BTreeMap;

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
    face_smooth: Vec<bool>,
    edge_smooth: Vec<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TopologyPickKind {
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
            face_areas.push(super::geometry_set_ops::face_area_of(mesh, fi));
            face_planar.push(super::geometry_set_ops::face_is_planar(mesh, fi, centroid, normal));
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
        let face_smooth: Vec<bool> = mesh
            .faces
            .iter()
            .map(|f| !f.has_tag("flat_shaded"))
            .collect();
        let edge_smooth: Vec<bool> = (0..edges.len())
            .map(|ei| {
                edge_faces
                    .get(&ei)
                    .is_some_and(|fs| !fs.is_empty() && fs.iter().all(|&fi| face_smooth[fi]))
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
            face_smooth,
            edge_smooth,
        }
    }

    pub fn total_corners(&self) -> usize {
        self.corner_face.len()
    }

    /// Whether face `fi` is smooth-shaded (`true` if not `flat_shaded`).
    pub fn face_is_smooth(&self, fi: usize) -> bool {
        self.face_smooth.get(fi).copied().unwrap_or(true)
    }

    /// Whether edge `ei` is smooth-shaded (`true` if all incident faces are smooth).
    pub fn edge_is_smooth(&self, ei: usize) -> bool {
        self.edge_smooth.get(ei).copied().unwrap_or(true)
    }

    pub(super) fn vert_pos(&self, vi: usize) -> Vec3 {
        self.verts.get(vi).copied().unwrap_or(Vec3::ZERO)
    }

    /// Unique neighboring faces of `face_i` (faces sharing an edge,
    /// excluding itself), for the Face Neighbors field.
    pub(super) fn face_neighbor_count(&self, face_i: usize) -> i64 {
        if face_i >= self.face_corner_start.len().saturating_sub(1) {
            return 0;
        }
        let mut set = std::collections::BTreeSet::new();
        for corner in self.face_corner_start[face_i]..self.face_corner_start[face_i + 1] {
            let ei = self.corner_next_edge[corner];
            if ei < 0 {
                continue;
            }
            for &c in &self.edge_corners[ei as usize] {
                let f = self.corner_face[c];
                if f != face_i {
                    set.insert(f);
                }
            }
        }
        set.len() as i64
    }

    /// Face group ids splitting faces at boundary edges (Blender
    /// *Edges to Face Groups*): faces are unioned across every edge
    /// whose boundary-field value is false; ids are reduced in order
    /// of first occurrence. `boundary_field=None` means every edge is
    /// a boundary (each face its own group).
    pub(super) fn face_group_ids(
        &self,
        boundary_field: Option<&FieldExpr>,
        parent: &FieldContext,
    ) -> Vec<i64> {
        fn find(parent: &mut [usize], mut x: usize) -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        }
        let nf = self.face_corner_start.len().saturating_sub(1);
        let mut uf_parent: Vec<usize> = (0..nf).collect();
        for ei in 0..self.edges.len() {
            let boundary = match boundary_field {
                Some(f) => f.eval(&self.edge_context(ei, parent)) > 0.5,
                None => true,
            };
            if boundary {
                continue;
            }
            let faces: Vec<usize> = self.edge_corners[ei]
                .iter()
                .map(|&c| self.corner_face[c])
                .collect();
            for pair in faces.windows(2) {
                let (ra, rb) = (find(&mut uf_parent, pair[0]), find(&mut uf_parent, pair[1]));
                if ra != rb {
                    uf_parent[rb] = ra;
                }
            }
        }
        let mut reduced: BTreeMap<usize, i64> = BTreeMap::new();
        let mut out = vec![0i64; nf];
        for fi in 0..nf {
            let root = find(&mut uf_parent, fi);
            let next_id = reduced.len() as i64;
            out[fi] = *reduced.entry(root).or_insert(next_id);
        }
        out
    }

    pub(super) fn corner_context(&self, corner: usize, parent: &FieldContext) -> FieldContext {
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

    pub(super) fn edge_context(&self, edge: usize, parent: &FieldContext) -> FieldContext {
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
    pub(super) fn pick(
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

    pub(super) fn pick_corner(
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

pub(crate) struct NeighborInfo {
    pub vert_counts: Vec<usize>,
    pub vert_boundary: Vec<bool>,
    pub face_counts: Vec<usize>,
    pub face_boundary: Vec<bool>,
    pub edge_boundary: Vec<bool>,
    pub edge_counts: Vec<usize>,
}

pub(crate) fn compute_neighbor_info(mesh: &PolyMesh) -> NeighborInfo {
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
            .map(|(_fi, face)| {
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

pub(crate) fn compute_island_ids(mesh: &PolyMesh) -> Vec<usize> {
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

pub(crate) fn vertex_normals(mesh: &PolyMesh) -> Vec<Vec3> {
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

pub(crate) fn face_centroid_normal(mesh: &PolyMesh, face_idx: usize) -> (Vec3, Vec3) {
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
