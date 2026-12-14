use super::*;

#[test]
fn matching_half_means_do_not_hide_chromatic_variance() {
    let mut samples = PixelSamples::default();
    let red = Vec3::new(1.0, 0.0, 0.0);
    let green = Vec3::new(0.0, red.luminance() / Vec3::Y.luminance(), 0.0);
    for _ in 0..4 {
        for c in [red, red, green, green] {
            samples.add(c, true);
        }
    }
    assert!((samples.mean - samples.even_sum / 8.0).len() < 1e-6);
    assert!(samples.variance_of_mean(samples.luminance_m2) < 1e-10);
    assert!(!samples.can_stop(0.02, 8));
}

#[test]
fn identical_surface_samples_do_not_rule_out_rare_light_paths() {
    let mut samples = PixelSamples::default();
    for _ in 0..32 {
        samples.add(Vec3::ZERO, true);
    }
    assert!(!samples.can_stop(0.02, 8));
    assert!(samples.relative_error().is_none());
    samples.add(Vec3::ONE, true);
    assert!(samples.mean.max_elem() > 0.0);
}

#[test]
fn dimming_a_noisy_surface_does_not_mark_it_as_converged() {
    for scale in [1.0, 0.00001] {
        let mut samples = PixelSamples::default();
        for _ in 0..4 {
            for value in [0.0, 0.0, scale, scale] {
                samples.add(Vec3::splat(value), true);
            }
        }
        assert!(!samples.can_stop(0.02, 8));
    }
}

#[test]
fn first_surface_batch_requires_a_tighter_error_bound() {
    for (variation, can_stop) in [(0.0, false), (0.001, true), (0.04, false)] {
        let mut samples = PixelSamples::default();
        for i in 0..8 {
            samples.add(Vec3::splat(1.0 + (i % 2) as f32 * variation), true);
        }
        assert_eq!(samples.can_stop(0.02, 8), can_stop);
    }
}

#[test]
fn background_can_converge_before_surface_histories() {
    let mut samples = PixelSamples::default();
    for i in 1..=16 {
        samples.add(Vec3::ONE, false);
        assert_eq!(samples.can_stop(0.02, 8), i == 8 || i == 16);
        assert_eq!(samples.can_stop(0.02, 16), i == 16);
    }
    assert!(!samples.can_stop(0.0, 8));

    let mut mixed = PixelSamples::default();
    for i in 0..8 {
        mixed.add(Vec3::ONE, i == 3);
    }
    assert!(!mixed.can_stop(0.02, 8));
    let mut noisy = PixelSamples::default();
    for i in 0..8 {
        noisy.add(Vec3::splat((i % 2) as f32), false);
    }
    assert!(!noisy.can_stop(0.02, 8));
}

