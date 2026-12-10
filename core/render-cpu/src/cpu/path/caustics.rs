//! Specular-to-Diffuse Caustic Photon Tracing & Spatial Density Estimator
//! (`render-cpu`, roadmap M40 — refractive/reflective caustic light transport).
//!
//! Forward-traces targeted photon rays from scene lights into transmissive dielectric
//! and low-roughness mirror objects, stepping Snell refraction / mirror reflection
//! through the `SceneBvh` until landing on a diffuse receiver surface, then accumulates
//! focused caustic irradiance into a compact 3D spatial hash map queried in `O(1)` per
//! path-tracer diffuse hit.

use crate::bvh::SceneBvh;
use crate::cpu::bsdf::{fresnel_dielectric, intersect_closest_alpha, SurfacePoint};
use crate::cpu::sampler::concentric_disk;
use crate::ir::{
    LightKind, Onb, Ray, Scene, Vec2, Vec3, LOBE_METAL, LOBE_TRANSMISSION, PI, TAU,
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug)]
struct CausticPhoton {
    pos: Vec3,
    normal: Vec3,
    flux: Vec3,
}

/// Spatial-hash Caustic Photon Cache focused around refractive/mirror objects.
pub struct CausticMap {
    cell_size: f32,
    radius: f32,
    grid: HashMap<(i32, i32, i32), Vec<usize>>,
    photons: Vec<CausticPhoton>,
}

#[inline]
fn hash_u32(mut x: u32) -> f32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x as f32) * (1.0 / 4_294_967_296.0)
}

#[inline]
fn refract_dir(wi: Vec3, n: Vec3, eta: f32) -> Option<Vec3> {
    let cosi = (-wi).dot(n).clamp(0.0, 1.0);
    let sin2_t = eta * eta * (1.0 - cosi * cosi);
    if sin2_t > 1.0 {
        return None;
    }
    let cost = (1.0 - sin2_t).max(0.0).sqrt();
    Some((wi * eta + n * (eta * cosi - cost)).normalize())
}

