//! `JoltShape` hierarchy: AABB and local inverse-inertia derivation.
use glam::{Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Collision shape primitives mirroring `JPH::Shape` hierarchy (including Forma `TriangleMesh`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum JoltShape {
    Sphere {
        radius: f32,
    },
    Box {
        half_extents: Vec3,
    },
    Capsule {
        half_height: f32,
        radius: f32,
    },
    Plane {
        normal: Vec3,
        offset: f32,
    },
    TriangleMesh {
        tris: Vec<[Vec3; 3]>,
        aabb_min: Vec3,
        aabb_max: Vec3,
    },
    /// K-SIM8 cylinder along local Y (flat caps approximated as capsule in
    /// some pair tests — documented in collision.rs).
    Cylinder {
        half_height: f32,
        radius: f32,
    },
    /// K-SIM8 cone along local Y (apex at +Y, base at -Y).
    Cone {
        half_height: f32,
        radius: f32,
    },
    /// K-SIM8 convex hull from mesh points/faces (VHACD-lite: one hull per
    /// connected component via `convex_decompose`).
    ConvexHull {
        points: Vec<Vec3>,
        faces: Vec<[u32; 3]>,
        aabb_min: Vec3,
        aabb_max: Vec3,
    },
    /// K-SIM8 compound parent: child shapes with local transforms.
    Compound {
        children: Vec<CompoundChild>,
    },
}

/// Child of a `JoltShape::Compound` (local transform vs compound origin).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompoundChild {
    pub position: Vec3,
    pub rotation: Quat,
    pub shape: Box<JoltShape>,
}

impl JoltShape {
    /// Builds a convex hull shape from mesh points + triangulated faces.
    pub fn convex_hull_from_points(points: Vec<Vec3>, faces: Vec<[u32; 3]>) -> Self {
        let mut mn = Vec3::splat(f32::INFINITY);
        let mut mx = Vec3::splat(f32::NEG_INFINITY);
        for p in &points {
            mn = mn.min(*p);
            mx = mx.max(*p);
        }
        if points.is_empty() {
            mn = Vec3::ZERO;
            mx = Vec3::ZERO;
        }
        JoltShape::ConvexHull { points, faces, aabb_min: mn, aabb_max: mx }
    }

    /// Convex decomposition using `parry3d`'s voxel-based V-HACD algorithm.
    pub fn convex_decompose(mesh: &geometry::core::PolyMesh, max_hulls: usize) -> Vec<JoltShape> {
        use rapier3d::math::Vector;
        use rapier3d::parry::transformation::vhacd::{VHACDParameters, VHACD};

        let mut points: Vec<Vector> = mesh
            .verts
            .iter()
            .map(|v| Vector::new(v.x as f32, v.y as f32, v.z as f32))
            .collect();
        let mut indices: Vec<[u32; 3]> = Vec::new();
        for fi in 0..mesh.faces.len() {
            for tri in mesh.triangulate_face(fi) {
                indices.push([tri[0] as u32, tri[1] as u32, tri[2] as u32]);
            }
        }
        if points.len() < 4 || indices.is_empty() {
            return vec![JoltShape::Sphere { radius: 0.1 }];
        }
        // Guard against flat/zero-volume meshes where voxelization would degenerate.
        let mut mn = points[0];
        let mut mx = points[0];
        for &p in &points {
            mn = mn.min(p);
            mx = mx.max(p);
        }
        let span = mx - mn;
        if span.x < 1e-4 && span.y < 1e-4 && span.z < 1e-4 {
            return vec![JoltShape::Sphere { radius: 0.1 }];
        }
        // Slightly perturb degenerate planar thickness if one axis is zero so V-HACD voxelizes cleanly.
        if span.x < 1e-4 || span.y < 1e-4 || span.z < 1e-4 {
            for p in &mut points {
                *p += Vector::new(0.0, 0.0, 0.0);
            }
            let h = JoltShape::convex_hull_from_points(
                points.iter().map(|p| Vec3::new(p.x, p.y, p.z)).collect(),
                indices,
            );
            return vec![h];
        }

        let params = VHACDParameters {
            max_convex_hulls: max_hulls.clamp(1, 32) as u32,
            resolution: 32,
            concavity: 0.005,
            ..Default::default()
        };
        let decomp = VHACD::decompose(&params, &points, &indices, true);
        let exact = decomp.compute_exact_convex_hulls(&points, &indices);
        let mut hulls: Vec<JoltShape> = exact
            .into_iter()
            .filter_map(|(pts, tris)| {
                if pts.len() < 4 || tris.is_empty() {
                    return None;
                }
                let gp: Vec<Vec3> = pts.into_iter().map(|v| Vec3::new(v.x, v.y, v.z)).collect();
                Some(JoltShape::convex_hull_from_points(gp, tris))
            })
            .collect();
        if hulls.is_empty() {
            hulls.push(JoltShape::convex_hull_from_points(
                points.into_iter().map(|p| Vec3::new(p.x, p.y, p.z)).collect(),
                indices,
            ));
        }
        hulls
    }

    /// Converts this `JoltShape` to a `parry3d` `SharedShape` plus its local-space origin offset.
    pub(crate) fn to_shared_shape(&self) -> (rapier3d::prelude::SharedShape, Vec3) {
        use rapier3d::math::{Pose, Rotation, Vector};
        use rapier3d::prelude::SharedShape;

        let to_rv = |v: Vec3| Vector::new(v.x, v.y, v.z);
        match self {
            JoltShape::Sphere { radius } => (SharedShape::ball(radius.max(1e-4)), Vec3::ZERO),
            JoltShape::Box { half_extents } => {
                let he = half_extents.max(Vec3::splat(1e-4));
                (SharedShape::cuboid(he.x, he.y, he.z), Vec3::ZERO)
            }
            JoltShape::Capsule { half_height, radius } => (
                SharedShape::capsule_y(half_height.max(1e-4), radius.max(1e-4)),
                Vec3::ZERO,
            ),
            JoltShape::Cylinder { half_height, radius } => (
                SharedShape::cylinder(half_height.max(1e-4), radius.max(1e-4)),
                Vec3::ZERO,
            ),
            JoltShape::Cone { half_height, radius } => (
                SharedShape::cone(half_height.max(1e-4), radius.max(1e-4)),
                Vec3::ZERO,
            ),
            JoltShape::Plane { normal, offset } => {
                let n = normal.normalize_or_zero();
                let unit_n = if n.length_squared() > 0.5 { n } else { Vec3::Y };
                (SharedShape::halfspace(to_rv(unit_n)), unit_n * *offset)
            }
            JoltShape::ConvexHull { points, aabb_min, aabb_max, .. } => {
                let pts: Vec<Vector> = points.iter().copied().map(to_rv).collect();
                if pts.len() >= 4 {
                    if let Some(ch) = SharedShape::convex_hull(&pts) {
                        return (ch, Vec3::ZERO);
                    }
                }
                let center = (*aabb_min + *aabb_max) * 0.5;
                let he = ((*aabb_max - *aabb_min) * 0.5).max(Vec3::splat(1e-3));
                (SharedShape::cuboid(he.x, he.y, he.z), center)
            }
            JoltShape::TriangleMesh { tris, aabb_min, aabb_max } => {
                let mut verts = Vec::with_capacity(tris.len() * 3);
                let mut idx = Vec::with_capacity(tris.len());
                for tri in tris {
                    let e1 = tri[1] - tri[0];
                    let e2 = tri[2] - tri[0];
                    if e1.cross(e2).length_squared() <= 1e-12 {
                        continue;
                    }
                    let base = verts.len() as u32;
                    verts.push(to_rv(tri[0]));
                    verts.push(to_rv(tri[1]));
                    verts.push(to_rv(tri[2]));
                    idx.push([base, base + 1, base + 2]);
                }
                if !idx.is_empty() {
                    if let Ok(tm) = SharedShape::trimesh(verts, idx) {
                        return (tm, Vec3::ZERO);
                    }
                }
                let center = (*aabb_min + *aabb_max) * 0.5;
                let he = ((*aabb_max - *aabb_min) * 0.5).max(Vec3::splat(1e-3));
                (SharedShape::cuboid(he.x, he.y, he.z), center)
            }
            JoltShape::Compound { children } => {
                if children.is_empty() {
                    return (SharedShape::ball(0.1), Vec3::ZERO);
                }
                let parts: Vec<(Pose, SharedShape)> = children
                    .iter()
                    .map(|ch| {
                        let (s, local_off) = ch.shape.to_shared_shape();
                        let pos = ch.position + ch.rotation * local_off;
                        let rot = ch.rotation.normalize();
                        (
                            Pose::from_parts(
                                to_rv(pos),
                                Rotation::from_xyzw(rot.x, rot.y, rot.z, rot.w),
                            ),
                            s,
                        )
                    })
                    .collect();
                (SharedShape::compound(parts), Vec3::ZERO)
            }
        }
    }
}

impl JoltShape {
    pub fn world_aabb(&self, pos: Vec3, rot: Quat) -> (Vec3, Vec3) {
        match self {
            JoltShape::Sphere { radius } => {
                let r = Vec3::splat(radius.max(1e-4));
                (pos - r, pos + r)
            }
            JoltShape::Box { half_extents } => {
                let m = Mat3::from_quat(rot);
                let abs_x = m.x_axis.abs();
                let abs_y = m.y_axis.abs();
                let abs_z = m.z_axis.abs();
                let he = half_extents.max(Vec3::splat(1e-4));
                let ext = Vec3::new(
                    abs_x.x * he.x + abs_y.x * he.y + abs_z.x * he.z,
                    abs_x.y * he.x + abs_y.y * he.y + abs_z.y * he.z,
                    abs_x.z * he.x + abs_y.z * he.y + abs_z.z * he.z,
                );
                (pos - ext, pos + ext)
            }
            JoltShape::Capsule {
                half_height,
                radius,
            } => {
                let axis = (rot * Vec3::Y) * half_height.max(0.0);
                let a = pos + axis;
                let b = pos - axis;
                let r = Vec3::splat(radius.max(1e-4));
                (a.min(b) - r, a.max(b) + r)
            }
            JoltShape::Plane { .. } => (Vec3::splat(-1e5), Vec3::splat(1e5)),
            JoltShape::TriangleMesh {
                aabb_min, aabb_max, ..
            } => {
                let center = (*aabb_min + *aabb_max) * 0.5;
                let half = ((*aabb_max - *aabb_min) * 0.5).max(Vec3::splat(1e-3));
                let m = Mat3::from_quat(rot);
                let abs_x = m.x_axis.abs();
                let abs_y = m.y_axis.abs();
                let abs_z = m.z_axis.abs();
                let ext = Vec3::new(
                    abs_x.x * half.x + abs_y.x * half.y + abs_z.x * half.z,
                    abs_x.y * half.x + abs_y.y * half.y + abs_z.y * half.z,
                    abs_x.z * half.x + abs_y.z * half.y + abs_z.z * half.z,
                );
                let wc = pos + rot * center;
                (wc - ext, wc + ext)
            }
            JoltShape::Cylinder { half_height, radius } | JoltShape::Cone { half_height, radius } => {
                let axis = (rot * Vec3::Y) * half_height.max(0.0);
                let a = pos + axis;
                let b = pos - axis;
                let r = Vec3::splat(radius.max(1e-4));
                (a.min(b) - r, a.max(b) + r)
            }
            JoltShape::ConvexHull { aabb_min, aabb_max, .. } => {
                let center = (*aabb_min + *aabb_max) * 0.5;
                let half = ((*aabb_max - *aabb_min) * 0.5).max(Vec3::splat(1e-3));
                let m = Mat3::from_quat(rot);
                let abs_x = m.x_axis.abs();
                let abs_y = m.y_axis.abs();
                let abs_z = m.z_axis.abs();
                let ext = Vec3::new(
                    abs_x.x * half.x + abs_y.x * half.y + abs_z.x * half.z,
                    abs_x.y * half.x + abs_y.y * half.y + abs_z.y * half.z,
                    abs_x.z * half.x + abs_y.z * half.y + abs_z.z * half.z,
                );
                let wc = pos + rot * center;
                (wc - ext, wc + ext)
            }
            JoltShape::Compound { children } => {
                let mut mn = Vec3::splat(f32::INFINITY);
                let mut mx = Vec3::splat(f32::NEG_INFINITY);
                for ch in children {
                    let (cmin, cmax) = ch.shape.world_aabb(
                        pos + rot * ch.position,
                        (rot * ch.rotation).normalize(),
                    );
                    mn = mn.min(cmin);
                    mx = mx.max(cmax);
                }
                if children.is_empty() {
                    (pos - Vec3::splat(0.1), pos + Vec3::splat(0.1))
                } else {
                    (mn, mx)
                }
            }
        }
    }

    pub fn local_inv_inertia(&self, mass: f32) -> Vec3 {
        let m = mass.max(1e-4);
        match self {
            JoltShape::Sphere { radius } => {
                let r = radius.max(1e-3);
                let i = (0.4 * m * r * r).max(1e-5);
                Vec3::splat(1.0 / i)
            }
            JoltShape::Box { half_extents } => {
                let he = half_extents.max(Vec3::splat(1e-3));
                let sx = he.x * 2.0;
                let sy = he.y * 2.0;
                let sz = he.z * 2.0;
                let ix = ((m / 12.0) * (sy * sy + sz * sz)).max(1e-5);
                let iy = ((m / 12.0) * (sx * sx + sz * sz)).max(1e-5);
                let iz = ((m / 12.0) * (sx * sx + sy * sy)).max(1e-5);
                Vec3::new(1.0 / ix, 1.0 / iy, 1.0 / iz)
            }
            JoltShape::Capsule {
                half_height,
                radius,
            } => {
                let r = radius.max(1e-3);
                let h = (half_height * 2.0).max(1e-3);
                let iy = (0.5 * m * r * r).max(1e-5);
                let ixz = ((m / 12.0) * (3.0 * r * r + h * h)).max(1e-5);
                Vec3::new(1.0 / ixz, 1.0 / iy, 1.0 / ixz)
            }
            JoltShape::Plane { .. } => Vec3::ZERO,
            JoltShape::TriangleMesh {
                aabb_min, aabb_max, ..
            } => {
                let sz = (*aabb_max - *aabb_min).max(Vec3::splat(0.02));
                let ix = ((m / 12.0) * (sz.y * sz.y + sz.z * sz.z)).max(1e-5);
                let iy = ((m / 12.0) * (sz.x * sz.x + sz.z * sz.z)).max(1e-5);
                let iz = ((m / 12.0) * (sz.x * sz.x + sz.y * sz.y)).max(1e-5);
                Vec3::new(1.0 / ix, 1.0 / iy, 1.0 / iz)
            }
            JoltShape::Cylinder { half_height, radius } => {
                // Solid cylinder: Iy = ½mr², Ix/z = m(3r²+h²)/12.
                let r = radius.max(1e-3);
                let h = (half_height * 2.0).max(1e-3);
                let iy = (0.5 * m * r * r).max(1e-5);
                let ixz = ((m / 12.0) * (3.0 * r * r + h * h)).max(1e-5);
                Vec3::new(1.0 / ixz, 1.0 / iy, 1.0 / ixz)
            }
            JoltShape::Cone { half_height, radius } => {
                // Solid cone (apex +Y): Iy = (3/10)mr², Ix/z ≈ (3/20)m(r² + h²/4).
                let r = radius.max(1e-3);
                let h = (half_height * 2.0).max(1e-3);
                let iy = (0.3 * m * r * r).max(1e-5);
                let ixz = ((3.0 / 20.0) * m * (r * r + h * h / 4.0)).max(1e-5);
                Vec3::new(1.0 / ixz, 1.0 / iy, 1.0 / ixz)
            }
            JoltShape::ConvexHull { aabb_min, aabb_max, .. } => {
                let sz = (*aabb_max - *aabb_min).max(Vec3::splat(0.02));
                let ix = ((m / 12.0) * (sz.y * sz.y + sz.z * sz.z)).max(1e-5);
                let iy = ((m / 12.0) * (sz.x * sz.x + sz.z * sz.z)).max(1e-5);
                let iz = ((m / 12.0) * (sz.x * sz.x + sz.y * sz.y)).max(1e-5);
                Vec3::new(1.0 / ix, 1.0 / iy, 1.0 / iz)
            }
            JoltShape::Compound { children } => {
                // Parallel-axis sum with volume-proportional child masses
                // (bounding-sphere volumes; documented approximation).
                if children.is_empty() {
                    return Vec3::ZERO;
                }
                let vols: Vec<f32> = children
                    .iter()
                    .map(|ch| {
                        let (mn, mx) = ch.shape.world_aabb(Vec3::ZERO, Quat::IDENTITY);
                        ((mx - mn).x * (mx - mn).y * (mx - mn).z).max(1e-6)
                    })
                    .collect();
                let tot: f32 = vols.iter().sum();
                let mut inertia = glam::Mat3::ZERO;
                for (ch, vol) in children.iter().zip(vols.iter()) {
                    let mc = m * vol / tot.max(1e-9);
                    let inv_local = ch.shape.local_inv_inertia(mc);
                    let local_i = if inv_local.x > 1e-9 || inv_local.y > 1e-9 || inv_local.z > 1e-9 {
                        glam::Mat3::from_diagonal(Vec3::new(
                            1.0 / inv_local.x.max(1e-9),
                            1.0 / inv_local.y.max(1e-9),
                            1.0 / inv_local.z.max(1e-9),
                        ))
                    } else {
                        glam::Mat3::ZERO
                    };
                    let r = Mat3::from_quat(ch.rotation);
                    let i_world = r * local_i * r.transpose();
                    let d = ch.position;
                    let parallel = mc * (Mat3::from_diagonal(Vec3::splat(d.length_squared())) - glam::Mat3::from_cols(
                        Vec3::new(d.x * d.x, d.y * d.x, d.z * d.x),
                        Vec3::new(d.x * d.y, d.y * d.y, d.z * d.y),
                        Vec3::new(d.x * d.z, d.y * d.z, d.z * d.z),
                    ));
                    inertia += i_world + parallel;
                }
                let inv = inertia.inverse();
                if inv.is_finite() {
                    Vec3::new(inv.x_axis.x, inv.y_axis.y, inv.z_axis.z).max(Vec3::ZERO)
                } else {
                    Vec3::ZERO
                }
            }
        }
    }
}