#[test]
fn random_walk_sss_transmits_warm_light_through_thin_slab() {
    use crate::cpu::env::BakedEnv;
    use crate::ir::{EnvConfig, EnvPreset, Material, Mesh, OpenPbrParams, Scene, SceneObject};
    use std::sync::Arc;

    let mut scene = Scene::default();
    // Thin vertical slab at z in [-0.015, 0.015]
    let verts = vec![
        Vec3::new(-0.5, -0.5, -0.015),
        Vec3::new(0.5, -0.5, -0.015),
        Vec3::new(0.5, 0.5, -0.015),
        Vec3::new(-0.5, 0.5, -0.015),
        Vec3::new(-0.5, -0.5, 0.015),
        Vec3::new(0.5, -0.5, 0.015),
        Vec3::new(0.5, 0.5, 0.015),
        Vec3::new(-0.5, 0.5, 0.015),
    ];
    let tris = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 3, 7],
        [2, 7, 6],
        [1, 2, 6],
        [1, 6, 5],
        [3, 0, 4],
        [3, 4, 7],
    ];
    let mut pbr = OpenPbrParams::default();
    pbr.base_color = [0.95, 0.45, 0.35];
    pbr.sss_weight = 0.85;
    pbr.sss_radius = [0.06, 0.025, 0.012];
    pbr.specular_weight = 0.1;
    pbr.recompute_flags();
    scene.materials = vec![Material::from_pbr("skin_sss", pbr)];

    let mut mesh = Mesh::default();
    mesh.name = "slab".into();
    mesh.positions = verts;
    mesh.indices = tris;
    mesh.tri_materials = vec![0; 12];
    mesh.ensure_normals();
    mesh.ensure_uvs();
    mesh.ensure_tangents();
    mesh.recompute_bounds();
    scene.meshes.push(Arc::new(mesh));
    scene.objects.push(SceneObject::new(1, "slab", 0));

    // Backlight behind the slab (`-Z` side) illuminating the front camera (`+Z`) only via SSS
    scene.lights.push(Light::point(
        "back",
        Vec3::new(0.0, 0.0, -0.35),
        Vec3::new(1.0, 0.9, 0.8),
        35.0,
        0.05,
    ));
    scene.camera = Camera {
        pos: Vec3::new(0.0, 0.0, 1.2),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_y_deg: 35.0,
        ..Camera::default()
    };
    let bvh = SceneBvh::build(&scene, false, 0);
    let env_cfg = EnvConfig {
        preset: EnvPreset::Solid(Vec3::ZERO),
        ..EnvConfig::default()
    };
    let env = BakedEnv::build(&env_cfg);
    let cfg = RenderConfig {
        width: 8,
        height: 8,
        spp: 16,
        max_bounces: 4,
        ..RenderConfig::default()
    };
    let mut hits_back = 0u32;
    for si in 0..32u32 {
        let mut s_dbg = ZSobolSampler::new(4, 4, si, 5, 42);
        if let Some((_, en, _)) = trace_sss_random_walk(
            &bvh,
            0,
            Vec3::new(0.0, 0.0, 0.015),
            Vec3::Z,
            Vec3::new(0.95, 0.45, 0.35),
            Vec3::new(0.06, 0.025, 0.012),
            0.0,
            &mut s_dbg,
        ) {
            if en.z < -0.5 {
                hits_back += 1;
            }
        }
    }
    assert!(
        hits_back > 0,
        "random walk must exit through opposite slab surface"
    );

    let buf = render_path_cycles(&scene, &bvh, &env, &cfg);
    let center = buf.beauty[4 * 8 + 4];
    assert!(
        center.x > 0.002 && center.x > center.z,
        "backlit SSS slab should transmit warm red scatter: center={:?}, light_energy={:?}, shadow_tests={}",
        center,
        buf.light_energy,
        buf.shadow_tests
    );
}

#[test]
fn guiding_enabled_path_cycles_stays_finite_and_tracks_indirect_light() {
    use crate::cpu::env::BakedEnv;
    use crate::ir::{EnvConfig, EnvPreset, Material, Mesh, OpenPbrParams, Scene, SceneObject};
    use std::sync::Arc;

    let mut scene = Scene::default();
    let mut pbr = OpenPbrParams::default();
    pbr.base_color = [0.75, 0.72, 0.70];
    pbr.specular_roughness = 0.85;
    pbr.recompute_flags();
    scene.materials = vec![Material::from_pbr("matte", pbr)];

    let mut mesh = Mesh::default();
    mesh.name = "floor".into();
    mesh.positions = vec![
        Vec3::new(-1.5, -1.5, 0.0),
        Vec3::new(1.5, -1.5, 0.0),
        Vec3::new(1.5, 1.5, 0.0),
        Vec3::new(-1.5, 1.5, 0.0),
        Vec3::new(-1.0, 0.4, 0.0),
        Vec3::new(1.0, 0.4, 0.0),
        Vec3::new(1.0, 0.4, 1.2),
        Vec3::new(-1.0, 0.4, 1.2),
    ];
    mesh.indices = vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]];
    mesh.tri_materials = vec![0; 4];
    mesh.ensure_normals();
    mesh.ensure_uvs();
    mesh.ensure_tangents();
    mesh.recompute_bounds();
    scene.meshes.push(Arc::new(mesh));
    scene.objects.push(SceneObject::new(1, "floor", 0));

    scene.lights.push(Light::point(
        "key",
        Vec3::new(0.0, -0.5, 1.5),
        Vec3::new(1.0, 0.95, 0.9),
        25.0,
        0.1,
    ));
    scene.camera = Camera {
        pos: Vec3::new(0.0, -1.2, 0.9),
        target: Vec3::new(0.0, 0.2, 0.3),
        up: Vec3::Z,
        fov_y_deg: 55.0,
        ..Camera::default()
    };
    let bvh = SceneBvh::build(&scene, false, 0);
    let env = BakedEnv::build(&EnvConfig {
        preset: EnvPreset::Solid(Vec3::splat(0.15)),
        ..EnvConfig::default()
    });
    let mut cfg_plain = RenderConfig {
        width: 12,
        height: 12,
        spp: 16,
        max_bounces: 3,
        adaptive_threshold: 0.0,
        guiding_enabled: false,
        ..RenderConfig::default()
    };
    let out_plain = render_path_cycles(&scene, &bvh, &env, &cfg_plain);
    cfg_plain.guiding_enabled = true;
    cfg_plain.guiding_weight = 0.65;
    let out_guided = render_path_cycles(&scene, &bvh, &env, &cfg_plain);

    assert!(out_guided.beauty.iter().all(|c| c.is_finite() && c.max_elem() >= 0.0));
    let mean_plain: f32 = out_plain.beauty.iter().map(|c| c.luminance()).sum::<f32>() / 144.0;
    let mean_guided: f32 = out_guided.beauty.iter().map(|c| c.luminance()).sum::<f32>() / 144.0;
    assert!(
        (mean_guided - mean_plain).abs() < (mean_plain * 0.45 + 0.05),
        "guided integrator should remain unbiased: plain={mean_plain} guided={mean_guided}"
    );
}

