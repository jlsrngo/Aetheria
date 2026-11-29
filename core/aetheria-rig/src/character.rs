//! 3D-Stickman & 2.5D Ghibli Chibi character builder and preset catalog
//! (`aria`, `mannequin`, `kribo`, `habibie`, `bos`, `nadia`, `sari`, `raka`) with `StyleOverride` support.

use crate::character_cloth::append_hero_sword_items;
use crate::mesh;
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::schema::derive_cel_shadow;
use crate::skeleton::{BoneId, WorldSkeleton};
use glam::{Mat4, Quat, Vec3};

pub use crate::character_cloth::build_verlet_cloth_draw_items;
pub use crate::character_presets::{
    list_character_presets, resolve_character_style, CharacterPresetInfo, CharacterStyle, HairStyle,
};

pub const MESH_SPHERE: u64 = 1001;
pub const MESH_CAPSULE_UNIT: u64 = 1002;
pub const MESH_LIMB_UNIT: u64 = 1003;
pub const MESH_BOX_UNIT: u64 = 1004;
pub const MESH_FACE_PATCH: u64 = 1005;
pub const MESH_GROUND_QUAD: u64 = 1006;
pub const MESH_QUAD_25D: u64 = 1007;

/// Uploads the shared primitive meshes used by all characters and stages once per `RigRenderer`.
pub fn ensure_shared_meshes(renderer: &mut RigRenderer) {
    if !renderer.has_mesh(MESH_SPHERE) {
        renderer.upload_mesh(MESH_SPHERE, &mesh::uv_sphere(1.0, 20, 28));
    }
    if !renderer.has_mesh(MESH_CAPSULE_UNIT) {
        renderer.upload_mesh(MESH_CAPSULE_UNIT, &mesh::capsule(0.5, 1.0, 20, 6, true));
    }
    if !renderer.has_mesh(MESH_LIMB_UNIT) {
        // Anatomically tapered proximal (0.52 at p0: hip/shoulder/knee/elbow) -> distal (0.44 at p1: knee/elbow/ankle/wrist)
        renderer.upload_mesh(MESH_LIMB_UNIT, &mesh::tapered_limb(0.52, 0.44, 1.0, 16));
    }
    if !renderer.has_mesh(MESH_BOX_UNIT) {
        renderer.upload_mesh(MESH_BOX_UNIT, &mesh::box_mesh([0.5, 0.5, 0.5]));
    }
    if !renderer.has_mesh(MESH_FACE_PATCH) {
        renderer.upload_mesh(
            MESH_FACE_PATCH,
            &mesh::curved_face_patch(1.0, 0.94, 0.78, 18, 18),
        );
    }
    if !renderer.has_mesh(MESH_GROUND_QUAD) {
        renderer.upload_mesh(MESH_GROUND_QUAD, &mesh::ground_quad(0.5, 0.5));
    }
    if !renderer.has_mesh(MESH_QUAD_25D) {
        renderer.upload_mesh(MESH_QUAD_25D, &mesh::quad_25d(1.0, 1.0));
    }
}

pub(crate) fn toon_item(mesh_key: u64, model: Mat4, color: [f32; 4], outline: [f32; 4], outline_w: f32) -> DrawItem {
    DrawItem {
        mesh_key,
        model,
        base_color: color,
        shadow_color: derive_cel_shadow(color),
        outline_color: outline,
        outline_width: outline_w,
        rim_strength: 0.52,
        fog_strength: 0.15,
        texture_key: None,
        kind: DrawKind::Toon,
    }
}

