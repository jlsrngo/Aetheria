use super::*;

fn quat_angle(q: Quat) -> f32 {
    2.0 * q.w.clamp(-1.0, 1.0).acos()
}

fn mat4_linear(m: Mat4) -> Mat3 {
    Mat3::from_cols(
        Vec3::new(m.col(0).x, m.col(0).y, m.col(0).z),
        Vec3::new(m.col(1).x, m.col(1).y, m.col(1).z),
        Vec3::new(m.col(2).x, m.col(2).y, m.col(2).z),
    )
}

fn angle_diff(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(std::f32::consts::TAU);
    if d > std::f32::consts::PI {
        std::f32::consts::TAU - d
    } else {
        d
    }
}

#[test]
fn vec_roll_round_trip_and_axis() {
    for (vec, roll) in [
        (Vec3::new(1.0, 0.0, 0.0), 0.0f32),
        (Vec3::new(0.0, 1.0, 0.0), 0.7),
        (Vec3::new(0.0, 0.0, 1.0), -1.2),
        (Vec3::new(1.0, 2.0, 3.0), 2.9),
        (Vec3::new(-2.0, 1.0, 0.5), -0.4),
        (Vec3::new(0.0, -1.0, 0.0), 1.1),
        (Vec3::new(0.01, -1.0, 0.02), 0.3),
    ] {
        let m = vec_roll_to_mat3(vec, roll);
        let axis = vec.normalize();
        assert!(
            (m.y_axis - axis).length() < 1e-5,
            "vec {vec:?} roll {roll}: Y image {:?} != {axis:?}",
            m.y_axis
        );
        let cols = [m.x_axis, m.y_axis, m.z_axis];
        for c in cols {
            assert!((c.length() - 1.0).abs() < 1e-5);
        }
        assert!(m.determinant() > 0.999, "det={}", m.determinant());
        let (v2, roll2) = mat3_to_vec_roll(m);
        assert!((v2 - axis).length() < 1e-5, "round-trip vec {v2:?} != {axis:?}");
        assert!(
            angle_diff(roll2, roll) < 1e-4,
            "round-trip roll {roll2} != {roll} (vec {vec:?})"
        );
    }
    let mut bone = RigBone::new("b", None, Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0));
    assert!(quat_angle(bone.rest_orientation()) < 1e-3);
    bone.roll = 0.5;
    let q = bone.rest_orientation();
    assert!((q * Vec3::Y - Vec3::Y).length() < 1e-6, "roll keeps +Y axis");
    assert!(quat_angle(q) > 0.4 && quat_angle(q) < 0.6, "roll angle {}", quat_angle(q));
}

fn chain_with_child_scale(mode: InheritScaleMode, hinge: bool) -> RigSkeleton {
    let mut skel = RigSkeleton::new();
    let mut parent = RigBone::new("p", None, Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0));
    parent.scale = Vec3::new(2.0, 3.0, 4.0);
    let mut child =
        RigBone::new("c", Some("p".into()), Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 4.0, 0.0));
    child.local_pos = Vec3::new(1.0, 0.0, 0.0);
    child.inherit_scale = mode;
    child.hinge = hinge;
    skel.add_bone(parent).unwrap();
    skel.add_bone(child).unwrap();
    skel
}

#[test]
fn inherit_scale_modes_compose_offsets() {
    let cases: [(InheritScaleMode, Vec3); 5] = [
        (InheritScaleMode::Full, Vec3::new(2.0, 6.0, 0.0)),
        (InheritScaleMode::Average, Vec3::new(3.0, 6.0, 0.0)),
        (InheritScaleMode::None, Vec3::new(1.0, 2.0, 0.0)),
        (InheritScaleMode::NoneLegacy, Vec3::new(1.0, 2.0, 0.0)),
        (InheritScaleMode::Aligned, Vec3::new(1.0, 6.0, 0.0)),
    ];
    for (mode, want_head) in cases {
        let skel = chain_with_child_scale(mode, false);
        let poses = skel.evaluate_world_poses().unwrap();
        let c = poses["c"];
        assert!(
            (c.world_head - want_head).length() < 1e-5,
            "{mode:?}: head {:?} != {want_head:?}",
            c.world_head
        );
        let mapped = c.skin_mat.transform_point3(Vec3::new(0.0, 2.0, 0.0));
        assert!((mapped - c.world_head).length() < 1e-5, "{mode:?} skin head {mapped:?}");
    }
    let mut skel = RigSkeleton::new();
    let mut root = RigBone::new("r", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
    root.scale = Vec3::new(2.0, 1.0, 1.0);
    let mut mid =
        RigBone::new("m", Some("r".into()), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 2.0, 0.0));
    mid.local_rot = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_4);
    let mut leaf =
        RigBone::new("l", Some("m".into()), Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 3.0, 0.0));
    leaf.inherit_scale = InheritScaleMode::FixShear;
    skel.add_bone(root).unwrap();
    skel.add_bone(mid).unwrap();
    skel.add_bone(leaf).unwrap();
    let poses = skel.evaluate_world_poses().unwrap();
    let lin = mat4_linear(poses["l"].skin_mat);
    assert!(
        lin.col(0).dot(lin.col(1)).abs() < 1e-5,
        "FixShear columns must be orthogonal, dot={}",
        lin.col(0).dot(lin.col(1))
    );
}

