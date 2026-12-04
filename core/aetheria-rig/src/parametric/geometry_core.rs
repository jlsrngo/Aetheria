//! Universal Geometry Core (Part 6/19): composable primitives, 2D profiles,
//! 3D curves, and mesh topology operations (`extrude`, `revolve`, `sweep`, `loft`, `subdivide`).

use crate::mesh::{box_mesh, capsule, ground_quad, tapered_limb, uv_sphere, MeshData, Vertex};
use glam::{Mat4, Quat, Vec2, Vec3};
use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};

#[derive(Debug, Clone)]
pub struct Profile2d {
    pub points: Vec<Vec2>,
    pub closed: bool,
}

impl Profile2d {
    pub fn rect(width: f32, depth: f32) -> Self {
        let hw = (width * 0.5).max(1e-4);
        let hd = (depth * 0.5).max(1e-4);
        Self {
            points: vec![
                Vec2::new(-hw, -hd),
                Vec2::new(hw, -hd),
                Vec2::new(hw, hd),
                Vec2::new(-hw, hd),
            ],
            closed: true,
        }
    }

    pub fn circle(radius: f32, segs: usize) -> Self {
        let r = radius.max(1e-4);
        let n = segs.clamp(3, 64);
        let points = (0..n)
            .map(|i| {
                let a = (i as f32 / n as f32) * TAU;
                Vec2::new(r * a.cos(), r * a.sin())
            })
            .collect();
        Self { points, closed: true }
    }

    pub fn regular_polygon(radius: f32, sides: usize) -> Self {
        Self::circle(radius, sides)
    }

    pub fn rounded_rect(width: f32, depth: f32, radius: f32, corner_segs: usize) -> Self {
        let hw = (width * 0.5).max(1e-3);
        let hd = (depth * 0.5).max(1e-3);
        let r = radius.clamp(1e-4, hw.min(hd) * 0.95);
        let cs = corner_segs.clamp(1, 16);
        let centers = [
            (Vec2::new(hw - r, hd - r), 0.0),
            (Vec2::new(-hw + r, hd - r), PI * 0.5),
            (Vec2::new(-hw + r, -hd + r), PI),
            (Vec2::new(hw - r, -hd + r), PI * 1.5),
        ];
        let mut points = Vec::with_capacity(4 * (cs + 1));
        for (c, start_a) in centers {
            for s in 0..=cs {
                let a = start_a + (s as f32 / cs as f32) * (PI * 0.5);
                points.push(c + Vec2::new(r * a.cos(), r * a.sin()));
            }
        }
        Self { points, closed: true }
    }
}

pub fn prim_box(size: [f32; 3]) -> MeshData {
    box_mesh([
        (size[0] * 0.5).max(1e-4),
        (size[1] * 0.5).max(1e-4),
        (size[2] * 0.5).max(1e-4),
    ])
}

pub fn prim_sphere(radius: f32, rings: u32, segs: u32) -> MeshData {
    uv_sphere(radius.max(1e-4), rings.max(4), segs.max(6))
}

pub fn prim_cylinder(radius: f32, height: f32, segs: u32) -> MeshData {
    let mut m = tapered_limb(radius.max(1e-4), radius.max(1e-4), height.max(1e-4), segs.max(6));
    m.compute_welded_smooth_normals();
    m
}

pub fn prim_cone(radius_bottom: f32, radius_top: f32, height: f32, segs: u32) -> MeshData {
    let mut m = tapered_limb(
        radius_bottom.max(1e-4),
        radius_top.max(1e-4),
        height.max(1e-4),
        segs.max(6),
    );
    m.compute_welded_smooth_normals();
    m
}

pub fn prim_capsule(radius: f32, height: f32, segs: u32) -> MeshData {
    capsule(radius.max(1e-4), height.max(radius * 2.0 + 1e-4), segs.max(6), 4, false)
}

pub fn prim_plane(width: f32, depth: f32) -> MeshData {
    ground_quad((width * 0.5).max(1e-4), (depth * 0.5).max(1e-4))
}

