use crate::bvh::SceneBvh;
use crate::cpu::env::BakedEnv;
use crate::cpu::path::caustics::CausticMap;
use crate::cpu::path::guiding::GuidingField;
use crate::cpu::postfx::RenderBuffers;
use crate::cpu::sampler::{morton2d, parallel_for_chunks, ZSobolSampler};
use crate::ir::{RenderConfig, Scene, Vec2, Vec3, LOBE_ALPHA_MASK, LOBE_TRANSMISSION, PI};

use super::sampling::{LightSampler, MisMode, PixelSamples, PT_TILE};
use super::trace::{generate_camera_ray, trace_path, trace_path_with_guide_record};

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
fn build_guiding_field(
    scene: &Scene,
    bvh: &SceneBvh,
    env: &BakedEnv,
    light_sampler: &LightSampler,
    caustic_map: Option<&CausticMap>,
    has_transmissive: bool,
    has_alpha_mask: bool,
    cfg: &RenderConfig,
    mis_mode: MisMode,
    cam_r: Vec3,
    cam_u: Vec3,
    cam_f: Vec3,
    half_w: f32,
    half_h: f32,
) -> Option<GuidingField> {
    if !cfg.guiding_enabled || cfg.spp < 4 {
        return None;
    }
    let w = cfg.width.max(1) as usize;
    let h = cfg.height.max(1) as usize;
    let has_aperture = scene.camera.aperture_radius() > 0.0;
    let train_spp = (cfg.spp / 4).clamp(1, 2);
    let step = if w * h > 4096 { 2usize } else { 1usize };
    let rows: Vec<usize> = (0..h).step_by(step).collect();
    let collected = std::sync::Mutex::new(Vec::<(Vec3, Vec3, f64, Vec3)>::new());

    parallel_for_chunks(rows.len(), |ri| {
        let py = rows[ri];
        let mut l_e = vec![0.0f64; scene.lights.len()];
        let mut e_e = 0.0f64;
        let mut sh_h = 0u64;
        let mut sh_t = 0u64;
        let mut local = Vec::<(Vec3, Vec3, f64, Vec3)>::new();
        for px in (0..w).step_by(step) {
            if !cfg.in_border(px, py) {
                continue;
            }
            for s in 0..train_spp {
                let mut sampler = ZSobolSampler::new(
                    px as u32,
                    py as u32,
                    s,
                    2,
                    cfg.seed ^ 0x9E37_79B9,
                );
                let u_pix = sampler.next_2d();
                let u_lens = sampler.lens_sample(has_aperture);
                let ray = generate_camera_ray(
                    &scene.camera,
                    px as u32,
                    py as u32,
                    cfg.width,
                    cfg.height,
                    u_pix,
                    u_lens,
                    cam_r,
                    cam_u,
                    cam_f,
                    half_w,
                    half_h,
                );
                let _ = trace_path_with_guide_record(
                    scene,
                    bvh,
                    env,
                    light_sampler,
                    caustic_map,
                    None,
                    Some(&mut local),
                    has_transmissive,
                    has_alpha_mask,
                    ray,
                    &mut sampler,
                    cfg,
                    mis_mode,
                    &mut l_e,
                    &mut e_e,
                    &mut sh_h,
                    &mut sh_t,
                );
            }
        }
        if !local.is_empty() {
            collected
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .extend(local);
        }
    });

    let samples = collected.into_inner().unwrap_or_else(|e| e.into_inner());
    if samples.is_empty() {
        return None;
    }
    let bmin = bvh.bounds.min;
    let bmax = bvh.bounds.max;
    let mut field = GuidingField::new(8, bmin, bmax);
    for (pos, dir, lum, nrm) in samples {
        field.add_sample(pos, dir, lum, nrm);
    }
    Some(field)
}

pub fn render_path_cycles(
    scene: &Scene,
    bvh: &SceneBvh,
    env: &BakedEnv,
    cfg: &RenderConfig,
) -> RenderBuffers {
    render_path_cycles_with_mode(scene, bvh, env, cfg, MisMode::FullMis)
}

