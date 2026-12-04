//! Universal Geometry Core — powered directly by `forma_core` (Z-up -> Y-up via `forma_bridge`).
//!
//! Legacy hand-rolled Aetheria primitive/surface builders have been removed to eliminate duplication;
//! all primitives, extrusions, revolves, sweeps, lofts, and subdivisions execute on `forma_core::PolyMesh`.

use crate::mesh::{MeshData, Vertex};
use crate::parametric::forma_bridge::{
    forma_subsurf_catmull_clark, poly_mesh_to_mesh_data, y_up_to_z_up, z_up_to_y_up,
};
use forma_core::curves::{eval_bezier_3d, make_sweep_advanced};
use forma_core::primitives::{
    make_box, make_cone, make_cylinder, make_extrude_2d, make_loft, make_revolve, make_sphere,
    make_torus,
};
use glam::{Mat4, Quat, Vec2, Vec3};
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

    fn to_forma_2d(&self) -> Vec<(f64, f64)> {
        self.points
            .iter()
            .map(|p| (p.x as f64, (-p.y) as f64))
            .collect()
    }
}

pub fn prim_box(size: [f32; 3]) -> MeshData {
    let poly = make_box(
        size[0].max(1e-4) as f64,
        size[2].max(1e-4) as f64,
        size[1].max(1e-4) as f64,
        1,
    );
    poly_mesh_to_mesh_data(&poly)
}

pub fn prim_sphere(radius: f32, rings: u32, segs: u32) -> MeshData {
    let poly = make_sphere(
        radius.max(1e-4) as f64,
        (segs as usize).clamp(4, 64),
        (rings as usize).clamp(3, 48),
        1,
    );
    poly_mesh_to_mesh_data(&poly)
}

pub fn prim_cylinder(radius: f32, height: f32, segs: u32) -> MeshData {
    let poly = make_cylinder(
        radius.max(1e-4) as f64,
        height.max(1e-4) as f64,
        (segs as usize).clamp(4, 64),
        1,
    );
    poly_mesh_to_mesh_data(&poly)
}

pub fn prim_cone(radius_bottom: f32, radius_top: f32, height: f32, segs: u32) -> MeshData {
    let poly = make_cone(
        radius_bottom.max(1e-4) as f64,
        radius_top.max(0.0) as f64,
        height.max(1e-4) as f64,
        (segs as usize).clamp(4, 64),
        1,
    );
    poly_mesh_to_mesh_data(&poly)
}

pub fn prim_capsule(radius: f32, height: f32, segs: u32) -> MeshData {
    let r = radius.max(1e-4);
    let cyl_h = (height - 2.0 * r).max(0.01);
    let body = prim_cylinder(r, cyl_h, segs);
    let cap_top = transform_mesh(
        &prim_sphere(r, (segs / 2).max(4), segs),
        Mat4::from_translation(Vec3::new(0.0, cyl_h, 0.0)),
    );
    let cap_bot = prim_sphere(r, (segs / 2).max(4), segs);
    merge_meshes(&[body, cap_top, cap_bot])
}

pub fn prim_plane(width: f32, depth: f32) -> MeshData {
    prim_box([width.max(1e-4), 0.01, depth.max(1e-4)])
}

pub fn prim_torus(major_r: f32, minor_r: f32, major_segs: usize, minor_segs: usize) -> MeshData {
    let poly = make_torus(
        major_r.max(1e-3) as f64,
        minor_r.max(1e-4) as f64,
        major_segs.clamp(6, 64),
        minor_segs.clamp(4, 32),
        1,
    );
    poly_mesh_to_mesh_data(&poly)
}

pub fn sample_catmull_rom(ctrl: &[Vec3], samples_per_seg: usize) -> Vec<Vec3> {
    if ctrl.len() < 2 {
        return ctrl.to_vec();
    }
    let steps = samples_per_seg.max(1);
    let mut out = Vec::with_capacity((ctrl.len() - 1) * steps + 1);
    for i in 0..ctrl.len() - 1 {
        let p0 = if i == 0 { ctrl[0] } else { ctrl[i - 1] };
        let p1 = ctrl[i];
        let p2 = ctrl[i + 1];
        let p3 = if i + 2 < ctrl.len() { ctrl[i + 2] } else { ctrl[i + 1] };
        for s in 0..steps {
            let t = s as f32 / steps as f32;
            let t2 = t * t;
            let t3 = t2 * t;
            let pt = 0.5
                * ((2.0 * p1)
                    + (-p0 + p2) * t
                    + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
                    + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3);
            out.push(pt);
        }
    }
    out.push(*ctrl.last().unwrap());
    out
}

