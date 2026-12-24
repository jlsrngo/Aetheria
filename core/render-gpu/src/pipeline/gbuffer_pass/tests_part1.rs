use super::*;

#[test]
fn union_find_welds_uv_seams_and_separates_disconnected_components() {
    let mut m1 = uv_sphere(0.4, 8, 12);
    let m2 = uv_sphere(0.15, 6, 8);
    let off = m1.vertices.len() as u32;
    for mut v in m2.vertices {
        v.pos[1] += 0.9;
        m1.vertices.push(v);
    }
    for idx in m2.indices {
        m1.indices.push(idx + off);
    }

    let (ids, count) = compute_connected_component_ids(&m1);
    assert_eq!(
        count, 2,
        "expected 2 welded components (uv seam welded + separate visor)"
    );
    assert_eq!(ids.len(), m1.vertices.len());
    assert_ne!(ids[0], ids[off as usize]);
}

#[test]
fn nprv3_headless_renders_sharp_overlap_outline_without_false_interior_lines() {
    let mut renderer = RigRenderer::new().expect("renderer");
    renderer.set_render_profile(RenderProfile::NprV3);
    let sphere = uv_sphere(0.55, 24, 32);
    renderer.upload_mesh(1, &sphere);

    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.0, 3.0),
        target: Vec3::ZERO,
        fov_deg: 36.0,
        ..Default::default()
    };
    let skin = [0.96, 0.80, 0.68, 1.0];
    let items = vec![
        DrawItem {
            mesh_key: 1,
            object_id: 2,
            model: Mat4::from_translation(Vec3::new(0.0, 0.0, 0.0)),
            base_color: skin,
            shadow_color: derive_cel_shadow(skin),
            kind: DrawKind::Toon,
            ..Default::default()
        },
        DrawItem {
            mesh_key: 1,
            object_id: 3,
            model: Mat4::from_scale_rotation_translation(
                Vec3::splat(0.45),
                glam::Quat::IDENTITY,
                Vec3::new(0.25, 0.0, 0.75),
            ),
            base_color: skin,
            shadow_color: derive_cel_shadow(skin),
            kind: DrawKind::Toon,
            ..Default::default()
        },
    ];

    let rgba = renderer
        .render_frame_rgba(
            256,
            256,
            [0.9, 0.92, 0.95, 1.0],
            Vec3::new(0.4, 0.8, 0.6),
            &cam,
            &items,
        )
        .expect("render nprv3");
    assert_eq!(rgba.len(), 256 * 256 * 4);

    let mut dark_outline_px = 0usize;
    for px in rgba.chunks_exact(4) {
        let luma = (px[0] as u32 + px[1] as u32 + px[2] as u32) / 3;
        if luma < 140 {
            dark_outline_px += 1;
        }
    }
    assert!(
        dark_outline_px > 50,
        "expected crisp 1px G-Buffer silhouette/overlap outlines, got {}",
        dark_outline_px
    );
}

#[test]
fn outline_shader_validates_with_tier1_dilation_up_to_3px() {
    let module = naga::front::wgsl::parse_str(GBUFFER_OUTLINE_WGSL)
        .expect("gbuffer_outline.wgsl must parse cleanly");
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    );
    validator
        .validate(&module)
        .expect("gbuffer_outline.wgsl must pass Naga validation");
    assert!(GBUFFER_OUTLINE_WGSL.contains("clamp(u.params.w, 1.0, 3.0)"));
}

#[test]
fn nprv3_renders_contact_shadow_and_applies_settings() {
    let mut renderer = RigRenderer::new().expect("renderer");
    renderer.set_render_profile(RenderProfile::NprV3);
    let floor = ground_quad(2.0, 2.0);
    renderer.upload_mesh(10, &floor);
    let cam = Camera3D {
        eye: Vec3::new(0.0, 2.5, 2.5),
        target: Vec3::ZERO,
        fov_deg: 40.0,
        ..Default::default()
    };
    let floor_item = DrawItem {
        mesh_key: 10,
        model: Mat4::IDENTITY,
        base_color: [0.9, 0.9, 0.9, 1.0],
        shadow_color: [0.85, 0.85, 0.85, 1.0],
        kind: DrawKind::ToonNoOutline,
        ..Default::default()
    };
    let shadow_item = DrawItem {
        mesh_key: 10,
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(0.6, 1.0, 0.6),
            glam::Quat::IDENTITY,
            Vec3::new(0.0, 0.01, 0.0),
        ),
        base_color: [0.05, 0.05, 0.1, 0.85],
        shadow_color: [0.05, 0.05, 0.1, 0.85],
        kind: DrawKind::ContactShadow,
        ..Default::default()
    };

    let no_shadow = renderer
        .render_frame_rgba(
            128,
            128,
            [0.9, 0.9, 0.9, 1.0],
            Vec3::new(0.0, 1.0, 0.2),
            &cam,
            &[floor_item.clone()],
        )
        .expect("render without shadow");
    let with_shadow = renderer
        .render_frame_rgba(
            128,
            128,
            [0.9, 0.9, 0.9, 1.0],
            Vec3::new(0.0, 1.0, 0.2),
            &cam,
            &[floor_item, shadow_item],
        )
        .expect("render with contact shadow");
    let mid = ((64 * 128) + 64) * 4;
    assert!(
        with_shadow[mid] < no_shadow[mid],
        "ContactShadow must darken center floor pixel in NprV3"
    );
}