#[test]
fn hinge_drops_parent_rotation_inheritance() {
    let mut skel = RigSkeleton::new();
    let mut parent = RigBone::new("p", None, Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0));
    parent.local_rot = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
    let mut child =
        RigBone::new("c", Some("p".into()), Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 4.0, 0.0));
    child.hinge = true;
    skel.add_bone(parent).unwrap();
    skel.add_bone(child).unwrap();
    let poses = skel.evaluate_world_poses().unwrap();
    assert!(
        (poses["c"].world_head - Vec3::new(-2.0, 0.0, 0.0)).length() < 1e-5,
        "hinge head {:?}",
        poses["c"].world_head
    );
    assert!(
        quat_angle(poses["c"].world_rot) < 1e-6,
        "hinge world_rot angle {}",
        quat_angle(poses["c"].world_rot)
    );
}

#[test]
fn bone_collections_visibility_and_solo() {
    let mut skel = RigSkeleton::new();
    skel.add_bone(RigBone::new("a", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)))
        .unwrap();
    skel.add_bone(RigBone::new(
        "b",
        Some("a".into()),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 2.0, 0.0),
    ))
    .unwrap();
    let face = skel.add_collection("Face").unwrap();
    let rig = skel.add_collection("Rig").unwrap();
    skel.assign_bone_to_collection("b", face).unwrap();
    assert!(skel.is_bone_visible("b"));
    assert!(skel.is_bone_visible("a"), "unassigned bones show by default");
    skel.set_collection_visible(face, false).unwrap();
    assert!(!skel.is_bone_visible("b"));
    assert!(skel.is_bone_visible("a"));
    skel.set_collection_visible(face, true).unwrap();
    skel.assign_bone_to_collection("a", rig).unwrap();
    skel.set_collection_solo(rig, true).unwrap();
    assert!(skel.is_bone_visible("a"));
    assert!(!skel.is_bone_visible("b"), "solo hides non-solo collections");
    assert!(skel.add_collection("Face").is_err());
    assert!(skel.assign_bone_to_collection("nope", face).is_err());
    assert!(skel.assign_bone_to_collection("a", 99).is_err());
}

