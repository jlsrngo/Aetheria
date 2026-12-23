
use geometry::core::PolyMesh;
use glam::{EulerRot, Mat4, Quat, Vec3};
use rigging::core::drivers::constraints::IkSolverKind;
use rigging::core::drivers::constraints_stack::{
    evaluate_rig_constraint_entries, ConstraintSpace, CopyMixMode, RigConstraintEntry, TrackAxis,
};
use rigging::core::skeleton::{BoneWorldPose, InheritScaleMode, RigBone, RigSkeleton};
use rigging::core::skinning::{
    evaluate_dqs_skinning, evaluate_lbs_skinning, SkinBinding, VertexWeights,
};
use rigging::core::{evaluate_rig_constraints, RigConstraint};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

static GOLDEN_COMPARISONS: AtomicUsize = AtomicUsize::new(0);

fn record_cmp() {
    GOLDEN_COMPARISONS.fetch_add(1, Ordering::Relaxed);
}

fn load_golden() -> &'static Value {
    static GOLDEN: OnceLock<Value> = OnceLock::new();
    GOLDEN.get_or_init(|| {
        let path = std::env::var_os("AETHERIA_BLENDER_RIGGING_GOLDEN_JSON")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::temp_dir()
                    .join("aetheria")
                    .join("blender_rigging_golden.json")
            });
        let raw = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!(
                "missing Blender 5.3.1 rigging golden JSON at {} ({e}); run scripts/generate-blender-rigging-golden.py first",
                path.display()
            )
        });
        serde_json::from_str(&raw).expect("valid blender_rigging_golden.json")
    })
}

fn blender_euler_xyz(rx: f32, ry: f32, rz: f32) -> Quat {
    Quat::from_euler(EulerRot::ZYX, rz, ry, rx)
}

fn v3(arr: &Value) -> Vec3 {
    let a = arr.as_array().expect("vec3 array");
    Vec3::new(
        a[0].as_f64().unwrap() as f32,
        a[1].as_f64().unwrap() as f32,
        a[2].as_f64().unwrap() as f32,
    )
}

fn m4_cols(arr: &Value) -> Mat4 {
    let a = arr.as_array().expect("mat4 array");
    assert_eq!(a.len(), 16);
    let mut cols = [0.0f32; 16];
    for (i, item) in a.iter().enumerate() {
        cols[i] = item.as_f64().unwrap() as f32;
    }
    Mat4::from_cols_array(&cols)
}

fn max_mat4_elem_delta(a: Mat4, b: Mat4) -> f32 {
    let aa = a.to_cols_array();
    let bb = b.to_cols_array();
    aa.iter()
        .zip(bb.iter())
        .map(|(x, y)| (x - y).abs())
        .fold(0.0f32, f32::max)
}

fn build_skeleton(bone_defs: &Value, blender_rest_frame: bool) -> RigSkeleton {
    let mut skel = RigSkeleton::new();
    skel.blender_rest_frame = blender_rest_frame;
    for bd in bone_defs.as_array().expect("bone_defs array") {
        let name = bd["name"].as_str().unwrap().to_string();
        let parent = bd["parent"].as_str().map(|s| s.to_string());
        let head = v3(&bd["head"]);
        let tail = v3(&bd["tail"]);
        let mut bone = RigBone::new(name, parent, head, tail);
        bone.roll = bd["roll"].as_f64().unwrap_or(0.0) as f32;
        if let Some(mode) = bd.get("inherit_scale").and_then(|v| v.as_str()) {
            bone.inherit_scale = match mode {
                "FULL" => InheritScaleMode::Full,
                "NONE" => InheritScaleMode::None,
                "AVERAGE" => InheritScaleMode::Average,
                "ALIGNED" => InheritScaleMode::Aligned,
                "FIX_SHEAR" => InheritScaleMode::FixShear,
                _ => InheritScaleMode::Full,
            };
        }
        skel.add_bone(bone).unwrap();
    }
    skel
}

