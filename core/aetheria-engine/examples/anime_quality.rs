//! Prompt 30 Anime 3D Character Quality Benchmark & Gate Harness.
//!
//! Evaluates `benchmarks/anime-quality/fixtures/{chibi_mage,anime_ranger}.forma` through
//! `FormaSceneSession` -> `forma_auto_rig_scene` -> `LoadedGltfModel` -> `RigRenderer`,
//! measures Q1–Q6 + R2/R4/R5, writes `benchmarks/anime-quality/report.json`, yaw PNGs,
//! and contact sheets `benchmarks/anime-quality/sheets/{phase}_{fixture}.png`.

use aetheria_engine::studio::character_preview::{
    forma_auto_rig_scene_with_materials, render_rigged_character_preview_png,
};
use aetheria_render::oklab::{hue_diff_deg, linear_rgb_to_oklab, srgb_u8_to_oklab};
use aetheria_render::parametric::forma_bridge::{
    forma_contact, poly_mesh_to_mesh_data, Dialect, FormaSceneSession,
};
use aetheria_render::rigged_glb::verify_rigged_glb_bytes;
use aetheria_render::{
    emit_gltf_actor, encode_rgba_png, ensure_shared_meshes, rasterize_face_rgba, Camera3D,
    FaceState, LoadedGltfModel, MeshData, RigRenderer,
};
use glam::{Mat4, Vec3, Vec4};
use material_core::PresetRegistry;
use material_lang::load_sidecar_material_system;
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn hash_bytes(b: &[u8]) -> String {
    let mut h = DefaultHasher::new();
    b.hash(&mut h);
    format!("{:016x}", h.finish())
}

fn parse_glb_json(glb: &[u8]) -> Option<Value> {
    if glb.len() < 20 || &glb[0..4] != b"glTF" {
        return None;
    }
    let jlen = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    if 20 + jlen > glb.len() {
        return None;
    }
    serde_json::from_slice(&glb[20..20 + jlen]).ok()
}

fn mesh_aabb(m: &MeshData) -> ([f32; 3], [f32; 3]) {
    let mut mn = [f32::INFINITY; 3];
    let mut mx = [f32::NEG_INFINITY; 3];
    for v in &m.vertices {
        for k in 0..3 {
            mn[k] = mn[k].min(v.pos[k]);
            mx[k] = mx[k].max(v.pos[k]);
        }
    }
    (mn, mx)
}

fn project_pt(vp: Mat4, p: Vec3, w: u32, h: u32) -> Option<(i32, i32)> {
    let c = vp * Vec4::new(p.x, p.y, p.z, 1.0);
    if c.w.abs() < 1e-5 {
        return None;
    }
    let ndc = c.truncate() / c.w;
    let x = ((ndc.x * 0.5 + 0.5) * w as f32).round() as i32;
    let y = ((0.5 - ndc.y * 0.5) * h as f32).round() as i32;
    Some((x, y))
}

fn avg_luma_roi(
    rgba: &[u8],
    w: u32,
    h: u32,
    cx: i32,
    cy: i32,
    rad: i32,
    bg: [u8; 3],
) -> Option<f32> {
    let mut sum = 0.0f32;
    let mut cnt = 0u32;
    for y in (cy - rad).max(0)..=(cy + rad).min(h as i32 - 1) {
        for x in (cx - rad).max(0)..=(cx + rad).min(w as i32 - 1) {
            let i = ((y as u32 * w + x as u32) * 4) as usize;
            let rgb = [rgba[i], rgba[i + 1], rgba[i + 2]];
            let bd = (rgb[0] as i32 - bg[0] as i32).abs()
                + (rgb[1] as i32 - bg[1] as i32).abs()
                + (rgb[2] as i32 - bg[2] as i32).abs();
            if bd > 18 {
                sum += srgb_u8_to_oklab(rgb).l;
                cnt += 1;
            }
        }
    }
    (cnt > 0).then(|| sum / cnt as f32)
}

fn count_dark_outline_px(rgba: &[u8], w: u32, h: u32) -> usize {
    let mut c = 0usize;
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            if rgba[i] < 85 && rgba[i + 1] < 80 && rgba[i + 2] < 85 {
                c += 1;
            }
        }
    }
    c
}