impl CausticMap {
    /// Traces forward caustic photon paths from lights toward transmissive/mirror objects.
    /// Returns `None` when the scene has no lights or no specular caustic-casting surfaces.
    pub fn build(scene: &Scene, bvh: &SceneBvh, has_alpha_mask: bool, seed: u32) -> Option<Self> {
        if scene.lights.is_empty() {
            return None;
        }
        // Collect bounding spheres (center, radius) of refractive/mirror caustic casters
        let mut casters: Vec<(Vec3, f32)> = Vec::new();
        for obj in &scene.objects {
            if !obj.visible || obj.is_collision_hull {
                continue;
            }
            let Some(mesh) = scene.meshes.get(obj.mesh_idx) else {
                continue;
            };
            let mat = scene.materials.get(
                obj.material_override
                    .or_else(|| mesh.tri_materials.first().copied())
                    .unwrap_or(0) as usize,
            );
            let is_caster = mat.is_some_and(|m| {
                ((m.pbr.flags & LOBE_TRANSMISSION) != 0 && m.pbr.transmission_weight > 0.35)
                    || ((m.pbr.flags & LOBE_METAL) != 0
                        && m.pbr.base_metalness > 0.75
                        && m.pbr.specular_roughness < 0.12)
            });
            if is_caster && mesh.bounds.is_valid() {
                let wb = mesh.bounds.transform(obj.transform);
                let c = wb.center();
                let r = (wb.extent().len() * 0.5).max(0.02);
                casters.push((c, r));
            }
        }
        if casters.is_empty() {
            return None;
        }

        let avg_r = casters.iter().map(|(_, r)| *r).sum::<f32>() / casters.len() as f32;
        let radius = (avg_r * 0.22).clamp(0.04, 0.35);
        let cell_size = radius;
        let rays_per_pair: usize = 6144;
        let mut photons = Vec::with_capacity(rays_per_pair);

        for (li, light) in scene.lights.iter().enumerate() {
            for (ci, &(c_pos, c_rad)) in casters.iter().enumerate() {
                let base_idx = ((li as u32) * 131 + (ci as u32) * 17) ^ seed;
                for ri in 0..rays_per_pair {
                    let s_id = base_idx.wrapping_mul(747_796_405).wrapping_add(ri as u32 * 289_133);
                    let u1 = hash_u32(s_id ^ 0x1357_2468);
                    let u2 = hash_u32(s_id ^ 0x2468_1357);

                    let (mut ray, mut flux) = match light.kind {
                        LightKind::Point { .. } | LightKind::Spot { .. } => {
                            let to_c = c_pos - light.pos;
                            let dist = to_c.len().max(1e-3);
                            let dir_c = to_c * (1.0 / dist);
                            let sin_a = (c_rad / dist).clamp(0.01, 0.99);
                            let cos_a_max = (1.0 - sin_a * sin_a).sqrt();
                            let cos_t = 1.0 - u1 * (1.0 - cos_a_max);
                            let sin_t = (1.0 - cos_t * cos_t).max(0.0).sqrt();
                            let phi = TAU * u2;
                            let onb = Onb::from_normal(dir_c);
                            let wi = (onb.t * (phi.cos() * sin_t)
                                + onb.b * (phi.sin() * sin_t)
                                + onb.n * cos_t)
                                .normalize();
                            let omega = TAU * (1.0 - cos_a_max);
                            let mut rad = light.radiance();
                            if let LightKind::Spot { outer_angle_rad, blend, .. } = light.kind {
                                let cos_s = wi.dot(light.dir.normalize());
                                let cos_o = (outer_angle_rad * 0.5).cos();
                                let cos_i = (outer_angle_rad * 0.5 * (1.0 - blend.clamp(0.0, 0.99))).cos();
                                let falloff = ((cos_s - cos_o) / (cos_i - cos_o).max(1e-4)).clamp(0.0, 1.0);
                                rad *= falloff * falloff;
                            }
                            let p_flux = rad * (omega / rays_per_pair as f32);
                            (Ray::new(light.pos, wi, 1e-4, 1e6), p_flux)
                        }
                        LightKind::Sun { .. } => {
                            let d = light.dir.normalize();
                            let onb = Onb::from_normal(d);
                            let disk = concentric_disk(Vec2::new(u1, u2)) * c_rad;
                            let origin = c_pos - d * (c_rad * 8.0 + 4.0) + onb.t * disk.x + onb.b * disk.y;
                            let area = PI * c_rad * c_rad;
                            let p_flux = (light.color * light.power) * (area / rays_per_pair as f32);
                            (Ray::new(origin, d, 1e-4, 1e6), p_flux)
                        }
                        LightKind::AreaRect { size_x, size_y, .. } => {
                            let (lr, lu, _ln) = light.area_frame();
                            let lp = light.pos + lr * ((u1 - 0.5) * size_x) + lu * ((u2 - 0.5) * size_y);
                            let to_c = c_pos - lp;
                            let dist = to_c.len().max(1e-3);
                            let dir_c = to_c * (1.0 / dist);
                            let sin_a = (c_rad / dist).clamp(0.01, 0.99);
                            let cos_a_max = (1.0 - sin_a * sin_a).sqrt();
                            let u3 = hash_u32(s_id ^ 0x9e37_79b9);
                            let u4 = hash_u32(s_id ^ 0x517c_c1b7);
                            let cos_t = 1.0 - u3 * (1.0 - cos_a_max);
                            let sin_t = (1.0 - cos_t * cos_t).max(0.0).sqrt();
                            let phi = TAU * u4;
                            let onb = Onb::from_normal(dir_c);
                            let wi = (onb.t * (phi.cos() * sin_t)
                                + onb.b * (phi.sin() * sin_t)
                                + onb.n * cos_t)
                                .normalize();
                            let omega = TAU * (1.0 - cos_a_max);
                            let p_flux = light.radiance() * (omega / rays_per_pair as f32);
                            (Ray::new(lp, wi, 1e-4, 1e6), p_flux)
                        }
                        LightKind::AreaDisk { radius: lrad, .. } => {
                            let (lr, lu, _ln) = light.area_frame();
                            let d = concentric_disk(Vec2::new(u1, u2)) * lrad;
                            let lp = light.pos + lr * d.x + lu * d.y;
                            let to_c = c_pos - lp;
                            let dist = to_c.len().max(1e-3);
                            let dir_c = to_c * (1.0 / dist);
                            let sin_a = (c_rad / dist).clamp(0.01, 0.99);
                            let cos_a_max = (1.0 - sin_a * sin_a).sqrt();
                            let u3 = hash_u32(s_id ^ 0x9e37_79b9);
                            let u4 = hash_u32(s_id ^ 0x517c_c1b7);
                            let cos_t = 1.0 - u3 * (1.0 - cos_a_max);
                            let sin_t = (1.0 - cos_t * cos_t).max(0.0).sqrt();
                            let phi = TAU * u4;
                            let onb = Onb::from_normal(dir_c);
                            let wi = (onb.t * (phi.cos() * sin_t)
                                + onb.b * (phi.sin() * sin_t)
                                + onb.n * cos_t)
                                .normalize();
                            let omega = TAU * (1.0 - cos_a_max);
                            let p_flux = light.radiance() * (omega / rays_per_pair as f32);
                            (Ray::new(lp, wi, 1e-4, 1e6), p_flux)
                        }
                    };

                    if flux.max_elem() <= 1e-8 {
                        continue;
                    }

                    let mut saw_specular = false;
                    for depth in 0..5 {
                        let Some(hit) = intersect_closest_alpha(scene, bvh, &ray, has_alpha_mask) else {
                            break;
                        };
                        let tri = &bvh.tris[hit.tri_idx as usize];
                        let pos = ray.at(hit.t);
                        let (interp_n, uv, tan) = tri.interp_shading(scene, hit.u, hit.v);
                        let geom_n = tri.geom_normal();
                        let front = ray.dir.dot(geom_n) <= 0.0;
                        let mat = &scene.materials[tri.mat_idx as usize];
                        let sp = SurfacePoint::resolve(
                            mat, &scene.textures, pos, geom_n, interp_n, tan, uv, front,
                        );
                        let n = if front { sp.shading_n } else { -sp.shading_n };

                        if sp.transmission_weight > 0.35 {
                            saw_specular = true;
                            let (eta_i, eta_t) = if front { (1.0, sp.ior) } else { (sp.ior, 1.0) };
                            let f = fresnel_dielectric((-ray.dir).dot(n).max(0.0), eta_i, eta_t);
                            let u_f = hash_u32(s_id.wrapping_add(depth * 97 + 13));
                            if u_f < f {
                                let rdir = (ray.dir - n * (2.0 * ray.dir.dot(n))).normalize();
                                ray = Ray::new(pos + geom_n * if front { 2e-4 } else { -2e-4 }, rdir, 1e-4, 1e6);
                            } else if let Some(tdir) = refract_dir(ray.dir, n, eta_i / eta_t) {
                                flux *= sp.base_color.max(Vec3::splat(0.1)) * sp.transmission_weight;
                                ray = Ray::new(pos - geom_n * if front { 2e-4 } else { -2e-4 }, tdir, 1e-4, 1e6);
                            } else {
                                let rdir = (ray.dir - n * (2.0 * ray.dir.dot(n))).normalize();
                                ray = Ray::new(pos + geom_n * if front { 2e-4 } else { -2e-4 }, rdir, 1e-4, 1e6);
                            }
                            continue;
                        }

                        if sp.metalness > 0.75 && sp.roughness < 0.12 {
                            saw_specular = true;
                            let rdir = (ray.dir - n * (2.0 * ray.dir.dot(n))).normalize();
                            flux *= sp.base_color;
                            ray = Ray::new(pos + geom_n * 2e-4, rdir, 1e-4, 1e6);
                            continue;
                        }

                        // Diffuse receiver surface reached after >=1 specular caustic bounce!
                        if saw_specular {
                            photons.push(CausticPhoton {
                                pos,
                                normal: sp.shading_n,
                                flux,
                            });
                        }
                        break;
                    }
                }
            }
        }

        if photons.is_empty() {
            return None;
        }
        let mut grid: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::with_capacity(photons.len());
        let inv_cell = 1.0 / cell_size.max(1e-4);
        for (idx, p) in photons.iter().enumerate() {
            let key = (
                (p.pos.x * inv_cell).floor() as i32,
                (p.pos.y * inv_cell).floor() as i32,
                (p.pos.z * inv_cell).floor() as i32,
            );
            grid.entry(key).or_default().push(idx);
        }
        Some(Self {
            cell_size,
            radius,
            grid,
            photons,
        })
    }

