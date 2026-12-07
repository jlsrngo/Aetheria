//! Torso, pelvis, contact shadow, tapered arms (delegating palms/5-fingers to `hand_rig`),
//! and tapered legs + grounded shoes emitter for built-in 3D toon characters.

use crate::character::{toon_item, MESH_GROUND_QUAD, MESH_LIMB_UNIT, MESH_SPHERE};
use crate::character_presets::CharacterStyle;
use crate::hand_rig::{emit_articulated_hand, HandEmitParams, HandPose};
use crate::renderer::{DrawItem, DrawKind};
use crate::skeleton::{BoneId, WorldSkeleton};
use glam::{Mat4, Quat, Vec3};

/// Emits soft floor contact shadow, pelvis hips, and tapered torso shirt.
pub(crate) fn append_torso_and_shadow(
    skel: &WorldSkeleton,
    style: &CharacterStyle,
    out: &mut Vec<DrawItem>,
) {
    let s = skel.scale;
    let ow = 0.011 * s;
    let ol = style.outline;
    let pelvis = skel.bone_pos(BoneId::Pelvis);
    let spine_lo = skel.bone_pos(BoneId::SpineLower);
    let neck = skel.bone_pos(BoneId::Neck);
    let chest_rot = skel.bone_rot(BoneId::SpineUpper);

    out.push(DrawItem {
        mesh_key: MESH_GROUND_QUAD,
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(0.84 * s, 1.0, 0.68 * s),
            Quat::IDENTITY,
            Vec3::new(pelvis.x, 0.004, pelvis.z),
        ),
        base_color: [0.12, 0.10, 0.16, 0.44],
        shadow_color: [0.12, 0.10, 0.16, 0.44],
        outline_color: [0.0; 4],
        outline_width: 0.0,
        rim_strength: 0.0,
        fog_strength: 0.0,
        texture_key: None,
        kind: DrawKind::ContactShadow,
        ..Default::default()
    });

    out.push(toon_item(
        MESH_SPHERE,
        Mat4::from_scale_rotation_translation(
            Vec3::new(0.140 * s, 0.098 * s, 0.100 * s),
            skel.bone_rot(BoneId::Pelvis),
            pelvis + skel.bone_rot(BoneId::Pelvis) * Vec3::new(0.0, 0.024 * s, 0.008 * s),
        ),
        style.pants,
        ol,
        ow,
    ));

    let torso_mid = (spine_lo + neck) * 0.5;
    let torso_h = (neck - spine_lo).length().max(0.22 * s);
    let sq = skel.squash_stretch;
    out.push(toon_item(
        MESH_SPHERE,
        Mat4::from_scale_rotation_translation(
            Vec3::new(0.165 * s * sq.x, torso_h * 0.62 * sq.y, 0.125 * s * sq.z),
            chest_rot,
            torso_mid,
        ),
        style.shirt,
        ol,
        ow,
    ));
}

/// Emits tapered arms + articulated 5-finger hands (`hand_rig`) and tapered legs + shoes.
pub(crate) fn append_arms_and_legs(
    skel: &WorldSkeleton,
    style: &CharacterStyle,
    root_fwd: Vec3,
    root_right: Vec3,
    hand_pose_l: HandPose,
    hand_pose_r: HandPose,
    out: &mut Vec<DrawItem>,
) {
    let s = skel.scale;
    let ow = 0.011 * s;
    let ol = style.outline;

    // 1. Arms + articulated 5-finger hands
    for (uarm, farm, hand, side_sign, h_pose) in [
        (
            BoneId::UpperArmL,
            BoneId::ForeArmL,
            BoneId::HandL,
            -1.0f32,
            hand_pose_l,
        ),
        (
            BoneId::UpperArmR,
            BoneId::ForeArmR,
            BoneId::HandR,
            1.0f32,
            hand_pose_r,
        ),
    ] {
        let p_sh = skel.bone_pos(uarm);
        let p_el = skel.bone_pos(farm);
        let p_wr = skel.bone_pos(hand);
        if !style.is_mannequin {
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::splat(0.046 * s),
                    skel.bone_rot(uarm),
                    p_sh,
                ),
                style.shirt,
                ol,
                ow * 0.25,
            ));
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::splat(0.040 * s),
                    skel.bone_rot(farm),
                    p_el,
                ),
                style.shirt,
                ol,
                ow * 0.25,
            ));
        }
        out.push(toon_item(
            MESH_LIMB_UNIT,
            WorldSkeleton::segment_matrix(p_sh, p_el, root_fwd, 0.095 * s),
            style.shirt,
            ol,
            ow * 0.85,
        ));
        out.push(toon_item(
            MESH_LIMB_UNIT,
            WorldSkeleton::segment_matrix(p_el, p_wr, root_fwd, 0.082 * s),
            style.shirt,
            ol,
            ow * 0.85,
        ));
        emit_articulated_hand(
            &HandEmitParams {
                elbow_pos: p_el,
                wrist_pos: p_wr,
                side_sign,
                pose: h_pose,
                char_fwd: root_fwd,
                char_right: root_right,
                skin: style.skin,
                outline: ol,
                outline_width: ow,
                scale: s,
            },
            out,
        );
    }

    // 2. Legs + Grounded Rounded Shoes
    for (thigh, shin, foot) in [
        (BoneId::ThighL, BoneId::ShinL, BoneId::FootL),
        (BoneId::ThighR, BoneId::ShinR, BoneId::FootR),
    ] {
        let p_hip = skel.bone_pos(thigh);
        let p_knee = skel.bone_pos(shin);
        let p_ank = skel.bone_pos(foot);
        let f_rot = skel.bone_rot(foot);

        out.push(toon_item(
            MESH_LIMB_UNIT,
            WorldSkeleton::segment_matrix(p_hip, p_knee, root_fwd, 0.132 * s),
            style.pants,
            ol,
            ow * 0.9,
        ));
        out.push(toon_item(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(
                Vec3::splat(0.056 * s),
                skel.bone_rot(shin),
                p_knee,
            ),
            style.pants,
            ol,
            ow * 0.20,
        ));
        out.push(toon_item(
            MESH_LIMB_UNIT,
            WorldSkeleton::segment_matrix(p_knee, p_ank, root_fwd, 0.115 * s),
            style.pants,
            ol,
            ow * 0.9,
        ));
        let shoe_h = skel.props.ankle_height * s;
        let shoe_center = p_ank + f_rot * Vec3::new(0.0, -shoe_h * 0.15, 0.036 * s);
        out.push(toon_item(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(
                Vec3::new(0.068 * s, shoe_h * 0.85, 0.105 * s),
                f_rot,
                shoe_center,
            ),
            style.shoes,
            ol,
            ow * 0.85,
        ));
    }
}