fn compare_bone_pose(
    label: &str,
    bone: &str,
    ours: &BoneWorldPose,
    blender_bone: &Value,
) -> (f32, f32, f32) {
    let b_head = v3(&blender_bone["world_head"]);
    let b_tail = v3(&blender_bone["world_tail"]);
    let b_skin = m4_cols(&blender_bone["skin_mat_cols"]);
    let head_err = (ours.world_head - b_head).length();
    let tail_err = (ours.world_tail - b_tail).length();
    let mat_err = max_mat4_elem_delta(ours.skin_mat, b_skin);
    record_cmp();
    record_cmp();
    record_cmp();
    println!(
        "[{label}:{bone}] head_err={head_err:.6e} tail_err={tail_err:.6e} skin_mat_max_err={mat_err:.6e} | ours_tail={:?} blender_tail={:?}",
        ours.world_tail, b_tail
    );
    (head_err, tail_err, mat_err)
}

fn build_tube_mesh_and_binding(sc: &Value) -> (PolyMesh, SkinBinding) {
    let mut mesh = PolyMesh::new();
    for rv in sc["rest_verts"].as_array().unwrap() {
        let p = v3(rv);
        mesh.add_vert(geometry::core::math::Vec3::new(
            p.x as f64, p.y as f64, p.z as f64,
        ));
    }
    for face in sc["faces"].as_array().unwrap() {
        let idxs: Vec<usize> = face
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i.as_u64().unwrap() as usize)
            .collect();
        let _ = mesh.add_face(idxs.as_slice(), 0, None);
    }
    let bone_names = vec!["upper".to_string(), "lower".to_string()];
    let mut vws = Vec::new();
    for w in sc["weights"].as_array().unwrap() {
        let wu = w["upper"].as_f64().unwrap() as f32;
        let wl = w["lower"].as_f64().unwrap() as f32;
        vws.push(VertexWeights {
            bones: [0, 1, 0, 0],
            weights: [wu, wl, 0.0, 0.0],
        });
    }
    let binding = SkinBinding {
        part_name: "tube".to_string(),
        bone_names,
        vertex_weights: vws,
    };
    (mesh, binding)
}

