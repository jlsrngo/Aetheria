//! Path-tracer sampling state (pixel samples, MIS, light table, shadow transmittance).
use crate::bvh::SceneBvh;
use crate::cpu::bsdf::passes_alpha_mask;
use crate::cpu::sampler::concentric_disk;
use crate::ir::{Light, LightKind, Ray, Scene, Vec2, Vec3, LOBE_TRANSMISSION, PI};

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

/// Light table for fast direct light sampling (CDF + Local RIS M=4 for many lights).
pub(crate) struct LightSampler {
    pub(crate) cdf: Vec<f32>,
    pub(crate) total_power: f32,
}

impl LightSampler {
    pub(crate) fn build(lights: &[Light]) -> Self {
        let mut cdf = Vec::with_capacity(lights.len());
        let mut acc = 0.0f32;
        for l in lights {
            let p = match l.kind {
                LightKind::Sun { .. } => l.color.luminance() * l.power * 20.0,
                _ => l.color.luminance() * l.power,
            }
            .max(1e-4);
            acc += p;
            cdf.push(acc);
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
        Self {
            cdf,
            total_power: acc,
        }
    }

    pub(crate) fn pick(&self, u: f32) -> (usize, f32) {
        if self.cdf.is_empty() {
            return (0, 0.0);
        }
        let idx = self.cdf.partition_point(|&v| v < u).min(self.cdf.len() - 1);
        (idx, self.prob(idx))
    }

    #[inline(always)]
    pub(crate) fn prob(&self, idx: usize) -> f32 {
        if idx >= self.cdf.len() {
            return 0.0;
        }
        let prev = if idx == 0 { 0.0 } else { self.cdf[idx - 1] };
        (self.cdf[idx] - prev).max(1e-6)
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
