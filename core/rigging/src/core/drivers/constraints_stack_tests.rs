use super::*;
use crate::core::graph::skeleton::RigBone;

fn two_bone_skeleton() -> RigSkeleton {
    let mut skel = RigSkeleton::new();
    skel.add_bone(RigBone::new("p", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)))
        .unwrap();
    skel.add_bone(RigBone::new(
        "c",
        Some("p".into()),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 2.0, 0.0),
    ))
    .unwrap();
    skel
}

fn entry(name: &str, kind: RigConstraint) -> RigConstraintEntry {
    RigConstraintEntry::new(name, kind)
}

fn eval_one(skel: &mut RigSkeleton, e: RigConstraintEntry) -> BTreeMap<String, BoneWorldPose> {
    evaluate_rig_constraint_entries(skel, &BTreeMap::new(), &[e]).unwrap();
    skel.evaluate_world_poses().unwrap()
}

#[test]
fn copy_location_scale_and_rotation_modes() {
    let mut skel = two_bone_skeleton();
    skel.bones.get_mut("p").unwrap().local_pos = Vec3::new(1.0, 2.0, 3.0);
    let poses = eval_one(
        &mut skel,
        entry(
            "copy_loc",
            RigConstraint::CopyLocation {
                name: "copy_loc".into(),
                bone: "c".into(),
                source: "p".into(),
                use_x: true,
                use_y: false,
                use_z: true,
                invert_x: true,
                invert_y: false,
                invert_z: false,
                offset: Vec3::new(0.5, 9.0, 0.0),
                influence: 1.0,
            },
        ),
    );
    let wh = poses["c"].world_head;
    assert!((wh.x - 1.5).abs() < 1e-5, "world x copied+offset: {wh:?}");
    assert!((wh.y - 3.0).abs() < 1e-5, "world y unmasked stays: {wh:?}");
    assert!((wh.z - 3.0).abs() < 1e-5, "world z copied: {wh:?}");

    let mut skel = two_bone_skeleton();
    skel.bones.get_mut("p").unwrap().scale = Vec3::new(2.0, 4.0, 1.0);
    eval_one(
        &mut skel,
        entry(
            "copy_scale",
            RigConstraint::CopyScale {
                name: "copy_scale".into(),
                bone: "c".into(),
                source: "p".into(),
                use_x: true,
                use_y: false,
                use_z: true,
                power: Vec3::new(2.0, 1.0, 0.5),
                offset: Vec3::new(0.5, 0.0, 0.0),
                influence: 1.0,
            },
        ),
    );
    let c = &skel.bones["c"];
    assert!((c.scale.x - 4.5).abs() < 1e-6, "scale x pow2+off: {}", c.scale.x);
    assert_eq!(c.scale.y, 1.0);
    assert!((c.scale.z - 1.0).abs() < 1e-6, "scale z sqrt(1): {}", c.scale.z);

    let mut skel = two_bone_skeleton();
    skel.bones.get_mut("p").unwrap().local_rot =
        Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
    skel.bones.get_mut("c").unwrap().local_rot =
        Quat::from_axis_angle(Vec3::X, std::f32::consts::FRAC_PI_2);
    eval_one(
        &mut skel,
        entry(
            "copy_rot",
            RigConstraint::CopyRotation {
                name: "copy_rot".into(),
                bone: "c".into(),
                source: "p".into(),
                mix: CopyMixMode::Before,
                influence: 1.0,
            },
        ),
    );
    let expect = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2)
        * Quat::from_axis_angle(Vec3::X, std::f32::consts::FRAC_PI_2);
    assert!((skel.bones["c"].local_rot - expect).length() < 1e-5);
}

