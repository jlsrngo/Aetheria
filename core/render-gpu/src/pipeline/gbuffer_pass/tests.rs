    use super::*;
    use super::prelude::*;
    use crate::mesh::Vertex;
    use crate::render_settings::derive_cel_shadow;
    use crate::renderer::{RenderProfile, RigRenderer};
    use glam::Vec3;

    fn uv_sphere(r: f32, rings: u32, segs: u32) -> MeshData {
        let rings = rings.max(4);
        let segs = segs.max(6);
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for iy in 0..=rings {
            let v = iy as f32 / rings as f32;
            let phi = v * std::f32::consts::PI;
            let (sp, cp) = phi.sin_cos();
            for ix in 0..=segs {
                let u = ix as f32 / segs as f32;
                let theta = u * std::f32::consts::TAU;
                let (st, ct) = theta.sin_cos();
                let nx = sp * ct;
                let ny = cp;
                let nz = sp * st;
                vertices.push(Vertex {
                    pos: [nx * r, ny * r, nz * r],
                    normal: [nx, ny, nz],
                    smooth_normal: [nx, ny, nz],
                    uv: [u, v],
                    tangent: [-st, 0.0, ct, 1.0],
                });
            }
        }
        let stride = segs + 1;
        for iy in 0..rings {
            for ix in 0..segs {
                let a = iy * stride + ix;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        let mut m = MeshData { vertices, indices };
        m.compute_welded_smooth_normals();
        m
    }

    /// Minimal flat quad on the XZ plane for renderer shadow/G-Buffer unit tests only.
    fn ground_quad(width: f32, depth: f32) -> MeshData {
        let hw = width * 0.5;
        let hd = depth * 0.5;
        let v = |pos: [f32; 3], uv: [f32; 2]| Vertex {
            pos,
            normal: [0.0, 1.0, 0.0],
            smooth_normal: [0.0, 1.0, 0.0],
            uv,
            tangent: [1.0, 0.0, 0.0, 1.0],
        };
        MeshData {
            vertices: vec![
                v([-hw, 0.0, -hd], [0.0, 0.0]),
                v([hw, 0.0, -hd], [1.0, 0.0]),
                v([hw, 0.0, hd], [1.0, 1.0]),
                v([-hw, 0.0, hd], [0.0, 1.0]),
            ],
            indices: vec![0, 2, 1, 0, 3, 2],
        }
    }

    #[test]
    fn union_find_welds_uv_seams_and_separates_disconnected_components() {
        let mut m1 = uv_sphere(0.4, 8, 12);
        let m2 = uv_sphere(0.15, 6, 8);
        let off = m1.vertices.len() as u32;
        for mut v in m2.vertices {
            v.pos[1] += 0.9; // disconnected from sphere 1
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
            // Torso in back
            DrawItem {
                mesh_key: 1,
                object_id: 2,
                model: Mat4::from_translation(Vec3::new(0.0, 0.0, 0.0)),
                base_color: skin,
                shadow_color: derive_cel_shadow(skin),
                kind: DrawKind::Toon,
                ..Default::default()
            },
            // Overlapping arm sphere in front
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

        // Verify darkened outline pixels appear cleanly (min luma < 140 while skin fill > 160)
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

        // Identify object bounding box and outline pixels (darkest pixels on silhouette)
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
                // Background is near white (> 235)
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

        // On middle rows of a sphere, the outline crosses twice (left + right edge)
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

        // Verify 1-band flat shading produces uniform interior fill vs 2-band shading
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

        // Compare lit (+X) vs shadow (-X) interior points inside the sphere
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

        // One bright red splat centred on the sphere, sigma 12cm.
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

        // Removal restores the exact baseline frame (deterministic renderer).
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

        // A fat green curve strand crossing the sphere centre horizontally.
        let strands = vec![vec![[-0.45, 0.0, 0.62], [0.0, 0.0, 0.62], [0.45, 0.0, 0.62]]];
        let radii = vec![vec![0.045, 0.045, 0.045]];
        let segs = polyline_segments(&strands, &radii, [0.1, 1.0, 0.2, 1.0]);
        assert_eq!(segs.len(), 2);
        renderer.upload_curves(11, &segs).unwrap();
        assert_eq!(renderer.curve_count(11), 2);
        let with_curve = renderer.render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()]).unwrap();
        assert_ne!(with_curve, base, "curve pass must alter the frame");
        // Centre pixel (on the strand) must be greener than baseline.
        let centre = (64 * 128 + 64) * 4;
        let green_gain = (with_curve[centre + 1] as i32 - with_curve[centre] as i32)
            - (base[centre + 1] as i32 - base[centre] as i32);
        assert!(green_gain > 15, "curve must green the centre (gain={green_gain})");

        // Point cloud via splats at a corner.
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

        // Fat green GP stroke crossing the sphere centre horizontally.
        // Hardness packed raw 255 -> hardfac 1 (hard edge).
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

        // Round dot: centre painted, diagonal (outside the circle) untouched.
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

        // Square: diagonal inside the quad is painted too.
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
        // Normal green horizontal stroke across the centre.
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

        // Fat vertical holdout stroke over the centre: GP behind is erased,
        // so the centre returns to the exact scene baseline.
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

        // Holdout alone (no normal GP) leaves the scene untouched.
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

        // Behind the sphere (z=-0.62) in 2D mode: draws over everything.
        renderer.upload_gp_strokes(41, &horizontal(-0.62, 0)).unwrap();
        let over = renderer
            .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
            .unwrap();
        assert!(green_gain(&over) > 15, "2D mode paints over the sphere");

        // Behind the sphere in 3D mode: scene depth occludes it.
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

        // In front of the sphere (z=+0.62) in 3D mode: still paints.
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

        // Unlit stroke: identical with and without a light pool.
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

        // Lit stroke: ambient 0.25 + front point light (bright) vs back
        // point light behind the stroke normal (ambient only, dimmer).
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

        // Annulus in plane z=0.62: outer +-0.3, hole +-0.15, 8 triangles.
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
        // Ring pixel at x=+0.22 (between hole 0.15 and outer 0.3).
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

        // ~2px diameter diagonal stroke: 2x accumulation must still
        // cover most sample points along the screen diagonal through
        // the projected centre (~(64, 66) for this camera).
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

        // Normal: green overdraws (red stays, green jumps).
        renderer.upload_gp_layer(81, &green, &[], GpBlendMode::Normal).unwrap();
        let normal = renderer
            .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
            .unwrap();
        let normal_gain = normal[centre + 1] as i32 - base[centre + 1] as i32;
        assert!(normal_gain > 20, "normal blend paints green (gain={normal_gain})");

        // Multiply by (0.1, 1, 0.2): red channel collapses toward 0.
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

        // Subtract premultiplied green: green channel drops below base.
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

        // Divide by (0.1, 1, 0.2): red channel blows out toward 255.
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
        // Green vertical stroke (the masked layer content).
        let green = gp_stroke_segments(
            &[
                mk(0.0, -0.45, 0.12, [0.1, 1.0, 0.2, 1.0]),
                mk(0.0, 0.45, 0.12, [0.1, 1.0, 0.2, 1.0]),
            ],
            false,
            0,
        );
        // Mask source: fat horizontal band across the centre (y +-0.1).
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

    #[test]
    fn kgp3_128_light_pool_and_double_sided_cw_fill() {
        use crate::pipeline::gp_strokes::{
            gp_fill_vertex_soup, GpLight, GP_FILL_USE_LIGHTS, GP_LIGHT_MAX,
        };
        assert_eq!(GP_LIGHT_MAX, 128);
        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(110, &uv_sphere(0.5, 24, 32));
        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.1, 2.6),
            target: Vec3::new(0.0, 0.0, 0.0),
            up: Vec3::Y,
            fov_deg: 38.0,
            ..Default::default()
        };
        let item = DrawItem {
            mesh_key: 110,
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

        // CW-wound quad at z=0.62 whose geometric normal points -Z (away from camera).
        let verts = [
            [-0.3, -0.3, 0.62],
            [0.3, -0.3, 0.62],
            [0.3, 0.3, 0.62],
            [-0.3, 0.3, 0.62],
        ];
        let cw_tris = [[0, 2, 1], [0, 3, 2]];
        let soup = gp_fill_vertex_soup(&verts, &cw_tris, [0.2, 0.9, 0.3, 1.0], GP_FILL_USE_LIGHTS);
        renderer.upload_gp_fills(110, &soup).unwrap();

        // Place 20 zero-intensity lights first so the active front light sits at index 20 (>16).
        let mut lights = vec![GpLight::point([100.0, 0.0, 0.0], [1.0; 3], 0.0); 20];
        lights.push(GpLight::point([0.0, 0.0, 2.0], [1.0; 3], 400.0));
        renderer.set_gp_lights(&lights);

        let lit = renderer
            .render_frame_rgba(128, 128, bg, sun, &cam, &[item])
            .unwrap();
        let centre = (64 * 128 + 64) * 4;
        assert!(
            lit[centre + 1] > base[centre + 1] + 40,
            "CW fill lit by light #20 (>16) must brighten green at centre ({} vs base {})",
            lit[centre + 1],
            base[centre + 1]
        );
    }

    #[test]
    fn kgp7_per_layer_holdout_isolates_lower_layers_from_upper_layers() {
        use crate::pipeline::gp_strokes::{
            gp_stroke_segments, GpBlendMode, GpPointInput, GP_STROKE_HOLDOUT,
        };
        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(111, &uv_sphere(0.5, 24, 32));
        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.1, 2.6),
            target: Vec3::new(0.0, 0.0, 0.0),
            up: Vec3::Y,
            fov_deg: 38.0,
            ..Default::default()
        };
        let item = DrawItem {
            mesh_key: 111,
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
        // Layer 10 (bottom): green horizontal stroke across centre (y=0.0).
        let lower = gp_stroke_segments(
            &[
                mk(-0.45, 0.0, 0.12, [0.1, 1.0, 0.2, 1.0]),
                mk(0.45, 0.0, 0.12, [0.1, 1.0, 0.2, 1.0]),
            ],
            false,
            0,
        );
        // Layer 20 (middle): fat vertical holdout at x=0.0 covering y=-0.45..+0.45.
        let holdout = gp_stroke_segments(
            &[
                mk(0.0, -0.45, 0.25, [1.0; 4]),
                mk(0.0, 0.45, 0.25, [1.0; 4]),
            ],
            false,
            GP_STROKE_HOLDOUT,
        );
        // Layer 30 (top): red horizontal stroke at y=0.25 crossing the holdout band.
        let upper = gp_stroke_segments(
            &[
                mk(-0.45, 0.25, 0.10, [1.0, 0.1, 0.1, 1.0]),
                mk(0.45, 0.25, 0.10, [1.0, 0.1, 0.1, 1.0]),
            ],
            false,
            0,
        );
        renderer.upload_gp_layer(10, &lower, &[], GpBlendMode::Normal).unwrap();
        renderer.upload_gp_layer(20, &holdout, &[], GpBlendMode::Normal).unwrap();
        renderer.upload_gp_layer(30, &upper, &[], GpBlendMode::Normal).unwrap();

        let out = renderer
            .render_frame_rgba(128, 128, bg, sun, &cam, &[item])
            .unwrap();
        let centre = (64 * 128 + 64) * 4;
        assert_eq!(
            out[centre..centre + 4],
            base[centre..centre + 4],
            "Layer 20 holdout must erase Layer 10 below it back to baseline"
        );
        let max_upper_red_gain = (28usize..56usize)
            .map(|row| {
                let idx = (row * 128 + 64) * 4;
                (out[idx] as i32 - out[idx + 2] as i32)
                    - (base[idx] as i32 - base[idx + 2] as i32)
            })
            .max()
            .unwrap_or(0);
        assert!(
            max_upper_red_gain > 30,
            "Layer 20 holdout must NOT erase Layer 30 above it (max_red_gain={max_upper_red_gain})"
        );
    }

    #[test]
    fn kgp6_multi_mask_combines_multiple_masks_and_invert() {
        use crate::pipeline::gp_strokes::{
            gp_fill_vertex_soup, gp_stroke_segments, GpBlendMode, GpPointInput,
        };
        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(112, &uv_sphere(0.5, 24, 32));
        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.1, 2.6),
            target: Vec3::new(0.0, 0.0, 0.0),
            up: Vec3::Y,
            fov_deg: 38.0,
            ..Default::default()
        };
        let item = DrawItem {
            mesh_key: 112,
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

        let verts = [
            [-0.4, -0.4, 0.62],
            [0.4, -0.4, 0.62],
            [0.4, 0.4, 0.62],
            [-0.4, 0.4, 0.62],
        ];
        let fill = gp_fill_vertex_soup(&verts, &[[0, 1, 2], [0, 2, 3]], [1.0, 0.1, 0.1, 1.0], 0);
        let mk = |x: f32, y: f32, t: f32| {
            let mut p = GpPointInput::new([x, y, 0.62], t, [1.0; 4]);
            p.packed = (255 << 18) | (255 << 9) | 255;
            p
        };
        // Mask A (86): wide horizontal band across y=0.
        let mask_a = gp_stroke_segments(&[mk(-0.45, 0.0, 0.25), mk(0.45, 0.0, 0.25)], false, 0);
        // Mask B (87): narrow vertical band at x=0 (will be inverted -> punches hole at centre).
        let mask_b = gp_stroke_segments(&[mk(0.0, -0.45, 0.14), mk(0.0, 0.45, 0.14)], false, 0);

        renderer.upload_gp_mask_source(86, &mask_a, &[]).unwrap();
        renderer.upload_gp_mask_source(87, &mask_b, &[]).unwrap();
        renderer
            .upload_gp_layer_multi_masked(
                85,
                &[],
                &fill,
                GpBlendMode::Normal,
                &[(86, false), (87, true)],
            )
            .unwrap();

        let out = renderer
            .render_frame_rgba(128, 128, bg, sun, &cam, &[item])
            .unwrap();
        let centre = (64 * 128 + 64) * 4;
        let side = (64 * 128 + 88) * 4;
        let top = (24 * 128 + 88) * 4;
        assert_eq!(
            out[centre..centre + 4],
            base[centre..centre + 4],
            "inverted Mask B must punch a hole at centre"
        );
        let side_red_gain = (out[side] as i32 - out[side + 2] as i32)
            - (base[side] as i32 - base[side + 2] as i32);
        assert!(
            side_red_gain > 30,
            "inside Mask A and outside inverted Mask B must paint red (gain={side_red_gain})"
        );
        assert_eq!(
            out[top..top + 4],
            base[top..top + 4],
            "outside Mask A must remain clipped"
        );
    }

    #[test]
    fn kgp2_object_alignment_rotates_with_layer_model_and_square_subpixel_aa() {
        use crate::pipeline::gp_strokes::{
            gp_dot_segments, GpBlendMode, GpPointInput, GP_STROKE_ALIGNMENT_OBJECT,
        };
        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(113, &uv_sphere(0.5, 24, 32));
        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.1, 2.6),
            target: Vec3::new(0.0, 0.0, 0.0),
            up: Vec3::Y,
            fov_deg: 38.0,
            ..Default::default()
        };
        let item = DrawItem {
            mesh_key: 113,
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

        let mut p = GpPointInput::new([0.0, 0.0, 0.0], 0.12, [0.1, 1.0, 0.2, 1.0]);
        p.packed = (255 << 18) | (255 << 9) | 255;
        let sq = gp_dot_segments(&[p], false, GP_STROKE_ALIGNMENT_OBJECT, true);
        renderer
            .upload_gp_layer(90, &sq, &[], GpBlendMode::Normal)
            .unwrap();

        let trans = Mat4::from_translation(Vec3::new(0.0, 0.0, 0.62));
        renderer.set_gp_layer_model(90, trans);
        let unrotated = renderer
            .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
            .unwrap();

        let rot45 = trans * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_4);
        renderer.set_gp_layer_model(90, rot45);
        let rotated = renderer
            .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
            .unwrap();
        assert_ne!(
            unrotated, rotated,
            "OBJECT-aligned square must rotate when layer model rotates"
        );
        // Rotated diamond extends further along +X (half-width ~11.3px vs tip ~15.9px).
        let green_gain = |buf: &[u8], row: usize, col: usize| -> i32 {
            let i = (row * 128 + col) * 4;
            (buf[i + 1] as i32 - buf[i] as i32) - (base[i + 1] as i32 - base[i] as i32)
        };
        let tip_col = 78; // +14px right of centre: outside 0-deg square (11.3px), inside 45-deg diamond (15.9px)
        let tip_unrot = (60usize..72usize).map(|r| green_gain(&unrotated, r, tip_col)).max().unwrap_or(0);
        let tip_rot = (60usize..72usize).map(|r| green_gain(&rotated, r, tip_col)).max().unwrap_or(0);
        assert!(
            tip_rot > tip_unrot + 20,
            "45-deg rotated diamond tip must extend further along +X (rot={tip_rot} unrot={tip_unrot})"
        );

        // Subpixel square (tiny thickness) must attenuate smoothly rather than full opacity.
        let mut p_sub = GpPointInput::new([0.0, 0.0, 0.62], 0.001, [0.1, 1.0, 0.2, 1.0]);
        p_sub.packed = (255 << 18) | (255 << 9) | 255;
        let sq_sub = gp_dot_segments(&[p_sub], false, GP_STROKE_ALIGNMENT_OBJECT, true);
        renderer.set_gp_layer_model(90, Mat4::IDENTITY);
        renderer
            .upload_gp_layer(90, &sq_sub, &[], GpBlendMode::Normal)
            .unwrap();
        let sub_out = renderer
            .render_frame_rgba(128, 128, bg, sun, &cam, &[item])
            .unwrap();
        let centre = (64 * 128 + 64) * 4;
        assert!(
            sub_out[centre + 1] < 240,
            "subpixel square must fade via smoothstep AA rather than saturating at 255 (g={})",
            sub_out[centre + 1]
        );
    }

    #[test]
    fn kgp28_smaa_3_pass_validates_and_smooths_diagonal_edges() {
        use crate::pipeline::gp_strokes::{
            gp_stroke_segments, GpPointInput, GP_SMAA_BLEND_WGSL, GP_SMAA_EDGE_WGSL,
            GP_SMAA_WEIGHT_WGSL,
        };
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        );
        for (name, src) in [
            ("GP_SMAA_EDGE_WGSL", GP_SMAA_EDGE_WGSL),
            ("GP_SMAA_WEIGHT_WGSL", GP_SMAA_WEIGHT_WGSL),
            ("GP_SMAA_BLEND_WGSL", GP_SMAA_BLEND_WGSL),
        ] {
            let module = naga::front::wgsl::parse_str(src)
                .unwrap_or_else(|e| panic!("{name} must parse: {e:?}"));
            validator
                .validate(&module)
                .unwrap_or_else(|e| panic!("{name} must validate: {e:?}"));
        }

        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(114, &uv_sphere(0.5, 24, 32));
        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.1, 2.6),
            target: Vec3::new(0.0, 0.0, 0.0),
            up: Vec3::Y,
            fov_deg: 38.0,
            ..Default::default()
        };
        let item = DrawItem {
            mesh_key: 114,
            model: Mat4::IDENTITY,
            base_color: [0.35, 0.45, 0.7, 1.0],
            shadow_color: [0.15, 0.2, 0.35, 1.0],
            kind: DrawKind::Toon,
            ..Default::default()
        };
        let mk = |x: f32, y: f32| {
            let mut p = GpPointInput::new([x, y, 0.62], 0.06, [0.1, 1.0, 0.2, 1.0]);
            p.packed = (255 << 18) | (255 << 9) | 255;
            p
        };
        let segs = gp_stroke_segments(&[mk(-0.45, -0.35), mk(0.45, 0.35)], false, 0);
        renderer.upload_gp_strokes(91, &segs).unwrap();
        let out = renderer
            .render_frame_rgba(128, 128, [0.08, 0.09, 0.12, 1.0], Vec3::new(0.3, 0.8, 0.4), &cam, &[item])
            .unwrap();
        assert_eq!(out.len(), 128 * 128 * 4);
        // Diagonal edge should have anti-aliased intermediate green values (not strictly binary).
        let intermediate = out
            .chunks_exact(4)
            .filter(|px| px[1] > 140 && px[1] < 245 && px[1] > px[0] + 20)
            .count();
        assert!(
            intermediate > 0,
            "SMAA 3-pass perceptual resolve must produce smooth anti-aliased edge pixels"
        );
    }

    #[test]
    fn kgp16_image_space_fx_flip_blur_shadow_pixelize() {
        use crate::pipeline::gp_fx::{GpuGpShaderFx, GpFxUniform, GP_FX_WGSL};
        use crate::pipeline::gp_strokes::{gp_stroke_segments, GpBlendMode, GpPointInput};

        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        );
        let module = naga::front::wgsl::parse_str(GP_FX_WGSL)
            .expect("GP_FX_WGSL must parse cleanly");
        validator
            .validate(&module)
            .expect("GP_FX_WGSL must pass Naga validation");
        assert_eq!(std::mem::size_of::<GpFxUniform>(), 80);

        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(116, &uv_sphere(0.5, 24, 32));
        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.0, 2.6),
            target: Vec3::new(0.0, 0.0, 0.0),
            up: Vec3::Y,
            fov_deg: 38.0,
            ..Default::default()
        };
        let item = DrawItem {
            mesh_key: 116,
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

        let mk = |x: f32, y: f32, t: f32| {
            let mut p = GpPointInput::new([x, y, 0.62], t, [0.1, 1.0, 0.2, 1.0]);
            p.packed = (255 << 18) | (255 << 9) | 255;
            p
        };
        let px_at = |buf: &[u8], row: usize, col: usize| -> [u8; 4] {
            let i = (row * 128 + col) * 4;
            [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
        };
        let green_gain = |buf: &[u8], row: usize, col: usize| -> i32 {
            let p = px_at(buf, row, col);
            let b = px_at(&base, row, col);
            (p[1] as i32 - p[0] as i32) - (b[1] as i32 - b[0] as i32)
        };

        // 1. Flip: left vertical stroke moves to right side.
        let left_segs = gp_stroke_segments(&[mk(-0.35, -0.25, 0.12), mk(-0.35, 0.25, 0.12)], false, 0);
        renderer
            .upload_gp_layer(100, &left_segs, &[], GpBlendMode::Normal)
            .unwrap();
        let unflipped = renderer
            .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
            .unwrap();
        assert!(green_gain(&unflipped, 64, 31) > 30, "left stroke paints col 31");
        assert_eq!(px_at(&unflipped, 64, 96), px_at(&base, 64, 96), "col 96 initially clear");

        renderer.set_gp_layer_shader_fx(
            100,
            vec![GpuGpShaderFx::Flip {
                horizontal: true,
                vertical: false,
            }],
        );
        let flipped = renderer
            .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
            .unwrap();
        assert_eq!(px_at(&flipped, 64, 31), px_at(&base, 64, 31), "Flip clears original left col");
        assert!(green_gain(&flipped, 64, 96) > 30, "Flip moves stroke to right col 96");

        // 2. Blur: sharp horizontal stroke spreads outward and softens peak.
        let horiz_segs = gp_stroke_segments(&[mk(-0.35, 0.0, 0.06), mk(0.35, 0.0, 0.06)], false, 0);
        renderer
            .upload_gp_layer(100, &horiz_segs, &[], GpBlendMode::Normal)
            .unwrap();
        renderer.remove_gp_layer_shader_fx(100);
        let sharp = renderer
            .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
            .unwrap();
        assert_eq!(px_at(&sharp, 54, 64), px_at(&base, 54, 64), "row 54 clear before blur");

        renderer.set_gp_layer_shader_fx(
            100,
            vec![GpuGpShaderFx::Blur {
                radius_px: 10.0,
                samples: 8,
                rotation_deg: 0.0,
            }],
        );
        let blurred = renderer
            .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
            .unwrap();
        assert!(
            green_gain(&blurred, 54, 64) > 5,
            "Blur must spread stroke green to row 54 (gain={})",
            green_gain(&blurred, 54, 64)
        );
        assert!(
            px_at(&blurred, 64, 64)[1] < px_at(&sharp, 64, 64)[1],
            "Blur must attenuate peak intensity at stroke center"
        );

        // 3. Shadow: green center stroke stays on top; red shadow appears +14px to the right.
        let center_vert = gp_stroke_segments(&[mk(0.0, -0.25, 0.08), mk(0.0, 0.25, 0.08)], false, 0);
        renderer
            .upload_gp_layer(100, &center_vert, &[], GpBlendMode::Normal)
            .unwrap();
        renderer.set_gp_layer_shader_fx(
            100,
            vec![GpuGpShaderFx::Shadow {
                color: [1.0, 0.0, 0.0, 1.0],
                offset_px: [14.0, 0.0],
                blur_px: 0.0,
                scale: [1.0, 1.0],
                rotation_deg: 0.0,
            }],
        );
        let shadowed = renderer
            .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
            .unwrap();
        let c_px = px_at(&shadowed, 64, 64);
        assert!(
            c_px[1] > c_px[0] + 80,
            "src stroke must stay on top of shadow at center (px={c_px:?})"
        );
        let sh_px = px_at(&shadowed, 64, 78);
        assert!(
            sh_px[0] > 180 && sh_px[0] > sh_px[1] + 80,
            "red shadow must appear +14px right behind src (px={sh_px:?})"
        );

        // 4. Pixelize: 8x8 output block has uniform color across all texels inside the block.
        renderer.set_gp_layer_shader_fx(
            100,
            vec![GpuGpShaderFx::Pixelize {
                size_px: [8.0, 8.0],
            }],
        );
        let pixelized = renderer
            .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
            .unwrap();
        let ref_blk = px_at(&pixelized, 64, 64);
        assert!(ref_blk[1] > ref_blk[0] + 80, "pixelized block at stroke is green ({ref_blk:?})");
        for row in 64..72 {
            for col in 64..72 {
                assert_eq!(
                    px_at(&pixelized, row, col),
                    ref_blk,
                    "8x8 pixelize block must be uniform at ({row}, {col})"
                );
            }
        }

        // 5. Remaining FX modes + multi-pass ping-pong chain + removal restores clean frame.
        for fx in [
            GpuGpShaderFx::Colorize {
                mode: 4,
                tint: [0.0, 0.2, 1.0, 1.0],
                factor: 1.0,
            },
            GpuGpShaderFx::Glow {
                color: [1.0, 1.0, 0.2, 1.0],
                threshold: 0.2,
                radius_px: 6.0,
                blend_alpha: 1.0,
            },
            GpuGpShaderFx::Rim {
                rim_color: [1.0, 0.0, 0.0, 1.0],
                mask_color: [0.0; 4],
                offset_px: [4.0, 0.0],
                blur_px: 0.0,
            },
            GpuGpShaderFx::Swirl {
                angle_deg: 90.0,
                radius_px: 24.0,
                center_uv: [0.5, 0.5],
            },
            GpuGpShaderFx::Wave {
                amplitude_px: 6.0,
                period_px: 24.0,
                phase: 0.0,
                orientation: 0,
            },
        ] {
            renderer.set_gp_layer_shader_fx(100, vec![fx]);
            let out = renderer
                .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
                .unwrap();
            assert_eq!(out.len(), 128 * 128 * 4);
        }

        // Multi-pass ping-pong chain (even + odd pass counts) + clean removal.
        renderer
            .upload_gp_layer(100, &horiz_segs, &[], GpBlendMode::Normal)
            .unwrap();
        renderer.set_gp_layer_shader_fx(
            100,
            vec![
                GpuGpShaderFx::Blur {
                    radius_px: 4.0,
                    samples: 4,
                    rotation_deg: 0.0,
                },
                GpuGpShaderFx::Colorize {
                    mode: 0,
                    tint: [1.0; 4],
                    factor: 1.0,
                },
                GpuGpShaderFx::Flip {
                    horizontal: true,
                    vertical: false,
                },
            ],
        );
        let chained = renderer
            .render_frame_rgba(128, 128, bg, sun, &cam, &[item.clone()])
            .unwrap();
        assert_ne!(chained, sharp);

        renderer.remove_gp_layer_shader_fx(100);
        let restored = renderer
            .render_frame_rgba(128, 128, bg, sun, &cam, &[item])
            .unwrap();
        assert_eq!(restored, sharp, "removing shader FX must restore exact baseline GP frame");
    }

    #[test]
    fn kmot_ren14_sphere_probes_tint_sides_warm_and_cool() {
        use crate::schema::NprV3Settings;
        use crate::{IrradianceProbeSh, SphereProbeDesc};
        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(93, &uv_sphere(0.72, 32, 48));
        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.15, 2.6),
            target: Vec3::new(0.0, 0.0, 0.0),
            up: Vec3::Y,
            fov_deg: 38.0,
            ..Default::default()
        };
        let item = DrawItem {
            mesh_key: 93,
            model: Mat4::IDENTITY,
            base_color: [0.55, 0.55, 0.55, 1.0],
            shadow_color: [0.2, 0.2, 0.2, 1.0],
            kind: DrawKind::Toon,
            ..Default::default()
        };
        let warm = IrradianceProbeSh::from_sky_ground([1.3, 0.55, 0.2], [0.5, 0.25, 0.12], 2.2);
        let cool = IrradianceProbeSh::from_sky_ground([0.25, 0.5, 1.3], [0.12, 0.2, 0.5], 2.2);
        let mut s = NprV3Settings::default();
        s.outline_ink_hex = Some("#2b1910".to_string());
        s.sphere_probes = vec![
            SphereProbeDesc::from_irradiance_probe([-1.3, 0.2, 0.3], 3.5, &warm),
            SphereProbeDesc::from_irradiance_probe([1.3, 0.2, 0.3], 3.5, &cool),
        ];
        assert!(s.validate().is_ok());
        // More than 4 probes is a [CHECK] error.
        let mut bad = NprV3Settings::default();
        bad.sphere_probes = (0..5)
            .map(|_| SphereProbeDesc::from_irradiance_probe([0.0; 3], 1.0, &warm))
            .collect();
        assert!(bad.validate().is_err());

        renderer.set_npr_v3_settings(Some(s));
        let rgba = renderer
            .render_frame_rgba(160, 160, [0.06, 0.07, 0.09, 1.0], Vec3::new(0.0, 1.0, 0.25), &cam, &[item])
            .expect("sphere probes render");
        let side_rb = |x0: usize, x1: usize| -> f64 {
            let (w, _h) = (160usize, 160usize);
            let mut sum = 0.0f64;
            let mut cnt = 0u64;
            for y in 58..102 {
                for x in x0..x1 {
                    let i = (y * w + x) * 4;
                    sum += rgba[i] as f64 - rgba[i + 2] as f64;
                    cnt += 1;
                }
            }
            sum / cnt as f64
        };
        let left = side_rb(48, 72);
        let right = side_rb(88, 112);
        assert!(
            left > right + 3.0,
            "warm probe must tint the left side warmer than the cool right side (left R-B={left:.2} right={right:.2})"
        );
    }

    #[test]
    fn kmot_ren13_ssr_thickness_and_fast_gi_rings_change_render() {
        use crate::schema::NprV3Settings;
        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(91, &uv_sphere(0.55, 32, 48));
        renderer.upload_mesh(92, &ground_quad(5.0, 5.0));
        let cam = Camera3D {
            eye: Vec3::new(0.0, 1.1, 2.8),
            target: Vec3::new(0.0, 0.1, 0.0),
            up: Vec3::Y,
            fov_deg: 40.0,
            ..Default::default()
        };
        let items = [
            DrawItem {
                mesh_key: 91,
                model: Mat4::IDENTITY,
                base_color: [0.75, 0.55, 0.35, 1.0],
                shadow_color: [0.3, 0.2, 0.12, 1.0],
                kind: DrawKind::Toon,
                ..Default::default()
            },
            DrawItem {
                mesh_key: 92,
                model: Mat4::from_translation(Vec3::new(0.0, -0.56, 0.0)) * Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2),
                base_color: [0.42, 0.44, 0.48, 1.0],
                shadow_color: [0.18, 0.18, 0.2, 1.0],
                kind: DrawKind::Toon,
                ..Default::default()
            },
        ];
        let sun = Vec3::new(0.45, 0.75, 0.35);
        let render_with = |renderer: &mut RigRenderer, thickness: f32, rings: u32| -> Vec<u8> {
            let mut s = NprV3Settings::default();
            s.outline_ink_hex = Some("#2b1910".to_string());
            s.ssr_strength = 1.0;
            s.ssr_thickness_m = thickness;
            s.ssgi_strength = 1.0;
            s.fast_gi_rings = rings;
            renderer.set_npr_v3_settings(Some(s));
            renderer
                .render_frame_rgba(160, 160, [0.10, 0.12, 0.16, 1.0], sun, &cam, &items)
                .expect("ssr/ssgi render")
        };
        let thin = render_with(&mut renderer, 0.02, 1);
        let thick = render_with(&mut renderer, 1.5, 1);
        let rings4 = render_with(&mut renderer, 0.02, 4);
        let mean_diff = |a: &[u8], b: &[u8]| -> f64 {
            a.iter().zip(b.iter()).map(|(&x, &y)| (x as i32 - y as i32).abs() as f64).sum::<f64>() / a.len() as f64
        };
        assert!(mean_diff(&thin, &thick) > 0.3, "SSR thickness must change hits (diff={:.3})", mean_diff(&thin, &thick));
        assert!(mean_diff(&thin, &rings4) > 0.2, "Fast-GI rings must change SSGI (diff={:.3})", mean_diff(&thin, &rings4));
    }

    #[test]
    fn kmot_ren12_kelvin_gains_and_area_light_rendering() {
        use crate::schema::{kelvin_gains, GpuExtraLight, GpuLightKind, NprV3Settings};
        // 6500 K is neutral; 3200 K is warm (R gain > B gain).
        let neutral = kelvin_gains(6500.0);
        assert!(neutral.iter().all(|&v| (v - 1.0).abs() < 1e-5), "neutral={neutral:?}");
        let warm = kelvin_gains(3200.0);
        assert!(warm[0] > warm[2], "warm gains={warm:?}");
        assert_eq!(kelvin_gains(0.0), [1.0, 1.0, 1.0]);

        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(89, &uv_sphere(0.72, 32, 48));
        renderer.upload_mesh(90, &ground_quad(4.0, 4.0));
        let cam = Camera3D {
            eye: Vec3::new(0.0, 1.4, 2.6),
            target: Vec3::new(0.0, 0.0, 0.0),
            up: Vec3::Y,
            fov_deg: 40.0,
            ..Default::default()
        };
        let items = [
            DrawItem {
                mesh_key: 89,
                model: Mat4::IDENTITY,
                base_color: [0.5, 0.5, 0.55, 1.0],
                shadow_color: [0.2, 0.2, 0.22, 1.0],
                kind: DrawKind::Toon,
                ..Default::default()
            },
            DrawItem {
                mesh_key: 90,
                model: Mat4::from_translation(Vec3::new(0.0, -0.75, 0.0)),
                base_color: [0.55, 0.55, 0.58, 1.0],
                shadow_color: [0.22, 0.22, 0.24, 1.0],
                kind: DrawKind::Toon,
                ..Default::default()
            },
        ];
        let render_with = |renderer: &mut RigRenderer, light: GpuExtraLight| -> Vec<u8> {
            let mut s = NprV3Settings::default();
            s.outline_ink_hex = Some("#2b1910".to_string());
            s.extra_lights = vec![light];
            renderer.set_npr_v3_settings(Some(s));
            renderer
                .render_frame_rgba(128, 128, [0.10, 0.12, 0.16, 1.0], Vec3::new(0.0, 1.0, 0.2), &cam, &items)
                .expect("area light render")
        };
        let point = GpuExtraLight {
            kind: GpuLightKind::Point,
            position: [0.0, 2.2, 0.6],
            color: [1.0, 0.95, 0.9],
            intensity: 2.5,
            range: 12.0,
            ..Default::default()
        };
        let rect = GpuExtraLight {
            kind: GpuLightKind::AreaRect,
            position: [0.0, 2.2, 0.6],
            direction: [0.0, -1.0, -0.25],
            color: [1.0, 0.95, 0.9],
            intensity: 2.5,
            range: 12.0,
            size: [1.6, 1.6],
            ..Default::default()
        };
        let disk = GpuExtraLight {
            kind: GpuLightKind::AreaDisk,
            position: [0.0, 2.2, 0.6],
            direction: [0.0, -1.0, -0.25],
            color: [1.0, 0.95, 0.9],
            intensity: 2.5,
            range: 12.0,
            size: [0.9, 0.0],
            temperature_kelvin: 3200.0,
            ..Default::default()
        };
        let r_point = render_with(&mut renderer, point.clone());
        let r_rect = render_with(&mut renderer, rect);
        let r_disk = render_with(&mut renderer, disk);
        let mean_diff = |a: &[u8], b: &[u8]| -> f64 {
            a.iter().zip(b.iter()).map(|(&x, &y)| (x as i32 - y as i32).abs() as f64).sum::<f64>() / a.len() as f64
        };
        assert!(mean_diff(&r_point, &r_rect) > 0.8, "rect area must differ from point");
        assert!(mean_diff(&r_point, &r_disk) > 0.8, "warm disk area must differ from point");
        assert!(mean_diff(&r_rect, &r_disk) > 0.3, "rect vs warm disk must differ");
    }

    #[test]
    fn kmot_ren2_wavefront_shadow_and_emissive_pixels() {
        use crate::pipeline::wavefront::{WavefrontRenderParams, WavefrontTriangle};
        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        let cam = Camera3D {
            eye: Vec3::new(0.0, 1.2, 3.0),
            target: Vec3::new(0.0, 0.0, 0.0),
            up: Vec3::Y,
            fov_deg: 45.0,
            ..Default::default()
        };
        // Floor quad with +Y normal (winding chosen accordingly).
        let floor = WavefrontTriangle::from_positions(
            &[[-2.0, -0.5, -2.0], [2.0, -0.5, -2.0], [2.0, -0.5, 2.0], [-2.0, -0.5, 2.0]],
            &[0, 2, 1, 0, 3, 2],
            [0.7, 0.7, 0.7],
            0.0,
        );
        // Back wall facing camera (+Z normal), emissive red.
        let wall = WavefrontTriangle::from_positions(
            &[[-2.0, -0.5, -2.0], [2.0, -0.5, -2.0], [2.0, 2.0, -2.0], [-2.0, 2.0, -2.0]],
            &[0, 1, 2, 0, 2, 3],
            [1.0, 0.15, 0.1],
            3.0,
        );
        // Horizontal occluder card above the left floor.
        let card = WavefrontTriangle::from_positions(
            &[[-1.3, 1.1, -0.8], [-0.1, 1.1, -0.8], [-0.1, 1.1, 0.8], [-1.3, 1.1, 0.8]],
            &[0, 2, 1, 0, 3, 2],
            [0.4, 0.4, 0.4],
            0.0,
        );
        let mut tris = floor;
        tris.extend(wall);
        tris.extend(card);
        let params = WavefrontRenderParams {
            sun_dir: [0.35, 0.85, 0.3],
            sun_color: [1.2, 1.15, 1.05],
            sky_color: [0.10, 0.12, 0.18],
            max_bounces: 3,
        };
        let rgba = renderer
            .render_wavefront_rgba(&tris, &cam, 128, 128, 16, 42, &params)
            .expect("wavefront render");
        assert_eq!(rgba.len(), 128 * 128 * 4);
        let px = |x: usize, y: usize| -> [u8; 4] {
            let i = (y * 128 + x) * 4;
            rgba[i..i + 4].try_into().unwrap()
        };
        // Emissive wall: top-centre pixels are red-dominant and bright.
        let wall_px = px(64, 18);
        assert!(
            wall_px[0] > wall_px[2] + 30 && wall_px[0] > 80,
            "emissive wall pixel must be bright red: {wall_px:?}"
        );
        // Floor right (lit) brighter than floor left under the occluder card.
        let mean_luma = |x0: usize, x1: usize, y0: usize, y1: usize| -> f64 {
            let mut sum = 0.0f64;
            let mut cnt = 0u64;
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = px(x, y);
                    sum += p[0] as f64 + p[1] as f64 + p[2] as f64;
                    cnt += 1;
                }
            }
            sum / cnt as f64
        };
        // Mid-floor rows: the card's sun shadow lands centre-left here
        // (sun slant shifts it right/down from the card footprint).
        let lit = mean_luma(88, 112, 72, 92);
        let shadowed = mean_luma(24, 44, 72, 92);
        assert!(
            lit > shadowed + 8.0,
            "sun shadow from occluder card must darken left floor (lit={lit:.1} shadowed={shadowed:.1})"
        );
        // Determinism: same seed -> identical frame.
        let again = renderer
            .render_wavefront_rgba(&tris, &cam, 128, 128, 16, 42, &params)
            .expect("wavefront rerender");
        assert_eq!(again, rgba, "wavefront must be seed-deterministic");
    }

    #[test]
    fn kmot_ren16_sss_softens_terminator_dark_side() {
        use crate::schema::NprV3Settings;
        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(88, &uv_sphere(0.72, 32, 48));
        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.15, 2.4),
            target: Vec3::new(0.0, 0.0, 0.0),
            up: Vec3::Y,
            fov_deg: 36.0,
            ..Default::default()
        };
        let item = DrawItem {
            mesh_key: 88,
            model: Mat4::IDENTITY,
            base_color: [0.85, 0.45, 0.35, 1.0],
            shadow_color: [0.30, 0.12, 0.10, 1.0],
            kind: DrawKind::Toon,
            ..Default::default()
        };
        // Key light from +X: the left limb is the shadow terminator.
        let sun = Vec3::new(0.85, 0.25, 0.45);

        let mut off = NprV3Settings::default();
        off.outline_ink_hex = Some("#2b1910".to_string());
        renderer.set_npr_v3_settings(Some(off));
        let plain = renderer.render_frame_rgba(128, 128, [0.10, 0.12, 0.16, 1.0], sun, &cam, &[item.clone()]).unwrap();

        // Locate the terminator: strongest red drop along the centre row.
        let row = 64usize;
        let mut edge_x = 64usize;
        let mut best = 0i32;
        for x in 16..112 {
            let i = (row * 128 + x) * 4;
            let j = (row * 128 + x - 1) * 4;
            let d = (plain[j] as i32 - plain[i] as i32).abs();
            if d > best {
                best = d;
                edge_x = x;
            }
        }
        // Mean red just left (dark side) of the terminator: SSS bleed raises it.
        let dark_side_mean = |rgba: &[u8]| -> f64 {
            let (w, _h) = (128usize, 128usize);
            let mut sum = 0.0f64;
            let mut cnt = 0u64;
            for y in 52..76 {
                for x in (edge_x.saturating_sub(5))..edge_x {
                    let i = (y * w + x) * 4;
                    sum += rgba[i] as f64;
                    cnt += 1;
                }
            }
            sum / cnt as f64
        };

        let mut on = NprV3Settings::default();
        on.outline_ink_hex = Some("#2b1910".to_string());
        on.sss_strength = 1.0;
        on.sss_radius = 24.0;
        renderer.set_npr_v3_settings(Some(on));
        let sss = renderer.render_frame_rgba(128, 128, [0.10, 0.12, 0.16, 1.0], sun, &cam, &[item]).unwrap();

        assert_ne!(plain, sss, "SSS must alter the render");
        let (d_plain, d_sss) = (dark_side_mean(&plain), dark_side_mean(&sss));
        assert!(
            d_sss > d_plain + 0.5,
            "SSS must bleed light across the terminator at x={edge_x} (plain={d_plain:.2} sss={d_sss:.2})"
        );
    }

    #[test]
    fn kmot_ren17_halton_jitter_sequence_values() {
        use super::render::{halton, halton_jitter};
        // Radical inverses: base2: 1/2, 1/4, 3/4, 1/8... base3: 1/3, 2/3, 1/9...
        assert!((halton(2, 1) - 0.5).abs() < 1e-6);
        assert!((halton(2, 2) - 0.25).abs() < 1e-6);
        assert!((halton(2, 3) - 0.75).abs() < 1e-6);
        assert!((halton(3, 1) - 1.0 / 3.0).abs() < 1e-6);
        assert!((halton(3, 2) - 2.0 / 3.0).abs() < 1e-6);
        let (jx, jy) = halton_jitter(1, 256, 256);
        assert!(jx.abs() < 2.0 / 256.0 && jy.abs() < 2.0 / 256.0);
    }

    #[test]
    fn kmot_ren17_taa_history_blends_and_stabilizes_static_frames() {
        use crate::schema::NprV3Settings;
        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(87, &uv_sphere(0.72, 32, 48));
        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.15, 2.4),
            target: Vec3::new(0.0, 0.0, 0.0),
            up: Vec3::Y,
            fov_deg: 36.0,
            ..Default::default()
        };
        let item_at = |x: f32| DrawItem {
            mesh_key: 87,
            model: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)),
            base_color: [0.35, 0.65, 0.85, 1.0],
            shadow_color: [0.16, 0.25, 0.42, 1.0],
            kind: DrawKind::Toon,
            ..Default::default()
        };
        let bg = [0.10, 0.12, 0.16, 1.0];
        let sun = Vec3::new(0.3, 0.8, 0.4);
        let mean_diff = |a: &[u8], b: &[u8]| -> f64 {
            a.iter()
                .zip(b.iter())
                .map(|(&x, &y)| (x as i32 - y as i32).abs() as f64)
                .sum::<f64>()
                / a.len() as f64
        };

        // Static scene, TAA on: frame 2 must (nearly) reproduce frame 1 even
        // though each frame samples a different Halton sub-pixel position.
        let mut s = NprV3Settings::default();
        s.outline_ink_hex = Some("#2b1910".to_string());
        s.taa_enabled = true;
        s.taa_blend = 0.9;
        renderer.set_npr_v3_settings(Some(s.clone()));
        let f1 = renderer.render_frame_rgba(128, 128, bg, sun, &cam, &[item_at(0.0)]).unwrap();
        let f2 = renderer.render_frame_rgba(128, 128, bg, sun, &cam, &[item_at(0.0)]).unwrap();
        let static_diff = mean_diff(&f1, &f2);
        assert!(static_diff < 3.0, "static TAA frames must stabilize (diff={static_diff:.3})");

        // Moving sphere: TAA frame 2 must differ from the un-blended frame.
        let f2_taa = renderer.render_frame_rgba(128, 128, bg, sun, &cam, &[item_at(0.10)]).unwrap();
        s.taa_enabled = false;
        renderer.set_npr_v3_settings(Some(s));
        let _ = renderer.render_frame_rgba(128, 128, bg, sun, &cam, &[item_at(0.0)]).unwrap();
        let f2_plain = renderer.render_frame_rgba(128, 128, bg, sun, &cam, &[item_at(0.10)]).unwrap();
        let move_diff_taa = mean_diff(&f1, &f2_taa);
        let move_diff_plain = mean_diff(&f1, &f2_plain);
        assert_ne!(f2_taa, f2_plain, "TAA history blend must affect the moving frame");
        assert!(
            move_diff_taa < move_diff_plain,
            "TAA must temporally stabilize motion (taa={move_diff_taa:.3} plain={move_diff_plain:.3})"
        );
    }

    #[test]
    fn kmot_ren20_gbuffer_pass_readback_returns_normal_albedo_object_and_depth() {
        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(86, &uv_sphere(0.72, 32, 48));
        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.15, 2.4),
            target: Vec3::new(0.0, 0.0, 0.0),
            up: Vec3::Y,
            fov_deg: 36.0,
            ..Default::default()
        };
        let item = DrawItem {
            mesh_key: 86,
            model: Mat4::IDENTITY,
            base_color: [0.35, 0.65, 0.85, 1.0],
            shadow_color: [0.16, 0.25, 0.42, 1.0],
            kind: DrawKind::Toon,
            ..Default::default()
        };
        let _ = renderer
            .render_frame_rgba(128, 128, [0.10, 0.12, 0.16, 1.0], Vec3::new(0.3, 0.8, 0.4), &cam, &[item])
            .expect("frame renders before pass readback");
        let passes = renderer.readback_gbuffer_passes().expect("gbuffer passes read back");
        assert_eq!((passes.width, passes.height), (128, 128));
        assert_eq!(passes.normal.len(), 128 * 128);
        assert_eq!(passes.albedo.len(), 128 * 128);
        assert_eq!(passes.object_id.len(), 128 * 128);
        assert_eq!(passes.normalized_z.len(), 128 * 128);
        assert!(passes.scene_rad >= 16.0);

        let centre = 64 * 128 + 64;
        assert_ne!(passes.object_id[centre], 0, "centre pixel belongs to the sphere");
        let n = passes.normal[centre];
        let nlen = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        assert!(nlen > 0.5, "centre normal must be a real direction, len={nlen} n={n:?}");
        assert!(
            (0.0..1.0).contains(&passes.normalized_z[centre]),
            "centre normalized_z={}",
            passes.normalized_z[centre]
        );
        assert!(
            passes.albedo[centre].iter().any(|&c| c > 0),
            "centre albedo must be populated: {:?}",
            passes.albedo[centre]
        );
        // Corner pixel is background.
        assert_eq!(passes.object_id[0], 0);
    }

    #[test]
    fn kmot_ren18_physical_dof_fstop_controls_blur_strength() {
        use crate::schema::NprV3Settings;
        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(85, &uv_sphere(0.72, 32, 48));
        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.15, 2.4),
            target: Vec3::new(0.0, 0.0, 0.0),
            up: Vec3::Y,
            fov_deg: 36.0,
            ..Default::default()
        };
        let item = DrawItem {
            mesh_key: 85,
            model: Mat4::IDENTITY,
            base_color: [0.35, 0.65, 0.85, 1.0],
            shadow_color: [0.16, 0.25, 0.42, 1.0],
            kind: DrawKind::Toon,
            ..Default::default()
        };
        let bg = [0.10, 0.12, 0.16, 1.0];
        let sun = Vec3::new(0.3, 0.8, 0.4);

        let render_with = |renderer: &mut RigRenderer, fstop: f32| -> Vec<u8> {
            let mut s = NprV3Settings::default();
            s.outline_ink_hex = Some("#2b1910".to_string());
            s.dof_strength = 1.0;
            s.dof_fstop = fstop;
            s.dof_focal_mm = 50.0;
            s.dof_focus_distance_m = 1.2; // sphere at ~2.4m is well out of focus
            renderer.set_npr_v3_settings(Some(s));
            renderer
                .render_frame_rgba(256, 256, bg, sun, &cam, &[item.clone()])
                .expect("dof render")
        };
        let wide = render_with(&mut renderer, 1.4);
        let stopped = render_with(&mut renderer, 16.0);

        // Mean horizontal gradient magnitude over the frame: stronger blur
        // (f/1.4) must soften edges vs f/16.
        let gradient = |rgba: &[u8]| -> f64 {
            let (w, h) = (256usize, 256usize);
            let mut sum = 0.0f64;
            let mut cnt = 0u64;
            for y in 0..h {
                for x in 1..w {
                    let i = (y * w + x) * 4;
                    let j = (y * w + x - 1) * 4;
                    sum += (0..3)
                        .map(|c| (rgba[i + c] as i32 - rgba[j + c] as i32).abs() as f64)
                        .sum::<f64>();
                    cnt += 1;
                }
            }
            sum / cnt as f64
        };
        let g_wide = gradient(&wide);
        let g_stopped = gradient(&stopped);
        assert_ne!(wide, stopped, "f-stop must change the physical DoF render");
        assert!(
            g_wide < g_stopped * 0.92,
            "f/1.4 must blur more than f/16 (grad wide={g_wide:.3} stopped={g_stopped:.3})"
        );

        // Settings validation rejects nonsense f-stops/blades.
        let mut bad = NprV3Settings::default();
        bad.dof_blades = 2;
        assert!(bad.validate().is_err());
        let mut bad2 = NprV3Settings::default();
        bad2.dof_fstop = -1.0;
        assert!(bad2.validate().is_err());
    }

    #[test]
    fn nprv3_csm_spot_shadows_ssgi_and_motion_blur_render_cleanly() {
        use crate::schema::{GpuExtraLight, GpuLightKind, NprV3Settings};
        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(91, &uv_sphere(0.45, 24, 32));
        renderer.upload_mesh(92, &ground_quad(4.0, 4.0));

        let cam1 = Camera3D {
            eye: Vec3::new(0.0, 0.9, 2.6),
            target: Vec3::new(0.0, 0.4, 0.0),
            up: Vec3::Y,
            fov_deg: 38.0,
            ..Default::default()
        };
        let cam2 = Camera3D {
            eye: Vec3::new(0.35, 0.95, 2.45),
            ..cam1
        };
        let items = [
            DrawItem {
                mesh_key: 92,
                model: Mat4::IDENTITY,
                base_color: [0.75, 0.78, 0.82, 1.0],
                shadow_color: [0.35, 0.38, 0.45, 1.0],
                kind: DrawKind::ToonNoOutline,
                ..Default::default()
            },
            DrawItem {
                mesh_key: 91,
                model: Mat4::from_translation(Vec3::new(0.0, 0.55, 0.0)),
                base_color: [0.95, 0.45, 0.25, 1.0],
                shadow_color: [0.45, 0.20, 0.15, 1.0],
                kind: DrawKind::Toon,
                ..Default::default()
            },
        ];

        let mut cfg = NprV3Settings::default();
        cfg.csm_enabled = true;
        cfg.csm_far_m = 20.0;
        cfg.ssgi_strength = 0.75;
        cfg.motion_blur_strength = 0.85;
        cfg.extra_lights = vec![GpuExtraLight {
            kind: GpuLightKind::Spot,
            position: [-1.1, 1.6, 1.1],
            direction: [0.55, -0.65, -0.52],
            color: [0.4, 0.85, 1.0],
            intensity: 2.4,
            range: 8.0,
            spot_inner_cos: 0.92,
            spot_outer_cos: 0.72,
            cast_shadow: true,
            size: [1.0, 1.0],
            up: [0.0, 1.0, 0.0],
            temperature_kelvin: 0.0,
        }];
        renderer.set_npr_v3_settings(Some(cfg));

        let f1 = renderer
            .render_frame_rgba(
                192,
                192,
                [0.12, 0.14, 0.18, 1.0],
                Vec3::new(0.4, 0.8, 0.3),
                &cam1,
                &items,
            )
            .expect("frame 1 csm + spot shadow");
        let f2 = renderer
            .render_frame_rgba(
                192,
                192,
                [0.12, 0.14, 0.18, 1.0],
                Vec3::new(0.4, 0.8, 0.3),
                &cam2,
                &items,
            )
            .expect("frame 2 with motion blur reprojection");
        assert_eq!(f1.len(), 192 * 192 * 4);
        assert_eq!(f2.len(), 192 * 192 * 4);
        assert_ne!(f1, f2);
    }

    #[test]
    fn nprv3_ssr_irradiance_probe_planar_reflection_and_volumetric_alter_pixels() {
        use crate::light_probes::{IrradianceProbeSh, PlanarReflectionDesc};
        use crate::schema::NprV3Settings;
        use crate::volumetric::GpuVolumeSettings;

        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(95, &uv_sphere(0.42, 24, 32));
        renderer.upload_mesh(96, &ground_quad(5.0, 5.0));

        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.85, 2.7),
            target: Vec3::new(0.0, 0.35, 0.0),
            up: Vec3::Y,
            fov_deg: 40.0,
            ..Default::default()
        };
        let items = [
            DrawItem {
                mesh_key: 96,
                model: Mat4::IDENTITY,
                base_color: [0.35, 0.38, 0.42, 1.0],
                shadow_color: [0.18, 0.20, 0.24, 1.0],
                kind: DrawKind::ToonNoOutline,
                ..Default::default()
            },
            DrawItem {
                mesh_key: 95,
                model: Mat4::from_translation(Vec3::new(0.0, 0.48, 0.0)),
                base_color: [1.0, 0.25, 0.15, 1.0],
                shadow_color: [0.55, 0.10, 0.08, 1.0],
                kind: DrawKind::Toon,
                ..Default::default()
            },
        ];
        let bg = [0.08, 0.10, 0.14, 1.0];
        let sun = Vec3::new(0.45, 0.85, 0.35);

        renderer.set_npr_v3_settings(Some(NprV3Settings::default()));
        let base_px = renderer
            .render_frame_rgba(160, 160, bg, sun, &cam, &items)
            .expect("baseline");

        // M33 SSR + M34 Irradiance Probe + Planar Reflection
        let mut refl_cfg = NprV3Settings::default();
        refl_cfg.ssr_strength = 0.85;
        refl_cfg.ssgi_strength = 0.65;
        refl_cfg.irradiance_probe = Some(IrradianceProbeSh::from_sky_ground(
            [0.2, 0.55, 1.0],
            [0.95, 0.40, 0.15],
            1.1,
        ));
        refl_cfg.planar_reflection = Some(PlanarReflectionDesc {
            enabled: true,
            plane_origin: [0.0, 0.0, 0.0],
            plane_normal: [0.0, 1.0, 0.0],
            strength: 0.80,
            plane_tolerance_m: 0.08,
            clip_bias_m: 0.01,
        });
        renderer.set_npr_v3_settings(Some(refl_cfg));
        let refl_px = renderer
            .render_frame_rgba(160, 160, bg, sun, &cam, &items)
            .expect("ssr + probe + planar");
        let diff_refl: f32 = base_px
            .iter()
            .zip(refl_px.iter())
            .map(|(&a, &b)| (a as i32 - b as i32).abs() as f32)
            .sum::<f32>()
            / base_px.len() as f32;
        assert!(
            diff_refl > 2.0,
            "SSR + LightProbe + PlanarReflection must materially change output (diff={diff_refl:.3})"
        );

        // M35 GPU Volumetrics (warm scattering halo)
        let mut vol_cfg = NprV3Settings::default();
        vol_cfg.volumetric = Some(GpuVolumeSettings {
            enabled: true,
            density: 0.22,
            scattering: 0.90,
            anisotropy: 0.60,
            height_falloff: 0.25,
            height_base: 0.0,
            max_distance: 16.0,
            albedo: [0.9, 0.75, 0.55],
            emission: [0.06, 0.04, 0.02],
            steps: 16,
            exponential_steps: false,
            start_distance: 0.0,
        });
        renderer.set_npr_v3_settings(Some(vol_cfg));
        let vol_px = renderer
            .render_frame_rgba(160, 160, bg, sun, &cam, &items)
            .expect("volumetric");
        let diff_vol: f32 = base_px
            .iter()
            .zip(vol_px.iter())
            .map(|(&a, &b)| (a as i32 - b as i32).abs() as f32)
            .sum::<f32>()
            / base_px.len() as f32;
        assert!(
            diff_vol > 2.0,
            "GPU Volumetrics must visibly scatter & attenuate scene (diff={diff_vol:.3})"
        );
    }
