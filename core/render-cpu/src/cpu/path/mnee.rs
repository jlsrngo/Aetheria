//! Manifold Next Event Estimation (`REN-01`, Cycles `mnee.h` Newton solver).
//!
//! Solves the specular manifold half-vector constraint `C(x) = T(x) . h(x) = 0`
//! via damped Newton iterations (up to [`MNEE_MAX_ITERATIONS`] = 64) on
//! transmissive/refractive interfaces between a diffuse receiver and a light
//! source, producing low-variance caustics without photon-map density blur.

use crate::bvh::SceneBvh;
use crate::cpu::bsdf::{fresnel_dielectric, intersect_closest_alpha, SurfacePoint};
use crate::ir::{LightKind, Onb, Ray, Scene, Vec3, LOBE_TRANSMISSION, PI};

/// Maximum Newton iterations matching Blender Cycles `MNEE_MAX_ITERATIONS`.
pub const MNEE_MAX_ITERATIONS: usize = 64;
const MNEE_CONSTRAINT_EPS: f32 = 1e-4;
const MNEE_STEP_EPS: f32 = 1e-3;

#[inline]
fn light_sample_pos_and_rad(scene: &Scene, light_idx: usize) -> Option<(Vec3, Vec3)> {
    let l = scene.lights.get(light_idx)?;
    let pos = match l.kind {
        LightKind::Sun { .. } => (-l.dir).normalize() * 1000.0,
        _ => l.pos,
    };
    Some((pos, l.color * l.power))
}

#[inline]
fn constraint_tangent(x: Vec3, n: Vec3, x_prev: Vec3, x_next: Vec3, eta: f32) -> (f32, f32) {
    let wi = (x_next - x).normalize();
    let wo = (x_prev - x).normalize();
    let hv = if (eta - 1.0).abs() > 1e-4 {
        wo + wi * eta
    } else {
        wo + wi
    };
    let len = hv.len();
    let h = if len > 1e-6 { hv / len } else { n };
    let onb = Onb::from_normal(n);
    (h.dot(onb.t), h.dot(onb.b))
}