#[test]
fn cycles_sampling_fast_gi_ao_fills_bounces_with_ao_factor() {
    use crate::cpu::env::BakedEnv;
    use crate::ir::{
        CyclesSampling, EnvConfig, EnvPreset, Material, Mesh, OpenPbrParams, Scene, SceneObject,
    };
    use std::sync::Arc;

    let mut scene = Scene::default();
    let mut pbr = OpenPbrParams::default();
    pbr.base_color = [0.8, 0.8, 0.8];
    pbr.specular_roughness = 0.9;
    pbr.recompute_flags();
    scene.materials = vec![Material::from_pbr("diffuse", pbr)];

    let mut mesh = Mesh::default();
    mesh.name = "plane_and_wall".into();
    // Floor + side wall/ceiling so bounce-1 indirect diffuse rays hit surface geometry.
    mesh.positions = vec![
        Vec3::new(-2.0, -2.0, 0.0),
        Vec3::new(2.0, -2.0, 0.0),
        Vec3::new(2.0, 2.0, 0.0),
        Vec3::new(-2.0, 2.0, 0.0),
        Vec3::new(-2.0, 0.6, 0.0),
        Vec3::new(2.0, 0.6, 0.0),
        Vec3::new(2.0, 0.6, 2.0),
        Vec3::new(-2.0, 0.6, 2.0),
    ];
    mesh.indices = vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]];
    mesh.tri_materials = vec![0; 4];
    mesh.ensure_normals();
    mesh.ensure_uvs();
    mesh.ensure_tangents();
    mesh.recompute_bounds();
    scene.meshes.push(Arc::new(mesh));
    scene.objects.push(SceneObject::new(1, "plane", 0));

    scene.camera = Camera {
        pos: Vec3::new(0.0, 0.0, 1.5),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_y_deg: 50.0,
        ..Camera::default()
    };
    let env = BakedEnv::build(&EnvConfig {
        preset: EnvPreset::Solid(Vec3::ONE),
        ..EnvConfig::default()
    });
    let base_sampling = CyclesSampling {
        max_bounces: 2,
        direct_clamp: 0.0,
        indirect_clamp: 0.0,
        diffuse_bounces: 2,
        glossy_bounces: 2,
        transmission_bounces: 2,
        volume_bounces: 0,
        transparent_max_bounces: 4,
        transparent_min_bounces: 0,
        filter_glossy_threshold: 0.0,
        light_sampling_threshold: 0.0,
        ao_bounces: 0,
        ao_factor: 0.0,
        ao_distance: 2.0,
        ao_additive: true,
    };
    scene.cycles_sampling = Some(base_sampling);
    let bvh = SceneBvh::build(&scene, false, 0);
    let cfg = RenderConfig {
        width: 8,
        height: 8,
        spp: 16,
        adaptive_threshold: 0.0,
        ..RenderConfig::default()
    };
    let no_ao = render_path_cycles(&scene, &bvh, &env, &cfg);

    scene.cycles_sampling = Some(CyclesSampling {
        ao_bounces: 1,
        ao_factor: 0.85,
        ao_distance: 2.0,
        ao_additive: true,
        ..base_sampling
    });
    let with_ao = render_path_cycles(&scene, &bvh, &env, &cfg);
    let lum_no: f32 = no_ao.beauty.iter().map(|c| c.luminance()).sum();
    let lum_yes: f32 = with_ao.beauty.iter().map(|c| c.luminance()).sum();
    assert!(
        lum_yes.is_finite() && lum_yes > lum_no,
        "Fast-GI AO must boost diffuse bounce irradiance: no_ao={lum_no}, with_ao={lum_yes}"
    );
}
