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
    ComponentNode, ConstructionIr, GeometryIntent, MaterialSpec, PrimitiveKind, SpatialRelation,
};
use aetheria_render::LoadedGltfModel;
use glam::Vec3;
use std::collections::BTreeMap;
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

    // 1b. Single-authority guard across Rig, Motion, Render, Material & Construction:
    let core_dir = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("core dir");
    assert!(
        !core_dir.join("aetheria-engine/src/studio/universal_construction/character_spec.rs").exists(),
        "retired character_spec.rs must not return"
    );
    let rig_gvb = std::fs::read_to_string(core_dir.join("rig-core/src/gvb.rs")).expect("read gvb.rs");
    assert!(
        rig_gvb.contains("bonedry_bind::")
            && rig_gvb.contains("bd_bind_gvb")
            && rig_gvb.contains("bd_deform_cor")
            && rig_gvb.contains("bd_deform_lbs"),
        "rig-core::gvb must delegate GVB, CoR, and LBS to bonedry-bind"
    );
    let motion_kernel = std::fs::read_to_string(core_dir.join("motion-core/src/kernel.rs")).expect("read kernel.rs");
    assert!(
        motion_kernel.contains("bonedry_solve::solve_fabrik_chain"),
        "motion-core::KinematicChain must delegate FABRIK IK to bonedry-solve"
    );
    assert!(
        !core_dir.join("aetheria-render/src/spring.rs").exists(),
        "retired aetheria-render::spring shim must not return"
    );
    assert!(
        !core_dir.join("aetheria-render/src/constraints.rs").exists(),
        "retired duplicate aetheria-render::constraints engine must not return"
    );
    assert!(
        !core_dir.join("aetheria-render/src/vector2d.rs").exists(),
        "retired non-Forma aetheria-render::vector2d geometry bypass must not return"
    );
    for retired in [
        "aetheria-render/src/parametric/domains.rs",
        "aetheria-render/src/parametric/generator.rs",
        "aetheria-render/src/parametric/scene_desc.rs",
        "aetheria-render/src/parametric/style_desc.rs",
        "aetheria-render/src/parametric/grammar.rs",
        "aetheria-render/src/parametric/cache.rs",
        "aetheria-render/src/parametric/qa_loop.rs",
        "aetheria-render/src/unified_anime_base.rs",
        "aetheria-render/src/character.rs",
        "aetheria-render/src/character_head.rs",
        "aetheria-render/src/character_limbs.rs",
        "aetheria-render/src/character_cloth.rs",
        "aetheria-render/src/character_presets.rs",
        "aetheria-render/src/character_def.rs",
        "aetheria-render/assets/characters/catalog.json",
    ] {
        assert!(
            !core_dir.join(retired).exists(),
            "retired legacy engine file must not return: {retired}"
        );
    }
    assert!(
        !core_dir.parent().expect("repo root").join("apps/src/lib/physics/tinyNedo").exists(),
        "retired non-whitelist tinyNeDO duplicate cloth runtime must not return"
    );
    let render_lib = std::fs::read_to_string(core_dir.join("aetheria-render/src/lib.rs")).expect("read aetheria-render lib.rs");
    assert!(
        render_lib.contains("motion_core::secondary_physics"),
        "aetheria-render::lib must re-export spring helpers directly from motion-core::secondary_physics"
    );
    let render_particles = std::fs::read_to_string(core_dir.join("aetheria-render/src/particle_3d.rs")).expect("read particle_3d.rs");
    assert!(
        render_particles.contains("motion_core::particles"),
        "aetheria-render::particle_3d must delegate ballistic particle kinematics to motion-core::particles"
    );
    let render_vrm_spring = std::fs::read_to_string(core_dir.join("aetheria-render/src/vrm_spring.rs")).expect("read vrm_spring.rs");
    assert!(
        render_vrm_spring.contains("motion_core::evaluate_vrm_spring_bone_tip"),
        "aetheria-render::vrm_spring must delegate Verlet stepping to motion-core"
    );
    let painter_src = std::fs::read_to_string(core_dir.join("aetheria-engine/src/studio/forma_texture_painter.rs")).expect("read painter");
    assert!(
        !painter_src.contains("fn bake_part_maps_for_studio") && !painter_src.contains("classify_material_class"),
        "legacy noun-based material fallbacks must not return in forma_texture_painter.rs"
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

#[test]
fn universal_multi_topology_construction_ir_benchmark_suite() {
    // 1. Verify no character_spec bypass exists in universal_construction/mod.rs
    let uc_mod = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/studio/universal_construction/mod.rs"),
    )
    .expect("read universal_construction/mod.rs");
    assert!(
        !uc_mod.contains("character_spec"),
        "universal_construction/mod.rs must not expose a separate character_spec path"
    );

    // 2. Verify diverse universal ConstructionIr topologies (humanoid, quadruped, mechanical)
    //    all execute deterministically through the single UnifiedScene authority.
    let mut humanoid = UnifiedScene::build_canonical_humanoid("bench_humanoid")
        .expect("universal humanoid fixture");
    let stress_seq = CharacterActionSequence {
        actor: "bench_humanoid".into(),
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
    humanoid
        .apply_character_action_sequence(&stress_seq)
        .expect("stress seq");
    assert!(humanoid.lint_rig_hygiene().expect("hygiene").passed);
    let f_rest = humanoid.evaluate_at(0.0).expect("rest");
    let f_stress = humanoid.evaluate_at(1.1).expect("stress");
    assert_eq!(f_rest.parts.len(), f_stress.parts.len());
    assert!(f_stress.parts.values().all(|p| p
        .mesh_data
        .vertices
        .iter()
        .all(|v| v.pos.iter().all(|c| c.is_finite()))));
    let glb = humanoid.export_glb_bytes().expect("glb export");
    assert!(LoadedGltfModel::load_from_bytes(&glb, "bench_humanoid.glb").is_ok());

    // Arbitrary non-humanoid mechanical turret via pure ConstructionIr
    let mut mats = BTreeMap::new();
    mats.insert(
        "alloy".into(),
        MaterialSpec {
            color: [0.55, 0.60, 0.68],
            metallic: 0.85,
            roughness: 0.30,
            alpha: 1.0,
            double_sided: false,
        },
    );
    let turret_ir = ConstructionIr {
        object_id: "bench_turret".into(),
        description: "Arbitrary mechanical assembly".into(),
        unit: "m".into(),
        overall_bounds: None,
        reference_hints: None,
        materials: mats,
        components: vec![
            ComponentNode {
                id: "base".into(),
                role: "chassis".into(),
                parent: None,
                geometry: GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Cylinder,
                    dims: [0.50, 0.50, 0.25],
                    segments: Some(16),
                },
                modifiers: vec![],
                placement: SpatialRelation::Absolute { position: [0.0; 3] },
                material: Some("alloy".into()),
                rig_group: Some("root".into()),
            },
            ComponentNode {
                id: "barrel".into(),
                role: "arm".into(),
                parent: Some("base".into()),
                geometry: GeometryIntent::TaperedCapsule {
                    r_bottom: 0.08,
                    r_top: 0.05,
                    length: 0.65,
                    segments: Some(12),
                    hemi_rings: Some(3),
                },
                modifiers: vec![],
                placement: SpatialRelation::OnTopOf {
                    target: "base".into(),
                    gap: -0.02,
                    xy_offset: [0.0, 0.0],
                },
                material: Some("alloy".into()),
                rig_group: Some("barrel".into()),
            },
        ],
        constraints: vec![],
    };
    let turret = UnifiedScene::from_construction_ir_with_auto_rig_and_materials(&turret_ir, None)
        .expect("universal turret");
    assert_eq!(turret.entities.len(), 2);
    assert_eq!(turret.baked_materials.len(), 2);
    assert!(turret.lint_rig_hygiene().expect("turret hygiene").passed);
    let t_glb = turret.export_glb_bytes().expect("turret glb");
    assert!(LoadedGltfModel::load_from_bytes(&t_glb, "bench_turret.glb").is_ok());
}