fn measure_head_jaw_ratio(head: &MeshData) -> f32 {
    let (mn, mx) = mesh_aabb(head);
    let h = (mx[1] - mn[1]).max(1e-4);
    let max_w = (mx[0] - mn[0]).max(1e-4);
    let y_target = mn[1] + h * 0.15;
    let band = h * 0.04;
    let mut x_min = f32::INFINITY;
    let mut x_max = f32::NEG_INFINITY;
    for v in &head.vertices {
        if (v.pos[1] - y_target).abs() <= band {
            x_min = x_min.min(v.pos[0]);
            x_max = x_max.max(v.pos[0]);
        }
    }
    if x_min.is_finite() && x_max > x_min {
        (x_max - x_min) / max_w
    } else {
        1.0
    }
}

fn measure_cloak_metrics(cloak: &MeshData) -> Value {
    let (mn, mx) = mesh_aabb(cloak);
    let mid_y = 0.5 * (mn[1] + mx[1]);
    let band = (mx[1] - mn[1]).max(1e-4) * 0.08;
    let cx = 0.5 * (mn[0] + mx[0]);
    let cz = 0.5 * (mn[2] + mx[2]);
    let mut ring_pts: Vec<(f32, f32)> = Vec::new();
    let mut norm_angles: Vec<f32> = Vec::new();
    for v in &cloak.vertices {
        if (v.pos[1] - mid_y).abs() <= band {
            let ang = (v.pos[2] - cz).atan2(v.pos[0] - cx);
            let r = (v.pos[0] - cx).hypot(v.pos[2] - cz);
            ring_pts.push((ang, r));
            norm_angles.push(v.normal[2].atan2(v.normal[0]).to_degrees());
        }
    }
    ring_pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut peaks = 0usize;
    if ring_pts.len() >= 6 {
        let step = (ring_pts.len() / 36).max(1);
        let rs: Vec<f32> = ring_pts.iter().step_by(step).map(|p| p.1).collect();
        for i in 1..rs.len().saturating_sub(1) {
            if rs[i] > rs[i - 1] + 0.001 && rs[i] > rs[i + 1] + 0.001 {
                peaks += 1;
            }
        }
    }
    let mut degen = 0usize;
    let mut nans = 0usize;
    for v in &cloak.vertices {
        if !v.pos.iter().all(|f| f.is_finite()) || !v.normal.iter().all(|f| f.is_finite()) {
            nans += 1;
        }
    }
    for tri in cloak.indices.chunks_exact(3) {
        let a = Vec3::from_array(cloak.vertices[tri[0] as usize].pos);
        let b = Vec3::from_array(cloak.vertices[tri[1] as usize].pos);
        let c = Vec3::from_array(cloak.vertices[tri[2] as usize].pos);
        if (b - a).cross(c - a).length() < 1e-8 {
            degen += 1;
        }
    }
    let n_std = if norm_angles.len() >= 2 {
        let m = norm_angles.iter().sum::<f32>() / norm_angles.len() as f32;
        (norm_angles.iter().map(|a| (a - m) * (a - m)).sum::<f32>() / norm_angles.len() as f32)
            .sqrt()
    } else {
        0.0
    };
    json!({
        "peaks": peaks,
        "normalAngleStdDeg": n_std,
        "degenerateTris": degen,
        "nanVerts": nans,
    })
}

