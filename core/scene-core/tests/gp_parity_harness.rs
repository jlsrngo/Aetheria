//! M0 Grease Pencil Parity Measurement Harness (function tolerances + SSIM / CIEDE2000 ΔE).
//!
//! Compares Aetheria's GP evaluation & rendering against Blender 065ab41f mathematical
//! specifications, cross-checks GPU vs CPU rasterization via SSIM & CIEDE2000, and validates
//! optional external golden fixtures under `benchmarks/gp_parity/golden/` when generated.

use geometry::core::math::Vec3 as FVec3;
use geometry::grease_pencil::{
    gp_erase_stroke, simplify_stroke_mode, GpEraseMode, GpSimplifyMode, GpStrokeData,
};
use scene_core::grease_pencil::{
    gp_export_glb, gp_export_pdf, gp_export_svg, gp_import_svg, gp_opacity, gp_smooth_stroke_v2,
    gp_thickness, GpBlendMode, GpCapType, GpCornerType, GpCurveType, GpFrame, GpLayer,
    GpLayerGroup, GpLayerMask, GpLayerProps, GpModifier, GpModifierEntry, GpPoint,
    GpPointHandleType, GpStroke, GreasePencilDatablock,
};
use scene_core::unified_scene::{RenderBackend, UnifiedScene};
use std::path::PathBuf;

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn rgba_to_lab(px: &[u8]) -> [f64; 3] {
    let a = px[3] as f64 / 255.0;
    // Composite over black so transparent alpha differences also contribute cleanly.
    let r = srgb_to_linear((px[0] as f64 / 255.0) * a);
    let g = srgb_to_linear((px[1] as f64 / 255.0) * a);
    let b = srgb_to_linear((px[2] as f64 / 255.0) * a);

    let x = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047;
    let y = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b;
    let z = (0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883;

    let f = |t: f64| {
        if t > 0.008856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// Computes CIEDE2000 color difference between two CIE Lab colors.
fn ciede2000(lab1: [f64; 3], lab2: [f64; 3]) -> f64 {
    let (l1, a1, b1) = (lab1[0], lab1[1], lab1[2]);
    let (l2, a2, b2) = (lab2[0], lab2[1], lab2[2]);
    let avg_l = 0.5 * (l1 + l2);
    let c1 = (a1 * a1 + b1 * b1).sqrt();
    let c2 = (a2 * a2 + b2 * b2).sqrt();
    let avg_c = 0.5 * (c1 + c2);
    let avg_c7 = avg_c.powi(7);
    let g = 0.5 * (1.0 - (avg_c7 / (avg_c7 + 25.0_f64.powi(7))).sqrt());
    let a1p = a1 * (1.0 + g);
    let a2p = a2 * (1.0 + g);
    let c1p = (a1p * a1p + b1 * b1).sqrt();
    let c2p = (a2p * a2p + b2 * b2).sqrt();
    let avg_cp = 0.5 * (c1p + c2p);

    let hp = |ap: f64, b: f64| -> f64 {
        if ap.abs() < 1e-12 && b.abs() < 1e-12 {
            0.0
        } else {
            let mut h = b.atan2(ap).to_degrees();
            if h < 0.0 {
                h += 360.0;
            }
            h
        }
    };
    let h1p = hp(a1p, b1);
    let h2p = hp(a2p, b2);

    let dlp = l2 - l1;
    let dcp = c2p - c1p;
    let dhp_deg = if c1p * c2p < 1e-12 {
        0.0
    } else {
        let diff = h2p - h1p;
        if diff.abs() <= 180.0 {
            diff
        } else if diff > 180.0 {
            diff - 360.0
        } else {
            diff + 360.0
        }
    };
    let dhp = 2.0 * (c1p * c2p).sqrt() * (dhp_deg * 0.5).to_radians().sin();

    let avg_hp = if c1p * c2p < 1e-12 {
        h1p + h2p
    } else if (h1p - h2p).abs() > 180.0 {
        0.5 * (h1p + h2p + if h1p + h2p < 360.0 { 360.0 } else { -360.0 })
    } else {
        0.5 * (h1p + h2p)
    };

    let t = 1.0 - 0.17 * (avg_hp - 30.0).to_radians().cos()
        + 0.24 * (2.0 * avg_hp).to_radians().cos()
        + 0.32 * (3.0 * avg_hp + 6.0).to_radians().cos()
        - 0.20 * (4.0 * avg_hp - 63.0).to_radians().cos();
    let d_theta = 30.0 * (-((avg_hp - 275.0) / 25.0).powi(2)).exp();
    let avg_cp7 = avg_cp.powi(7);
    let rc = 2.0 * (avg_cp7 / (avg_cp7 + 25.0_f64.powi(7))).sqrt();
    let l50_sq = (avg_l - 50.0).powi(2);
    let sl = 1.0 + (0.015 * l50_sq) / (20.0 + l50_sq).sqrt();
    let sc = 1.0 + 0.045 * avg_cp;
    let sh = 1.0 + 0.015 * avg_cp * t;
    let rt = -(2.0 * d_theta).to_radians().sin() * rc;

    let dl = dlp / sl;
    let dc = dcp / sc;
    let dh = dhp / sh;
    (dl * dl + dc * dc + dh * dh + rt * dc * dh).sqrt()
}

fn luminance(px: &[u8]) -> f64 {
    let a = px[3] as f64 / 255.0;
    (0.2126 * (px[0] as f64 / 255.0)
        + 0.7152 * (px[1] as f64 / 255.0)
        + 0.0722 * (px[2] as f64 / 255.0))
        * a
}

/// Standard Wang et al. (2004) local sliding-window luminance SSIM on RGBA8 buffers
/// (`8x8` Gaussian-weighted window, `sigma = 1.5`; returns `[0, 1]`, `1.0` = identical).
pub fn ssim_rgba(a: &[u8], b: &[u8], width: u32, height: u32) -> f64 {
    let w = width as usize;
    let h = height as usize;
    let expected = w.checked_mul(h).and_then(|n| n.checked_mul(4)).expect("dims");
    assert_eq!(a.len(), expected);
    assert_eq!(b.len(), expected);
    if w == 0 || h == 0 {
        return 1.0;
    }
    let la: Vec<f64> = a.chunks_exact(4).map(luminance).collect();
    let lb: Vec<f64> = b.chunks_exact(4).map(luminance).collect();
    let kw = w.min(8);
    let kh = h.min(8);
    let sigma = 1.5_f64;
    let cx = (kw as f64 - 1.0) * 0.5;
    let cy = (kh as f64 - 1.0) * 0.5;
    let mut kernel = vec![0.0_f64; kw * kh];
    let mut ksum = 0.0_f64;
    for dy in 0..kh {
        for dx in 0..kw {
            let rx = dx as f64 - cx;
            let ry = dy as f64 - cy;
            let wt = (-(rx * rx + ry * ry) / (2.0 * sigma * sigma)).exp();
            kernel[dy * kw + dx] = wt;
            ksum += wt;
        }
    }
    for wt in &mut kernel {
        *wt /= ksum;
    }

    let c1 = 0.01_f64.powi(2);
    let c2 = 0.03_f64.powi(2);
    let nx = w - kw + 1;
    let ny = h - kh + 1;
    let mut ssim_sum = 0.0_f64;
    for y0 in 0..ny {
        for x0 in 0..nx {
            let mut mu_a = 0.0;
            let mut mu_b = 0.0;
            for dy in 0..kh {
                let row = (y0 + dy) * w + x0;
                let krow = dy * kw;
                for dx in 0..kw {
                    let wt = kernel[krow + dx];
                    mu_a += wt * la[row + dx];
                    mu_b += wt * lb[row + dx];
                }
            }
            let mut var_a = 0.0;
            let mut var_b = 0.0;
            let mut cov = 0.0;
            for dy in 0..kh {
                let row = (y0 + dy) * w + x0;
                let krow = dy * kw;
                for dx in 0..kw {
                    let wt = kernel[krow + dx];
                    let da = la[row + dx] - mu_a;
                    let db = lb[row + dx] - mu_b;
                    var_a += wt * da * da;
                    var_b += wt * db * db;
                    cov += wt * da * db;
                }
            }
            let num = (2.0 * mu_a * mu_b + c1) * (2.0 * cov + c2);
            let den = (mu_a * mu_a + mu_b * mu_b + c1) * (var_a + var_b + c2);
            ssim_sum += num / den;
        }
    }
    ssim_sum / ((nx * ny) as f64)
}

pub fn mean_delta_e2000_rgba(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let mut sum = 0.0;
    let mut count = 0usize;
    for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        sum += ciede2000(rgba_to_lab(pa), rgba_to_lab(pb));
        count += 1;
    }
    if count == 0 {
        0.0
    } else {
        sum / count as f64
    }
}

#[test]
fn m0_function_parity_math_fixtures() {
    // 1. Simplify Merge: matches Blender MOD_grease_pencil_simplify.cc curves_merge_by_distance.
    let pts = vec![
        FVec3::new(0.0, 0.0, 0.0),
        FVec3::new(0.1, 0.0, 0.0),
        FVec3::new(0.2, 0.0, 0.0),
        FVec3::new(2.0, 0.0, 0.0),
    ];
    let merged = simplify_stroke_mode(&pts, GpSimplifyMode::Merge(0.15));
    assert_eq!(merged.len(), 3);
    assert!((merged[1].x - 0.2).abs() < 1e-6);

    // 2. Cyclic Bezier vs Cyclic NURBS (NURBS must preserve final control endpoint).
    let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
    p0.radius = 0.05;
    let mut p1 = GpPoint::new(1.0, 0.0, 0.0);
    p1.radius = 0.10;
    let mut p2 = GpPoint::new(1.0, 1.0, 0.0);
    p2.radius = 0.15;
    let mut bez = GpStroke::new(vec![p0, p1, p2]);
    bez.cyclic = true;
    bez.curve_type = GpCurveType::Bezier;
    let bez_pts = bez.evaluated_points(4);
    assert_eq!(bez_pts.len(), 12, "cyclic Bezier drops duplicate wrap vertex");

    let mut nurbs = GpStroke::new(vec![p0, p1, p2]);
    nurbs.cyclic = true;
    nurbs.curve_type = GpCurveType::Nurbs;
    let nurbs_pts = nurbs.evaluated_points(4);
    assert_eq!(nurbs_pts.len(), 12, "cyclic NURBS wraps full loop across 3 segments");
    let first_pt = nurbs_pts[0].co;
    let last_pt = nurbs_pts.last().unwrap().co;
    let wrap_dist = ((first_pt[0] - last_pt[0]).powi(2) + (first_pt[1] - last_pt[1]).powi(2)).sqrt();
    assert!(
        wrap_dist < 0.75 && last_pt[0] < 0.99 && last_pt[1] < 0.99,
        "cyclic NURBS wraps cleanly back toward p0={first_pt:?}, last={last_pt:?}"
    );

    // 3. Erase segment intersection & straddle on cyclic stroke.
    let square = GpStrokeData {
        points: vec![
            FVec3::new(-1.0, -1.0, 0.0),
            FVec3::new(1.0, -1.0, 0.0),
            FVec3::new(1.0, 1.0, 0.0),
            FVec3::new(-1.0, 1.0, 0.0),
        ],
        handles_left: vec![FVec3::ZERO; 4],
        handles_right: vec![FVec3::ZERO; 4],
        radii: vec![1.0; 4],
        colors: vec![[1.0; 4]; 4],
        cyclic: true,
    };
    let erased = gp_erase_stroke(&square, FVec3::new(0.0, -1.0, 0.0), 0.3, GpEraseMode::Hard);
    assert_eq!(erased.len(), 1, "single cyclic cut wraps into 1 open stroke");

    // 4. Opacity & Thickness explicit radius semantics.
    let t = gp_thickness(&bez, 2.0);
    assert!((t.points[0].radius - 0.10).abs() < 1e-6);
    let o = gp_opacity(&bez, 0.25);
    assert!((o.points[0].color[3] - 0.25).abs() < 1e-6);
    assert!((o.points[0].radius - 0.05).abs() < 1e-6, "Opacity must not alter thickness");

    let sm = gp_smooth_stroke_v2(&bez, 1, false, true, false, false, false);
    assert!((sm.points[0].radius - 0.05).abs() < 1e-6, "smooth_ends=false preserves end radius");
}

#[test]
fn m0_render_metrics_and_cross_backend_oracle() {
    // Metrics self-check: identical -> SSIM=1.0, dE=0.0; mismatched spatial structure with
    // identical global mean/variance still scores low under 8x8 sliding-window SSIM.
    let black = vec![0, 0, 0, 255];
    let white = vec![255, 255, 255, 255];
    assert!((ssim_rgba(&white, &white, 1, 1) - 1.0).abs() < 1e-9);
    assert!(mean_delta_e2000_rgba(&white, &white) < 1e-9);
    assert!(mean_delta_e2000_rgba(&black, &white) > 50.0);
    let mut split_lr = vec![0u8; 16 * 16 * 4];
    let mut split_tb = vec![0u8; 16 * 16 * 4];
    for y in 0..16usize {
        for x in 0..16usize {
            let idx = (y * 16 + x) * 4;
            if x < 8 {
                split_lr[idx..idx + 4].copy_from_slice(&white);
            } else {
                split_lr[idx..idx + 4].copy_from_slice(&black);
            }
            if y < 8 {
                split_tb[idx..idx + 4].copy_from_slice(&white);
            } else {
                split_tb[idx..idx + 4].copy_from_slice(&black);
            }
        }
    }
    let structural_ssim = ssim_rgba(&split_lr, &split_tb, 16, 16);
    assert!(
        structural_ssim < 0.70,
        "local windowed SSIM must penalize orthogonal spatial split despite equal global stats (ssim={structural_ssim:.4})"
    );

    // Cross-backend check on a simple horizontal stroke scene (GPU vs CPU rasterizer).
    let mut scene = UnifiedScene::from_forma_script("gp_m0", Some("a = box(0.01, 0.01, 0.01)"))
        .expect("scene");
    let mut layer = GpLayer::new("ink");
    let mut p0 = GpPoint::new(-0.8, 0.0, 0.0);
    p0.radius = 0.08;
    p0.color = [1.0, 0.0, 0.0, 1.0];
    let mut p1 = GpPoint::new(0.8, 0.0, 0.0);
    p1.radius = 0.08;
    p1.color = [1.0, 0.0, 0.0, 1.0];
    let mut stroke = GpStroke::new(vec![p0, p1]);
    stroke.corner_type = GpCornerType::Round;
    layer.add_stroke(0, stroke);
    let mut db = GreasePencilDatablock::new("hero");
    db.add_layer(layer);
    scene.register_grease_pencil(db);

    let cam = render_gpu::Camera3D {
        eye: glam::Vec3::new(0.0, 0.0, 3.0),
        target: glam::Vec3::ZERO,
        up: glam::Vec3::Y,
        ..Default::default()
    };
    let sun = glam::Vec3::new(0.3, 0.8, 0.5).normalize();

    let mut gpu_renderer = render_gpu::renderer::RigRenderer::new().expect("wgpu renderer");
    gpu_renderer.set_render_profile(render_gpu::renderer::RenderProfile::NprV3);
    let (_, gpu_rgba) = scene
        .render_gp_aov_rgba(&mut gpu_renderer, 64, 64, &cam, 0.0, sun)
        .expect("gpu gp");

    let (_, cpu_rgba, _) = scene
        .render_frame_with_backend_raw_ex(
            RenderBackend::JolteonCpu {
                path_traced: false,
                spp: 1,
            },
            None,
            64,
            64,
            &cam,
            0.0,
            [0.0, 0.0, 0.0, 0.0],
            sun,
            &Default::default(),
        )
        .expect("cpu gp");

    // Both backends must light up red pixels in the center row.
    let center = (32 * 64 + 32) * 4;
    let gpx = &gpu_rgba[center..center + 4];
    let cpx = &cpu_rgba[center..center + 4];
    assert!(gpx[0] > 180 && gpx[3] > 200, "GPU painted stroke: {gpx:?}");
    assert!(cpx[0] > 180 && cpx[3] > 200, "CPU painted stroke: {cpx:?}");

    let ssim = ssim_rgba(&gpu_rgba, &cpu_rgba, 64, 64);
    let de = mean_delta_e2000_rgba(&gpu_rgba, &cpu_rgba);
    assert!(
        ssim > 0.85 && de < 3.5,
        "GPU vs CPU stroke parity thresholds: windowed ssim={ssim:.4}, mean_de2000={de:.4}"
    );

    let inline_merge = simplify_stroke_mode(
        &[
            FVec3::new(0.0, 0.0, 0.0),
            FVec3::new(0.1, 0.0, 0.0),
            FVec3::new(0.2, 0.0, 0.0),
            FVec3::new(2.0, 0.0, 0.0),
        ],
        GpSimplifyMode::Merge(0.15),
    );
    assert_eq!(inline_merge.len(), 3);

    // Optional external Blender fixture verification against `18d_mod_simplify_merge` (`simplify_merge.json`).
    let golden_json = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../benchmarks/gp_parity/golden/simplify_merge.json");
    if golden_json.is_file() {
        let raw = std::fs::read_to_string(&golden_json).expect("read golden fixture");
        let parsed: serde_json::Value = serde_json::from_str(&raw).expect("parse golden json");
        let golden_pts = parsed["points"].as_array().expect("points array");
        let gp_pts = simplify_stroke_mode(
            &[
                FVec3::new(0.0, 0.0, 0.0),
                FVec3::new(0.1, 0.0, 0.02),
                FVec3::new(0.2, 0.0, 0.01),
                FVec3::new(0.7, 0.0, 0.4),
                FVec3::new(1.2, 0.0, 0.0),
            ],
            GpSimplifyMode::Merge(0.15),
        );
        assert_eq!(gp_pts.len(), golden_pts.len());
    }
}

fn render_gpu_and_cpu(
    scene: &UnifiedScene,
    w: u32,
    h: u32,
    cam: &render_gpu::Camera3D,
    sun: glam::Vec3,
) -> (Vec<u8>, Vec<u8>) {
    let mut gpu = render_gpu::renderer::RigRenderer::new().expect("wgpu renderer");
    gpu.set_render_profile(render_gpu::renderer::RenderProfile::NprV3);
    let (_, gpu_rgba) = scene
        .render_gp_aov_rgba(&mut gpu, w, h, cam, 0.0, sun)
        .expect("gpu render");
    let (_, cpu_rgba, _) = scene
        .render_frame_with_backend_raw_ex(
            RenderBackend::JolteonCpu {
                path_traced: false,
                spp: 1,
            },
            None,
            w,
            h,
            cam,
            0.0,
            [0.0, 0.0, 0.0, 0.0],
            sun,
            &Default::default(),
        )
        .expect("cpu render");
    (gpu_rgba, cpu_rgba)
}

#[test]
fn m9_cross_backend_fills_holes_multimask_flat_caps_and_holdout() {
    let cam = render_gpu::Camera3D {
        eye: glam::Vec3::new(0.0, 0.0, 3.0),
        target: glam::Vec3::ZERO,
        up: glam::Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let sun = glam::Vec3::new(0.0, 0.0, 1.0);
    let (w, h) = (64u32, 64u32);

    // 1. Filled square with inner hole (fill_id=1).
    let mut scene =
        UnifiedScene::from_forma_script("gp_m9_hole", Some("a = box(0.005, 0.005, 0.005)"))
            .expect("scene");
    let mut fill_layer = GpLayer::new("fills");
    let mk_fill_pt = |x: f32, z: f32| {
        let mut p = GpPoint::new(x, 0.0, z);
        p.radius = 0.004;
        p.color = [0.0, 1.0, 0.0, 1.0];
        p
    };
    let mut outer = GpStroke::new(vec![
        mk_fill_pt(-0.65, -0.65),
        mk_fill_pt(0.65, -0.65),
        mk_fill_pt(0.65, 0.65),
        mk_fill_pt(-0.65, 0.65),
    ]);
    outer.cyclic = true;
    outer.fill_color = [0.0, 1.0, 0.0, 1.0];
    outer.fill_opacity = 1.0;
    outer.fill_id = 1;
    outer.is_fill_guide = true;
    let mut hole = GpStroke::new(vec![
        mk_fill_pt(-0.25, -0.25),
        mk_fill_pt(0.25, -0.25),
        mk_fill_pt(0.25, 0.25),
        mk_fill_pt(-0.25, 0.25),
    ]);
    hole.cyclic = true;
    hole.fill_color = [0.0, 1.0, 0.0, 1.0];
    hole.fill_opacity = 1.0;
    hole.fill_id = 1;
    hole.is_fill_guide = true;
    fill_layer.add_stroke(0, outer);
    fill_layer.add_stroke(0, hole);
    let mut db = GreasePencilDatablock::new("hero");
    db.add_layer(fill_layer);
    scene.register_grease_pencil(db);

    let (gpu_hole, cpu_hole) = render_gpu_and_cpu(&scene, w, h, &cam, sun);
    // Border ring around x=+0.45 (col ~46, row 32) is filled; outside at col 4 is clear;
    // hole corner at x=+0.15, z=+0.15 (col ~37, row 27, away from tiny origin box) is clear.
    let ring_px = (32 * 64 + 46) * 4;
    let hole_px = (27 * 64 + 37) * 4;
    assert!(gpu_hole[ring_px + 1] > 180 && cpu_hole[ring_px + 1] > 180);
    assert_eq!(gpu_hole[hole_px + 3], 0, "GPU fill hole must stay transparent");
    assert_eq!(cpu_hole[hole_px + 3], 0, "CPU fill hole must stay transparent");
    let hole_ssim = ssim_rgba(&gpu_hole, &cpu_hole, w, h);
    let hole_de = mean_delta_e2000_rgba(&gpu_hole, &cpu_hole);
    assert!(
        hole_ssim > 0.85 && hole_de < 4.0,
        "GPU vs CPU fill+hole windowed SSIM={hole_ssim:.4}, dE={hole_de:.4}"
    );

    // 2. Multi-mask + Flat caps cross-backend parity.
    let mut scene_mm =
        UnifiedScene::from_forma_script("gp_m9_mm", Some("a = box(0.005, 0.005, 0.005)"))
            .expect("scene");
    let mut ink = GpLayer::new("ink");
    let mut s0 = GpPoint::new(-0.5, 0.0, 0.0);
    s0.radius = 0.14;
    s0.color = [1.0, 0.0, 0.0, 1.0];
    let mut s1 = GpPoint::new(0.5, 0.0, 0.0);
    s1.radius = 0.14;
    s1.color = [1.0, 0.0, 0.0, 1.0];
    let mut flat_s = GpStroke::new(vec![s0, s1]);
    flat_s.start_cap = GpCapType::Flat;
    flat_s.end_cap = GpCapType::Flat;
    ink.add_stroke(0, flat_s);
    ink.masks.push(GpLayerMask {
        layer_name: "band".into(),
        invert: false,
        hide: true,
    });
    ink.masks.push(GpLayerMask {
        layer_name: "punch".into(),
        invert: true,
        hide: true,
    });
    let mut band = GpLayer::new("band");
    band.hide = true;
    let mut b0 = GpPoint::new(0.0, 0.0, -0.5);
    b0.radius = 0.30;
    let mut b1 = GpPoint::new(0.0, 0.0, 0.5);
    b1.radius = 0.30;
    band.add_stroke(0, GpStroke::new(vec![b0, b1]));
    let mut punch = GpLayer::new("punch");
    punch.hide = true;
    let mut m0 = GpPoint::new(0.15, 0.0, -0.5);
    m0.radius = 0.08;
    let mut m1 = GpPoint::new(0.15, 0.0, 0.5);
    m1.radius = 0.08;
    punch.add_stroke(0, GpStroke::new(vec![m0, m1]));
    let mut db_mm = GreasePencilDatablock::new("hero");
    db_mm.add_layer(ink);
    db_mm.add_layer(band);
    db_mm.add_layer(punch);
    scene_mm.register_grease_pencil(db_mm);

    let (gpu_mm, cpu_mm) = render_gpu_and_cpu(&scene_mm, w, h, &cam, sun);
    let punched_px = (32 * 64 + 36) * 4;
    let kept_px = (32 * 64 + 26) * 4;
    let gpu_lit = gpu_mm.chunks_exact(4).filter(|p| p[3] > 20).count();
    let cpu_lit = cpu_mm.chunks_exact(4).filter(|p| p[3] > 20).count();
    assert_eq!(gpu_mm[punched_px + 3], 0);
    assert_eq!(cpu_mm[punched_px + 3], 0);
    assert!(gpu_mm[kept_px] > 180 && cpu_mm[kept_px] > 180);
    let mm_ssim = ssim_rgba(&gpu_mm, &cpu_mm, w, h);
    let mm_de = mean_delta_e2000_rgba(&gpu_mm, &cpu_mm);
    assert!(
        mm_ssim > 0.85 && mm_de < 3.5,
        "GPU vs CPU multi-mask windowed SSIM={mm_ssim:.4}, dE={mm_de:.4} (gpu_lit={gpu_lit}, cpu_lit={cpu_lit})"
    );

    // 3. Per-layer holdout material parity across GPU and CPU.
    let mut scene_ho =
        UnifiedScene::from_forma_script("gp_m9_ho", Some("a = box(0.005, 0.005, 0.005)"))
            .expect("scene");
    let mut base_l = GpLayer::new("base");
    let mut bp0 = GpPoint::new(-0.5, 0.0, 0.0);
    bp0.radius = 0.14;
    bp0.color = [0.0, 0.0, 1.0, 1.0];
    let mut bp1 = GpPoint::new(0.5, 0.0, 0.0);
    bp1.radius = 0.14;
    bp1.color = [0.0, 0.0, 1.0, 1.0];
    base_l.add_stroke(0, GpStroke::new(vec![bp0, bp1]));
    let mut cutter_l = GpLayer::new("cutter");
    let mut hp0 = GpPoint::new(0.2, 0.0, -0.4);
    hp0.radius = 0.08;
    let mut hp1 = GpPoint::new(0.2, 0.0, 0.4);
    hp1.radius = 0.08;
    let mut hs = GpStroke::new(vec![hp0, hp1]);
    hs.holdout = true;
    cutter_l.add_stroke(0, hs);
    let mut db_ho = GreasePencilDatablock::new("hero");
    db_ho.add_layer(base_l);
    db_ho.add_layer(cutter_l);
    scene_ho.register_grease_pencil(db_ho);
    let (gpu_ho, cpu_ho) = render_gpu_and_cpu(&scene_ho, w, h, &cam, sun);
    let cut_px = (32 * 64 + 38) * 4; // x ≈ +0.2 -> punched to alpha=0
    let blue_px = (32 * 64 + 20) * 4; // x ≈ -0.35 -> still blue
    assert_eq!(gpu_ho[cut_px + 3], 0, "GPU holdout cuts underlying layer");
    assert_eq!(cpu_ho[cut_px + 3], 0, "CPU holdout cuts underlying layer");
    assert!(gpu_ho[blue_px + 2] > 180 && cpu_ho[blue_px + 2] > 180);
    let ho_ssim = ssim_rgba(&gpu_ho, &cpu_ho, w, h);
    let ho_de = mean_delta_e2000_rgba(&gpu_ho, &cpu_ho);
    assert!(
        ho_ssim > 0.85 && ho_de < 3.5,
        "GPU vs CPU holdout windowed SSIM={ho_ssim:.4}, dE={ho_de:.4}"
    );
}

#[test]
fn m9_datablock_curves_modifiers_and_io_parity() {
    // M1: LayerGroup + explicit Frame duration + shared GpDrawing + HandleType + Subdivide.
    let mut db = GreasePencilDatablock::new("cert");
    let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
    p0.handle_type_right = GpPointHandleType::Vector;
    let mut p1 = GpPoint::new(1.0, 0.0, 0.0);
    p1.handle_type_left = GpPointHandleType::Vector;
    let mut s = GpStroke::new(vec![p0, p1]);
    s.curve_type = GpCurveType::Bezier;
    db.add_shared_drawing("shared_box", vec![s]);
    db.modifier_stack.modifiers.push(GpModifierEntry {
        modifier: GpModifier::Subdivide {
            spacing: 0.0,
            levels: 1,
            catmull: false,
        },
        influence: Default::default(),
    });
    db.layer_groups.push(GpLayerGroup {
        name: "grp".into(),
        parent: None,
        opacity: 0.5,
        ..Default::default()
    });
    let mut l = GpLayer::new("ink");
    l.parent_group = Some("grp".into());
    l.frames.insert(
        0,
        GpFrame {
            frame_number: 0,
            strokes: Vec::new(),
            props: GpLayerProps::default(),
            frame_type: Default::default(),
            duration: 3,
            drawing_id: Some("shared_box".into()),
        },
    );
    l.blend_mode = GpBlendMode::Multiply;
    db.add_layer(l);

    let frame2 = db.resolve_layer_strokes_at(0, 2);
    assert_eq!(frame2.len(), 1, "explicit duration=3 covers frame 2");
    let frame4 = db.resolve_layer_strokes_at(0, 4);
    assert!(frame4.is_empty(), "explicit duration=3 expires before frame 4");
    let (vis, g_op) = db.effective_layer_visibility_and_opacity(0);
    assert!(vis && (g_op - 0.5).abs() < 1e-6);

    // M8: SVG roundtrip + multipage PDF + GLB bounds.
    let svg = gp_export_svg(&db, 0);
    assert!(svg.contains("<svg") && svg.contains("<path"));
    let reimported = gp_import_svg(&svg, &GpStroke::new(vec![]));
    assert!(!reimported.is_empty());
    let pdf = gp_export_pdf(&db, 0);
    assert!(pdf.starts_with(b"%PDF-1.4"));
    let glb = gp_export_glb(&db, 0);
    assert_eq!(&glb[0..4], b"glTF");
}
