//! Regression Suite for Generative Preset-Free Character Specification IR (`CharacterSpecIr`).
//!
//! Verifies all 10 diverse descriptions from `aetheria_remove_legacy_hardcoded_character_presets.md`:
//! 1. Elderly, thin, hunched human
//! 2. Short, muscular warrior
//! 3. Heavyset human
//! 4. Tall, slender human
//! 5. Stylized anime character
//! 6. Chibi character
//! 7. Reptilian humanoid
//! 8. Quadruped creature
//! 9. Mechanical humanoid
//! 10. Asymmetrical fantasy character
//!
//! Also verifies strict validation (zero silent fallback to legacy presets) and continuous
//! `RigProportionsOverride` parameterization in `aetheria-render`.

use aetheria_engine::studio::unified_scene::UnifiedScene;
use aetheria_engine::studio::universal_construction::{
    interpret_prompt_to_character_spec, validate_character_spec, CharacterSpecIr, SpeciesTopology,
};
use aetheria_render::skeleton::{RigProportions, RigProportionsOverride};

struct CharacterMetrics {
    height_m: f64,
    head_to_body: f64,
    torso_width_m: f64,
    torso_volume_proxy: f64,
    head_forward_y: f64,
    x_centroid_asymmetry: f64,
    bone_count: usize,
    part_count: usize,
}

fn measure_scene(scene: &UnifiedScene) -> CharacterMetrics {
    let mut min_z = f64::INFINITY;
    let mut max_z = f64::NEG_INFINITY;
    let mut sum_x = 0.0f64;
    let mut n_verts = 0usize;
    for ent in scene.entities.values() {
        min_z = min_z.min(ent.bounds.0[2]);
        max_z = max_z.max(ent.bounds.1[2]);
        let poly = scene.session.get_poly_part(&ent.forma_part).unwrap();
        for v in &poly.verts {
            sum_x += v.x;
            n_verts += 1;
        }
    }
    let height_m = (max_z - min_z).max(1e-4);
    let head = &scene.entities["head"];
    let head_height_m = (head.bounds.1[2] - head.bounds.0[2]).max(1e-4);
    let head_forward_y = 0.5 * (head.bounds.0[1] + head.bounds.1[1]);
    let torso = &scene.entities["torso"];
    let torso_width_m = (torso.bounds.1[0] - torso.bounds.0[0]).max(1e-4);
    let torso_depth_m = (torso.bounds.1[1] - torso.bounds.0[1]).max(1e-4);
    let torso_height_m = (torso.bounds.1[2] - torso.bounds.0[2]).max(1e-4);
    let torso_volume_proxy = torso_width_m * torso_depth_m * torso_height_m;
    let x_centroid_asymmetry = if n_verts > 0 {
        (sum_x / n_verts as f64).abs()
    } else {
        0.0
    };
    let rig = scene.rig.as_ref().expect("adaptive rig generated");
    CharacterMetrics {
        height_m,
        head_to_body: height_m / head_height_m,
        torso_width_m,
        torso_volume_proxy,
        head_forward_y,
        x_centroid_asymmetry,
        bone_count: rig.skeleton.bones.len(),
        part_count: scene.entities.len(),
    }
}

