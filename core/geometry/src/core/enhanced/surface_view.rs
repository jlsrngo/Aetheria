//! Read-only triangulated surface view over [`PolyMesh`] (`enhanced::surface_view`).
//!
//! Pure CPU, deterministic, WASM-safe view providing pre-resolved vertex positions,
//! corner normals, face material/lineage metadata, and per-triangle UV coordinates
//! for rasterizers (`UvGBuffer`), surface signal evaluation, and `material-core` bakers.

use crate::math::Vec3;
use crate::mesh::{LineageId, PolyMesh};

/// One triangle slice backed by a [`PolyMesh`] face.
#[derive(Debug, Clone, Copy)]
pub struct SurfaceTri {
    pub verts: [usize; 3],
    pub corners: [usize; 3],
    pub face_idx: usize,
    pub mat_id: u16,
    pub lineage: LineageId,
    pub uvs: [[f32; 2]; 3],
    pub has_uvs: bool,
}

/// Immutable, pre-triangulated read-only view of a [`PolyMesh`].
#[derive(Debug, Clone)]
pub struct SurfaceTriMeshView {
    pub positions: Vec<Vec3>,
    pub corner_normals: Vec<[Vec3; 3]>,
    pub tris: Vec<SurfaceTri>,
    pub face_to_tris: Vec<(usize, usize)>,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
}

impl SurfaceTriMeshView {
    /// Constructs a read-only triangulated view directly from `mesh`.
    pub fn from_mesh(mesh: &PolyMesh) -> Self {
        let nv = mesh.verts.len();
        let all_faces_safe = mesh.faces.iter().all(|f| {
            f.verts.len() >= 3 && f.verts.iter().all(|&vi| vi < nv && mesh.verts[vi].is_finite())
        });
        let cnorms = if all_faces_safe {
            mesh.compute_corner_normals()
        } else {
            Vec::new()
        };
        let mut tris = Vec::with_capacity(mesh.faces.len().saturating_mul(2));
        let mut face_to_tris = Vec::with_capacity(mesh.faces.len());
        let mut bmin = Vec3::splat(f64::INFINITY);
        let mut bmax = Vec3::splat(f64::NEG_INFINITY);

        for &p in &mesh.verts {
            if p.is_finite() {
                bmin = bmin.min(p);
                bmax = bmax.max(p);
            }
        }
        if !bmin.is_finite() || !bmax.is_finite() {
            bmin = Vec3::ZERO;
            bmax = Vec3::ZERO;
        }

        let mut corner_normals = Vec::with_capacity(mesh.faces.len().saturating_mul(2));
        for (fi, f) in mesh.faces.iter().enumerate() {
            let start = tris.len();
            if f.verts.len() < 3
                || f.verts
                    .iter()
                    .any(|&vi| vi >= nv || !mesh.verts[vi].is_finite())
            {
                face_to_tris.push((start, start));
                continue;
            }
            let fnorm = mesh.face_normal(fi).normalized();
            let complete_uvs = f.uvs.len() == f.verts.len() && !f.uvs.is_empty();
            for [c0, c1, c2] in mesh.triangulate_face_corners(fi) {
                let i0 = f.verts[c0];
                let i1 = f.verts[c1];
                let i2 = f.verts[c2];
                if i0 >= nv || i1 >= nv || i2 >= nv {
                    continue;
                }
                let uvs = if complete_uvs {
                    [f.uvs[c0], f.uvs[c1], f.uvs[c2]]
                } else {
                    [[0.0, 0.0]; 3]
                };
                let n0 = cnorms
                    .get(fi)
                    .and_then(|c| c.get(c0))
                    .copied()
                    .unwrap_or(fnorm)
                    .normalized();
                let n1 = cnorms
                    .get(fi)
                    .and_then(|c| c.get(c1))
                    .copied()
                    .unwrap_or(fnorm)
                    .normalized();
                let n2 = cnorms
                    .get(fi)
                    .and_then(|c| c.get(c2))
                    .copied()
                    .unwrap_or(fnorm)
                    .normalized();
                corner_normals.push([n0, n1, n2]);
                tris.push(SurfaceTri {
                    verts: [i0, i1, i2],
                    corners: [c0, c1, c2],
                    face_idx: fi,
                    mat_id: f.mat_id,
                    lineage: f.lineage,
                    uvs,
                    has_uvs: complete_uvs,
                });
            }
            face_to_tris.push((start, tris.len()));
        }

        Self {
            positions: mesh.verts.clone(),
            corner_normals,
            tris,
            face_to_tris,
            bounds_min: bmin,
            bounds_max: bmax,
        }
    }

    #[inline]
    pub fn tri_count(&self) -> usize {
        self.tris.len()
    }

    #[inline]
    pub fn bounds(&self) -> (Vec3, Vec3) {
        (self.bounds_min, self.bounds_max)
    }
}
