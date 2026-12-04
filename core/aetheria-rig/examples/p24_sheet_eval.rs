//! Prompt 24 Real Sheet Evaluator (`p24_sheet_eval.rs`).
//! Subcommands:
//!   ingest <sheet_path> <char_id> <out_dir>
//!   eval   <sheet_dir> <blueprint_json> <out_dir>

use aetheria_rig::auto_rig_hull::{auto_rig_mesh_to_glb, render_auto_rig_preview_strip, AutoRigHullOptions};
use aetheria_rig::character_blueprint::{CharacterBlueprintSpec, CompiledBlueprint};
use aetheria_rig::mesh_deform_qa::{evaluate_blueprint_deformation, DeformQaThresholds};
use aetheria_rig::sheet_ingest::{
    decode_sheet_image_checked, ingest_character_sheet, CharacterSheetSidecar, MatteConfig,
    PaletteSlotRules,
};
use aetheria_rig::skeleton::WorldSkeleton;
use aetheria_rig::view_compare::{
    build_blind_comparison_sheet, build_multi_view_report, compare_view_pair,
    compute_consistency_ceiling, AlignmentMethod, BlindSheetPair,
};
use aetheria_rig::visual_hull::{
    evaluate_visual_hull_view_iou, reconstruct_visual_hull, VisualHullOptions, VisualHullView,
};
use aetheria_rig::{RenderProfile, RigFilmSpec, RigRenderer, RigScene};
use std::collections::HashMap;
use std::path::Path;

fn border_flood_fill_mask(rgba: &[u8], w: u32, h: u32, bg_l1_thresh: u32) -> (Vec<bool>, Option<f32>) {
    let wu = w as usize;
    let hu = h as usize;
    let mut bg = vec![false; wu * hu];
    let bg_rgb = [rgba[0], rgba[1], rgba[2]];
    let is_bg = |idx: usize| -> bool {
        let o = idx * 4;
        if rgba[o + 3] < 20 {
            return true;
        }
        let l1 = (rgba[o] as i32 - bg_rgb[0] as i32).abs()
            + (rgba[o + 1] as i32 - bg_rgb[1] as i32).abs()
            + (rgba[o + 2] as i32 - bg_rgb[2] as i32).abs();
        l1 <= bg_l1_thresh as i32
    };
    let mut q = std::collections::VecDeque::new();
    for x in 0..wu {
        for y in [0usize, hu.saturating_sub(1)] {
            let idx = y * wu + x;
            if !bg[idx] && is_bg(idx) {
                bg[idx] = true;
                q.push_back((x, y));
            }
        }
    }
    for y in 0..hu {
        for x in [0usize, wu.saturating_sub(1)] {
            let idx = y * wu + x;
            if !bg[idx] && is_bg(idx) {
                bg[idx] = true;
                q.push_back((x, y));
            }
        }
    }
    while let Some((cx, cy)) = q.pop_front() {
        let nbrs = [
            (cx.wrapping_sub(1), cy),
            (cx + 1, cy),
            (cx, cy.wrapping_sub(1)),
            (cx, cy + 1),
        ];
        for (nx, ny) in nbrs {
            if nx < wu && ny < hu {
                let nidx = ny * wu + nx;
                if !bg[nidx] && is_bg(nidx) {
                    bg[nidx] = true;
                    q.push_back((nx, ny));
                }
            }
        }
    }

    let fg: Vec<bool> = bg.into_iter().map(|b| !b).collect();
    // Compute median X of torso/legs (35%..85% height) so asymmetric cap visor doesn't shift centerline!
    let y0 = (hu * 35) / 100;
    let y1 = (hu * 85) / 100;
    let mut xs = Vec::new();
    for y in y0..y1 {
        for x in 0..wu {
            if fg[y * wu + x] {
                xs.push(x);
            }
        }
    }
    let center_x = if xs.is_empty() {
        None
    } else {
        xs.sort_unstable();
        Some(xs[xs.len() / 2] as f32 / (wu as f32).max(1.0))
    };
    (fg, center_x)
}

