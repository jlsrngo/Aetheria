//! End-to-End 3-Kernel Integration Test:
//! Forma (`forma-core`) -> Rig (`rig-core` + `rig-lang`) -> Motion (`motion-core`) -> Render (`aetheria-render::rig_core_bridge`).

use scene_core::bridges::glb_reader::LoadedGltfModel;
use scene_core::bridges::rig_core_bridge::{
    build_skinned_mesh_data, eval_rig_pipe_to_render_meshes, export_arbitrary_rig_glb_bytes,
};
use geometry::core::Material;
use geometry::core::primitives::{make_box, make_cylinder};
use geometry::core::uv::unwrap_lscm;
use motion::interpolation::eval_penner_ease;
use rigging::RigSystem;
use std::collections::BTreeMap;

#[test]
fn three_kernel_dragon_wing_forma_rig_motion_to_render_mesh() {
    // 1. Forma Geometry Kernel: generate UV-unwrapped dragon wing & head PolyMeshes with material
    let mut wing_mesh = make_cylinder(0.15, 2.0, 12, 8);
    unwrap_lscm(&mut wing_mesh, 45.0, 0.02).expect("wing unwrap_lscm");
    wing_mesh.assign_material(
        Material {
            name: "dragon_wing".into(),
            color: [0.4, 0.25, 0.65, 1.0],
            metallic: 0.1,
            roughness: 0.5,
            ..Default::default()
        },
        None,
    );
    let mut head_mesh = make_box(0.4, 0.3, 0.5, 1);
    unwrap_lscm(&mut head_mesh, 45.0, 0.02).expect("head unwrap_lscm");

    let mut meshes = BTreeMap::new();
    meshes.insert("wing_l".to_string(), wing_mesh.clone());
    meshes.insert("head".to_string(), head_mesh.clone());

    // 2. Rig Kernel (Rig-Pipe): arbitrary non-humanoid dragon rig + control driver + bind_auto/bind_rigid
    let mut rig = RigSystem::new();
    let rig_script = r#"
        bone("chest", parent=none, head=(0, 0, -1.0), tail=(0, 0, -0.5))
        bone("head", parent="chest", head=(0, 0.2, -0.5), tail=(0, 0.2, 0.0))
        bone("wing_l_0", parent="chest", head=(0, 0, -1.0), tail=(0, 0, 0.0))
        bone("wing_l_1", parent="wing_l_0", head=(0, 0, 0.0), tail=(0, 0, 1.0))
        mirror("wing_l", "wing_r", axis="x")

        ctrl("wing_flap", value=0.0)
        driver("wing_l_1", channel="rot_x", ctrl="wing_flap", mult=60.0, offset=0.0)

        bind_auto("wing_l", bones=["wing_l_0", "wing_l_1"], falloff=2.5)
        bind_rigid("head", bone="head")
    "#;

    let (obs, meshes_t0) = eval_rig_pipe_to_render_meshes(&mut rig, rig_script, &meshes)
        .expect("3-kernel rig_pipe -> render mesh should succeed");
    assert_eq!(obs.bone_count, 6);
    assert_eq!(meshes_t0.len(), 2);

    let wing_t0 = &meshes_t0["wing_l"];
    assert!(!wing_t0.vertices.is_empty());
    assert!(!wing_t0.indices.is_empty());
    assert!(wing_t0
        .vertices
        .iter()
        .all(|v| v.pos.iter().all(|c| c.is_finite()) && v.normal.iter().all(|c| c.is_finite())));
    // Verify UVs and non-static tangents are preserved from Forma PolyMesh
    assert!(
        wing_t0.vertices.iter().any(|v| v.uv != [0.0, 0.0]),
        "UVs must be preserved instead of hardcoded [0.0, 0.0]"
    );
    assert!(
        wing_t0.vertices.iter().any(|v| v.tangent != [1.0, 0.0, 0.0, 1.0]),
        "Tangents must be computed from deformed mesh + UVs"
    );

    // 3. Motion Kernel: evaluate smooth easing at t = 0.75 to drive wing_flap control
    let flap_val = eval_penner_ease(Some("easeInOutCubic"), 0.75);
    assert!(flap_val > 0.5);
    rig.set_control("wing_flap", flap_val);

    // 4. Render Bridge: repeated evaluation must be idempotent (zero driver accumulation!)
    let wing_t1 = build_skinned_mesh_data(&wing_mesh, &mut rig, "wing_l", true)
        .expect("DQS render mesh at t=0.75");
    let wing_t1_repeat = build_skinned_mesh_data(&wing_mesh, &mut rig, "wing_l", true)
        .expect("repeat DQS render mesh at t=0.75");
    assert_eq!(wing_t1.vertices.len(), wing_t0.vertices.len());
    assert_eq!(wing_t1.indices.len(), wing_t0.indices.len());
    for (a, b) in wing_t1.vertices.iter().zip(wing_t1_repeat.vertices.iter()) {
        let d = (a.pos[0] - b.pos[0]).abs() + (a.pos[1] - b.pos[1]).abs() + (a.pos[2] - b.pos[2]).abs();
        assert!(d < 1e-5, "repeated evaluate must not accumulate driver transforms (diff={d})");
    }

    // Confirm wing vertices actually moved under DQS driven by Motion Kernel
    let max_disp = wing_t0
        .vertices
        .iter()
        .zip(wing_t1.vertices.iter())
        .map(|(a, b)| {
            let dx = b.pos[0] - a.pos[0];
            let dy = b.pos[1] - a.pos[1];
            let dz = b.pos[2] - a.pos[2];
            (dx * dx + dy * dy + dz * dz).sqrt()
        })
        .fold(0.0f32, f32::max);
    assert!(
        max_disp > 0.35,
        "Wing mesh should deform visibly under Motion->Rig DQS; max_disp={max_disp:.4}"
    );

    // 5. Verify arbitrary rigged GLB export preserves UVs, tangents, and materials
    let glb = export_arbitrary_rig_glb_bytes(&meshes, &rig).expect("arbitrary rig glb");
    let reloaded = LoadedGltfModel::load_from_bytes(&glb, "dragon_wing_glb").expect("reload glb");
    let prim = &reloaded.meshes[0].primitives[0];
    assert!(prim.uvs.iter().any(|uv| *uv != [0.0, 0.0]), "GLB missing UVs");
    assert_eq!(prim.tangents.len(), prim.positions.len(), "GLB missing TANGENTs");
}