#[test]
fn rotation_modes_and_sync() {
    let mut bone = RigBone::new("b", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
    bone.rotation_mode = RotationMode::Euler(EulerOrder::XYZ);
    bone.euler_rot = Vec3::new(0.0, 0.0, std::f32::consts::FRAC_PI_2);
    let q = bone.local_rotation();
    assert!((q * Vec3::X - Vec3::Y).length() < 1e-6, "euler Z90 maps X to Y: {:?}", q * Vec3::X);
    bone.rotation_mode = RotationMode::AxisAngle;
    bone.axis_angle_axis = Vec3::X;
    bone.axis_angle_angle = std::f32::consts::FRAC_PI_2;
    let q = bone.local_rotation();
    assert!((q * Vec3::Y - Vec3::Z).length() < 1e-6, "axis-angle X90 maps Y to Z");
    bone.rotation_mode = RotationMode::Quaternion;
    let src = Quat::from_axis_angle(Vec3::Z, 0.5);
    bone.set_local_rotation(src);
    assert!((bone.local_rot - src).length() < 1e-6);
    assert!((bone.euler_rot.z - 0.5).abs() < 1e-5);
    assert!((bone.axis_angle_axis - Vec3::Z).length() < 1e-5);
    assert!((bone.axis_angle_angle - 0.5).abs() < 1e-5);
}

#[test]
fn locks_and_local_location_and_rest_position() {
    let mut skel = RigSkeleton::new();
    let mut root = RigBone::new("r", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
    root.local_pos = Vec3::new(1.0, 2.0, 3.0);
    root.lock_loc = [true, false, true];
    skel.add_bone(root).unwrap();
    let poses = skel.evaluate_world_poses().unwrap();
    assert_eq!(poses["r"].world_head, Vec3::new(0.0, 2.0, 0.0));

    let mut skel = RigSkeleton::new();
    let mut b = RigBone::new("r", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
    b.local_rot = Quat::from_axis_angle(Vec3::Z, 0.8);
    b.lock_rot = [false, false, true];
    skel.add_bone(b.clone()).unwrap();
    let poses = skel.evaluate_world_poses().unwrap();
    assert!(quat_angle(poses["r"].world_rot) < 1e-5, "lock_rot z must zero the spin");
    b.lock_rot = [false; 3];
    b.lock_rot_w = true;
    let mut skel2 = RigSkeleton::new();
    skel2.add_bone(b).unwrap();
    let poses2 = skel2.evaluate_world_poses().unwrap();
    assert!(quat_angle(poses2["r"].world_rot) < 1e-5, "lock_rot_w must zero rotation");

    let build = |local_location: bool| {
        let mut skel = RigSkeleton::new();
        let mut p = RigBone::new("p", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
        p.local_rot = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
        let mut c =
            RigBone::new("c", Some("p".into()), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 2.0, 0.0));
        c.local_pos = Vec3::new(1.0, 0.0, 0.0);
        c.local_location = local_location;
        skel.add_bone(p).unwrap();
        skel.add_bone(c).unwrap();
        skel.evaluate_world_poses().unwrap()["c"].world_head
    };
    assert!((build(false) - Vec3::new(-1.0, 1.0, 0.0)).length() < 1e-5);
    assert!((build(true) - Vec3::new(0.0, 0.0, 0.0)).length() < 1e-5);

    let mut skel = RigSkeleton::new();
    let mut b = RigBone::new("r", None, Vec3::new(1.0, 2.0, 3.0), Vec3::new(1.0, 3.0, 3.0));
    b.local_pos = Vec3::new(5.0, 0.0, 0.0);
    b.local_rot = Quat::from_axis_angle(Vec3::X, 1.0);
    b.scale = Vec3::new(3.0, 3.0, 3.0);
    skel.add_bone(b).unwrap();
    skel.rest_position = true;
    let poses = skel.evaluate_world_poses().unwrap();
    assert_eq!(poses["r"].world_head, Vec3::new(1.0, 2.0, 3.0));
    assert!(quat_angle(poses["r"].world_rot) < 1e-6);
    assert_eq!(poses["r"].world_tail, Vec3::new(1.0, 3.0, 3.0));
}

#[test]
fn custom_props_color_and_selection_sets() {
    let mut bone = RigBone::new("b", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
    bone.custom_props.insert(
        "jaw_open".into(),
        BoneCustomProp::Float {
            value: 0.25,
            min: 0.0,
            max: 1.0,
            soft_min: 0.0,
            soft_max: 1.0,
            default: 0.0,
        },
    );
    bone.custom_props.insert(
        "mirror".into(),
        BoneCustomProp::Bool { value: true, default: false },
    );
    bone.bone_color = Some(BoneColor {
        preset: 0,
        normal: [0.5, 0.5, 0.5],
        select: [1.0, 0.6, 0.0],
        active: [1.0, 1.0, 0.2],
    });
    let json = serde_json::to_string(&bone).unwrap();
    let back: RigBone = serde_json::from_str(&json).unwrap();
    assert_eq!(back.custom_props.len(), 2);
    assert_eq!(back.bone_color.unwrap().select, [1.0, 0.6, 0.0]);
    assert_eq!(back.rotation_mode, RotationMode::Quaternion);
    assert_eq!(back.scale, Vec3::ONE);

    let old_json = r#"{"id":"old","parent":null,"head":[0.0,0.0,0.0],"tail":[0.0,1.0,0.0],"local_pos":[0.0,0.0,0.0],"local_rot":[0.0,0.0,0.0,1.0],"limits":null}"#;
    let legacy: RigBone = serde_json::from_str(old_json).unwrap();
    assert!(legacy.deform && !legacy.hinge && !legacy.connected);
    assert_eq!(legacy.inherit_scale, InheritScaleMode::Full);
    assert_eq!(legacy.scale, Vec3::ONE);
    assert!(legacy.custom_props.is_empty());

    let mut skel = RigSkeleton::new();
    skel.add_bone(RigBone::new("a", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)))
        .unwrap();
    let set = skel.add_selection_set("Face").unwrap();
    skel.assign_bone_to_selection_set("a", set).unwrap();
    assert!(skel.selection_sets[set].bones.contains("a"));
    assert!(skel.add_selection_set("Face").is_err());
    assert!(skel.assign_bone_to_selection_set("a", 99).is_err());
}

#[test]
fn side_name_flip_and_autoside() {
    assert_eq!(side_of("hand.L"), Some(BoneSide::Left));
    assert_eq!(side_of("hand_R"), Some(BoneSide::Right));
    assert_eq!(side_of("hand"), None);
    assert_eq!(side_of("handl"), None);
    assert_eq!(flip_side_name("hand.L", true).as_deref(), Some("hand.R"));
    assert_eq!(flip_side_name("hand_r", true).as_deref(), Some("hand_l"));
    assert_eq!(flip_side_name("L_hand", true).as_deref(), Some("R_hand"));
    assert_eq!(flip_side_name("handLeft", true).as_deref(), Some("handRight"));
    assert_eq!(flip_side_name("RightHand", true).as_deref(), Some("LeftHand"));
    assert_eq!(flip_side_name("handRIGHT", true).as_deref(), Some("handLEFT"));
    assert_eq!(flip_side_name("hand", true), None);
    assert_eq!(flip_side_name("hand.L.001", true).as_deref(), Some("hand.R"));
    assert_eq!(flip_side_name("hand.L.001", false).as_deref(), Some("hand.R.001"));

    let mut skel = RigSkeleton::new();
    skel.add_bone(RigBone::new("arm", None, Vec3::new(-2.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0)))
        .unwrap();
    skel.add_bone(RigBone::new("leg", None, Vec3::new(2.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)))
        .unwrap();
    skel.add_bone(RigBone::new("spine", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)))
        .unwrap();
    let renamed = skel.auto_name_by_axis('x').unwrap();
    assert_eq!(renamed, 2);
    assert!(skel.bones.contains_key("arm.L"));
    assert!(skel.bones.contains_key("leg.R"));
    assert!(skel.bones.contains_key("spine"), "center bones unchanged");
    assert!(skel.auto_name_by_axis('q').is_err());
}

#[test]
fn symmetrize_and_rest_pose_and_roll_recalc() {
    let mut skel = RigSkeleton::new();
    let mut upper = RigBone::new(
        "upper.L",
        None,
        Vec3::new(-0.5, 0.0, 0.0),
        Vec3::new(-1.5, 0.0, 0.0),
    );
    upper.roll = 0.3;
    upper.limits = Some(JointLimits {
        min_rad: Vec3::new(-1.0, -0.5, -0.2),
        max_rad: Vec3::new(1.0, 0.5, 0.2),
    });
    let mut fore = RigBone::new(
        "fore.L",
        Some("upper.L".into()),
        Vec3::new(-1.5, 0.0, 0.0),
        Vec3::new(-2.5, 0.0, 0.0),
    );
    fore.bbone = Some(super::super::bbone::BBoneSettings {
        segments: 4,
        curve_in_x: 0.4,
        ..Default::default()
    });
    skel.add_bone(upper).unwrap();
    skel.add_bone(fore).unwrap();
    let coll = skel.add_collection("Arms").unwrap();
    skel.assign_bone_to_collection("fore.L", coll).unwrap();

    let created = skel.symmetrize_skeleton('x').unwrap();
    assert_eq!(created, 2);
    let upper_r = &skel.bones["upper.R"];
    assert_eq!(upper_r.head, Vec3::new(0.5, 0.0, 0.0));
    assert!((upper_r.roll + 0.3).abs() < 1e-6, "x-mirror flips roll sign: {}", upper_r.roll);
    let lim = upper_r.limits.unwrap();
    assert_eq!(lim.min_rad.y, -0.5);
    assert_eq!(lim.max_rad.y, 0.5);
    let fore_r = &skel.bones["fore.R"];
    assert_eq!(fore_r.parent.as_deref(), Some("upper.R"));
    assert_eq!(fore_r.bbone.as_ref().unwrap().curve_in_x, -0.4);
    assert!(skel.collections[coll].bones.contains("fore.R"));
    assert_eq!(skel.symmetrize_skeleton('x').unwrap(), 0);

    let mut skel2 = RigSkeleton::new();
    skel2.add_bone(RigBone::new("b", None, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)))
        .unwrap();
    let n = skel2.recalculate_roll(RecalcRollMode::ZPos);
    assert_eq!(n, 1);
    let b = &skel2.bones["b"];
    let frame = vec_roll_to_mat3(Vec3::X, b.roll);
    assert!((frame.z_axis - Vec3::Z).length() < 1e-5, "ZPos frame Z: {:?}", frame.z_axis);

    let mut skel3 = RigSkeleton::new();
    let mut fb = RigBone::new("r", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
    fb.local_rot = Quat::from_axis_angle(Vec3::Z, 4.0);
    assert!(fb.local_rot.w < 0.0);
    skel3.add_bone(fb).unwrap();
    assert_eq!(skel3.flip_quaternions(), 1);
    let q = skel3.bones["r"].local_rot;
    assert!(q.w > 0.0);
    assert!((q * Vec3::X - Quat::from_axis_angle(Vec3::Z, 4.0) * Vec3::X).length() < 1e-6);

    let mut skel4 = RigSkeleton::new();
    let mut p = RigBone::new("p", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
    p.local_rot = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
    skel4.add_bone(p).unwrap();
    let before = skel4.evaluate_world_poses().unwrap()["p"].world_tail;
    assert_eq!(skel4.apply_pose_as_rest_pose(None).unwrap(), 1);
    let bone = &skel4.bones["p"];
    assert_eq!(bone.tail, before);
    assert_eq!(bone.local_pos, Vec3::ZERO);
    let after = skel4.evaluate_world_poses().unwrap()["p"].world_tail;
    assert!((after - before).length() < 1e-6);

    let mut skel5 = RigSkeleton::new();
    skel5.add_bone(RigBone::new("a", None, Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0)))
        .unwrap();
    let ids = skel5.subdivide_bone("a", 2).unwrap();
    assert_eq!(ids, vec!["a".to_string(), "a_1".to_string()]);
    assert_eq!(skel5.bones["a"].tail, Vec3::new(0.0, 1.0, 0.0));
    assert_eq!(skel5.bones["a_1"].parent.as_deref(), Some("a"));
    skel5.extrude_bone("a_1", "tip").unwrap();
    assert_eq!(skel5.bones["tip"].head, Vec3::new(0.0, 2.0, 0.0));
    skel5.switch_direction("tip").unwrap();
    assert_eq!(skel5.bones["tip"].head, Vec3::new(0.0, 3.0, 0.0));
    assert!(skel5.subdivide_bone("a", 1).is_err());
}

#[test]
fn parbone_follower_follows_skin_delta() {
    let mut skel = RigSkeleton::new();
    let mut b = RigBone::new("r", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
    b.local_rot = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
    skel.add_bone(b).unwrap();
    let poses = skel.evaluate_world_poses().unwrap();
    let follower_rest = Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0));
    let world = parbone_world_transform(&poses["r"], follower_rest);
    let moved = world.transform_point3(Vec3::ZERO);
    assert!((moved - Vec3::new(0.0, 5.0, 0.0)).length() < 1e-5, "prop at {moved:?}");
}

#[test]
fn rig01_roll_folds_into_fk_matching_blender() {
    let mut skel = RigSkeleton::new();
    let mut p = RigBone::new("p", None, Vec3::ZERO, Vec3::Z);
    p.roll = std::f32::consts::FRAC_PI_2;
    p.local_rot = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    let mut c = RigBone::new("c", Some("p".into()), Vec3::Z, Vec3::new(0.0, 0.0, 2.0));
    c.roll = std::f32::consts::FRAC_PI_4;
    skel.add_bone(p).unwrap();
    skel.add_bone(c).unwrap();
    let poses = skel.evaluate_world_poses().unwrap();
    let tail = poses["c"].world_tail;
    assert!(
        (tail - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-5,
        "RIG-01 roll=90deg + local_rot_x=90deg must bend to +X (2,0,0) like Blender 5.3.1: {tail:?}"
    );

    let mut skel_b = RigSkeleton::new();
    skel_b.blender_rest_frame = true;
    let mut pb = RigBone::new("p", None, Vec3::ZERO, Vec3::Z);
    pb.roll = 45f32.to_radians();
    pb.local_rot = Quat::from_rotation_x(60f32.to_radians());
    let mut cb = RigBone::new("c", Some("p".into()), Vec3::Z, Vec3::new(0.0, 0.0, 2.0));
    cb.roll = (-30f32).to_radians();
    cb.local_rot = Quat::from_rotation_z(30f32.to_radians());
    skel_b.add_bone(pb).unwrap();
    skel_b.add_bone(cb).unwrap();
    let tail_b = skel_b.evaluate_world_poses().unwrap()["c"].world_tail;
    assert!(
        (tail_b - Vec3::new(0.8804, -1.0635, 1.3513)).length() < 1e-3,
        "blender_rest_frame chain must match Blender 5.3.1 [0.8804, -1.0635, 1.3513]: {tail_b:?}"
    );
}
