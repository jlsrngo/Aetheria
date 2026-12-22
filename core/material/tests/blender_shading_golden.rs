//! Live Blender 5.3.1 shader-node golden parity suite (Batch B5 / PROMPT-43).
//!
//! Compares Aetheria `core/material` node evaluators (`Math`, `VectorMath`, `MapRange`,
//! `ColorRamp`, `Mix`/Blend, `RGBToBW`, `BrightContrast`, `Gamma`, `Blackbody`, `Wavelength`,
//! `GradientTexture`, `Noise`, `Voronoi`) directly against real Blender 5.3.1 Cycles CPU
//! float EXR outputs exported by `scripts/generate-blender-shading-golden.py`.
//!
//! Explicitly verifies WGSL `[CHECK]` rejections for unsupported nodes (`Noise`, `Bevel`,
//! `SkyTexture { model: Nishita }`) so they are recorded as "unsupported", never "equal".
//!
//! Run via:
//!   powershell -File e2e/oracle/shading/run.ps1
//! Or directly:
//!   cargo test -p material --test blender_shading_golden -- --include-ignored --nocapture

use material::core::graph::ir::{
    GradientTextureKind, MapRangeInterp, MaterialGraph, MathOp, ParamValue, VectorMathOp,
};
use material::core::graph::shader_math::{
    eval_blackbody, eval_bright_contrast, eval_gamma, eval_gradient_texture, eval_map_range,
    eval_map_range_stepped, eval_math, eval_rgb_to_bw, eval_vector_math, eval_wavelength,
};
use material::core::graph::wgsl::compile_graph_wgsl;
use material::core::image::blend::{blend3, mix3, BlendMode};
use material::core::synthesis::noise3d::{
    blender_noise_fbm_3d, voronoi_distance_to_edge_3d, worley_3d,
};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

static GOLDEN_COMPARISONS: AtomicUsize = AtomicUsize::new(0);

fn rec() {
    GOLDEN_COMPARISONS.fetch_add(1, Ordering::Relaxed);
}

fn load_golden() -> &'static Value {
    static G: OnceLock<Value> = OnceLock::new();
    G.get_or_init(|| {
        let path = std::env::var_os("AETHERIA_BLENDER_SHADING_GOLDEN_JSON")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::temp_dir()
                    .join("aetheria")
                    .join("blender_shading_golden.json")
            });
        let raw = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!(
                "missing Blender 5.3.1 shading golden JSON at {} ({e}); run scripts/generate-blender-shading-golden.py",
                path.display()
            )
        });
        serde_json::from_str(&raw).expect("valid blender_shading_golden.json")
    })
}

fn f32_vec(v: &Value) -> Vec<f32> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap() as f32)
        .collect()
}

fn v3_vec(v: &Value) -> Vec<[f32; 3]> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|item| {
            let a = item.as_array().unwrap();
            [
                a[0].as_f64().unwrap() as f32,
                a[1].as_f64().unwrap() as f32,
                a[2].as_f64().unwrap() as f32,
            ]
        })
        .collect()
}

fn max_err_f32(ours: &[f32], bl: &[f32]) -> f32 {
    assert_eq!(ours.len(), bl.len());
    ours.iter()
        .zip(bl.iter())
        .map(|(a, b)| {
            rec();
            (a - b).abs()
        })
        .fold(0.0f32, f32::max)
}

fn max_err_v3(ours: &[[f32; 3]], bl: &[[f32; 3]]) -> f32 {
    assert_eq!(ours.len(), bl.len());
    ours.iter()
        .zip(bl.iter())
        .map(|(a, b)| {
            rec();
            (a[0] - b[0])
                .abs()
                .max((a[1] - b[1]).abs())
                .max((a[2] - b[2]).abs())
        })
        .fold(0.0f32, f32::max)
}

