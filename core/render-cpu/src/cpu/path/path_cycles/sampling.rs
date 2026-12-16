//! Path-tracer sampling state (pixel samples, MIS, light table, shadow transmittance).
use crate::bvh::SceneBvh;
use crate::cpu::bsdf::passes_alpha_mask;
use crate::cpu::sampler::concentric_disk;
use crate::ir::{
    ray_visibility, Light, LightKind, Ray, Scene, Vec2, Vec3, LOBE_EMISSION, LOBE_TRANSMISSION, PI,
};

pub(crate) const PT_TILE: usize = 16;

/// Online moments of the camera samples for one pixel. The RGB moment also
/// catches chromatic variation between samples with the same luminance.
#[derive(Default)]
pub(crate) struct PixelSamples {
    pub(crate) count: u32,
    pub(crate) mean: Vec3,
    pub(crate) even_sum: Vec3,
    pub(crate) rgb_m2: f32,
    pub(crate) luminance_m2: f32,
    pub(crate) saw_surface: bool,
}

impl PixelSamples {
    pub(crate) fn add(&mut self, radiance: Vec3, hit_surface: bool) {
        self.saw_surface |= hit_surface;
        if self.count & 1 == 0 {
            self.even_sum += radiance;
        }
        self.count += 1;
        let delta = radiance - self.mean;
        self.mean += delta / self.count as f32;
        let residual = radiance - self.mean;
        self.rgb_m2 += delta.dot(residual);
        self.luminance_m2 += delta.luminance() * residual.luminance();
    }

    pub(crate) fn variance_of_mean(&self, m2: f32) -> f32 {
        if self.count < 2 {
            return 0.0;
        }
        let n = self.count as f32;
        m2.max(0.0) / (n * (n - 1.0))
    }

    pub(crate) fn relative_error(&self) -> Option<f32> {
        // A black surface history can mean every path missed the light.
        // Background misses and constant illuminated surfaces can converge.
        if self.count < 2 || (self.saw_surface && self.mean.max_elem() == 0.0) {
            return None;
        }
        let even_mean = self.even_sum / self.count.div_ceil(2) as f32;
        let diff = (self.mean - even_mean).abs();
        // The two interleaved means can agree by chance on a noisy pixel.
        // Bound the sum of channel standard errors by sqrt(3 * sum(variance)).
        let sampling_error = (3.0 * self.variance_of_mean(self.rgb_m2)).sqrt();
        // An absolute offset here can make a shadow pass while its error is
        // still large relative to its signal.
        let signal = (self.mean.x + self.mean.y + self.mean.z).max(f32::MIN_POSITIVE);
        Some(sampling_error.max(diff.x + diff.y + diff.z) / signal)
    }

    pub(crate) fn can_stop(&self, threshold: f32, first_checkpoint: u32) -> bool {
        if threshold <= 0.0 || self.count < first_checkpoint || self.count & 7 != 0 {
            return false;
        }
        // A flat surface history can hide an unsampled light. On the first
        // batch require observed variation and a tighter error bound.
        let limit = if self.count == 8 && self.saw_surface {
            if self.rgb_m2 <= 0.0 {
                return false;
            }
            threshold * 0.25
        } else {
            threshold
        };
        self.relative_error().is_some_and(|error| error < limit)
    }
}

/// Direct-lighting sampling strategy selector (FullMis in production; NeeOnly/BsdfOnly for Veach MIS verification).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MisMode {
    FullMis,
    NeeOnly,
    BsdfOnly,
}

#[inline(always)]
pub(crate) fn power_heuristic(pdf_a: f32, pdf_b: f32) -> f32 {
    let a2 = pdf_a * pdf_a;
    let b2 = pdf_b * pdf_b;
    a2 / (a2 + b2).max(1e-12)
}

/// Indexed emissive triangle entry for mesh-light NEE sampling (`REN-03`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct EmissiveTriEntry {
    pub(crate) tri_idx: u32,
    pub(crate) area: f32,
    pub(crate) geom_n: Vec3,
}

/// Light table for fast direct light sampling (analytic lights via `LightTree` + emissive mesh triangles, `REN-03`).
pub(crate) struct LightSampler {
    pub(crate) cdf: Vec<f32>,
    pub(crate) light_tree: Option<crate::cpu::path::light_tree::LightTree>,
    pub(crate) total_power: f32,
    pub(crate) emissive_tris: Vec<EmissiveTriEntry>,
    pub(crate) emissive_cdf: Vec<f32>,
    pub(crate) total_emissive_power: f32,
    tri_prob_by_idx: Vec<(u32, f32, Vec3)>, // (entry_idx+1, area, geom_n)
}