fn measure_hair_painter_stats() -> Value {
    let base = [0.92f32, 0.44, 0.17];
    let synth = || -> Option<Vec<u8>> {
        let reg = PresetRegistry::builtin();
        let mut overrides = std::collections::BTreeMap::new();
        overrides.insert("base_color".to_string(), material_core::ParamValue::Vec3(base));
        let compiled = reg.compile_preset("anisotropic_fiber", &overrides).ok()?;
        material_core::evaluate_swatch_bundle(&compiled, 256)
            .albedo
            .encode_png()
            .ok()
    };
    let p1 = synth();
    let p2 = synth();
    let det = p1 == p2 && p1.is_some();
    let Some(png) = p1 else {
        return json!({ "deterministic": false, "width": 0, "height": 0 });
    };
    let (rgba, w, h) = aetheria_render::sheet_ingest::decode_sheet_image_checked(&png)
        .unwrap_or_else(|_| (Vec::new(), 0, 0));
    let mut lap_sum = 0.0f64;
    let mut lap_cnt = 0u64;
    let luma = |x: u32, y: u32| -> f32 {
        let i = ((y * w + x) * 4) as usize;
        srgb_u8_to_oklab([rgba[i], rgba[i + 1], rgba[i + 2]]).l
    };
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let l = -4.0 * luma(x, y)
                + luma(x - 1, y)
                + luma(x + 1, y)
                + luma(x, y - 1)
                + luma(x, y + 1);
            lap_sum += l.abs() as f64;
            lap_cnt += 1;
        }
    }
    let mut col_means = Vec::with_capacity(w as usize);
    for x in 0..w {
        let mut s = 0.0f32;
        for y in 0..h {
            s += luma(x, y);
        }
        col_means.push(s / h.max(1) as f32);
    }
    let cm_avg = col_means.iter().sum::<f32>() / col_means.len().max(1) as f32;
    let col_std = (col_means.iter().map(|v| (v - cm_avg).powi(2)).sum::<f32>()
        / col_means.len().max(1) as f32)
        .sqrt();
    json!({
        "deterministic": det,
        "width": w,
        "height": h,
        "hash": hash_bytes(&png),
        "meanAbsLaplacian": if lap_cnt > 0 { lap_sum / lap_cnt as f64 } else { 0.0 },
        "colLumaStd": col_std,
    })
}

