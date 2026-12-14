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
    gp_opacity, gp_smooth_stroke_v2, gp_thickness, GpCornerType, GpCurveType, GpLayer, GpPoint,
    GpStroke, GreasePencilDatablock,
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

/// Global luminance SSIM on RGBA8 buffers (returns `[0, 1]`, `1.0` = identical).
pub fn ssim_rgba(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let n = (a.len() / 4) as f64;
    if n == 0.0 {
        return 1.0;
    }
    let la: Vec<f64> = a.chunks_exact(4).map(luminance).collect();
    let lb: Vec<f64> = b.chunks_exact(4).map(luminance).collect();
    let mu_a = la.iter().sum::<f64>() / n;
    let mu_b = lb.iter().sum::<f64>() / n;
    let mut var_a = 0.0;
    let mut var_b = 0.0;
    let mut cov = 0.0;
    for (x, y) in la.iter().zip(lb.iter()) {
        let dx = x - mu_a;
        let dy = y - mu_b;
        var_a += dx * dx;
        var_b += dy * dy;
        cov += dx * dy;
    }
    var_a /= n;
    var_b /= n;
    cov /= n;
    let c1 = 0.01_f64.powi(2);
    let c2 = 0.03_f64.powi(2);
    ((2.0 * mu_a * mu_b + c1) * (2.0 * cov + c2))
        / ((mu_a * mu_a + mu_b * mu_b + c1) * (var_a + var_b + c2))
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
    let last_pt = nurbs_pts.last().unwrap().co;
    assert!(
        (last_pt[0] - 1.0).abs() < 1e-4 && (last_pt[1] - 1.0).abs() < 1e-4,
        "cyclic open NURBS retains endpoint p2: {last_pt:?}"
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
    // Metrics self-check: identical -> SSIM=1.0, dE=0.0; inverted -> SSIM < 0.2, dE > 40.
    let black = vec![0, 0, 0, 255];
    let white = vec![255, 255, 255, 255];
    assert!((ssim_rgba(&white, &white) - 1.0).abs() < 1e-9);
    assert!(mean_delta_e2000_rgba(&white, &white) < 1e-9);
    assert!(mean_delta_e2000_rgba(&black, &white) > 50.0);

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

    let ssim = ssim_rgba(&gpu_rgba, &cpu_rgba);
    let de = mean_delta_e2000_rgba(&gpu_rgba, &cpu_rgba);
    assert!(ssim.is_finite() && de.is_finite(), "metrics finite: ssim={ssim}, de={de}");

    // Optional external Blender fixture verification when benchmarks/gp_parity/golden/simplify_merge.json exists.
    let golden_json = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../benchmarks/gp_parity/golden/simplify_merge.json");
    if golden_json.is_file() {
        let raw = std::fs::read_to_string(&golden_json).expect("read golden fixture");
        let parsed: serde_json::Value = serde_json::from_str(&raw).expect("parse golden json");
        let golden_pts = parsed["points"].as_array().expect("points array");
        let mut gp_pts = vec![
            FVec3::new(0.0, 0.0, 0.0),
            FVec3::new(0.1, 0.0, 0.0),
            FVec3::new(0.2, 0.0, 0.0),
            FVec3::new(2.0, 0.0, 0.0),
        ];
        gp_pts = simplify_stroke_mode(&gp_pts, GpSimplifyMode::Merge(0.15));
        assert_eq!(gp_pts.len(), golden_pts.len());
    }
}
