//! Direct Grease Pencil v3 Parity Test Harness: Aetheria vs Blender 5.3.1.
//!
//! Reads canonical input-only scenario specs & Blender golden outputs from
//! `benchmarks/gp_parity/golden/`, executes the identical scenes in Aetheria
//! (`UnifiedScene` -> `AetheriaWgpu` GPU and `JolteonCpu` CPU), saves rendered
//! PNGs & evaluated JSON to `benchmarks/gp_parity/actual/`, measures:
//!   - Pixel metrics: 8x8 Gaussian local sliding-window SSIM (Wang et al. 2004),
//!     PSNR (dB), MAE ([0..1] & [0..255]), and CIEDE2000 ΔE (overall & foreground).
//!   - Geometry/datablock metrics: layer count/order, stroke count/order, point
//!     count, per-point position L2 deviation, radius deviation, opacity deviation,
//!     color deviation, transform/blend/mask/material/fill/cap matching.

use geometry::core::shaping::lattice::LatticeObject;
use image::ImageReader;
use render_gpu::{GpuExtraLight, GpuLightKind, NprV3Settings};
use scene_core::grease_pencil::fx::GpFlipAxis;
use scene_core::grease_pencil::io::gp_export_svg_with_camera;
use scene_core::grease_pencil::{
    GpBlendMode, GpBuildMode, GpCapType, GpCurveType, GpFrame, GpInfluence, GpKeyframeType,
    GpLayer, GpLayerGroup, GpLayerMask, GpLayerProps, GpLineArtParams, GpMaterialStyle,
    GpModifier, GpModifierEntry, GpNurbsKnotsType, GpPoint, GpPointHandleType, GpShaderFx,
    GpShaderFxEntry, GpShrinkwrapModeDb, GpSimplifyModeDb, GpStroke, GpStrokeAlignment,
    GpTimeModeDb, GreasePencilDatablock, GP_DEFAULT_FPS,
};
use scene_core::unified_scene::{BoneKeyframe, RenderBackend, UnifiedScene};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn rgba_to_lab(px: &[u8]) -> [f64; 3] {
    let a = px[3] as f64 / 255.0;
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

/// Wang et al. (2004) 8x8 Gaussian sliding-window SSIM (`sigma = 1.5`).
fn ssim_rgba(a: &[u8], b: &[u8], width: u32, height: u32) -> f64 {
    let w = width as usize;
    let h = height as usize;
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

#[derive(Debug, Clone, Serialize)]
struct PixelMetrics {
    ssim: f64,
    psnr_db: f64,
    mae_norm: f64,
    mae_255: f64,
    mean_de2000: f64,
    fg_de2000: f64,
    fg_pixels_blender: usize,
    fg_pixels_aetheria: usize,
}

fn compute_pixel_metrics(a: &[u8], b: &[u8], w: u32, h: u32) -> PixelMetrics {
    assert_eq!(a.len(), b.len());
    let ssim = ssim_rgba(a, b, w, h);
    let mut sq_sum = 0.0_f64;
    let mut abs_sum = 0.0_f64;
    let mut de_sum = 0.0_f64;
    let mut fg_de_sum = 0.0_f64;
    let mut fg_count = 0usize;
    let mut fg_a = 0usize;
    let mut fg_b = 0usize;
    let npx = a.len() / 4;

    for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        for ch in 0..4 {
            let d = pa[ch] as f64 - pb[ch] as f64;
            sq_sum += d * d;
            abs_sum += d.abs();
        }
        let de = ciede2000(rgba_to_lab(pa), rgba_to_lab(pb));
        de_sum += de;
        if pa[3] > 10 {
            fg_a += 1;
        }
        if pb[3] > 10 {
            fg_b += 1;
        }
        if pa[3] > 10 || pb[3] > 10 {
            fg_de_sum += de;
            fg_count += 1;
        }
    }
    let mse = sq_sum / (npx.max(1) * 4) as f64;
    let psnr_db = if mse <= 1e-12 {
        99.9
    } else {
        10.0 * ((255.0_f64 * 255.0) / mse).log10()
    };
    let mae_255 = abs_sum / (npx.max(1) * 4) as f64;
    let mae_norm = mae_255 / 255.0;
    PixelMetrics {
        ssim,
        psnr_db,
        mae_norm,
        mae_255,
        mean_de2000: de_sum / npx.max(1) as f64,
        fg_de2000: if fg_count > 0 {
            fg_de_sum / fg_count as f64
        } else {
            0.0
        },
        fg_pixels_blender: fg_b,
        fg_pixels_aetheria: fg_a,
    }
}

#[derive(Debug, Clone, Serialize)]
struct GeomComparison {
    checked: bool,
    blender_layers: usize,
    aetheria_layers: usize,
    blender_strokes: usize,
    aetheria_strokes: usize,
    blender_points: usize,
    aetheria_points: usize,
    layer_mismatch: bool,
    stroke_count_mismatch: bool,
    point_count_mismatch: bool,
    max_pos_err: f64,
    mean_pos_err: f64,
    max_rad_err: f64,
    max_opacity_err: f64,
    max_color_err: f64,
    notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
struct ScenarioReport {
    id: String,
    category: String,
    title: String,
    status: String,
    gap_reason: Option<String>,
    geometry: GeomComparison,
    gpu_vs_blender: Option<PixelMetrics>,
    cpu_vs_blender: Option<PixelMetrics>,
    gpu_vs_cpu: Option<PixelMetrics>,
    svg_note: Option<String>,
    failure_reasons: Vec<String>,
}

fn load_png_rgba(path: &Path) -> (u32, u32, Vec<u8>) {
    let img = ImageReader::open(path)
        .unwrap_or_else(|e| panic!("open {}: {e}", path.display()))
        .decode()
        .unwrap_or_else(|e| panic!("decode {}: {e}", path.display()))
        .to_rgba8();
    let (w, h) = img.dimensions();
    (w, h, img.into_raw())
}

fn save_png_rgba(path: &Path, w: u32, h: u32, rgba: &[u8]) {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).expect("mkdir actual");
    }
    let bytes = render_gpu::encode_rgba_png(w, h, rgba.to_vec()).expect("encode png");
    std::fs::write(path, bytes).expect("write png");
}

fn f32_arr3(v: &Value) -> [f32; 3] {
    [
        v[0].as_f64().unwrap_or(0.0) as f32,
        v[1].as_f64().unwrap_or(0.0) as f32,
        v[2].as_f64().unwrap_or(0.0) as f32,
    ]
}

fn f32_arr4(v: &Value) -> [f32; 4] {
    [
        v[0].as_f64().unwrap_or(0.0) as f32,
        v[1].as_f64().unwrap_or(0.0) as f32,
        v[2].as_f64().unwrap_or(0.0) as f32,
        v[3].as_f64().unwrap_or(1.0) as f32,
    ]
}

fn zup_to_yup(v: [f32; 3]) -> glam::Vec3 {
    glam::Vec3::new(v[0], v[2], -v[1])
}

fn parse_handle_type(s: &str) -> GpPointHandleType {
    match s {
        "AUTO" => GpPointHandleType::Auto,
        "VECTOR" => GpPointHandleType::Vector,
        "ALIGN" => GpPointHandleType::Align,
        _ => GpPointHandleType::Free,
    }
}