pub fn prim_torus(major_r: f32, minor_r: f32, major_segs: usize, minor_segs: usize) -> MeshData {
    let mr = major_r.max(1e-3);
    let nr = minor_r.max(1e-4);
    let ms = major_segs.clamp(6, 64);
    let ns = minor_segs.clamp(4, 32);
    let mut vertices = Vec::with_capacity((ms + 1) * (ns + 1));
    let mut indices = Vec::with_capacity(ms * ns * 6);
    for i in 0..=ms {
        let u = i as f32 / ms as f32;
        let theta = u * TAU;
        let c_th = theta.cos();
        let s_th = theta.sin();
        for j in 0..=ns {
            let v = j as f32 / ns as f32;
            let phi = v * TAU;
            let c_ph = phi.cos();
            let s_ph = phi.sin();
            let r = mr + nr * c_ph;
            let pos = Vec3::new(r * c_th, nr * s_ph, r * s_th);
            let n = Vec3::new(c_ph * c_th, s_ph, c_ph * s_th).normalize();
            vertices.push(Vertex {
                pos: pos.to_array(),
                normal: n.to_array(),
                smooth_normal: n.to_array(),
                uv: [u, v],
            });
        }
    }
    let stride = (ns + 1) as u32;
    for i in 0..ms as u32 {
        for j in 0..ns as u32 {
            let a = i * stride + j;
            let b = (i + 1) * stride + j;
            let c = (i + 1) * stride + (j + 1);
            let d = i * stride + (j + 1);
            indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
    MeshData { vertices, indices }
}

pub fn sample_catmull_rom(ctrl: &[Vec3], samples_per_seg: usize) -> Vec<Vec3> {
    if ctrl.len() < 2 {
        return ctrl.to_vec();
    }
    let n = ctrl.len();
    let steps = samples_per_seg.clamp(2, 32);
    let mut out = Vec::new();
    for i in 0..(n - 1) {
        let p0 = ctrl[i.saturating_sub(1)];
        let p1 = ctrl[i];
        let p2 = ctrl[i + 1];
        let p3 = ctrl[(i + 2).min(n - 1)];
        for s in 0..steps {
            let t = s as f32 / steps as f32;
            let t2 = t * t;
            let t3 = t2 * t;
            let pos = 0.5
                * ((2.0 * p1)
                    + (-p0 + p2) * t
                    + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
                    + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3);
            out.push(pos);
        }
    }
    out.push(*ctrl.last().unwrap());
    out
}

pub fn sample_cubic_bezier(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, steps: usize) -> Vec<Vec3> {
    let n = steps.clamp(2, 64);
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            p0 * (u * u * u)
                + p1 * (3.0 * u * u * t)
                + p2 * (3.0 * u * t * t)
                + p3 * (t * t * t)
        })
        .collect()
}

pub fn transform_mesh(mesh: &MeshData, mat: Mat4) -> MeshData {
    let inv_t = mat.inverse().transpose();
    let vertices = mesh
        .vertices
        .iter()
        .map(|v| {
            let pos = mat.transform_point3(Vec3::from_array(v.pos)).to_array();
            let normal = inv_t
                .transform_vector3(Vec3::from_array(v.normal))
                .normalize_or_zero()
                .to_array();
            let smooth_normal = inv_t
                .transform_vector3(Vec3::from_array(v.smooth_normal))
                .normalize_or_zero()
                .to_array();
            Vertex {
                pos,
                normal,
                smooth_normal,
                uv: v.uv,
            }
        })
        .collect();
    MeshData {
        vertices,
        indices: mesh.indices.clone(),
    }
}

pub fn merge_meshes(parts: &[MeshData]) -> MeshData {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for m in parts {
        let base = vertices.len() as u32;
        vertices.extend_from_slice(&m.vertices);
        indices.extend(m.indices.iter().map(|&i| i + base));
    }
    MeshData { vertices, indices }
}

pub fn extrude_profile(profile: &Profile2d, height: f32) -> MeshData {
    let path = vec![Vec3::ZERO, Vec3::new(0.0, height.max(1e-4), 0.0)];
    sweep_along_path(profile, &path, true)
}