pub fn render_path_cycles_with_mode(
    scene: &Scene,
    bvh: &SceneBvh,
    env: &BakedEnv,
    cfg: &RenderConfig,
    mis_mode: MisMode,
) -> RenderBuffers {
    let w = cfg.width as usize;
    let h = cfg.height as usize;
    let aspect = w as f32 / h.max(1) as f32;
    let mut buf = RenderBuffers::new(cfg.width, cfg.height, scene.lights.len());
    let (cam_r, cam_u, cam_f) = scene.camera.basis();
    let half_h = (scene.camera.fov_y_deg * 0.5 * PI / 180.0).tan();
    let half_w = half_h * aspect;

    let spp = cfg.spp.max(1);
    let log2_spp = (spp.next_power_of_two().trailing_zeros()).min(12);
    let has_aperture = scene.camera.aperture_radius() > 0.0;
    let first_checkpoint = if has_aperture { 16 } else { 8 };
    let light_sampler = LightSampler::build_for_scene(scene, bvh);
    let has_transmissive = scene
        .materials
        .iter()
        .any(|m| (m.pbr.flags & LOBE_TRANSMISSION) != 0 && m.pbr.transmission_weight > 0.3);
    let has_alpha_mask = scene
        .materials
        .iter()
        .any(|m| (m.pbr.flags & LOBE_ALPHA_MASK) != 0)
        || scene.objects.iter().any(|o| !o.casts_shadow);
    let caustic_map = if cfg.caustics_enabled && mis_mode == MisMode::FullMis {
        CausticMap::build(scene, bvh, has_alpha_mask, cfg.seed)
    } else {
        None
    };

    let tx_cnt = (w + PT_TILE - 1) / PT_TILE;
    let ty_cnt = (h + PT_TILE - 1) / PT_TILE;
    let mut tile_coords: Vec<(usize, usize)> = Vec::with_capacity(tx_cnt * ty_cnt);
    for ty in 0..ty_cnt {
        for tx in 0..tx_cnt {
            tile_coords.push((tx, ty));
        }
    }
    tile_coords.sort_by_key(|&(tx, ty)| morton2d(tx as u32, ty as u32));

    use crate::cpu::sampler::PixelPlane;
    use std::sync::Mutex;
    let albedo_plane = PixelPlane::new(&mut buf.albedo);
    let specular_albedo_plane = PixelPlane::new(&mut buf.specular_albedo);
    let alpha_plane = PixelPlane::new(&mut buf.alpha);
    let beauty_plane = PixelPlane::new(&mut buf.beauty);
    let bypass_denoise_plane = PixelPlane::new(&mut buf.bypass_denoise);
    let depth_plane = PixelPlane::new(&mut buf.depth);
    let normal_plane = PixelPlane::new(&mut buf.normal);
    let obj_id_plane = PixelPlane::new(&mut buf.obj_id);
    let roughness_plane = PixelPlane::new(&mut buf.roughness);
    let variance_plane = PixelPlane::new(&mut buf.variance);
    let mist_plane = PixelPlane::new(&mut buf.mist);
    let position_plane = PixelPlane::new(&mut buf.position);
    let uv_plane = PixelPlane::new(&mut buf.uv);
    let material_id_plane = PixelPlane::new(&mut buf.material_id);
    let caustic_ref = caustic_map.as_ref();
    let guiding_field = build_guiding_field(
        scene,
        bvh,
        env,
        &light_sampler,
        caustic_ref,
        has_transmissive,
        has_alpha_mask,
        cfg,
        mis_mode,
        cam_r,
        cam_u,
        cam_f,
        half_w,
        half_h,
    );
    let guiding_ref = guiding_field.as_ref();
    let tile_stats = Mutex::new(Vec::<(Vec<f64>, f64, u64, u64, Vec<f32>, u64)>::new());

    #[cfg(not(target_arch = "wasm32"))]
    let deadline = if cfg.time_limit_s > 0.0 {
        Some(std::time::Instant::now() + std::time::Duration::from_secs_f32(cfg.time_limit_s))
    } else {
        None
    };
    #[cfg(target_arch = "wasm32")]
    let deadline: Option<()> = None;

    parallel_for_chunks(tile_coords.len(), |ti| {
        #[cfg(not(target_arch = "wasm32"))]
        if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            return;
        }
        let (tx, ty) = tile_coords[ti];
        let x0 = tx * PT_TILE;
        let y0 = ty * PT_TILE;
        let x1 = (x0 + PT_TILE).min(w);
        let y1 = (y0 + PT_TILE).min(h);

        let mut l_energy = vec![0.0f64; scene.lights.len()];
        let mut e_energy = 0.0f64;
        let mut sh_hits = 0u64;
        let mut sh_tests = 0u64;
        let mut tile_errs = Vec::with_capacity((x1 - x0) * (y1 - y0));
        let mut tile_conv = 0u64;

        for py in y0..y1 {
            let start = py * w + x0;
            let len = x1 - x0;
            // SAFETY: tile/row bounds assign disjoint pixel ranges per worker until join.
            let albedo = unsafe { albedo_plane.span(start, len) };
            // SAFETY: tile/row bounds assign disjoint pixel ranges per worker until join.
            let specular_albedo = unsafe { specular_albedo_plane.span(start, len) };
            // SAFETY: tile/row bounds assign disjoint pixel ranges per worker until join.
            let alpha = unsafe { alpha_plane.span(start, len) };
            // SAFETY: tile/row bounds assign disjoint pixel ranges per worker until join.
            let beauty = unsafe { beauty_plane.span(start, len) };
            // SAFETY: tile/row bounds assign disjoint pixel ranges per worker until join.
            let bypass_denoise = unsafe { bypass_denoise_plane.span(start, len) };
            // SAFETY: tile/row bounds assign disjoint pixel ranges per worker until join.
            let depth = unsafe { depth_plane.span(start, len) };
            // SAFETY: tile/row bounds assign disjoint pixel ranges per worker until join.
            let normal = unsafe { normal_plane.span(start, len) };
            // SAFETY: tile/row bounds assign disjoint pixel ranges per worker until join.
            let obj_id = unsafe { obj_id_plane.span(start, len) };
            // SAFETY: tile/row bounds assign disjoint pixel ranges per worker until join.
            let roughness = unsafe { roughness_plane.span(start, len) };
            // SAFETY: tile/row bounds assign disjoint pixel ranges per worker until join.
            let variance = unsafe { variance_plane.span(start, len) };
            // SAFETY: tile/row bounds assign disjoint pixel ranges per worker until join.
            let mist = unsafe { mist_plane.span(start, len) };
            // SAFETY: tile/row bounds assign disjoint pixel ranges per worker until join.
            let position = unsafe { position_plane.span(start, len) };
            // SAFETY: tile/row bounds assign disjoint pixel ranges per worker until join.
            let uv_buf = unsafe { uv_plane.span(start, len) };
            // SAFETY: tile/row bounds assign disjoint pixel ranges per worker until join.
            let material_id = unsafe { material_id_plane.span(start, len) };
            for px in x0..x1 {
                if !cfg.in_border(px, py) {
                    continue;
                }
                let column = px - x0;
                let mut samples = PixelSamples::default();
                let mut alpha_acc = 0.0f32;

                for s in 0..spp {
                    let mut sampler =
                        ZSobolSampler::new(px as u32, py as u32, s, log2_spp, cfg.seed);
                    let u_pix = if spp == 1 {
                        Vec2::new(0.5, 0.5)
                    } else {
                        sampler.next_2d()
                    };
                    let u_lens = sampler.lens_sample(has_aperture);
                    let ray = generate_camera_ray(
                        &scene.camera,
                        px as u32,
                        py as u32,
                        cfg.width,
                        cfg.height,
                        u_pix,
                        u_lens,
                        cam_r,
                        cam_u,
                        cam_f,
                        half_w,
                        half_h,
                    );

                    let (rad, alpha, primary_info) = trace_path(
                        scene,
                        bvh,
                        env,
                        &light_sampler,
                        caustic_ref,
                        guiding_ref,
                        has_transmissive,
                        has_alpha_mask,
                        ray,
                        &mut sampler,
                        cfg,
                        mis_mode,
                        &mut l_energy,
                        &mut e_energy,
                        &mut sh_hits,
                        &mut sh_tests,
                    );

                    if s == 0 {
                        if let Some((alb, nrm, dep, oid, rgh, bypass, ppos, puv, mid, spec_alb)) = primary_info {
                            albedo[column] = alb;
                            specular_albedo[column] = spec_alb;
                            normal[column] = nrm;
                            depth[column] = dep;
                            obj_id[column] = oid;
                            roughness[column] = rgh;
                            bypass_denoise[column] = bypass;
                            position[column] = ppos;
                            uv_buf[column] = puv;
                            material_id[column] = mid;
                            mist[column] = crate::cpu::post::passes::mist_factor(
                                dep,
                                cfg.mist_start,
                                cfg.mist_depth,
                                cfg.mist_falloff,
                            );
                        }
                    }

                    let clean_rad = if rad.is_finite() {
                        rad.max(Vec3::ZERO)
                    } else {
                        Vec3::ZERO
                    };
                    samples.add(clean_rad, primary_info.is_some());
                    alpha_acc += alpha;
                    if samples.can_stop(cfg.adaptive_threshold, first_checkpoint) {
                        break;
                    }
                }

                beauty[column] = samples.mean;
                alpha[column] = (alpha_acc / samples.count as f32).clamp(0.0, 1.0);
                variance[column] = samples.variance_of_mean(samples.luminance_m2);
                let pixel_err = samples.relative_error();
                if cfg.adaptive_threshold <= 0.0
                    || pixel_err.is_some_and(|error| error < cfg.adaptive_threshold)
                {
                    tile_conv += 1;
                }
                tile_errs.push(pixel_err.unwrap_or(1.0));
            }
        }
        tile_stats
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((l_energy, e_energy, sh_hits, sh_tests, tile_errs, tile_conv));
    });

    let mut all_errs = Vec::with_capacity(w * h);
    let mut total_conv = 0u64;
    for (le, ee, sh, st, errs, conv) in tile_stats
        .into_inner()
        .unwrap_or_else(|e| e.into_inner())
    {
        for (a, b) in buf.light_energy.iter_mut().zip(le) {
            *a += b as f32;
        }
        buf.env_energy += ee as f32;
        buf.shadow_hits += sh;
        buf.shadow_tests += st;
        all_errs.extend_from_slice(&errs);
        total_conv += conv;
    }
    if !all_errs.is_empty() {
        all_errs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        buf.noise_p95 = all_errs[((all_errs.len() - 1) as f32 * 0.95) as usize];
        buf.converged_pct = 100.0 * (total_conv as f32 / all_errs.len() as f32);
    }

    buf
}

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
pub(crate) fn render_path_cycles_band(
    scene: &Scene,
    bvh: &SceneBvh,
    env: &BakedEnv,
    cfg: &RenderConfig,
    y0: usize,
    y1: usize,
    band_beauty: &mut [Vec3],
    band_alpha: &mut [f32],
    band_obj_id: &mut [u32],
    light_energy: &mut [f64],
    env_energy: &mut f64,
    shadow_hits: &mut u64,
    shadow_tests: &mut u64,
    conv_count: &mut u64,
) {
    let w = cfg.width as usize;
    let h = cfg.height as usize;
    let band_h = y1 - y0;
    let aspect = w as f32 / h.max(1) as f32;
    let (cam_r, cam_u, cam_f) = scene.camera.basis();
    let half_h = (scene.camera.fov_y_deg * 0.5 * PI / 180.0).tan();
    let half_w = half_h * aspect;
    let spp = cfg.spp.max(1);
    let log2_spp = (spp.next_power_of_two().trailing_zeros()).min(12);
    let has_aperture = scene.camera.aperture_radius() > 0.0;
    let first_checkpoint = if has_aperture { 16 } else { 8 };
    let light_sampler = LightSampler::build_for_scene(scene, bvh);
    let has_transmissive = scene
        .materials
        .iter()
        .any(|m| (m.pbr.flags & LOBE_TRANSMISSION) != 0 && m.pbr.transmission_weight > 0.3);
    let has_alpha_mask = scene
        .materials
        .iter()
        .any(|m| (m.pbr.flags & LOBE_ALPHA_MASK) != 0)
        || scene.objects.iter().any(|o| !o.casts_shadow);
    let caustic_map = if cfg.caustics_enabled {
        CausticMap::build(scene, bvh, has_alpha_mask, cfg.seed)
    } else {
        None
    };
    let caustic_ref = caustic_map.as_ref();
    let guiding_field = build_guiding_field(
        scene,
        bvh,
        env,
        &light_sampler,
        caustic_ref,
        has_transmissive,
        has_alpha_mask,
        cfg,
        MisMode::FullMis,
        cam_r,
        cam_u,
        cam_f,
        half_w,
        half_h,
    );
    let guiding_ref = guiding_field.as_ref();

    use std::sync::Mutex;
    let b_ptr = band_beauty.as_mut_ptr() as usize;
    let a_ptr = band_alpha.as_mut_ptr() as usize;
    let o_ptr = band_obj_id.as_mut_ptr() as usize;
    let stats = Mutex::new(Vec::<(Vec<f64>, f64, u64, u64, u64)>::new());

    #[cfg(not(target_arch = "wasm32"))]
    let band_deadline = if cfg.time_limit_s > 0.0 {
        Some(std::time::Instant::now() + std::time::Duration::from_secs_f32(cfg.time_limit_s))
    } else {
        None
    };

    parallel_for_chunks(band_h, |dy| {
        #[cfg(not(target_arch = "wasm32"))]
        if band_deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            return;
        }
        let py = y0 + dy;
        let row_off = dy * w;
        // SAFETY: each worker accesses a disjoint row/index slice until this parallel pass joins.
        let b_row = unsafe { std::slice::from_raw_parts_mut((b_ptr as *mut Vec3).add(row_off), w) };
        // SAFETY: each worker accesses a disjoint row/index slice until this parallel pass joins.
        let a_row = unsafe { std::slice::from_raw_parts_mut((a_ptr as *mut f32).add(row_off), w) };
        // SAFETY: each worker accesses a disjoint row/index slice until this parallel pass joins.
        let o_row = unsafe { std::slice::from_raw_parts_mut((o_ptr as *mut u32).add(row_off), w) };
        let mut l_e = vec![0.0f64; scene.lights.len()];
        let mut e_e = 0.0f64;
        let mut sh_h = 0u64;
        let mut sh_t = 0u64;
        let mut row_conv = 0u64;

        for px in 0..w {
            if !cfg.in_border(px, py) {
                continue;
            }
            let mut samples = PixelSamples::default();
            let mut alpha_acc = 0.0f32;
            let mut oid = 0u32;

            for s in 0..spp {
                let mut sampler = ZSobolSampler::new(px as u32, py as u32, s, log2_spp, cfg.seed);
                let u_pix = if spp == 1 {
                    Vec2::new(0.5, 0.5)
                } else {
                    sampler.next_2d()
                };
                let u_lens = sampler.lens_sample(has_aperture);
                let ray = generate_camera_ray(
                    &scene.camera,
                    px as u32,
                    py as u32,
                    cfg.width,
                    cfg.height,
                    u_pix,
                    u_lens,
                    cam_r,
                    cam_u,
                    cam_f,
                    half_w,
                    half_h,
                );
                let (rad, alpha, primary_info) = trace_path(
                    scene,
                    bvh,
                    env,
                    &light_sampler,
                    caustic_ref,
                    guiding_ref,
                    has_transmissive,
                    has_alpha_mask,
                    ray,
                    &mut sampler,
                    cfg,
                    MisMode::FullMis,
                    &mut l_e,
                    &mut e_e,
                    &mut sh_h,
                    &mut sh_t,
                );
                if s == 0 {
                    if let Some((_, _, _, id, _, _, _, _, _, _)) = primary_info {
                        oid = id;
                    }
                }
                let clean_rad = if rad.is_finite() {
                    rad.max(Vec3::ZERO)
                } else {
                    Vec3::ZERO
                };
                samples.add(clean_rad, primary_info.is_some());
                alpha_acc += alpha;
                if samples.can_stop(cfg.adaptive_threshold, first_checkpoint) {
                    break;
                }
            }
            b_row[px] = samples.mean;
            a_row[px] = (alpha_acc / samples.count as f32).clamp(0.0, 1.0);
            o_row[px] = oid;
            if cfg.adaptive_threshold <= 0.0
                || samples
                    .relative_error()
                    .is_some_and(|error| error < cfg.adaptive_threshold)
            {
                row_conv += 1;
            }
        }
        stats
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((l_e, e_e, sh_h, sh_t, row_conv));
    });

    for (le, ee, sh, st, cv) in stats.into_inner().unwrap_or_else(|e| e.into_inner()) {
        for (a, b) in light_energy.iter_mut().zip(le) {
            *a += b;
        }
        *env_energy += ee;
        *shadow_hits += sh;
        *shadow_tests += st;
        *conv_count += cv;
    }
}