/// Attempts a 1-bounce refractive/reflective MNEE caustic connection from `sp`
/// toward `light_idx` through a transmissive seed ray.
pub fn evaluate_mnee_caustic(
    scene: &Scene,
    bvh: &SceneBvh,
    sp: &SurfacePoint,
    light_idx: usize,
    has_alpha_mask: bool,
) -> Vec3 {
    let Some((x_light, light_power)) = light_sample_pos_and_rad(scene, light_idx) else {
        return Vec3::ZERO;
    };
    let x0 = sp.pos + sp.geom_n * 1e-4;
    let to_light = x_light - x0;
    let dist_l = to_light.len();
    if dist_l < 1e-4 {
        return Vec3::ZERO;
    }
    let seed_dir = to_light / dist_l;
    if seed_dir.dot(sp.shading_n) <= 0.0 {
        return Vec3::ZERO;
    }

    let seed_ray = Ray::new(x0, seed_dir, 1e-4, dist_l - 1e-4);
    let Some(mut hit) = intersect_closest_alpha(scene, bvh, &seed_ray, has_alpha_mask) else {
        return Vec3::ZERO;
    };
    let tri0 = &bvh.tris[hit.tri_idx as usize];
    let mat0 = &scene.materials[tri0.mat_idx as usize];
    if (mat0.pbr.flags & LOBE_TRANSMISSION) == 0 && mat0.pbr.transmission_weight < 0.25 {
        return Vec3::ZERO;
    }

    let mut x1 = seed_ray.origin + seed_ray.dir * hit.t;
    let (mut n1, _) = tri0.interp_normal_uv(scene, hit.u, hit.v);
    if n1.dot(-seed_dir) < 0.0 {
        n1 = -n1;
    }
    let eta = mat0.pbr.specular_ior.max(1.01);
    let mut beta = 1.0f32;
    let mut converged = false;

    for _ in 0..MNEE_MAX_ITERATIONS {
        let (cu, cv) = constraint_tangent(x1, n1, x0, x_light, eta);
        let err = (cu * cu + cv * cv).sqrt();
        if err < MNEE_CONSTRAINT_EPS {
            converged = true;
            break;
        }
        let onb = Onb::from_normal(n1);
        let (cu_du, cv_du) = constraint_tangent(x1 + onb.t * MNEE_STEP_EPS, n1, x0, x_light, eta);
        let (cu_dv, cv_dv) = constraint_tangent(x1 + onb.b * MNEE_STEP_EPS, n1, x0, x_light, eta);
        let j00 = (cu_du - cu) / MNEE_STEP_EPS;
        let j10 = (cv_du - cv) / MNEE_STEP_EPS;
        let j01 = (cu_dv - cu) / MNEE_STEP_EPS;
        let j11 = (cv_dv - cv) / MNEE_STEP_EPS;
        let det = j00 * j11 - j01 * j10;
        if det.abs() < 1e-8 {
            beta *= 0.5;
            if beta < 0.05 {
                break;
            }
            continue;
        }
        let du = -(j11 * cu - j01 * cv) / det;
        let dv = -(-j10 * cu + j00 * cv) / det;
        let step = (onb.t * du + onb.b * dv) * beta;
        let cand = x1 + step;
        let proj_dir = (cand - x0).normalize();
        let proj_ray = Ray::new(x0, proj_dir, 1e-4, dist_l);
        if let Some(nh) = intersect_closest_alpha(scene, bvh, &proj_ray, has_alpha_mask) {
            let ntri = &bvh.tris[nh.tri_idx as usize];
            let nmat = &scene.materials[ntri.mat_idx as usize];
            if (nmat.pbr.flags & LOBE_TRANSMISSION) != 0 || nmat.pbr.transmission_weight >= 0.25 {
                hit = nh;
                x1 = proj_ray.origin + proj_ray.dir * hit.t;
                (n1, _) = ntri.interp_normal_uv(scene, hit.u, hit.v);
                if n1.dot(-proj_dir) < 0.0 {
                    n1 = -n1;
                }
                beta = (beta * 1.25).min(1.0);
                continue;
            }
        }
        beta *= 0.5;
        if beta < 0.05 {
            break;
        }
    }

    if !converged {
        return Vec3::ZERO;
    }

    let wi = (x_light - x1).normalize();
    let d_x1_l = (x_light - x1).len();
    let vis_ray = Ray::new(x1 + wi * 1e-3, wi, 1e-4, (d_x1_l - 2e-3).max(1e-4));
    if intersect_closest_alpha(scene, bvh, &vis_ray, has_alpha_mask).is_some() {
        return Vec3::ZERO;
    }

    let wo = (x1 - x0).normalize();
    let cos_theta0 = wo.dot(sp.shading_n).max(0.0);
    if cos_theta0 <= 0.0 {
        return Vec3::ZERO;
    }
    let f = fresnel_dielectric((-wo).dot(n1).abs(), 1.0, eta);
    let trans = (1.0 - f) * mat0.pbr.transmission_weight.max(0.5);
    let atten = 1.0 / (d_x1_l * d_x1_l + 1.0);
    let brdf = sp.base_color / PI;
    let tint = Vec3::new(
        mat0.pbr.base_color[0],
        mat0.pbr.base_color[1],
        mat0.pbr.base_color[2],
    );
    brdf * tint * light_power * (trans * cos_theta0 * atten)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::bsdf::SurfacePoint;
    use crate::ir::{Light, Material, Mesh, OpenPbrParams, SceneObject, Vec2};

    #[test]
    fn ren01_mnee_converges_through_transmissive_slab_to_diffuse_receiver() {
        let mut scene = Scene::default();
        let mut glass_pbr = OpenPbrParams::default();
        glass_pbr.base_color = [0.95, 0.98, 1.0];
        glass_pbr.specular_roughness = 0.01;
        glass_pbr.specular_ior = 1.5;
        glass_pbr.transmission_weight = 1.0;
        glass_pbr.flags |= LOBE_TRANSMISSION;
        let glass_mat = scene.add_material(Material {
            name: "glass".into(),
            pbr: glass_pbr,
            ..Default::default()
        });
        let floor_mat = scene.add_material(Material {
            name: "floor".into(),
            pbr: OpenPbrParams {
                base_color: [0.8, 0.8, 0.8],
                ..Default::default()
            },
            ..Default::default()
        });
        let slab_mesh = Mesh {
            name: "slab".into(),
            positions: vec![
                Vec3::new(-1.0, 1.0, -1.0),
                Vec3::new(1.0, 1.0, -1.0),
                Vec3::new(1.0, 1.0, 1.0),
                Vec3::new(-1.0, 1.0, 1.0),
            ],
            normals: vec![Vec3::Y; 4],
            uvs: Vec::new(),
            tangents: Vec::new(),
            indices: vec![[0, 1, 2], [0, 2, 3]],
            tri_materials: vec![glass_mat, glass_mat],
            bounds: Default::default(),
        };
        let sm_idx = scene.add_mesh(slab_mesh);
        scene.add_object(SceneObject::new(1, "slab", sm_idx));
        scene.lights.push(Light {
            name: "pt".into(),
            mesh_emitter: false,
            angular_profile: None,
            visible_camera: false,
            pos: Vec3::new(0.0, 3.0, 0.0),
            dir: Vec3::new(0.0, -1.0, 0.0),
            up: Vec3::Z,
            color: Vec3::ONE,
            power: 50.0,
            falloff_smooth: 0.0,
            kind: LightKind::Point { radius: 0.05 },
        });
        let bvh = SceneBvh::build(&scene, false, 0);
        let sp = SurfacePoint::resolve(
            &scene.materials[floor_mat as usize],
            &scene.textures,
            Vec3::ZERO,
            Vec3::Y,
            Vec3::Y,
            [1.0, 0.0, 0.0, 1.0],
            Vec2::ZERO,
            true,
        );
        let contrib = evaluate_mnee_caustic(&scene, &bvh, &sp, 0, false);
        assert!(
            contrib.max_elem() > 0.0,
            "MNEE must return positive caustic contribution: {contrib:?}"
        );
    }
}