pub fn sample_cubic_bezier(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, steps: usize) -> Vec<Vec3> {
    let ctrl = [
        y_up_to_z_up(p0.to_array()),
        y_up_to_z_up(p1.to_array()),
        y_up_to_z_up(p2.to_array()),
        y_up_to_z_up(p3.to_array()),
    ];
    match eval_bezier_3d(&ctrl, steps.max(1)) {
        Ok(pts) => pts
            .into_iter()
            .map(|p| Vec3::from_array(z_up_to_y_up(p)))
            .collect(),
        Err(_) => vec![p0, p3],
    }
}

pub fn transform_mesh(mesh: &MeshData, mat: Mat4) -> MeshData {
    let normal_mat = mat.inverse().transpose();
    let flip = mat.determinant() < 0.0;
    let vertices = mesh
        .vertices
        .iter()
        .map(|v| {
            let p = mat.transform_point3(Vec3::from_array(v.pos));
            let n = normal_mat.transform_vector3(Vec3::from_array(v.normal)).normalize_or_zero();
            let sn = normal_mat
                .transform_vector3(Vec3::from_array(v.smooth_normal))
                .normalize_or_zero();
            Vertex {
                pos: p.to_array(),
                normal: n.to_array(),
                smooth_normal: sn.to_array(),
                uv: v.uv,
            }
        })
        .collect();
    let mut indices = mesh.indices.clone();
    if flip {
        for tri in indices.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
    }
    MeshData { vertices, indices }
}

pub fn merge_meshes(parts: &[MeshData]) -> MeshData {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for m in parts {
        let base = vertices.len() as u32;
        vertices.extend_from_slice(&m.vertices);
        indices.extend(m.indices.iter().map(|&i| base + i));
    }
    MeshData { vertices, indices }
}

pub fn extrude_profile(profile: &Profile2d, height: f32) -> MeshData {
    let pts = profile.to_forma_2d();
    match make_extrude_2d(&pts, 0.0, height.max(1e-4) as f64, 1) {
        Ok(poly) => poly_mesh_to_mesh_data(&poly),
        Err(_) => MeshData {
            vertices: Vec::new(),
            indices: Vec::new(),
        },
    }
}

pub fn revolve_profile(profile: &[(f32, f32)], segs: usize) -> MeshData {
    let pts: Vec<(f64, f64)> = profile.iter().map(|&(r, y)| (r as f64, y as f64)).collect();
    match make_revolve(&pts, segs.clamp(4, 64), 1) {
        Ok(poly) => poly_mesh_to_mesh_data(&poly),
        Err(_) => MeshData {
            vertices: Vec::new(),
            indices: Vec::new(),
        },
    }
}

pub fn sweep_along_path(profile: &Profile2d, path: &[Vec3], cap_ends: bool) -> MeshData {
    let pts = profile.to_forma_2d();
    let fpath: Vec<_> = path.iter().map(|p| y_up_to_z_up(p.to_array())).collect();
    match make_sweep_advanced(&pts, &fpath, 1.0, 0.0, !cap_ends, 1) {
        Ok(poly) => poly_mesh_to_mesh_data(&poly),
        Err(_) => MeshData {
            vertices: Vec::new(),
            indices: Vec::new(),
        },
    }
}

pub fn loft_profiles(profiles: &[(&Profile2d, Mat4)], _cap_ends: bool) -> MeshData {
    if profiles.len() < 2 {
        return MeshData {
            vertices: Vec::new(),
            indices: Vec::new(),
        };
    }
    let sections: Vec<(f64, Vec<(f64, f64)>)> = profiles
        .iter()
        .map(|(prof, mat)| {
            let mut z_sum = 0.0f64;
            let mut ring = Vec::with_capacity(prof.points.len());
            for &p2 in &prof.points {
                let p3 = mat.transform_point3(Vec3::new(p2.x, 0.0, p2.y));
                let fp = y_up_to_z_up(p3.to_array());
                z_sum += fp.z;
                ring.push((fp.x, fp.y));
            }
            let z_avg = z_sum / prof.points.len().max(1) as f64;
            (z_avg, ring)
        })
        .collect();
    let segs = profiles[0].0.points.len().max(3);
    match make_loft(&sections, segs, 1) {
        Ok(poly) => poly_mesh_to_mesh_data(&poly),
        Err(_) => MeshData {
            vertices: Vec::new(),
            indices: Vec::new(),
        },
    }
}

pub fn subdivide_midpoint(mesh: &MeshData, levels: usize) -> MeshData {
    forma_subsurf_catmull_clark(mesh, levels, None).unwrap_or_else(|_| mesh.clone())
}

pub fn quat_from_euler_deg(deg: [f32; 3]) -> Quat {
    Quat::from_euler(
        glam::EulerRot::YXZ,
        deg[1].to_radians(),
        deg[0].to_radians(),
        deg[2].to_radians(),
    )
}
