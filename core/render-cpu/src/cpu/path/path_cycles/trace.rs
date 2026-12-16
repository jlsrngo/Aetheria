//! Path tracing kernels (camera rays, integrator bands, SSS random walk).
use crate::bvh::SceneBvh;
use crate::cpu::bsdf::{
    eval_bsdf, eval_bsdf_pdf, fresnel_dielectric, intersect_closest_alpha, sample_bsdf,
    SurfacePoint,
};
use crate::cpu::env::BakedEnv;
use crate::cpu::path::caustics::CausticMap;
use crate::cpu::path::guiding::GuidingField;
use crate::cpu::sampler::{concentric_disk, sample_cosine_hemisphere, ZSobolSampler};
use crate::ir::{
    Camera, CameraProjection, Onb, Ray, RenderConfig, Scene, Vec2, Vec3, WorldVolume, INV_PI,
    LOBE_EMISSION, LOBE_HAIR, LOBE_SSS, TAU,
};

use super::sampling::{
    intersect_area_lights, power_heuristic, sample_single_light, trace_shadow_transmittance,
    LightSample, LightSampler, MisMode,
};

/// Generate camera ray with sub-pixel jitter and optional Shirley-Chiu thin-lens DoF.
pub(crate) fn generate_camera_ray(
    cam: &Camera,
    px: u32,
    py: u32,
    w: u32,
    h: u32,
    u_pix: Vec2,
    u_lens: Vec2,
    r: Vec3,
    u: Vec3,
    f: Vec3,
    half_w: f32,
    half_h: f32,
) -> Ray {
    let aspect = w as f32 / h.max(1) as f32;
    let sx = (px as f32 + u_pix.x) / w as f32;
    let sy = (py as f32 + u_pix.y) / h as f32;
    let ndc_x = 2.0 * sx - 1.0 + 2.0 * cam.shift_x;
    let ndc_y = 1.0 - 2.0 * sy + 2.0 * cam.shift_y;

    match cam.projection {
        CameraProjection::Panoramic(_) => {
            // K-REN8: spherical/fisheye directions are central (no thin-lens DoF).
            let dir = cam
                .panorama_direction(Vec2::new(ndc_x, ndc_y))
                .unwrap_or(f);
            Ray::new(cam.pos, dir, cam.z_near, cam.z_far)
        }
        CameraProjection::Orthographic { ortho_scale } => {
            let hw = ortho_scale * 0.5;
            let hh = hw / aspect.max(0.01);
            let origin = cam.pos + r * (ndc_x * hw) + u * (ndc_y * hh);
            Ray::new(origin, f, cam.z_near, cam.z_far)
        }
        CameraProjection::Perspective => {
            let mut dir = (f + r * (ndc_x * half_w) + u * (ndc_y * half_h)).normalize();
            let mut origin = cam.pos;
            let aperture_r = cam.aperture_radius();
            if aperture_r > 0.0 {
                let mut disk = if cam.aperture_blades >= 3 {
                    // Choose an equal-area triangle, then sample its interior uniformly.
                    let blades = cam.aperture_blades as f32;
                    let sector = u_lens.x * blades;
                    let step = std::f32::consts::TAU / blades;
                    let angle = cam.aperture_rotation + (sector.floor() - 0.5) * step;
                    let vertex = |a: f32| Vec2::new(a.cos(), a.sin());
                    (vertex(angle) * (1.0 - u_lens.y) + vertex(angle + step) * u_lens.y)
                        * sector.fract().sqrt()
                } else {
                    concentric_disk(u_lens)
                } * aperture_r;
                disk.x /= cam.aperture_ratio.max(0.01);
                let focus_t = cam.focus_distance / dir.dot(f).max(0.05);
                let focus_pt = origin + dir * focus_t;
                origin += r * disk.x + u * disk.y;
                dir = (focus_pt - origin).normalize();
            }
            Ray::new(origin, dir, cam.z_near, cam.z_far)
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn trace_path(
    scene: &Scene,
    bvh: &SceneBvh,
    env: &BakedEnv,
    light_sampler: &LightSampler,
    caustic_map: Option<&CausticMap>,
    guiding: Option<&GuidingField>,
    has_transmissive: bool,
    has_alpha_mask: bool,
    ray: Ray,
    sampler: &mut ZSobolSampler,
    cfg: &RenderConfig,
    mis_mode: MisMode,
    l_energy: &mut [f64],
    e_energy: &mut f64,
    sh_hits: &mut u64,
    sh_tests: &mut u64,
) -> (Vec3, f32, Option<(Vec3, Vec3, f32, u32, f32, bool, Vec3, Vec2, u32, Vec3)>) {
    trace_path_with_guide_record(
        scene,
        bvh,
        env,
        light_sampler,
        caustic_map,
        guiding,
        None,
        has_transmissive,
        has_alpha_mask,
        ray,
        sampler,
        cfg,
        mis_mode,
        l_energy,
        e_energy,
        sh_hits,
        sh_tests,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn trace_path_with_guide_record(
    scene: &Scene,
    bvh: &SceneBvh,
    env: &BakedEnv,
    light_sampler: &LightSampler,
    caustic_map: Option<&CausticMap>,
    guiding: Option<&GuidingField>,
    mut guide_samples: Option<&mut Vec<(Vec3, Vec3, f64, Vec3)>>,
    has_transmissive: bool,
    has_alpha_mask: bool,
    ray: Ray,
    sampler: &mut ZSobolSampler,
    cfg: &RenderConfig,
    mis_mode: MisMode,
    l_energy: &mut [f64],
    e_energy: &mut f64,
    sh_hits: &mut u64,
    sh_tests: &mut u64,
) -> (Vec3, f32, Option<(Vec3, Vec3, f32, u32, f32, bool, Vec3, Vec2, u32, Vec3)>) {
    let start = *sampler;
    let mut dispersive_hit = false;
    let mut trace_band = |band, sampler: &mut ZSobolSampler, hit: &mut bool| {
        trace_path_band(
            scene,
            bvh,
            env,
            light_sampler,
            caustic_map,
            guiding,
            if band == 0 { guide_samples.as_deref_mut() } else { None },
            has_transmissive,
            has_alpha_mask,
            ray,
            sampler,
            cfg,
            mis_mode,
            l_energy,
            e_energy,
            sh_hits,
            sh_tests,
            band,
            hit,
        )
    };
    let (base, alpha, primary) = trace_band(0, sampler, &mut dispersive_hit);
    let mut rgb = base;
    if dispersive_hit {
        for (band, &(_, response)) in crate::ir::PATH_SPECTRAL_BANDS.iter().enumerate().skip(1) {
            let mut replay = start;
            let radiance = trace_band(band, &mut replay, &mut dispersive_hit).0;
            rgb += (radiance - base) * response;
        }
    }
    (rgb, alpha, primary)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn trace_path_band(
    scene: &Scene,
    bvh: &SceneBvh,
    env: &BakedEnv,
    light_sampler: &LightSampler,
    caustic_map: Option<&CausticMap>,
    guiding: Option<&GuidingField>,
    mut guide_samples: Option<&mut Vec<(Vec3, Vec3, f64, Vec3)>>,
    has_transmissive: bool,
    has_alpha_mask: bool,
    mut ray: Ray,
    sampler: &mut ZSobolSampler,
    cfg: &RenderConfig,
    mis_mode: MisMode,
    l_energy: &mut [f64],
    e_energy: &mut f64,
    sh_hits: &mut u64,
    sh_tests: &mut u64,
    band: usize,
    dispersive_hit: &mut bool,
) -> (Vec3, f32, Option<(Vec3, Vec3, f32, u32, f32, bool, Vec3, Vec2, u32, Vec3)>) {
    let mut radiance = Vec3::ZERO;
    let mut throughput = Vec3::ONE;
    let mut primary_info = None;
    let mut guide_bounce0: Option<(Vec3, Vec3, Vec3, f32)> = None;
    let mut last_bsdf_pdf = 1.0f32;
    let mut last_was_delta = true;
    let mut min_rough_clamp = 0.0f32; // Filter Glossy to prevent specular-on-diffuse fireflies
    let m_cand: usize = if scene.lights.len() > 8 { 4 } else { 1 };
    let clamp_indirect = |c: Vec3, bounce: u32| -> Vec3 {
        if let Some(settings) = scene.cycles_sampling {
            settings.clamp(c, bounce)
        } else if bounce > 0 && cfg.indirect_clamp > 0.0 {
            clamp_luminance(c, cfg.indirect_clamp)
        } else {
            c
        }
    };

    let max_bounces = scene
        .cycles_sampling
        .map_or(cfg.max_bounces, |s| s.max_bounces);
    // K-REN4 per-ray-type bounce counters (only consulted when a
    // CyclesSampling spec is present; otherwise behaviour is unchanged).
    let mut bounce_counts = [0u32; 5];
    let vol_active = scene.volume.is_active();
    let vol_max_d = scene.volume.effective_max_distance();
    let vol_albedo = scene.volume.clamped_color();
    for bounce in 0..=max_bounces {
        let mesh_hit = intersect_closest_alpha(scene, bvh, &ray, has_alpha_mask);
        let max_t = mesh_hit.as_ref().map(|h| h.t).unwrap_or(ray.t_max);

        // Intersect analytical AreaRect/AreaDisk lights on secondary BSDF rays so MIS is exact & lossless.
        let area_hit = if !scene.lights.is_empty() {
            intersect_area_lights(scene, &ray, max_t, bounce == 0)
        } else {
            None
        };
        let best_t = area_hit.map(|(_, lt, _, _)| lt).unwrap_or(max_t);

        if !scene.volume_grids.is_empty() {
            let (v_tr, v_rad) = crate::cpu::volume::raymarch_volume_grids(
                &scene.volume_grids,
                &scene.lights,
                env.eval_dir(ray.dir),
                ray.origin,
                ray.dir,
                best_t,
                sampler.next_1d(),
            );
            radiance += clamp_indirect(throughput * v_rad, bounce);
            throughput *= v_tr;
            if throughput.max_elem() < 1e-4 {
                return (radiance, 1.0, primary_info);
            }
        }

        // Physically based world participating media:
        // - Bounce 0: variance-reduced transmittance split (deterministic T on surface + truncated single-scatter NEE)
        // - Bounce >= 1: full free-flight volumetric multi-scattering with Henyey-Greenstein phase sampling
        if vol_active {
            let t_seg = best_t.min(vol_max_d);
            if bounce == 0 {
                let tau_tot = scene.volume.optical_depth(ray.origin, ray.dir, t_seg);
                let tr_seg = (-tau_tot).exp();
                let scatter_w = 1.0 - tr_seg;
                if scatter_w > 1e-6 {
                    let u_eff = sampler.next_1d() * scatter_w;
                    if let Some(t_vol) = scene
                        .volume
                        .sample_free_flight(ray.origin, ray.dir, t_seg, u_eff)
                    {
                        let p_vol = ray.at(t_vol);
                        let mut v_thru = throughput * scatter_w;
                        if scene.volume.emission.max_elem() > 0.0 {
                            let em =
                                v_thru * (scene.volume.emission / scene.volume.density.max(1e-6));
                            radiance += clamp_indirect(em, 0);
                        }
                        v_thru *= vol_albedo;

                        if mis_mode != MisMode::BsdfOnly
                            && !scene.lights.is_empty()
                            && light_sampler.total_power > 0.0
                        {
                            let (li, l_prob) = light_sampler.pick(sampler.next_1d());
                            let u_l = sampler.next_2d();
                            if let Some(ls) =
                                sample_single_light(&scene.lights[li], &scene.textures, p_vol, u_l)
                            {
                                let phase =
                                    scene.volume.eval_phase(ray.dir.dot(ls.wi));
                                let p_src = (ls.pdf * l_prob).max(1e-8);
                                let unocc = v_thru * ls.radiance * (phase / p_src);
                                if unocc.max_elem() > 1e-6 {
                                    let tr = trace_shadow_transmittance(
                                        scene,
                                        bvh,
                                        has_transmissive,
                                        has_alpha_mask,
                                        p_vol,
                                        ls.wi,
                                        ls.dist,
                                    );
                                    if tr.max_elem() > 1e-4 {
                                        let v_tr = (-scene.volume.optical_depth(
                                            p_vol,
                                            ls.wi,
                                            ls.dist.min(vol_max_d),
                                        ))
                                        .exp();
                                        let c = clamp_indirect(unocc * tr * v_tr, 0);
                                        radiance += c;
                                        if band == 0 {
                                            l_energy[li] += c.luminance() as f64;
                                        }
                                    }
                                }
                            }
                        }

                        if mis_mode != MisMode::BsdfOnly && env.total_weight > 0.0 {
                            let (wi_e, env_rad, env_pdf) = env.sample(sampler.next_2d());
                            let phase = scene.volume.eval_phase(ray.dir.dot(wi_e));
                            let unocc = v_thru * env_rad * (phase / env_pdf.max(1e-8));
                            if unocc.max_elem() > 1e-6 {
                                let tr = trace_shadow_transmittance(
                                    scene,
                                    bvh,
                                    has_transmissive,
                                    has_alpha_mask,
                                    p_vol,
                                    wi_e,
                                    1e6,
                                );
                                if tr.max_elem() > 1e-4 {
                                    let v_tr =
                                        (-scene.volume.optical_depth(p_vol, wi_e, vol_max_d)).exp();
                                    let c = clamp_indirect(unocc * tr * v_tr, 0);
                                    radiance += c;
                                    if band == 0 {
                                        *e_energy += c.luminance() as f64;
                                    }
                                }
                            }
                        }
                    }
                }
                throughput *= tr_seg;
            } else if let Some(t_vol) =
                scene
                    .volume
                    .sample_free_flight(ray.origin, ray.dir, t_seg, sampler.next_1d())
            {
                let p_vol = ray.at(t_vol);
                if scene.volume.emission.max_elem() > 0.0 {
                    let em = throughput * (scene.volume.emission / scene.volume.density.max(1e-6));
                    radiance += clamp_indirect(em, bounce);
                }
                throughput *= vol_albedo;

                // Volumetric NEE: analytical lights
                if mis_mode != MisMode::BsdfOnly
                    && !scene.lights.is_empty()
                    && light_sampler.total_power > 0.0
                {
                    let (li, l_prob) = light_sampler.pick(sampler.next_1d());
                    let u_l = sampler.next_2d();
                    if let Some(ls) =
                        sample_single_light(&scene.lights[li], &scene.textures, p_vol, u_l)
                    {
                        let phase = scene.volume.eval_phase(ray.dir.dot(ls.wi));
                        let p_src = (ls.pdf * l_prob).max(1e-8);
                        let unocc = throughput * ls.radiance * (phase / p_src);
                        if unocc.max_elem() > 1e-6 {
                            let tr = trace_shadow_transmittance(
                                scene,
                                bvh,
                                has_transmissive,
                                has_alpha_mask,
                                p_vol,
                                ls.wi,
                                ls.dist,
                            );
                            if tr.max_elem() > 1e-4 {
                                let v_tr = (-scene.volume.optical_depth(
                                    p_vol,
                                    ls.wi,
                                    ls.dist.min(vol_max_d),
                                ))
                                .exp();
                                let w_mis = if ls.is_delta || mis_mode == MisMode::NeeOnly {
                                    1.0
                                } else {
                                    power_heuristic(p_src, phase)
                                };
                                let c = clamp_indirect(unocc * tr * (v_tr * w_mis), bounce);
                                radiance += c;
                                if band == 0 {
                                    l_energy[li] += c.luminance() as f64;
                                }
                            }
                        }
                    }
                }

                // Volumetric NEE: environment 2D CDF
                if mis_mode != MisMode::BsdfOnly && env.total_weight > 0.0 {
                    let (wi_e, env_rad, env_pdf) = env.sample(sampler.next_2d());
                    let phase = scene.volume.eval_phase(ray.dir.dot(wi_e));
                    let unocc = throughput * env_rad * (phase / env_pdf.max(1e-8));
                    if unocc.max_elem() > 1e-6 {
                        let tr = trace_shadow_transmittance(
                            scene,
                            bvh,
                            has_transmissive,
                            has_alpha_mask,
                            p_vol,
                            wi_e,
                            1e6,
                        );
                        if tr.max_elem() > 1e-4 {
                            let v_tr = (-scene.volume.optical_depth(p_vol, wi_e, vol_max_d)).exp();
                            let w_mis = if mis_mode == MisMode::NeeOnly {
                                1.0
                            } else {
                                power_heuristic(env_pdf, phase)
                            };
                            let c = clamp_indirect(unocc * tr * (v_tr * w_mis), bounce);
                            radiance += c;
                            if band == 0 {
                                *e_energy += c.luminance() as f64;
                            }
                        }
                    }
                }

                if bounce == max_bounces {
                    break;
                }
                if let Some(settings) = scene.cycles_sampling {
                    bounce_counts[crate::ir::BounceClass::Volume.index()] += 1;
                    if !settings.allows(
                        crate::ir::BounceClass::Volume,
                        bounce_counts[crate::ir::BounceClass::Volume.index()],
                    ) {
                        break;
                    }
                }
                let old_d = ray.dir;
                let wi_v = scene.volume.sample_phase(old_d, sampler.next_2d());
                last_bsdf_pdf = scene.volume.eval_phase(old_d.dot(wi_v)).max(1e-5);
                last_was_delta = false;
                if bounce >= 2 {
                    let p_survive = throughput.max_elem().clamp(0.05, 0.95);
                    if sampler.next_1d() > p_survive {
                        break;
                    }
                    throughput *= 1.0 / p_survive;
                }
                ray = Ray::new(p_vol, wi_v, 1e-4, 1e6);
                continue;
            }
        }

        if let Some((li, _lt, l_rad, l_pdf_sa)) = area_hit {
            let w_mis = match mis_mode {
                MisMode::NeeOnly => {
                    if last_was_delta {
                        1.0
                    } else {
                        0.0
                    }
                }
                MisMode::BsdfOnly => 1.0,
                MisMode::FullMis => {
                    if last_was_delta {
                        1.0
                    } else {
                        let p_light = l_pdf_sa * light_sampler.prob(li) * (m_cand as f32);
                        power_heuristic(last_bsdf_pdf, p_light)
                    }
                }
            };
            if w_mis > 0.0 {
                let contrib = throughput * l_rad * w_mis;
                let clamped = clamp_indirect(contrib, bounce);
                radiance += clamped;
                if band == 0 {
                    l_energy[li] += clamped.luminance() as f64;
                }
            }
            return (radiance, 1.0, primary_info);
        }

        let Some(hit) = mesh_hit else {
            let env_rad = if bounce == 0 {
                env.eval_background(ray.dir)
            } else {
                env.eval_dir(ray.dir)
            };
            let w_mis = if bounce == 0 || last_was_delta {
                1.0
            } else {
                match mis_mode {
                    MisMode::NeeOnly => 0.0,
                    MisMode::BsdfOnly => 1.0,
                    MisMode::FullMis => {
                        let env_pdf = env.pdf_dir(ray.dir);
                        power_heuristic(last_bsdf_pdf, env_pdf)
                    }
                }
            };
            if w_mis > 0.0 {
                let contrib = throughput * env_rad * w_mis;
                let clamped = clamp_indirect(contrib, bounce);
                radiance += clamped;
                if band == 0 {
                    *e_energy += clamped.luminance() as f64;
                }
            }
            let alpha = if bounce == 0 && cfg.transparent_bg {
                0.0
            } else {
                1.0
            };
            return (radiance, alpha, primary_info);
        };

        let tri = &bvh.tris[hit.tri_idx as usize];
        let pos = ray.at(hit.t);
        let (interp_n, uv, tan) = tri.interp_shading(scene, hit.u, hit.v);
        let geom_n = tri.geom_normal();
        let front = ray.dir.dot(geom_n) <= 0.0;
        let mat = &scene.materials[tri.mat_idx as usize];
        let mut sp =
            SurfacePoint::resolve(mat, &scene.textures, pos, geom_n, interp_n, tan, uv, front);

        // Apply Beer-Lambert absorption when exiting a volumetric transmissive solid
        if !front && sp.transmission_depth > 1e-4 && sp.transmission_weight > 0.01 {
            let t_col = sp.transmission_color.clamp(0.01, 1.0);
            let sigma_a =
                Vec3::new(-t_col.x.ln(), -t_col.y.ln(), -t_col.z.ln()) / sp.transmission_depth;
            throughput *= (-(sigma_a * hit.t)).exp();
        }

        if sp.dispersion > 0.0 && sp.transmission_weight > 0.0 {
            *dispersive_hit = true;
            sp.ior = (sp.ior
                + (sp.ior - 1.0) * sp.dispersion * crate::ir::PATH_SPECTRAL_BANDS[band].0)
                .max(1.0);
        }

        // Optional Filter Glossy on secondary bounces (K-REN4: an explicit
        // CyclesSampling threshold raises the clamp floor).
        let glossy_floor = min_rough_clamp.max(
            scene
                .cycles_sampling
                .map_or(0.0, |s| s.filter_glossy_threshold),
        );
        if cfg.filter_glossy && bounce > 0 && glossy_floor > sp.roughness {
            sp.roughness = glossy_floor;
            let a = sp.roughness * sp.roughness;
            sp.alpha_x = sp.alpha_x.max(a);
            sp.alpha_y = sp.alpha_y.max(a);
        }

        let wo = (-ray.dir).normalize();
        sp.clamp_view_normal(wo);

        if bounce == 0 {
            let oid = scene.objects[tri.obj_idx as usize].id;
            let bypass = sp.roughness < 0.05
                || sp.transmission_weight > 0.5
                || (sp.flags & LOBE_EMISSION) != 0;
            let spec_alb = sp.specular_color * (0.04 * sp.specular_weight.clamp(0.0, 1.0) * (1.0 - sp.metalness))
                + sp.base_color * sp.metalness;
            primary_info = Some((
                sp.base_color,
                sp.shading_n,
                hit.t,
                oid,
                sp.roughness,
                bypass,
                pos,
                uv,
                tri.mat_idx,
                spec_alb,
            ));

            // K-REN7 holdout: primary rays punch out (alpha 0, no shading).
            if scene.objects[tri.obj_idx as usize].holdout {
                return (Vec3::ZERO, 0.0, primary_info);
            }

            // Cycles X Shadow Catcher ratio estimator on primary hit
            if tri.is_shadow_catcher(scene) {
                let mut l_unocc = Vec3::ZERO;
                let mut l_occ = Vec3::ZERO;
                if !scene.lights.is_empty() {
                    let (li, l_prob) = light_sampler.pick(sampler.next_1d());
                    let u_l = sampler.next_2d();
                    if let Some(ls) =
                        sample_single_light(&scene.lights[li], &scene.textures, pos, u_l)
                    {
                        let ndl = sp.shading_n.dot(ls.wi).max(0.0);
                        if ndl > 0.0 {
                            let c = ls.radiance * (ndl / (ls.pdf * l_prob));
                            l_unocc += c;
                            let tr = trace_shadow_transmittance(
                                scene,
                                bvh,
                                has_transmissive,
                                has_alpha_mask,
                                pos + sp.geom_n * 1e-4,
                                ls.wi,
                                ls.dist,
                            );
                            l_occ += c * tr;
                        }
                    }
                }
                let (ed, er, ep) = env.sample(sampler.next_2d());
                let ndl_e = sp.shading_n.dot(ed).max(0.0);
                if ndl_e > 0.0 {
                    let c = er * (ndl_e / ep);
                    l_unocc += c;
                    let tr = trace_shadow_transmittance(
                        scene,
                        bvh,
                        has_transmissive,
                        has_alpha_mask,
                        pos + sp.geom_n * 1e-4,
                        ed,
                        1e6,
                    );
                    l_occ += c * tr;
                }
                let ratio = (l_occ.luminance() / l_unocc.luminance().max(1e-5)).clamp(0.0, 1.0);
                if cfg.transparent_bg {
                    return (Vec3::ZERO, 1.0 - ratio, primary_info);
                } else {
                    return (env.eval_background(ray.dir) * ratio, 1.0, primary_info);
                }
            }
        }

        // Surface emission (with MIS when emissive triangle NEE sampled this bounce, `REN-03`)
        if sp.emission.max_elem() > 0.0 {
            let w_mis = match mis_mode {
                MisMode::NeeOnly => {
                    if bounce == 0 || last_was_delta {
                        1.0
                    } else if light_sampler.emissive_tri_info(hit.tri_idx as usize).is_some() {
                        0.0
                    } else {
                        1.0
                    }
                }
                MisMode::BsdfOnly => 1.0,
                MisMode::FullMis => {
                    if bounce == 0 || last_was_delta {
                        1.0
                    } else if let Some((sel_prob, tri_area, tri_gn)) =
                        light_sampler.emissive_tri_info(hit.tri_idx as usize)
                    {
                        let cos_l = (-ray.dir).dot(tri_gn);
                        if cos_l > 1e-5 {
                            let pdf_sa = (hit.t * hit.t) / (tri_area * cos_l);
                            power_heuristic(last_bsdf_pdf, pdf_sa * sel_prob)
                        } else {
                            1.0
                        }
                    } else {
                        1.0
                    }
                }
            };
            if w_mis > 0.0 {
                let em = throughput * sp.emission * w_mis;
                radiance += clamp_indirect(em, bounce);
            }
        }

        // Focused specular-to-diffuse Caustic photon query (M40) + MNEE (REN-01)
        if sp.roughness > 0.12 && sp.transmission_weight < 0.5 && sp.metalness < 0.85 {
            if let Some(cm) = caustic_map {
                let c_irrad = cm.estimate_radiance(pos, sp.shading_n, &sp);
                if c_irrad.max_elem() > 1e-6 {
                    radiance += throughput * c_irrad;
                }
            } else if has_transmissive && !scene.lights.is_empty() {
                let (li, lpdf) = light_sampler.pick(sampler.next_1d());
                if lpdf > 0.0 {
                    let mnee_rad = crate::cpu::path::mnee::evaluate_mnee_caustic(
                        scene,
                        bvh,
                        &sp,
                        li,
                        has_alpha_mask,
                    );
                    if mnee_rad.max_elem() > 1e-6 {
                        radiance += throughput * (mnee_rad / lpdf);
                    }
                }
            }
        }

        if bounce == max_bounces && scene.cycles_sampling.is_none() {
            break;
        }

        // K-REN4: per-ray-type bounce limits from the surface just shaded.
        if let Some(settings) = scene.cycles_sampling {
            let class = if sp.transmission_weight > 0.5 {
                crate::ir::BounceClass::Transmission
            } else if mat.pbr.opacity < 0.999 {
                crate::ir::BounceClass::Transparent
            } else if sp.metalness > 0.8 || sp.roughness < 0.15 {
                crate::ir::BounceClass::Glossy
            } else {
                crate::ir::BounceClass::Diffuse
            };
            bounce_counts[class.index()] += 1;
            if !settings.allows(class, bounce_counts[class.index()]) {
                break;
            }
            // K-REN4 Fast-GI ambient occlusion bounce approximation.
            if settings.ao_bounces > 0
                && bounce >= settings.ao_bounces
                && class == crate::ir::BounceClass::Diffuse
            {
                let ao_dist = settings.ao_distance.max(0.05);
                let ao_origin = pos + sp.geom_n * 2e-4;
                let ao_onb = Onb::from_normal(sp.shading_n);
                let mut h = ((hit.tri_idx as u32).wrapping_mul(0x9E37_79B9) ^ (bounce + 1)).wrapping_mul(0x85EB_CA6B);
                let mut vis_sum = 0.0f32;
                for _ in 0..2 {
                    h = h.wrapping_mul(1664525).wrapping_add(1013904223);
                    let u1 = ((h >> 8) & 0xFFFF) as f32 / 65536.0;
                    h = h.wrapping_mul(1664525).wrapping_add(1013904223);
                    let u2 = ((h >> 8) & 0xFFFF) as f32 / 65536.0;
                    let wi_loc = sample_cosine_hemisphere(Vec2::new(u1, u2));
                    let ao_dir = ao_onb.to_world(wi_loc);
                    let ao_ray = Ray::new(ao_origin, ao_dir, 1e-4, ao_dist);
                    if bvh.intersect_closest(&ao_ray).is_none() {
                        vis_sum += 1.0;
                    }
                }
                let vis = vis_sum * 0.5;
                let ao_rad = throughput
                    * sp.base_color
                    * env.eval_dir(sp.shading_n)
                    * (vis * settings.ao_factor.max(0.0));
                radiance += clamp_indirect(ao_rad, bounce);
                if !settings.ao_additive {
                    break;
                }
            }
        }

        let shadow_origin = pos + sp.geom_n * 2e-4;

        // Next Event Estimation (NEE): Direct Analytical Lights (with Local RIS M=4 for many lights)
        if mis_mode != MisMode::BsdfOnly
            && !scene.lights.is_empty()
            && light_sampler.total_power > 0.0
        {
            let mut chosen: Option<(usize, LightSample, Vec3, f32)> = None;
            let mut w_sum = 0.0f32;
            let mut chosen_p_hat = 0.0f32;

            for _ in 0..m_cand {
                let (li, l_prob) = light_sampler.pick(sampler.next_1d());
                // K-REN7 receiver light linking: unlinked lights never enter RIS.
                if !scene.objects[tri.obj_idx as usize].accepts_light(&scene.lights[li].name) {
                    continue;
                }
                let u_l = sampler.next_2d();
                if let Some(ls) =
                    sample_single_light(&scene.lights[li], &scene.textures, shadow_origin, u_l)
                {
                    let ndl = sp.shading_n.dot(ls.wi);
                    if ndl > 1e-5 {
                        let f = eval_bsdf(&sp, wo, ls.wi);
                        let p_hat = (f * ls.radiance * ndl).luminance();
                        let p_src = ls.pdf * l_prob;
                        let w_ris = if p_src > 1e-8 { p_hat / p_src } else { 0.0 };
                        w_sum += w_ris;
                        if w_sum > 0.0 && (m_cand == 1 || sampler.next_1d() * w_sum <= w_ris) {
                            chosen = Some((li, ls, f, p_src));
                            chosen_p_hat = p_hat;
                        }
                    }
                }
            }

            if let Some((li, ls, f, p_src)) = chosen {
                let ndl = sp.shading_n.dot(ls.wi).max(0.0);
                let inv_eff_pdf = if m_cand == 1 {
                    1.0 / p_src
                } else if chosen_p_hat > 1e-8 {
                    w_sum / (m_cand as f32 * chosen_p_hat)
                } else {
                    0.0
                };
                let unocc = throughput * f * ls.radiance * (ndl * inv_eff_pdf);
                if unocc.max_elem() > 1e-6 {
                    *sh_tests += 1;
                    let tr = trace_shadow_transmittance(
                        scene,
                        bvh,
                        has_transmissive,
                        has_alpha_mask,
                        shadow_origin,
                        ls.wi,
                        ls.dist,
                    );
                    if tr.max_elem() > 1e-4 {
                        let v_tr = if vol_active {
                            (-scene.volume.optical_depth(
                                shadow_origin,
                                ls.wi,
                                ls.dist.min(vol_max_d),
                            ))
                            .exp()
                        } else {
                            1.0
                        };
                        let w_mis = if ls.is_delta || mis_mode == MisMode::NeeOnly {
                            1.0
                        } else {
                            // Deterministic MIS weight matching secondary BSDF area-light hit
                            // (provably unbiased for both m_cand=1 and M-candidate RIS!).
                            power_heuristic(p_src * (m_cand as f32), eval_bsdf_pdf(&sp, wo, ls.wi))
                        };
                        let c = unocc * tr * (v_tr * w_mis);
                        let clamped = clamp_indirect(c, bounce);
                        radiance += clamped;
                        if band == 0 {
                            l_energy[li] += clamped.luminance() as f64;
                        }
                    } else {
                        *sh_hits += 1;
                    }
                }
            }
        }

        // Next Event Estimation (NEE): Emissive Mesh Triangles (`REN-03`)
        if mis_mode != MisMode::BsdfOnly
            && !light_sampler.emissive_tris.is_empty()
            && light_sampler.total_emissive_power > 0.0
        {
            if let Some((ls, sel_prob)) = light_sampler.sample_emissive_tri(
                scene,
                bvh,
                shadow_origin,
                sampler.next_1d(),
                sampler.next_2d(),
            ) {
                let ndl = sp.shading_n.dot(ls.wi);
                if ndl > 1e-5 {
                    let f = eval_bsdf(&sp, wo, ls.wi);
                    let p_src = (ls.pdf * sel_prob).max(1e-8);
                    let unocc = throughput * f * ls.radiance * (ndl / p_src);
                    if unocc.max_elem() > 1e-6 {
                        *sh_tests += 1;
                        let tr = trace_shadow_transmittance(
                            scene,
                            bvh,
                            has_transmissive,
                            has_alpha_mask,
                            shadow_origin,
                            ls.wi,
                            ls.dist,
                        );
                        if tr.max_elem() > 1e-4 {
                            let v_tr = if vol_active {
                                (-scene.volume.optical_depth(
                                    shadow_origin,
                                    ls.wi,
                                    ls.dist.min(vol_max_d),
                                ))
                                .exp()
                            } else {
                                1.0
                            };
                            let w_mis = if mis_mode == MisMode::NeeOnly {
                                1.0
                            } else {
                                power_heuristic(p_src, eval_bsdf_pdf(&sp, wo, ls.wi))
                            };
                            let c = unocc * tr * (v_tr * w_mis);
                            let clamped = clamp_indirect(c, bounce);
                            radiance += clamped;
                        } else {
                            *sh_hits += 1;
                        }
                    }
                }
            }
        }

        // Next Event Estimation (NEE): Environment HDRI / Physical Sky (MIS with BSDF)
        if mis_mode != MisMode::BsdfOnly && env.total_weight > 0.0 {
            let (wi_e, env_rad, env_pdf) = env.sample(sampler.next_2d());
            let ndl = sp.shading_n.dot(wi_e);
            if ndl > 1e-5 {
                let f = eval_bsdf(&sp, wo, wi_e);
                let unocc = throughput * f * env_rad * (ndl / env_pdf);
                if unocc.max_elem() > 1e-6 {
                    let tr = trace_shadow_transmittance(
                        scene,
                        bvh,
                        has_transmissive,
                        has_alpha_mask,
                        shadow_origin,
                        wi_e,
                        1e6,
                    );
                    if tr.max_elem() > 1e-4 {
                        let v_tr = if vol_active {
                            (-scene.volume.optical_depth(shadow_origin, wi_e, vol_max_d)).exp()
                        } else {
                            1.0
                        };
                        let w_mis = if mis_mode == MisMode::NeeOnly {
                            1.0
                        } else {
                            let bsdf_pdf = eval_bsdf_pdf(&sp, wo, wi_e);
                            power_heuristic(env_pdf, bsdf_pdf)
                        };
                        let c = unocc * tr * (v_tr * w_mis);
                        let clamped = clamp_indirect(c, bounce);
                        radiance += clamped;
                        if band == 0 {
                            *e_energy += clamped.luminance() as f64;
                        }
                    }
                }
            }
        }

        if bounce == max_bounces {
            break;
        }

        // Subsurface Scattering random-walk branch (`LOBE_SSS`)
        let sss_prob = if front
            && (sp.flags & LOBE_SSS) != 0
            && (sp.flags & LOBE_HAIR) == 0
            && sp.sss_weight > 1e-4
            && sp.metalness < 0.95
            && sp.transmission_weight < 0.95
        {
            let f_surf = fresnel_dielectric(wo.z.max(1e-4), 1.0, sp.ior) * sp.specular_weight;
            (sp.sss_weight * (1.0 - sp.metalness) * (1.0 - sp.transmission_weight) * (1.0 - f_surf))
                .clamp(0.0, 0.85)
        } else {
            0.0
        };

        if sss_prob > 1e-4 && sampler.next_1d() < sss_prob {
            if let Some((exit_pos, exit_n, walk_weight)) = trace_sss_random_walk(
                bvh,
                tri.obj_idx,
                pos,
                sp.geom_n,
                sp.base_color,
                sp.sss_radius,
                sp.sss_anisotropy,
                sampler,
            ) {
                let sss_scale =
                    sp.sss_weight * (1.0 - sp.metalness) * (1.0 - sp.transmission_weight);
                throughput *= walk_weight * (sss_scale / sss_prob);
                if bounce == 0 {
                    throughput *= sp.baked_ao;
                }
                let exit_shadow_origin = exit_pos + exit_n * 2e-4;
                // Evaluate Direct NEE at the SSS exit vertex so backlit/delta lights scatter cleanly.
                if mis_mode != MisMode::BsdfOnly
                    && !scene.lights.is_empty()
                    && light_sampler.total_power > 0.0
                {
                    let (li, l_prob) = light_sampler.pick(sampler.next_1d());
                    let u_l = sampler.next_2d();
                    if let Some(ls) = sample_single_light(
                        &scene.lights[li],
                        &scene.textures,
                        exit_shadow_origin,
                        u_l,
                    ) {
                        let ndl = exit_n.dot(ls.wi);
                        if ndl > 1e-5 {
                            let p_src = ls.pdf * l_prob;
                            let unocc = throughput * INV_PI * ls.radiance * (ndl / p_src.max(1e-8));
                            if unocc.max_elem() > 1e-6 {
                                *sh_tests += 1;
                                let tr = trace_shadow_transmittance(
                                    scene,
                                    bvh,
                                    has_transmissive,
                                    has_alpha_mask,
                                    exit_shadow_origin,
                                    ls.wi,
                                    ls.dist,
                                );
                                if tr.max_elem() > 1e-4 {
                                    let w_mis = if ls.is_delta || mis_mode == MisMode::NeeOnly {
                                        1.0
                                    } else {
                                        power_heuristic(p_src, ndl * INV_PI)
                                    };
                                    let clamped = clamp_indirect(unocc * tr * w_mis, bounce);
                                    radiance += clamped;
                                    if band == 0 {
                                        l_energy[li] += clamped.luminance() as f64;
                                    }
                                } else {
                                    *sh_hits += 1;
                                }
                            }
                        }
                    }
                }
                if mis_mode != MisMode::BsdfOnly && env.total_weight > 0.0 {
                    let (wi_e, env_rad, env_pdf) = env.sample(sampler.next_2d());
                    let ndl = exit_n.dot(wi_e);
                    if ndl > 1e-5 {
                        let unocc = throughput * INV_PI * env_rad * (ndl / env_pdf.max(1e-8));
                        if unocc.max_elem() > 1e-6 {
                            let tr = trace_shadow_transmittance(
                                scene,
                                bvh,
                                has_transmissive,
                                has_alpha_mask,
                                exit_shadow_origin,
                                wi_e,
                                1e6,
                            );
                            if tr.max_elem() > 1e-4 {
                                let w_mis = if mis_mode == MisMode::NeeOnly {
                                    1.0
                                } else {
                                    power_heuristic(env_pdf, ndl * INV_PI)
                                };
                                let clamped = clamp_indirect(unocc * tr * w_mis, bounce);
                                radiance += clamped;
                                if band == 0 {
                                    *e_energy += clamped.luminance() as f64;
                                }
                            }
                        }
                    }
                }
                if bounce >= 2 {
                    let p_survive = throughput.max_elem().clamp(0.05, 0.95);
                    if sampler.next_1d() > p_survive {
                        break;
                    }
                    throughput *= 1.0 / p_survive;
                }
                let exit_onb = Onb::from_normal(exit_n);
                let wi_loc = sample_cosine_hemisphere(sampler.next_2d());
                let wi_world = exit_onb.to_world(wi_loc);
                last_bsdf_pdf = (wi_loc.z * INV_PI).max(1e-5);
                last_was_delta = false;
                ray = Ray::new(exit_shadow_origin, wi_world, 1e-4, 1e6);
                continue;
            } else {
                break;
            }
        }

        // Sample next BSDF direction (optionally mixture-guided via `GuidingField`, REN-02 / K-REN3)
        let u_lobe = sampler.next_1d();
        let u_bsdf = sampler.next_2d();
        let guide_dist = guiding
            .and_then(|gf| gf.distribution_at(pos))
            .filter(|d| !d.is_empty() && front && sp.roughness > 0.25 && sp.transmission_weight < 0.05 && (sp.flags & LOBE_HAIR) == 0);

        let (next_wi, step_weight, next_pdf, next_delta, next_trans) = if let Some(dist) = guide_dist {
            let g_w = cfg.guiding_weight.clamp(0.05, 0.90);
            if sampler.next_1d() < g_w {
                let (wi_g, _) = dist.sample(u_lobe, (u_bsdf.x, u_bsdf.y));
                let ndl = sp.shading_n.dot(wi_g);
                if ndl <= 1e-5 || sp.geom_n.dot(wi_g) <= 0.0 {
                    break;
                }
                let g_pdf = dist.pdf(wi_g) as f32;
                let b_pdf = eval_bsdf_pdf(&sp, wo, wi_g);
                let mix_pdf = (w_mix(g_w, g_pdf, b_pdf)).max(1e-7);
                let f = eval_bsdf(&sp, wo, wi_g);
                let w_raw = (f * (ndl / mix_pdf)).clamp(0.0, 12.0);
                (wi_g, w_raw, mix_pdf, false, false)
            } else {
                let Some(bs) = sample_bsdf(&sp, wo, u_lobe, u_bsdf, front) else {
                    break;
                };
                if !bs.is_delta && !bs.is_transmission {
                    let g_pdf = dist.pdf(bs.wi) as f32;
                    let b_pdf = bs.pdf.max(1e-7);
                    let mix_pdf = (w_mix(g_w, g_pdf, b_pdf)).max(1e-7);
                    (bs.wi, bs.weight * (b_pdf / mix_pdf), mix_pdf, false, false)
                } else {
                    (bs.wi, bs.weight, bs.pdf, bs.is_delta, bs.is_transmission)
                }
            }
        } else {
            let Some(bs) = sample_bsdf(&sp, wo, u_lobe, u_bsdf, front) else {
                break;
            };
            (bs.wi, bs.weight, bs.pdf, bs.is_delta, bs.is_transmission)
        };
        if sss_prob > 1e-4 {
            throughput *= 1.0 / (1.0 - sss_prob);
        }

        // Apply baked Hullyeah AO softly on primary diffuse bounce
        if bounce == 0 && !next_delta {
            throughput *= sp.baked_ao;
        }
        if bounce == 0 && guide_samples.is_some() && !next_delta && !next_trans {
            guide_bounce0 = Some((pos, next_wi, sp.shading_n, radiance.luminance()));
        }

        throughput *= step_weight;
        last_bsdf_pdf = next_pdf;
        last_was_delta = next_delta;
        if !next_delta {
            min_rough_clamp = min_rough_clamp.max(sp.roughness.min(0.35));
        }

        // Unbiased Russian Roulette after min_bounces = 2 (matches Cycles default)
        if bounce >= 2 {
            let p_survive = throughput.max_elem().clamp(0.05, 0.95);
            if sampler.next_1d() > p_survive {
                break;
            }
            throughput *= 1.0 / p_survive;
        }

        let next_origin = if next_trans {
            pos - sp.geom_n * 2e-4
        } else {
            pos + sp.geom_n * 2e-4
        };
        ray = Ray::new(next_origin, next_wi, 1e-4, 1e6);
    }

    if let (Some(buf), Some((g_pos, g_dir, g_n, direct_lum))) =
        (guide_samples.as_deref_mut(), guide_bounce0)
    {
        let indir_lum = (radiance.luminance() - direct_lum).max(0.0) as f64;
        if indir_lum > 1e-5 && indir_lum.is_finite() {
            buf.push((g_pos, g_dir, indir_lum, g_n));
        }
    }

    let _ = TAU;
    (radiance, 1.0, primary_info)
}

#[inline(always)]
fn w_mix(g_w: f32, g_pdf: f32, b_pdf: f32) -> f32 {
    g_w * g_pdf + (1.0 - g_w) * b_pdf
}

#[inline(always)]
pub(crate) fn clamp_luminance(c: Vec3, max_lum: f32) -> Vec3 {
    let l = c.luminance();
    if l > max_lum && l > 1e-6 {
        c * (max_lum / l)
    } else {
        c
    }
}

/// Cycles-style spectral random-walk subsurface scattering inside a single closed mesh (`obj_idx`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn trace_sss_random_walk(
    bvh: &SceneBvh,
    obj_idx: u32,
    entry_pos: Vec3,
    entry_n: Vec3,
    base_color: Vec3,
    sss_radius: Vec3,
    anisotropy: f32,
    sampler: &mut ZSobolSampler,
) -> Option<(Vec3, Vec3, Vec3)> {
    // Pick one RGB wavelength channel proportionally so red penetrates deepest on skin/ears.
    let rad = sss_radius.clamp(0.0002, 1.5);
    let ch_u = sampler.next_1d();
    let ch = if ch_u < 1.0 / 3.0 {
        0usize
    } else if ch_u < 2.0 / 3.0 {
        1usize
    } else {
        2usize
    };
    let mfp = match ch {
        0 => rad.x,
        1 => rad.y,
        _ => rad.z,
    };
    let albedo = base_color.clamp(0.01, 0.99);
    // Approximate multi-scatter single-scattering albedo conversion (Christensen/Kulla)
    let ss_albedo = Vec3::new(
        (1.0 - (-2.0 * albedo.x).exp()).clamp(0.05, 0.98),
        (1.0 - (-2.0 * albedo.y).exp()).clamp(0.05, 0.98),
        (1.0 - (-2.0 * albedo.z).exp()).clamp(0.05, 0.98),
    );
    let mut ch_weight = 3.0f32;
    let inward_onb = Onb::from_normal(-entry_n);
    let mut dir = inward_onb.to_world(sample_cosine_hemisphere(sampler.next_2d()));
    let mut pos = entry_pos - entry_n * 3e-4;
    let g = anisotropy.clamp(-0.85, 0.85);
    let ss_c = match ch {
        0 => ss_albedo.x,
        1 => ss_albedo.y,
        _ => ss_albedo.z,
    };

    for step in 0..32 {
        let u = sampler.next_1d().clamp(1e-4, 0.9999);
        let free_dist = -u.ln() * mfp;
        let ray = Ray::new(pos, dir, 1e-4, free_dist);
        if let Some(hit) = bvh.intersect_closest(&ray) {
            let tri = &bvh.tris[hit.tri_idx as usize];
            if tri.obj_idx == obj_idx {
                let exit_pos = ray.at(hit.t);
                let gn = tri.geom_normal();
                let exit_n = if dir.dot(gn) >= 0.0 { gn } else { -gn };
                let mut exit_w = Vec3::ZERO;
                let w_val = (ch_weight
                    * match ch {
                        0 => albedo.x,
                        1 => albedo.y,
                        _ => albedo.z,
                    })
                .clamp(0.0, 4.0);
                match ch {
                    0 => exit_w.x = w_val,
                    1 => exit_w.y = w_val,
                    _ => exit_w.z = w_val,
                }
                return Some((exit_pos, exit_n, exit_w));
            }
        }
        pos = pos + dir * free_dist;
        // PDF (1/mfp)*exp(-t/mfp) cancels medium transmittance exactly; only single-scattering albedo applies.
        ch_weight *= ss_c;
        if step >= 4 {
            let p_rr = ch_weight.clamp(0.05, 0.95);
            if sampler.next_1d() > p_rr {
                return None;
            }
            ch_weight /= p_rr;
        }
        dir = WorldVolume::sample_hg(dir, g, sampler.next_2d());
    }
    None
}