#[test]
fn nprv3_shadow_pcf_is_bit_deterministic_across_repeated_renders() {
    let mut renderer = RigRenderer::new().expect("renderer");
    renderer.set_render_profile(RenderProfile::NprV3);
    let sphere = uv_sphere(0.55, 24, 32);
    let floor = ground_quad(3.0, 3.0);
    renderer.upload_mesh(21, &sphere);
    renderer.upload_mesh(22, &floor);

    let cam = Camera3D {
        eye: Vec3::new(0.4, 1.4, 3.2),
        target: Vec3::new(0.0, 0.4, 0.0),
        fov_deg: 36.0,
        ..Default::default()
    };
    let skin = [0.96, 0.80, 0.68, 1.0];
    let items = vec![
        DrawItem {
            mesh_key: 22,
            model: Mat4::IDENTITY,
            base_color: [0.85, 0.88, 0.90, 1.0],
            shadow_color: derive_cel_shadow([0.85, 0.88, 0.90, 1.0]),
            kind: DrawKind::ToonNoOutline,
            ..Default::default()
        },
        DrawItem {
            mesh_key: 21,
            object_id: 2,
            model: Mat4::from_translation(Vec3::new(0.0, 0.65, 0.0)),
            base_color: skin,
            shadow_color: derive_cel_shadow(skin),
            kind: DrawKind::Toon,
            ..Default::default()
        },
        DrawItem {
            mesh_key: 21,
            object_id: 3,
            model: Mat4::from_scale_rotation_translation(
                Vec3::splat(0.48),
                glam::Quat::IDENTITY,
                Vec3::new(0.32, 0.95, 0.45),
            ),
            base_color: [0.35, 0.68, 0.72, 1.0],
            shadow_color: derive_cel_shadow([0.35, 0.68, 0.72, 1.0]),
            kind: DrawKind::Toon,
            ..Default::default()
        },
    ];

    let baseline = renderer
        .render_frame_rgba(
            180,
            320,
            [0.82, 0.88, 0.92, 1.0],
            Vec3::new(0.45, 0.85, 0.55),
            &cam,
            &items,
        )
        .expect("baseline render");
    for i in 1..20 {
        let cur = renderer
            .render_frame_rgba(
                180,
                320,
                [0.82, 0.88, 0.92, 1.0],
                Vec3::new(0.45, 0.85, 0.55),
                &cam,
                &items,
            )
            .expect("repeat render");
        assert_eq!(baseline, cur, "NprV3 render drifted on iteration {}", i);
    }
}

