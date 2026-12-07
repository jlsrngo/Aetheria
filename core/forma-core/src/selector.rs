//! Persistent semantic & geometric selectors for faces and edges.
//!
//! Solves the Topological Naming Problem for LLM modeling: agents address geometry by
//! semantic tags, creation lineage, surface normals, dihedral angles, or spatial predicates
//! instead of ephemeral integer indices.

use crate::enhanced::uv_gbuffer::{extract_uv_seams, partition_uv_islands};
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FaceSelector {
    All,
    Top,
    Bottom,
    Front,
    Back,
    Left,
    Right,
    Sides,
    Normal { dir: Vec3, tol_deg: f64 },
    Tag(String),
    Op(u32),
    MatId(u16),
    MaterialName(String),
    Lineage(u64),
    UvIsland(u32),
    SpatialSphere { center: Vec3, radius: f64 },
    SpatialBox { min: Vec3, max: Vec3 },
    MaxZ,
    MinZ,
    MaxX,
    MinX,
    MaxY,
    MinY,
    CoordGt { axis: char, val: f64 },
    CoordLt { axis: char, val: f64 },
    And(Box<FaceSelector>, Box<FaceSelector>),
    Or(Box<FaceSelector>, Box<FaceSelector>),
    Not(Box<FaceSelector>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EdgeSelector {
    All,
    Vertical,
    Horizontal,
    TopRim,
    BottomRim,
    OuterRim,
    Sharp { min_deg: f64 },
    Boundary,
    UvSeam,
    OnFaces(FaceSelector),
    Between(FaceSelector, FaceSelector),
    And(Box<EdgeSelector>, Box<EdgeSelector>),
    Or(Box<EdgeSelector>, Box<EdgeSelector>),
    Not(Box<EdgeSelector>),
}

impl FaceSelector {
    pub fn parse_simple(s: &str) -> Result<Self, String> {
        let s = s.trim();
        match s.to_lowercase().as_str() {
            "all" | "*" => Ok(Self::All),
            "top" | "+z" => Ok(Self::Top),
            "bottom" | "bot" | "-z" => Ok(Self::Bottom),
            "front" | "-y" => Ok(Self::Front),
            "back" | "+y" => Ok(Self::Back),
            "left" | "-x" => Ok(Self::Left),
            "right" | "+x" => Ok(Self::Right),
            "sides" | "side" => Ok(Self::Sides),
            "max_z" => Ok(Self::MaxZ),
            "min_z" => Ok(Self::MinZ),
            "max_x" => Ok(Self::MaxX),
            "min_x" => Ok(Self::MinX),
            "max_y" => Ok(Self::MaxY),
            "min_y" => Ok(Self::MinY),
            _ => {
                if let Some(t) = s.strip_prefix("tag:") {
                    Ok(Self::Tag(t.to_string()))
                } else if let Some(rest) = s.strip_prefix("mat:") {
                    rest.trim().parse::<u16>().map(Self::MatId).map_err(|e| e.to_string())
                } else if let Some(rest) = s.strip_prefix("material:") {
                    Ok(Self::MaterialName(rest.trim().to_string()))
                } else if let Some(rest) = s.strip_prefix("lineage:") {
                    rest.trim().parse::<u64>().map(Self::Lineage).map_err(|e| e.to_string())
                } else if let Some(rest) = s.strip_prefix("island:") {
                    rest.trim().parse::<u32>().map(Self::UvIsland).map_err(|e| e.to_string())
                } else if let Some(rest) = s.strip_prefix("z>") {
                    rest.trim().parse::<f64>().map(|val| Self::CoordGt { axis: 'z', val }).map_err(|e| e.to_string())
                } else if let Some(rest) = s.strip_prefix("z<") {
                    rest.trim().parse::<f64>().map(|val| Self::CoordLt { axis: 'z', val }).map_err(|e| e.to_string())
                } else if let Some(rest) = s.strip_prefix("x>") {
                    rest.trim().parse::<f64>().map(|val| Self::CoordGt { axis: 'x', val }).map_err(|e| e.to_string())
                } else if let Some(rest) = s.strip_prefix("x<") {
                    rest.trim().parse::<f64>().map(|val| Self::CoordLt { axis: 'x', val }).map_err(|e| e.to_string())
                } else if let Some(rest) = s.strip_prefix("y>") {
                    rest.trim().parse::<f64>().map(|val| Self::CoordGt { axis: 'y', val }).map_err(|e| e.to_string())
                } else if let Some(rest) = s.strip_prefix("y<") {
                    rest.trim().parse::<f64>().map(|val| Self::CoordLt { axis: 'y', val }).map_err(|e| e.to_string())
                } else {
                    // Fallback: treat bare identifier as a semantic tag
                    Ok(Self::Tag(s.to_string()))
                }
            }
        }
    }

    fn needs_uv_islands(&self) -> bool {
        match self {
            Self::UvIsland(_) => true,
            Self::And(a, b) | Self::Or(a, b) => a.needs_uv_islands() || b.needs_uv_islands(),
            Self::Not(a) => a.needs_uv_islands(),
            _ => false,
        }
    }

    fn compute_face_islands(mesh: &PolyMesh) -> Vec<Option<u32>> {
        let part = partition_uv_islands(mesh);
        let mut face_islands = vec![None; mesh.faces.len()];
        let mut ti = 0usize;
        for (fi, f) in mesh.faces.iter().enumerate() {
            if f.uvs.len() != f.verts.len() {
                continue;
            }
            for _ in mesh.triangulate_face_corners(fi) {
                if face_islands[fi].is_none() && ti < part.tri_island.len() {
                    face_islands[fi] = Some(part.tri_island[ti]);
                }
                ti += 1;
            }
        }
        face_islands
    }

    pub fn select(&self, mesh: &PolyMesh) -> Vec<usize> {
        let bb = mesh.aabb();
        let eps = 1e-4;
        let face_islands = self
            .needs_uv_islands()
            .then(|| Self::compute_face_islands(mesh));
        (0..mesh.faces.len())
            .filter(|&fi| self.matches_with_ctx(mesh, fi, bb.min, bb.max, eps, face_islands.as_deref()))
            .collect()
    }

    fn matches_with_ctx(
        &self,
        mesh: &PolyMesh,
        fi: usize,
        bmin: Vec3,
        bmax: Vec3,
        eps: f64,
        face_islands: Option<&[Option<u32>]>,
    ) -> bool {
        match self {
            Self::All => true,
            Self::Top => mesh.face_normal(fi).z > 0.7,
            Self::Bottom => mesh.face_normal(fi).z < -0.7,
            Self::Front => mesh.face_normal(fi).y < -0.7,
            Self::Back => mesh.face_normal(fi).y > 0.7,
            Self::Left => mesh.face_normal(fi).x < -0.7,
            Self::Right => mesh.face_normal(fi).x > 0.7,
            Self::Sides => mesh.face_normal(fi).z.abs() < 0.3,
            Self::Normal { dir, tol_deg } => {
                let n = mesh.face_normal(fi);
                let d = dir.normalized();
                n.dot(d) >= tol_deg.to_radians().cos()
            }
            Self::Tag(t) => mesh.faces[fi].has_tag(t),
            Self::Op(id) => mesh.faces[fi].op_id == *id,
            Self::MatId(id) => mesh.faces[fi].mat_id == *id,
            Self::MaterialName(name) => mesh
                .materials
                .get(mesh.faces[fi].mat_id as usize)
                .map(|m| m.name == *name)
                .unwrap_or(false),
            Self::Lineage(lin) => mesh.faces[fi].lineage == *lin,
            Self::UvIsland(island_id) => face_islands
                .and_then(|arr| arr.get(fi).copied().flatten())
                == Some(*island_id),
            Self::SpatialSphere { center, radius } => {
                let c = mesh.face_centroid(fi);
                (c - *center).len_sq() <= (*radius).max(0.0) * (*radius).max(0.0)
            }
            Self::SpatialBox { min, max } => {
                let c = mesh.face_centroid(fi);
                c.x >= min.x
                    && c.x <= max.x
                    && c.y >= min.y
                    && c.y <= max.y
                    && c.z >= min.z
                    && c.z <= max.z
            }
            Self::MaxZ => (mesh.face_centroid(fi).z - bmax.z).abs() < eps + 1e-3,
            Self::MinZ => (mesh.face_centroid(fi).z - bmin.z).abs() < eps + 1e-3,
            Self::MaxX => (mesh.face_centroid(fi).x - bmax.x).abs() < eps + 1e-3,
            Self::MinX => (mesh.face_centroid(fi).x - bmin.x).abs() < eps + 1e-3,
            Self::MaxY => (mesh.face_centroid(fi).y - bmax.y).abs() < eps + 1e-3,
            Self::MinY => (mesh.face_centroid(fi).y - bmin.y).abs() < eps + 1e-3,
            Self::CoordGt { axis, val } => {
                let c = mesh.face_centroid(fi);
                match axis {
                    'x' => c.x > *val,
                    'y' => c.y > *val,
                    _ => c.z > *val,
                }
            }
            Self::CoordLt { axis, val } => {
                let c = mesh.face_centroid(fi);
                match axis {
                    'x' => c.x < *val,
                    'y' => c.y < *val,
                    _ => c.z < *val,
                }
            }
            Self::And(a, b) => {
                a.matches_with_ctx(mesh, fi, bmin, bmax, eps, face_islands)
                    && b.matches_with_ctx(mesh, fi, bmin, bmax, eps, face_islands)
            }
            Self::Or(a, b) => {
                a.matches_with_ctx(mesh, fi, bmin, bmax, eps, face_islands)
                    || b.matches_with_ctx(mesh, fi, bmin, bmax, eps, face_islands)
            }
            Self::Not(a) => !a.matches_with_ctx(mesh, fi, bmin, bmax, eps, face_islands),
        }
    }
}

type PosKey = (i64, i64, i64);

#[inline]
fn quant_seam_pos(p: Vec3, inv_tol: f64) -> PosKey {
    (
        (p.x * inv_tol).round() as i64,
        (p.y * inv_tol).round() as i64,
        (p.z * inv_tol).round() as i64,
    )
}

struct EdgeSelectContext {
    face_islands: Option<Vec<Option<u32>>>,
    seam_pos_edges: Option<(BTreeSet<(PosKey, PosKey)>, f64)>,
}

impl EdgeSelector {
    pub fn parse_simple(s: &str) -> Result<Self, String> {
        let s = s.trim();
        match s.to_lowercase().as_str() {
            "all" | "*" => Ok(Self::All),
            "vertical" | "vert" => Ok(Self::Vertical),
            "horizontal" | "horiz" => Ok(Self::Horizontal),
            "top_rim" | "top" | "top_edges" => Ok(Self::TopRim),
            "bottom_rim" | "bottom" | "bot_rim" => Ok(Self::BottomRim),
            "outer_rim" | "rim" | "rims" | "top_and_bottom" => Ok(Self::OuterRim),
            "sharp" => Ok(Self::Sharp { min_deg: 35.0 }),
            "boundary" => Ok(Self::Boundary),
            "uv_seam" | "seam" => Ok(Self::UvSeam),
            _ => {
                if let Some(rest) = s.strip_prefix("sharp:") {
                    rest.parse::<f64>().map(|min_deg| Self::Sharp { min_deg }).map_err(|e| e.to_string())
                } else if let Some(rest) = s.strip_prefix("dihedral>") {
                    rest.parse::<f64>().map(|min_deg| Self::Sharp { min_deg }).map_err(|e| e.to_string())
                } else {
                    Err(format!("unknown edge selector '{s}' (valid: all, vertical, horizontal, top_rim, bottom_rim, outer_rim, sharp, sharp:<deg>, boundary, uv_seam)"))
                }
            }
        }
    }

    fn needs_uv_islands(&self) -> bool {
        match self {
            Self::OnFaces(fs) => fs.needs_uv_islands(),
            Self::Between(a, b) => a.needs_uv_islands() || b.needs_uv_islands(),
            Self::And(a, b) | Self::Or(a, b) => a.needs_uv_islands() || b.needs_uv_islands(),
            Self::Not(a) => a.needs_uv_islands(),
            _ => false,
        }
    }

    fn needs_uv_seams(&self) -> bool {
        match self {
            Self::UvSeam => true,
            Self::And(a, b) | Self::Or(a, b) => a.needs_uv_seams() || b.needs_uv_seams(),
            Self::Not(a) => a.needs_uv_seams(),
            _ => false,
        }
    }

    fn compute_seam_pos_edges(mesh: &PolyMesh) -> (BTreeSet<(PosKey, PosKey)>, f64) {
        let bb = mesh.aabb();
        let diag = if bb.is_valid() {
            (bb.max - bb.min).len().max(1e-6)
        } else {
            1.0
        };
        let inv_tol = 1.0 / (diag * 1e-5);
        let mut exact_set = BTreeSet::new();
        let mut tri_uvs: Vec<[[f32; 2]; 3]> = Vec::with_capacity(mesh.faces.len() * 2);
        let mut tri_pos: Vec<[usize; 3]> = Vec::with_capacity(mesh.faces.len() * 2);
        for (fi, f) in mesh.faces.iter().enumerate() {
            if f.uvs.len() != f.verts.len() {
                continue;
            }
            for [c0, c1, c2] in mesh.triangulate_face_corners(fi) {
                tri_pos.push([f.verts[c0], f.verts[c1], f.verts[c2]]);
                tri_uvs.push([f.uvs[c0], f.uvs[c1], f.uvs[c2]]);
            }
        }
        for se in extract_uv_seams(mesh) {
            for (ti, seg_uv) in [(se.a_tri, se.a_uv), (se.b_tri, se.b_uv)] {
                if ti < tri_pos.len() {
                    let vp = tri_pos[ti];
                    let uv = tri_uvs[ti];
                    for e in 0..3 {
                        let e2 = (e + 1) % 3;
                        let fwd = (uv[e][0] - seg_uv[0][0]).abs() < 1e-5
                            && (uv[e][1] - seg_uv[0][1]).abs() < 1e-5
                            && (uv[e2][0] - seg_uv[1][0]).abs() < 1e-5
                            && (uv[e2][1] - seg_uv[1][1]).abs() < 1e-5;
                        let rev = (uv[e][0] - seg_uv[1][0]).abs() < 1e-5
                            && (uv[e][1] - seg_uv[1][1]).abs() < 1e-5
                            && (uv[e2][0] - seg_uv[0][0]).abs() < 1e-5
                            && (uv[e2][1] - seg_uv[0][1]).abs() < 1e-5;
                        if (fwd || rev) && vp[e] < mesh.verts.len() && vp[e2] < mesh.verts.len() {
                            let ka = quant_seam_pos(mesh.verts[vp[e]], inv_tol);
                            let kb = quant_seam_pos(mesh.verts[vp[e2]], inv_tol);
                            let pair = if ka <= kb { (ka, kb) } else { (kb, ka) };
                            exact_set.insert(pair);
                        }
                    }
                }
            }
        }
        (exact_set, inv_tol)
    }

    pub fn select(&self, mesh: &PolyMesh) -> Vec<(usize, usize)> {
        let adj = mesh.build_adjacency();
        let bb = mesh.aabb();
        let eps = 1e-3;
        let ctx = EdgeSelectContext {
            face_islands: self
                .needs_uv_islands()
                .then(|| FaceSelector::compute_face_islands(mesh)),
            seam_pos_edges: self
                .needs_uv_seams()
                .then(|| Self::compute_seam_pos_edges(mesh)),
        };
        let mut out: Vec<(usize, usize)> = adj
            .edge_faces
            .keys()
            .copied()
            .filter(|&(u, v)| {
                let faces = &adj.edge_faces[&(u, v)];
                self.matches(mesh, u, v, faces, bb.min, bb.max, eps, &ctx)
            })
            .collect();
        out.sort_unstable();
        out
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "internal edge-selector predicate receiving precomputed mesh bounds and context"
    )]
    fn matches(
        &self,
        mesh: &PolyMesh,
        u: usize,
        v: usize,
        faces: &[usize],
        bmin: Vec3,
        bmax: Vec3,
        eps: f64,
        ctx: &EdgeSelectContext,
    ) -> bool {
        let pu = mesh.verts[u];
        let pv = mesh.verts[v];
        let d = pv - pu;
        let len = d.len();
        if len < 1e-12 {
            return false;
        }
        match self {
            Self::All => true,
            Self::Vertical => {
                if d.z.abs() <= 0.7 * len {
                    false
                } else if faces.len() == 2 {
                    mesh.dihedral_angle(faces[0], faces[1]).to_degrees() >= 20.0
                } else {
                    true
                }
            }
            Self::Horizontal => d.z.abs() < 0.2 * len,
            Self::TopRim => {
                (pu.z - bmax.z).abs() < eps
                    && (pv.z - bmax.z).abs() < eps
                    && (faces.len() != 2
                        || mesh.dihedral_angle(faces[0], faces[1]).to_degrees() >= 2.0)
            }
            Self::BottomRim => {
                (pu.z - bmin.z).abs() < eps
                    && (pv.z - bmin.z).abs() < eps
                    && (faces.len() != 2
                        || mesh.dihedral_angle(faces[0], faces[1]).to_degrees() >= 2.0)
            }
            Self::OuterRim => {
                (((pu.z - bmax.z).abs() < eps && (pv.z - bmax.z).abs() < eps)
                    || ((pu.z - bmin.z).abs() < eps && (pv.z - bmin.z).abs() < eps))
                    && (faces.len() != 2
                        || mesh.dihedral_angle(faces[0], faces[1]).to_degrees() >= 2.0)
            }
            Self::Sharp { min_deg } => {
                if faces.len() == 2 {
                    mesh.dihedral_angle(faces[0], faces[1]).to_degrees() >= *min_deg
                } else {
                    false
                }
            }
            Self::Boundary => faces.len() == 1,
            Self::UvSeam => {
                if faces.len() == 2 {
                    let uv_at = |fi: usize, vert: usize| -> Option<[f32; 2]> {
                        let f = &mesh.faces[fi];
                        if f.uvs.len() != f.verts.len() {
                            return None;
                        }
                        f.verts
                            .iter()
                            .position(|&x| x == vert)
                            .map(|ci| f.uvs[ci])
                    };
                    if let (Some(u0), Some(u1), Some(v0), Some(v1)) = (
                        uv_at(faces[0], u),
                        uv_at(faces[1], u),
                        uv_at(faces[0], v),
                        uv_at(faces[1], v),
                    ) {
                        if (u0[0] - u1[0]).abs() > 1e-5
                            || (u0[1] - u1[1]).abs() > 1e-5
                            || (v0[0] - v1[0]).abs() > 1e-5
                            || (v0[1] - v1[1]).abs() > 1e-5
                        {
                            return true;
                        }
                    }
                }
                if let Some((ref set, inv_tol)) = ctx.seam_pos_edges {
                    let ka = quant_seam_pos(pu, inv_tol);
                    let kb = quant_seam_pos(pv, inv_tol);
                    let pair = if ka <= kb { (ka, kb) } else { (kb, ka) };
                    return set.contains(&pair);
                }
                false
            }
            Self::OnFaces(fs) => {
                let fi_ctx = ctx.face_islands.as_deref();
                faces
                    .iter()
                    .any(|&fi| fs.matches_with_ctx(mesh, fi, bmin, bmax, 1e-4, fi_ctx))
            }
            Self::Between(a, b) => {
                let fi_ctx = ctx.face_islands.as_deref();
                faces
                    .iter()
                    .any(|&fi| a.matches_with_ctx(mesh, fi, bmin, bmax, 1e-4, fi_ctx))
                    && faces
                        .iter()
                        .any(|&fi| b.matches_with_ctx(mesh, fi, bmin, bmax, 1e-4, fi_ctx))
            }
            Self::And(a, b) => {
                a.matches(mesh, u, v, faces, bmin, bmax, eps, ctx)
                    && b.matches(mesh, u, v, faces, bmin, bmax, eps, ctx)
            }
            Self::Or(a, b) => {
                a.matches(mesh, u, v, faces, bmin, bmax, eps, ctx)
                    || b.matches(mesh, u, v, faces, bmin, bmax, eps, ctx)
            }
            Self::Not(a) => !a.matches(mesh, u, v, faces, bmin, bmax, eps, ctx),
        }
    }
}
