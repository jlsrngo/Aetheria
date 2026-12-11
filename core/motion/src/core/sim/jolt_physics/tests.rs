//! JoltPhysics rigid-body, character-controller, and ragdoll regression tests.
use super::*;
use glam::Vec3;

#[test]
fn jolt_rigid_body_falls_under_gravity_and_rests_on_ground_plane() {
    let mut sys = JoltPhysicsSystem::new();
    let _floor = sys.add_body(BodyCreationSettings::static_plane("floor", Vec3::Y, 0.0));
    let ball = sys.add_body(BodyCreationSettings::dynamic_sphere(
        "ball",
        Vec3::new(0.0, 2.0, 0.0),
        0.25,
        2.0,
    ));
    let mut had_contact = false;
    for _ in 0..180 {
        let contacts = sys.update(1.0 / 60.0);
        if !contacts.is_empty() {
            had_contact = true;
        }
    }
    let pos = sys.body(ball).unwrap().position;
    assert!(
        had_contact,
        "falling ball must register contact with ground plane"
    );
    assert!(
        (pos.y - 0.25).abs() < 0.03,
        "ball must settle at radius=0.25 above y=0 plane, got y={:.4}",
        pos.y
    );
}

#[test]
fn jolt_dynamic_box_collides_and_transfers_momentum() {
    let mut sys = JoltPhysicsSystem::new();
    sys.gravity = Vec3::ZERO;
    let a = sys.add_body(BodyCreationSettings::dynamic_box(
        "box_a",
        Vec3::new(-1.0, 0.5, 0.0),
        Vec3::splat(0.3),
        1.0,
    ));
    let b = sys.add_body(BodyCreationSettings::dynamic_box(
        "box_b",
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::splat(0.3),
        1.0,
    ));
    sys.set_linear_velocity(a, Vec3::new(4.0, 0.0, 0.0));
    for _ in 0..40 {
        sys.update(1.0 / 60.0);
    }
    assert!(
        sys.body(b).unwrap().position.x > 0.2,
        "impacted box_b must move in +X, got {:?}",
        sys.body(b).unwrap().position
    );
}

#[test]
fn jolt_character_virtual_lands_walks_and_respects_ground_contact() {
    let mut sys = JoltPhysicsSystem::new();
    let _floor = sys.add_body(BodyCreationSettings::static_plane("ground", Vec3::Y, 0.0));
    let _wall = sys.add_body(BodyCreationSettings::static_box(
        "wall",
        Vec3::new(0.0, 1.0, 2.0),
        Vec3::new(2.0, 1.0, 0.2),
    ));
    let mut ch = JoltCharacterVirtual::new("hero", Vec3::new(0.0, 1.5, 0.0), 0.55, 0.25);
    for _ in 0..120 {
        ch.update(1.0 / 60.0, Vec3::new(0.0, 0.0, 1.2), &sys);
    }
    assert_eq!(ch.ground_state, GroundState::OnGround);
    assert!(
        ch.foot_y().abs() < 0.02,
        "character foot must rest on y=0, got {}",
        ch.foot_y()
    );
    assert!(
        ch.position.z < 1.65,
        "wall at z=2.0 (thickness 0.4) must block character capsule radius=0.25, got z={:.3}",
        ch.position.z
    );
}

#[test]
fn jolt_ragdoll_falls_and_preserves_joint_attachments() {
    let mut sys = JoltPhysicsSystem::new();
    let _floor = sys.add_body(BodyCreationSettings::static_plane("ground", Vec3::Y, 0.0));
    let bones = vec![
        (
            "pelvis".into(),
            None,
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 1.2, 0.0),
            12.0,
        ),
        (
            "chest".into(),
            Some("pelvis".into()),
            Vec3::new(0.0, 1.2, 0.0),
            Vec3::new(0.0, 1.55, 0.0),
            10.0,
        ),
        (
            "head".into(),
            Some("chest".into()),
            Vec3::new(0.0, 1.55, 0.0),
            Vec3::new(0.0, 1.8, 0.0),
            4.0,
        ),
    ];
    let ragdoll = JoltRagdoll::create_from_bones(&mut sys, &bones);
    for _ in 0..150 {
        sys.update(1.0 / 60.0);
    }
    let poses = ragdoll.to_pose_map(&sys);
    assert_eq!(poses.len(), 3);
    let p_pelvis = sys.body(ragdoll.bone_bodies["pelvis"]).unwrap().position;
    let p_chest = sys.body(ragdoll.bone_bodies["chest"]).unwrap().position;
    assert!(
        p_pelvis.y >= 0.0 && p_pelvis.y < 0.6,
        "pelvis fell onto floor: {p_pelvis:?}"
    );
    assert!(
        (p_chest - p_pelvis).length() < 0.45,
        "joint constraint must keep chest attached to pelvis: dist={}",
        (p_chest - p_pelvis).length()
    );
}