#[test]
fn nprv3_storybook_soft_pack_renders_warm_brown_thin_outline_and_supports_flat_1_band() {
    let npr = crate::render_settings::NprV3Settings {
        outline_width_px: 0.75,
        outline_ink_hex: Some("#2b1910".to_string()),
        shade_steps: 2,
        rim_strength: Some(0.12),
        crease_deg: 55.0,
        albedo_edge_thresh: 0.16,
        ..Default::default()
    };

    let mut renderer = RigRenderer::new().expect("renderer");
    renderer.set_render_profile(RenderProfile::NprV3);
    renderer.set_npr_v3_settings(Some(npr.clone()));

    let sphere = uv_sphere(0.65, 28, 36);
    renderer.upload_mesh(31, &sphere);

    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.0, 3.0),
        target: Vec3::ZERO,
        fov_deg: 36.0,
        ..Default::default()
    };
    let dress_main = crate::schema::parse_hex_rgba("#49a494", [0.29, 0.64, 0.58, 1.0]);
    let dress_shade = crate::schema::parse_hex_rgba("#306661", [0.19, 0.40, 0.38, 1.0]);
    let item = DrawItem {
        mesh_key: 31,
        object_id: 2,
        model: Mat4::IDENTITY,
        base_color: dress_main,
        shadow_color: dress_shade,
        kind: DrawKind::Toon,
        ..Default::default()
    };

    let w = 512u32;
    let h = 512u32;
    let bg = [0.97, 0.96, 0.94, 1.0];
    let rgba = renderer
        .render_frame_rgba(w, h, bg, Vec3::new(0.4, 0.8, 0.6), &cam, &[item.clone()])
        .expect("render storybook_soft sphere");

    let target_ink = crate::oklab::srgb_u8_to_oklab([0x2b, 0x19, 0x10]);
    let mut min_y = h;
    let mut max_y = 0u32;
    let mut ink_deltas = Vec::new();
    let mut row_ink_counts: Vec<u32> = Vec::new();

    for y in 0..h {
        let mut row_ink = 0u32;
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            let r = rgba[idx];
            let g = rgba[idx + 1];
            let b = rgba[idx + 2];
            if r < 230 || g < 230 || b < 230 {
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
            let luma = (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000;
            if luma < 75 {
                let lab = crate::oklab::srgb_u8_to_oklab([r, g, b]);
                let dl = lab.l - target_ink.l;
                let da = lab.a - target_ink.a;
                let db = lab.b - target_ink.b;
                let de = (dl * dl + da * da + db * db).sqrt() * 100.0;
                ink_deltas.push(de);
                row_ink += 1;
            }
        }
        if row_ink > 0 {
            row_ink_counts.push(row_ink);
        }
    }

    let obj_height = max_y.saturating_sub(min_y).max(1) as f32;
    assert!(
        ink_deltas.len() > 200,
        "expected continuous silhouette outline pixels, got {}",
        ink_deltas.len()
    );
    let mean_de: f32 = ink_deltas.iter().sum::<f32>() / ink_deltas.len() as f32;
    assert!(
        mean_de <= 10.0,
        "outline ink OKLab dE*100 vs #2b1910 must be <= 10.0, got {:.2}",
        mean_de
    );

    let mid_y_start = min_y + (obj_height * 0.25) as u32;
    let mid_y_end = max_y - (obj_height * 0.25) as u32;
    let mut edge_widths = Vec::new();
    for y in mid_y_start..mid_y_end {
        let mut row_ink = 0u32;
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            let luma = (rgba[idx] as u32 * 299
                + rgba[idx + 1] as u32 * 587
                + rgba[idx + 2] as u32 * 114)
                / 1000;
            if luma < 75 {
                row_ink += 1;
            }
        }
        if row_ink >= 2 {
            edge_widths.push(row_ink as f32 / 2.0);
        }
    }
    edge_widths.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median_w = edge_widths[edge_widths.len() / 2];
    let width_frac = median_w / obj_height;
    assert!(
        (0.001..=0.004).contains(&width_frac),
        "expected thin outline width frac in [0.001, 0.004] (median_w={median_w:.2}, obj_h={obj_height:.1}), got {width_frac:.5}"
    );

    let mut flat_npr = npr.clone();
    flat_npr.shade_steps = 1;
    flat_npr.rim_strength = Some(0.0);
    renderer.set_npr_v3_settings(Some(flat_npr));
    let side_light = Vec3::new(0.85, 0.35, 0.15);
    let rgba_2band_side = {
        renderer.set_npr_v3_settings(Some(npr.clone()));
        renderer
            .render_frame_rgba(w, h, bg, side_light, &cam, &[item.clone()])
            .expect("render 2-band side-lit sphere")
    };
    let mut flat_npr_side = npr;
    flat_npr_side.shade_steps = 1;
    flat_npr_side.rim_strength = Some(0.0);
    renderer.set_npr_v3_settings(Some(flat_npr_side));
    let rgba_flat = renderer
        .render_frame_rgba(w, h, bg, side_light, &cam, &[item])
        .expect("render flat 1-band sphere");

    let lit_idx = (((h / 2 - 20) * w + (w / 2 + 85)) * 4) as usize;
    let shd_idx = (((h / 2 + 20) * w + (w / 2 - 105)) * 4) as usize;
    let luma_at = |buf: &[u8], i: usize| -> i32 {
        ((buf[i] as i32) * 299 + (buf[i + 1] as i32) * 587 + (buf[i + 2] as i32) * 114) / 1000
    };
    let diff_2band =
        (luma_at(&rgba_2band_side, lit_idx) - luma_at(&rgba_2band_side, shd_idx)).abs();
    let diff_1band = (luma_at(&rgba_flat, lit_idx) - luma_at(&rgba_flat, shd_idx)).abs();
    assert!(
        diff_2band > 15,
        "2-band sphere must show lit/shadow separation, got diff={diff_2band}"
    );
    assert!(
        diff_1band <= 3,
        "1-band flat sphere must have uniform interior fill, got diff={diff_1band}"
    );
}

#[test]
fn nprv3_extra_lights_ssao_bloom_dof_pcss_and_agx_affect_render() {
    use crate::schema::{GpuExtraLight, GpuLightKind, NprV3Settings};
    let mut renderer = RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(RenderProfile::NprV3);
    let sphere = uv_sphere(0.72, 32, 48);
    renderer.upload_mesh(81, &sphere);

    let mut base_npr = NprV3Settings::default();
    base_npr.outline_ink_hex = Some("#2b1910".to_string());
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.15, 2.4),
        target: Vec3::new(0.0, 0.0, 0.0),
        up: Vec3::Y,
        fov_deg: 36.0,
        ..Default::default()
    };
    let item = DrawItem {
        mesh_key: 81,
        model: Mat4::IDENTITY,
        base_color: [0.35, 0.65, 0.85, 1.0],
        shadow_color: [0.16, 0.25, 0.42, 1.0],
        kind: DrawKind::Toon,
        ..Default::default()
    };
    let bg = [0.10, 0.12, 0.16, 1.0];
    let sun = Vec3::new(0.3, 0.8, 0.4);

    renderer.set_npr_v3_settings(Some(base_npr.clone()));
    let rgba_base = renderer
        .render_frame_rgba(256, 256, bg, sun, &cam, &[item.clone()])
        .expect("base NprV3 render");

    let mut fx_npr = base_npr;
    fx_npr.extra_lights = vec![
        GpuExtraLight {
            kind: GpuLightKind::Point,
            position: [-0.9, 0.3, 1.1],
            direction: [0.0, -1.0, 0.0],
            color: [1.0, 0.35, 0.10],
            intensity: 2.2,
            range: 6.0,
            spot_inner_cos: 0.92,
            spot_outer_cos: 0.78,
            ..Default::default()
        },
        GpuExtraLight {
            kind: GpuLightKind::Spot,
            position: [0.9, 0.8, 1.2],
            direction: [-0.6, -0.5, -0.7],
            color: [0.25, 0.90, 1.0],
            intensity: 2.0,
            range: 7.0,
            spot_inner_cos: 0.94,
            spot_outer_cos: 0.72,
            ..Default::default()
        },
    ];
    fx_npr.ibl_sky_tint = [0.65, 0.78, 1.0];
    fx_npr.ibl_intensity = 0.6;
    fx_npr.ssao_strength = 0.8;
    fx_npr.bloom_strength = 0.45;
    fx_npr.dof_strength = 0.5;
    fx_npr.dof_focus_z = 0.08;
    fx_npr.dof_aperture = 0.04;
    fx_npr.pcss_softness = 1.5;
    fx_npr.agx_tonemap = true;

    renderer.set_npr_v3_settings(Some(fx_npr));
    let rgba_fx = renderer
        .render_frame_rgba(256, 256, bg, sun, &cam, &[item])
        .expect("lookdev+postfx NprV3 render");

    assert_eq!(rgba_base.len(), rgba_fx.len());
    let mean_abs_diff: f32 = rgba_base
        .iter()
        .zip(rgba_fx.iter())
        .map(|(&a, &b)| (a as i32 - b as i32).abs() as f32)
        .sum::<f32>()
        / rgba_base.len() as f32;
    assert!(
        mean_abs_diff > 2.0,
        "lookdev/multi-light/postfx settings must visibly alter output vs default (mean_abs_diff={mean_abs_diff:.3})"
    );
}

