//! Prompt 24 Real Sheet Evaluator (`p24_sheet_eval.rs`).
//! Subcommands:
//!   ingest <sheet_path> <char_id> <out_dir>
//!   eval   <sheet_dir> <blueprint_json> <out_dir>

use aetheria_render::auto_weight::{compute_auto_skin_weights, AutoWeightMode};
use aetheria_render::parametric::forma_bridge::{forma_check_invariants, forma_mesh_to_glb};
use aetheria_render::sheet_ingest::{
    decode_sheet_image_checked, ingest_character_sheet, CharacterSheetSidecar, MatteConfig,
    PaletteSlotRules,
};
use aetheria_render::skeleton::{BoneId, SkeletonPose, WorldSkeleton};
use aetheria_render::view_compare::{
    build_blind_comparison_sheet, build_multi_view_report, compare_view_pair,
    compute_consistency_ceiling, AlignmentMethod, BlindSheetPair,
};
use aetheria_render::{RenderProfile, RigFilmSpec, RigRenderer, RigScene};
use std::path::Path;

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
            let _bp_path = Path::new(&args[3]);
            let out_dir = Path::new(&args[4]);
            std::fs::create_dir_all(out_dir).unwrap();

            let sidecar: CharacterSheetSidecar = serde_json::from_str(
                &std::fs::read_to_string(sheet_dir.join("sheet.json")).expect("read sheet.json"),
            )
            .expect("parse sheet.json");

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
                    "actors": [{ "id": "eval_actor", "preset": "aria", "styleOverride": style_override }],
                    "timeline": [{ "t": [0.0, 1.0], "actor": "eval_actor", "base": "idle", "yaw": yaw, "yawTo": yaw }],
                    "camera": [{ "t": [0.0, 1.0], "mode": "track", "target": "eval_actor", "dist": 3.3, "height": 0.15 }]
                });
                let spec: RigFilmSpec = serde_json::from_value(film_json).expect("RigFilmSpec");
                let mut scene = RigScene::new(spec, None).expect("RigScene");
                let ren_rgba = scene
                    .render_frame_rgba(&mut renderer, 0.0, 256, 256)
                    .expect("render");
                let ref_bytes =
                    std::fs::read(sheet_dir.join(panel.crop_path.as_deref().unwrap())).unwrap();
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

            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "report": report,
                }))
                .unwrap()
            );
        }
        "render-strips" => {
            let key_path = Path::new(&args[2]);
            let cand_dir = Path::new(&args[3]);
            let out_dir = Path::new(&args[4]);
            std::fs::create_dir_all(out_dir).unwrap();

            let key_items: Vec<serde_json::Value> =
                serde_json::from_str(&std::fs::read_to_string(key_path).expect("read blind key"))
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
            println!(
                "{}",
                serde_json::json!({ "ok": true, "renderedStrips": rendered })
            );
        }
        "rig-glb" => {
            let in_glb = Path::new(&args[2]);
            let out_dir = Path::new(&args[3]);
            std::fs::create_dir_all(out_dir).unwrap();
            let raw = std::fs::read(in_glb).expect("read in_glb");
            let model =
                aetheria_render::gltf_model::LoadedGltfModel::load_from_bytes(&raw, "hf_glb")
                    .expect("load_from_bytes");
            let mut merged = aetheria_render::mesh::MeshData {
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
                        merged.vertices.push(aetheria_render::mesh::Vertex {
                            pos,
                            normal,
                            smooth_normal: normal,
                            uv,
                            tangent: prim
                                .tangents
                                .get(i)
                                .copied()
                                .unwrap_or([1.0, 0.0, 0.0, 1.0]),
                        });
                    }
                    merged
                        .indices
                        .extend(prim.indices.iter().map(|&i| i + base));
                }
            }
            merged.compute_welded_smooth_normals();
            let skel = WorldSkeleton::solve(&SkeletonPose::default(), Default::default(), 1.0);
            let segs: Vec<_> = BoneId::ALL
                .iter()
                .map(|&b| {
                    let p0 = skel.bone_pos(b);
                    (p0, p0 + glam::Vec3::Y * 0.12)
                })
                .collect();
            let weights =
                compute_auto_skin_weights(&merged.vertices, &segs, &[], AutoWeightMode::Heat);
            let inv = forma_check_invariants(&merged);
            let glb_out = forma_mesh_to_glb(&merged).expect("forma_mesh_to_glb");
            std::fs::write(out_dir.join("rigged.glb"), &glb_out).unwrap();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "verts": merged.vertices.len(),
                    "weightsComputed": weights.len(),
                    "watertight": inv.watertight,
                    "riggedGlbBytes": glb_out.len(),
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