fn parse_stroke_spec(
    sv: &Value,
    bone_names: &mut Vec<String>,
) -> GpStroke {
    let mut pts = Vec::new();
    for pv in sv["points"].as_array().expect("points") {
        let mut p = GpPoint::new(
            pv["co"][0].as_f64().unwrap() as f32,
            pv["co"][1].as_f64().unwrap() as f32,
            pv["co"][2].as_f64().unwrap() as f32,
        );
        p.radius = pv["radius"].as_f64().unwrap_or(0.05) as f32;
        p.opacity = pv["opacity"].as_f64().unwrap_or(1.0) as f32;
        p.color = f32_arr4(&pv["color"]);
        if pv.get("handle_left").is_some() && !pv["handle_left"].is_null() {
            p.handle_left = Some(f32_arr3(&pv["handle_left"]));
        }
        if pv.get("handle_right").is_some() && !pv["handle_right"].is_null() {
            p.handle_right = Some(f32_arr3(&pv["handle_right"]));
        }
        p.handle_type_left = parse_handle_type(pv["handle_type_left"].as_str().unwrap_or("FREE"));
        p.handle_type_right = parse_handle_type(pv["handle_type_right"].as_str().unwrap_or("FREE"));
        if let Some(vg_obj) = pv.get("vgroup").and_then(|v| v.as_object()) {
            let weights: Vec<(String, f32)> = vg_obj
                .iter()
                .map(|(k, w)| (k.clone(), w.as_f64().unwrap_or(0.0) as f32))
                .collect();
            p = p.with_bone_weights(bone_names, &weights);
        }
        pts.push(p);
    }
    let mut s = GpStroke::new(pts);
    s.material_index = sv["material_index"].as_u64().unwrap_or(0) as usize;
    s.cyclic = sv["cyclic"].as_bool().unwrap_or(false);
    s.curve_type = match sv["curve_type"].as_str().unwrap_or("POLY") {
        "BEZIER" => GpCurveType::Bezier,
        "CATMULL_ROM" => GpCurveType::CatmullRom,
        "NURBS" => GpCurveType::Nurbs,
        _ => GpCurveType::Poly,
    };
    s.start_cap = if sv["start_cap"].as_str() == Some("FLAT") {
        GpCapType::Flat
    } else {
        GpCapType::Round
    };
    s.end_cap = if sv["end_cap"].as_str() == Some("FLAT") {
        GpCapType::Flat
    } else {
        GpCapType::Round
    };
    s.miter_angle_deg = sv["miter_angle_deg"].as_f64().unwrap_or(180.0) as f32;
    s.fill_id = sv["fill_id"].as_i64().unwrap_or(-1) as i32;
    s.fill_color = f32_arr4(&sv["fill_color"]);
    s.fill_opacity = sv["fill_opacity"].as_f64().unwrap_or(0.0) as f32;
    s.hide_stroke = sv["hide_stroke"].as_bool().unwrap_or(false);
    s.is_fill_guide = false;
    s.softness = sv["softness"].as_f64().unwrap_or(0.0) as f32;
    s.curve_resolution = sv
        .get("curve_resolution")
        .and_then(|v| v.as_u64())
        .map(|v| v.clamp(1, 128) as u8);
    s.alignment = match sv["alignment"].as_str().unwrap_or("LINE") {
        "STROKE" => GpStrokeAlignment::Stroke,
        "OBJECT" => GpStrokeAlignment::Object,
        "FIXED" => GpStrokeAlignment::Fixed,
        _ => GpStrokeAlignment::Line,
    };
    s.dots = sv["dots"].as_bool().unwrap_or(false);
    s.holdout = sv["holdout"].as_bool().unwrap_or(false);
    s.depth_order_3d = sv["depth_order_3d"].as_bool().unwrap_or(false);
    s.use_lights = sv["use_lights"].as_bool().unwrap_or(false);
    s.nurbs_order = sv["nurbs_order"].as_u64().unwrap_or(4) as u8;
    s.nurbs_knots_mode = match sv["nurbs_knots"].as_str().unwrap_or("ENDPOINT") {
        "NORMAL" => GpNurbsKnotsType::Normal,
        "BEZIER" => GpNurbsKnotsType::Bezier,
        _ => GpNurbsKnotsType::Endpoint,
    };
    s
}

