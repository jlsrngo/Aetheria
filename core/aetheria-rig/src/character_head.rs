//! Head, neck, ears, curved 2D face patch (or mannequin joint guides),
//! hairstyle/hijab silhouettes, and bowtie emitter for built-in 3D toon characters.

use crate::character::{toon_item, MESH_FACE_PATCH, MESH_LIMB_UNIT, MESH_SPHERE};
use crate::character_presets::{CharacterStyle, HairStyle};
use crate::renderer::{DrawItem, DrawKind};
use crate::skeleton::{BoneId, WorldSkeleton};
use glam::{Mat4, Quat, Vec3};

/// Emits neck, head sphere, ears, curved face patch (or mannequin markers), hair/hijab, and bowtie.
pub(crate) fn append_head_and_hair(
    skel: &WorldSkeleton,
    style: &CharacterStyle,
    hair_spring_offset: Vec3,
    bowtie_spring_offset: Vec3,
    face_tex_key: u64,
    root_fwd: Vec3,
    out: &mut Vec<DrawItem>,
) {
    let s = skel.scale;
    let ow = 0.011 * s;
    let ol = style.outline;
    let neck = skel.bone_pos(BoneId::Neck);
    let head = skel.bone_pos(BoneId::Head);
    let head_rot = skel.bone_rot(BoneId::Head);
    let chest_rot = skel.bone_rot(BoneId::SpineUpper);
    let sq = skel.squash_stretch;

    // 1. Neck & Head sphere
    out.push(toon_item(
        MESH_LIMB_UNIT,
        WorldSkeleton::segment_matrix(
            neck - Vec3::new(0.0, 0.02 * s, 0.0),
            head - Vec3::new(0.0, 0.08 * s, 0.0),
            root_fwd,
            0.078 * s,
        ),
        style.skin,
        ol,
        ow * 0.7,
    ));
    let head_r = skel.props.head_radius * s;
    let head_sq = Vec3::ONE.lerp(sq, 0.55);
    out.push(toon_item(
        MESH_SPHERE,
        Mat4::from_scale_rotation_translation(Vec3::splat(head_r) * head_sq, head_rot, head),
        style.skin,
        ol,
        ow * 1.15,
    ));

    // 2. Side ears (covered smoothly when wearing a hijab)
    if style.hair_style != HairStyle::Hijab {
        for side in [-1.0f32, 1.0f32] {
            let ear_pos = head + head_rot * Vec3::new(side * head_r * 0.95, -0.01 * s, 0.0);
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(0.042 * s, 0.052 * s, 0.032 * s),
                    head_rot,
                    ear_pos,
                ),
                style.skin,
                ol,
                ow * 0.75,
            ));
        }
    }

    // 3. Curved 2D expressive face patch (or mannequin orientation & joint guides)
    if !style.is_mannequin {
        out.push(DrawItem {
            mesh_key: MESH_FACE_PATCH,
            model: Mat4::from_scale_rotation_translation(Vec3::splat(head_r), head_rot, head),
            base_color: [1.0, 1.0, 1.0, 1.0],
            shadow_color: [1.0, 1.0, 1.0, 1.0],
            outline_color: [0.0; 4],
            outline_width: 0.0,
            rim_strength: 0.0,
            fog_strength: 0.0,
            texture_key: Some(face_tex_key),
            kind: DrawKind::FacePatch,
            ..Default::default()
        });
    } else {
        let joint_col = style.hair;
        for b in [
            BoneId::UpperArmL,
            BoneId::ForeArmL,
            BoneId::UpperArmR,
            BoneId::ForeArmR,
            BoneId::ShinL,
            BoneId::ShinR,
        ] {
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::splat(0.058 * s),
                    skel.bone_rot(b),
                    skel.bone_pos(b),
                ),
                joint_col,
                ol,
                ow * 0.7,
            ));
        }
        let nose_pos = head + head_rot * Vec3::new(0.0, -0.01 * s, head_r * 0.96);
        out.push(toon_item(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(Vec3::splat(0.028 * s), head_rot, nose_pos),
            joint_col,
            ol,
            ow * 0.55,
        ));
    }

    // 4. Hair / Hijab sculpted silhouette with deterministic spring-bone bounce
    // Fitted skullcaps stay tightly rooted to the cranium (`scalp_base`) so fast jumps/turns never
    // slide hair across the eyes; loose locks (Afro lobes, ponytail tail, jambul tuft, hijab drape)
    // carry full secondary spring lag.
    let scalp_base = head + hair_spring_offset * 0.10;
    let hair_base = head + hair_spring_offset;
    match style.hair_style {
        HairStyle::None => {}
        HairStyle::Afro => {
            let afro_base = head + hair_spring_offset * 0.65;
            let lobes: [([f32; 3], f32); 11] = [
                ([0.0, 0.16, -0.05], 0.195),
                ([-0.15, 0.13, -0.02], 0.155),
                ([0.15, 0.13, -0.02], 0.155),
                ([0.0, 0.24, -0.01], 0.165),
                ([-0.21, 0.02, -0.05], 0.135),
                ([0.21, 0.02, -0.05], 0.135),
                ([-0.12, 0.21, 0.06], 0.125),
                ([0.12, 0.21, 0.06], 0.125),
                ([0.0, 0.06, -0.18], 0.175),
                ([-0.14, -0.02, -0.14], 0.140),
                ([0.14, -0.02, -0.14], 0.140),
            ];
            for (off, rad) in lobes {
                let lp = afro_base + head_rot * (Vec3::from_array(off) * s);
                out.push(toon_item(
                    MESH_SPHERE,
                    Mat4::from_scale_rotation_translation(Vec3::splat(rad * s), head_rot, lp),
                    style.hair,
                    ol,
                    ow * 0.9,
                ));
            }
        }
        HairStyle::Hijab => {
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(head_r * 1.15, head_r * 1.14, head_r * 1.06),
                    head_rot,
                    scalp_base + head_rot * Vec3::new(0.0, 0.015 * s, -0.068 * s),
                ),
                style.hair,
                ol,
                ow,
            ));
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(0.20 * s, 0.13 * s, 0.16 * s),
                    chest_rot,
                    neck + hair_spring_offset * 0.5 + chest_rot * Vec3::new(0.0, -0.03 * s, -0.01 * s),
                ),
                style.hair,
                ol,
                ow,
            ));
        }
        HairStyle::Ponytail => {
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(head_r * 1.07, head_r * 0.92, head_r * 1.06),
                    head_rot,
                    scalp_base + head_rot * Vec3::new(0.0, 0.055 * s, -0.03 * s),
                ),
                style.hair,
                ol,
                ow,
            ));
            let tail_p = hair_base + head_rot * Vec3::new(0.18 * s, 0.02 * s, -0.16 * s);
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(0.095 * s, 0.155 * s, 0.095 * s),
                    head_rot * Quat::from_rotation_z(-0.35),
                    tail_p,
                ),
                style.hair,
                ol,
                ow * 0.9,
            ));
        }
        HairStyle::Jambul => {
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(head_r * 1.05, head_r * 0.88, head_r * 1.05),
                    head_rot,
                    scalp_base + head_rot * Vec3::new(0.0, 0.055 * s, -0.03 * s),
                ),
                style.hair,
                ol,
                ow,
            ));
            let tuft = hair_base + head_rot * Vec3::new(0.02 * s, head_r * 1.04, 0.08 * s);
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(0.075 * s, 0.125 * s, 0.09 * s),
                    head_rot * Quat::from_rotation_x(0.45),
                    tuft,
                ),
                style.hair,
                ol,
                ow * 0.85,
            ));
        }
        HairStyle::NeatPart | HairStyle::SweptBack => {
            let z_off = if style.hair_style == HairStyle::SweptBack { -0.05 } else { -0.025 };
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(head_r * 1.06, head_r * 0.88, head_r * 1.06),
                    head_rot,
                    scalp_base + head_rot * Vec3::new(0.0, 0.06 * s, z_off * s),
                ),
                style.hair,
                ol,
                ow,
            ));
        }
    }

    // 5. Optional Bowtie with subtle spring-bone bounce
    if style.has_bowtie {
        let bt = neck + chest_rot * Vec3::new(0.0, -0.03 * s, 0.115 * s) + bowtie_spring_offset;
        for side in [-1.0f32, 1.0f32] {
            let wing = bt + chest_rot * Vec3::new(side * 0.048 * s, 0.0, 0.0);
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(0.052 * s, 0.034 * s, 0.026 * s),
                    chest_rot * Quat::from_rotation_z(side * 0.15),
                    wing,
                ),
                style.bowtie,
                ol,
                ow * 0.65,
            ));
        }
        out.push(toon_item(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(Vec3::splat(0.024 * s), chest_rot, bt),
            style.bowtie,
            ol,
            ow * 0.55,
        ));
    }
}