#[test]
fn track_family_oracles() {
    let mut skel = two_bone_skeleton();
    skel.add_bone(RigBone::new("t", None, Vec3::new(1.0, 1.0, 0.0), Vec3::new(1.0, 2.0, 0.0)))
        .unwrap();
    let poses = eval_one(
        &mut skel,
        entry(
            "damped",
            RigConstraint::DampedTrack {
                name: "damped".into(),
                bone: "c".into(),
                target_bone: "t".into(),
                track_axis: TrackAxis::PosY,
                influence: 1.0,
            },
        ),
    );
    let dir = (poses["c"].world_tail - poses["c"].world_head).normalize();
    assert!((dir - Vec3::X).length() < 1e-4, "damped dir {dir:?}");

    let mut skel = two_bone_skeleton();
    skel.add_bone(RigBone::new("t", None, Vec3::new(0.0, 1.0, 1.0), Vec3::new(0.0, 2.0, 1.0)))
        .unwrap();
    let poses = eval_one(
        &mut skel,
        entry(
            "locked",
            RigConstraint::LockedTrack {
                name: "locked".into(),
                bone: "c".into(),
                target_bone: "t".into(),
                track_axis: TrackAxis::PosY,
                lock_axis: TrackAxis::PosX,
                influence: 1.0,
            },
        ),
    );
    let wr = poses["c"].world_rot;
    assert!((wr * Vec3::X - Vec3::X).length() < 1e-4, "lock X preserved");
    assert!((wr * Vec3::Y - Vec3::Z).length() < 1e-4, "locked Y {:?}", wr * Vec3::Y);

    let mut skel = two_bone_skeleton();
    skel.add_bone(RigBone::new("t", None, Vec3::new(1.0, 1.0, 0.0), Vec3::new(1.0, 2.0, 0.0)))
        .unwrap();
    let poses = eval_one(
        &mut skel,
        entry(
            "trackto",
            RigConstraint::TrackTo {
                name: "trackto".into(),
                bone: "c".into(),
                target_bone: "t".into(),
                track_axis: TrackAxis::PosY,
                up_axis: TrackUp::Z,
                use_target_z_up: false,
                influence: 1.0,
            },
        ),
    );
    let wr = poses["c"].world_rot;
    assert!((wr * Vec3::Y - Vec3::X).length() < 1e-4, "track Y to target");
    assert!((wr * Vec3::Z - Vec3::Z).length() < 1e-4, "up Z preserved");
}