#[test]
fn kmot_ren19_gaussian_splat_overlay_paints_centre_and_removes_cleanly() {
    use crate::pipeline::gsplat::SplatData;
    let mut renderer = RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(RenderProfile::NprV3);
    renderer.upload_mesh(94, &uv_sphere(0.5, 24, 32));
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.1, 2.6),
        target: Vec3::new(0.0, 0.0, 0.0),
        up: Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let item = DrawItem {
        mesh_key: 94,
        model: Mat4::IDENTITY,
        base_color: [0.35, 0.45, 0.7, 1.0],
        shadow_color: [0.15, 0.2, 0.35, 1.0],
        kind: DrawKind::Toon,
        ..Default::default()
    };
    let bg = [0.08, 0.09, 0.12, 1.0];
    let sun = Vec3::new(0.3, 0.8, 0.4);
    let base = renderer.render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()]).unwrap();

    let splat = SplatData::new([0.0, 0.0, 0.55], [0.12, 0.12, 0.12], [1.0, 0.05, 0.05, 1.0]);
    renderer.upload_splats(7, &[splat]).unwrap();
    assert_eq!(renderer.splat_count(7), 1);
    let with = renderer.render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()]).unwrap();
    let centre = (64 * 128 + 64) * 4;
    let (r0, b0) = (base[centre] as i32, base[centre + 2] as i32);
    let (r1, b1) = (with[centre] as i32, with[centre + 2] as i32);
    assert!(
        r1 - b1 > r0 - b0 + 25,
        "red splat must paint the centre red (before R-B={} after={})",
        r0 - b0,
        r1 - b1
    );

    renderer.remove_splats(7);
    assert_eq!(renderer.splat_count(7), 0);
    let restored = renderer.render_frame_rgba(128, 128, bg, sun, &cam, &[item]).unwrap();
    assert_eq!(restored, base, "removing splats must restore the baseline frame");
}

#[test]
fn kmot_ren19_curves_and_point_cloud_paint_over_frame() {
    use crate::pipeline::curves::polyline_segments;
    let mut renderer = RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(RenderProfile::NprV3);
    renderer.upload_mesh(95, &uv_sphere(0.5, 24, 32));
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.1, 2.6),
        target: Vec3::new(0.0, 0.0, 0.0),
        up: Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let item = DrawItem {
        mesh_key: 95,
        model: Mat4::IDENTITY,
        base_color: [0.35, 0.45, 0.7, 1.0],
        shadow_color: [0.15, 0.2, 0.35, 1.0],
        kind: DrawKind::Toon,
        ..Default::default()
    };
    let bg = [0.08, 0.09, 0.12, 1.0];
    let sun = Vec3::new(0.3, 0.8, 0.4);
    let base = renderer.render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()]).unwrap();

    let strands = vec![vec![[-0.45, 0.0, 0.62], [0.0, 0.0, 0.62], [0.45, 0.0, 0.62]]];
    let radii = vec![vec![0.045, 0.045, 0.045]];
    let segs = polyline_segments(&strands, &radii, [0.1, 1.0, 0.2, 1.0]);
    assert_eq!(segs.len(), 2);
    renderer.upload_curves(11, &segs).unwrap();
    assert_eq!(renderer.curve_count(11), 2);
    let with_curve = renderer.render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()]).unwrap();
    assert_ne!(with_curve, base, "curve pass must alter the frame");
    let centre = (64 * 128 + 64) * 4;
    let green_gain = (with_curve[centre + 1] as i32 - with_curve[centre] as i32)
        - (base[centre + 1] as i32 - base[centre] as i32);
    assert!(green_gain > 15, "curve must green the centre (gain={green_gain})");

    renderer.remove_curves(11);
    renderer
        .upload_point_cloud(12, &[[0.55, 0.45, 0.4], [0.62, 0.5, 0.4]], 0.05, [0.2, 0.3, 1.0, 1.0])
        .unwrap();
    assert_eq!(renderer.splat_count(12), 2);
    let with_pts = renderer.render_frame_rgba(128, 128, bg, sun, &cam, &[item]).unwrap();
    assert_ne!(with_pts, base, "point cloud must alter the frame");
}