#[test]
fn rigging_non_ignored_fk_and_lbs_sanity() {
    let mut skel = RigSkeleton::new();
    skel.blender_rest_frame = true;
    let mut u = RigBone::new("upper", None, Vec3::ZERO, Vec3::Z);
    u.roll = 45f32.to_radians();
    u.local_rot = Quat::from_rotation_x(60f32.to_radians());
    let mut l = RigBone::new("lower", Some("upper".into()), Vec3::Z, Vec3::new(0.0, 0.0, 2.0));
    l.roll = (-30f32).to_radians();
    l.local_rot = Quat::from_rotation_z(30f32.to_radians());
    skel.add_bone(u).unwrap();
    skel.add_bone(l).unwrap();
    let poses = skel.evaluate_world_poses().unwrap();
    assert!(poses["lower"].world_tail.is_finite());
    assert!(poses["lower"].skin_mat.is_finite());
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_RIGGING_GOLDEN_JSON from Blender 5.3.1"]
fn parity_1_fk_chain_roll_and_inherit_scale_matches_blender() {
    let g = load_golden();
    println!(
        "[rigging_golden] Blender {} hash={}",
        g["blender_version"].as_str().unwrap_or("?"),
        g["blender_hash"].as_str().unwrap_or("?")
    );

    let sc = &g["scenarios"]["fk_chain_roll"];
    let mut skel = build_skeleton(&sc["bone_defs"], true);
    for (bone_id, deg_val) in sc["pose_euler_xyz_deg"].as_object().unwrap() {
        let d = v3(deg_val);
        skel.bones.get_mut(bone_id).unwrap().local_rot = blender_euler_xyz(
            d.x.to_radians(),
            d.y.to_radians(),
            d.z.to_radians(),
        );
    }
    let poses = skel.evaluate_world_poses().unwrap();
    for bone_id in ["root", "mid", "tip"] {
        let (h, t, m) = compare_bone_pose("fk_roll", bone_id, &poses[bone_id], &sc["bones"][bone_id]);
        assert!(h < 1e-5, "fk_roll:{bone_id} head_err={h}");
        assert!(t < 1e-5, "fk_roll:{bone_id} tail_err={t}");
        assert!(m < 1e-5, "fk_roll:{bone_id} skin_mat_max_err={m}");
    }

    {
        let scs = &g["scenarios"]["fk_chain_scale_full"];
        let mut sk = build_skeleton(&scs["bone_defs"], true);
        sk.bones.get_mut("root").unwrap().scale = v3(&scs["root_scale"]);
        let ps = sk.evaluate_world_poses().unwrap();
        for bone_id in ["root", "child"] {
            let (h, t, m) =
                compare_bone_pose("fk_chain_scale_full", bone_id, &ps[bone_id], &scs["bones"][bone_id]);
            assert!(h < 1e-5, "fk_chain_scale_full:{bone_id} head_err={h}");
            assert!(t < 1e-5, "fk_chain_scale_full:{bone_id} tail_err={t}");
            assert!(m < 1e-5, "fk_chain_scale_full:{bone_id} skin_mat_max_err={m}");
        }
    }
    {
        let scs = &g["scenarios"]["fk_chain_scale_none"];
        let mut sk = build_skeleton(&scs["bone_defs"], true);
        sk.bones.get_mut("root").unwrap().scale = v3(&scs["root_scale"]);
        let ps = sk.evaluate_world_poses().unwrap();
        let (hr, tr, mr) =
            compare_bone_pose("fk_chain_scale_none", "root", &ps["root"], &scs["bones"]["root"]);
        assert!(hr < 1e-5 && tr < 1e-5 && mr < 1e-5, "fk_chain_scale_none:root mismatch");
        let (hc, tc, mc) =
            compare_bone_pose("fk_chain_scale_none", "child", &ps["child"], &scs["bones"]["child"]);
        assert!(hc < 1e-5, "fk_chain_scale_none:child head_err={hc}");
        assert!(tc < 1e-5, "fk_chain_scale_none:child tail_err={tc}");
        assert!(mc < 1e-5, "fk_chain_scale_none:child skin_mat_max_err={mc}");
    }
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_RIGGING_GOLDEN_JSON from Blender 5.3.1"]
fn parity_2_ik_two_bone_matches_blender() {
    let g = load_golden();
    for key in ["ik_two_bone", "ik_two_bone_pole"] {
        let sc = &g["scenarios"][key];
        let target = v3(&sc["target"]);
        let pole = sc["pole"].as_array().map(|_| v3(&sc["pole"]));
        let pole_angle_rad = (sc["pole_angle_deg"].as_f64().unwrap_or(0.0) as f32).to_radians();

        for (solver_name, solver) in [
            ("fabrik", IkSolverKind::Fabrik),
            ("itasc", IkSolverKind::Itasc),
        ] {
            for brf in [true, false] {
                let mut skel = build_skeleton(&sc["bone_defs"], brf);
                let constraints = vec![RigConstraint::IkChain {
                    name: "ik".into(),
                    tip_bone: "lower".into(),
                    chain_len: 2,
                    target,
                    pole,
                    weight: 1.0,
                    pole_angle_rad,
                    use_tail: true,
                    rot_weight: match solver {
                        IkSolverKind::Fabrik => 1.0,
                        IkSolverKind::Itasc => 0.0,
                    },
                    solver,
                    target_bone: None,
                }];
                evaluate_rig_constraints(&mut skel, &BTreeMap::new(), &constraints).unwrap();
                let poses = skel.evaluate_world_poses().unwrap();
                let tag = format!("{key}_{solver_name}_brf{brf}");
                let b_lower_tail = v3(&sc["bones"]["lower"]["world_tail"]);
                let tip_to_target = (poses["lower"].world_tail - target).length();
                let b_tip_to_target = (b_lower_tail - target).length();
                let (hu, tu, mu) = compare_bone_pose(&tag, "upper", &poses["upper"], &sc["bones"]["upper"]);
                let (hl, tl, ml) = compare_bone_pose(&tag, "lower", &poses["lower"], &sc["bones"]["lower"]);
                println!(
                    "[{tag}] tip_to_target={tip_to_target:.6e} blender_tip_to_target={b_tip_to_target:.6e} tail_vs_blender={tl:.6e}"
                );
                let (reach_tol, bone_tol) = match solver {
                    IkSolverKind::Fabrik => (1e-5, 2e-4),
                    IkSolverKind::Itasc => (1e-4, 2e-4),
                };
                assert!(tip_to_target < reach_tol, "{tag} tip_to_target={tip_to_target}");
                assert!(
                    hu < bone_tol && tu < bone_tol && mu < bone_tol,
                    "{tag} upper mismatch vs Blender: head_err={hu} tail_err={tu} skin_mat_max_err={mu}"
                );
                assert!(
                    hl < bone_tol && tl < bone_tol && ml < bone_tol,
                    "{tag} lower mismatch vs Blender: head_err={hl} tail_err={tl} skin_mat_max_err={ml}"
                );
            }
        }
    }
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_RIGGING_GOLDEN_JSON from Blender 5.3.1"]
fn parity_3_constraints_copy_limit_track_and_child_of() {
    let g = load_golden();

    let sc = &g["scenarios"]["constraints_copy"];
    let mut skel = build_skeleton(&sc["bone_defs"], true);
    {
        let ctrl = skel.bones.get_mut("ctrl").unwrap();
        ctrl.local_pos = Vec3::new(0.4, 0.6, -0.2);
        ctrl.local_rot = blender_euler_xyz(
            35f32.to_radians(),
            15f32.to_radians(),
            (-20f32).to_radians(),
        );
        let ll = skel.bones.get_mut("lim_loc").unwrap();
        ll.local_pos = Vec3::new(1.5, 2.0, -3.0);
        let lr = skel.bones.get_mut("lim_rot").unwrap();
        lr.local_rot = blender_euler_xyz(
            80f32.to_radians(),
            (-60f32).to_radians(),
            45f32.to_radians(),
        );
    }

    let entries = vec![
        RigConstraintEntry {
            name: "copy_loc".into(),
            kind: RigConstraint::CopyLocation {
                name: "copy_loc".into(),
                bone: "copy_loc".into(),
                source: "ctrl".into(),
                use_x: true,
                use_y: true,
                use_z: true,
                invert_x: false,
                invert_y: false,
                invert_z: false,
                offset: Vec3::ZERO,
                influence: 0.5,
            },
            enabled: true,
            influence: 1.0,
            owner_space: ConstraintSpace::World,
            target_space: ConstraintSpace::World,
            constinv: None,
        },
        RigConstraintEntry {
            name: "copy_rot".into(),
            kind: RigConstraint::CopyRotation {
                name: "copy_rot".into(),
                bone: "copy_rot".into(),
                source: "ctrl".into(),
                mix: CopyMixMode::Replace,
                influence: 1.0,
            },
            enabled: true,
            influence: 1.0,
            owner_space: ConstraintSpace::World,
            target_space: ConstraintSpace::World,
            constinv: None,
        },
    ];
    let legacy = vec![
        RigConstraint::LimitLocation {
            name: "lim_loc".into(),
            bone: "lim_loc".into(),
            min_pos: Vec3::new(-0.5, -0.25, -0.4),
            max_pos: Vec3::new(0.5, 0.75, 0.4),
            influence: 1.0,
        },
        RigConstraint::LimitRotation {
            name: "lim_rot".into(),
            bone: "lim_rot".into(),
            min_deg: Vec3::new(-30.0, -20.0, -15.0),
            max_deg: Vec3::new(40.0, 20.0, 25.0),
            influence: 1.0,
        },
    ];
    evaluate_rig_constraint_entries(&mut skel, &BTreeMap::new(), &entries).unwrap();
    evaluate_rig_constraints(&mut skel, &BTreeMap::new(), &legacy).unwrap();
    let poses = skel.evaluate_world_poses().unwrap();
    for bone_id in ["ctrl", "copy_loc", "copy_rot", "lim_loc", "lim_rot"] {
        let (h, t, m) =
            compare_bone_pose("constraints_copy", bone_id, &poses[bone_id], &sc["bones"][bone_id]);
        assert!(h < 1e-5 && t < 1e-5 && m < 1e-5, "constraints_copy:{bone_id} h={h} t={t} m={m}");
    }

    let sct = &g["scenarios"]["constraints_track"];
    let mut skt = build_skeleton(&sct["bone_defs"], true);
    let mover_rest = skt.bones["mover"].head;
    let prop_rest = skt.bones["prop"].head;
    let rest_offset_pos = prop_rest - mover_rest;
    {
        let mover = skt.bones.get_mut("mover").unwrap();
        mover.local_pos = Vec3::new(0.5, 1.0, -0.3);
        mover.local_rot = blender_euler_xyz(
            45f32.to_radians(),
            0.0,
            (-30f32).to_radians(),
        );
    }
    let track_entries = vec![RigConstraintEntry {
        name: "aim_track".into(),
        kind: RigConstraint::DampedTrack {
            name: "aim_track".into(),
            bone: "aim".into(),
            target_bone: "target".into(),
            track_axis: TrackAxis::PosY,
            influence: 1.0,
        },
        enabled: true,
        influence: 1.0,
        owner_space: ConstraintSpace::World,
        target_space: ConstraintSpace::World,
        constinv: None,
    }];
    let child_legacy = vec![RigConstraint::ChildOf {
        name: "prop_child".into(),
        bone: "prop".into(),
        parent_space: "mover".into(),
        rest_offset_pos,
        rest_offset_rot: Quat::IDENTITY,
        influence: 1.0,
    }];
    evaluate_rig_constraint_entries(&mut skt, &BTreeMap::new(), &track_entries).unwrap();
    evaluate_rig_constraints(&mut skt, &BTreeMap::new(), &child_legacy).unwrap();
    let pt = skt.evaluate_world_poses().unwrap();
    for bone_id in ["target", "aim", "mover", "prop"] {
        let (h, t, m) =
            compare_bone_pose("constraints_track", bone_id, &pt[bone_id], &sct["bones"][bone_id]);
        assert!(h < 1e-5 && t < 1e-5 && m < 1e-5, "constraints_track:{bone_id} h={h} t={t} m={m}");
    }
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_RIGGING_GOLDEN_JSON from Blender 5.3.1"]
fn parity_4_skinning_lbs_and_dqs_matches_blender_depsgraph() {
    let g = load_golden();

    for (key, is_dqs) in [("skinning_lbs_tube", false), ("skinning_dqs_tube", true)] {
        let sc = &g["scenarios"][key];
        let (mesh, binding) = build_tube_mesh_and_binding(sc);

        for (pose_name, pval) in sc["poses"].as_object().unwrap() {
            let mut skel = build_skeleton(&sc["bone_defs"], true);
            let eul = v3(&pval["lower_euler_xyz_rad"]);
            skel.bones.get_mut("lower").unwrap().local_rot =
                blender_euler_xyz(eul.x, eul.y, eul.z);
            let poses = skel.evaluate_world_poses().unwrap();

            let label = format!("{key}:{pose_name}");
            let (_h, _t, mat_err) =
                compare_bone_pose(&label, "lower", &poses["lower"], &pval["bones"]["lower"]);
            assert!(mat_err < 1e-5, "{label} lower skin_mat_max_err={mat_err}");

            let deformed = if is_dqs {
                evaluate_dqs_skinning(&mesh, &skel, &poses, &binding).unwrap()
            } else {
                evaluate_lbs_skinning(&mesh, &poses, &binding).unwrap()
            };

            let b_verts = pval["deformed_verts"].as_array().unwrap();
            assert_eq!(deformed.len(), b_verts.len());
            let mut max_v_err = 0.0f32;
            let mut rms_acc = 0.0f64;
            for (i, (ours, bv)) in deformed.iter().zip(b_verts.iter()).enumerate() {
                let b = v3(bv);
                let err = (*ours - b).length();
                if err > max_v_err {
                    max_v_err = err;
                }
                rms_acc += (err as f64) * (err as f64);
                record_cmp();
                if err > 0.05 {
                    println!("  [vert {i}] ours={ours:?} blender={b:?} err={err:.6e}");
                }
            }
            let rms = (rms_acc / deformed.len() as f64).sqrt();
            println!("[{label}] verts={} max_err={max_v_err:.6e} rms_err={rms:.6e}", deformed.len());
            assert!(
                max_v_err < 1e-5,
                "{label} vertex parity failed: max_err={max_v_err}"
            );
        }
    }

    let n = GOLDEN_COMPARISONS.load(Ordering::Relaxed);
    println!("[rigging_golden] total_comparisons_in_this_process={n}");
    assert!(n >= 138, "expected >=138 Blender golden comparisons, got {n}");
}