impl LightSampler {
    pub(crate) fn build(lights: &[Light]) -> Self {
        let mut cdf = Vec::with_capacity(lights.len());
        let mut energies = Vec::with_capacity(lights.len());
        let mut acc = 0.0f32;
        for l in lights {
            let p = match l.kind {
                LightKind::Sun { .. } => l.color.luminance() * l.power * 20.0,
                _ => l.color.luminance() * l.power,
            }
            .max(1e-4);
            acc += p;
            cdf.push(acc);
            let (position, radius) = match l.kind {
                LightKind::Point { radius } | LightKind::Spot { radius, .. } | LightKind::AreaDisk { radius, .. } => {
                    (l.pos, radius.max(0.0))
                }
                LightKind::AreaRect { size_x, size_y, .. } => (l.pos, size_x.max(size_y).max(0.0) * 0.5),
                LightKind::Sun { .. } => (l.dir * -1000.0, 1.0),
            };
            energies.push(crate::cpu::path::light_tree::LightEnergy {
                position,
                energy: p as f64,
                radius: radius as f64,
            });
        }
        if acc > 0.0 {
            let inv = 1.0 / acc;
            for v in &mut cdf {
                *v *= inv;
            }
            if let Some(last) = cdf.last_mut() {
                *last = 1.0;
            }
        }
        let light_tree = crate::cpu::path::light_tree::LightTree::build(&energies).ok();
        Self {
            cdf,
            light_tree,
            total_power: acc,
            emissive_tris: Vec::new(),
            emissive_cdf: Vec::new(),
            total_emissive_power: 0.0,
            tri_prob_by_idx: Vec::new(),
        }
    }

    /// Builds analytic + emissive-triangle CDFs for `scene` / `bvh` (`REN-03`).
    pub(crate) fn build_for_scene(scene: &Scene, bvh: &SceneBvh) -> Self {
        let mut out = Self::build(&scene.lights);
        let mut emissive_tris = Vec::new();
        let mut emissive_cdf = Vec::new();
        let mut e_acc = 0.0f32;
        let mut map = vec![(0u32, 0.0f32, Vec3::ZERO); bvh.tris.len()];

        for (ti, tri) in bvh.tris.iter().enumerate() {
            let obj = &scene.objects[tri.obj_idx as usize];
            if !obj.visible || (obj.ray_visibility & ray_visibility::DIFFUSE) == 0 {
                continue;
            }
            let mat = &scene.materials[tri.mat_idx as usize];
            let base_em = Vec3::from_array(mat.pbr.emission_color) * mat.pbr.emission_luminance;
            if (mat.pbr.flags & LOBE_EMISSION) == 0 && base_em.max_elem() <= 1e-6 {
                continue;
            }
            let (p0, p1, p2) = tri.positions(scene);
            let cr = (p1 - p0).cross(p2 - p0);
            let len2 = cr.len_sq();
            if len2 <= 1e-16 {
                continue;
            }
            let area = 0.5 * len2.sqrt();
            let gn = tri.geom_normal();
            let lum = base_em.luminance().max(mat.pbr.emission_luminance * 0.25).max(1e-4);
            e_acc += lum * area;
            let entry_idx = emissive_tris.len() as u32;
            emissive_tris.push(EmissiveTriEntry {
                tri_idx: ti as u32,
                area,
                geom_n: gn,
            });
            emissive_cdf.push(e_acc);
            map[ti] = (entry_idx + 1, area, gn);
        }
        if e_acc > 0.0 {
            let inv = 1.0 / e_acc;
            for v in &mut emissive_cdf {
                *v *= inv;
            }
            if let Some(last) = emissive_cdf.last_mut() {
                *last = 1.0;
            }
            out.emissive_tris = emissive_tris;
            out.emissive_cdf = emissive_cdf;
            out.total_emissive_power = e_acc;
            out.tri_prob_by_idx = map;
        }
        out
    }

    pub(crate) fn pick(&self, u: f32) -> (usize, f32) {
        if let Some(tree) = &self.light_tree {
            if let Some((idx, pdf)) = tree.pick(u as f64) {
                return (idx, (pdf as f32).max(1e-6));
            }
        }
        if self.cdf.is_empty() {
            return (0, 0.0);
        }
        let idx = self.cdf.partition_point(|&v| v < u).min(self.cdf.len() - 1);
        (idx, self.prob(idx))
    }