#[test]
fn kgp1_gp_strokes_paint_over_frame_and_remove_cleanly() {
    use crate::pipeline::gp_strokes::{gp_stroke_segments, GpPointInput};
    let mut renderer = RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(RenderProfile::NprV3);
    renderer.upload_mesh(96, &uv_sphere(0.5, 24, 32));
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.1, 2.6),
        target: Vec3::new(0.0, 0.0, 0.0),
        up: Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let item = DrawItem {
        mesh_key: 96,
        model: Mat4::IDENTITY,
        base_color: [0.35, 0.45, 0.7, 1.0],
        shadow_color: [0.15, 0.2, 0.35, 1.0],
        kind: DrawKind::Toon,
        ..Default::default()
    };
    let bg = [0.08, 0.09, 0.12, 1.0];
    let sun = Vec3::new(0.3, 0.8, 0.4);
    let base = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();

    let packed_hard = (255i32) << 18;
    let mk = |x: f32| {
        let mut p = GpPointInput::new([x, 0.0, 0.62], 0.09, [0.1, 1.0, 0.2, 1.0]);
        p.packed = packed_hard;
        p
    };
    let pts = vec![mk(-0.45), mk(0.0), mk(0.45)];
    let segs = gp_stroke_segments(&pts, false, 0);
    assert_eq!(segs.len(), 2);
    renderer.upload_gp_strokes(21, &segs).unwrap();
    assert_eq!(renderer.gp_stroke_count(21), 2);
    let with_gp = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    assert_ne!(with_gp, base, "GP stroke pass must alter the frame");
    let centre = (64 * 128 + 64) * 4;
    let green_gain = (with_gp[centre + 1] as i32 - with_gp[centre] as i32)
        - (base[centre + 1] as i32 - base[centre] as i32);
    assert!(green_gain > 15, "GP stroke must green the centre (gain={green_gain})");

    renderer.remove_gp_strokes(21);
    assert_eq!(renderer.gp_stroke_count(21), 0);
    let restored = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item])
        .unwrap();
    assert_eq!(restored, base, "removing GP strokes must restore the baseline frame");
}

#[test]
fn kgp2_gp_dots_and_squares_masks_paint_centre() {
    use crate::pipeline::gp_strokes::{
        gp_dot_segments, GpPointInput, GP_STROKE_ALIGNMENT_FIXED,
    };
    let mut renderer = RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(RenderProfile::NprV3);
    renderer.upload_mesh(97, &uv_sphere(0.5, 24, 32));
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.1, 2.6),
        target: Vec3::new(0.0, 0.0, 0.0),
        up: Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let item = DrawItem {
        mesh_key: 97,
        model: Mat4::IDENTITY,
        base_color: [0.35, 0.45, 0.7, 1.0],
        shadow_color: [0.15, 0.2, 0.35, 1.0],
        kind: DrawKind::Toon,
        ..Default::default()
    };
    let bg = [0.08, 0.09, 0.12, 1.0];
    let sun = Vec3::new(0.3, 0.8, 0.4);
    let base = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();

    let mut p = GpPointInput::new([0.0, 0.0, 0.62], 0.18, [0.1, 1.0, 0.2, 1.0]);
    p.packed = (255 << 18) | (255 << 9) | 255;
    let centre = (64 * 128 + 64) * 4;
    let diag = (76 * 128 + 76) * 4;
    let green_gain = |rgba: &[u8], idx: usize| {
        (rgba[idx + 1] as i32 - rgba[idx] as i32)
            - (base[idx + 1] as i32 - base[idx] as i32)
    };

    let dots = gp_dot_segments(&[p], false, GP_STROKE_ALIGNMENT_FIXED, false);
    renderer.upload_gp_strokes(22, &dots).unwrap();
    let with_dot = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    assert!(green_gain(&with_dot, centre) > 15, "dot must paint the centre");
    let far_diag = (88 * 128 + 88) * 4;
    assert_eq!(
        with_dot[far_diag..far_diag + 4],
        base[far_diag..far_diag + 4],
        "dot circle must not reach the far diagonal"
    );

    let squares = gp_dot_segments(&[p], false, GP_STROKE_ALIGNMENT_FIXED, true);
    renderer.upload_gp_strokes(22, &squares).unwrap();
    let with_square = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    assert!(green_gain(&with_square, centre) > 15, "square must paint the centre");
    assert!(
        green_gain(&with_square, diag) > 15,
        "square must paint the diagonal (gain={})",
        green_gain(&with_square, diag)
    );

    renderer.remove_gp_strokes(22);
    let restored = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item])
        .unwrap();
    assert_eq!(restored, base, "removing GP dots must restore the baseline");
}