#[test]
fn rig_part_deform_mode_and_auto_dqs_scaled() {
    use scene_core::bridges::rig_core_bridge::build_skinned_mesh_data_for_rig_part;
    use rigging::{DeformStackEntry, DeformStackKind};

    let mut arm = make_cylinder(0.2, 2.0, 12, 8);
    unwrap_lscm(&mut arm, 45.0, 0.02).expect("unwrap");
    let mut rig = RigSystem::new();
    let script = r#"
        bone("root", parent=none, head=(0, 0, -1.0), tail=(0, 0, 0.0))
        bone("tip", parent="root", head=(0, 0, 0.0), tail=(0, 0, 1.0))
        bind_auto("arm", bones=["root", "tip"], falloff=2.0)
    "#;
    let mut meshes = BTreeMap::new();
    meshes.insert("arm".to_string(), arm.clone());
    let (_, _) = eval_rig_pipe_to_render_meshes(&mut rig, script, &meshes)
        .expect("eval rig pipe");
    rig.skeleton.bones.get_mut("tip").expect("tip bone").scale = glam::Vec3::new(2.5, 1.0, 1.0);
    let poses = rig.evaluate().expect("eval poses");
    let auto_scaled = build_skinned_mesh_data_for_rig_part(&arm, &rig, &poses, "arm")
        .expect("auto DqsScaled under bone scale");
    let auto_verts = &auto_scaled.vertices;

    // Explicit unscaled Dqs must differ from auto-selected DqsScaled under bone scale_x=2.5.
    rig.part_deform_modes.insert("arm".into(), DeformStackKind::Dqs);
    let plain_dqs = build_skinned_mesh_data_for_rig_part(&arm, &rig, &poses, "arm")
        .expect("explicit plain Dqs");
    let max_scale_diff = auto_verts
        .iter()
        .zip(plain_dqs.vertices.iter())
        .map(|(a, b)| (a.pos[0] - b.pos[0]).abs() + (a.pos[1] - b.pos[1]).abs() + (a.pos[2] - b.pos[2]).abs())
        .fold(0.0f32, f32::max);
    assert!(
        max_scale_diff > 0.05,
        "Auto DqsScaled must apply non-unit bone scale unlike plain Dqs (diff={max_scale_diff:.4})"
    );

    // Explicit part_deform_modes=Lbs must match legacy build_skinned_mesh_data(..., false).
    rig.part_deform_modes.insert("arm".into(), DeformStackKind::Lbs);
    let lbs_dispatch = build_skinned_mesh_data_for_rig_part(&arm, &rig, &poses, "arm")
        .expect("Lbs override");
    let lbs_direct = build_skinned_mesh_data(&arm, &mut rig, "arm", false)
        .expect("direct Lbs");
    for (a, b) in lbs_dispatch.vertices.iter().zip(lbs_direct.vertices.iter()) {
        let d = (a.pos[0] - b.pos[0]).abs() + (a.pos[1] - b.pos[1]).abs() + (a.pos[2] - b.pos[2]).abs();
        assert!(d < 1e-5, "part_deform_modes=Lbs mismatch diff={d}");
    }

    // Per-part multi-layer DeformStackEntry evaluates cleanly without error.
    let nverts = arm.verts.len();
    rig.part_deform_stacks.insert(
        "arm".into(),
        vec![
            DeformStackEntry {
                kind: DeformStackKind::Lbs,
                influence: 1.0,
                mask: Some(vec![0.5; nverts]),
                invert_mask: false,
            },
            DeformStackEntry {
                kind: DeformStackKind::DqsScaled,
                influence: 0.5,
                mask: None,
                invert_mask: false,
            },
        ],
    );
    let stacked = build_skinned_mesh_data_for_rig_part(&arm, &rig, &poses, "arm")
        .expect("deform stack evaluation");
    assert_eq!(stacked.vertices.len(), plain_dqs.vertices.len());
}

