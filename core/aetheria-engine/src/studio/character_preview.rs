//! GPU MToon cel-shaded preview of a rigged character `.glb` (front / three-quarter / back panels).
//!
//! Re-imports the exported rigged glTF through `LoadedGltfModel` and renders it with Aetheria's
//! `wgpu` `RigRenderer` (projected source texture + MToon toon ramp + G-buffer ink outlines).
//! Returns `Err` when no GPU adapter is available so callers can keep the Forma CPU preview.

use crate::studio::forma_texture_painter::paint_procedural_part_texture_png;
use aetheria_rig::auto_weight::AutoWeightMode;
use aetheria_rig::parametric::forma_bridge::{poly_mesh_to_mesh_data, FormaSceneSession};
use aetheria_rig::rigged_glb::{
    export_rigged_character_glb_textured, verify_rigged_glb_bytes, RiggedGlbPart,
    RiggedGlbVerification,
};
use aetheria_rig::{
    emit_gltf_actor, encode_rgba_png, ensure_shared_meshes, Camera3D, FaceState, LoadedGltfModel,
    MeshData, RigProportions, RigRenderer, SkeletonPose, WorldSkeleton,
};
use glam::Vec3;

fn infer_bone_from_part_name(name: &str) -> &'static str {
    let n = name.to_ascii_lowercase();
    if n.contains("head")
        || n.contains("eye")
        || n.contains("lash")
        || n.contains("brow")
        || n.contains("blush")
        || n.contains("nose")
        || n.contains("mouth")
        || n.contains("ear")
        || n.contains("hair")
        || n.contains("bang")
        || n.contains("curl")
        || n.contains("ahoge")
        || n.contains("hat")
        || n.contains("halo")
    {
        "Head"
    } else if n.contains("neck") || n.contains("choker") {
        "Neck"
    } else if n.contains("staff") || n.contains("orb") || n.contains("wand") || n.contains("hand_l") || n.contains("glove_l") {
        "HandL"
    } else if n.contains("hand_r") || n.contains("glove_r") {
        "HandR"
    } else if n.contains("forearm_l") {
        "ForeArmL"
    } else if n.contains("forearm_r") {
        "ForeArmR"
    } else if n.contains("arm_l") || n.contains("sleeve_l") || n.contains("cuff_l") && n.contains("sleeve") {
        "UpperArmL"
    } else if n.contains("arm_r") || n.contains("sleeve_r") || n.contains("cuff_r") && n.contains("sleeve") {
        "UpperArmR"
    } else if n.contains("boot_l") || n.contains("foot_l") || n.contains("shoe_l") {
        "FootL"
    } else if n.contains("boot_r") || n.contains("foot_r") || n.contains("shoe_r") {
        "FootR"
    } else if n.contains("leg_l") || n.contains("cuff_l") || n.contains("shin_l") {
        "ThighL"
    } else if n.contains("leg_r") || n.contains("cuff_r") || n.contains("shin_r") {
        "ThighR"
    } else if n.contains("torso")
        || n.contains("chest")
        || n.contains("hood")
        || n.contains("collar")
        || n.contains("brooch")
        || n.contains("cloak")
        || n.contains("cape")
        || n.contains("tab_")
    {
        "SpineUpper"
    } else {
        "Pelvis"
    }
}