#[test]
fn kgp7_gp_holdout_erases_gp_behind_it() {
    use crate::pipeline::gp_strokes::{
        gp_stroke_segments, GpPointInput, GP_STROKE_HOLDOUT,
    };
    let mut renderer = RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(RenderProfile::NprV3);
    renderer.upload_mesh(98, &uv_sphere(0.5, 24, 32));
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.1, 2.6),
        target: Vec3::new(0.0, 0.0, 0.0),
        up: Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let item = DrawItem {
        mesh_key: 98,
        model: Mat4::IDENTITY,
        base_color: [0.35, 0.45, 0.7, 1.0],
        shadow_color: [0.15, 0.2, 0.35, 1.0],
        kind: DrawKind::Toon,
        ..Default::default()
    };
    let bg = [0.08, 0.09, 0.12, 1.0];
    let sun = Vec3::new(0.3, 0.8, 0.4);
    let base = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    let centre = (64 * 128 + 64) * 4;
    let green_gain = |rgba: &[u8]| {
        (rgba[centre + 1] as i32 - rgba[centre] as i32)
            - (base[centre + 1] as i32 - base[centre] as i32)
    };

    let mk = |x: f32, y: f32, t: f32| {
        let mut p = GpPointInput::new([x, y, 0.62], t, [0.1, 1.0, 0.2, 1.0]);
        p.packed = (255 << 18) | (255 << 9) | 255;
        p
    };
    let normal = gp_stroke_segments(
        &[mk(-0.45, 0.0, 0.09), mk(0.0, 0.0, 0.09), mk(0.45, 0.0, 0.09)],
        false,
        0,
    );
    renderer.upload_gp_strokes(31, &normal).unwrap();
    let with_gp = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    assert!(green_gain(&with_gp) > 15, "normal stroke paints centre");

    let holdout = gp_stroke_segments(
        &[mk(0.0, -0.45, 0.3), mk(0.0, 0.45, 0.3)],
        false,
        GP_STROKE_HOLDOUT,
    );
    renderer.upload_gp_strokes(32, &holdout).unwrap();
    assert_eq!(renderer.gp_stroke_count(32), 1);
    let held = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    assert_eq!(
        held[centre..centre + 4],
        base[centre..centre + 4],
        "holdout must erase GP at the centre back to baseline"
    );
    assert_ne!(held, with_gp, "holdout must change the GP-painted frame");

    renderer.remove_gp_strokes(31);
    let holdout_only = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item])
        .unwrap();
    assert_eq!(holdout_only, base, "holdout alone must not paint over the scene");
}

#[test]
fn kgp4_gp_depth_merge_occludes_behind_sphere() {
    use crate::pipeline::gp_strokes::{
        gp_stroke_segments, GpPointInput, GP_STROKE_ORDER3D,
    };
    let mut renderer = RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(RenderProfile::NprV3);
    renderer.upload_mesh(99, &uv_sphere(0.5, 24, 32));
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.1, 2.6),
        target: Vec3::new(0.0, 0.0, 0.0),
        up: Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let item = DrawItem {
        mesh_key: 99,
        model: Mat4::IDENTITY,
        base_color: [0.35, 0.45, 0.7, 1.0],
        shadow_color: [0.15, 0.2, 0.35, 1.0],
        kind: DrawKind::Toon,
        ..Default::default()
    };
    let bg = [0.08, 0.09, 0.12, 1.0];
    let sun = Vec3::new(0.3, 0.8, 0.4);
    let base = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    let centre = (64 * 128 + 64) * 4;
    let green_gain = |rgba: &[u8]| {
        (rgba[centre + 1] as i32 - rgba[centre] as i32)
            - (base[centre + 1] as i32 - base[centre] as i32)
    };
    let mk = |z: f32| {
        let mut p = GpPointInput::new([0.0, 0.0, z], 0.09, [0.1, 1.0, 0.2, 1.0]);
        p.packed = (255 << 18) | (255 << 9) | 255;
        p
    };
    let horizontal = |z: f32, flags: u32| {
        let mut a = mk(z);
        a.co[0] = -0.45;
        let mut b = mk(z);
        b.co[0] = 0.45;
        gp_stroke_segments(&[a, b], false, flags)
    };

    renderer.upload_gp_strokes(41, &horizontal(-0.62, 0)).unwrap();
    let over = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    assert!(green_gain(&over) > 15, "2D mode paints over the sphere");

    renderer
        .upload_gp_strokes(41, &horizontal(-0.62, GP_STROKE_ORDER3D))
        .unwrap();
    let occluded = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    assert_eq!(
        occluded[centre..centre + 4],
        base[centre..centre + 4],
        "3D mode behind the sphere must be occluded to baseline"
    );

    renderer
        .upload_gp_strokes(41, &horizontal(0.62, GP_STROKE_ORDER3D))
        .unwrap();
    let front = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    assert!(green_gain(&front) > 15, "3D mode in front paints");
}

#[test]
fn kgp3_gp_lighting_front_point_brightens_lit_stroke() {
    use crate::pipeline::gp_strokes::{
        gp_stroke_segments, GpLight, GpPointInput, GP_STROKE_USE_LIGHTS,
    };
    let mut renderer = RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(RenderProfile::NprV3);
    renderer.upload_mesh(100, &uv_sphere(0.5, 24, 32));
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.1, 2.6),
        target: Vec3::new(0.0, 0.0, 0.0),
        up: Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let item = DrawItem {
        mesh_key: 100,
        model: Mat4::IDENTITY,
        base_color: [0.35, 0.45, 0.7, 1.0],
        shadow_color: [0.15, 0.2, 0.35, 1.0],
        kind: DrawKind::Toon,
        ..Default::default()
    };
    let bg = [0.08, 0.09, 0.12, 1.0];
    let sun = Vec3::new(0.3, 0.8, 0.4);
    let base = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    let centre = (64 * 128 + 64) * 4;
    let luma = |rgba: &[u8]| {
        rgba[centre + 1] as i32
    };
    let mk = |x: f32| {
        let mut p = GpPointInput::new([x, 0.0, 0.62], 0.09, [0.2, 0.9, 0.3, 1.0]);
        p.packed = (255 << 18) | (255 << 9) | 255;
        p
    };
    let pts = vec![mk(-0.45), mk(0.45)];

    renderer
        .upload_gp_strokes(51, &gp_stroke_segments(&pts, false, 0))
        .unwrap();
    let unlit_no_pool = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    renderer.set_gp_lights(&[GpLight::point([0.0, 0.0, 2.0], [1.0; 3], 400.0)]);
    let unlit_with_pool = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    assert_eq!(unlit_with_pool, unlit_no_pool, "unlit strokes ignore the pool");

    renderer
        .upload_gp_strokes(51, &gp_stroke_segments(&pts, false, GP_STROKE_USE_LIGHTS))
        .unwrap();
    renderer.set_gp_lights(&[
        GpLight::ambient([0.25, 0.25, 0.25]),
        GpLight::point([0.0, 0.0, 2.0], [1.0; 3], 400.0),
    ]);
    let front = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    renderer.set_gp_lights(&[
        GpLight::ambient([0.25, 0.25, 0.25]),
        GpLight::point([0.0, 0.0, -2.0], [1.0; 3], 400.0),
    ]);
    let back = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    assert!(
        luma(&front) > luma(&back) + 20,
        "front-lit stroke must beat back-lit (front={} back={})",
        luma(&front),
        luma(&back)
    );
    assert!(luma(&front) > luma(&base), "lit stroke paints the centre");
}