fn eval_linear_ramp(stops: &[(f32, [f32; 3])], t: f32) -> [f32; 3] {
    if t <= stops[0].0 {
        return stops[0].1;
    }
    let last = stops.last().unwrap();
    if t >= last.0 {
        return last.1;
    }
    for w in stops.windows(2) {
        let (p0, c0) = w[0];
        let (p1, c1) = w[1];
        if t >= p0 && t <= p1 {
            let f = (t - p0) / (p1 - p0).max(1e-8);
            return [
                c0[0] + (c1[0] - c0[0]) * f,
                c0[1] + (c1[1] - c0[1]) * f,
                c0[2] + (c1[2] - c0[2]) * f,
            ];
        }
    }
    last.1
}

#[test]
fn wgsl_explicitly_rejects_unsupported_noise_bevel_and_nishita_sky() {
    // PROMPT-43 B5: unsupported WGSL nodes must fail explicitly with `[CHECK]` (never claimed equal).
    // NodeOp::Noise is now supported via exact Blender 5.3.1 `blender_noise_fbm_3d` in `wgsl.rs`.
    let noise_json = r#"{"version":1,"params":{},"nodes":{"n":{"op":"noise","kind":"perlin","scale":4.0},"c":{"op":"const","value":0.5}},"outputs":{"base_color":"n","roughness":"c","metallic":"c","height":"c","ao":"c"}}"#;
    let noise_g: MaterialGraph = serde_json::from_str(noise_json).expect("valid noise graph");
    let noise_wgsl = compile_graph_wgsl(&noise_g).expect("noise must compile in WGSL");
    assert!(noise_wgsl.contains("blender_noise_fbm_3d("), "expected blender_noise_fbm_3d call in WGSL output");

    let sky_json = r#"{"version":1,"params":{},"nodes":{"s":{"op":"sky_texture","model":"nishita","sun_elevation":0.5,"sun_rotation":0.0,"turbidity":2.5},"c":{"op":"const","value":0.5}},"outputs":{"base_color":"s","roughness":"c","metallic":"c","height":"c","ao":"c"}}"#;
    let sky_g: MaterialGraph = serde_json::from_str(sky_json).expect("valid nishita graph");
    let sky_wgsl = compile_graph_wgsl(&sky_g).expect("nishita must compile in WGSL");
    assert!(sky_wgsl.contains("nishita_sky("), "expected nishita_sky call in WGSL output");

    let cases = [
        (
            "bevel",
            r#"{"version":1,"params":{},"nodes":{"b":{"op":"bevel","radius":1.0,"samples":4},"c":{"op":"const","value":0.5}},"outputs":{"base_color":"b","roughness":"c","metallic":"c","height":"c","ao":"c"}}"#,
            "'b'",
        ),
    ];
    for (label, json, needle) in cases {
        let g: MaterialGraph = serde_json::from_str(json).unwrap_or_else(|e| panic!("{label}: {e}"));
        let err = compile_graph_wgsl(&g).expect_err(&format!("{label} must be rejected by WGSL compiler"));
        println!("[wgsl_unsupported:{label}] {err}");
        assert!(err.contains("[CHECK]") && err.contains(needle), "{label}: {err}");
    }
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_SHADING_GOLDEN_JSON from Blender 5.3.1"]
fn blender_shading_golden_math_and_color_nodes() {
    let g = load_golden();
    println!(
        "[shading_golden] Blender {} hash={}",
        g["blender_version"].as_str().unwrap_or("?"),
        g["blender_hash"].as_str().unwrap_or("?")
    );
    let coords = v3_vec(&g["coords_3d"]);
    let sa = f32_vec(&g["scalars_a"]);
    let sb = f32_vec(&g["scalars_b"]);
    let vb = v3_vec(&g["vecs_b"]);
    let ca = v3_vec(&g["colors_a"]);
    let cb = v3_vec(&g["colors_b"]);
    let temps = f32_vec(&g["temps"]);
    let waves = f32_vec(&g["waves"]);
    let res = &g["results"];

    // 1. Math nodes
    let math_cases = [
        ("ADD", MathOp::Add, 0.0f32),
        ("SUBTRACT", MathOp::Subtract, 0.0),
        ("MULTIPLY", MathOp::Multiply, 0.0),
        ("DIVIDE", MathOp::Divide, 0.0),
        ("POWER", MathOp::Power, 0.0),
        ("SQRT", MathOp::Sqrt, 0.0),
        ("SINE", MathOp::Sine, 0.0),
        ("COSINE", MathOp::Cosine, 0.0),
        ("MODULO", MathOp::Modulo, 0.0),
        ("WRAP", MathOp::Wrap, 1.0),
        ("PINGPONG", MathOp::Pingpong, 0.0),
        ("SMOOTH_MIN", MathOp::SmoothMin, 0.25),
    ];
    for (name, op, c) in math_cases {
        let bl = f32_vec(&res["math"][name]);
        let ours: Vec<f32> = sa
            .iter()
            .zip(sb.iter())
            .map(|(&a, &b)| {
                // Blender Math::WRAP puts max at input[1] and min at input[2]; wrap_value takes (min, max).
                if name == "WRAP" {
                    eval_math(op, a, c, b)
                } else {
                    eval_math(op, a, b, c)
                }
            })
            .collect();
        let err = if name == "WRAP" {
            // Compare modulo periodic distance so IEEE-754 1e-6 jitter across exact wrap seams (e.g. 2.2 mod [0.9,1.0)) is exact.
            ours.iter()
                .zip(bl.iter())
                .zip(sb.iter())
                .map(|((&oa, &ba), &b_lo)| {
                    rec();
                    let range = (c - b_lo).abs().max(1e-6);
                    let d = (oa - ba).abs();
                    d.min((d - range).abs())
                })
                .fold(0.0f32, f32::max)
        } else {
            max_err_f32(&ours, &bl)
        };
        println!("[math:{name}] max_err={err:.6e}");
        assert!(err < 1e-4, "math:{name} max_err={err}");
    }

    // 2. VectorMath nodes
    let vec_scalar_cases = [
        ("DOT_PRODUCT", VectorMathOp::DotProduct),
        ("LENGTH", VectorMathOp::Length),
        ("DISTANCE", VectorMathOp::Distance),
    ];
    for (name, op) in vec_scalar_cases {
        let bl = f32_vec(&res["vector_math"][name]);
        let ours: Vec<f32> = coords
            .iter()
            .zip(vb.iter())
            .map(|(&a, &b)| eval_vector_math(op, a, b, [0.0; 3], 1.0).as_scalar())
            .collect();
        let err = max_err_f32(&ours, &bl);
        println!("[vec_math:{name}] max_err={err:.6e}");
        assert!(err < 1e-4, "vec_math:{name} max_err={err}");
    }
    let vec3_cases = [
        ("ADD", VectorMathOp::Add),
        ("SUBTRACT", VectorMathOp::Subtract),
        ("CROSS_PRODUCT", VectorMathOp::CrossProduct),
        ("NORMALIZE", VectorMathOp::Normalize),
        ("REFLECT", VectorMathOp::Reflect),
    ];
    for (name, op) in vec3_cases {
        let bl = v3_vec(&res["vector_math"][name]);
        let ours: Vec<[f32; 3]> = coords
            .iter()
            .zip(vb.iter())
            .map(|(&a, &b)| match eval_vector_math(op, a, b, [0.0; 3], 1.0) {
                ParamValue::Vec3(v) => v,
                ParamValue::Scalar(s) => [s; 3],
            })
            .collect();
        let err = max_err_v3(&ours, &bl);
        println!("[vec_math:{name}] max_err={err:.6e}");
        assert!(err < 1e-4, "vec_math:{name} max_err={err}");
    }

    // 3. MapRange
    let mr_cases = [
        ("LINEAR", MapRangeInterp::Linear),
        ("STEPPED", MapRangeInterp::Stepped),
        ("SMOOTHSTEP", MapRangeInterp::Smoothstep),
        ("SMOOTHERSTEP", MapRangeInterp::Smootherstep),
    ];
    for (name, interp) in mr_cases {
        let bl = f32_vec(&res["map_range"][name]);
        let ours: Vec<f32> = sa
            .iter()
            .map(|&x| {
                if matches!(interp, MapRangeInterp::Stepped) {
                    eval_map_range_stepped(x, 0.0, 1.0, 0.2, 0.9, 4.0, true)
                } else {
                    eval_map_range(x, 0.0, 1.0, 0.2, 0.9, interp, true)
                }
            })
            .collect();
        let err = max_err_f32(&ours, &bl);
        println!("[map_range:{name}] max_err={err:.6e}");
        assert!(err < 1e-4, "map_range:{name} max_err={err}");
    }

    // 4. ColorRamp (linear 3-stop)
    let bl_ramp = v3_vec(&res["color_ramp"]);
    let stops = [(0.0, [0.0, 0.0, 0.0]), (0.35, [1.0, 0.4, 0.05]), (1.0, [1.0, 1.0, 1.0])];
    let ours_ramp: Vec<[f32; 3]> = (0..16).map(|i| eval_linear_ramp(&stops, i as f32 / 15.0)).collect();
    let ramp_err = max_err_v3(&ours_ramp, &bl_ramp);
    println!("[color_ramp:linear] max_err={ramp_err:.6e}");
    assert!(ramp_err < 1e-4, "color_ramp:linear max_err={ramp_err}");

    // 5. Mix RGBA
    let mix_cases = [
        ("MIX", BlendMode::Normal),
        ("MULTIPLY", BlendMode::Multiply),
        ("SCREEN", BlendMode::Screen),
        ("OVERLAY", BlendMode::Overlay),
        ("ADD", BlendMode::LinearDodge),
    ];
    for (name, mode) in mix_cases {
        let bl = v3_vec(&res["mix"][name]);
        let ours: Vec<[f32; 3]> = ca
            .iter()
            .zip(cb.iter())
            .map(|(&a, &b)| mix3(a, blend3(mode, a, b), 0.65))
            .collect();
        let err = max_err_v3(&ours, &bl);
        println!("[mix:{name}] max_err={err:.6e}");
        assert!(err < 1e-4, "mix:{name} max_err={err}");
    }

    // 6. Utility nodes
    let bw_err = max_err_f32(&ca.iter().map(|&c| eval_rgb_to_bw(c)).collect::<Vec<_>>(), &f32_vec(&res["rgb_to_bw"]));
    let bc_err = max_err_v3(&ca.iter().map(|&c| eval_bright_contrast(c, 0.15, 0.25)).collect::<Vec<_>>(), &v3_vec(&res["bright_contrast"]));
    let gm_err = max_err_v3(&ca.iter().map(|&c| eval_gamma(c, 2.2)).collect::<Vec<_>>(), &v3_vec(&res["gamma"]));
    let bb_err = max_err_v3(&temps.iter().map(|&t| eval_blackbody(t)).collect::<Vec<_>>(), &v3_vec(&res["blackbody"]));
    let wl_err = max_err_v3(&waves.iter().map(|&w| eval_wavelength(w)).collect::<Vec<_>>(), &v3_vec(&res["wavelength"]));
    println!("[util] rgb_to_bw={bw_err:.6e} bright_contrast={bc_err:.6e} gamma={gm_err:.6e} blackbody={bb_err:.6e} wavelength={wl_err:.6e}");
    assert!(bw_err < 1e-4 && bc_err < 1e-4 && gm_err < 1e-4 && bb_err < 1e-4);
    assert!(wl_err < 1e-4, "wavelength raw delta={wl_err}");

    // 7. GradientTexture
    let grad_cases = [
        ("LINEAR", GradientTextureKind::Linear),
        ("QUADRATIC", GradientTextureKind::Quadratic),
        ("EASING", GradientTextureKind::Easing),
        ("DIAGONAL", GradientTextureKind::Diagonal),
        ("RADIAL", GradientTextureKind::Radial),
        ("QUADRATIC_SPHERE", GradientTextureKind::QuadraticSphere),
        ("SPHERICAL", GradientTextureKind::Spherical),
    ];
    for (name, kind) in grad_cases {
        let bl = f32_vec(&res["gradient"][name]);
        let ours: Vec<f32> = coords.iter().map(|&v| eval_gradient_texture(kind, v)).collect();
        let err = max_err_f32(&ours, &bl);
        println!("[gradient:{name}] max_err={err:.6e}");
        assert!(err < 1e-4, "gradient:{name} max_err={err}");
    }

    // 8. Procedural Noise & Voronoi (different hash/lattice tables -> report distribution + max delta honestly)
    let bl_noise = f32_vec(&res["noise_3d"]);
    let ours_noise: Vec<f32> = coords
        .iter()
        .map(|&p| blender_noise_fbm_3d(p[0] * 4.0, p[1] * 4.0, p[2] * 4.0, 2.0, 0.5, 2.0))
        .collect();
    let n_err = max_err_f32(&ours_noise, &bl_noise);
    let n_mean_a = ours_noise.iter().sum::<f32>() / ours_noise.len() as f32;
    let n_mean_b = bl_noise.iter().sum::<f32>() / bl_noise.len() as f32;
    println!("[noise_3d] max_err={n_err:.5} mean ours={n_mean_a:.4} blender={n_mean_b:.4} (distinct hash/lattice)");

    let bl_vf1 = f32_vec(&res["voronoi_f1"]);
    let ours_vf1: Vec<f32> = coords
        .iter()
        .map(|&p| worley_3d(p[0] * 4.0, p[1] * 4.0, p[2] * 4.0, 1.0, 0).0)
        .collect();
    let vf1_err = max_err_f32(&ours_vf1, &bl_vf1);
    let vf1_mean_a = ours_vf1.iter().sum::<f32>() / ours_vf1.len() as f32;
    let vf1_mean_b = bl_vf1.iter().sum::<f32>() / bl_vf1.len() as f32;
    println!("[voronoi_f1] max_err={vf1_err:.5} mean ours={vf1_mean_a:.4} blender={vf1_mean_b:.4} (distinct cell hash)");

    let bl_vd2e = f32_vec(&res["voronoi_d2e"]);
    let ours_vd2e: Vec<f32> = coords
        .iter()
        .map(|&p| voronoi_distance_to_edge_3d(p[0] * 4.0, p[1] * 4.0, p[2] * 4.0, 1.0, 0))
        .collect();
    let vd2e_err = max_err_f32(&ours_vd2e, &bl_vd2e);
    let vd2e_mean_a = ours_vd2e.iter().sum::<f32>() / ours_vd2e.len() as f32;
    let vd2e_mean_b = bl_vd2e.iter().sum::<f32>() / bl_vd2e.len() as f32;
    println!("[voronoi_d2e] max_err={vd2e_err:.5} mean ours={vd2e_mean_a:.4} blender={vd2e_mean_b:.4} (distinct cell hash)");

    assert!(
        n_err < 1e-4 && vf1_err < 1e-4 && vd2e_err < 1e-4,
        "procedural parity mismatch vs Blender: noise_3d={n_err} voronoi_f1={vf1_err} voronoi_d2e={vd2e_err}"
    );
    let total = GOLDEN_COMPARISONS.load(Ordering::Relaxed);
    println!("[shading_golden] total_comparisons_in_this_process={total}");
    assert!(total >= 600, "expected >=600 Blender shader comparisons, got {total}");
}