/// Converts every named part in a `FormaSceneSession` into Y-up `MeshData`, binds all parts to
/// Aetheria's 22-bone `WorldSkeleton` (`AutoWeightMode::Heat`), exports a verified skinned +
/// animated `.glb`, and returns `(glb_bytes, verification, rest_skel, total_height_m)`.
pub fn forma_auto_rig_scene(
    sess: &FormaSceneSession,
    style_hint: Option<&str>,
) -> Result<(Vec<u8>, RiggedGlbVerification, WorldSkeleton, f32), String> {
    let mut part_names: Vec<String> = sess.scene.part_names();
    part_names.sort();
    if part_names.is_empty() {
        return Err("[PERIKSA] forma_auto_rig_scene: scene has no named parts".into());
    }

    let mut converted: Vec<(String, MeshData, [f32; 4], f32, f32, [f32; 3], &'static str)> =
        Vec::with_capacity(part_names.len());
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    for name in &part_names {
        let Ok(poly) = sess.scene.get_part(name) else {
            continue;
        };
        let mesh = poly_mesh_to_mesh_data(poly);
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            continue;
        }
        for v in &mesh.vertices {
            min_y = min_y.min(v.pos[1]);
            max_y = max_y.max(v.pos[1]);
        }
        let (color, metallic, roughness, emissive) = poly
            .materials
            .first()
            .map(|m| (m.color, m.metallic, m.roughness, m.emissive))
            .unwrap_or(([0.75, 0.75, 0.78, 1.0], 0.05, 0.55, [0.0; 3]));
        let bone = infer_bone_from_part_name(name);
        converted.push((name.clone(), mesh, color, metallic, roughness, emissive, bone));
    }
    if converted.is_empty() {
        return Err("[PERIKSA] forma_auto_rig_scene: all scene parts are empty".into());
    }

    // Ground character cleanly at y = 0 if slightly shifted
    if min_y.is_finite() && min_y.abs() > 1e-4 {
        for (_, mesh, ..) in &mut converted {
            for v in &mut mesh.vertices {
                v.pos[1] -= min_y;
            }
        }
        max_y -= min_y;
    }
    let total_h = max_y.clamp(0.4, 3.0);
    let props = RigProportions::for_preset("aria", style_hint);
    let canonical_h = (props.pelvis_height
        + props.spine_lower_len
        + props.spine_upper_len
        + props.neck_len
        + props.head_radius * 1.85)
        .max(0.8);
    let scale = (total_h / canonical_h).clamp(0.4, 2.2);
    let rest_skel = WorldSkeleton::solve(&SkeletonPose::default(), props, scale);

    let part_textures: Vec<Option<Vec<u8>>> = converted
        .iter()
        .map(|(name, _, color, metallic, _, emissive, _)| {
            paint_procedural_part_texture_png(name, *color, *metallic, *emissive)
        })
        .collect();

    let rig_parts: Vec<RiggedGlbPart<'_>> = converted
        .iter()
        .zip(part_textures.iter())
        .map(|((name, mesh, color, metallic, roughness, emissive, bone), tex_png)| RiggedGlbPart {
            name: name.as_str(),
            mesh,
            base_color_rgba: *color,
            metallic: *metallic,
            roughness: *roughness,
            primary_bone: Some(*bone),
            emissive_rgb: *emissive,
            projected: false,
            back_uv: None,
            part_texture_png: tex_png.as_deref(),
        })
        .collect();

    let glb = export_rigged_character_glb_textured(&rig_parts, &rest_skel, AutoWeightMode::Heat, None)?;
    let ver = verify_rigged_glb_bytes(&glb, "forma_auto_rigged.glb")?;
    Ok((glb, ver, rest_skel, total_h))
}

/// Renders `yaws_deg.len()` side-by-side square panels of the rigged character and encodes a PNG.
pub fn render_rigged_character_preview_png(
    glb_bytes: &[u8],
    rest_skel: &WorldSkeleton,
    height_m: f32,
    panel_px: u32,
    yaws_deg: &[f32],
) -> Result<Vec<u8>, String> {
    let model = LoadedGltfModel::load_from_bytes(glb_bytes, "image_to_3d_preview.glb")?;
    let mut renderer = RigRenderer::new()?;
    ensure_shared_meshes(&mut renderer);
    let face = FaceState::default();
    let panel = panel_px.clamp(128, 1024);
    let n = yaws_deg.len().max(1) as u32;
    // `emit_gltf_actor` normalizes rendered actor height to `1.65 * scale` metres (with feet at y=0).
    let _ = height_m;
    let render_h = 1.65f32;
    let cam = Camera3D {
        eye: Vec3::new(0.0, render_h * 0.54, render_h * 2.55),
        target: Vec3::new(0.0, render_h * 0.51, 0.0),
        fov_deg: 31.0,
        ..Default::default()
    };
    let bg = [0.93, 0.91, 0.87, 1.0];
    let light = Vec3::new(0.45, 0.85, 0.65);

    let row_bytes = (panel * n * 4) as usize;
    let mut sheet = vec![0u8; row_bytes * panel as usize];
    for (i, yaw) in yaws_deg.iter().enumerate() {
        let mut items = Vec::new();
        emit_gltf_actor(
            "image_to_3d_preview",
            &model,
            rest_skel,
            Vec3::ZERO,
            Vec3::ZERO,
            *yaw,
            1.0,
            0.0,
            0.0,
            "idle",
            None,
            &face,
            &mut renderer,
            &mut items,
        );
        if items.is_empty() {
            return Err("[PERIKSA] MToon preview produced no draw items".into());
        }
        let rgba = renderer.render_frame_rgba(panel, panel, bg, light, &cam, &items)?;
        let src_row = (panel * 4) as usize;
        for y in 0..panel as usize {
            let dst = y * row_bytes + i * src_row;
            sheet[dst..dst + src_row].copy_from_slice(&rgba[y * src_row..(y + 1) * src_row]);
        }
    }
    encode_rgba_png(panel * n, panel, sheet)
}
