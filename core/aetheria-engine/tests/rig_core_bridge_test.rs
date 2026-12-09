//! End-to-End 3-Kernel Integration Test:
//! Forma (`forma-core`) -> Rig (`rig-core` + `rig-lang`) -> Motion (`motion-core`) -> Render (`aetheria-render::rig_core_bridge`).

use aetheria_engine::engine::bridges::glb_reader::LoadedGltfModel;
use aetheria_engine::engine::bridges::rig_core_bridge::{
    build_skinned_mesh_data, eval_rig_pipe_to_render_meshes, export_arbitrary_rig_glb_bytes,
};
use forma_core::Material;
use forma_core::primitives::{make_box, make_cylinder};
use forma_core::uv::unwrap_lscm;
use motion_core::interpolation::eval_penner_ease;
use rig_core::RigSystem;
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
