use crate::math::Vec3;
use crate::mesh::{EdgeAdjacency, PolyMesh};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum UvUnwrapMethod {
    #[default]
    Conformal,
    AngleBased,
    MinimumStretch,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UnwrapOptions {
    pub angle_deg: f64,
    pub margin: f32,
    pub seams: BTreeSet<(usize, usize)>,
    pub pinned_verts: BTreeSet<usize>,
    pub fill_holes: bool,
    pub correct_aspect: bool,
    pub image_aspect: f64,
    pub use_subsurf_data: bool,
    pub minimize_stretch_iterations: u32,
    pub method: UvUnwrapMethod,
    pub no_flip: bool,
    pub rotation_step_deg: f64,
    pub udim_tiles: usize,
}

impl Default for UnwrapOptions {
    fn default() -> Self {
        Self {
            angle_deg: 66.0,
            margin: 0.001,
            seams: BTreeSet::new(),
            pinned_verts: BTreeSet::new(),
            fill_holes: true,
            correct_aspect: true,
            image_aspect: 1.0,
            use_subsurf_data: false,
            minimize_stretch_iterations: 0,
            method: UvUnwrapMethod::Conformal,
            no_flip: true,
            rotation_step_deg: 90.0,
            udim_tiles: 1,
        }
    }
}

impl UnwrapOptions {
    #[inline]
    pub fn clamp_margin(margin: f32) -> f64 {
        if margin.is_finite() {
            (margin as f64).clamp(0.0, 0.25)
        } else {
            0.0
        }
    }

    pub fn seam(a: usize, b: usize) -> (usize, usize) {
        if a <= b { (a, b) } else { (b, a) }
    }

    pub fn validate(&self, vert_count: usize) -> Result<(), String> {
        if !self.angle_deg.is_finite() || !(1.0..=179.0).contains(&self.angle_deg) {
            return Err(format!("[CHECK] UnwrapOptions angle_deg {} outside 1..=179", self.angle_deg));
        }
        if !self.image_aspect.is_finite() || self.image_aspect <= 0.0 {
            return Err(format!("[CHECK] UnwrapOptions image_aspect {} must be finite > 0", self.image_aspect));
        }
        if !self.rotation_step_deg.is_finite() || self.rotation_step_deg < 0.0 {
            return Err(format!("[CHECK] UnwrapOptions rotation_step_deg {} invalid", self.rotation_step_deg));
        }
        if self.udim_tiles == 0 {
            return Err("[CHECK] UnwrapOptions udim_tiles must be >= 1".into());
        }
        if self.minimize_stretch_iterations > 64 {
            return Err("[CHECK] UnwrapOptions minimize_stretch_iterations > 64".into());
        }
        for &(a, b) in &self.seams {
            if a == b || a >= vert_count || b >= vert_count {
                return Err(format!("[CHECK] UnwrapOptions seam ({a},{b}) invalid for {vert_count} verts"));
            }
        }
        for &v in &self.pinned_verts {
            if v >= vert_count {
                return Err(format!("[CHECK] UnwrapOptions pinned vert {v} out of range ({vert_count} verts)"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct UvStats {
    pub charts: usize,
    pub utilization: f64,
    pub mean_stretch: f64,
    pub max_stretch: f64,
    pub inverted_tris: usize,
    pub texel_cv: f64,
    pub non_manifold_edges: usize,
}

pub(crate) fn count_non_manifold_edges(mesh: &PolyMesh) -> usize {
    mesh.build_adjacency()
        .edge_faces
        .values()
        .filter(|inc| inc.len() > 2)
        .count()
}

pub(crate) fn validate_unwrap_mesh(mesh: &PolyMesh) -> Result<(), String> {
    if mesh.verts.iter().any(|v| !v.x.is_finite() || !v.y.is_finite() || !v.z.is_finite()) {
        return Err("[CHECK] unwrap: mesh contains non-finite vertex positions".into());
    }
    if mesh.faces.iter().flat_map(|f| f.verts.iter()).any(|&vi| vi >= mesh.verts.len()) {
        return Err("[CHECK] unwrap: face vertex index out of range".into());
    }
    Ok(())
}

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
    pub(crate) faces: Vec<usize>,
    pub(crate) face_local_verts: Vec<Vec<usize>>,
    pub(crate) uvs: Vec<[f64; 2]>,
    pub(crate) w: f64,
    pub(crate) h: f64,
    pub(crate) bad_tris: usize,
}