pub fn revolve_profile(profile: &[(f32, f32)], segs: usize) -> MeshData {
    if profile.len() < 2 {
        return MeshData {
            vertices: Vec::new(),
            indices: Vec::new(),
        };
    }
    let s = segs.clamp(4, 64);
    let m = profile.len();
    let mut vertices = Vec::with_capacity((s + 1) * m);
    let mut indices = Vec::with_capacity(s * (m - 1) * 6);
    for i in 0..=s {
        let u = i as f32 / s as f32;
        let a = u * TAU;
        let (ca, sa) = (a.cos(), a.sin());
        for (j, &(r, y)) in profile.iter().enumerate() {
            let v = j as f32 / (m - 1) as f32;
            let pos = Vec3::new(r * ca, y, r * sa);
            let n = Vec3::new(ca, 0.0, sa);
            vertices.push(Vertex {
                pos: pos.to_array(),
                normal: n.to_array(),
                smooth_normal: n.to_array(),
                uv: [u, v],
            });
        }
    }
    for i in 0..s as u32 {
        for j in 0..(m - 1) as u32 {
            let a = i * m as u32 + j;
            let b = (i + 1) * m as u32 + j;
            let c = (i + 1) * m as u32 + (j + 1);
            let d = i * m as u32 + (j + 1);
            indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
    let mut mesh = MeshData { vertices, indices };
    recompute_face_normals(&mut mesh);
    mesh.compute_welded_smooth_normals();
    mesh
}

pub fn sweep_along_path(profile: &Profile2d, path: &[Vec3], cap_ends: bool) -> MeshData {
    if profile.points.len() < 2 || path.len() < 2 {
        return MeshData {
            vertices: Vec::new(),
            indices: Vec::new(),
        };
    }
    let rings: Vec<Vec<Vec3>> = path
        .windows(2)
        .enumerate()
        .map(|(i, w)| {
            let tangent = (w[1] - w[0]).normalize_or_zero();
            let t = if tangent.length_squared() < 1e-6 { Vec3::Y } else { tangent };
            let up = if t.y.abs() > 0.92 { Vec3::Z } else { Vec3::Y };
            let right = t.cross(up).normalize();
            let binorm = right.cross(t).normalize();
            let origin = if i == 0 { w[0] } else { w[1] };
            profile
                .points
                .iter()
                .map(|p| origin + right * p.x + binorm * p.y)
                .collect()
        })
        .collect();
    let mut full_rings = Vec::with_capacity(path.len());
    // First ring at path[0], remaining rings at path[1..]
    let t0 = (path[1] - path[0]).normalize_or_zero();
    let t0 = if t0.length_squared() < 1e-6 { Vec3::Y } else { t0 };
    let up0 = if t0.y.abs() > 0.92 { Vec3::Z } else { Vec3::Y };
    let r0 = t0.cross(up0).normalize();
    let b0 = r0.cross(t0).normalize();
    full_rings.push(
        profile
            .points
            .iter()
            .map(|p| path[0] + r0 * p.x + b0 * p.y)
            .collect::<Vec<_>>(),
    );
    for (idx, w) in path.windows(2).enumerate() {
        let _ = idx;
        let t = (w[1] - w[0]).normalize_or_zero();
        let t = if t.length_squared() < 1e-6 { Vec3::Y } else { t };
        let up = if t.y.abs() > 0.92 { Vec3::Z } else { Vec3::Y };
        let r = t.cross(up).normalize();
        let b = r.cross(t).normalize();
        full_rings.push(
            profile
                .points
                .iter()
                .map(|p| w[1] + r * p.x + b * p.y)
                .collect::<Vec<_>>(),
        );
    }
    let _ = rings;
    loft_rings(&full_rings, profile.closed, cap_ends)
}

pub fn loft_profiles(profiles: &[(&Profile2d, Mat4)], cap_ends: bool) -> MeshData {
    if profiles.len() < 2 {
        return MeshData {
            vertices: Vec::new(),
            indices: Vec::new(),
        };
    }
    let n = profiles[0].0.points.len();
    if n < 2 || profiles.iter().any(|(p, _)| p.points.len() != n) {
        return MeshData {
            vertices: Vec::new(),
            indices: Vec::new(),
        };
    }
    let rings: Vec<Vec<Vec3>> = profiles
        .iter()
        .map(|(p, xf)| {
            p.points
                .iter()
                .map(|pt| xf.transform_point3(Vec3::new(pt.x, 0.0, pt.y)))
                .collect()
        })
        .collect();
    loft_rings(&rings, profiles[0].0.closed, cap_ends)
}

fn loft_rings(rings: &[Vec<Vec3>], closed: bool, cap_ends: bool) -> MeshData {
    let ring_count = rings.len();
    let pts_per_ring = rings[0].len();
    let mut vertices = Vec::with_capacity(ring_count * pts_per_ring);
    let mut indices = Vec::new();
    for (ri, ring) in rings.iter().enumerate() {
        let v = ri as f32 / (ring_count - 1).max(1) as f32;
        for (pi, &p) in ring.iter().enumerate() {
            let u = pi as f32 / pts_per_ring as f32;
            vertices.push(Vertex {
                pos: p.to_array(),
                normal: [0.0, 1.0, 0.0],
                smooth_normal: [0.0, 1.0, 0.0],
                uv: [u, v],
            });
        }
    }
    let segs = if closed { pts_per_ring } else { pts_per_ring - 1 };
    for ri in 0..(ring_count - 1) {
        let r0 = (ri * pts_per_ring) as u32;
        let r1 = ((ri + 1) * pts_per_ring) as u32;
        for pi in 0..segs {
            let next = ((pi + 1) % pts_per_ring) as u32;
            let a = r0 + pi as u32;
            let b = r0 + next;
            let c = r1 + next;
            let d = r1 + pi as u32;
            indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
    if cap_ends && closed && pts_per_ring >= 3 {
        // Bottom cap
        let bot_center: Vec3 = rings[0].iter().copied().sum::<Vec3>() / pts_per_ring as f32;
        let bot_c_idx = vertices.len() as u32;
        vertices.push(Vertex {
            pos: bot_center.to_array(),
            normal: [0.0, -1.0, 0.0],
            smooth_normal: [0.0, -1.0, 0.0],
            uv: [0.5, 0.5],
        });
        for pi in 0..pts_per_ring {
            let next = (pi + 1) % pts_per_ring;
            indices.extend_from_slice(&[bot_c_idx, next as u32, pi as u32]);
        }
        // Top cap
        let top_ring_off = ((ring_count - 1) * pts_per_ring) as u32;
        let top_center: Vec3 =
            rings[ring_count - 1].iter().copied().sum::<Vec3>() / pts_per_ring as f32;
        let top_c_idx = vertices.len() as u32;
        vertices.push(Vertex {
            pos: top_center.to_array(),
            normal: [0.0, 1.0, 0.0],
            smooth_normal: [0.0, 1.0, 0.0],
            uv: [0.5, 0.5],
        });
        for pi in 0..pts_per_ring {
            let next = (pi + 1) % pts_per_ring;
            indices.extend_from_slice(&[top_c_idx, top_ring_off + pi as u32, top_ring_off + next as u32]);
        }
    }
    let mut mesh = MeshData { vertices, indices };
    recompute_face_normals(&mut mesh);
    mesh.compute_welded_smooth_normals();
    mesh
}

pub fn subdivide_midpoint(mesh: &MeshData, levels: usize) -> MeshData {
    let mut cur = mesh.clone();
    for _ in 0..levels.min(3) {
        let mut verts = cur.vertices.clone();
        let mut edge_mid: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        let mut new_indices = Vec::with_capacity(cur.indices.len() * 4);
        let mut get_mid = |a: u32, b: u32| -> u32 {
            let key = if a < b { (a, b) } else { (b, a) };
            if let Some(&idx) = edge_mid.get(&key) {
                return idx;
            }
            let va = &verts[a as usize];
            let vb = &verts[b as usize];
            let idx = verts.len() as u32;
            verts.push(Vertex {
                pos: [
                    0.5 * (va.pos[0] + vb.pos[0]),
                    0.5 * (va.pos[1] + vb.pos[1]),
                    0.5 * (va.pos[2] + vb.pos[2]),
                ],
                normal: [
                    0.5 * (va.normal[0] + vb.normal[0]),
                    0.5 * (va.normal[1] + vb.normal[1]),
                    0.5 * (va.normal[2] + vb.normal[2]),
                ],
                smooth_normal: va.smooth_normal,
                uv: [0.5 * (va.uv[0] + vb.uv[0]), 0.5 * (va.uv[1] + vb.uv[1])],
            });
            edge_mid.insert(key, idx);
            idx
        };
        for tri in cur.indices.chunks_exact(3) {
            let (a, b, c) = (tri[0], tri[1], tri[2]);
            let ab = get_mid(a, b);
            let bc = get_mid(b, c);
            let ca = get_mid(c, a);
            new_indices.extend_from_slice(&[a, ab, ca, ab, b, bc, ca, bc, c, ab, bc, ca]);
        }
        cur = MeshData {
            vertices: verts,
            indices: new_indices,
        };
    }
    cur.compute_welded_smooth_normals();
    cur
}

fn recompute_face_normals(mesh: &mut MeshData) {
    let mut acc = vec![Vec3::ZERO; mesh.vertices.len()];
    for tri in mesh.indices.chunks_exact(3) {
        let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let a = Vec3::from_array(mesh.vertices[ia].pos);
        let b = Vec3::from_array(mesh.vertices[ib].pos);
        let c = Vec3::from_array(mesh.vertices[ic].pos);
        let fn_ = (b - a).cross(c - a);
        acc[ia] += fn_;
        acc[ib] += fn_;
        acc[ic] += fn_;
    }
    for (i, n) in acc.into_iter().enumerate() {
        let nn = n.normalize_or_zero();
        let out = if nn.length_squared() < 1e-6 { Vec3::Y } else { nn };
        mesh.vertices[i].normal = out.to_array();
    }
}

pub fn quat_from_euler_deg(deg: [f32; 3]) -> Quat {
    Quat::from_euler(
        glam::EulerRot::YXZ,
        deg[1].to_radians(),
        deg[0].to_radians(),
        deg[2].to_radians(),
    )
}
