//! End-to-End Integration Test for the Unified 3-Kernel Studio Bridge in `aetheria-engine`:
//! Forma-Pipe (`forma-lang`) + Rig-Pipe (`rig-lang`) + Universal Motion JSON (`motion-lang`)
//! -> GPU-ready DQS skinned meshes (`aetheria-render::rig_core_bridge`).

use aetheria_engine::studio::compositional_kernel::{
    evaluate_compositional_scene, get_compositional_grammars, CompositionalSceneRequest,
};

#[test]
fn engine_exposes_all_three_formal_gbnf_grammars() {
    let g = get_compositional_grammars();
    assert!(g.forma_gbnf.contains("pipe-op"));
    assert!(g.rig_gbnf.contains("bind_auto"));
    assert!(g.motion_gbnf.contains("follow_path"));
}

#[test]
fn engine_evaluates_forma_rig_and_motion_together_for_dragon() {
    let forma_script = r#"
        body = cyl(0.30, 1.40, 16)
        head = box(0.35, 0.30, 0.45) | move(0, 0.15, 0.85)
        wing_l = cyl(0.12, 1.60, 12) | move(0.60, 0.10, 0.0)
    "#;

    let rig_script = r#"
        bone("pelvis", parent=none, head=(0, 0, -0.7), tail=(0, 0, 0.0))
        bone("chest", parent="pelvis", head=(0, 0, 0.0), tail=(0, 0, 0.7))
        bone("head", parent="chest", head=(0, 0.15, 0.7), tail=(0, 0.15, 1.1))
        bone("wing_l_0", parent="chest", head=(0.6, 0.1, -0.8), tail=(0.6, 0.1, 0.0))
        bone("wing_l_1", parent="wing_l_0", head=(0.6, 0.1, 0.0), tail=(0.6, 0.1, 0.8))
        mirror("wing_l", "wing_r", axis="x")

        ctrl("wing_flap", value=0.8)
        driver("wing_l_1", channel="rot_x", ctrl="wing_flap", mult=45.0, offset=0.0)

        bind_auto("body", bones=["pelvis", "chest"], falloff=2.5)
        bind_auto("wing_l", bones=["wing_l_0", "wing_l_1"], falloff=2.5)
        bind_rigid("head", bone="head")
    "#;

    let motion_json: serde_json::Value =
        serde_json::from_str(include_str!("../../motion-lang/examples/complex_multidomain.json"))
            .expect("valid motion example JSON");

    let req = CompositionalSceneRequest {
        forma_script: Some(forma_script.to_string()),
        rig_script: Some(rig_script.to_string()),
        motion_json: Some(motion_json),
        sample_time_s: Some(0.5),
    };

    let resp = evaluate_compositional_scene(&req)
        .expect("3-kernel unified evaluation in aetheria-engine should succeed");

    assert_eq!(resp.forma_parts.len(), 3);
    let rig_obs = resp.rig_observation.expect("rig observation present");
    assert_eq!(rig_obs.bone_count, 7);
    assert_eq!(rig_obs.binding_count, 3);
    assert_eq!(resp.skinned_render_meshes.len(), 3);
    assert!(resp
        .skinned_render_meshes
        .iter()
        .all(|m| m.vertex_count > 0 && m.triangle_count > 0));

    let motion_sum = resp.motion_summary.expect("motion summary present");
    assert!(motion_sum.baked_frames >= 60);
    assert!(motion_sum.sampled_ok);
}

#[test]
fn engine_rejects_invalid_rig_script_cleanly() {
    let req = CompositionalSceneRequest {
        forma_script: None,
        rig_script: Some(r#"ik("bad", tip="missing_bone", chain=2, target=(0, 1, 0))"#.into()),
        motion_json: None,
        sample_time_s: None,
    };
    let err = evaluate_compositional_scene(&req).expect_err("invalid rig script must error");
    assert!(err.contains("missing_bone"));
}
