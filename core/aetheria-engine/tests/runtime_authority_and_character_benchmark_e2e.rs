//! Single Authoritative 3D Runtime, Cross-Kernel Causality & 12-Case Prompt Benchmark Suite.
//!
//! Covers all requirements of `AETHERIA-RUNTIME-FULL-GATE-CHARACTER-QUALITY-AUDIT.md`:
//! 1. Single authoritative 3D scene runtime (`UnifiedScene`) & anti-bypass architecture check.
//! 2. Cross-kernel causality proof (Construction IR -> Forma -> Rig Core -> Motion Orchestrator
//!    -> Jolt Physics -> XPBD Cloth -> Material Core -> GLB Export roundtrip).
//! 3. Deterministic 12-case Natural-Language Character Prompt Benchmark (EN + ID) with motion
//!    stress poses and per-dimension quality metrics written to `benchmarks/character-quality/baseline_report.json`.

use aetheria_engine::studio::compositional_kernel::{
    evaluate_compositional_scene, CompositionalSceneRequest,
};
use aetheria_engine::studio::feature_selector::{SceneActorIntent, SceneMotionIntent};
use aetheria_engine::studio::motion_orchestrator::{orchestrate_motion, OrchestrateMotionRequest};
use aetheria_engine::studio::unified_scene::{
    CharacterActionKind, CharacterActionSequence, CharacterActionStep, UnifiedScene,
};
use aetheria_engine::studio::universal_construction::{
    interpret_prompt_to_character_spec, SpeciesTopology,
};
use aetheria_render::LoadedGltfModel;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

fn max_mesh_delta(
    a: &aetheria_render::mesh::MeshData,
    b: &aetheria_render::mesh::MeshData,
) -> f32 {
    assert_eq!(a.vertices.len(), b.vertices.len());
    a.vertices
        .iter()
        .zip(b.vertices.iter())
        .map(|(va, vb)| {
            let dx = va.pos[0] - vb.pos[0];
            let dy = va.pos[1] - vb.pos[1];
            let dz = va.pos[2] - vb.pos[2];
            (dx * dx + dy * dy + dz * dz).sqrt()
        })
        .fold(0.0f32, f32::max)
}

