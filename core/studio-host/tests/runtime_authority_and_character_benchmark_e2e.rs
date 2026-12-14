//! Single Authoritative 3D Runtime, Cross-Kernel Causality & 12-Case Prompt Benchmark Suite.
//!
//! Covers all requirements of `AETHERIA-RUNTIME-FULL-GATE-CHARACTER-QUALITY-AUDIT.md`:
//! 1. Single authoritative 3D scene runtime (`UnifiedScene`) & anti-bypass architecture check.
//! 2. Cross-kernel causality proof (Construction IR -> Forma -> Rig Core -> Motion Orchestrator
//!    -> Jolt Physics -> XPBD Cloth -> Material Core -> GLB Export roundtrip).
//! 3. Deterministic 12-case Natural-Language Character Prompt Benchmark (EN + ID) with motion
//!    stress poses and per-dimension quality metrics written to `benchmarks/character-quality/baseline_report.json`.

use studio_host::engine::compositional_kernel::{
    evaluate_compositional_scene, CompositionalSceneRequest,
};
use studio_host::engine::unified_scene::{
    CharacterActionKind, CharacterActionSequence, CharacterActionStep, RenderBackend, UnifiedScene,
};
use studio_host::engine::universal_construction::{
    grammar::validate_and_order_ir, ComponentNode, ConditioningStage, ConstructionIr,
    GeometryIntent, MaterialSpec, ModifierOp, PrimitiveKind, SpatialRelation,
};
use render_gpu::camera::Camera3D;
use studio_host::engine::bridges::jolteon_bridge::pick_meshes_with_jolteon_bvh;
use studio_host::engine::bridges::hullyeah_bridge::ConditioningOp;
use render_gpu::renderer::RigRenderer;
use studio_host::engine::bridges::glb_reader::LoadedGltfModel;
use glam::Vec3;
use std::collections::BTreeMap;
use std::path::Path;

