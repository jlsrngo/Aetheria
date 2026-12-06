//! Continuous Forma cloth ribbons (scarf + shoulder cloak) driven by `motion-core` XPBD nodes.

use crate::character::{toon_item, CharacterStyle, MESH_BOX_UNIT, MESH_SPHERE};
use crate::parametric::forma_bridge::{poly_mesh_to_mesh_data, y_up_to_z_up};
use crate::renderer::{DrawItem, RigRenderer};
use crate::skeleton::{BoneId, WorldSkeleton};
use glam::{Mat4, Vec3};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

fn cloth_mesh_key(actor_id: &str, slot: &str) -> u64 {
    let mut h = DefaultHasher::new();
    "forma_cloth_ribbon_v1".hash(&mut h);
    actor_id.hash(&mut h);
    slot.hash(&mut h);
    0x434C_4F54_0000_0000 | (h.finish() & 0xFFFF_FFFF)
}

/// Builds continuous watertight cloth ribbon `MeshData` via `forma_core::enhanced::surfaces::make_ribbon_from_chain`
/// from `motion-core` XPBD chain nodes, uploads them to `RigRenderer`, and emits seamless `DrawItem`s.
pub fn build_forma_cloth_draw_items(
    actor_id: &str,
    skel: &WorldSkeleton,
    style: &CharacterStyle,
    scarf_nodes: &[Vec3],
    cape_nodes: &[Vec3],
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) {
    let s = skel.scale;
    let ow = 0.009 * s;
    let ol = style.outline;
    let root_fwd = (skel.bone_rot(BoneId::Root) * Vec3::Z).normalize_or_zero();
    let ref_normal = y_up_to_z_up(root_fwd.to_array());
    let neck = skel.bone_pos(BoneId::Neck);
    let chest_rot = skel.bone_rot(BoneId::SpineUpper);

    // Shoulder cowl collar + continuous Forma cape ribbon
    if cape_nodes.len() >= 2 {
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
        let z_nodes: Vec<forma_core::math::Vec3> = cape_nodes
            .iter()
            .map(|p| y_up_to_z_up(p.to_array()))
            .collect();
        let widths: Vec<f64> = (0..cape_nodes.len())
            .map(|i| ((0.21 + i as f32 * 0.032) * s) as f64)
            .collect();
        if let Ok(poly) = forma_core::enhanced::surfaces::make_ribbon_from_chain(
            &z_nodes,
            &widths,
            (0.034 * s) as f64,
            ref_normal,
            1,
        ) {
            let mesh = poly_mesh_to_mesh_data(&poly);
            let mkey = cloth_mesh_key(actor_id, "cape");
            renderer.upload_mesh(mkey, &mesh);
            out.push(toon_item(mkey, Mat4::IDENTITY, style.cape, ol, ow * 0.8));
        }
    }

    // Scarf collar wrap + continuous Forma scarf ribbon
    if scarf_nodes.len() >= 2 {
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
        let z_nodes: Vec<forma_core::math::Vec3> = scarf_nodes
            .iter()
            .map(|p| y_up_to_z_up(p.to_array()))
            .collect();
        let n_f = scarf_nodes.len() as f32;
        let widths: Vec<f64> = (0..scarf_nodes.len())
            .map(|i| {
                let taper = 1.0 - (i as f32 / n_f) * 0.42;
                (0.075 * s * taper) as f64
            })
            .collect();
        if let Ok(poly) = forma_core::enhanced::surfaces::make_ribbon_from_chain(
            &z_nodes,
            &widths,
            (0.022 * s) as f64,
            ref_normal,
            2,
        ) {
            let mesh = poly_mesh_to_mesh_data(&poly);
            let mkey = cloth_mesh_key(actor_id, "scarf");
            renderer.upload_mesh(mkey, &mesh);
            out.push(toon_item(mkey, Mat4::IDENTITY, style.scarf, ol, ow * 0.75));
        }
    }
}

/// Legacy draw-item emitter preserved for `m1_golden_lock` parity snapshot tests (no `RigRenderer`).
/// Live `RigScene` calls `build_forma_cloth_draw_items` for continuous Forma cloth ribbons.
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
