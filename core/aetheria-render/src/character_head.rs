//! Head, neck, ears, curved 2D face patch (or mannequin joint guides),
//! hairstyle/hijab silhouettes, and bowtie emitter for built-in 3D toon characters.

use crate::character::{toon_item, MESH_BOX_UNIT, MESH_FACE_PATCH, MESH_LIMB_UNIT, MESH_SPHERE};
use crate::character_def::resolve_palette_color;
use crate::character_presets::CharacterStyle;
use crate::renderer::{DrawItem, DrawKind};
use crate::skeleton::{BoneId, WorldSkeleton};
use glam::{EulerRot, Mat4, Quat, Vec3};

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

    // 2. Side ears (omitted when an active module sets `hideEars: true`)
    if !style.hide_ears {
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

    // 4. Data-driven character module primitives (hair, hats, neckwear) with deterministic spring offsets
    emit_module_primitives(
        skel,
        style,
        hair_spring_offset,
        bowtie_spring_offset,
        root_fwd,
        false,
        out,
    );
}

/// Emits data-driven module primitives anchored to hands (`HandL`/`HandR`), called after limb emission.
pub(crate) fn append_held_module_items(
    skel: &WorldSkeleton,
    style: &CharacterStyle,
    root_fwd: Vec3,
    out: &mut Vec<DrawItem>,
) {
    emit_module_primitives(skel, style, Vec3::ZERO, Vec3::ZERO, root_fwd, true, out);
}

fn emit_module_primitives(
    skel: &WorldSkeleton,
    style: &CharacterStyle,
    hair_spring_offset: Vec3,
    bowtie_spring_offset: Vec3,
    root_fwd: Vec3,
    hands_only: bool,
    out: &mut Vec<DrawItem>,
) {
    let s = skel.scale;
    let ow = 0.011 * s;
    let ol = style.outline;
    let head_r = skel.props.head_radius * s;

    for prim in &style.module_primitives {
        let Some(anchor_bid) = BoneId::from_name(&prim.anchor_bone) else {
            continue;
        };
        let is_hand = matches!(anchor_bid, BoneId::HandL | BoneId::HandR);
        if is_hand != hands_only {
            continue;
        }
        let rot_bid = prim
            .rot_bone
            .as_deref()
            .and_then(BoneId::from_name)
            .unwrap_or(anchor_bid);
        let anchor_pos = skel.bone_pos(anchor_bid);
        let base_rot = skel.bone_rot(rot_bid);
        let color = prim
            .color_rgba
            .or_else(|| resolve_palette_color(&prim.color, &style.palette, "module_primitive").ok())
            .unwrap_or(style.hair);
        let mesh_key = match prim.mesh.as_str() {
            "box" => MESH_BOX_UNIT,
            "limb" => MESH_LIMB_UNIT,
            _ => MESH_SPHERE,
        };
        let spring_vec = match prim.spring_channel.as_deref() {
            Some("hair") => hair_spring_offset * prim.spring_weight,
            Some("bowtie") => bowtie_spring_offset * prim.spring_weight,
            _ => Vec3::ZERO,
        };

        let model_mat = if let Some(ref seg) = prim.segment {
            let dir = (base_rot * Vec3::from_array(seg.dir_local)).normalize_or_zero();
            let p0 = anchor_pos + dir * (seg.start_dist * s);
            let p1 = anchor_pos + dir * (seg.end_dist * s);
            WorldSkeleton::segment_matrix(p0, p1, root_fwd, seg.radius * s)
        } else {
            let local_off = Vec3::new(
                prim.offset[0] * s + prim.offset_head_radius_scale[0] * head_r,
                prim.offset[1] * s + prim.offset_head_radius_scale[1] * head_r,
                prim.offset[2] * s + prim.offset_head_radius_scale[2] * head_r,
            );
            let seg_off = prim
                .segment_offset
                .as_ref()
                .map(|so| {
                    (base_rot * Vec3::from_array(so.dir_local)).normalize_or_zero() * (so.dist * s)
                })
                .unwrap_or(Vec3::ZERO);
            let pos = anchor_pos + spring_vec + base_rot * local_off + seg_off;
            let sc = if prim.scale_mode.as_deref() == Some("headRadius") {
                Vec3::new(
                    prim.scale[0] * head_r,
                    prim.scale[1] * head_r,
                    prim.scale[2] * head_r,
                )
            } else {
                Vec3::new(prim.scale[0] * s, prim.scale[1] * s, prim.scale[2] * s)
            };
            let extra_rot = Quat::from_euler(
                EulerRot::YXZ,
                prim.rot_euler[0],
                prim.rot_euler[1],
                prim.rot_euler[2],
            );
            Mat4::from_scale_rotation_translation(sc, base_rot * extra_rot, pos)
        };

        out.push(toon_item(
            mesh_key,
            model_mat,
            color,
            ol,
            ow * prim.outline_scale,
        ));
    }
}
