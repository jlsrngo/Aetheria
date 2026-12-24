use super::*;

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

    let verts = [
        [-0.3, -0.3, 0.62],
        [0.3, -0.3, 0.62],
        [0.3, 0.3, 0.62],
        [-0.3, 0.3, 0.62],
    ];
    let cw_tris = [[0, 2, 1], [0, 3, 2]];
    let soup = gp_fill_vertex_soup(&verts, &cw_tris, [0.2, 0.9, 0.3, 1.0], GP_FILL_USE_LIGHTS);
    renderer.upload_gp_fills(110, &soup).unwrap();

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
    let lower = gp_stroke_segments(
        &[
            mk(-0.45, 0.0, 0.12, [0.1, 1.0, 0.2, 1.0]),
            mk(0.45, 0.0, 0.12, [0.1, 1.0, 0.2, 1.0]),
        ],
        false,
        0,
    );
    let holdout = gp_stroke_segments(
        &[
            mk(0.0, -0.45, 0.25, [1.0; 4]),
            mk(0.0, 0.45, 0.25, [1.0; 4]),
        ],
        false,
        GP_STROKE_HOLDOUT,
    );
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
    let mask_a = gp_stroke_segments(&[mk(-0.45, 0.0, 0.25), mk(0.45, 0.0, 0.25)], false, 0);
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
    let green_gain = |buf: &[u8], row: usize, col: usize| -> i32 {
        let i = (row * 128 + col) * 4;
        (buf[i + 1] as i32 - buf[i] as i32) - (base[i + 1] as i32 - base[i] as i32)
    };
    let tip_col = 78;
    let tip_unrot = (60usize..72usize).map(|r| green_gain(&unrotated, r, tip_col)).max().unwrap_or(0);
    let tip_rot = (60usize..72usize).map(|r| green_gain(&rotated, r, tip_col)).max().unwrap_or(0);
    assert!(
        tip_rot > tip_unrot + 20,
        "45-deg rotated diamond tip must extend further along +X (rot={tip_rot} unrot={tip_unrot})"
    );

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
    let floor = WavefrontTriangle::from_positions(
        &[[-2.0, -0.5, -2.0], [2.0, -0.5, -2.0], [2.0, -0.5, 2.0], [-2.0, -0.5, 2.0]],
        &[0, 2, 1, 0, 3, 2],
        [0.7, 0.7, 0.7],
        0.0,
    );
    let wall = WavefrontTriangle::from_positions(
        &[[-2.0, -0.5, -2.0], [2.0, -0.5, -2.0], [2.0, 2.0, -2.0], [-2.0, 2.0, -2.0]],
        &[0, 1, 2, 0, 2, 3],
        [1.0, 0.15, 0.1],
        3.0,
    );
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
    let wall_px = px(64, 18);
    assert!(
        wall_px[0] > wall_px[2] + 30 && wall_px[0] > 80,
        "emissive wall pixel must be bright red: {wall_px:?}"
    );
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
    let lit = mean_luma(88, 112, 72, 92);
    let shadowed = mean_luma(24, 44, 72, 92);
    assert!(
        lit > shadowed + 8.0,
        "sun shadow from occluder card must darken left floor (lit={lit:.1} shadowed={shadowed:.1})"
    );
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
    let sun = Vec3::new(0.85, 0.25, 0.45);

    let mut off = NprV3Settings::default();
    off.outline_ink_hex = Some("#2b1910".to_string());
    renderer.set_npr_v3_settings(Some(off));
    let plain = renderer.render_frame_rgba(128, 128, [0.10, 0.12, 0.16, 1.0], sun, &cam, &[item.clone()]).unwrap();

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

    let mut s = NprV3Settings::default();
    s.outline_ink_hex = Some("#2b1910".to_string());
    s.taa_enabled = true;
    s.taa_blend = 0.9;
    renderer.set_npr_v3_settings(Some(s.clone()));
    let f1 = renderer.render_frame_rgba(128, 128, bg, sun, &cam, &[item_at(0.0)]).unwrap();
    let f2 = renderer.render_frame_rgba(128, 128, bg, sun, &cam, &[item_at(0.0)]).unwrap();
    let static_diff = mean_diff(&f1, &f2);
    assert!(static_diff < 3.0, "static TAA frames must stabilize (diff={static_diff:.3})");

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
        s.dof_focus_distance_m = 1.2;
        renderer.set_npr_v3_settings(Some(s));
        renderer
            .render_frame_rgba(256, 256, bg, sun, &cam, &[item.clone()])
            .expect("dof render")
    };
    let wide = render_with(&mut renderer, 1.4);
    let stopped = render_with(&mut renderer, 16.0);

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