fn evaluate_fixture(
    name: &str,
    style: &str,
    fixture_path: &Path,
    out_dir: &Path,
    phase: &str,
    gpu_available: bool,
) -> Result<Value, String> {
    let script = std::fs::read_to_string(fixture_path)
        .map_err(|e| format!("read {}: {e}", fixture_path.display()))?;
    let mut sess = FormaSceneSession::new();
    sess.eval_script(Dialect::Pipe, &script, true)?;

    let registry = PresetRegistry::builtin();
    let mat_sys = load_sidecar_material_system(fixture_path, &registry)?;
    let (glb, ver, rest_skel, total_h) =
        forma_auto_rig_scene_with_materials(&sess, Some(style), mat_sys.as_ref())?;
    let glb_ver = verify_rigged_glb_bytes(&glb, &format!("{name}.glb"))?;
    let glb_json = parse_glb_json(&glb).unwrap_or(Value::Null);

    // Inspect Q1b/Q1c material extensions in GLB
    let mats = glb_json
        .get("materials")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mtoon_count = mats
        .iter()
        .filter(|m| m.pointer("/extensions/VRMC_materials_mtoon").is_some())
        .count();
    let shade_exact_count = mats
        .iter()
        .filter(|m| {
            m.pointer("/extras/aetheria/shadeExact")
                .and_then(Value::as_bool)
                == Some(true)
        })
        .count();
    let mut min_l_ratio = f32::INFINITY;
    let mut max_l_ratio = 0.0f32;
    let mut min_hue_diff = f32::INFINITY;
    for m in &mats {
        if let (Some(bc), Some(sc)) = (
            m.pointer("/pbrMetallicRoughness/baseColorFactor")
                .and_then(Value::as_array),
            m.pointer("/extensions/VRMC_materials_mtoon/shadeColorFactor")
                .and_then(Value::as_array),
        ) {
            if bc.len() >= 3 && sc.len() >= 3 {
                let bl = linear_rgb_to_oklab(
                    bc[0].as_f64().unwrap_or(0.5) as f32,
                    bc[1].as_f64().unwrap_or(0.5) as f32,
                    bc[2].as_f64().unwrap_or(0.5) as f32,
                );
                let sl = linear_rgb_to_oklab(
                    sc[0].as_f64().unwrap_or(0.5) as f32,
                    sc[1].as_f64().unwrap_or(0.5) as f32,
                    sc[2].as_f64().unwrap_or(0.5) as f32,
                );
                if bl.l > 0.05 {
                    let r = sl.l / bl.l;
                    min_l_ratio = min_l_ratio.min(r);
                    max_l_ratio = max_l_ratio.max(r);
                }
                let hd = hue_diff_deg(bl, sl);
                min_hue_diff = min_hue_diff.min(hd);
            }
        }
    }

    // Geometry checks Q3, Q4, Q6
    let part_names = sess.scene.part_names();
    let get_mesh = |n: &str| -> Option<MeshData> {
        sess.scene
            .get_part(n)
            .ok()
            .map(|p| poly_mesh_to_mesh_data(p))
    };
    let head_jaw_ratio = get_mesh("head").map(|m| measure_head_jaw_ratio(&m));
    let has_neck = part_names.iter().any(|p| p == "neck");
    let has_ears =
        part_names.iter().any(|p| p == "ear_l") && part_names.iter().any(|p| p == "ear_r");
    let has_face_decal = mats.iter().any(|m| {
        let name = m.get("name").and_then(Value::as_str);
        let has_base_tex = m
            .get("pbrMetallicRoughness")
            .and_then(|p| p.get("baseColorTexture"))
            .is_some();
        name == Some("face_decal") || (name == Some("head") && has_base_tex)
    });
    let cloak_stats = get_mesh("cloak").map(|m| measure_cloak_metrics(&m));
    let hand_staff_contact = match (
        get_mesh("hand_l"),
        get_mesh("staff_shaft").or_else(|| get_mesh("staff_sword")),
    ) {
        (Some(h), Some(s)) => {
            let (kind, dist) = forma_contact(&h, &s);
            Some(json!({ "kind": format!("{kind:?}"), "distanceM": dist }))
        }
        _ => None,
    };

    // Preview timing (R4) + GPU renders (5 yaws + contact sheet)
    let mut preview_ms = 0.0f64;
    let mut gpu_metrics = Value::Null;
    if gpu_available {
        let t0 = Instant::now();
        let _sheet3 = render_rigged_character_preview_png(
            &glb,
            &rest_skel,
            total_h,
            512,
            &[0.0, 35.0, 160.0],
        )?;
        preview_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let model = LoadedGltfModel::load_from_bytes(&glb, name)?;
        let opts = aetheria_engine::studio::character_preview::PreviewOptions::default();
        let mut renderer = RigRenderer::new()?;
        renderer.apply_spec_render_settings(None, None, opts.profile);
        ensure_shared_meshes(&mut renderer);
        let face = FaceState::default();
        let yaws = [0.0f32, 45.0, 90.0, 180.0, 270.0];
        let panel = 384u32;
        let render_h = 1.65f32;
        let cam = Camera3D {
            eye: Vec3::new(0.0, render_h * 0.54, render_h * 2.55),
            target: Vec3::new(0.0, render_h * 0.51, 0.0),
            fov_deg: 31.0,
            ..Default::default()
        };
        let bg_f = opts.bg;
        let bg_u8 = [
            (bg_f[0] * 255.0).round() as u8,
            (bg_f[1] * 255.0).round() as u8,
            (bg_f[2] * 255.0).round() as u8,
        ];
        let light = opts.light_dir;

        let yaws_dir = out_dir.join("renders").join(phase).join(name);
        std::fs::create_dir_all(&yaws_dir).map_err(|e| e.to_string())?;
        let mut sheet_buf = vec![0u8; (panel * yaws.len() as u32 * panel * 4) as usize];
        let mut yaw0_outline_px = 0usize;
        let mut yaw0_forehead_cheek_ratio: Option<f32> = None;

        for (idx, &yaw) in yaws.iter().enumerate() {
            let mut items = Vec::new();
            emit_gltf_actor(
                name,
                &model,
                &rest_skel,
                Vec3::ZERO,
                Vec3::ZERO,
                yaw,
                1.0,
                0.0,
                0.0,
                "idle",
                None,
                &face,
                &mut renderer,
                &mut items,
            );
            let rgba = renderer.render_frame_rgba(panel, panel, bg_f, light, &cam, &items)?;
            let png = encode_rgba_png(panel, panel, rgba.clone())?;
            std::fs::write(yaws_dir.join(format!("yaw_{:03}.png", yaw as i32)), png)
                .map_err(|e| e.to_string())?;
            if idx == 0 {
                yaw0_outline_px = count_dark_outline_px(&rgba, panel, panel);
                let vp = cam.view_proj(1.0);
                let head_y = render_h * 0.85;
                if let (Some((fx, fy)), Some((cx, cy))) = (
                    project_pt(vp, Vec3::new(0.0, head_y + 0.06, 0.14), panel, panel),
                    project_pt(vp, Vec3::new(0.0, head_y - 0.02, 0.14), panel, panel),
                ) {
                    if let (Some(fl), Some(cl)) = (
                        avg_luma_roi(&rgba, panel, panel, fx, fy, 6, bg_u8),
                        avg_luma_roi(&rgba, panel, panel, cx, cy, 8, bg_u8),
                    ) {
                        if cl > 0.05 {
                            yaw0_forehead_cheek_ratio = Some(fl / cl);
                        }
                    }
                }
            }
            let dst_row_len = (panel * yaws.len() as u32 * 4) as usize;
            let src_row_len = (panel * 4) as usize;
            for y in 0..panel as usize {
                let d = y * dst_row_len + idx * src_row_len;
                sheet_buf[d..d + src_row_len]
                    .copy_from_slice(&rgba[y * src_row_len..(y + 1) * src_row_len]);
            }
        }
        let sheets_dir = out_dir.join("sheets");
        std::fs::create_dir_all(&sheets_dir).map_err(|e| e.to_string())?;
        let sheet_png = encode_rgba_png(panel * yaws.len() as u32, panel, sheet_buf)?;
        std::fs::write(sheets_dir.join(format!("{phase}_{name}.png")), sheet_png)
            .map_err(|e| e.to_string())?;
        gpu_metrics = json!({
            "yaw0OutlinePx": yaw0_outline_px,
            "yaw0ForeheadOverCheekLuma": yaw0_forehead_cheek_ratio,
            "sheetPath": format!("benchmarks/anime-quality/sheets/{phase}_{name}.png"),
        });
    }

    Ok(json!({
        "fixture": name,
        "style": style,
        "glbBytes": glb.len(),
        "partCount": part_names.len(),
        "materialCount": mats.len(),
        "imageCount": glb_json.get("images").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0),
        "mtoonExtensionMaterials": mtoon_count,
        "shadeExactMaterials": shade_exact_count,
        "minShadeLumaRatio": if min_l_ratio.is_finite() { Some(min_l_ratio) } else { None },
        "maxShadeLumaRatio": if max_l_ratio > 0.0 { Some(max_l_ratio) } else { None },
        "minShadeHueDiffDeg": if min_hue_diff.is_finite() { Some(min_hue_diff) } else { None },
        "hasFaceDecal": has_face_decal,
        "headJawRatio15": head_jaw_ratio,
        "hasNeck": has_neck,
        "hasEars": has_ears,
        "cloak": cloak_stats,
        "handStaffContact": hand_staff_contact,
        "rigVerification": ver,
        "glbVerificationPassed": glb_ver.passed,
        "preview3PanelMs": preview_ms,
        "gpu": gpu_metrics,
    }))
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let phase = args
        .windows(2)
        .find(|w| w[0] == "--phase")
        .map(|w| w[1].as_str())
        .unwrap_or("before");

    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .ok_or("cannot resolve repo root")?
        .to_path_buf();
    let bench_dir = repo_root.join("benchmarks").join("anime-quality");
    let fix_dir = bench_dir.join("fixtures");

    let gpu_available = RigRenderer::new().is_ok();
    let face_default_hash = hash_bytes(&rasterize_face_rgba(&FaceState::default()));
    let hair_stats = measure_hair_painter_stats();

    let chibi = evaluate_fixture(
        "chibi_mage",
        "chibi",
        &fix_dir.join("chibi_mage.forma"),
        &bench_dir,
        phase,
        gpu_available,
    )?;
    let ranger = evaluate_fixture(
        "anime_ranger",
        "anime",
        &fix_dir.join("anime_ranger.forma"),
        &bench_dir,
        phase,
        gpu_available,
    )?;

    let report = json!({
        "phase": phase,
        "gpuAvailable": gpu_available,
        "faceAtlasDefaultHash": face_default_hash,
        "hairPainterStats": hair_stats,
        "fixtures": {
            "chibi_mage": chibi,
            "anime_ranger": ranger,
        }
    });

    let report_path = bench_dir.join(if phase == "before" {
        "baseline.json"
    } else {
        "report.json"
    });
    std::fs::write(&report_path, serde_json::to_string_pretty(&report).unwrap())
        .map_err(|e| e.to_string())?;
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    Ok(())
}