#[test]
fn ten_diverse_character_descriptions_generate_distinct_anatomy_rigs_and_valid_skinning() {
    let cases = [
        ("elderly_hunched", "elderly thin hunched human with grey hair walking slowly"),
        ("short_muscular", "short muscular warrior with broad shoulders and belt"),
        ("heavyset", "heavyset broad human with thick build"),
        ("tall_slender", "tall slender human with long limbs"),
        ("stylized_anime", "stylized anime character with green tunic and layered sleeves"),
        ("chibi", "chibi compact character with large head"),
        ("reptilian", "reptilian lizard humanoid with snout and tail"),
        ("quadruped", "quadruped wolf creature with four legs and tail"),
        ("mechanical", "mechanical robot humanoid with armored chassis"),
        ("asymmetrical", "asymmetrical fantasy character with one-shoulder pauldron"),
    ];

    let mut measured = std::collections::BTreeMap::new();
    for (id, prompt) in cases {
        let spec = interpret_prompt_to_character_spec(prompt)
            .unwrap_or_else(|e| panic!("interpret '{id}' failed: {e}"));
        let (scene, _seq) = UnifiedScene::build_from_prompt(prompt, Some(id))
            .unwrap_or_else(|e| panic!("build '{id}' failed: {e}"));

        // Adaptive rig hygiene must pass with 0 errors and normalized finite weights
        let hygiene = scene
            .lint_rig_hygiene()
            .unwrap_or_else(|e| panic!("rig hygiene '{id}' failed: {e}"));
        assert!(
            hygiene.passed,
            "character '{id}' failed rig hygiene: {:?}",
            hygiene.issues
        );

        // Pose evaluation at two timestamps must remain finite & non-empty
        let f0 = scene.evaluate_at(0.0).expect("eval t=0");
        let f1 = scene.evaluate_at(1.0).expect("eval t=1");
        assert!(!f0.parts.is_empty() && !f1.parts.is_empty());
        for (pid, p) in &f0.parts {
            assert!(
                !p.mesh_data.vertices.is_empty(),
                "character '{id}' part '{pid}' has empty mesh"
            );
            assert!(
                p.mesh_data
                    .vertices
                    .iter()
                    .all(|v| v.pos.iter().all(|c| c.is_finite())),
                "character '{id}' part '{pid}' has non-finite vertices"
            );
        }

        // Species topology assertions
        match id {
            "quadruped" => {
                assert_eq!(spec.identity.species, SpeciesTopology::Quadruped);
                for req in ["leg_fl", "leg_fr", "leg_bl", "leg_br", "tail"] {
                    assert!(
                        scene.entities.contains_key(req),
                        "quadruped missing '{req}'"
                    );
                }
                let rig = scene.rig.as_ref().unwrap();
                assert!(rig.skeleton.bones.contains_key("upper_fl"));
                assert!(rig.skeleton.bones.contains_key("upper_br"));
                assert!(rig.skeleton.bones.contains_key("tail_0"));
            }
            "reptilian" => {
                assert_eq!(spec.identity.species, SpeciesTopology::BipedReptilian);
                assert!(scene.entities.contains_key("cranial_snout"));
                assert!(scene.entities.contains_key("tail"));
                assert!(scene.rig.as_ref().unwrap().skeleton.bones.contains_key("tail_1"));
            }
            "mechanical" => {
                assert_eq!(spec.identity.species, SpeciesTopology::MechanicalBiped);
                let torso_poly = scene.session.get_poly_part("torso").unwrap();
                assert!(torso_poly.materials[0].metallic > 0.5);
            }
            "asymmetrical" => {
                assert!(scene.entities.contains_key("asym_shoulder_guard"));
                assert!(scene.entities.contains_key("asym_hip_pack"));
            }
            _ => {}
        }

        measured.insert(id, measure_scene(&scene));
    }

    // Quantitative silhouette & proportion differentiation assertions (proving zero fallback to one fixed template)
    let tall = &measured["tall_slender"];
    let short_m = &measured["short_muscular"];
    let heavy = &measured["heavyset"];
    let elderly = &measured["elderly_hunched"];
    let anime = &measured["stylized_anime"];
    let chibi = &measured["chibi"];
    let asym = &measured["asymmetrical"];

    assert!(
        tall.height_m > short_m.height_m + 0.20,
        "tall ({:.2}m) must be noticeably taller than short warrior ({:.2}m)",
        tall.height_m,
        short_m.height_m
    );
    assert!(
        chibi.head_to_body < anime.head_to_body && anime.head_to_body < tall.head_to_body,
        "head-to-body ratio must progress chibi ({:.2}) < stylized ({:.2}) < tall ({:.2})",
        chibi.head_to_body,
        anime.head_to_body,
        tall.head_to_body
    );
    assert!(
        heavy.torso_volume_proxy > elderly.torso_volume_proxy * 1.45,
        "heavyset torso volume ({:.4}) must substantially exceed elderly thin ({:.4})",
        heavy.torso_volume_proxy,
        elderly.torso_volume_proxy
    );
    assert!(
        short_m.torso_width_m > elderly.torso_width_m * 1.15,
        "muscular warrior shoulders ({:.3}m) must be wider than elderly thin ({:.3}m)",
        short_m.torso_width_m,
        elderly.torso_width_m
    );
    assert!(
        elderly.head_forward_y < tall.head_forward_y - 0.03,
        "elderly hunched head forward Y ({:.3}) must shift forward (-Y) vs upright tall ({:.3})",
        elderly.head_forward_y,
        tall.head_forward_y
    );
    assert!(
        asym.x_centroid_asymmetry > tall.x_centroid_asymmetry + 0.005,
        "asymmetrical fantasy character must exhibit measurable X-axis asymmetry ({:.4} vs {:.4})",
        asym.x_centroid_asymmetry,
        tall.x_centroid_asymmetry
    );
    assert!(
        chibi.bone_count >= 17 && measured["quadruped"].bone_count >= 16 && measured["reptilian"].part_count >= 18
    );
}

#[test]
fn invalid_or_empty_character_specs_reject_explicitly_without_silent_fallback() {
    // Empty/non-descriptive prompt must return [CHECK] error
    let err_empty = interpret_prompt_to_character_spec("   ").unwrap_err();
    assert!(err_empty.contains("[CHECK]"), "unexpected error: {err_empty}");

    let err_punct = interpret_prompt_to_character_spec("???").unwrap_err();
    assert!(err_punct.contains("[CHECK]"), "unexpected error: {err_punct}");

    // Bad version / out-of-range height / NaN must fail validation loudly
    let mut bad_ver = CharacterSpecIr::neutral_humanoid_spec();
    bad_ver.version = "9.9".into();
    assert!(validate_character_spec(&bad_ver).unwrap_err().contains("version"));

    let mut bad_h = CharacterSpecIr::neutral_humanoid_spec();
    bad_h.anatomy.height_m = -1.0;
    assert!(UnifiedScene::build_from_spec(&bad_h, "bad_h").is_err());

    let mut bad_nan = CharacterSpecIr::neutral_humanoid_spec();
    bad_nan.anatomy.torso.shoulder_width_m = f64::NAN;
    assert!(validate_character_spec(&bad_nan).is_err());

    // Continuous RigProportionsOverride adapts proportions without preset lock-in
    let compact = RigProportions::default().with_override(&RigProportionsOverride {
        height_m: Some(0.95),
        head_to_body: Some(2.6),
        ..Default::default()
    });
    let tall = RigProportions::default().with_override(&RigProportionsOverride {
        height_m: Some(1.90),
        head_to_body: Some(7.4),
        ..Default::default()
    });
    assert!(compact.head_radius > tall.head_radius * 1.3);
    assert!(tall.pelvis_height > compact.pelvis_height * 1.8);
}