fn build_aetheria_scene(spec: &Value) -> (UnifiedScene, render_gpu::Camera3D, glam::Vec3, bool) {
    let meshes = spec["meshes"].as_array().expect("meshes");
    let mut script_lines: Vec<String> = Vec::new();
    let mut render_meshes = false;
    for (i, m) in meshes.iter().enumerate() {
        let kind = m["kind"].as_str().unwrap();
        let name = m["name"].as_str().unwrap();
        let loc = f32_arr3(&m["location"]);
        let rot = m
            .get("rotation_deg")
            .filter(|v| !v.is_null())
            .map(f32_arr3)
            .unwrap_or([0.0; 3]);
        if !m["hide_render"].as_bool().unwrap_or(false) {
            render_meshes = true;
        }
        let var = format!("m_{i}");
        let mut kwargs = format!("center=({}, {}, {})", loc[0], loc[1], loc[2]);
        if rot[0].abs() > 1e-4 || rot[1].abs() > 1e-4 || rot[2].abs() > 1e-4 {
            kwargs.push_str(&format!(", rot=({}, {}, {})", rot[0], rot[1], rot[2]));
        }
        let expr = match kind {
            "cube" => {
                let sz = m["size"].as_f64().unwrap_or(1.0);
                format!("{var} = box({sz}, {sz}, {sz}, {kwargs})")
            }
            "sphere" => {
                let r = m["radius"].as_f64().unwrap_or(1.0);
                format!("{var} = sphere({r}, segs=32, {kwargs})")
            }
            other => panic!("unsupported mesh kind {other}"),
        };
        script_lines.push(expr);
        let _ = name;
    }

    let script = if script_lines.is_empty() {
        "a = box(0.001, 0.001, 0.001)".to_string()
    } else {
        script_lines.join("\n")
    };
    let mut scene = UnifiedScene::from_forma_script(
        spec["id"].as_str().unwrap(),
        Some(&script),
    )
    .expect("UnifiedScene::from_forma_script");
    // Rename Forma entities to exact mesh names when meshes exist and apply color overrides.
    for (i, m) in meshes.iter().enumerate() {
        let want_name = m["name"].as_str().unwrap().to_string();
        let var_name = format!("m_{i}");
        if let Some(ent) = scene.entities.remove(&var_name) {
            let mut renamed = ent;
            renamed.id = want_name.clone();
            scene.entities.insert(want_name.clone(), renamed);
            for slot in &mut scene.build_order {
                if *slot == var_name {
                    *slot = want_name.clone();
                }
            }
        }
        if let Some(col) = m.get("color").and_then(|v| v.as_array()) {
            if col.len() >= 3 {
                for (ch, param) in [(0, "base_r"), (1, "base_g"), (2, "base_b")] {
                    scene.add_material_keyframe(
                        &want_name,
                        param,
                        0.0,
                        col[ch].as_f64().unwrap_or(0.8) as f32,
                    );
                }
            }
        }
    }

    // Armature setup if present.
    if let Some(arm) = spec.get("armature").filter(|v| !v.is_null()) {
        let bone_name = arm["bone"].as_str().unwrap();
        let head = f32_arr3(&arm["head"]);
        let tail = f32_arr3(&arm["tail"]);
        let rot_y = arm["rot_y_deg"].as_f64().unwrap_or(0.0) as f32;
        let rig_script = format!(
            "bone(\"{bone_name}\", parent=none, head=({}, {}, {}), tail=({}, {}, {}))",
            head[0], head[1], head[2], tail[0], tail[1], tail[2]
        );
        scene.set_rig_script(&rig_script).expect("set_rig_script");
        scene.set_bone_keyframes(vec![BoneKeyframe {
            bone: bone_name.to_string(),
            time_s: 0.0,
            rotation_deg: [0.0, rot_y, 0.0],
            position_offset: None,
            ease: None,
        }]);
    }

    // Lights setup.
    let mut lookdev = NprV3Settings::default();
    let mut main_sun = glam::Vec3::new(0.0, 0.0, 1.0);
    for l in spec["lights"].as_array().expect("lights") {
        let kind = l["kind"].as_str().unwrap();
        let col = f32_arr3(&l["color"]);
        let intensity = l["intensity"].as_f64().unwrap_or(1.0) as f32;
        match kind {
            "sun" => {
                // Blender `direction` points toward light propagation; Aetheria light_dir points toward sun.
                let dir_zup = f32_arr3(&l["direction"]);
                main_sun = (-zup_to_yup(dir_zup)).normalize_or_zero();
                let _ = intensity;
            }
            "point" => {
                let pos_yup = zup_to_yup(f32_arr3(&l["position"]));
                lookdev.extra_lights.push(GpuExtraLight {
                    kind: GpuLightKind::Point,
                    position: pos_yup.to_array(),
                    direction: [0.0, -1.0, 0.0],
                    color: col,
                    intensity,
                    range: 20.0,
                    spot_inner_cos: 0.9,
                    spot_outer_cos: 0.7,
                    ..Default::default()
                });
            }
            "spot" => {
                let pos_yup = zup_to_yup(f32_arr3(&l["position"]));
                let dir_yup = zup_to_yup(f32_arr3(&l["direction"])).normalize_or_zero();
                let spot_rad = (l["spot_deg"].as_f64().unwrap_or(45.0) as f32).to_radians();
                let outer_cos = (spot_rad * 0.5).cos();
                lookdev.extra_lights.push(GpuExtraLight {
                    kind: GpuLightKind::Spot,
                    position: pos_yup.to_array(),
                    direction: dir_yup.to_array(),
                    color: col,
                    intensity,
                    range: 20.0,
                    spot_inner_cos: (outer_cos + 0.1).min(1.0),
                    spot_outer_cos: outer_cos,
                    ..Default::default()
                });
            }
            _ => {}
        }
    }
    scene.set_lookdev_settings(lookdev);

    // Grease Pencil datablock.
    let mut db = GreasePencilDatablock::new(spec["id"].as_str().unwrap());
    if spec.get("armature").is_some_and(|v| !v.is_null()) {
        db.armature_entity = Some("ArmRig".to_string());
    }
    if !spec["materials"].as_array().expect("materials").is_empty() {
        db.materials.clear();
        db.material_styles.clear();
    }
    for m in spec["materials"].as_array().expect("materials") {
        let mname = m["name"].as_str().unwrap().to_string();
        db.materials.push(mname.clone());
        let stroke_style = match m["stroke_style"].as_str() {
            Some("TEXTURE") => scene_core::grease_pencil::GpMaterialPaintStyle::Texture,
            _ => scene_core::grease_pencil::GpMaterialPaintStyle::Solid,
        };
        let fill_style = match m["fill_style"].as_str() {
            Some("GRADIENT") => scene_core::grease_pencil::GpMaterialPaintStyle::Gradient,
            Some("TEXTURE") => scene_core::grease_pencil::GpMaterialPaintStyle::Texture,
            _ => scene_core::grease_pencil::GpMaterialPaintStyle::Solid,
        };
        let gradient_type = match m["gradient_type"].as_str() {
            Some("RADIAL") => scene_core::grease_pencil::GpMaterialGradientType::Radial,
            _ => scene_core::grease_pencil::GpMaterialGradientType::Linear,
        };
        let placement_mode = match m["placement_mode"].as_str() {
            Some("RADIUS") => scene_core::grease_pencil::GpMaterialPlacementMode::Radius,
            Some("COUNT") => scene_core::grease_pencil::GpMaterialPlacementMode::Count,
            Some("DENSITY") => scene_core::grease_pencil::GpMaterialPlacementMode::Density,
            Some("PER_POINT") => scene_core::grease_pencil::GpMaterialPlacementMode::PerPoint,
            _ => {
                if m["mode"].as_str() == Some("DOTS") || m["mode"].as_str() == Some("SQUARES") {
                    scene_core::grease_pencil::GpMaterialPlacementMode::Radius
                } else {
                    scene_core::grease_pencil::GpMaterialPlacementMode::PerPoint
                }
            }
        };
        let parse_tex = |v: &Value| -> Option<scene_core::grease_pencil::GpTextureImage> {
            let obj = v.as_object()?;
            let width = obj.get("width")?.as_u64()? as u32;
            let height = obj.get("height")?.as_u64()? as u32;
            let rgba: Vec<u8> = obj
                .get("rgba")?
                .as_array()?
                .iter()
                .map(|x| x.as_u64().unwrap_or(0).min(255) as u8)
                .collect();
            Some(scene_core::grease_pencil::GpTextureImage {
                width,
                height,
                rgba,
            })
        };
        let style = GpMaterialStyle {
            show_stroke: m["show_stroke"].as_bool().unwrap_or(true),
            show_fill: m["show_fill"].as_bool().unwrap_or(false),
            stroke_color: f32_arr4(&m["stroke_color"]),
            fill_color: f32_arr4(&m["fill_color"]),
            fill_opacity: 1.0,
            vertex_color_mix: m["vertex_color_mix"].as_f64().unwrap_or(1.0) as f32,
            stroke_style,
            fill_style,
            gradient_type,
            mix_color: m.get("mix_color").filter(|v| v.is_array()).map(f32_arr4).unwrap_or([0.1, 0.3, 0.95, 1.0]),
            mix_factor: m["mix_factor"].as_f64().unwrap_or(if fill_style == scene_core::grease_pencil::GpMaterialPaintStyle::Solid { 0.5 } else { 0.0 }) as f32,
            mix_stroke_factor: m["mix_stroke_factor"].as_f64().unwrap_or(0.0) as f32,
            gradient_start: m.get("gradient_start").filter(|v| v.is_array()).map(f32_arr4),
            gradient_end: m.get("gradient_end").filter(|v| v.is_array()).map(f32_arr4),
            texture_offset: [
                m["texture_offset"][0].as_f64().unwrap_or(-0.5) as f32,
                m["texture_offset"][1].as_f64().unwrap_or(0.0) as f32,
            ],
            texture_scale: [
                m["texture_scale"][0].as_f64().unwrap_or(1.0) as f32,
                m["texture_scale"][1].as_f64().unwrap_or(1.0) as f32,
            ],
            texture_angle: m["texture_angle"].as_f64().unwrap_or(0.0) as f32,
            texture_clamp: m["texture_clamp"].as_bool().unwrap_or(false),
            pixel_size: m["pixel_size"].as_f64().unwrap_or(100.0) as f32,
            placement_mode,
            placement_radius_spacing: m["placement_radius_spacing"].as_f64().unwrap_or(100.0) as f32,
            placement_count: m["placement_count"].as_u64().unwrap_or(1) as u32,
            placement_density: m["placement_density"].as_f64().unwrap_or(10.0) as f32,
            stroke_texture: parse_tex(&m["stroke_texture"]),
            fill_texture: parse_tex(&m["fill_texture"]),
        };
        db.material_styles.insert(mname, style);
    }
    for gs in spec["layer_groups"].as_array().expect("layer_groups") {
        db.layer_groups.push(GpLayerGroup {
            name: gs["name"].as_str().unwrap().to_string(),
            parent: gs["parent"].as_str().map(str::to_string),
            opacity: gs["opacity"].as_f64().unwrap_or(1.0) as f32,
            hide: gs["hide"].as_bool().unwrap_or(false),
            lock: false,
            pass_index: 0,
        });
    }
    let mut bone_names = db.bone_names.clone();
    for (dname, dstrokes) in spec["shared_drawings"].as_object().expect("shared_drawings") {
        let parsed: Vec<GpStroke> = dstrokes
            .as_array()
            .unwrap()
            .iter()
            .map(|sv| parse_stroke_spec(sv, &mut bone_names))
            .collect();
        db.add_shared_drawing(dname.clone(), parsed);
    }

    for lspec in spec["layers"].as_array().expect("layers") {
        let mut layer = GpLayer::new(lspec["name"].as_str().unwrap());
        layer.opacity = lspec["opacity"].as_f64().unwrap_or(1.0) as f32;
        layer.hide = lspec["hide"].as_bool().unwrap_or(false);
        layer.blend_mode = match lspec["blend_mode"].as_str().unwrap_or("REGULAR") {
            "ADD" => GpBlendMode::Add,
            "SUBTRACT" => GpBlendMode::Subtract,
            "MULTIPLY" => GpBlendMode::Multiply,
            "DIVIDE" => GpBlendMode::Divide,
            "HARDLIGHT" => GpBlendMode::HardLight,
            _ => GpBlendMode::None,
        };
        layer.parent_group = lspec["parent_group"].as_str().map(str::to_string);
        layer.pass_index = lspec["pass_index"].as_i64().unwrap_or(0) as i32;
        for mref in lspec["masks"].as_array().expect("masks") {
            layer.masks.push(GpLayerMask {
                layer_name: mref["layer_name"].as_str().unwrap().to_string(),
                invert: mref["invert"].as_bool().unwrap_or(false),
                hide: mref["hide"].as_bool().unwrap_or(false),
            });
        }
        let tr = f32_arr3(&lspec["translation"]);
        let rot = f32_arr3(&lspec["rotation_deg"]);
        let sc = f32_arr3(&lspec["scale"]);
        let lprops = GpLayerProps {
            translation: tr,
            rotation_deg: rot[2],
            scale: sc,
            opacity: layer.opacity,
        };
        for (fstr, fval) in lspec["frames"].as_object().expect("frames") {
            let fnum = fstr.parse::<i32>().expect("frame key");
            let strokes: Vec<GpStroke> = fval["strokes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|sv| parse_stroke_spec(sv, &mut bone_names))
                .collect();
            layer.frames.insert(
                fnum,
                GpFrame {
                    frame_number: fnum,
                    strokes,
                    props: lprops,
                    frame_type: GpKeyframeType::Keyframe,
                    duration: fval["duration"].as_i64().unwrap_or(0) as i32,
                    drawing_id: fval["drawing_id"].as_str().map(str::to_string),
                },
            );
        }
        db.add_layer(layer);
    }
    db.bone_names = bone_names;

    // Modifiers.
    for ms in spec["modifiers"].as_array().expect("modifiers") {
        let mut inf = GpInfluence::default();
        if let Some(ln) = ms.get("layer_name").and_then(|v| v.as_str()) {
            inf.layer_name = Some(ln.to_string());
        }
        if let Some(vg) = ms.get("vertex_group").and_then(|v| v.as_str()) {
            inf.vertex_group = Some(vg.to_string());
        }
        let modifier = match ms["type"].as_str().unwrap() {
            "SIMPLIFY" => {
                let (mode, tol) = match ms["mode"].as_str().unwrap() {
                    "FIXED" => (
                        GpSimplifyModeDb::Fixed {
                            step_exp: ms["step"].as_u64().unwrap_or(1) as u32,
                        },
                        0.0,
                    ),
                    "SAMPLE" => (
                        GpSimplifyModeDb::Sample {
                            spacing: ms["length"].as_f64().unwrap_or(0.2) as f32,
                        },
                        0.0,
                    ),
                    "MERGE" => (
                        GpSimplifyModeDb::Merge {
                            distance: ms["distance"].as_f64().unwrap_or(0.15) as f32,
                        },
                        0.0,
                    ),
                    _ => (
                        GpSimplifyModeDb::Adaptive,
                        ms["factor"].as_f64().unwrap_or(0.1) as f32,
                    ),
                };
                GpModifier::Simplify {
                    tolerance: tol,
                    mode,
                }
            }
            "SUBDIV" => GpModifier::Subdivide {
                spacing: 0.0,
                levels: ms["level"].as_u64().unwrap_or(1) as u8,
                catmull: ms["subdivision_type"].as_str() == Some("CATMULL_CLARK"),
            },
            "SMOOTH" => GpModifier::Smooth {
                iterations: ms["step"].as_u64().unwrap_or(1) as u32,
                position: ms["position"].as_bool().unwrap_or(true),
                radius_channel: ms["thickness"].as_bool().unwrap_or(false),
                color_channel: ms["strength"].as_bool().unwrap_or(false),
                keep_shape: ms["keep_shape"].as_bool().unwrap_or(false),
                smooth_ends: ms["smooth_ends"].as_bool().unwrap_or(false),
                factor: ms["factor"].as_f64().unwrap_or(1.0) as f32,
                smooth_opacity: ms["strength"].as_bool().unwrap_or(false),
            },
            "THICKNESS" => GpModifier::Thickness {
                factor: ms["thickness_factor"].as_f64().unwrap_or(1.0) as f32,
                use_weight_factor: ms["use_weight_factor"].as_bool().unwrap_or(false),
            },
            "OPACITY" => GpModifier::Opacity {
                factor: ms["color_factor"].as_f64().unwrap_or(1.0) as f32,
                additive_factor: true,
            },
            "OFFSET" => {
                let loc = f32_arr3(&ms["location"]);
                GpModifier::Offset {
                    distance: loc[2],
                    location: Some(loc),
                }
            }
            "NOISE" => GpModifier::Noise {
                scale: ms["noise_scale"].as_f64().unwrap_or(1.0) as f32,
                strength: ms["factor"].as_f64().unwrap_or(0.2) as f32,
                seed: ms["seed"].as_f64().unwrap_or(1.0) as f32,
                radius_strength: ms["factor_thickness"].as_f64().unwrap_or(0.0) as f32,
                opacity_strength: 0.0,
                step: 1,
                uv_rotation_strength: 0.0,
                blender_mode: true,
            },
            "DASH" => {
                let segs: Vec<(f32, f32)> = ms["segments"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|p| (p[0].as_f64().unwrap() as f32, p[1].as_f64().unwrap() as f32))
                    .collect();
                GpModifier::Dash {
                    on: segs.first().map(|s| s.0).unwrap_or(2.0),
                    off: segs.first().map(|s| s.1).unwrap_or(2.0),
                    cyclic: false,
                    segments: segs,
                    point_mode: true,
                }
            }
            "ARRAY" => GpModifier::Array {
                count: ms["count"].as_u64().unwrap_or(2) as usize,
                step: f32_arr3(&ms["constant_offset"]),
                relative_offset: [0.0; 3],
                rotation_deg: [0.0; 3],
                scale: [1.0, 1.0, 1.0],
                offset_material: None,
            },
            "MIRROR" => GpModifier::Mirror {
                axis: 'x',
                keep_original: true,
                axes: [
                    ms["use_axis_x"].as_bool().unwrap_or(false),
                    ms["use_axis_y"].as_bool().unwrap_or(false),
                    ms["use_axis_z"].as_bool().unwrap_or(false),
                ],
            },
            "MULTIPLY" => GpModifier::Multiply {
                factor: 1.0,
                duplicates: ms["duplicates"].as_u64().unwrap_or(1) as usize,
                distance: ms["distance"].as_f64().unwrap_or(0.1) as f32,
                offset: ms["offset"].as_f64().unwrap_or(0.0) as f32,
                fading: if ms["use_fade"].as_bool().unwrap_or(false) {
                    ms["fading_opacity"].as_f64().unwrap_or(0.5) as f32
                } else {
                    0.0
                },
                plane_normal: Some([0.0, 1.0, 0.0]),
                fade_opacity_radius_only: true,
            },
            "OUTLINE" => GpModifier::Outline {
                thickness: (ms["thickness"].as_f64().unwrap_or(10.0) as f32).max(1.0) * 0.0005,
                keep_shape: ms["keep_shape"].as_bool().unwrap_or(false),
                view_dir: [0.0, -1.0, 0.0],
                subdiv: ms["subdivision"].as_u64().unwrap_or(0) as u8,
                unified_outline: true,
            },
            "BUILD" => GpModifier::Build {
                mode: match ms["mode"].as_str().unwrap_or("SEQUENTIAL") {
                    "CONCURRENT" => GpBuildMode::Concurrent,
                    "ADDITIVE" => GpBuildMode::Additive,
                    _ => GpBuildMode::Sequential,
                },
                start_frame: ms["start_frame"].as_f64().unwrap_or(1.0) as i32,
                end_frame: ms["end_frame"].as_f64().unwrap_or(10.0) as i32,
                fade: false,
                discrete_points: true,
            },
            "LENGTH" => GpModifier::LengthTrim {
                max_length: 1.0 + ms["end_factor"].as_f64().unwrap_or(0.0) as f32,
                start_factor: ms["start_factor"].as_f64().unwrap_or(0.0) as f32,
                end_factor: ms["end_factor"].as_f64().unwrap_or(0.0) as f32,
            },
            "ENVELOPE" => GpModifier::Envelope {
                amplitude: ms["spread"].as_f64().unwrap_or(2.0) as f32 * 0.05,
                deform: true,
                fills: false,
                segments: false,
                spread: ms["spread"].as_i64().unwrap_or(2) as i32,
            },
            "HOOK" => GpModifier::Hook {
                center: f32_arr3(&ms["center"]),
                falloff_radius: ms["falloff_radius"].as_f64().unwrap_or(1.0) as f32,
                translation: f32_arr3(&ms["translation"]),
                force: ms["force"].as_f64().unwrap_or(0.5) as f32,
                smooth_falloff: true,
            },
            "LATTICE" => {
                let lat = spec["lattice"].as_object().expect("lattice spec");
                let bmin = f32_arr3(&lat["bounds_min"]);
                let bmax = f32_arr3(&lat["bounds_max"]);
                let dz = lat["top_z_shift"].as_f64().unwrap_or(0.0);
                let dx = lat["top_x_shear"].as_f64().unwrap_or(0.0);
                let obj = LatticeObject::new(
                    "ParityLattice",
                    [1, 1, 1],
                    geometry::core::math::Vec3::new(bmin[0] as f64, bmin[1] as f64, bmin[2] as f64),
                    geometry::core::math::Vec3::new(bmax[0] as f64, bmax[1] as f64, bmax[2] as f64),
                )
                .unwrap();
                let mut cps: Vec<[f64; 3]> = obj.points.iter().map(|p| [p.x, p.y, p.z]).collect();
                for cp in &mut cps {
                    if cp[2] > 0.0 {
                        cp[2] += dz;
                        cp[0] += dx;
                    }
                }
                GpModifier::Lattice {
                    bounds_min: [bmin[0] as f64, bmin[1] as f64, bmin[2] as f64],
                    bounds_max: [bmax[0] as f64, bmax[1] as f64, bmax[2] as f64],
                    dims: [1, 1, 1],
                    control_points: cps,
                    bspline: true,
                }
            }
            "SHRINKWRAP" => GpModifier::Shrinkwrap {
                target_entity: ms["target"].as_str().unwrap().to_string(),
                mode: GpShrinkwrapModeDb::NearestSurface,
                offset: ms["offset"].as_f64().unwrap_or(0.05) as f32,
            },
            "COLOR" => GpModifier::Color {
                color: [1.0; 4],
                factor: 0.0,
                hue_shift: ms["hue"].as_f64().unwrap_or(0.5) as f32 - 0.5,
            },
            "TINT" => GpModifier::Tint {
                tint: [
                    ms["color"][0].as_f64().unwrap() as f32,
                    ms["color"][1].as_f64().unwrap() as f32,
                    ms["color"][2].as_f64().unwrap() as f32,
                    ms["factor"].as_f64().unwrap_or(0.5) as f32,
                ],
                stops: Vec::new(),
                apply_to_fill: true,
                preserve_alpha: true,
            },
            "VERTEX_WEIGHT_PROXIMITY" => GpModifier::WeightProximity {
                center: f32_arr3(&ms["center"]),
                radius: ms["distance_end"].as_f64().unwrap_or(1.0) as f32,
                group: ms["target_vertex_group"].as_str().unwrap().to_string(),
                invert: false,
                multiply: false,
                distance_start: Some(ms["distance_start"].as_f64().unwrap_or(0.0) as f32),
            },
            "VERTEX_WEIGHT_ANGLE" => GpModifier::WeightAngle {
                power: 1.0,
                group: ms["target_vertex_group"].as_str().unwrap().to_string(),
                invert: false,
                multiply: false,
                min_angle_deg: Some(ms["min_angle_deg"].as_f64().unwrap_or(15.0) as f32),
            },
            "TEXTURE" => GpModifier::Texture {
                scale: ms["uv_scale"].as_f64().unwrap_or(1.0) as f32,
                invert: false,
                uv_offset: Some(ms["uv_offset"].as_f64().unwrap_or(0.0) as f32),
            },
            "GN_RADIUS_SCALE" => {
                use geometry::nodes::{FieldExpr, GeoNodeKind, GeometryNodeGraph};
                let target_r = ms["radius"].as_f64().unwrap_or(0.1);
                let mut nodes = BTreeMap::new();
                nodes.insert(
                    "in".to_string(),
                    GeoNodeKind::ExternalGreasePencil {
                        input_key: "Geometry".to_string(),
                    },
                );
                nodes.insert(
                    "g2c".to_string(),
                    GeoNodeKind::GreasePencilToAttributedCurves {
                        grease_pencil: "in".to_string(),
                        all_strokes: true,
                    },
                );
                nodes.insert(
                    "sr".to_string(),
                    GeoNodeKind::SetCurveRadius {
                        curve: "g2c".to_string(),
                        field: Box::new(FieldExpr::Const { value: target_r }),
                    },
                );
                nodes.insert(
                    "c2g".to_string(),
                    GeoNodeKind::CurvesToGreasePencil {
                        curve: "sr".to_string(),
                    },
                );
                GpModifier::GeometryNodes {
                    graph_name: "GN_Radius".to_string(),
                    inline_graph: Some(GeometryNodeGraph {
                        nodes,
                        output_node: "c2g".to_string(),
                    }),
                }
            }
            "ARMATURE" => GpModifier::Armature {
                invert_vertex_group: false,
                use_bone_envelopes: false,
                preserve_volume: true,
            },
            "LINEART" => GpModifier::LineArt {
                params: GpLineArtParams {
                    crease_deg: ms["crease_deg"].as_f64().unwrap_or(30.0) as f32,
                    target_entity: ms["target_object"].as_str().map(str::to_string),
                    radius: ms["radius"].as_f64().unwrap_or(0.025) as f32,
                    ..Default::default()
                },
            },
            "TIME" => GpModifier::TimeOffset {
                frames: ms["offset"].as_i64().unwrap_or(0) as i32,
                mode: GpTimeModeDb::Regular,
                scale: 1.0,
                map: Vec::new(),
                chain_segments: Vec::new(),
            },
            other => panic!("unsupported modifier {other}"),
        };
        db.modifier_stack.modifiers.push(GpModifierEntry {
            modifier,
            influence: inf,
        });
    }

    // Shader FX.
    for fs in spec["shader_fx"].as_array().expect("shader_fx") {
        let effect = match fs["type"].as_str().unwrap() {
            "FX_BLUR" => GpShaderFx::Blur {
                radius: fs["size"][0].as_f64().unwrap_or(8.0) as f32,
            },
            "FX_GLOW" => GpShaderFx::Glow {
                radius: fs["size"][0].as_f64().unwrap_or(10.0) as f32,
                strength: fs["opacity"].as_f64().unwrap_or(1.0) as f32,
                color: f32_arr4(&fs["color"]),
            },
            "FX_SHADOW" => GpShaderFx::Shadow {
                offset: [
                    fs["offset"][0].as_f64().unwrap_or(10.0) as f32,
                    fs["offset"][1].as_f64().unwrap_or(-10.0) as f32,
                    0.0,
                ],
                strength: fs["color"][3].as_f64().unwrap_or(0.8) as f32,
                blur_radius: fs["blur"][0].as_f64().unwrap_or(5.0) as f32,
            },
            "FX_PIXEL" => GpShaderFx::Pixelize {
                cell_size: fs["size"][0].as_f64().unwrap_or(8.0) as f32,
            },
            "FX_WAVE" => GpShaderFx::Wave {
                amplitude: fs["amplitude"].as_f64().unwrap_or(10.0) as f32,
                frequency: 1.0 / (fs["period"].as_f64().unwrap_or(40.0) as f32).max(1.0),
                phase: fs["phase"].as_f64().unwrap_or(0.0) as f32,
            },
            "FX_SWIRL" => GpShaderFx::Swirl {
                angle_deg: fs["angle_deg"].as_f64().unwrap_or(45.0) as f32,
                radius: fs["radius_px"].as_f64().unwrap_or(100.0) as f32,
            },
            "FX_FLIP" => GpShaderFx::Flip {
                axis: if fs["vertical"].as_bool().unwrap_or(false) {
                    GpFlipAxis::Y
                } else {
                    GpFlipAxis::X
                },
            },
            "FX_COLORIZE" => GpShaderFx::Colorize {
                hue_shift_deg: 0.0,
                saturation: 0.0,
            },
            "FX_RIM" => {
                let rc = f32_arr3(&fs["rim_color"]);
                GpShaderFx::Rim {
                    strength: 1.0,
                    color: [rc[0], rc[1], rc[2], 1.0],
                    offset: None,
                    blur: None,
                    mask_color: None,
                }
            }
            other => panic!("unsupported shader fx {other}"),
        };
        db.shader_fx.effects.push(GpShaderFxEntry {
            effect,
            enabled: true,
        });
    }

    scene.register_grease_pencil(db);

    let cam_v = &spec["camera"];
    let cam = render_gpu::Camera3D {
        eye: zup_to_yup(f32_arr3(&cam_v["eye"])),
        target: zup_to_yup(f32_arr3(&cam_v["target"])),
        up: zup_to_yup(f32_arr3(&cam_v["up"])).normalize(),
        fov_deg: cam_v["fov_deg"].as_f64().unwrap_or(38.0) as f32,
        roll_deg: 0.0,
        near: cam_v["near"].as_f64().unwrap_or(0.05) as f32,
        far: cam_v["far"].as_f64().unwrap_or(120.0) as f32,
        ortho_height: cam_v["ortho_height"].as_f64().map(|v| v as f32),
    };
    (scene, cam, main_sun, render_meshes)
}

fn compare_geometry(spec: &Value, blender_json: &Value, evaluated: &[scene_core::unified_scene::EvaluatedGpStroke]) -> GeomComparison {
    let checked = spec["check_geometry"].as_bool().unwrap_or(true);
    let b_layers = blender_json["layers"].as_array().expect("b layers");

    // Group visible Aetheria evaluated strokes by layer_index (Blender depsgraph hides `hide=true` mask layers).
    let mut a_by_layer: BTreeMap<usize, Vec<&scene_core::unified_scene::EvaluatedGpStroke>> = BTreeMap::new();
    let mut visible_count = 0usize;
    let mut visible_points = 0usize;
    for ev in evaluated.iter().filter(|ev| ev.layer_visible) {
        a_by_layer.entry(ev.layer_index).or_default().push(ev);
        visible_count += 1;
        visible_points += ev.stroke.points.len();
    }

    let b_layer_count = b_layers.iter().filter(|l| !l["hide"].as_bool().unwrap_or(false)).count();
    let a_layer_count = spec["layers"]
        .as_array()
        .map(|a| a.iter().filter(|l| !l["hide"].as_bool().unwrap_or(false)).count())
        .unwrap_or(0);
    let b_stroke_count: usize = b_layers
        .iter()
        .filter(|l| !l["hide"].as_bool().unwrap_or(false))
        .map(|l| l["strokes"].as_array().map(|s| s.len()).unwrap_or(0))
        .sum();
    let a_stroke_count = visible_count;
    let b_point_count: usize = b_layers
        .iter()
        .filter(|l| !l["hide"].as_bool().unwrap_or(false))
        .flat_map(|l| l["strokes"].as_array().unwrap().iter())
        .map(|s| s["points"].as_array().map(|p| p.len()).unwrap_or(0))
        .sum();
    let a_point_count = visible_points;

    let mut max_pos_err = 0.0_f64;
    let mut pos_err_sum = 0.0_f64;
    let mut pos_samples = 0usize;
    let mut max_rad_err = 0.0_f64;
    let mut max_op_err = 0.0_f64;
    let mut max_col_err = 0.0_f64;
    let mut notes = Vec::new();

    if b_stroke_count != a_stroke_count {
        notes.push(format!(
            "stroke count mismatch: blender={b_stroke_count}, aetheria={a_stroke_count}"
        ));
    }
    if b_point_count != a_point_count {
        notes.push(format!(
            "point count mismatch: blender={b_point_count}, aetheria={a_point_count}"
        ));
    }

    let is_lineart = spec["modifiers"]
        .as_array()
        .is_some_and(|m| m.iter().any(|x| x["type"] == "LINEART"));
    for (li, bl) in b_layers.iter().enumerate() {
        let b_strokes = bl["strokes"].as_array().unwrap();
        let a_strokes = a_by_layer.get(&li).map(|v| v.as_slice()).unwrap_or(&[]);
        for (si, (bs, ae)) in b_strokes.iter().zip(a_strokes.iter()).enumerate() {
            let b_pts = bs["points"].as_array().unwrap();
            let a_pts = &ae.stroke.points;
            if bs["cyclic"].as_bool() != Some(ae.stroke.cyclic) {
                notes.push(format!("layer {li} stroke {si}: cyclic mismatch"));
            }
            let min_pts = b_pts.len().min(a_pts.len());
            // For closed LineArt chains where the loop starting vertex depends on edge order,
            // align the closed ring rotation (both directions) before comparing point attributes.
            let perm: Vec<usize> = if is_lineart && b_pts.len() == a_pts.len() && min_pts >= 4 {
                let b0 = [
                    b_pts[0]["position"][0].as_f64().unwrap(),
                    b_pts[0]["position"][1].as_f64().unwrap(),
                    b_pts[0]["position"][2].as_f64().unwrap(),
                ];
                let bl_last = [
                    b_pts[min_pts - 1]["position"][0].as_f64().unwrap(),
                    b_pts[min_pts - 1]["position"][1].as_f64().unwrap(),
                    b_pts[min_pts - 1]["position"][2].as_f64().unwrap(),
                ];
                let d_close = ((b0[0] - bl_last[0]).powi(2)
                    + (b0[1] - bl_last[1]).powi(2)
                    + (b0[2] - bl_last[2]).powi(2))
                .sqrt();
                let ring_m = if d_close < 1e-3 { min_pts - 1 } else { 0 };
                if ring_m >= 3 {
                    let mut best_max = f64::INFINITY;
                    let mut best_perm: Vec<usize> = (0..min_pts).collect();
                    for rev in [false, true] {
                        for shift in 0..ring_m {
                            let mut cand = Vec::with_capacity(min_pts);
                            for k in 0..min_pts {
                                let rk = k % ring_m;
                                let idx = if rev {
                                    (shift + ring_m - rk) % ring_m
                                } else {
                                    (shift + rk) % ring_m
                                };
                                cand.push(idx);
                            }
                            let mx = (0..min_pts)
                                .map(|pi| {
                                    let bp = &b_pts[pi];
                                    let ap = &a_pts[cand[pi]];
                                    let dx = bp["position"][0].as_f64().unwrap() - ap.co[0] as f64;
                                    let dy = bp["position"][1].as_f64().unwrap() - ap.co[1] as f64;
                                    let dz = bp["position"][2].as_f64().unwrap() - ap.co[2] as f64;
                                    (dx * dx + dy * dy + dz * dz).sqrt()
                                })
                                .fold(0.0_f64, f64::max);
                            if mx < best_max {
                                best_max = mx;
                                best_perm = cand;
                            }
                        }
                    }
                    best_perm
                } else {
                    (0..min_pts).collect()
                }
            } else {
                (0..min_pts).collect()
            };
            for pi in 0..min_pts {
                let bp = &b_pts[pi];
                let ap = &a_pts[perm[pi]];
                let dx = bp["position"][0].as_f64().unwrap() - ap.co[0] as f64;
                let dy = bp["position"][1].as_f64().unwrap() - ap.co[1] as f64;
                let dz = bp["position"][2].as_f64().unwrap() - ap.co[2] as f64;
                let dp = (dx * dx + dy * dy + dz * dz).sqrt();
                max_pos_err = max_pos_err.max(dp);
                pos_err_sum += dp;
                pos_samples += 1;

                let dr = (bp["radius"].as_f64().unwrap() - ap.effective_radius() as f64).abs();
                max_rad_err = max_rad_err.max(dr);
                let do_p = (bp["opacity"].as_f64().unwrap() - ap.opacity as f64).abs();
                max_op_err = max_op_err.max(do_p);
                for ch in 0..4 {
                    let bv = bp["color"][ch].as_f64().unwrap();
                    if is_lineart && ch == 3 && bv == 0.0 {
                        continue;
                    }
                    let dc = (bv - ap.color[ch] as f64).abs();
                    max_col_err = max_col_err.max(dc);
                }
            }
        }
    }

    GeomComparison {
        checked,
        blender_layers: b_layer_count,
        aetheria_layers: a_layer_count,
        blender_strokes: b_stroke_count,
        aetheria_strokes: a_stroke_count,
        blender_points: b_point_count,
        aetheria_points: a_point_count,
        layer_mismatch: b_layer_count != a_layer_count,
        stroke_count_mismatch: b_stroke_count != a_stroke_count,
        point_count_mismatch: b_point_count != a_point_count,
        max_pos_err,
        mean_pos_err: if pos_samples > 0 {
            pos_err_sum / pos_samples as f64
        } else {
            0.0
        },
        max_rad_err,
        max_opacity_err: max_op_err,
        max_color_err: max_col_err,
        notes,
    }
}

#[test]
fn direct_blender_gp_parity_suite() {
    let root = repo_root();
    let golden_dir = root.join("benchmarks/gp_parity/golden");
    let actual_dir = root.join("benchmarks/gp_parity/actual");
    std::fs::create_dir_all(&actual_dir).expect("mkdir actual");

    let manifest_path = golden_dir.join("manifest.json");
    assert!(
        manifest_path.is_file(),
        "Missing Blender golden manifest at {}; run generate_blender_gp_fixtures.py first",
        manifest_path.display()
    );
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
    let only_filter: Option<Vec<String>> = std::env::var("GP_PARITY_ONLY").ok().map(|s| {
        s.split(',')
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect()
    });
    let report_only = std::env::var("GP_PARITY_REPORT_ONLY").ok().as_deref() == Some("1");

    let mut gpu = render_gpu::renderer::RigRenderer::new().expect("wgpu renderer");
    gpu.set_render_profile(render_gpu::renderer::RenderProfile::NprV3);

    let mut reports: Vec<ScenarioReport> = Vec::new();
    for entry in manifest["scenarios"].as_array().unwrap() {
        let sid = entry["id"].as_str().unwrap().to_string();
        if let Some(ref f) = only_filter {
            if !f.contains(&sid) {
                continue;
            }
        }
        let spec: Value = serde_json::from_str(
            &std::fs::read_to_string(golden_dir.join(entry["input_file"].as_str().unwrap()))
                .unwrap(),
        )
        .unwrap();
        let blender_json: Value = serde_json::from_str(
            &std::fs::read_to_string(golden_dir.join(entry["blender_json"].as_str().unwrap()))
                .unwrap(),
        )
        .unwrap();
        let (bw, bh, blender_rgba) =
            load_png_rgba(&golden_dir.join(entry["blender_png"].as_str().unwrap()));

        let (scene, cam, sun, render_meshes) = build_aetheria_scene(&spec);
        let time_s = spec["frame"].as_f64().unwrap_or(0.0) as f32 / GP_DEFAULT_FPS;

        let (eval_frame, gpu_rgba) = if render_meshes {
            scene
                .render_frame_rgba(&mut gpu, bw, bh, &cam, time_s, [0.0, 0.0, 0.0, 0.0], sun)
                .expect("render_frame_rgba")
        } else {
            scene
                .render_gp_aov_rgba(&mut gpu, bw, bh, &cam, time_s, sun)
                .expect("render_gp_aov_rgba")
        };

        let (_, cpu_rgba) = if render_meshes {
            let (f, rgba, _) = scene
                .render_frame_with_backend_raw_ex(
                    RenderBackend::JolteonCpu {
                        path_traced: false,
                        spp: 1,
                    },
                    None,
                    bw,
                    bh,
                    &cam,
                    time_s,
                    [0.0, 0.0, 0.0, 0.0],
                    sun,
                    &Default::default(),
                )
                .expect("cpu render");
            (f, rgba)
        } else {
            scene
                .render_gp_aov_cpu_rgba(bw, bh, &cam, time_s, sun)
                .expect("render_gp_aov_cpu_rgba")
        };

        save_png_rgba(&actual_dir.join(format!("{sid}.gpu.png")), bw, bh, &gpu_rgba);
        save_png_rgba(&actual_dir.join(format!("{sid}.cpu.png")), bw, bh, &cpu_rgba);
        let eval_dump: Vec<Value> = eval_frame
            .gp_strokes
            .iter()
            .map(|ev| {
                serde_json::json!({
                    "datablock": ev.datablock,
                    "layer_index": ev.layer_index,
                    "layer_visible": ev.layer_visible,
                    "blend_mode": ev.blend_mode,
                    "material": ev.material,
                    "props": ev.props,
                    "stroke": ev.stroke,
                })
            })
            .collect();
        std::fs::write(
            actual_dir.join(format!("{sid}.aetheria.json")),
            serde_json::to_string_pretty(&eval_dump).unwrap(),
        )
        .unwrap();

        let geom = compare_geometry(&spec, &blender_json, &eval_frame.gp_strokes);
        let gpu_vs_b = compute_pixel_metrics(&gpu_rgba, &blender_rgba, bw, bh);
        let cpu_vs_b = compute_pixel_metrics(&cpu_rgba, &blender_rgba, bw, bh);
        let gpu_vs_c = compute_pixel_metrics(&gpu_rgba, &cpu_rgba, bw, bh);

        let mut svg_note = None;
        if spec.get("extra_op").and_then(|v| v.as_str()) == Some("svg_export") {
            let db = scene.grease_pencil_datablocks.get(&sid).unwrap();
            let svg = gp_export_svg_with_camera(
                db,
                spec["frame"].as_i64().unwrap_or(0) as i32,
                Some((&cam, bw as f32, bh as f32)),
            );
            std::fs::write(actual_dir.join(format!("{sid}.aetheria.svg")), &svg).unwrap();
            svg_note = Some(format!(
                "blender_has_path={:?}, aetheria_has_path={}",
                blender_json["svg_has_path"],
                svg.contains("<path")
            ));
        }

        let mut failures = Vec::new();
        if geom.checked {
            if geom.stroke_count_mismatch {
                failures.push(format!(
                    "stroke count blender={} aetheria={}",
                    geom.blender_strokes, geom.aetheria_strokes
                ));
            }
            if geom.point_count_mismatch {
                failures.push(format!(
                    "point count blender={} aetheria={}",
                    geom.blender_points, geom.aetheria_points
                ));
            }
            if geom.max_pos_err > 0.02 {
                failures.push(format!("max_pos_err={:.4}m", geom.max_pos_err));
            }
            if geom.max_rad_err > 0.01 {
                failures.push(format!("max_rad_err={:.4}m", geom.max_rad_err));
            }
            if geom.max_opacity_err > 0.02 {
                failures.push(format!("max_opacity_err={:.4}", geom.max_opacity_err));
            }
            if geom.max_color_err > 0.05 {
                failures.push(format!("max_color_err={:.4}", geom.max_color_err));
            }
        }
        if spec["check_pixels"].as_bool().unwrap_or(true) {
            if gpu_vs_b.ssim < 0.85 {
                failures.push(format!("gpu_ssim={:.4} (<0.85)", gpu_vs_b.ssim));
            }
            if gpu_vs_b.fg_de2000 > 8.0 {
                failures.push(format!("gpu_fg_de2000={:.2} (>8.0)", gpu_vs_b.fg_de2000));
            }
        }

        let gap_reason = spec
            .get("gap_reason")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let status = if gap_reason.is_some() {
            "GAP"
        } else if failures.is_empty() {
            "PASS"
        } else if gpu_vs_b.ssim >= 0.65 && !geom.stroke_count_mismatch {
            "PARTIAL"
        } else {
            "FAIL"
        };

        println!(
            "[{status:7}] {sid:<30} | g_pts={:>3}/{:<3} pos={:.4} rad={:.4} | GPU_vs_B ssim={:.4} psnr={:.1} mae={:.3} de={:.2} fg_de={:.2} | CPU_vs_B ssim={:.4} de={:.2}",
            geom.aetheria_points,
            geom.blender_points,
            geom.max_pos_err,
            geom.max_rad_err,
            gpu_vs_b.ssim,
            gpu_vs_b.psnr_db,
            gpu_vs_b.mae_norm,
            gpu_vs_b.mean_de2000,
            gpu_vs_b.fg_de2000,
            cpu_vs_b.ssim,
            cpu_vs_b.mean_de2000,
        );

        reports.push(ScenarioReport {
            id: sid,
            category: spec["category"].as_str().unwrap().to_string(),
            title: spec["title"].as_str().unwrap().to_string(),
            status: status.to_string(),
            gap_reason,
            geometry: geom,
            gpu_vs_blender: Some(gpu_vs_b),
            cpu_vs_blender: Some(cpu_vs_b),
            gpu_vs_cpu: Some(gpu_vs_c),
            svg_note,
            failure_reasons: failures,
        });
    }

    let summary = serde_json::json!({
        "blender_version": manifest["blender_version"],
        "blender_build_hash": manifest["blender_build_hash"],
        "total": reports.len(),
        "pass": reports.iter().filter(|r| r.status == "PASS").count(),
        "partial": reports.iter().filter(|r| r.status == "PARTIAL").count(),
        "fail": reports.iter().filter(|r| r.status == "FAIL").count(),
        "gap": reports.iter().filter(|r| r.status == "GAP").count(),
        "scenarios": reports,
    });
    std::fs::write(
        actual_dir.join("blender_parity_report.json"),
        serde_json::to_string_pretty(&summary).unwrap(),
    )
    .unwrap();

    assert!(
        !reports.is_empty() && reports.iter().any(|r| r.gpu_vs_blender.is_some()),
        "GP Blender parity executed 0 scenario comparisons"
    );

    if !report_only {
        let strict_all = std::env::var("GP_PARITY_STRICT").ok().as_deref() == Some("1");
        struct KnownDeltaBudget {
            id: &'static str,
            max_pos_err_m: f64,
            max_rad_err_m: f64,
            min_ssim: f64,
            max_fg_de2000: f64,
            reason: &'static str,
        }
        const KNOWN_DELTA_BUDGETS: &[KnownDeltaBudget] = &[
            KnownDeltaBudget {
                id: "15_depth_order_3d_occlusion",
                max_pos_err_m: 1e-4,
                max_rad_err_m: 1e-4,
                min_ssim: 0.96,
                max_fg_de2000: 9.0,
                reason: "render_gpu/src/pipeline/gp_strokes.rs sub-pixel depth AA vs Blender EEVEE 16-sample TAA",
            },
            KnownDeltaBudget {
                id: "20d_mod_noise",
                max_pos_err_m: 0.05,
                max_rad_err_m: 0.035,
                min_ssim: 0.94,
                max_fg_de2000: 25.0,
                reason: "scene-core/src/grease_pencil/modifiers.rs SplitMix64 hash vs Blender BLI_noise::perlin table",
            },
            KnownDeltaBudget {
                id: "25_mod_outline",
                max_pos_err_m: 1e-4,
                max_rad_err_m: 1e-4,
                min_ssim: 0.98,
                max_fg_de2000: 10.5,
                reason: "scene-core/src/grease_pencil/modifiers.rs perimeter outline AA edge vs Blender EEVEE TAA",
            },
            KnownDeltaBudget {
                id: "29b_mod_weight_prox",
                max_pos_err_m: 1e-4,
                max_rad_err_m: 1e-4,
                min_ssim: 0.99,
                max_fg_de2000: 8.2,
                reason: "hardware GPU passes at fg_de=7.97; CI WARP software rasterizer reaches 8.00 at stroke edge",
            },
            KnownDeltaBudget {
                id: "31_mod_lineart",
                max_pos_err_m: 1e-4,
                max_rad_err_m: 1e-4,
                min_ssim: 0.98,
                max_fg_de2000: 10.0,
                reason: "LineArt edge-detection AA stroke thickness vs Blender EEVEE 16-sample TAA",
            },
            KnownDeltaBudget {
                id: "34d_fx_pixelize",
                max_pos_err_m: 1e-4,
                max_rad_err_m: 1e-4,
                min_ssim: 0.91,
                max_fg_de2000: 15.0,
                reason: "render_gpu/src/pipeline/gp_fx.rs Pixelize crisp 3x3 cell box vs Blender FX_PIXEL use_antialiasing halo",
            },
            KnownDeltaBudget {
                id: "36c_material_texture",
                max_pos_err_m: 1e-4,
                max_rad_err_m: 1e-4,
                min_ssim: 0.955,
                max_fg_de2000: 9.2,
                reason: "render_gpu/src/pipeline/gp_strokes.rs texture edge AA filtering vs Blender EEVEE TAA",
            },
        ];

        let mut blocking = Vec::new();
        for r in &reports {
            if r.status == "FAIL" {
                blocking.push(format!("{} [FAIL]: {:?}", r.id, r.failure_reasons));
            } else if r.status == "PARTIAL" {
                let ssim = r.gpu_vs_blender.as_ref().map(|m| m.ssim).unwrap_or(0.0);
                let fg_de = r.gpu_vs_blender.as_ref().map(|m| m.fg_de2000).unwrap_or(f64::INFINITY);
                let budget = KNOWN_DELTA_BUDGETS.iter().find(|b| b.id == r.id);
                match (strict_all, budget) {
                    (false, Some(b)) => {
                        if r.geometry.max_pos_err > b.max_pos_err_m
                            || r.geometry.max_rad_err > b.max_rad_err_m
                            || ssim < b.min_ssim
                            || fg_de > b.max_fg_de2000
                        {
                            blocking.push(format!(
                                "{} [KNOWN DELTA BUDGET EXCEEDED ({})]: pos={:.4}<= {:.4}, rad={:.4}<={:.4}, ssim={:.4}>={:.4}, fg_de={:.2}<={:.2}; {:?}",
                                r.id,
                                b.reason,
                                r.geometry.max_pos_err,
                                b.max_pos_err_m,
                                r.geometry.max_rad_err,
                                b.max_rad_err_m,
                                ssim,
                                b.min_ssim,
                                fg_de,
                                b.max_fg_de2000,
                                r.failure_reasons
                            ));
                        }
                    }
                    _ => {
                        blocking.push(format!(
                            "{} [REGRESSION PARTIAL]: {:?}",
                            r.id, r.failure_reasons
                        ));
                    }
                }
            }
        }
        assert!(
            blocking.is_empty(),
            "Blender GP parity gate failed on {} scenarios:\n{}",
            blocking.len(),
            blocking.join("\n")
        );
    }
}