    #[inline(always)]
    pub(crate) fn prob(&self, idx: usize) -> f32 {
        if let Some(tree) = &self.light_tree {
            if idx < self.cdf.len() {
                return (tree.pdf_of(idx) as f32).max(1e-6);
            }
        }
        if idx >= self.cdf.len() {
            return 0.0;
        }
        let prev = if idx == 0 { 0.0 } else { self.cdf[idx - 1] };
        (self.cdf[idx] - prev).max(1e-6)
    }

    #[inline(always)]
    pub(crate) fn emissive_prob(&self, entry_idx: usize) -> f32 {
        if entry_idx >= self.emissive_cdf.len() {
            return 0.0;
        }
        let prev = if entry_idx == 0 {
            0.0
        } else {
            self.emissive_cdf[entry_idx - 1]
        };
        (self.emissive_cdf[entry_idx] - prev).max(1e-8)
    }

    /// Returns `(selection_prob, area, geom_normal)` if `tri_idx` is in the emissive table.
    #[inline(always)]
    pub(crate) fn emissive_tri_info(&self, tri_idx: usize) -> Option<(f32, f32, Vec3)> {
        let &(tag, area, gn) = self.tri_prob_by_idx.get(tri_idx)?;
        if tag == 0 {
            return None;
        }
        Some((self.emissive_prob((tag - 1) as usize), area, gn))
    }

    /// Importance-samples a uniform point on an emissive mesh triangle (`REN-03`).
    pub(crate) fn sample_emissive_tri(
        &self,
        scene: &Scene,
        bvh: &SceneBvh,
        shadow_origin: Vec3,
        u_pick: f32,
        u_tri: Vec2,
    ) -> Option<(LightSample, f32)> {
        if self.emissive_cdf.is_empty() {
            return None;
        }
        let ei = self
            .emissive_cdf
            .partition_point(|&v| v < u_pick)
            .min(self.emissive_cdf.len() - 1);
        let sel_prob = self.emissive_prob(ei);
        let entry = self.emissive_tris[ei];
        let tri = &bvh.tris[entry.tri_idx as usize];
        let (p0, p1, p2) = tri.positions(scene);
        let su = u_tri.x.clamp(0.0, 1.0).sqrt();
        let b0 = 1.0 - su;
        let b1 = u_tri.y.clamp(0.0, 1.0) * su;
        let b2 = (1.0 - b0 - b1).max(0.0);
        let lp = p0 * b0 + p1 * b1 + p2 * b2;
        let to_l = lp - shadow_origin;
        let dist2 = to_l.len_sq();
        if dist2 <= 1e-10 {
            return None;
        }
        let dist = dist2.sqrt();
        let wi = to_l * (1.0 / dist);
        let cos_l = (-wi).dot(entry.geom_n);
        if cos_l <= 1e-5 {
            return None;
        }
        let mat = &scene.materials[tri.mat_idx as usize];
        let mut emission = Vec3::from_array(mat.pbr.emission_color) * mat.pbr.emission_luminance;
        if let Some(ti) = mat.textures.emissive {
            if let Some(tex) = scene.textures.get(ti as usize) {
                let uv = tri.interp_uv(scene, b1, b2);
                let s4 = tex.sample_bilinear(uv.x, uv.y);
                let s = Vec3::new(s4.x, s4.y, s4.z);
                emission = if emission.max_elem() > 0.0 {
                    emission * s
                } else {
                    s
                };
            }
        }
        if emission.max_elem() <= 1e-6 {
            return None;
        }
        let pdf_sa = dist2 / (entry.area * cos_l);
        Some((
            LightSample {
                wi,
                dist: (dist - 1e-3).max(1e-5),
                radiance: emission,
                pdf: pdf_sa.max(1e-6),
                is_delta: false,
            },
            sel_prob,
        ))
    }
}