#[test]
fn kgp5_gp_fill_annulus_paints_ring_not_centre() {
    use crate::pipeline::gp_strokes::gp_fill_vertex_soup;
    let mut renderer = RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(RenderProfile::NprV3);
    renderer.upload_mesh(101, &uv_sphere(0.5, 24, 32));
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.1, 2.6),
        target: Vec3::new(0.0, 0.0, 0.0),
        up: Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let item = DrawItem {
        mesh_key: 101,
        model: Mat4::IDENTITY,
        base_color: [0.35, 0.45, 0.7, 1.0],
        shadow_color: [0.15, 0.2, 0.35, 1.0],
        kind: DrawKind::Toon,
        ..Default::default()
    };
    let bg = [0.08, 0.09, 0.12, 1.0];
    let sun = Vec3::new(0.3, 0.8, 0.4);
    let base = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();

    let o = 0.3f32;
    let i = 0.15f32;
    let z = 0.62f32;
    let verts: Vec<[f32; 3]> = vec![
        [-o, -o, z], [o, -o, z], [o, o, z], [-o, o, z],
        [-i, -i, z], [i, -i, z], [i, i, z], [-i, i, z],
    ];
    let tris: Vec<[u32; 3]> = vec![
        [0, 1, 5], [0, 5, 4],
        [1, 2, 6], [1, 6, 5],
        [2, 3, 7], [2, 7, 6],
        [3, 0, 4], [3, 4, 7],
    ];
    let soup = gp_fill_vertex_soup(&verts, &tris, [1.0, 0.1, 0.1, 1.0], 0);
    assert_eq!(soup.len(), 24);
    renderer.upload_gp_fills(61, &soup).unwrap();
    assert_eq!(renderer.gp_fill_count(61), 24);
    let filled = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    let centre = (64 * 128 + 64) * 4;
    assert_eq!(
        filled[centre..centre + 4],
        base[centre..centre + 4],
        "hole centre must stay at baseline"
    );
    let ring = (64 * 128 + 85) * 4;
    let red_gain = (filled[ring] as i32 - filled[ring + 2] as i32)
        - (base[ring] as i32 - base[ring + 2] as i32);
    assert!(red_gain > 15, "annulus ring must paint red (gain={red_gain})");

    renderer.remove_gp_fills(61);
    let restored = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item])
        .unwrap();
    assert_eq!(restored, base, "removing fills must restore the baseline");
}

#[test]
fn kgp28_gp_supersample_covers_thin_diagonal() {
    use crate::pipeline::gp_strokes::{gp_stroke_segments, GpPointInput};
    let mut renderer = RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(RenderProfile::NprV3);
    renderer.upload_mesh(102, &uv_sphere(0.5, 24, 32));
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.1, 2.6),
        target: Vec3::new(0.0, 0.0, 0.0),
        up: Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let item = DrawItem {
        mesh_key: 102,
        model: Mat4::IDENTITY,
        base_color: [0.35, 0.45, 0.7, 1.0],
        shadow_color: [0.15, 0.2, 0.35, 1.0],
        kind: DrawKind::Toon,
        ..Default::default()
    };
    let bg = [0.08, 0.09, 0.12, 1.0];
    let sun = Vec3::new(0.3, 0.8, 0.4);
    let base = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();

    let mk = |x: f32, y: f32| {
        let mut p = GpPointInput::new([x, y, 0.62], 0.01, [0.1, 1.0, 0.2, 1.0]);
        p.packed = (255 << 18) | (255 << 9) | 255;
        p
    };
    let segs = gp_stroke_segments(&[mk(-0.45, -0.45), mk(0.45, 0.45)], false, 0);
    renderer.upload_gp_strokes(71, &segs).unwrap();
    let with_gp = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item])
        .unwrap();
    let mut covered = 0u32;
    for k in [-32i32, -16, 0, 16, 32] {
        let row = (66 - k).clamp(0, 127) as usize;
        let col = (64 + k).clamp(0, 127) as usize;
        let idx = (row * 128 + col) * 4;
        let gain = (with_gp[idx + 1] as i32 - with_gp[idx] as i32)
            - (base[idx + 1] as i32 - base[idx] as i32);
        if gain > 8 {
            covered += 1;
        }
    }
    assert!(
        covered >= 4,
        "supersampled thin diagonal must cover >=4/5 probes (covered={covered})"
    );
}