#[test]
fn unified_scene_evaluates_shapekey_timeline_negative_weight_and_mask() {
    use scene_core::unified_scene::UnifiedScene;
    use rigging::shapekeys::{ShapeKeyBank, ShapeKeyDelta, ShapeKeyFrame, ShapeKeyTarget};

    let mut scene = UnifiedScene::from_forma_script(
        "sk_test",
        Some("cube = box(1.0, 1.0, 1.0)"),
    )
    .expect("box scene");
    let cube = scene.session.get_poly_part("cube").expect("cube part");
    let nverts = cube.verts.len();
    assert!(nverts >= 8);

    let mut bank = ShapeKeyBank::new();
    bank.targets.insert(
        "squash".into(),
        ShapeKeyTarget {
            name: "squash".into(),
            weight: 0.0,
            deltas: vec![
                ShapeKeyDelta { vertex_index: 0, offset: [0.0, 1.0, 0.0] },
                ShapeKeyDelta { vertex_index: 1, offset: [0.0, 1.0, 0.0] },
            ],
            slider_min: -1.0,
            slider_max: 2.0,
            mute: false,
            locked: false,
            relative_from: None,
            vertex_group: Some("mask_grp".into()),
            folder: None,
        },
    );
    bank.timeline = vec![
        ShapeKeyFrame { time: 0.0, weights: [("squash".into(), 0.0)].into_iter().collect() },
        ShapeKeyFrame { time: 1.0, weights: [("squash".into(), -0.5)].into_iter().collect() },
    ];

    let mut rig = RigSystem::new();
    rig.shape_keys.insert("cube".into(), bank);
    let mut mask = vec![0.0f32; nverts];
    mask[0] = 1.0;
    rig.part_vertex_masks.insert(
        "cube".into(),
        [("mask_grp".into(), mask)].into_iter().collect(),
    );
    scene.rig = Some(rig);

    let frame0 = scene.evaluate_at(0.0).expect("eval at t=0");
    let frame1 = scene.evaluate_at(1.0).expect("eval at t=1");
    let v_t0 = &frame0.parts["cube"].mesh_data.vertices;
    let v_t1 = &frame1.parts["cube"].mesh_data.vertices;
    assert_eq!(v_t0.len(), v_t1.len());

    let mut moved_by_half = 0usize;
    let mut stationary = 0usize;
    for (a, b) in v_t0.iter().zip(v_t1.iter()) {
        let d = ((b.pos[0] - a.pos[0]).powi(2)
            + (b.pos[1] - a.pos[1]).powi(2)
            + (b.pos[2] - a.pos[2]).powi(2))
        .sqrt();
        if (d - 0.5).abs() < 1e-4 {
            moved_by_half += 1;
        } else if d < 1e-5 {
            stationary += 1;
        } else {
            panic!("Unexpected vertex displacement {d} (expected 0.5 or 0.0)");
        }
    }
    assert!(moved_by_half > 0, "Masked vertex 0 corners must move by |-0.5|");
    assert!(stationary > 0, "Unmasked corners (incl. vertex 1) must remain stationary");
}