#[test]
fn limit_floor_stretch_volume_and_path_oracles() {
    let mut skel = two_bone_skeleton();
    skel.bones.get_mut("c").unwrap().scale = Vec3::new(5.0, 5.0, 5.0);
    eval_one(
        &mut skel,
        entry(
            "limscale",
            RigConstraint::LimitScale {
                name: "limscale".into(),
                bone: "c".into(),
                min_scale: Vec3::ONE,
                max_scale: Vec3::new(2.0, 2.0, 2.0),
                influence: 1.0,
            },
        ),
    );
    assert_eq!(skel.bones["c"].scale, Vec3::splat(2.0));

    let mut skel = two_bone_skeleton();
    skel.add_bone(RigBone::new("t", None, Vec3::new(0.0, 4.0, 0.0), Vec3::new(0.0, 5.0, 0.0)))
        .unwrap();
    let poses = eval_one(
        &mut skel,
        entry(
            "limdist",
            RigConstraint::LimitDistance {
                name: "limdist".into(),
                bone: "c".into(),
                target_bone: "t".into(),
                distance: 1.0,
                mode: LimitDistanceMode::Inside,
                influence: 1.0,
            },
        ),
    );
    let d = (poses["c"].world_head - poses["t"].world_head).length();
    assert!((d - 1.0).abs() < 1e-4, "inside distance {d}");

    let mut skel = two_bone_skeleton();
    skel.add_bone(RigBone::new("t", None, Vec3::new(0.0, 0.0, 2.0), Vec3::new(0.0, 1.0, 2.0)))
        .unwrap();
    let poses = eval_one(
        &mut skel,
        entry(
            "floor",
            RigConstraint::Floor {
                name: "floor".into(),
                bone: "c".into(),
                target_bone: Some("t".into()),
                axis: MinMaxAxis::PosZ,
                offset: 0.5,
                use_rotation: false,
                influence: 1.0,
            },
        ),
    );
    assert!((poses["c"].world_head.z - 2.5).abs() < 1e-4, "floor z {}", poses["c"].world_head.z);

    let mut skel = two_bone_skeleton();
    skel.bones.get_mut("c").unwrap().tail = Vec3::new(0.0, 2.0, 0.0);
    skel.add_bone(RigBone::new("t", None, Vec3::new(0.0, 4.0, 0.0), Vec3::new(0.0, 5.0, 0.0)))
        .unwrap();
    eval_one(
        &mut skel,
        entry(
            "stretch",
            RigConstraint::StretchTo {
                name: "stretch".into(),
                bone: "c".into(),
                target_bone: "t".into(),
                rest_length: 1.0,
                bulge: 1.0,
                volume_mode: StretchVolumeMode::Xz,
                influence: 1.0,
            },
        ),
    );
    let s = skel.bones["c"].scale;
    assert!((s.y - 3.0).abs() < 1e-4, "stretch y {s:?}");
    assert!((s.x - (1.0 / 3.0f32).sqrt()).abs() < 1e-4, "volume xz {s:?}");

    let mut skel = two_bone_skeleton();
    skel.bones.get_mut("c").unwrap().scale = Vec3::splat(2.0);
    eval_one(
        &mut skel,
        entry(
            "maintainvol",
            RigConstraint::MaintainVolume {
                name: "maintainvol".into(),
                bone: "c".into(),
                volume: 1.0,
                mode: MaintainVolumeMode::Strict,
                free_axis: FreeAxis::Y,
                influence: 1.0,
            },
        ),
    );
    let s = skel.bones["c"].scale;
    assert!((s.x - 2.0f32.sqrt() / 2.0).abs() < 1e-4, "maintain x {s:?}");
    assert_eq!(s.y, 2.0);

    let mut skel = two_bone_skeleton();
    let poses = eval_one(
        &mut skel,
        entry(
            "follow",
            RigConstraint::FollowPath {
                name: "follow".into(),
                bone: "c".into(),
                path: vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(4.0, 0.0, 0.0)],
                offset: 0.25,
                follow_rotation: false,
                influence: 1.0,
            },
        ),
    );
    assert!((poses["c"].world_head - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-4);
}

#[test]
fn pivot_action_armature_and_childof_inverse() {
    let mut skel = two_bone_skeleton();
    skel.bones.get_mut("c").unwrap().local_rot =
        Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
    skel.add_bone(RigBone::new("t", None, Vec3::new(1.0, 1.0, 0.0), Vec3::new(1.0, 2.0, 0.0)))
        .unwrap();
    let poses = eval_one(
        &mut skel,
        entry(
            "pivot",
            RigConstraint::Pivot {
                name: "pivot".into(),
                bone: "c".into(),
                target_bone: Some("t".into()),
                offset: Vec3::ZERO,
                offset_absolute: false,
                rot_axis: PivotAxis::None,
                influence: 1.0,
            },
        ),
    );
    assert!(
        (poses["c"].world_head - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-4,
        "pivot head {:?}",
        poses["c"].world_head
    );

    let mut skel = two_bone_skeleton();
    let mut ch = BTreeMap::new();
    ch.insert("loc.x".to_string(), 2.0);
    ch.insert("scale.y".to_string(), 3.0);
    eval_one(
        &mut skel,
        entry(
            "act",
            RigConstraint::Action {
                name: "act".into(),
                bone: "c".into(),
                channel_values: ch,
                influence: 1.0,
            },
        ),
    );
    assert_eq!(skel.bones["c"].local_pos.x, 2.0);
    assert_eq!(skel.bones["c"].scale.y, 3.0);

    let mut skel = two_bone_skeleton();
    skel.bones.get_mut("p").unwrap().local_rot =
        Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
    eval_one(
        &mut skel,
        entry(
            "arm",
            RigConstraint::Armature {
                name: "arm".into(),
                bone: "c".into(),
                targets: vec![
                    ("p".to_string(), 1.0),
                    ("c".to_string(), 1.0),
                ],
                preserve_volume: false,
                influence: 1.0,
            },
        ),
    );
    let poses = skel.evaluate_world_poses().unwrap();
    assert!(poses["c"].world_head.x > -1.01 && poses["c"].world_head.x < -0.4, "armature blend {:?}", poses["c"].world_head);

    let parent_world = Mat4::from_translation(Vec3::new(1.0, 0.0, 0.0))
        * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2);
    let (pos, rot) = compute_child_of_inverse(
        parent_world,
        Vec3::new(0.0, 1.0, 0.0),
        Quat::IDENTITY,
    );
    let rebuilt = parent_world
        * Mat4::from_translation(pos)
        * Mat4::from_quat(rot);
    let rest = Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0));
    for c in 0..4 {
        let a = rebuilt.col(c);
        let b = rest.col(c);
        assert!((a.x - b.x).abs() < 1e-5 && (a.y - b.y).abs() < 1e-5 && (a.z - b.z).abs() < 1e-5 && (a.w - b.w).abs() < 1e-5, "col {c}");
    }
}