#[test]
fn single_3d_runtime_architecture_guard_and_cross_kernel_causality() {
    // 1. Architecture guard: compositional_kernel.rs must delegate to UnifiedScene, not run a duplicate skinning loop
    let ck_src = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/studio/compositional_kernel.rs"),
    )
    .expect("read compositional_kernel.rs");
    assert!(
        ck_src.contains("UnifiedScene::from_forma_script"),
        "compositional_kernel.rs must delegate 3D evaluation to UnifiedScene"
    );
    assert!(
        !ck_src.contains("build_skinned_mesh_data_with_poses"),
        "compositional_kernel.rs must not maintain a duplicate skinning evaluation loop"
    );

    // 2. Compositional adapter delegates cleanly and produces causal skinned output
    let comp_resp = evaluate_compositional_scene(&CompositionalSceneRequest {
        forma_script: Some("limb = cyl(0.10, 1.0, 12) | unwrap()".into()),
        rig_script: Some(
            r#"
            bone("root", parent=none, head=(0, 0, -0.5), tail=(0, 0, 0.0))
            bone("tip", parent="root", head=(0, 0, 0.0), tail=(0, 0, 0.5))
            bind_auto("limb", bones=["root", "tip"], falloff=2.5)
            "#
            .into(),
        ),
        motion_json: Some(serde_json::json!({
            "schema": "aetheria.universal-motion/v1",
            "schemaVersion": 1,
            "fps": 24,
            "duration": 1.0,
            "objects": [{ "id": "tip", "domain": "object", "kind": "prop" }],
            "timeline": [{
                "id": "rot_tip",
                "targetId": "tip",
                "domain": "object",
                "t": [0.0, 1.0],
                "action": { "name": "rotate", "params": { "vec": [40.0, 0.0, 0.0] } }
            }]
        })),
        material_doc: None,
        sample_time_s: Some(0.5),
    })
    .expect("compositional delegation");
    assert!(comp_resp.motion_applied_bones.contains(&"tip".to_string()));
    assert_eq!(comp_resp.skinned_render_meshes.len(), 1);

    // 3. Full cross-kernel causality on one authoritative UnifiedScene
    let mut scene = UnifiedScene::build_canonical_humanoid("causality_hero").expect("build scene");
    assert!(scene.entities.contains_key("cloak"));
    assert!(scene.entities.contains_key("torso"));

    // 3a. Motion Orchestrator -> typed adapter -> UnifiedScene::apply_orchestrated_motion
    let orch = orchestrate_motion(OrchestrateMotionRequest {
        intent: SceneMotionIntent {
            summary: "Walk forward smoothly and turn head".into(),
            actions: vec!["walk".into()],
            actors: vec![SceneActorIntent {
                id: "root".into(),
                ..Default::default()
            }],
            ..Default::default()
        },
        duration_sec: Some(2.0),
        fps: Some(24),
        sample_t: Some(1.0),
        override_doc: None,
    })
    .expect("orchestrate_motion");
    let orch_frames = scene
        .apply_orchestrated_motion(&orch, Some(2.0))
        .expect("apply orchestrated motion");
    assert!(orch_frames >= 60);

    // Apply richer action sequence & verify Motion -> Rig -> Vertex causality + determinism + backward scrub
    let seq = CharacterActionSequence {
        actor: "causality_hero".into(),
        duration: 2.4,
        sequence: vec![
            CharacterActionStep {
                action: CharacterActionKind::Walk,
                start: 0.0,
                end: 1.6,
                direction: Some([0.0, -1.0, 0.0]),
                speed: Some(1.1),
                target_direction: None,
            },
            CharacterActionStep {
                action: CharacterActionKind::RaiseHand,
                start: 1.6,
                end: 2.4,
                direction: None,
                speed: None,
                target_direction: None,
            },
        ],
    };
    scene.apply_character_action_sequence(&seq).expect("bake seq");

    let f0 = scene.evaluate_at(0.1).expect("eval t=0.1");
    let f1 = scene.evaluate_at(1.2).expect("eval t=1.2");
    let f1_repeat = scene.evaluate_at(1.2).expect("repeat eval t=1.2");
    let f0_scrub_back = scene.evaluate_at(0.1).expect("scrub back t=0.1");

    assert!(
        max_mesh_delta(&f0.parts["leg_l"].mesh_data, &f1.parts["leg_l"].mesh_data) > 0.15,
        "Motion must causally deform leg vertices across timestamps"
    );
    assert!(
        max_mesh_delta(&f1.parts["leg_l"].mesh_data, &f1_repeat.parts["leg_l"].mesh_data) < 1e-6,
        "Repeated evaluation at same timestamp must be deterministic without drift"
    );
    assert!(
        max_mesh_delta(&f0.parts["leg_l"].mesh_data, &f0_scrub_back.parts["leg_l"].mesh_data) < 1e-6,
        "Backward scrubbing must be deterministic"
    );

    // 3b. XPBD Cloth causality: stepping cloth changes actual evaluated cloak mesh vertices
    let cloak_before = scene.evaluate_at(1.2).unwrap().parts["cloak"].mesh_data.clone();
    let max_disp = scene.step_cloth(1.2, 12, 1.0 / 60.0).expect("step cloth");
    assert!(max_disp > 1e-3, "cloth must displace under gravity/motion: {max_disp}");
    let cloak_after = scene.evaluate_at(1.2).unwrap().parts["cloak"].mesh_data.clone();
    assert!(
        max_mesh_delta(&cloak_before, &cloak_after) > 1e-3,
        "XPBD cloth simulation must causally mutate evaluated cloak vertices"
    );

    // 3c. Jolt Physics causality: stepping horizontal velocity moves Jolt character & evaluated root
    let root_before = scene.evaluate_at(0.0).unwrap().poses["root"].world_head;
    let (_gs, _fy, _contacts) = scene
        .step_jolt_physics(20, 1.0 / 60.0, Vec3::new(0.8, 0.0, 0.0))
        .expect("step jolt");
    let root_after = scene.evaluate_at(0.0).unwrap().poses["root"].world_head;
    assert!(
        (root_after - root_before).length() > 0.05,
        "Jolt physics must causally move authoritative evaluated rig pose"
    );

    // 3d. Material Core -> GLB Export roundtrip causality
    let baked = scene.bake_materials().expect("bake materials");
    assert_eq!(baked, 17);
    let glb_bytes = scene.export_glb_bytes().expect("export glb");
    let loaded = LoadedGltfModel::load_from_bytes(&glb_bytes, "causality.glb").expect("load glb");
    assert!(!loaded.meshes.is_empty());
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BenchmarkCorpus {
    cases: Vec<BenchmarkCase>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BenchmarkCase {
    id: String,
    language: String,
    category: String,
    prompt: String,
    expected_species: String,
    head_to_body_range: [f64; 2],
    expect_uncertainty: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CaseReport {
    id: String,
    language: String,
    category: String,
    species: String,
    part_count: usize,
    bone_count: usize,
    height_m: f64,
    head_to_body: f64,
    torso_width_m: f64,
    semantic_completeness: bool,
    geometry_validity: bool,
    proportion_validity: bool,
    rig_validity: bool,
    deformation_quality: bool,
    material_completeness: bool,
    determinism: bool,
    glb_valid: bool,
    uncertainty_notes: Vec<String>,
    overall_pass: bool,
}

#[test]
fn twelve_case_natural_language_character_prompt_benchmark_suite() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let corpus_path = repo_root.join("benchmarks/character-quality/prompts.json");
    let raw = std::fs::read_to_string(&corpus_path).expect("read benchmark corpus prompts.json");
    let corpus: BenchmarkCorpus = serde_json::from_str(&raw).expect("parse prompts.json");
    assert!(corpus.cases.len() >= 12, "corpus must contain >= 12 cases");

    let mut reports = Vec::with_capacity(corpus.cases.len());
    let mut distinct_signatures = BTreeSet::new();

    for case in &corpus.cases {
        let spec1 = interpret_prompt_to_character_spec(&case.prompt)
            .unwrap_or_else(|e| panic!("case '{}' interpret failed: {e}", case.id));
        let spec2 = interpret_prompt_to_character_spec(&case.prompt).unwrap();
        let determinism = serde_json::to_string(&spec1).unwrap() == serde_json::to_string(&spec2).unwrap();

        let species_str = match spec1.identity.species {
            SpeciesTopology::BipedHumanoid => "biped_humanoid",
            SpeciesTopology::BipedReptilian => "biped_reptilian",
            SpeciesTopology::Quadruped => "quadruped",
            SpeciesTopology::MechanicalBiped => "mechanical_biped",
        };
        let semantic_completeness = species_str == case.expected_species
            && (!case.expect_uncertainty || !spec1.uncertainty_notes.is_empty());

        let (mut scene, _) = UnifiedScene::build_from_prompt(&case.prompt, Some(&case.id))
            .unwrap_or_else(|e| panic!("case '{}' build failed: {e}", case.id));

        // Motion stress test: walk + bend + squat + raise_hand
        let stress_seq = CharacterActionSequence {
            actor: case.id.clone(),
            duration: 2.0,
            sequence: vec![
                CharacterActionStep {
                    action: CharacterActionKind::Walk,
                    start: 0.0,
                    end: 0.8,
                    direction: Some([0.0, -1.0, 0.0]),
                    speed: Some(1.0),
                    target_direction: None,
                },
                CharacterActionStep {
                    action: CharacterActionKind::Squat,
                    start: 0.8,
                    end: 1.4,
                    direction: None,
                    speed: None,
                    target_direction: None,
                },
                CharacterActionStep {
                    action: CharacterActionKind::RaiseHand,
                    start: 1.4,
                    end: 2.0,
                    direction: None,
                    speed: None,
                    target_direction: None,
                },
            ],
        };
        scene.apply_character_action_sequence(&stress_seq).expect("stress seq");

        let hygiene = scene.lint_rig_hygiene().expect("rig hygiene");
        let rig_validity = hygiene.passed;

        let f_rest = scene.evaluate_at(0.0).expect("eval rest");
        let f_stress = scene.evaluate_at(1.1).expect("eval stress");
        let geometry_validity = !f_rest.parts.is_empty()
            && f_rest.parts.values().all(|p| {
                !p.mesh_data.vertices.is_empty()
                    && !p.mesh_data.indices.is_empty()
                    && p.mesh_data
                        .vertices
                        .iter()
                        .all(|v| v.pos.iter().all(|c| c.is_finite()))
            });
        let deformation_quality = f_stress.parts.values().all(|p| {
            p.mesh_data
                .vertices
                .iter()
                .all(|v| v.pos.iter().all(|c| c.is_finite()))
        });

        let mut min_z = f64::INFINITY;
        let mut max_z = f64::NEG_INFINITY;
        for ent in scene.entities.values() {
            min_z = min_z.min(ent.bounds.0[2]);
            max_z = max_z.max(ent.bounds.1[2]);
        }
        let height_m = (max_z - min_z).max(1e-4);
        let head = &scene.entities["head"];
        let head_h = (head.bounds.1[2] - head.bounds.0[2]).max(1e-4);
        let head_to_body = height_m / head_h;
        let torso = &scene.entities["torso"];
        let torso_width_m = (torso.bounds.1[0] - torso.bounds.0[0]).max(1e-4);
        let proportion_validity =
            head_to_body >= case.head_to_body_range[0] && head_to_body <= case.head_to_body_range[1];

        let material_completeness = scene.material_system.is_some()
            && scene.entities.values().all(|e| e.material_id.is_some());

        let glb_bytes = scene.export_glb_bytes().expect("glb export");
        let glb_valid = LoadedGltfModel::load_from_bytes(&glb_bytes, "bench.glb").is_ok();

        let bone_count = scene.rig.as_ref().map(|r| r.skeleton.bones.len()).unwrap_or(0);
        let part_count = scene.entities.len();
        let overall_pass = semantic_completeness
            && geometry_validity
            && proportion_validity
            && rig_validity
            && deformation_quality
            && material_completeness
            && determinism
            && glb_valid;

        distinct_signatures.insert(format!(
            "{}:{}:{}:{:.1}:{:.1}",
            species_str,
            part_count,
            bone_count,
            height_m * 10.0,
            head_to_body * 10.0
        ));

        let rep = CaseReport {
            id: case.id.clone(),
            language: case.language.clone(),
            category: case.category.clone(),
            species: species_str.to_string(),
            part_count,
            bone_count,
            height_m: (height_m * 1000.0).round() / 1000.0,
            head_to_body: (head_to_body * 100.0).round() / 100.0,
            torso_width_m: (torso_width_m * 1000.0).round() / 1000.0,
            semantic_completeness,
            geometry_validity,
            proportion_validity,
            rig_validity,
            deformation_quality,
            material_completeness,
            determinism,
            glb_valid,
            uncertainty_notes: spec1.uncertainty_notes.clone(),
            overall_pass,
        };
        assert!(overall_pass, "benchmark case '{}' failed: {rep:#?}", case.id);
        reports.push(rep);
    }

    assert!(
        distinct_signatures.len() >= 9,
        "12 diverse prompts must not collapse to one generic humanoid (unique={}): {:?}",
        distinct_signatures.len(),
        distinct_signatures
    );

    let report_json = serde_json::json!({
        "schema": "aetheria.character-benchmark-report/v1",
        "totalCases": reports.len(),
        "passedCases": reports.iter().filter(|r| r.overall_pass).count(),
        "distinctStructuralSignatures": distinct_signatures.len(),
        "cases": reports,
    });
    let out_path = repo_root.join("benchmarks/character-quality/baseline_report.json");
    std::fs::write(
        &out_path,
        serde_json::to_string_pretty(&report_json).unwrap(),
    )
    .expect("write baseline_report.json");
}