/// Exact analytical ray intersection against AreaRect and AreaDisk lights (front-emitting side only).
/// Returns `(light_idx, t, radiance, solid_angle_pdf)` for the closest hit strictly before `max_t`.
pub(crate) fn intersect_area_lights(
    scene: &Scene,
    ray: &Ray,
    max_t: f32,
    primary: bool,
) -> Option<(usize, f32, Vec3, f32)> {
    let mut best: Option<(usize, f32, Vec3, f32)> = None;
    let mut best_t = max_t;
    for (li, light) in scene.lights.iter().enumerate() {
        if primary && !light.visible_camera {
            continue;
        }
        match light.kind {
            LightKind::AreaRect { size_x, size_y, .. } => {
                let (lr, lu, ln) = light.area_frame();
                let denom = ray.dir.dot(ln);
                // Emitting side faces +ln, so an incoming ray hits the front when ray.dir . ln < 0
                let cos_l = -denom;
                if cos_l <= 1e-5 {
                    continue;
                }
                let t = (light.pos - ray.origin).dot(ln) / denom;
                if t <= ray.t_min
                    || t >= best_t
                        + (if light.mesh_emitter {
                            1e-5 * best_t.min(100.0)
                        } else {
                            0.0
                        })
                {
                    continue;
                }
                let p = ray.at(t) - light.pos;
                let u = p.dot(lr);
                let v = p.dot(lu);
                if u.abs() <= 0.5 * size_x && v.abs() <= 0.5 * size_y {
                    let area = (size_x * size_y).max(1e-6);
                    let pdf_sa = (t * t) / (area * cos_l);
                    best_t = t;
                    best = Some((
                        li,
                        t,
                        light.emitted_radiance(-ray.dir, &scene.textures),
                        pdf_sa.max(1e-6),
                    ));
                }
            }
            LightKind::AreaDisk { radius, .. } => {
                let (lr, lu, ln) = light.area_frame();
                let denom = ray.dir.dot(ln);
                let cos_l = -denom;
                if cos_l <= 1e-5 {
                    continue;
                }
                let t = (light.pos - ray.origin).dot(ln) / denom;
                if t <= ray.t_min || t >= best_t {
                    continue;
                }
                let p = ray.at(t) - light.pos;
                let u = p.dot(lr);
                let v = p.dot(lu);
                if u * u + v * v <= radius * radius {
                    let area = (PI * radius * radius).max(1e-6);
                    let pdf_sa = (t * t) / (area * cos_l);
                    best_t = t;
                    best = Some((li, t, light.radiance(), pdf_sa.max(1e-6)));
                }
            }
            _ => {}
        }
    }
    best
}

pub(crate) struct LightSample {
    pub(crate) wi: Vec3,
    pub(crate) dist: f32,
    pub(crate) radiance: Vec3,
    pub(crate) pdf: f32,
    pub(crate) is_delta: bool,
}