/// Generates all 3D toon body, limb, hair, bowtie, shoe, curved-2D-face, and contact shadow draw items.
pub fn build_character_draw_items(
    skel: &WorldSkeleton,
    style: &CharacterStyle,
    hair_spring_offset: Vec3,
    bowtie_spring_offset: Vec3,
    face_tex_key: u64,
    out: &mut Vec<DrawItem>,
) {
    let s = skel.scale;
    let ow = 0.011 * s;
    let ol = style.outline;

    let pelvis = skel.bone_pos(BoneId::Pelvis);
    let spine_lo = skel.bone_pos(BoneId::SpineLower);
    let neck = skel.bone_pos(BoneId::Neck);
    let head = skel.bone_pos(BoneId::Head);
    let head_rot = skel.bone_rot(BoneId::Head);
    let chest_rot = skel.bone_rot(BoneId::SpineUpper);
    let root_fwd = (skel.bone_rot(BoneId::Root) * Vec3::Z).normalize();

    // 1. Soft radial contact shadow under character pelvis on y = 0.004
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
    });

    // 2. Pelvis shorts/hips sphere (tucked neatly under shirt) + smooth tapered torso (shirt)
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

    // 3. Neck & Head sphere (with subtle cartoon/anime squash-and-stretch on jump/run impacts)
    out.push(toon_item(
        MESH_LIMB_UNIT,
        WorldSkeleton::segment_matrix(neck - Vec3::new(0.0, 0.02 * s, 0.0), head - Vec3::new(0.0, 0.08 * s, 0.0), root_fwd, 0.078 * s),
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

    // Cute side ears (covered smoothly when wearing a hijab)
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

    // 4. Curved 2D expressive face patch hugging the front of the 3D head
    // (Skip face patch on neutral artist mannequin so head orientation cross/silhouette stays clean)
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
        });
    } else {
        // Subtle articulated artist-mannequin joint balls at shoulders, elbows, knees, and nose guide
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
                Mat4::from_scale_rotation_translation(Vec3::splat(0.058 * s), skel.bone_rot(b), skel.bone_pos(b)),
                joint_col,
                ol,
                ow * 0.7,
            ));
        }
        // Small front nose/facing indicator dot on mannequin head so yaw/pitch are immediately obvious
        let nose_pos = head + head_rot * Vec3::new(0.0, -0.01 * s, head_r * 0.96);
        out.push(toon_item(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(Vec3::splat(0.028 * s), head_rot, nose_pos),
            joint_col,
            ol,
            ow * 0.55,
        ));
    }

    // 5. Hair / Hijab sculpted silhouette with deterministic spring-bone bounce
    let hair_base = head + hair_spring_offset;
    match style.hair_style {
        HairStyle::None => {}
        HairStyle::Afro => {
            // Iconic multi-lobe volumetric Kribo afro crown framing top/back/sides without blocking face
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
                let lp = hair_base + head_rot * (Vec3::from_array(off) * s);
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
            // Sculpted Ghibli hijab hood wrapping crown/back cleanly behind the front face oval + shoulder drape
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(head_r * 1.15, head_r * 1.14, head_r * 1.06),
                    head_rot,
                    hair_base + head_rot * Vec3::new(0.0, 0.015 * s, -0.068 * s),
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
                    hair_base + head_rot * Vec3::new(0.0, 0.055 * s, -0.03 * s),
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
                    hair_base + head_rot * Vec3::new(0.0, 0.055 * s, -0.03 * s),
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
                    hair_base + head_rot * Vec3::new(0.0, 0.06 * s, z_off * s),
                ),
                style.hair,
                ol,
                ow,
            ));
        }
    }

    // 6. Optional Bowtie with subtle spring-bone bounce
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

    // 7. Smooth Tapered Arms + Shoulder/Elbow Joint Spheres + Rounded Hands (zero gaps at any angle!)
    for (uarm, farm, hand) in [
        (BoneId::UpperArmL, BoneId::ForeArmL, BoneId::HandL),
        (BoneId::UpperArmR, BoneId::ForeArmR, BoneId::HandR),
    ] {
        let p_sh = skel.bone_pos(uarm);
        let p_el = skel.bone_pos(farm);
        let p_wr = skel.bone_pos(hand);
        if !style.is_mannequin {
            // Flush joint filler spheres matched to limb radii (zero bulging pads or dark action-figure rings)
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(Vec3::splat(0.046 * s), skel.bone_rot(uarm), p_sh),
                style.shirt,
                ol,
                ow * 0.25,
            ));
            out.push(toon_item(
                MESH_SPHERE,
                Mat4::from_scale_rotation_translation(Vec3::splat(0.040 * s), skel.bone_rot(farm), p_el),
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
        out.push(toon_item(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(
                Vec3::splat(0.056 * s),
                skel.bone_rot(hand),
                p_wr,
            ),
            style.skin,
            ol,
            ow * 0.75,
        ));
    }

    // 8. Smooth Tapered Legs + Grounded Rounded Shoes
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
        // Flush knee filler sphere so 90° sitting/running bends stay full without a dark horizontal seam when straight
        out.push(toon_item(
            MESH_SPHERE,
            Mat4::from_scale_rotation_translation(Vec3::splat(0.056 * s), skel.bone_rot(shin), p_knee),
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
        // Shoe centered slightly forward so sole rests cleanly on y = 0 when ankle.y = ankle_height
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

    // 9. Optional Hero Sword in HandR (for `aria` anime hero preset)
    append_hero_sword_items(skel, style, root_fwd, out);
}