    /// Evaluates Epanechnikov-filtered diffuse caustic irradiance * diffuse BRDF at `pos`.
    pub fn estimate_radiance(&self, pos: Vec3, normal: Vec3, sp: &SurfacePoint) -> Vec3 {
        if sp.transmission_weight > 0.5 || sp.metalness > 0.85 {
            return Vec3::ZERO;
        }
        let inv_cell = 1.0 / self.cell_size.max(1e-4);
        let cx = (pos.x * inv_cell).floor() as i32;
        let cy = (pos.y * inv_cell).floor() as i32;
        let cz = (pos.z * inv_cell).floor() as i32;
        let r2 = self.radius * self.radius;
        let mut accum_flux = Vec3::ZERO;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if let Some(bucket) = self.grid.get(&(cx + dx, cy + dy, cz + dz)) {
                        for &pi in bucket {
                            let ph = &self.photons[pi];
                            if ph.normal.dot(normal) < 0.35 {
                                continue;
                            }
                            let d2 = (ph.pos - pos).len_sq();
                            if d2 < r2 {
                                // Smooth 2D cone/Epanechnikov kernel: (1 - d2/r2), integral = pi*r^2/2
                                let w = 1.0 - d2 / r2;
                                accum_flux += ph.flux * w;
                            }
                        }
                    }
                }
            }
        }
        if accum_flux.max_elem() <= 0.0 {
            return Vec3::ZERO;
        }
        let norm_area = 0.5 * PI * r2;
        let diffuse_albedo = sp.base_color * (1.0 - sp.metalness) * (1.0 - sp.transmission_weight);
        (accum_flux / norm_area) * (diffuse_albedo * (1.0 / PI))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::render_scene;
    use crate::ir::{
        Camera, EnvConfig, EnvPreset, Light, Material, Mesh, OpenPbrParams, RenderConfig,
        RenderEngineKind, SceneObject,
    };

    fn build_uv_sphere(center: Vec3, rad: f32, stacks: usize, slices: usize, mat_idx: u32) -> Mesh {
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut indices = Vec::new();
        for i in 0..=stacks {
            let v = i as f32 / stacks as f32;
            let phi = v * PI;
            for j in 0..=slices {
                let u = j as f32 / slices as f32;
                let theta = u * TAU;
                let n = Vec3::new(
                    phi.sin() * theta.cos(),
                    phi.sin() * theta.sin(),
                    phi.cos(),
                );
                positions.push(center + n * rad);
                normals.push(n);
            }
        }
        let stride = slices + 1;
        for i in 0..stacks {
            for j in 0..slices {
                let a = (i * stride + j) as u32;
                let b = a + 1;
                let c = ((i + 1) * stride + j) as u32;
                let d = c + 1;
                indices.push([a, c, b]);
                indices.push([b, c, d]);
            }
        }
        let tri_materials = vec![mat_idx; indices.len()];
        let mut m = Mesh {
            name: "sphere".into(),
            positions,
            normals,
            uvs: Vec::new(),
            tangents: Vec::new(),
            indices,
            tri_materials,
            bounds: Default::default(),
        };
        m.recompute_bounds();
        m
    }

    #[test]
    fn glass_sphere_focuses_caustic_hotspot_onto_diffuse_floor() {
        let mut scene = Scene::default();
        scene.env = EnvConfig {
            preset: EnvPreset::Solid(Vec3::ZERO),
            ..Default::default()
        };
        let mut floor_pbr = OpenPbrParams::default();
        floor_pbr.base_color = [0.85, 0.85, 0.85];
        floor_pbr.specular_roughness = 0.95;
        let floor_mat = scene.add_material(Material {
            name: "floor".into(),
            pbr: floor_pbr,
            ..Default::default()
        });

        let mut glass_pbr = OpenPbrParams::default();
        glass_pbr.base_color = [0.98, 0.99, 1.0];
        glass_pbr.specular_roughness = 0.01;
        glass_pbr.specular_ior = 1.52;
        glass_pbr.transmission_weight = 0.98;
        glass_pbr.flags = LOBE_TRANSMISSION;
        let glass_mat = scene.add_material(Material {
            name: "glass".into(),
            pbr: glass_pbr,
            ..Default::default()
        });

        let floor_mesh = Mesh {
            name: "floor".into(),
            positions: vec![
                Vec3::new(-3.0, -3.0, 0.0),
                Vec3::new(3.0, -3.0, 0.0),
                Vec3::new(3.0, 3.0, 0.0),
                Vec3::new(-3.0, 3.0, 0.0),
            ],
            normals: vec![Vec3::Z; 4],
            uvs: Vec::new(),
            tangents: Vec::new(),
            indices: vec![[0, 1, 2], [0, 2, 3]],
            tri_materials: vec![floor_mat, floor_mat],
            bounds: Default::default(),
        };
        let fm_idx = scene.add_mesh(floor_mesh);
        scene.add_object(SceneObject::new(1, "floor", fm_idx));

        let glass_mesh = build_uv_sphere(Vec3::new(0.0, 0.0, 0.65), 0.55, 16, 24, glass_mat);
        let gm_idx = scene.add_mesh(glass_mesh);
        scene.add_object(SceneObject::new(2, "glass", gm_idx));

        scene.lights.push(Light {
            name: "caustic_pt".into(),
            mesh_emitter: false,
            angular_profile: None,
            visible_camera: false,
            pos: Vec3::new(0.0, 0.0, 4.0),
            dir: Vec3::new(0.0, 0.0, -1.0),
            up: Vec3::Y,
            color: Vec3::splat(1.0),
            power: 90.0,
            falloff_smooth: 0.0,
            kind: LightKind::Point { radius: 0.0 },
        });
        scene.camera = Camera {
            pos: Vec3::new(0.0, -3.5, 2.2),
            target: Vec3::new(0.0, 0.0, 0.1),
            up: Vec3::Z,
            fov_y_deg: 38.0,
            ..Default::default()
        };

        let bvh = SceneBvh::build(&scene, false, 0);
        let cmap = CausticMap::build(&scene, &bvh, false, 42).expect("caustic map built");
        assert!(
            cmap.photons.len() > 20,
            "glass sphere must deposit focused caustic photons onto floor"
        );

        let cfg = RenderConfig {
            width: 48,
            height: 48,
            engine: RenderEngineKind::Path,
            spp: 4,
            max_bounces: 4,
            caustics_enabled: true,
            ..Default::default()
        };
        let with_caustics = render_scene(&scene, &cfg);
        let mut cfg_no = cfg;
        cfg_no.caustics_enabled = false;
        let without_caustics = render_scene(&scene, &cfg_no);

        let sum_with: u64 = with_caustics.rgba8.iter().map(|&v| v as u64).sum();
        let sum_without: u64 = without_caustics.rgba8.iter().map(|&v| v as u64).sum();
        assert!(
            sum_with > sum_without,
            "caustics must brighten focused shadow under glass sphere: with={sum_with} without={sum_without}"
        );
    }
}