pub(crate) fn sample_single_light(
    light: &Light,
    textures: &[crate::ir::Texture2D],
    pos: Vec3,
    u: Vec2,
) -> Option<LightSample> {
    match light.kind {
        LightKind::Sun {
            angular_diameter_rad,
        } => {
            let dir = (-light.dir).normalize();
            let r_cone = (angular_diameter_rad * 0.5).sin().max(1e-4);
            let d_disk = concentric_disk(u) * r_cone;
            let onb = crate::ir::Onb::from_normal(dir);
            let wi = (dir + onb.t * d_disk.x + onb.b * d_disk.y).normalize();
            Some(LightSample {
                wi,
                dist: 1e6,
                radiance: light.color * light.power,
                pdf: 1.0,
                is_delta: true,
            })
        }
        LightKind::Point { radius } => {
            let mut lp = light.pos;
            if radius > 1e-4 {
                lp += crate::cpu::sampler::sample_uniform_sphere(u) * radius;
            }
            let to_l = lp - pos;
            let dist2 = to_l.len_sq().max(1e-6);
            let dist = dist2.sqrt();
            Some(LightSample {
                wi: to_l * (1.0 / dist),
                dist,
                radiance: light.radiance() / (dist2 + light.falloff_smooth),
                pdf: 1.0,
                is_delta: true,
            })
        }
        LightKind::Spot {
            radius,
            outer_angle_rad,
            blend,
        } => {
            let mut lp = light.pos;
            if radius > 1e-4 {
                lp += crate::cpu::sampler::sample_uniform_sphere(u) * radius;
            }
            let to_l = lp - pos;
            let dist2 = to_l.len_sq().max(1e-6);
            let dist = dist2.sqrt();
            let wi = to_l * (1.0 / dist);
            let cos_s = (-wi).dot(light.dir.normalize());
            let cos_o = (outer_angle_rad * 0.5).cos();
            let cos_i = (outer_angle_rad * 0.5 * (1.0 - blend.clamp(0.0, 0.99))).cos();
            let falloff = ((cos_s - cos_o) / (cos_i - cos_o).max(1e-4)).clamp(0.0, 1.0);
            if falloff <= 0.0 {
                return None;
            }
            Some(LightSample {
                wi,
                dist,
                radiance: (light.radiance() / (dist2 + light.falloff_smooth)) * (falloff * falloff),
                pdf: 1.0,
                is_delta: true,
            })
        }
        LightKind::AreaRect { size_x, size_y, .. } => {
            let (lr, lu, ln) = light.area_frame();
            let lp = light.pos + lr * ((u.x - 0.5) * size_x) + lu * ((u.y - 0.5) * size_y);
            let to_l = lp - pos;
            let dist2 = to_l.len_sq().max(1e-6);
            let dist = dist2.sqrt();
            let wi = to_l * (1.0 / dist);
            let cos_l = (-wi).dot(ln);
            if cos_l <= 1e-5 {
                return None;
            }
            let area = (size_x * size_y).max(1e-6);
            let pdf = dist2 / (area * cos_l);
            Some(LightSample {
                wi,
                dist,
                radiance: light.emitted_radiance(-wi, textures)
                    * (dist2 / (dist2 + light.falloff_smooth)),
                pdf: pdf.max(1e-6),
                is_delta: false,
            })
        }
        LightKind::AreaDisk { radius, .. } => {
            let (lr, lu, ln) = light.area_frame();
            let d = concentric_disk(u) * radius;
            let lp = light.pos + lr * d.x + lu * d.y;
            let to_l = lp - pos;
            let dist2 = to_l.len_sq().max(1e-6);
            let dist = dist2.sqrt();
            let wi = to_l * (1.0 / dist);
            let cos_l = (-wi).dot(ln);
            if cos_l <= 1e-5 {
                return None;
            }
            let area = (PI * radius * radius).max(1e-6);
            let pdf = dist2 / (area * cos_l);
            Some(LightSample {
                wi,
                dist,
                radiance: light.radiance() * (dist2 / (dist2 + light.falloff_smooth)),
                pdf: pdf.max(1e-6),
                is_delta: false,
            })
        }
    }
}

