//! Verlet cloth ribbons (hero scarf + shoulder cloak) and optional hero sword mesh emitters.

use crate::character::{toon_item, CharacterStyle, MESH_BOX_UNIT, MESH_LIMB_UNIT, MESH_SPHERE};
use crate::renderer::DrawItem;
use crate::skeleton::{BoneId, WorldSkeleton};
use glam::{Mat4, Vec3};

/// Emits optional hero sword meshes anchored to `HandR` (used by `aria` anime hero preset).
pub(crate) fn append_hero_sword_items(
    skel: &WorldSkeleton,
    style: &CharacterStyle,
    root_fwd: Vec3,
    out: &mut Vec<DrawItem>,
) {
    if !style.has_sword {
        return;
    }
    let s = skel.scale;
    let ow = 0.011 * s;
    let ol = style.outline;
    let hand_r = skel.bone_pos(BoneId::HandR);
    let hand_rot = skel.bone_rot(BoneId::HandR);
    let blade_dir = (hand_rot * Vec3::new(0.0, -0.35, 0.94)).normalize_or_zero();
    let hilt_start = hand_r - blade_dir * (0.12 * s);
    let guard_pos = hand_r + blade_dir * (0.06 * s);
    let blade_tip = hand_r + blade_dir * (0.74 * s);

    // Leather grip
    out.push(toon_item(
        MESH_LIMB_UNIT,
        WorldSkeleton::segment_matrix(hilt_start, guard_pos, root_fwd, 0.036 * s),
        [0.24, 0.17, 0.13, 1.0],
        ol,
        ow * 0.6,
    ));
    // Crossguard
    out.push(toon_item(
        MESH_BOX_UNIT,
        Mat4::from_scale_rotation_translation(
            Vec3::new(0.16 * s, 0.032 * s, 0.036 * s),
            hand_rot,
            guard_pos,
        ),
        [0.74, 0.77, 0.82, 1.0],
        ol,
        ow * 0.6,
    ));
    // Sleek tapered steel blade
    out.push(toon_item(
        MESH_LIMB_UNIT,
        WorldSkeleton::segment_matrix(guard_pos, blade_tip, root_fwd, 0.044 * s),
        [0.84, 0.89, 0.95, 1.0],
        ol,
        ow * 0.65,
    ));
}

/// Renders Verlet-physics cloth ribbons (flowing hero red scarf + layered teal shoulder cloak)
/// driven by real 9.81 m/s² gravity, inertia, and traveling wind gusts.
pub fn build_verlet_cloth_draw_items(
    skel: &WorldSkeleton,
    style: &CharacterStyle,
    scarf_nodes: &[Vec3],
    cape_nodes: &[Vec3],
    out: &mut Vec<DrawItem>,
) {
    let s = skel.scale;
    let ow = 0.009 * s;
    let ol = style.outline;
    let root_fwd = (skel.bone_rot(BoneId::Root) * Vec3::Z).normalize();
    let neck = skel.bone_pos(BoneId::Neck);
    let chest_rot = skel.bone_rot(BoneId::SpineUpper);

    // Teal shoulder cowl collar + layered cape segments
    if !cape_nodes.is_empty() {
        out.push(toon_item(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(
                Vec3::new(0.22 * s, 0.095 * s, 0.17 * s),
                chest_rot,
                neck + chest_rot * Vec3::new(0.0, -0.04 * s, -0.02 * s),
            ),
            style.cape,
            ol,
            ow,
        ));
        for i in 0..cape_nodes.len().saturating_sub(1) {
            let p0 = cape_nodes[i];
            let p1 = cape_nodes[i + 1];
            let width = (0.21 + i as f32 * 0.032) * s;
            let diff = p1 - p0;
            let len = diff.length().max(0.01);
            let rot = crate::ik::rotation_from_limb_axis(diff / len, root_fwd, false);
            out.push(toon_item(
                MESH_BOX_UNIT,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(width, len * 1.12, 0.038 * s),
                    rot,
                    (p0 + p1) * 0.5,
                ),
                style.cape,
                ol,
                ow * 0.8,
            ));
        }
    }

    // Flowing red scarf collar wrap + Verlet ribbon tail segments
    if !scarf_nodes.is_empty() {
        out.push(toon_item(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(
                Vec3::new(0.115 * s, 0.055 * s, 0.115 * s),
                chest_rot,
                neck + chest_rot * Vec3::new(0.0, 0.01 * s, 0.01 * s),
            ),
            style.scarf,
            ol,
            ow * 0.85,
        ));
        for i in 0..scarf_nodes.len().saturating_sub(1) {
            let p0 = scarf_nodes[i];
            let p1 = scarf_nodes[i + 1];
            let taper = 1.0 - (i as f32 / scarf_nodes.len() as f32) * 0.42;
            let diff = p1 - p0;
            let len = diff.length().max(0.01);
            let rot = crate::ik::rotation_from_limb_axis(diff / len, root_fwd, false);
            out.push(toon_item(
                MESH_BOX_UNIT,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(0.075 * s * taper, len * 1.15, 0.024 * s),
                    rot,
                    (p0 + p1) * 0.5,
                ),
                style.scarf,
                ol,
                ow * 0.75,
            ));
        }
    }
}