#[test]
fn entry_stack_disabled_and_influence_scale() {
    let mut skel = two_bone_skeleton();
    skel.bones.get_mut("p").unwrap().local_pos = Vec3::new(2.0, 0.0, 0.0);
    let mut e = entry(
        "copy",
        RigConstraint::CopyLocation {
            name: "copy".into(),
            bone: "c".into(),
            source: "p".into(),
            use_x: true,
            use_y: true,
            use_z: true,
            invert_x: false,
            invert_y: false,
            invert_z: false,
            offset: Vec3::ZERO,
            influence: 1.0,
        },
    );
    e.influence = 0.5;
    let poses = eval_one(&mut skel, e.clone());
    assert!((poses["c"].world_head.x - 2.0).abs() < 1e-5, "{}", poses["c"].world_head.x);
    assert!((poses["c"].world_head.y - 0.5).abs() < 1e-5, "{}", poses["c"].world_head.y);
    e.enabled = false;
    skel.bones.get_mut("c").unwrap().local_pos = Vec3::ZERO;
    eval_one(&mut skel, e);
    assert_eq!(skel.bones["c"].local_pos, Vec3::ZERO);
}

fn x_chain() -> RigSkeleton {
    let mut skel = RigSkeleton::new();
    skel.add_bone(RigBone::new("b0", None, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)))
        .unwrap();
    skel.add_bone(RigBone::new(
        "b1",
        Some("b0".into()),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
    ))
    .unwrap();
    skel.add_bone(RigBone::new(
        "b2",
        Some("b1".into()),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(3.0, 0.0, 0.0),
    ))
    .unwrap();
    skel
}

fn spline_entry(
    path: Vec<Vec3>,
    even: bool,
    y_mode: SplineYScaleMode,
    xz_mode: SplineXzScaleMode,
) -> RigConstraintEntry {
    entry(
        "splineik",
        RigConstraint::SplineIk {
            name: "splineik".into(),
            bone: "b2".into(),
            chain_len: 3,
            path,
            path_radii: Vec::new(),
            even_splits: even,
            y_scale_mode: y_mode,
            xz_scale_mode: xz_mode,
            use_original_scale: false,
            no_root: false,
            no_curve_radius: false,
            bulge: 1.0,
            use_bulge_min: false,
            bulge_min: 0.0,
            use_bulge_max: false,
            bulge_max: 1.0,
            bulge_smooth: 0.0,
            influence: 1.0,
        },
    )
}