#[test]
fn kgp6_gp_layer_blend_modes_composite_per_layer() {
    use crate::pipeline::gp_strokes::{
        gp_stroke_segments, GpBlendMode, GpPointInput,
    };
    let mut renderer = RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(RenderProfile::NprV3);
    renderer.upload_mesh(103, &uv_sphere(0.5, 24, 32));
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.1, 2.6),
        target: Vec3::new(0.0, 0.0, 0.0),
        up: Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let item = DrawItem {
        mesh_key: 103,
        model: Mat4::IDENTITY,
        base_color: [0.35, 0.45, 0.7, 1.0],
        shadow_color: [0.15, 0.2, 0.35, 1.0],
        kind: DrawKind::Toon,
        ..Default::default()
    };
    let bg = [0.08, 0.09, 0.12, 1.0];
    let sun = Vec3::new(0.3, 0.8, 0.4);
    let base = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    let centre = (64 * 128 + 64) * 4;
    let mk = |x: f32, color: [f32; 4]| {
        let mut p = GpPointInput::new([x, 0.0, 0.62], 0.12, color);
        p.packed = (255 << 18) | (255 << 9) | 255;
        p
    };
    let green = gp_stroke_segments(
        &[mk(-0.45, [0.1, 1.0, 0.2, 1.0]), mk(0.45, [0.1, 1.0, 0.2, 1.0])],
        false,
        0,
    );

    renderer.upload_gp_layer(81, &green, &[], GpBlendMode::Normal).unwrap();
    let normal = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    let normal_gain = normal[centre + 1] as i32 - base[centre + 1] as i32;
    assert!(normal_gain > 20, "normal blend paints green (gain={normal_gain})");

    renderer.upload_gp_layer(81, &green, &[], GpBlendMode::Multiply).unwrap();
    let multiplied = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    assert!(
        multiplied[centre] as i32 + 20 < base[centre] as i32,
        "multiply must darken red ({} vs base {})",
        multiplied[centre],
        base[centre]
    );

    renderer.upload_gp_layer(81, &green, &[], GpBlendMode::Subtract).unwrap();
    let subtracted = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    assert!(
        subtracted[centre + 1] as i32 + 10 < base[centre + 1] as i32,
        "subtract must darken green ({} vs base {})",
        subtracted[centre + 1],
        base[centre + 1]
    );

    renderer.upload_gp_layer(81, &green, &[], GpBlendMode::Divide).unwrap();
    let divided = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();
    assert!(
        divided[centre] as i32 > base[centre] as i32 + 30,
        "divide must blow out red ({} vs base {})",
        divided[centre],
        base[centre]
    );
}

#[test]
fn kgp6_gp_layer_mask_clips_to_mask_alpha() {
    use crate::pipeline::gp_strokes::{
        gp_stroke_segments, GpBlendMode, GpPointInput,
    };
    let mut renderer = RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(RenderProfile::NprV3);
    renderer.upload_mesh(104, &uv_sphere(0.5, 24, 32));
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.1, 2.6),
        target: Vec3::new(0.0, 0.0, 0.0),
        up: Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let item = DrawItem {
        mesh_key: 104,
        model: Mat4::IDENTITY,
        base_color: [0.35, 0.45, 0.7, 1.0],
        shadow_color: [0.15, 0.2, 0.35, 1.0],
        kind: DrawKind::Toon,
        ..Default::default()
    };
    let bg = [0.08, 0.09, 0.12, 1.0];
    let sun = Vec3::new(0.3, 0.8, 0.4);
    let base = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();

    let mk = |x: f32, y: f32, t: f32, color: [f32; 4]| {
        let mut p = GpPointInput::new([x, y, 0.62], t, color);
        p.packed = (255 << 18) | (255 << 9) | 255;
        p
    };
    let green = gp_stroke_segments(
        &[
            mk(0.0, -0.45, 0.12, [0.1, 1.0, 0.2, 1.0]),
            mk(0.0, 0.45, 0.12, [0.1, 1.0, 0.2, 1.0]),
        ],
        false,
        0,
    );
    let mask_src = gp_stroke_segments(
        &[
            mk(-0.45, 0.0, 0.2, [1.0; 4]),
            mk(0.45, 0.0, 0.2, [1.0; 4]),
        ],
        false,
        0,
    );
    renderer.upload_gp_mask_source(83, &mask_src, &[]).unwrap();
    renderer
        .upload_gp_layer_masked(82, &green, &[], GpBlendMode::Normal, Some((83, false)))
        .unwrap();
    let masked = renderer
        .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
        .unwrap();

    let centre = (64 * 128 + 64) * 4;
    let top = (24 * 128 + 64) * 4;
    let green_gain = |rgba: &[u8], idx: usize| {
        (rgba[idx + 1] as i32 - rgba[idx] as i32)
            - (base[idx + 1] as i32 - base[idx] as i32)
    };
    assert!(
        green_gain(&masked, centre) > 20,
        "masked layer visible inside mask band (gain={} centre={:?} top={:?} base_top={:?})",
        green_gain(&masked, centre),
        &masked[centre..centre + 4],
        &masked[top..top + 4],
        &base[top..top + 4]
    );
    assert_eq!(
        masked[top..top + 4],
        base[top..top + 4],
        "masked layer clipped outside the mask band"
    );
}

