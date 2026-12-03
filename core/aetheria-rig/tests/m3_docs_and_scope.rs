//! Prompt 21 M3.3 & G5/G6 Automated Verification:
//! - Verifies `.aetheria/reference/RIG_API.md` <= 16 KiB (G6).
//! - Extracts EVERY ```json block in `RIG_API.md` and validates it against the real Rust validator!
//! - Verifies every shipped `assets/clips/*.motion.json` <= 4 KiB (G6) and passes `MotionClipDef::validate()`.

use aetheria_rig::character_blueprint::{CharacterBlueprintSpec, CompiledBlueprint};
use aetheria_rig::gltf_profile::ModelProfileSpec;
use aetheria_rig::{
    evaluate_motion_clip_qa, evaluate_rig_channel_qa, ChannelMotionDoc, ControlChannels,
    GltfVariantSpec, MotionClipDef, RigFilmSpec, RigProportions, RigScene,
};
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    if Path::new(".aetheria/reference/RIG_API.md").exists() {
        PathBuf::from(".")
    } else {
        PathBuf::from("../..")
    }
}

fn extract_json_blocks(md: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut in_json = false;
    let mut cur = String::new();
    for line in md.lines() {
        let trimmed = line.trim();
        if !in_json && trimmed == "```json" {
            in_json = true;
            cur.clear();
        } else if in_json && trimmed == "```" {
            in_json = false;
            blocks.push(cur.clone());
        } else if in_json {
            cur.push_str(line);
            cur.push('\n');
        }
    }
    blocks
}

#[test]
fn m3_rig_api_md_is_under_16kib_and_all_json_examples_pass_validators() {
    let root = repo_root();
    let api_path = root.join(".aetheria/reference/RIG_API.md");
    let raw = std::fs::read_to_string(&api_path).expect("read RIG_API.md");
    assert!(
        raw.len() <= 16 * 1024,
        "G6: RIG_API.md is {} bytes (limit 16384)",
        raw.len()
    );

    let blocks = extract_json_blocks(&raw);
    assert_eq!(blocks.len(), 8, "expected 8 JSON examples in RIG_API.md");

    // 0. Mulai Cepat Maksud (intent + recipe) example (<= 2 KiB intro section, H10)
    let intro = raw.split("---").next().unwrap_or("");
    assert!(intro.len() <= 2048, "H10: Mulai cepat maksud intro is {} bytes (limit 2048)", intro.len());
    let intent_film: RigFilmSpec = serde_json::from_str(&blocks[0]).expect("parse Mulai Cepat Maksud example");
    intent_film.validate().expect("Mulai Cepat Maksud::validate");
    RigScene::new(intent_film, None).expect("RigScene::new on Mulai Cepat Maksud example");

    // 1. Complete RigFilmSpec example
    let film: RigFilmSpec = serde_json::from_str(&blocks[1]).expect("parse RigFilmSpec example");
    film.validate().expect("RigFilmSpec::validate");
    RigScene::new(film, None).expect("RigScene::new on RIG_API.md example");

    // 2. CharacterDef example
    let cdef: aetheria_rig::CharacterDef = serde_json::from_str(&blocks[2]).expect("parse CharacterDef example");
    cdef.validate_against(aetheria_rig::CharacterCatalog::load_embedded())
        .expect("CharacterDef::validate_against");

    // 3. MotionClipDef example
    let clip = MotionClipDef::from_json_str(&blocks[3]).expect("MotionClipDef example valid");
    assert!(blocks[3].len() <= 4096);
    let qa = evaluate_motion_clip_qa(&clip, 30, RigProportions::anime_hero(), 1.0, None);
    assert!(qa.passed, "example motion clip QA failed: {:?}", qa);

    // 4. GltfVariantSpec example
    let var: GltfVariantSpec = serde_json::from_str(&blocks[4]).expect("parse GltfVariantSpec example");
    var.validate(&["Tops_01_CLOTH".to_string()]).expect("GltfVariantSpec::validate");

    // 5. ModelProfileSpec example
    let prof: ModelProfileSpec = serde_json::from_str(&blocks[5]).expect("parse ModelProfileSpec example");
    prof.validate().expect("ModelProfileSpec::validate");

    // 6. ChannelMotionDoc example (covers keys, rate, osc+env, follow, events & passes qaV2, K4b)
    let reg = ControlChannels::load_embedded();
    let cm_doc = ChannelMotionDoc::from_json_str(&blocks[6], reg).expect("ChannelMotionDoc example valid");
    assert!(cm_doc.tracks.iter().any(|t| t.keys.is_some()));
    assert!(cm_doc.tracks.iter().any(|t| t.rate.is_some()));
    assert!(cm_doc.tracks.iter().any(|t| !t.osc.is_empty()));
    assert!(cm_doc.tracks.iter().any(|t| t.follow.is_some()));
    assert!(!cm_doc.events.is_empty());
    let mut cm_film = serde_json::from_str::<RigFilmSpec>(&blocks[1]).unwrap();
    cm_film.timeline.truncate(1);
    cm_film.timeline[0].t = [0.0, cm_doc.duration];
    cm_film.camera.truncate(1);
    cm_film.camera[0].t = [0.0, cm_doc.duration];
    cm_film.actors[0].control_rig_keys.clear();
    cm_film.actors[0].inline_channel_motion = Some(cm_doc);
    let cm_scene = RigScene::new(cm_film, None).expect("RigScene::new on ChannelMotion example");
    let qa_v2 = evaluate_rig_channel_qa(&cm_scene, Some(24));
    assert_eq!(qa_v2.status, "pass", "RIG_API.md ChannelMotion example QA failed: {:?}", qa_v2.issues);

    // 7. CharacterBlueprintSpec example
    let bp: CharacterBlueprintSpec = serde_json::from_str(&blocks[7]).expect("parse CharacterBlueprintSpec example");
    CompiledBlueprint::compile(&bp, &bp.name).expect("CompiledBlueprint::compile on RIG_API.md example");

    println!("M3_RIG_API_OK: {} bytes, 8/8 JSON examples validated", raw.len());
}

#[test]
fn m3_all_shipped_motion_clips_are_under_4kib_and_pass_qa() {
    let root = repo_root();
    let clips_dir = root.join("core/aetheria-rig/assets/clips");
    let mut count = 0usize;
    for entry in std::fs::read_dir(&clips_dir).expect("read assets/clips") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let raw = std::fs::read_to_string(&path).expect("read clip");
        assert!(
            raw.len() <= 4096,
            "G6: {} is {} bytes (limit 4096)",
            path.display(),
            raw.len()
        );
        let clip = MotionClipDef::from_json_str(&raw).expect("valid motion clip");
        let qa = evaluate_motion_clip_qa(&clip, 30, RigProportions::anime_hero(), 1.0, None);
        assert!(qa.passed, "clip {} failed QA: {:?}", clip.id, qa);
        count += 1;
    }
    assert!(count >= 1, "expected at least 1 shipped motion clip");
    println!("M3_CLIPS_OK: {} shipped motion clips validated <= 4 KiB", count);
}
