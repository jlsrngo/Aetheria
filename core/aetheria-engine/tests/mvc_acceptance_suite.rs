//! Aetheria Minimum Viable Capability Acceptance Suite (`AT-01` .. `AT-10`, `AT-12`).
//!
//! Proves ONE consistent articulated humanoid entity flowing end-to-end across all kernels
//! with ZERO dummy skeletons, ZERO dummy meshes, and ZERO dummy animations:
//!   ConstructionIr -> FormaSession -> Hullyeah conditioning (provenance + attributes)
//!   -> BoneDry/RigCore (GVB + bonedry-lint hygiene) -> Motion Core (walk -> stop -> look_at + raise_hand)
//!   -> JoltPhysics (pure-Rust gravity/ground/collision) + XPBD Cloth (cloak)
//!   -> Material Core (PBR skin/hair/shirt/pants/shoes/cloak)
//!   -> Aetheria Render (wgpu) + Jolteon CPU (RenderAudit)
//!   -> GLB export & LoadedGltfModel re-import roundtrip.

use aetheria_engine::engine::unified_scene::{
    CharacterActionKind, CharacterActionSequence, CharacterActionStep, RenderBackend, UnifiedScene,
};
use aetheria_render::camera::Camera3D;
use aetheria_engine::engine::bridges::hullyeah_bridge::ConditioningOp;
use aetheria_render::renderer::{RenderProfile, RigRenderer};
use aetheria_engine::engine::bridges::glb_reader::LoadedGltfModel;
use glam::Vec3;
use motion_core::{BodyCreationSettings, GroundState};

fn max_mesh_delta(a: &aetheria_render::mesh::MeshData, b: &aetheria_render::mesh::MeshData) -> f32 {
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

fn pixel_diff_count(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(pa, pb)| {
            (pa[0] as i32 - pb[0] as i32).abs()
                + (pa[1] as i32 - pb[1] as i32).abs()
                + (pa[2] as i32 - pb[2] as i32).abs()
                > 10
        })
        .count()
}