fn dist_point_to_polyline(p: Vec3, path: &[Vec3]) -> f32 {
    let mut best = f32::INFINITY;
    for w in path.windows(2) {
        let ab = w[1] - w[0];
        let t = if ab.length_squared() > 1e-12 {
            ((p - w[0]).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        best = best.min((p - w[0].lerp(w[1], t)).length());
    }
    best
}

#[test]
fn splineik_fitcurve_follows_path() {
    let mut skel = x_chain();
    let path = vec![
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.5, 0.0),
        Vec3::new(2.0, 0.5, 0.0),
        Vec3::new(3.0, 0.0, 0.0),
    ];
    let poses = eval_one(
        &mut skel,
        spline_entry(path.clone(), false, SplineYScaleMode::FitCurve, SplineXzScaleMode::None),
    );
    for id in ["b0", "b1", "b2"] {
        let d = dist_point_to_polyline(poses[id].world_head, &path);
        assert!(d < 0.05, "{id} head off path by {d}: {:?}", poses[id].world_head);
    }
    let d = dist_point_to_polyline(poses["b2"].world_tail, &path);
    assert!(d < 0.05, "tip tail off path by {d}");
    assert!(
        (poses["b2"].world_tail - Vec3::new(3.0, 0.0, 0.0)).length() < 0.05,
        "tip at path end: {:?}",
        poses["b2"].world_tail
    );
    assert!(poses["b1"].world_head.y > 0.3, "b1 head y={}", poses["b1"].world_head.y);
}

#[test]
fn splineik_binding_proportional_vs_even() {
    let build = |even: bool| -> RigSkeleton {
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new("b0", None, Vec3::ZERO, Vec3::new(0.5, 0.0, 0.0)))
            .unwrap();
        skel.add_bone(RigBone::new(
            "b1",
            Some("b0".into()),
            Vec3::new(0.5, 0.0, 0.0),
            Vec3::new(1.5, 0.0, 0.0),
        ))
        .unwrap();
        skel.add_bone(RigBone::new(
            "b2",
            Some("b1".into()),
            Vec3::new(1.5, 0.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
        ))
        .unwrap();
        let path = vec![Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)];
        eval_one(
            &mut skel,
            spline_entry(path, even, SplineYScaleMode::FitCurve, SplineXzScaleMode::None),
        );
        skel
    };
    let prop = build(false).evaluate_world_poses().unwrap();
    assert!((prop["b1"].world_head.x - 0.5).abs() < 0.05, "prop b1 x={}", prop["b1"].world_head.x);
    assert!((prop["b2"].world_head.x - 1.5).abs() < 0.05, "prop b2 x={}", prop["b2"].world_head.x);
    let even = build(true).evaluate_world_poses().unwrap();
    assert!((even["b1"].world_head.x - 1.0).abs() < 0.05, "even b1 x={}", even["b1"].world_head.x);
    assert!((even["b2"].world_head.x - 2.0).abs() < 0.05, "even b2 x={}", even["b2"].world_head.x);
}

#[test]
fn splineik_original_mode_preserves_bone_lengths() {
    let mut skel = x_chain();
    let path = vec![Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0)];
    let poses = eval_one(
        &mut skel,
        spline_entry(path, false, SplineYScaleMode::Original, SplineXzScaleMode::None),
    );
    for id in ["b0", "b1", "b2"] {
        let len = (poses[id].world_tail - poses[id].world_head).length();
        assert!((len - 1.0).abs() < 0.1, "{id} length preserved: {len}");
    }
    assert!(poses["b2"].world_tail.x > 2.3, "tip beyond path end: {:?}", poses["b2"].world_tail);
}

#[test]
fn splineik_inverse_xz_volume_compensation() {
    let mut skel = x_chain();
    let path = vec![Vec3::ZERO, Vec3::new(6.0, 0.0, 0.0)];
    eval_one(
        &mut skel,
        spline_entry(path, false, SplineYScaleMode::FitCurve, SplineXzScaleMode::Inverse),
    );
    let s = skel.bones["b0"].scale;
    assert!((s.x - 2.0).abs() < 0.2, "fit-curve X stretch: {s:?}");
    assert!((s.y - 0.5).abs() < 0.15, "inverse XZ y scale: {s:?}");
    assert!((s.z - 0.5).abs() < 0.15, "inverse XZ z scale: {s:?}");
}
