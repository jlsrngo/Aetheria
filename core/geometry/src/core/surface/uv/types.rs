//! UV stats, per-mesh prep, and chart layouts.
use crate::math::Vec3;
use crate::mesh::{EdgeAdjacency, PolyMesh};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct UvStats {
    pub charts: usize,
    pub utilization: f64,
    pub mean_stretch: f64,
    pub max_stretch: f64,
    pub inverted_tris: usize,
    pub texel_cv: f64,
}

/// Precomputed per-mesh geometry & face adjacency shared across feature extraction,
/// chart segmentation, and chart bisection (eliminates 3× redundant `build_adjacency` passes).
pub(crate) struct UvMeshPrep {
    pub(crate) face_n: Vec<Vec3>,
    pub(crate) face_c: Vec<Vec3>,
    pub(crate) face_a: Vec<f64>,
    pub(crate) total_area: f64,
    pub(crate) adj: EdgeAdjacency,
    pub(crate) face_nbrs: Vec<Vec<usize>>,
}

impl UvMeshPrep {
    pub(crate) fn new(mesh: &PolyMesh) -> Self {
        let nf = mesh.faces.len();
        let mut face_n = Vec::with_capacity(nf);
        let mut face_c = Vec::with_capacity(nf);
        let mut face_a = Vec::with_capacity(nf);
        let mut total_area = 0.0f64;
        for fi in 0..nf {
            let a = mesh.face_area(fi).max(0.0);
            total_area += a;
            face_n.push(mesh.face_normal(fi));
            face_c.push(mesh.face_centroid(fi));
            face_a.push(a);
        }
        let adj = mesh.build_adjacency();
        let mut face_nbrs: Vec<Vec<usize>> = vec![Vec::new(); nf];
        for inc in adj.edge_faces.values() {
            if inc.len() == 2 {
                let (a, b) = (inc[0], inc[1]);
                face_nbrs[a].push(b);
                face_nbrs[b].push(a);
            }
        }
        for nbrs in &mut face_nbrs {
            nbrs.sort_unstable();
            nbrs.dedup();
        }
        Self {
            face_n,
            face_c,
            face_a,
            total_area,
            adj,
            face_nbrs,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Chart {
    /// Original face indices belonging to this chart
    pub(crate) faces: Vec<usize>,
    /// Per-face local corner vertex ids (parallel to `faces`)
    pub(crate) face_local_verts: Vec<Vec<usize>>,
    /// Solved 2D UVs per local vertex
    pub(crate) uvs: Vec<[f64; 2]>,
    /// Bounding box width/height in normalized texel-density units
    pub(crate) w: f64,
    pub(crate) h: f64,
    /// Number of non-degenerate 3D triangles that inverted or collapsed in UV space
    pub(crate) bad_tris: usize,
}
