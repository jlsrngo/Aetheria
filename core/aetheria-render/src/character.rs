//! 3D-Stickman & 2.5D Ghibli Chibi character orchestrator and shared mesh registry.
//! Delegates body parts to focused modules: `character_limbs`, `character_head`,
//! `hand_rig`, `character_cloth`, and `character_presets`.

use crate::character_head::{append_head_and_hair, append_held_module_items};
use crate::character_limbs::{append_arms_and_legs, append_torso_and_shadow};
use crate::hand_rig::HandPose;
use crate::mesh;
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::schema::derive_cel_shadow;
use crate::skeleton::{BoneId, WorldSkeleton};
use glam::{Mat4, Vec3};

pub use crate::character_cloth::build_verlet_cloth_draw_items;
pub use crate::character_presets::{
    list_character_presets, resolve_character_from_catalog, resolve_character_from_def,
    resolve_character_style, CharacterPresetInfo, CharacterStyle,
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

pub(crate) fn toon_item(
    mesh_key: u64,
    model: Mat4,
    color: [f32; 4],
    outline: [f32; 4],
    outline_w: f32,
) -> DrawItem {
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
        ..Default::default()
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
    build_character_draw_items_with_hands(
        skel,
        style,
        hair_spring_offset,
        bowtie_spring_offset,
        face_tex_key,
        HandPose::Relaxed,
        HandPose::Relaxed,
        out,
    );
}

/// Same as `build_character_draw_items` with explicit per-hand articulated 5-finger poses.
pub fn build_character_draw_items_with_hands(
    skel: &WorldSkeleton,
    style: &CharacterStyle,
    hair_spring_offset: Vec3,
    bowtie_spring_offset: Vec3,
    face_tex_key: u64,
    hand_pose_l: HandPose,
    hand_pose_r: HandPose,
    out: &mut Vec<DrawItem>,
) {
    let root_fwd = (skel.bone_rot(BoneId::Root) * Vec3::Z).normalize();
    let root_right = (skel.bone_rot(BoneId::Root) * Vec3::X).normalize();

    append_torso_and_shadow(skel, style, out);
    append_head_and_hair(
        skel,
        style,
        hair_spring_offset,
        bowtie_spring_offset,
        face_tex_key,
        root_fwd,
        out,
    );
    append_arms_and_legs(
        skel,
        style,
        root_fwd,
        root_right,
        hand_pose_l,
        hand_pose_r,
        out,
    );
    append_held_module_items(skel, style, root_fwd, out);
}