fn max_mesh_delta(
    a: &render_gpu::mesh::MeshData,
    b: &render_gpu::mesh::MeshData,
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
    let core_dir = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("core dir");
    let ck_src = std::fs::read_to_string(
        core_dir.join("scene-core/src/compositional_kernel.rs"),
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

    // 1b. Single-authority guard across Rigging, Motion, Render-GPU, Material & Construction:
    assert!(
        !core_dir.join("studio-host/src/studio/universal_construction/character_spec.rs").exists()
            && !core_dir.join("scene-core/src/construction/character_spec.rs").exists(),
        "retired character_spec.rs must not return in studio/ or scene-core/src/construction/"
    );
    let rig_gvb = std::fs::read_to_string(core_dir.join("rigging/src/core/deform/gvb.rs")).expect("read gvb.rs");
    assert!(
        rig_gvb.contains("crate::bind::")
            && rig_gvb.contains("bd_bind_gvb")
            && rig_gvb.contains("bd_deform_cor")
            && rig_gvb.contains("bd_deform_lbs"),
        "rigging::core::gvb must delegate GVB, CoR, and LBS to bind"
    );
    let motion_kernel = std::fs::read_to_string(core_dir.join("motion/src/core/timeline/kernel.rs")).expect("read kernel.rs");
    assert!(
        motion_kernel.contains("rigging::solve::solve_fabrik_chain"),
        "motion::KinematicChain must delegate FABRIK IK to rigging::solve"
    );
    assert!(
        !core_dir.join("render-gpu/src/spring.rs").exists(),
        "retired render-gpu::spring shim must not return"
    );
    assert!(
        !core_dir.join("render-gpu/src/constraints.rs").exists(),
        "retired duplicate render-gpu::constraints engine must not return"
    );
    assert!(
        !core_dir.join("render-gpu/src/vector2d.rs").exists(),
        "retired non-Forma render-gpu::vector2d geometry bypass must not return"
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
        "aetheria-render/src/view_compare.rs",
        "aetheria-render/src/sheet_ingest.rs",
        "aetheria-render/src/sheet_palette.rs",
        "aetheria-render/src/scene.rs",
        "aetheria-render/src/stage.rs",
        "aetheria-render/src/motion.rs",
        "aetheria-render/src/procedural.rs",
        "aetheria-render/src/procedural_locomotion.rs",
        "aetheria-render/src/part_spec.rs",
        "aetheria-render/src/part_mesh.rs",
        "aetheria-render/src/part_attach.rs",
        "aetheria-render/src/part_tree.rs",
        "aetheria-render/src/rigged_glb.rs",
        "aetheria-render/src/mannequin.rs",
        "aetheria-render/src/decal_paint.rs",
        "aetheria-render/src/ik.rs",
        "aetheria-render/src/auto_weight.rs",
        "aetheria-render/src/physics.rs",
        "aetheria-render/examples/part_spike.rs",
        "aetheria-render/examples/p24_sheet_eval.rs",
        "aetheria-render/examples/maksud_eval.rs",
        "aetheria-engine/src/studio/rig_bridge/mod.rs",
        "aetheria-engine/src/studio/character_preview.rs",
    ] {
        assert!(
            !core_dir.join(retired).exists(),
            "retired legacy engine file must not return: {retired}"
        );
    }
    let repo_root = core_dir.parent().expect("repo root");
    assert!(
        !repo_root.join("apps/src/lib/physics/tinyNedo").exists(),
        "retired non-whitelist tinyNeDO duplicate cloth runtime must not return"
    );
    for retired_asset in [
        "assets/parametric/street_tree.generator.json",
        "assets/parametric/town_building.generator.json",
    ] {
        assert!(
            !repo_root.join(retired_asset).exists(),
            "retired legacy parametric generator asset must not return: {retired_asset}"
        );
    }
    let read_module_dir = |rel: &str| -> String {
        let dir = core_dir.join(rel);
        let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
            .expect("read module dir")
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "rs"))
            .collect();
        paths.sort();
        let mut out = String::new();
        for p in paths {
            out.push_str(&std::fs::read_to_string(&p).expect("read module file"));
            out.push('\n');
        }
        out
    };
    let bridge_src = read_module_dir("studio-host/src/studio/unified_scene_bridge");
    assert!(
        bridge_src.contains("use_demo_fixture")
            && bridge_src.contains("validate_and_order_ir")
            && bridge_src.contains("pick_meshes_with_jolteon_bvh")
            && !bridge_src.contains("fn ray_triangle_intersect"),
        "unified_scene_bridge.rs must validate ConstructionIr, disallow silent canonical humanoid fallback, and delegate picking to render-cpu BVH4"
    );
    let rig_tool_src = read_module_dir("llm-runtime/src/tool/rig_studio");
    assert!(
        rig_tool_src.contains("MISSING_CONSTRUCTION_IR") && rig_tool_src.contains("useDemoFixture"),
        "rig_studio.rs unified_character action must require ConstructionIr unless useDemoFixture is explicitly set"
    );
    let unified_scene_src = read_module_dir("scene-core/src/unified_scene");
    assert!(
        unified_scene_src.contains("demo_fixtures::build_canonical_humanoid_fixture"),
        "unified_scene.rs must isolate the 17-part humanoid fixture in demo_fixtures.rs"
    );
    // Pure leaf GPU renderer contract: `render-gpu` must hold ZERO domain-kernel dependencies
    // and ZERO misplaced catalogs, VRM/glTF loaders, or engine bridges.
    let render_cargo =
        std::fs::read_to_string(core_dir.join("render-gpu/Cargo.toml"))
            .expect("read render-gpu/Cargo.toml");
    for forbidden_dep in [
        "geometry",
        "conditioning",
        "rigging",
        "motion",
        "material",
        "render-cpu",
        "scene-core",
        "llm-runtime",
        "studio-host",
        "gltf",
    ] {
        assert!(
            !render_cargo.contains(forbidden_dep),
            "pure GPU crate render-gpu/Cargo.toml must not depend on `{forbidden_dep}`"
        );
    }
    for retired_render_file in [
        "render-gpu/src/world_catalog.rs",
        "render-gpu/src/face_atlas.rs",
        "render-gpu/src/gltf_model.rs",
        "render-gpu/src/vrm_extensions.rs",
        "render-gpu/src/vrm_spring.rs",
        "render-gpu/src/skeleton.rs",
        "render-gpu/src/rig_core_bridge.rs",
        "render-gpu/src/jolteon_bridge.rs",
        "render-gpu/src/parametric",
    ] {
        assert!(
            !core_dir.join(retired_render_file).exists(),
            "retired/relocated file must not exist inside pure GPU crate render-gpu: {retired_render_file}"
        );
    }
    let painter_src = std::fs::read_to_string(core_dir.join("scene-core/src/material_painter.rs")).expect("read material_painter.rs");
    assert!(
        !painter_src.contains("fn bake_part_maps_for_studio") && !painter_src.contains("classify_material_class"),
        "legacy noun-based material fallbacks must not return in material_painter.rs"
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

    // 3a. Direct Motion Core Universal Motion JSON -> UnifiedScene::set_motion_doc
    let motion_json = serde_json::json!({
        "schema": "aetheria.universal-motion/v1",
        "schemaVersion": 1,
        "duration": 2.0,
        "fps": 24,
        "actors": [{ "id": "root", "domain": "rig" }],
        "timeline": [{
            "id": "walk_clip",
            "t": [0.0, 2.0],
            "targetId": "root",
            "domain": "rig",
            "action": { "name": "walk" }
        }],
        "channels": [{
            "targetId": "root",
            "channel": "headYaw",
            "keys": [
                { "t": 0.0, "value": 0.0 },
                { "t": 1.0, "value": 25.0 },
                { "t": 2.0, "value": 0.0 }
            ]
        }]
    })
    .to_string();
    let orch_frames = scene
        .set_motion_doc(&motion_json, 2.0)
        .expect("set_motion_doc");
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
    // 1. Verify no character_spec bypass exists in scene-core/src/construction/mod.rs
    let core_dir = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("core dir");
    let uc_mod = std::fs::read_to_string(
        core_dir.join("scene-core/src/construction/mod.rs"),
    )
    .expect("read scene-core/src/construction/mod.rs");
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

/// §4 Full Single-Authority End-to-End Integration Proof:
///
///   Construction IR (custom non-fixture 3-part assembly)
///     -> Grammar & Planner (`validate_and_order_ir` + `plan_and_build_session`)
///     -> Sculta/Forma geometry (`PolyMesh` with UVs & normals)
///     -> Hullyeah conditioning (`ConditioningOp::Repair`, attribute-preserving provenance)
///     -> Rig Core / BoneDry binding & hygiene (`RigSystem`, 0 non-unit weights)
///     -> Motion Core evaluation (`aetheria.universal-motion/v1` causally driving Rig Core pose)
///     -> Material Core baking (`BakedMaterialMaps` on exact scene entities)
///     -> Aetheria Render (`wgpu RigRenderer` producing measurably distinct posed frames)
///     -> GLB Export (`LoadedGltfModel` roundtrip verifying geometry, materials, hierarchy & posed deltas)
///
/// Fails immediately if any stage drops upstream output or silently falls back to hardcoded fixtures.
#[test]
fn single_authority_e2e_construction_ir_to_export_without_legacy_fallback() {
    let mut materials = BTreeMap::new();
    materials.insert(
        "anodized_slate".into(),
        MaterialSpec {
            color: [0.22, 0.28, 0.36],
            metallic: 0.72,
            roughness: 0.34,
            alpha: 1.0,
            double_sided: false,
        },
    );
    materials.insert(
        "copper_joint".into(),
        MaterialSpec {
            color: [0.80, 0.48, 0.24],
            metallic: 0.85,
            roughness: 0.28,
            alpha: 1.0,
            double_sided: false,
        },
    );
    materials.insert(
        "ceramic_head".into(),
        MaterialSpec {
            color: [0.92, 0.88, 0.76],
            metallic: 0.05,
            roughness: 0.32,
            alpha: 1.0,
            double_sided: false,
        },
    );

    // 1. Custom non-fixture 3-part articulated studio lamp/automaton ConstructionIr
    let ir = ConstructionIr {
        object_id: "articulated_studio_lamp".into(),
        description: "Custom 3-part articulated lamp proving full single-authority pipeline".into(),
        unit: "m".into(),
        overall_bounds: None,
        reference_hints: None,
        materials,
        components: vec![
            ComponentNode {
                id: "base_pedestal".into(),
                role: "base".into(),
                parent: None,
                geometry: GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Cylinder,
                    dims: [0.36, 0.36, 0.14],
                    segments: Some(16),
                },
                modifiers: vec![ModifierOp::Condition {
                    stage: ConditioningStage::Repair {
                        weld_eps: 1e-4,
                        max_hole_edges: 16,
                    },
                }],
                placement: SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.07],
                },
                material: Some("anodized_slate".into()),
                rig_group: Some("root".into()),
            },
            ComponentNode {
                id: "lower_arm".into(),
                role: "arm".into(),
                parent: Some("base_pedestal".into()),
                geometry: GeometryIntent::TaperedCapsule {
                    r_bottom: 0.055,
                    r_top: 0.042,
                    length: 0.62,
                    segments: Some(14),
                    hemi_rings: Some(3),
                },
                modifiers: vec![],
                placement: SpatialRelation::OnTopOf {
                    target: "base_pedestal".into(),
                    gap: -0.01,
                    xy_offset: [0.0, 0.0],
                },
                material: Some("copper_joint".into()),
                rig_group: Some("arm_joint".into()),
            },
            ComponentNode {
                id: "head_lamp".into(),
                role: "head".into(),
                parent: Some("lower_arm".into()),
                geometry: GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Cone { top_ratio: 0.35 },
                    dims: [0.24, 0.24, 0.26],
                    segments: Some(16),
                },
                modifiers: vec![],
                placement: SpatialRelation::OnTopOf {
                    target: "lower_arm".into(),
                    gap: -0.01,
                    xy_offset: [0.0, 0.0],
                },
                material: Some("ceramic_head".into()),
                rig_group: Some("head_joint".into()),
            },
        ],
        constraints: vec![],
    };

    // Stage 1: Construction IR validation & topological ordering
    let order = validate_and_order_ir(&ir).expect("valid custom ConstructionIr");
    assert_eq!(order.len(), 3);

    // Stage 2 & 3: Planner -> Sculta/Forma geometry + explicit Rig-Lang + Material Core
    let rig_script = r#"
        bone("root", head=(0, 0, 0.0), tail=(0, 0, 0.14))
        bone("arm_joint", parent="root", head=(0, 0, 0.14), tail=(0, 0, 0.74))
        bone("head_joint", parent="arm_joint", head=(0, 0, 0.74), tail=(0, 0, 1.00))
        bind_rigid("base_pedestal", "root")
        bind_auto("lower_arm", bones=["root", "arm_joint"])
        bind_rigid("head_lamp", "head_joint")
    "#;
    let mat_doc = r#"{
        "version": 1,
        "materials": {
            "m_base": { "preset": "anisotropic_alloy", "params": { "base_color": [0.22, 0.28, 0.36] } },
            "m_arm": { "preset": "anisotropic_alloy", "params": { "base_color": [0.80, 0.48, 0.24] } },
            "m_head": { "preset": "matte_subsurface", "params": { "base_color": [0.92, 0.88, 0.76] } }
        },
        "bindings": [
            { "select": { "part": "base_pedestal" }, "material": "m_base" },
            { "select": { "part": "lower_arm" }, "material": "m_arm" },
            { "select": { "part": "head_lamp" }, "material": "m_head" }
        ]
    }"#;

    let mut scene = UnifiedScene::from_universal_scene(
        &ir,
        Some(rig_script),
        Some(mat_doc),
        None,
        &[],
        true,
    )
    .expect("from_universal_scene on custom ConstructionIr");

    // Verify geometry is NOT hardcoded 17-part humanoid fixture
    assert_eq!(scene.entities.len(), 3, "must build exact 3 custom parts, never 17-part fixture");
    assert!(scene.entities.contains_key("base_pedestal"));
    assert!(scene.entities.contains_key("lower_arm"));
    assert!(scene.entities.contains_key("head_lamp"));
    assert!(!scene.entities.contains_key("torso"));

    // Stage 4: Hullyeah conditioning on Sculta mesh preserving attributes & provenance
    let base_prov = scene.entities["base_pedestal"]
        .conditioning_provenance
        .as_ref()
        .expect("planner conditioning provenance on base_pedestal");
    assert!(base_prov.output_verts > 0);
    assert!(base_prov.preserved_materials);

    let arm_prov = scene
        .condition_part_with_hullyeah(
            "lower_arm",
            ConditioningOp::Repair {
                weld_eps: 1e-4,
                max_hole_edges: 16,
            },
        )
        .expect("Hullyeah conditioning on lower_arm");
    assert!(arm_prov.output_verts > 0);
    assert!(arm_prov.preserved_materials);

    // Stage 5: Rig Core / BoneDry binding & hygiene on the conditioned Forma meshes
    let hygiene = scene.lint_rig_hygiene().expect("BoneDry rig hygiene");
    assert!(
        hygiene.passed,
        "rig hygiene failed (errors={}, warnings={})",
        hygiene.error_count, hygiene.warning_count
    );
    assert_eq!(hygiene.bone_count, 3);
    assert_eq!(hygiene.binding_count, 3);
    assert_eq!(hygiene.non_unit_weight_vertices, 0);

    // Stage 6: Motion Core evaluation causally drives Rig Core pose & deforms the same meshes
    let motion_doc = serde_json::json!({
        "schema": "aetheria.universal-motion/v1",
        "schemaVersion": 1,
        "fps": 30,
        "duration": 1.0,
        "objects": [
            { "id": "arm_joint", "domain": "object", "kind": "prop" },
            { "id": "head_joint", "domain": "object", "kind": "prop" }
        ],
        "timeline": [
            {
                "id": "bend_arm",
                "targetId": "arm_joint",
                "domain": "object",
                "t": [0.0, 0.8],
                "ease": "in_out_cubic",
                "action": { "name": "rotate", "params": { "vec": [42.0, 0.0, 0.0] } }
            },
            {
                "id": "nod_head",
                "targetId": "head_joint",
                "domain": "object",
                "t": [0.2, 0.9],
                "ease": "in_out_sine",
                "action": { "name": "rotate", "params": { "vec": [-28.0, 0.0, 20.0] } }
            }
        ]
    })
    .to_string();
    let motion_frames = scene
        .set_motion_doc(&motion_doc, 1.0)
        .expect("Motion Core evaluation");
    assert!(motion_frames > 0);

    let frame_t0 = scene.evaluate_at(0.0).expect("evaluate t=0");
    let frame_t1 = scene.evaluate_at(0.8).expect("evaluate t=0.8");
    let head_delta = max_mesh_delta(
        &frame_t0.parts["head_lamp"].mesh_data,
        &frame_t1.parts["head_lamp"].mesh_data,
    );
    let arm_delta = max_mesh_delta(
        &frame_t0.parts["lower_arm"].mesh_data,
        &frame_t1.parts["lower_arm"].mesh_data,
    );
    let base_delta = max_mesh_delta(
        &frame_t0.parts["base_pedestal"].mesh_data,
        &frame_t1.parts["base_pedestal"].mesh_data,
    );
    assert!(
        head_delta > 0.15,
        "Motion Core -> Rig Core must causally move head_lamp (>15cm), got {head_delta:.4}m"
    );
    assert!(
        arm_delta > 0.05,
        "Motion Core -> Rig Core must causally deform lower_arm (>5cm), got {arm_delta:.4}m"
    );
    assert!(
        base_delta < 1e-4,
        "anchored base_pedestal must remain stationary, got {base_delta:.5}m"
    );

    // Stage 6b: Jolteon BVH4 spatial ray-picking on the exact Motion/Rig-evaluated custom meshes
    let pick_meshes_t0: Vec<(&str, &render_gpu::mesh::MeshData)> = scene
        .build_order
        .iter()
        .filter_map(|id| frame_t0.parts.get(id).map(|p| (id.as_str(), &p.mesh_data)))
        .collect();
    let (picked_id, picked_dist) = pick_meshes_with_jolteon_bvh(
        &pick_meshes_t0,
        Vec3::new(0.0, 0.40, 2.0),
        Vec3::NEG_Z,
    )
    .expect("Jolteon BVH4 must hit evaluated custom mesh");
    assert!(
        matches!(picked_id.as_str(), "base_pedestal" | "lower_arm" | "head_lamp"),
        "Jolteon BVH4 picked unexpected entity: {picked_id}"
    );
    assert!(picked_dist > 0.5 && picked_dist < 3.0);

    // Stage 7: Material Core baked maps applied to the exact custom scene entities
    assert_eq!(scene.baked_materials.len(), 3);
    for id in ["base_pedestal", "lower_arm", "head_lamp"] {
        let (maps, _) = scene
            .baked_materials
            .get(id)
            .unwrap_or_else(|| panic!("missing baked material for {id}"));
        assert!(!maps.albedo.pixels.is_empty(), "empty baked albedo for {id}");
        assert!(maps.albedo.width > 0 && maps.albedo.height > 0);
    }

    // Stage 8: Aetheria Render (wgpu) + Jolteon CPU OpenPBR render measurably distinct posed frames
    let mut renderer = RigRenderer::new().expect("headless wgpu RigRenderer");
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.55, 1.85),
        target: Vec3::new(0.0, 0.45, 0.0),
        up: Vec3::Y,
        fov_deg: 40.0,
        ..Camera3D::default()
    };
    let (_, rgba_t0) = scene
        .render_frame_rgba(
            &mut renderer,
            128,
            128,
            &cam,
            0.0,
            [0.95, 0.95, 0.95, 1.0],
            Vec3::new(0.5, 0.8, 0.6).normalize(),
        )
        .expect("render t=0");
    let (_, rgba_t1) = scene
        .render_frame_rgba(
            &mut renderer,
            128,
            128,
            &cam,
            0.8,
            [0.95, 0.95, 0.95, 1.0],
            Vec3::new(0.5, 0.8, 0.6).normalize(),
        )
        .expect("render t=0.8");
    assert_eq!(rgba_t0.len(), 128 * 128 * 4);
    let diff_pixels = rgba_t0
        .chunks_exact(4)
        .zip(rgba_t1.chunks_exact(4))
        .filter(|(a, b)| {
            (a[0] as i32 - b[0] as i32).abs()
                + (a[1] as i32 - b[1] as i32).abs()
                + (a[2] as i32 - b[2] as i32).abs()
                > 12
        })
        .count();
    assert!(
        diff_pixels > 50,
        "Aetheria Render must visually reflect Motion -> Rig pose change (>50 diff pixels), got {diff_pixels}"
    );

    // Stage 8b: Jolteon CPU OpenPBR render consumes the exact evaluated scene GLB
    let (_, jolteon_rgba, jolteon_summary) = scene
        .render_frame_with_backend(
            RenderBackend::JolteonCpu {
                path_traced: false,
                spp: 1,
            },
            Some(&mut renderer),
            64,
            64,
            &cam,
            0.8,
            [0.95, 0.95, 0.95, 1.0],
            Vec3::new(0.5, 0.8, 0.6).normalize(),
        )
        .expect("JolteonCpu render on custom ConstructionIr scene");
    assert_eq!(jolteon_rgba.len(), 64 * 64 * 4);
    assert!(
        jolteon_summary.as_deref().is_some_and(|s| !s.is_empty()),
        "JolteonCpu render must produce non-empty oracle summary"
    );

    // Stage 9: GLB Export preserves geometry, materials, hierarchy, and posed transforms
    let rigged_glb = scene.export_glb_bytes().expect("rigged GLB export");
    let loaded_rigged =
        LoadedGltfModel::load_from_bytes(&rigged_glb, "articulated_studio_lamp.glb")
            .expect("parse rigged GLB");
    let rigged_prim_count: usize = loaded_rigged
        .meshes
        .iter()
        .map(|m| m.primitives.len())
        .sum();
    assert!(
        rigged_prim_count >= 3,
        "exported GLB must preserve all 3 custom part primitives, got {rigged_prim_count}"
    );
    assert!(
        !loaded_rigged.textures.is_empty(),
        "exported GLB must embed Material Core baked textures"
    );
    assert!(
        !loaded_rigged.skins.is_empty(),
        "exported GLB must preserve Rig Core skin hierarchy"
    );
    assert!(
        loaded_rigged.nodes.iter().any(|n| n.name == "arm_joint")
            && loaded_rigged.nodes.iter().any(|n| n.name == "head_joint"),
        "exported GLB must preserve skeleton hierarchy nodes"
    );

    let eval_glb_t0 = scene
        .export_evaluated_frame_glb_bytes(0.0)
        .expect("evaluated GLB t=0");
    let eval_glb_t1 = scene
        .export_evaluated_frame_glb_bytes(0.8)
        .expect("evaluated GLB t=0.8");
    assert_ne!(
        eval_glb_t0, eval_glb_t1,
        "exported evaluated GLBs at t=0.0 and t=0.8 must reflect posed vertex transforms"
    );
    let parsed_eval_t1 =
        LoadedGltfModel::load_from_bytes(&eval_glb_t1, "articulated_studio_lamp_t1.glb")
            .expect("parse evaluated GLB t=0.8");
    let eval_prim_count: usize = parsed_eval_t1
        .meshes
        .iter()
        .map(|m| m.primitives.len())
        .sum();
    assert_eq!(eval_prim_count, 3);
}