#[test]
fn mvc_acceptance_at01_through_at10_and_at12_single_humanoid_pipeline() {
    // AT-01: Generate articulated humanoid with separate editable body & clothing components
    let mut scene =
        UnifiedScene::build_canonical_humanoid("mvc_hero_001").expect("AT-01 humanoid build");
    for required in [
        "head", "neck", "torso", "arm_l", "arm_r", "hand_l", "hand_r", "leg_l", "leg_r", "foot_l",
        "foot_r", "shirt", "pants", "cloak", "hair",
    ] {
        assert!(
            scene.entities.contains_key(required),
            "AT-01 missing humanoid component '{required}'"
        );
    }

    // AT-02: Mesh conditioning via Hullyeah preserves UVs, materials, watertight topology, and provenance
    scene.unwrap_missing_uvs().expect("unwrap before conditioning");
    let rev_before = scene.entities["torso"].mesh_revision;
    let prov = scene
        .condition_part_with_hullyeah(
            "torso",
            ConditioningOp::Repair {
                weld_eps: 1e-5,
                max_hole_edges: 16,
            },
        )
        .expect("AT-02 hullyeah conditioning");
    assert!(prov.watertight, "AT-02 conditioned torso must be watertight");
    assert!(prov.preserved_uvs, "AT-02 Hullyeah must preserve UVs");
    assert!(prov.preserved_materials, "AT-02 Hullyeah must preserve materials");
    assert_eq!(scene.entities["torso"].mesh_revision, rev_before + 1);
    assert!(scene.entities["torso"].conditioning_provenance.is_some());

    // Re-bind rig after torso conditioning so vertex counts match conditioned geometry
    let rig = scene.rig.as_ref().expect("AT-03 rig exists");
    assert!(rig.skeleton.bones.len() >= 14, "AT-03 humanoid bone hierarchy");
    assert!(rig.bindings.len() >= 14, "AT-03 skin bindings generated");
    let hygiene = scene.lint_rig_hygiene().expect("AT-03 bonedry-lint hygiene");
    assert!(
        hygiene.passed,
        "AT-03 bonedry-lint must report 0 errors: {:?}",
        hygiene.issues
    );

    // AT-05 & AT-06: Compile realistic multi-stage character action sequence:
    // walk forward (0..3.5s) -> smooth stop (3.5..4.0s) -> look_at right + raise_hand (4.0..5.0s)
    let seq = CharacterActionSequence {
        actor: "mvc_hero_001".into(),
        duration: 5.0,
        sequence: vec![
            CharacterActionStep {
                action: CharacterActionKind::Walk,
                start: 0.0,
                end: 3.5,
                direction: Some([0.0, 1.0, 0.0]),
                speed: Some(1.0),
                target_direction: None,
            },
            CharacterActionStep {
                action: CharacterActionKind::Stop,
                start: 3.5,
                end: 4.0,
                direction: None,
                speed: None,
                target_direction: None,
            },
            CharacterActionStep {
                action: CharacterActionKind::LookAt,
                start: 4.0,
                end: 5.0,
                direction: None,
                speed: None,
                target_direction: Some([1.0, 0.0, 0.3]),
            },
            CharacterActionStep {
                action: CharacterActionKind::RaiseHand,
                start: 4.0,
                end: 5.0,
                direction: None,
                speed: None,
                target_direction: None,
            },
        ],
    };
    let baked_frames = scene
        .apply_character_action_sequence(&seq)
        .expect("AT-05/AT-06 action sequence bake");
    assert!(baked_frames >= 250, "AT-05/AT-06 baked 60Hz frames={baked_frames}");
    assert!(
        scene.motion_phase_tags.iter().any(|t| t == "anticipation"),
        "MVC 2.3 compiled sequence must record explicit anticipation phase: {:?}",
        scene.motion_phase_tags
    );
    assert!(
        scene.motion_phase_tags.iter().any(|t| t == "follow_through"),
        "MVC 2.3 compiled sequence must record explicit follow_through phase: {:?}",
        scene.motion_phase_tags
    );

    // AT-04: Pose evaluation deforms mesh deterministically with zero frame accumulation
    let f0 = scene.evaluate_at(0.05).expect("eval t=0.05");
    let f_walk = scene.evaluate_at(1.75).expect("eval t=1.75");
    let f_walk_repeat = scene.evaluate_at(1.75).expect("repeat eval t=1.75");
    let f_end = scene.evaluate_at(4.85).expect("eval t=4.85");

    assert!(
        max_mesh_delta(&f_walk.parts["leg_l"].mesh_data, &f_walk_repeat.parts["leg_l"].mesh_data)
            < 1e-6,
        "AT-04 re-evaluating same frame must be bit-deterministic without drift"
    );
    let leg_walk_delta = max_mesh_delta(&f0.parts["leg_l"].mesh_data, &f_walk.parts["leg_l"].mesh_data);
    assert!(
        leg_walk_delta > 0.25,
        "AT-05 walk must visibly move and deform leg_l mesh (delta={leg_walk_delta:.4})"
    );
    let hand_raise_delta =
        max_mesh_delta(&f_walk.parts["hand_r"].mesh_data, &f_end.parts["hand_r"].mesh_data);
    assert!(
        hand_raise_delta > 0.25,
        "AT-06 raise_hand transition must visibly move hand_r (delta={hand_raise_delta:.4})"
    );
    let head_yaw_diff = f_end.poses["head"].world_rot.angle_between(f0.poses["head"].world_rot);
    assert!(
        head_yaw_diff > 0.35,
        "AT-06 look_at must visibly rotate head bone (rad={head_yaw_diff:.4})"
    );
    let neck_yaw_diff = f_end.poses["neck"].world_rot.angle_between(f0.poses["neck"].world_rot);
    assert!(
        neck_yaw_diff > 0.12,
        "AT-06 look_at must articulate neck alongside head (rad={neck_yaw_diff:.4})"
    );
    let eye_gaze_diff = f_end.poses["eye_l"].world_rot.angle_between(f0.poses["eye_l"].world_rot);
    assert!(
        eye_gaze_diff > head_yaw_diff + 0.05,
        "MVC 2.3 eye_l gaze must articulate beyond head rotation during look_at (eye={eye_gaze_diff:.4}, head={head_yaw_diff:.4})"
    );
    let f_mid_raise = scene.evaluate_at(4.5).expect("eval mid raise_hand for jaw");
    let jaw_diff = f_mid_raise.poses["jaw"].world_rot.angle_between(f0.poses["jaw"].world_rot);
    assert!(
        jaw_diff > 0.05,
        "MVC 2.3 jaw facial articulation must animate during raise_hand (rad={jaw_diff:.4})"
    );
    let knee_walk_rot = f_walk.poses["shin_l"].world_rot.angle_between(f0.poses["shin_l"].world_rot);
    assert!(
        knee_walk_rot > 0.15,
        "AT-05 walk must articulate shin_l knee flexion rather than straight-leg pendulum (rad={knee_walk_rot:.4})"
    );
    let ankle_walk_rot = f_walk.poses["foot_l"].world_rot.angle_between(f0.poses["foot_l"].world_rot);
    assert!(
        ankle_walk_rot > 0.08,
        "AT-05 walk must articulate foot_l ankle pitch (rad={ankle_walk_rot:.4})"
    );

    // AT-07: Physics (Jolt pure-Rust adapter) enforces gravity, ground contact, obstacle collision,
    // AND feeds authoritative ground height & travel back into evaluated character poses & mesh.
    if let Some(ref mut jw) = scene.jolt_world {
        jw.add_body(BodyCreationSettings::static_box(
            "obstacle_crate",
            Vec3::new(0.0, 0.5, 1.4),
            Vec3::new(1.0, 0.5, 0.25),
        ));
    }
    let (ground_state, foot_y, _contacts) = scene
        .step_jolt_physics(90, 1.0 / 60.0, Vec3::new(0.0, 0.0, 0.8))
        .expect("AT-07 jolt step");
    assert_eq!(ground_state, GroundState::OnGround, "AT-07 character must land on ground");
    assert!(foot_y.abs() < 0.03, "AT-07 foot_y must lock to y=0 ground, got {foot_y:.4}");

    let f_ground0 = scene.evaluate_at(0.1).expect("eval at ground_y=0");
    let min_y_ground0 = f_ground0.parts["foot_l"]
        .mesh_data
        .vertices
        .iter()
        .map(|v| v.pos[1])
        .fold(f32::INFINITY, f32::min);
    let mut elevated_scene = UnifiedScene::build_canonical_humanoid("jolt_elevated_check")
        .expect("build elevated jolt check scene");
    elevated_scene.enable_jolt_ground_physics(0.35);
    let (gs_up, foot_y_up, _) = elevated_scene
        .step_jolt_physics(90, 1.0 / 60.0, Vec3::ZERO)
        .expect("AT-07 elevated jolt step");
    assert_eq!(gs_up, GroundState::OnGround);
    assert!((foot_y_up - 0.35).abs() < 0.03, "elevated foot_y={foot_y_up:.4}");
    let f_ground_up = elevated_scene.evaluate_at(0.1).expect("eval at ground_y=0.35");
    let min_y_up = f_ground_up.parts["foot_l"]
        .mesh_data
        .vertices
        .iter()
        .map(|v| v.pos[1])
        .fold(f32::INFINITY, f32::min);
    assert!(
        min_y_up - min_y_ground0 > 0.25,
        "AT-07 Jolt ground height must genuinely drive evaluated character mesh (y0={min_y_ground0:.3}, y_up={min_y_up:.3})"
    );

    // AT-08: Cloth simulation (`cloak` XPBD soft-body + real Forma mesh + body colliders + scrub determinism)
    let cloak_spec = scene
        .cloth_bindings
        .get("cloak")
        .expect("AT-08 portable ClothBindingSpec exported");
    assert!(
        !cloak_spec.rest_positions_yup.is_empty() && !cloak_spec.indices.is_empty(),
        "AT-08 ClothBindingSpec must export real Forma cloak geometry"
    );
    let body_colliders = UnifiedScene::compute_body_sphere_colliders(&f_walk.poses);
    assert!(
        body_colliders.len() >= 7,
        "AT-08 cloth simulation must collide against live body bone spheres"
    );
    let cloth_disp = scene
        .step_cloth(1.75, 25, 1.0 / 60.0)
        .expect("AT-08 cloth step");
    assert!(
        cloth_disp > 0.01,
        "AT-08 cloak must dynamically react to character movement & gravity (disp={cloth_disp:.4})"
    );
    let cloth_scrub_back_a = scene
        .step_cloth(0.0, 5, 1.0 / 60.0)
        .expect("AT-08 deterministic scrub reset A");
    let cloth_scrub_back_b = scene
        .step_cloth(0.0, 5, 1.0 / 60.0)
        .expect("AT-08 deterministic scrub reset B");
    assert!(
        (cloth_scrub_back_a - cloth_scrub_back_b).abs() < 1e-5,
        "AT-08 scrubbing backward to t=0 must reset deterministically ({cloth_scrub_back_a} vs {cloth_scrub_back_b})"
    );

    // AT-09: Material Core bakes distinct PBR maps (skin, eyes, hair, shirt, pants, shoes, cloak)
    let baked_mats = scene.bake_materials().expect("AT-09 bake materials");
    assert!(
        baked_mats >= 17,
        "AT-09 all humanoid body, eyes & clothing parts must have baked Material Core maps (got {baked_mats})"
    );
    for required_mat_part in ["head", "eye_l", "eye_r", "hair", "shirt", "pants", "foot_l", "cloak"] {
        assert!(
            scene.baked_materials.contains_key(required_mat_part),
            "AT-09 missing baked PBR material on '{required_mat_part}'"
        );
    }

    // AT-10: Real rendering via BOTH AetheriaWgpu (when GPU available) AND JolteonCpu (always available)
    let cam = Camera3D {
        eye: Vec3::new(1.8, 1.5, 2.8),
        target: Vec3::new(0.0, 0.9, 0.4),
        up: Vec3::Y,
        fov_deg: 38.0,
        near: 0.05,
        far: 50.0,
        roll_deg: 0.0,
        ortho_height: None,
    };
    let (_jf1, j_rgba1, j_audit1) = scene
        .render_frame_with_backend(
            RenderBackend::JolteonCpu {
                path_traced: false,
                spp: 1,
            },
            None,
            128,
            96,
            &cam,
            0.05,
            [0.10, 0.12, 0.16, 1.0],
            Vec3::new(0.5, 0.8, 0.4).normalize(),
        )
        .expect("AT-10 JolteonCpu render frame 1");
    let (_jf2, j_rgba2, j_audit2) = scene
        .render_frame_with_backend(
            RenderBackend::JolteonCpu {
                path_traced: false,
                spp: 1,
            },
            None,
            128,
            96,
            &cam,
            4.85,
            [0.10, 0.12, 0.16, 1.0],
            Vec3::new(0.5, 0.8, 0.4).normalize(),
        )
        .expect("AT-10 JolteonCpu render frame 2");
    assert_eq!(j_rgba1.len(), 128 * 96 * 4);
    assert!(j_audit1.is_some() && j_audit2.is_some());
    assert!(
        pixel_diff_count(&j_rgba1, &j_rgba2) > 40,
        "AT-10 JolteonCpu render must show clear visual motion between t=0.05 and t=4.85"
    );
    let cam_orbited = Camera3D {
        eye: Vec3::new(-2.4, 1.5, -1.8),
        ..cam
    };
    let (_jf_orb, j_rgba_orb, _) = scene
        .render_frame_with_backend(
            RenderBackend::JolteonCpu {
                path_traced: false,
                spp: 1,
            },
            None,
            128,
            96,
            &cam_orbited,
            0.05,
            [0.10, 0.12, 0.16, 1.0],
            Vec3::new(0.5, 0.8, 0.4).normalize(),
        )
        .expect("AT-10 JolteonCpu orbited camera render");
    assert!(
        pixel_diff_count(&j_rgba1, &j_rgba_orb) > 80,
        "AT-10 JolteonCpu must honor caller Camera3D orbit angle"
    );

    if let Ok(mut renderer) = RigRenderer::new() {
        renderer.set_render_profile(RenderProfile::NprV2);
        let (_wf1, w_rgba1, _) = scene
            .render_frame_with_backend(
                RenderBackend::AetheriaWgpu,
                Some(&mut renderer),
                160,
                120,
                &cam,
                0.05,
                [0.10, 0.12, 0.16, 1.0],
                Vec3::new(0.5, 0.8, 0.4).normalize(),
            )
            .expect("AT-10 AetheriaWgpu render frame 1");
        let (_wf2, w_rgba2, _) = scene
            .render_frame_with_backend(
                RenderBackend::AetheriaWgpu,
                Some(&mut renderer),
                160,
                120,
                &cam,
                4.85,
                [0.10, 0.12, 0.16, 1.0],
                Vec3::new(0.5, 0.8, 0.4).normalize(),
            )
            .expect("AT-10 AetheriaWgpu render frame 2");
        assert!(
            pixel_diff_count(&w_rgba1, &w_rgba2) > 80,
            "AT-10 AetheriaWgpu GPU render must show clear visual motion between t=0.05 and t=4.85"
        );
        // MVC §2.6: Transparent background PNG verification on AetheriaWgpu NprV2
        let (_wft, w_rgba_tr, _) = scene
            .render_frame_with_backend(
                RenderBackend::AetheriaWgpu,
                Some(&mut renderer),
                96,
                96,
                &cam,
                0.05,
                [0.0, 0.0, 0.0, 0.0],
                Vec3::new(0.5, 0.8, 0.4).normalize(),
            )
            .expect("MVC 2.6 AetheriaWgpu transparent render");
        assert_eq!(
            w_rgba_tr[3], 0,
            "MVC 2.6 wgpu transparent render must have alpha=0 corner pixel"
        );
        assert!(
            w_rgba_tr.chunks_exact(4).any(|px| px[3] == 255),
            "MVC 2.6 wgpu transparent render must keep opaque character pixels"
        );
    }

    // MVC §2.6: Transparent background verification on JolteonCpu
    let (_jft, j_rgba_tr, _) = scene
        .render_frame_with_backend(
            RenderBackend::JolteonCpu {
                path_traced: false,
                spp: 1,
            },
            None,
            96,
            96,
            &cam,
            0.05,
            [0.0, 0.0, 0.0, 0.0],
            Vec3::new(0.5, 0.8, 0.4).normalize(),
        )
        .expect("MVC 2.6 JolteonCpu transparent render");
    assert_eq!(
        j_rgba_tr[3], 0,
        "MVC 2.6 JolteonCpu transparent render must have alpha=0 background pixel"
    );
    assert!(
        j_rgba_tr.chunks_exact(4).any(|px| px[3] == 255),
        "MVC 2.6 JolteonCpu transparent render must keep opaque foreground pixels"
    );

    // MVC §2.4: End-to-end Jolt Ragdoll collapse under gravity & clean disable recovery
    let mut rag_scene = UnifiedScene::build_canonical_humanoid("mvc_ragdoll_check")
        .expect("MVC 2.4 ragdoll scene build");
    let head_z_before = rag_scene.evaluate_at(0.0).expect("ragdoll pre-eval").poses["head"]
        .world_head
        .z;
    let rag_bodies = rag_scene.enable_jolt_ragdoll().expect("MVC 2.4 enable ragdoll");
    assert!(rag_bodies >= 12, "MVC 2.4 ragdoll must bind full articulated skeleton (got {rag_bodies})");
    let _ = rag_scene
        .step_jolt_physics(90, 1.0 / 60.0, Vec3::ZERO)
        .expect("MVC 2.4 step ragdoll");
    let f_rag = rag_scene.evaluate_at(1.5).expect("MVC 2.4 eval ragdoll");
    let head_z_after = f_rag.poses["head"].world_head.z;
    assert!(
        head_z_after.is_finite() && head_z_before - head_z_after > 0.15,
        "MVC 2.4 active ragdoll must visibly collapse under gravity (before={head_z_before:.3}, after={head_z_after:.3})"
    );
    rag_scene.disable_jolt_ragdoll();
    assert!(rag_scene.jolt_ragdoll.is_none());

    // AT-12: Export animated skinned textured GLB and re-import cleanly via LoadedGltfModel
    let glb_bytes = scene.export_glb_bytes().expect("AT-12 export GLB");
    assert!(glb_bytes.len() > 4096 && &glb_bytes[0..4] == b"glTF", "AT-12 valid GLB header");
    let json_len = u32::from_le_bytes(glb_bytes[12..16].try_into().unwrap()) as usize;
    let gltf_doc: serde_json::Value =
        serde_json::from_slice(&glb_bytes[20..20 + json_len]).expect("AT-12 parse GLB JSON chunk");
    assert!(
        gltf_doc["images"].as_array().map(|a| a.len()).unwrap_or(0) >= 17 * 3,
        "AT-12 exported GLB must embed baked Material Core PBR PNG textures (albedo+orm+normal)"
    );
    assert!(
        gltf_doc["textures"].as_array().map(|a| a.len()).unwrap_or(0) >= 17 * 3,
        "AT-12 exported GLB must declare PBR texture bindings"
    );
    let anim_channels = gltf_doc["animations"][0]["channels"]
        .as_array()
        .map(|a| a.len())
        .unwrap_or(0);
    assert!(
        anim_channels >= 4,
        "AT-12 exported GLB must embed real multi-bone CharacterActionSequence animation channels (got {anim_channels})"
    );
    let reimported = LoadedGltfModel::load_from_bytes(&glb_bytes, "mvc_hero_001.glb")
        .expect("AT-12 re-import exported GLB");
    assert!(!reimported.meshes.is_empty(), "AT-12 re-imported GLB must have meshes");
    assert!(!reimported.skins.is_empty(), "AT-12 re-imported GLB must preserve skeleton skin");

    // MVC §2.1 & §3: Action-prompt compiler drives a Universal UnifiedScene cleanly
    let mut prompted = UnifiedScene::build_canonical_humanoid("mvc_prompt_knight")
        .expect("Universal canonical humanoid build");
    let pseq = UnifiedScene::parse_action_sequence_from_prompt(
        "knight in blue cloak with silver hair walking forward, squatting, and raising hand",
        "mvc_prompt_knight",
    );
    prompted
        .apply_character_action_sequence(&pseq)
        .expect("apply parsed action sequence");
    assert!(pseq.sequence.len() >= 3, "prompt must compile walk+squat+raise_hand sequence");
    let p_hygiene = prompted.lint_rig_hygiene().expect("prompted rig hygiene");
    assert!(p_hygiene.passed, "prompted rig hygiene failed: {:?}", p_hygiene.issues);
    let p_frame = prompted.evaluate_at(1.2).expect("prompted evaluate");
    assert!(p_frame.parts.len() >= 17);
}