/// Fast shadow transmittance: uses instant early-exit `intersect_occluded` when scene has no glass/alpha-mask;
/// steps cleanly through `LOBE_ALPHA_MASK` cutouts (100% transmittance) and transmissive glass attenuation.
#[inline]
pub(crate) fn trace_shadow_transmittance(
    scene: &Scene,
    bvh: &SceneBvh,
    has_transmissive: bool,
    has_alpha_mask: bool,
    origin: Vec3,
    dir: Vec3,
    max_t: f32,
) -> Vec3 {
    if !has_transmissive && !has_alpha_mask {
        let ray = Ray::new(origin, dir, 1e-4, max_t - 1e-4);
        if bvh.intersect_occluded(&ray) {
            return Vec3::ZERO;
        }
        return if scene.volume_grids.is_empty() {
            Vec3::ONE
        } else {
            Vec3::splat(crate::cpu::volume::shadow_transmittance_volume_grids(
                &scene.volume_grids,
                origin,
                dir,
                max_t,
            ))
        };
    }
    let mut o = origin;
    let mut rem = max_t;
    let mut trans = Vec3::ONE;
    for _ in 0..8 {
        let ray = Ray::new(o, dir, 1e-4, rem - 1e-4);
        let Some(hit) = bvh.intersect_closest(&ray) else {
            return trans;
        };
        let tri = &bvh.tris[hit.tri_idx as usize];
        if !scene.objects[tri.obj_idx as usize].casts_shadow
            || (has_alpha_mask && !passes_alpha_mask(scene, tri, hit.u, hit.v))
        {
            o = ray.at(hit.t) + dir * 2e-4;
            rem -= hit.t + 2e-4;
            if rem <= 1e-4 {
                return trans;
            }
            continue;
        }
        let mat = &scene.materials[tri.mat_idx as usize];
        if has_transmissive
            && (mat.pbr.flags & LOBE_TRANSMISSION) != 0
            && mat.pbr.transmission_weight > 0.3
        {
            let atten =
                Vec3::from_array(mat.pbr.transmission_color) * (0.88 * mat.pbr.transmission_weight);
            trans *= atten;
            if trans.max_elem() < 0.02 {
                return Vec3::ZERO;
            }
            o = ray.at(hit.t) + dir * 2e-4;
            rem -= hit.t + 2e-4;
            if rem <= 1e-4 {
                return trans;
            }
        } else {
            return Vec3::ZERO;
        }
    }
    Vec3::ZERO
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::env::BakedEnv;
    use super::super::render::render_path_cycles_with_mode;
    use crate::ir::{
        Camera, EnvConfig, EnvPreset, Material, Mesh, OpenPbrParams, RenderConfig, SceneObject,
    };
    use std::sync::Arc;

    #[test]
    fn ren03_emissive_triangle_nee_illuminates_floor_without_analytic_lights() {
        let mut scene = Scene::default();
        // 0: diffuse white floor at y=0, facing +Y
        let mut floor_pbr = OpenPbrParams::default();
        floor_pbr.base_color = [0.8, 0.8, 0.8];
        floor_pbr.specular_weight = 0.0;
        floor_pbr.recompute_flags();
        // 1: bright warm emissive quad ceiling at y=2, facing -Y
        let mut em_pbr = OpenPbrParams::default();
        em_pbr.base_color = [0.0, 0.0, 0.0];
        em_pbr.emission_color = [1.0, 0.9, 0.7];
        em_pbr.emission_luminance = 20.0;
        em_pbr.recompute_flags();
        scene.materials = vec![
            Material::from_pbr("floor", floor_pbr),
            Material::from_pbr("em_tri", em_pbr),
        ];

        let mut floor_mesh = Mesh::default();
        floor_mesh.positions = vec![
            Vec3::new(-2.0, 0.0, -2.0),
            Vec3::new(2.0, 0.0, -2.0),
            Vec3::new(2.0, 0.0, 2.0),
            Vec3::new(-2.0, 0.0, 2.0),
        ];
        floor_mesh.indices = vec![[0, 2, 1], [0, 3, 2]];
        floor_mesh.tri_materials = vec![0, 0];
        floor_mesh.ensure_normals();
        floor_mesh.ensure_uvs();
        floor_mesh.recompute_bounds();
        scene.meshes.push(Arc::new(floor_mesh));
        scene.objects.push(SceneObject::new(1, "floor", 0));

        let mut light_mesh = Mesh::default();
        light_mesh.positions = vec![
            Vec3::new(-0.8, 2.0, -0.8),
            Vec3::new(-0.8, 2.0, 0.8),
            Vec3::new(0.8, 2.0, 0.8),
            Vec3::new(0.8, 2.0, -0.8),
        ];
        // Normal = (p2 - p0) x (p1 - p0) points -Y toward the floor.
        light_mesh.indices = vec![[0, 2, 1], [0, 3, 2]];
        light_mesh.tri_materials = vec![1, 1];
        light_mesh.ensure_normals();
        light_mesh.ensure_uvs();
        light_mesh.recompute_bounds();
        scene.meshes.push(Arc::new(light_mesh));
        scene.objects.push(SceneObject::new(2, "em_ceiling", 1));

        scene.camera = Camera {
            pos: Vec3::new(0.0, 1.2, 3.0),
            target: Vec3::new(0.0, 0.0, 0.0),
            up: Vec3::Y,
            fov_y_deg: 45.0,
            ..Camera::default()
        };
        let bvh = SceneBvh::build(&scene, false, 0);
        let sampler = LightSampler::build_for_scene(&scene, &bvh);
        assert_eq!(sampler.emissive_tris.len(), 2, "two emissive triangles indexed");
        assert!(sampler.total_emissive_power > 0.0);

        let env = BakedEnv::build(&EnvConfig {
            preset: EnvPreset::Solid(Vec3::ZERO),
            ..EnvConfig::default()
        });
        let cfg = RenderConfig {
            width: 8,
            height: 8,
            spp: 4,
            max_bounces: 2,
            seed: 7,
            ..RenderConfig::default()
        };
        // NeeOnly disables BSDF emission on bounces > 0 -> floor receives energy purely via triangle NEE!
        let nee_buf = render_path_cycles_with_mode(&scene, &bvh, &env, &cfg, MisMode::NeeOnly);
        let nee_mean = nee_buf.beauty.iter().map(|c| c.luminance()).sum::<f32>()
            / nee_buf.beauty.len() as f32;
        assert!(
            nee_mean > 0.1,
            "Floor lit solely by emissive triangles via NEE must be non-black: mean={nee_mean}"
        );
    }
}