fn save_rgba_png(path: &Path, rgba: &[u8], w: u32, h: u32) {
    let img = image::RgbaImage::from_raw(w, h, rgba.to_vec()).expect("rgba buffer");
    img.save(path).expect("save png");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("Usage: p24_sheet_eval <ingest|eval> ...");
        std::process::exit(2);
    }

    match args[1].as_str() {
        "ingest" => {
            let sheet_path = Path::new(&args[2]);
            let char_id = &args[3];
            let out_dir = Path::new(&args[4]);
            let bytes = std::fs::read(sheet_path).expect("read sheet");
            let rules_raw = include_str!("../assets/palette_slot_rules.json");
            let rules = PaletteSlotRules::from_json_str(rules_raw).expect("palette rules");
            let sidecar = ingest_character_sheet(
                &bytes,
                &sheet_path.to_string_lossy(),
                char_id,
                out_dir,
                &rules,
            )
            .expect("ingest_character_sheet");

            let _panels_dir = out_dir.join("panels");
            let front = sidecar.panels.iter().find(|p| p.kind == "front");
            let back = sidecar.panels.iter().find(|p| p.kind == "back");
            let ceiling = if let (Some(fp), Some(bp)) = (front, back) {
                let fb = std::fs::read(out_dir.join(fp.crop_path.as_deref().unwrap())).unwrap();
                let bb = std::fs::read(out_dir.join(bp.crop_path.as_deref().unwrap())).unwrap();
                let (fr, fw, fh) = decode_sheet_image_checked(&fb).unwrap();
                let (br, bw, bh) = decode_sheet_image_checked(&bb).unwrap();
                Some(compute_consistency_ceiling(
                    &fr,
                    fw,
                    fh,
                    &br,
                    bw,
                    bh,
                    AlignmentMethod::FeetBottomMedianTorsoX,
                    &sidecar.matte,
                ))
            } else {
                None
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "panelCount": sidecar.panels.len(),
                    "panels": sidecar.panels,
                    "palette": sidecar.palette,
                    "consistencyCeiling": ceiling,
                }))
                .unwrap()
            );
        }
        "eval" => {
            let sheet_dir = Path::new(&args[2]);
            let bp_path = Path::new(&args[3]);
            let out_dir = Path::new(&args[4]);
            std::fs::create_dir_all(out_dir).unwrap();

            let sidecar: CharacterSheetSidecar = serde_json::from_str(
                &std::fs::read_to_string(sheet_dir.join("sheet.json")).expect("read sheet.json"),
            )
            .expect("parse sheet.json");
            let bp_str = std::fs::read_to_string(bp_path).expect("read blueprint");
            let bp_json: serde_json::Value = serde_json::from_str(&bp_str).expect("parse bp json");
            let bp: CharacterBlueprintSpec =
                serde_json::from_value(bp_json.clone()).expect("CharacterBlueprintSpec");
            let compiled = CompiledBlueprint::compile(&bp, "eval_actor").expect("compile bp");

            let sidecar_palette = |slot: &str| {
                sidecar
                    .palette
                    .iter()
                    .find(|p| p.slot == slot)
                    .map(|p| p.hex.clone())
            };
            let skin_hex = sidecar_palette("skin_warm").unwrap_or_else(|| "#facaad".into());
            let ink_hex = sidecar_palette("ink").unwrap_or_else(|| "#231016".into());
            let style_override = serde_json::json!({ "skin": skin_hex, "outline": ink_hex });

            let matte = MatteConfig::default();
            let align = AlignmentMethod::FeetBottomMedianTorsoX;
            let mut entries = Vec::new();
            let mut blind_pairs = Vec::new();
            let mut renderer = RigRenderer::new().expect("RigRenderer GPU");
            renderer.set_render_profile(RenderProfile::NprV2);

            for panel in &sidecar.panels {
                let yaw = panel.yaw_deg.unwrap_or(0.0).rem_euclid(360.0);
                let film_json = serde_json::json!({
                    "version": 1,
                    "width": 256,
                    "height": 256,
                    "fps": 24,
                    "renderProfile": "npr_v2",
                    "stage": { "preset": "studio_putih", "skyTop": "#f5f5f5", "groundColor": "#f5f5f5" },
                    "actors": [{ "id": "eval_actor", "preset": "aria", "inlineBlueprint": bp_json, "styleOverride": style_override }],
                    "timeline": [{ "t": [0.0, 1.0], "actor": "eval_actor", "base": "idle", "yaw": yaw, "yawTo": yaw }],
                    "camera": [{ "t": [0.0, 1.0], "mode": "track", "target": "eval_actor", "dist": 3.3, "height": 0.15 }]
                });
                let spec: RigFilmSpec = serde_json::from_value(film_json).expect("RigFilmSpec");
                let mut scene = RigScene::new(spec, None).expect("RigScene");
                let ren_rgba = scene.render_frame_rgba(&mut renderer, 0.0, 256, 256).expect("render");
                let ref_bytes = std::fs::read(sheet_dir.join(panel.crop_path.as_deref().unwrap())).unwrap();
                let (ref_rgba, rw, rh) = decode_sheet_image_checked(&ref_bytes).unwrap();
                let (entry, _ov) = compare_view_pair(
                    &panel.id, yaw, &ref_rgba, rw, rh, &ren_rgba, 256, 256, align, &matte,
                )
                .expect("compare_view_pair");
                entries.push(entry);
                blind_pairs.push(BlindSheetPair {
                    label: panel.id.clone(),
                    ref_rgba,
                    ref_w: rw,
                    ref_h: rh,
                    ren_rgba,
                    ren_w: 256,
                    ren_h: 256,
                });
            }

            let report = build_multi_view_report(align, entries, None, vec![]);
            let (sheet_rgba, sw, sh, key) =
                build_blind_comparison_sheet(&blind_pairs, 20261204).expect("blind sheet");
            save_rgba_png(&out_dir.join("blind_sheet.png"), &sheet_rgba, sw, sh);
            std::fs::write(
                out_dir.join("blind_key.json"),
                serde_json::to_string_pretty(&key).unwrap(),
            )
            .unwrap();

            // Evaluate 5 action poses for T8 deformation QA
            let pmap = HashMap::new();
            let pose_film: RigFilmSpec = serde_json::from_value(serde_json::json!({
                "version": 1,
                "width": 256,
                "height": 256,
                "fps": 24,
                "actors": [{ "id": "eval_actor", "preset": "aria", "inlineBlueprint": bp_json }],
                "timeline": [
                    { "t": [0.0, 1.0], "actor": "eval_actor", "base": "walk" },
                    { "t": [1.0, 2.0], "actor": "eval_actor", "base": "run" },
                    { "t": [2.0, 3.0], "actor": "eval_actor", "base": "idle", "upper": "wave" },
                    { "t": [3.0, 4.0], "actor": "eval_actor", "base": "sit_front" },
                    { "t": [4.0, 5.0], "actor": "eval_actor", "base": "crouch" }
                ]
            }))
            .unwrap();
            let pose_scene = RigScene::new(pose_film, None).unwrap();
            let actor = &pose_scene.spec.actors[0];
            let props = pose_scene.actor_props(actor);
            let mut deform_ok = true;
            let mut max_stretch = 0.0f32;
            let mut total_nan = 0usize;
            for t in [0.5f32, 1.5, 2.5, 3.5, 4.5] {
                let (_, pose) = pose_scene.eval_actor_pose_public(actor, &pmap, t);
                let skel = WorldSkeleton::solve(&pose, props, actor.scale);
                let rep = evaluate_blueprint_deformation(
                    &compiled,
                    &skel,
                    t,
                    &DeformQaThresholds::default(),
                );
                deform_ok &= rep.pass;
                max_stretch = max_stretch.max(rep.max_edge_stretch);
                total_nan += rep.total_nan_vertices;
            }

            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "vertexCount": compiled.vertex_count,
                    "partCount": bp.parts.len(),
                    "blueprintBytes": bp_str.len(),
                    "report": report,
                    "deformPass": deform_ok,
                    "maxEdgeStretch": max_stretch,
                    "totalNanVertices": total_nan,
                }))
                .unwrap()
            );
        }
        "render-strips" => {
            let key_path = Path::new(&args[2]);
            let cand_dir = Path::new(&args[3]);
            let out_dir = Path::new(&args[4]);
            std::fs::create_dir_all(out_dir).unwrap();

            let key_items: Vec<serde_json::Value> = serde_json::from_str(
                &std::fs::read_to_string(key_path).expect("read blind key"),
            )
            .expect("parse blind key");
            let mut renderer = RigRenderer::new().expect("RigRenderer GPU");
            renderer.set_render_profile(RenderProfile::NprV2);

            let frame_w = 160u32;
            let frame_h = 160u32;
            let cols = 6usize;
            let mut rendered = 0usize;
            for item in &key_items {
                let sample_num = item["sample"].as_u64().unwrap_or(0);
                let id = item["id"].as_str().unwrap_or("");
                let cand_path = [
                    cand_dir.join(format!("{id}.t2.candidate.json")),
                    cand_dir.join(format!("{id}.t1.candidate.json")),
                ]
                .into_iter()
                .find(|p| p.is_file());
                let Some(cp) = cand_path else { continue };
                let Ok(mut spec) = serde_json::from_str::<RigFilmSpec>(
                    &std::fs::read_to_string(&cp).unwrap_or_default(),
                ) else {
                    continue;
                };
                spec.width = frame_w;
                spec.height = frame_h;
                if spec.camera.is_empty() {
                    spec.camera = serde_json::from_value(serde_json::json!([
                        { "t": [0.0, spec.duration_sec().max(1.0)], "mode": "track", "target": "hero", "dist": 3.0, "height": 0.3 }
                    ]))
                    .unwrap_or_default();
                }
                let Ok(mut scene) = RigScene::new(spec.clone(), None) else {
                    continue;
                };
                let dur = scene.spec.duration_sec().max(0.4);
                let mut strip = image::RgbaImage::new(frame_w * cols as u32, frame_h);
                for c in 0..cols {
                    let t = (c as f32 / (cols - 1) as f32) * dur;
                    if let Ok(rgba) = scene.render_frame_rgba(&mut renderer, t, frame_w, frame_h) {
                        let tile = image::RgbaImage::from_raw(frame_w, frame_h, rgba).unwrap();
                        image::imageops::overlay(&mut strip, &tile, (c as u32 * frame_w) as i64, 0);
                    }
                }
                let out_path = out_dir.join(format!("sample_{sample_num:02}_{id}.png"));
                strip.save(&out_path).expect("save strip");
                rendered += 1;
            }
            println!("{}", serde_json::json!({ "ok": true, "renderedStrips": rendered }));
        }
        "hull" => {
            let sheet_dir = Path::new(&args[2]);
            let out_dir = Path::new(&args[3]);
            std::fs::create_dir_all(out_dir).unwrap();

            let sidecar: CharacterSheetSidecar = serde_json::from_str(
                &std::fs::read_to_string(sheet_dir.join("sheet.json")).expect("read sheet.json"),
            )
            .expect("parse sheet.json");
            let mut views = Vec::new();
            for panel in &sidecar.panels {
                let bytes = std::fs::read(sheet_dir.join(panel.crop_path.as_deref().unwrap())).unwrap();
                let (mut rgba, w, h) = decode_sheet_image_checked(&bytes).unwrap();
                let (mask, center_x) = border_flood_fill_mask(&rgba, w, h, 90);
                for (i, &fg) in mask.iter().enumerate() {
                    if !fg {
                        rgba[i * 4 + 3] = 0;
                    }
                }
                views.push(VisualHullView {
                    yaw_deg: panel.yaw_deg.unwrap_or(0.0),
                    pitch_deg: 0.0,
                    width: w,
                    height: h,
                    rgba,
                    centerline_x_norm: center_x,
                });
            }
            let opts = VisualHullOptions {
                voxel_size: 0.013,
                world_height_m: 1.45,
                atlas_tile_height: 384,
                auto_mirror: true,
            };
            let (mut mesh, aw, ah, atlas_rgba) =
                reconstruct_visual_hull(&views, &opts).expect("reconstruct_visual_hull");
            // 2 light Laplacian smoothing passes to soften voxel stair-stepping while keeping crisp features
            if !mesh.vertices.is_empty() && !mesh.indices.is_empty() {
                let n = mesh.vertices.len();
                let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
                for tri in mesh.indices.chunks_exact(3) {
                    let [a, b, c] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                    for (u, v) in [(a, b), (b, c), (c, a)] {
                        if !adj[u].contains(&v) { adj[u].push(v); }
                        if !adj[v].contains(&u) { adj[v].push(u); }
                    }
                }
                for _ in 0..2 {
                    let old: Vec<glam::Vec3> = mesh.vertices.iter().map(|v| glam::Vec3::from_array(v.pos)).collect();
                    for i in 0..n {
                        if adj[i].is_empty() { continue; }
                        let avg = adj[i].iter().fold(glam::Vec3::ZERO, |acc, &nb| acc + old[nb]) / adj[i].len() as f32;
                        mesh.vertices[i].pos = old[i].lerp(avg, 0.35).to_array();
                    }
                }
                mesh.compute_welded_smooth_normals();
            }
            let qa = evaluate_visual_hull_view_iou(&mesh, &views, &opts);
            let (glb_bytes, rig_report) = auto_rig_mesh_to_glb(
                &mesh,
                Some((aw, ah, &atlas_rgba)),
                &AutoRigHullOptions::default(),
            )
            .expect("auto_rig_mesh_to_glb");
            std::fs::write(out_dir.join("street_girl_hull.glb"), &glb_bytes).unwrap();
            let strip_png = render_auto_rig_preview_strip(&glb_bytes, "anime").expect("render_auto_rig_preview_strip");
            std::fs::write(out_dir.join("hull_preview_strip.png"), &strip_png).unwrap();

            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "qa": qa,
                    "rigReport": rig_report,
                    "glbBytes": glb_bytes.len(),
                }))
                .unwrap()
            );
        }
        "rig-glb" => {
            let in_glb = Path::new(&args[2]);
            let out_dir = Path::new(&args[3]);
            std::fs::create_dir_all(out_dir).unwrap();
            let raw = std::fs::read(in_glb).expect("read in_glb");
            let model = aetheria_rig::gltf_model::LoadedGltfModel::load_from_bytes(&raw, "hf_glb")
                .expect("load_from_bytes");
            let mut merged = aetheria_rig::mesh::MeshData {
                vertices: Vec::new(),
                indices: Vec::new(),
            };
            for m in &model.meshes {
                for prim in &m.primitives {
                    let base = merged.vertices.len() as u32;
                    for i in 0..prim.positions.len() {
                        let pos = prim.positions[i];
                        let normal = prim.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]);
                        let uv = prim.uvs.get(i).copied().unwrap_or([0.0, 0.0]);
                        merged.vertices.push(aetheria_rig::mesh::Vertex {
                            pos,
                            normal,
                            smooth_normal: normal,
                            uv,
                        });
                    }
                    merged.indices.extend(prim.indices.iter().map(|&i| i + base));
                }
            }
            merged.compute_welded_smooth_normals();
            let (rigged_glb, rig_report) = auto_rig_mesh_to_glb(
                &merged,
                None,
                &AutoRigHullOptions::default(),
            )
            .expect("auto_rig_mesh_to_glb");
            std::fs::write(out_dir.join("rigged.glb"), &rigged_glb).unwrap();
            let strip_png = render_auto_rig_preview_strip(&rigged_glb, "anime").expect("render strip");
            std::fs::write(out_dir.join("hf_preview_strip.png"), &strip_png).unwrap();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "rigReport": rig_report,
                    "riggedGlbBytes": rigged_glb.len(),
                }))
                .unwrap()
            );
        }
        other => {
            eprintln!("Unknown subcommand '{other}'");
            std::process::exit(2);
        }
    }
}