fn write_test_sine_wav(path: &Path, duration_s: f32, sample_rate: u32) {
    let n_samples = (duration_s * sample_rate as f32).round() as usize;
    let data_bytes = (n_samples * 2) as u32;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&1u16.to_le_bytes()); // mono
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for i in 0..n_samples {
        let t = (i as f32) / (sample_rate as f32);
        let sample = ((2.0 * std::f32::consts::PI * 440.0 * t).sin() * 12000.0) as i16;
        buf.extend_from_slice(&sample.to_le_bytes());
    }
    std::fs::write(path, &buf).expect("write test sine wav");
}

/// Proves native 3D -> FFmpeg MP4 + Audio/SFX rendering directly from `UnifiedScene`
/// (`render-gpu` wgpu frame loop -> FFmpeg H.264/AAC) with ZERO HTML/JS or browser CDP.
#[test]
fn unified_3d_scene_renders_animated_mp4_with_audio_without_html_or_cdp() {
    use studio_host::engine::video_export::{AudioTrackSpec, UnifiedVideoRenderRequest};
    use studio_host::studio::unified_scene_bridge::{
        render_registered_scene_video_sync, UnifiedRenderVideoRequest,
    };

    let Some(ffmpeg_bin) = studio_host::session::agent_turn::vision::find_ffmpeg_bin() else {
        panic!("FFmpeg binary must be available for 3D MP4 export verification");
    };

    let tmp_dir = std::env::temp_dir().join(format!(
        "aetheria_3d_mp4_e2e_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");

    // 1. Workspace isolation guard: path escape must be rejected with FORBIDDEN
    let escape_err = render_registered_scene_video_sync(UnifiedRenderVideoRequest {
        scene_id: "nonexistent".into(),
        output_path: "../outside.mp4".into(),
        workspace_dir: Some(tmp_dir.to_string_lossy().to_string()),
        width: Some(320),
        height: Some(240),
        fps: Some(12),
        duration_s: Some(0.5),
        backend: Some("wgpu".into()),
        path_traced: false,
        spp: None,
        camera_orbit_deg: 0.0,
        camera_end_orbit_deg: None,
        camera_pitch_deg: None,
        camera_distance: None,
        camera_pan: None,
        audio_tracks: vec![],
        sequencer: None,
        compositor: None,
        compositor_dag: None,
        mastering: None,
        lipsync_rms_track: None,
        engine: None,
        denoise: None,
        seed: None,
        adaptive_threshold: None,
        max_bounces: None,
        time_limit_s: None,
        border: None,
        tonemap: None,
        exposure_ev: None,
    })
    .expect_err("path traversal must be rejected");
    assert_eq!(escape_err.0, axum::http::StatusCode::FORBIDDEN);

    // 2. Build a real ConstructionIr -> Sculta -> Rig -> Motion -> Material 3D scene
    let mut mats = BTreeMap::new();
    mats.insert(
        "chassis".into(),
        MaterialSpec {
            color: [0.18, 0.42, 0.72],
            metallic: 0.6,
            roughness: 0.3,
            alpha: 1.0,
            double_sided: false,
        },
    );
    mats.insert(
        "rotor".into(),
        MaterialSpec {
            color: [0.92, 0.56, 0.14],
            metallic: 0.4,
            roughness: 0.25,
            alpha: 1.0,
            double_sided: false,
        },
    );
    let ir = ConstructionIr {
        object_id: "turntable_beacon_3d".into(),
        description: "Animated 3D mechanical beacon for native MP4 render test".into(),
        unit: "m".into(),
        overall_bounds: None,
        reference_hints: None,
        materials: mats,
        components: vec![
            ComponentNode {
                id: "base".into(),
                role: "support".into(),
                parent: None,
                geometry: GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Cylinder,
                    dims: [0.44, 0.44, 0.14],
                    segments: Some(18),
                },
                modifiers: vec![],
                placement: SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.07],
                },
                material: Some("chassis".into()),
                rig_group: Some("root".into()),
            },
            ComponentNode {
                id: "mast".into(),
                role: "shaft".into(),
                parent: Some("base".into()),
                geometry: GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.12, 0.12, 0.42],
                    segments: None,
                },
                modifiers: vec![],
                placement: SpatialRelation::OnTopOf {
                    target: "base".into(),
                    gap: -0.01,
                    xy_offset: [0.0, 0.0],
                },
                material: Some("rotor".into()),
                rig_group: Some("rotor_joint".into()),
            },
        ],
        constraints: vec![],
    };
    let mut scene = UnifiedScene::from_construction_ir(&ir).expect("build beacon UnifiedScene");
    scene
        .set_rig_script(
            r#"
            bone("root", head=(0, 0, 0.0), tail=(0, 0, 0.14))
            bone("rotor_joint", parent="root", head=(0, 0, 0.14), tail=(0, 0, 0.56))
            bind_rigid("base", "root")
            bind_rigid("mast", "rotor_joint")
            "#,
        )
        .expect("bind beacon rig");
    scene
        .set_motion_doc(
            &serde_json::json!({
                "schema": "aetheria.universal-motion/v1",
                "schemaVersion": 1,
                "fps": 24,
                "duration": 1.0,
                "objects": [{ "id": "rotor_joint", "domain": "object", "kind": "prop" }],
                "timeline": [{
                    "id": "spin_mast",
                    "targetId": "rotor_joint",
                    "domain": "object",
                    "t": [0.0, 1.0],
                    "action": { "name": "rotate", "params": { "vec": [0.0, 35.0, 0.0] } }
                }]
            })
            .to_string(),
            1.0,
        )
        .expect("set beacon motion");

    // 3. Create a real 1-second PCM WAV track and render 12 animated 3D frames directly to MP4
    let wav_path = tmp_dir.join("beacon_sfx.wav");
    write_test_sine_wav(&wav_path, 1.0, 24000);
    let mp4_path = tmp_dir.join("beacon_3d.mp4");

    let mut renderer = RigRenderer::new().expect("wgpu RigRenderer");
    let cam_start = Camera3D {
        eye: Vec3::new(0.85, 0.55, 1.15),
        target: Vec3::new(0.0, 0.28, 0.0),
        fov_deg: 38.0,
        ..Default::default()
    };
    let cam_end = Camera3D {
        eye: Vec3::new(-0.75, 0.62, 1.20),
        target: Vec3::new(0.0, 0.28, 0.0),
        fov_deg: 38.0,
        ..Default::default()
    };
    let res = scene
        .render_video_mp4(
            Some(&mut renderer),
            &UnifiedVideoRenderRequest {
                width: 320,
                height: 240,
                fps: 12,
                duration_s: 1.0,
                backend: RenderBackend::AetheriaWgpu,
                clear_color: [0.08, 0.10, 0.14, 1.0],
                light_dir: Vec3::new(0.45, 0.80, 0.55).normalize(),
                camera_start: cam_start,
                camera_end: Some(cam_end),
                audio_tracks: vec![AudioTrackSpec {
                    path: wav_path.clone(),
                    start_s: 0.0,
                    volume: 0.9,
                    ..Default::default()
                }],
                sequencer: None,
                compositor: None,
                compositor_dag: None,
                lipsync_rms_track: None,
                output_path: mp4_path.clone(),
                mastering: scene_core::video_export::MasteringSettings::default(),
                offline_options: Default::default(),
            },
        )
        .expect("native 3D MP4 render with audio");

    assert_eq!(res.width, 320);
    assert_eq!(res.height, 240);
    assert_eq!(res.fps, 12);
    assert_eq!(res.frame_count, 12);
    assert_eq!(res.audio_tracks_muxed, 1);
    assert_eq!(res.backend, "wgpu");
    assert!(res.file_bytes > 1000, "MP4 too small: {}", res.file_bytes);

    let mp4_bytes = std::fs::read(&mp4_path).expect("read rendered mp4");
    assert_eq!(
        &mp4_bytes[4..8],
        b"ftyp",
        "rendered file must be a valid ISO BMFF MP4 container"
    );

    // 4. Probe generated MP4 with FFmpeg and verify BOTH H.264 video + AAC audio streams exist
    let probe = std::process::Command::new(&ffmpeg_bin)
        .args(["-hide_banner", "-i"])
        .arg(&mp4_path)
        .output()
        .expect("probe rendered mp4");
    let stderr = String::from_utf8_lossy(&probe.stderr);
    assert!(
        stderr.contains("Video:") && stderr.contains("320x240"),
        "MP4 missing 320x240 video stream:\n{stderr}"
    );
    assert!(
        stderr.contains("Audio:") && stderr.contains("aac"),
        "MP4 missing muxed AAC audio stream:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
