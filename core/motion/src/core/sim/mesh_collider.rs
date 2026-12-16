//! `parry3d::shape::TriMesh` BVH collider for cloth & hair anti-penetration.
use geometry::core::PolyMesh;
use glam::Vec3;
use rapier3d::math::Vector;
use rapier3d::parry::query::PointQueryWithLocation;
use rapier3d::parry::shape::{TriMesh, TriMeshFlags};

/// BVH-accelerated triangle-mesh collider backed by `parry3d::shape::TriMesh` (`Qbvh`).
#[derive(Debug, Clone)]
pub struct MeshBvhCollider {
    trimesh: TriMesh,
    closed: bool,
}

impl MeshBvhCollider {
    /// Builds a BVH collider from raw world-space triangles (welds duplicate vertices and
    /// computes orientation so closed meshes get interior pushout, falling back for open sheets).
    pub fn from_triangles(tris: &[[[f32; 3]; 3]]) -> Option<Self> {
        if tris.is_empty() {
            return None;
        }
        let mut verts = Vec::with_capacity(tris.len() * 3);
        let mut indices = Vec::with_capacity(tris.len());
        for t in tris {
            let a = Vec3::from_array(t[0]);
            let b = Vec3::from_array(t[1]);
            let c = Vec3::from_array(t[2]);
            if (b - a).cross(c - a).length_squared() <= 1e-12 {
                continue;
            }
            let base = verts.len() as u32;
            verts.push(Vector::new(a.x, a.y, a.z));
            verts.push(Vector::new(b.x, b.y, b.z));
            verts.push(Vector::new(c.x, c.y, c.z));
            indices.push([base, base + 1, base + 2]);
        }
        if indices.is_empty() {
            return None;
        }
        if let Ok(tm) = TriMesh::with_flags(
            verts.clone(),
            indices.clone(),
            TriMeshFlags::MERGE_DUPLICATE_VERTICES | TriMeshFlags::ORIENTED,
        ) {
            let closed = tm.pseudo_normals().is_some();
            return Some(Self {
                trimesh: tm,
                closed,
            });
        }
        let trimesh = TriMesh::new(verts, indices).ok()?;
        Some(Self {
            trimesh,
            closed: false,
        })
    }

    /// Builds a BVH collider from indexed vertices and triangle faces (oriented & vertex-merged
    /// when topology allows so inside/outside pseudo-normal queries also catch deep penetration).
    pub fn from_vertices_and_indices(verts: &[[f32; 3]], faces: &[[u32; 3]]) -> Option<Self> {
        if verts.is_empty() || faces.is_empty() {
            return None;
        }
        let pverts: Vec<Vector> = verts
            .iter()
            .map(|v| Vector::new(v[0], v[1], v[2]))
            .collect();
        let valid_faces: Vec<[u32; 3]> = faces
            .iter()
            .copied()
            .filter(|&[i0, i1, i2]| {
                let (a, b, c) = (i0 as usize, i1 as usize, i2 as usize);
                if a >= verts.len() || b >= verts.len() || c >= verts.len() {
                    return false;
                }
                let e1 = Vec3::from_array(verts[b]) - Vec3::from_array(verts[a]);
                let e2 = Vec3::from_array(verts[c]) - Vec3::from_array(verts[a]);
                e1.cross(e2).length_squared() > 1e-12
            })
            .collect();
        if valid_faces.is_empty() {
            return None;
        }
        if let Ok(tm) = TriMesh::with_flags(
            pverts.clone(),
            valid_faces.clone(),
            TriMeshFlags::MERGE_DUPLICATE_VERTICES | TriMeshFlags::ORIENTED,
        ) {
            let closed = tm.pseudo_normals().is_some();
            return Some(Self {
                trimesh: tm,
                closed,
            });
        }
        let tm = TriMesh::new(pverts, valid_faces).ok()?;
        Some(Self {
            trimesh: tm,
            closed: false,
        })
    }

    /// Builds a BVH collider directly from a Forma `PolyMesh` (same coordinate space as `mesh.verts`).
    pub fn from_poly_mesh(poly: &PolyMesh) -> Option<Self> {
        if poly.verts.is_empty() || poly.faces.is_empty() {
            return None;
        }
        let verts: Vec<[f32; 3]> = poly
            .verts
            .iter()
            .map(|v| [v.x as f32, v.y as f32, v.z as f32])
            .collect();
        let mut faces = Vec::with_capacity(poly.faces.len() * 2);
        for fi in 0..poly.faces.len() {
            for [a, b, c] in poly.triangulate_face(fi) {
                faces.push([a as u32, b as u32, c as u32]);
            }
        }
        Self::from_vertices_and_indices(&verts, &faces)
    }

    /// Number of triangles indexed in this BVH.
    pub fn triangle_count(&self) -> usize {
        self.trimesh.num_triangles()
    }

    /// Queries the closest surface point via `Qbvh`; if `p` is within `thickness` (or inside a
    /// closed surface), returns `Some((pushed_pos, contact_normal))`.
    pub fn project_point_pushout(&self, p: [f32; 3], thickness: f32) -> Option<([f32; 3], [f32; 3])> {
        let thickness = thickness.max(1e-5);
        let pv = Vec3::from_array(p);
        if !pv.is_finite() {
            return None;
        }
        let (proj, (tri_id, _)) = self
            .trimesh
            .project_local_point_and_get_location(Vector::new(pv.x, pv.y, pv.z), false);
        let closest = Vec3::new(proj.point.x, proj.point.y, proj.point.z);
        let delta = pv - closest;
        let dist = delta.length();
        let tri = self.trimesh.triangle(tri_id);
        let ab = Vec3::new(tri.b.x - tri.a.x, tri.b.y - tri.a.y, tri.b.z - tri.a.z);
        let ac = Vec3::new(tri.c.x - tri.a.x, tri.c.y - tri.a.y, tri.c.z - tri.a.z);
        let face_n = ab.cross(ac).normalize_or_zero();

        if self.closed && proj.is_inside {
            let n = if face_n.length_squared() > 0.5 {
                if (closest - pv).dot(face_n) >= 0.0 {
                    face_n
                } else if dist > 1e-7 {
                    (closest - pv) / dist
                } else {
                    face_n
                }
            } else if dist > 1e-7 {
                (closest - pv) / dist
            } else {
                Vec3::Y
            };
            let pushed = closest + n * thickness;
            return Some((pushed.to_array(), n.to_array()));
        }

        if dist < thickness {
            let n = if dist > 1e-7 {
                delta / dist
            } else if face_n.length_squared() > 0.5 {
                face_n
            } else {
                Vec3::Y
            };
            let pushed = closest + n * thickness;
            return Some((pushed.to_array(), n.to_array()));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry::core::primitives::make_sphere;

    #[test]
    fn parry_bvh_projects_interior_and_near_surface_points() {
        let sphere = make_sphere(1.0, 24, 16, 1);
        let bvh = MeshBvhCollider::from_poly_mesh(&sphere).expect("sphere bvh");
        assert!(bvh.triangle_count() > 200);
        // Near-surface point inside thickness should be pushed to radius + thickness.
        let (pushed, n) = bvh
            .project_point_pushout([1.005, 0.0, 0.0], 0.05)
            .expect("near surface collision");
        assert!(pushed[0] >= 1.045, "pushed={pushed:?}");
        assert!(n[0] > 0.8, "normal={n:?}");
        // Far exterior point should not trigger pushout.
        assert!(bvh.project_point_pushout([3.0, 0.0, 0.0], 0.05).is_none());
    }
}
