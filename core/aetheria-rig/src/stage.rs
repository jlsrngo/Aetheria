//! 3D Diorama stage props (park bench, table, tree, street lamp, ground) +
//! 2.5D Ghibli watercolor parallax backdrop cards.

use crate::camera::Camera3D;
use crate::catalog_meta::{CatalogMeta, StageMetaEntry};
use crate::character::{MESH_BOX_UNIT, MESH_GROUND_QUAD, MESH_QUAD_25D, MESH_SPHERE};
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::schema::{derive_cel_shadow, parse_hex_rgba, PropSpec, StageSpec};
use crate::{gltf_model::LoadedGltfModel, mesh::{MeshData, Vertex}};
use glam::{Mat3, Mat4, Quat, Vec3};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;

// Stage SDF props support embedded-binary GLB only, capped at 100k triangles.
const MAX_SDF_STAGE_TRIANGLES: usize = 100_000;

pub struct StageEnvironment {
    pub clear_color: [f32; 4],
    pub light_dir: Vec3,
    pub ground_color: [f32; 4],
    pub has_walkway: bool,
    pub has_backdrop: bool,
    pub is_sunset: bool,
    pub preset_id: String,
}

fn default_stage_entry() -> &'static StageMetaEntry {
    &CatalogMeta::load_embedded().stages[0]
}

/// Validates `StageSpec.preset` against `assets/catalog_meta.json` (fails loudly with `[PERIKSA]`).
pub fn validate_stage_preset(spec: &StageSpec) -> Result<(), String> {
    if let Some(ref raw) = spec.preset {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            CatalogMeta::load_embedded().find_stage(trimmed)?;
        }
    }
    Ok(())
}

pub fn resolve_stage_environment(spec: &StageSpec) -> StageEnvironment {
    let meta = CatalogMeta::load_embedded();
    let entry = spec
        .preset
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|id| meta.find_stage(id).ok())
        .unwrap_or_else(default_stage_entry);

    let mut clear = entry.clear_color;
    let light = Vec3::from_array(entry.light_dir);
    let mut ground = entry.ground_color;
    if let Some(ref c) = spec.sky_top {
        clear = parse_hex_rgba(c, clear);
    }
    if let Some(ref g) = spec.ground_color {
        ground = parse_hex_rgba(g, ground);
    }
    StageEnvironment {
        clear_color: clear,
        light_dir: light,
        ground_color: ground,
        has_walkway: entry.has_walkway,
        has_backdrop: entry.has_backdrop,
        is_sunset: entry.is_sunset,
        preset_id: entry.id.clone(),
    }
}

fn tex_key_for_label(label: &str) -> u64 {
    let mut h = DefaultHasher::new();
    0x25D0_BACC_u64.hash(&mut h);
    label.hash(&mut h);
    h.finish()
}

/// Procedurally paints a painterly 2.5D Ghibli watercolor horizon card (soft sky gradient,
/// warm clouds, distant rolling sage hills, and subtle foliage silhouettes) when no custom PNG is provided.
fn generate_procedural_ghibli_backdrop(is_sunset: bool, width: u32, height: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        let v = y as f32 / (height - 1).max(1) as f32;
        for x in 0..width {
            let u = x as f32 / (width - 1).max(1) as f32;
            // Sky gradient
            let mut r = if is_sunset { 0.70 + 0.26 * v } else { 0.62 + 0.30 * v };
            let mut g = if is_sunset { 0.84 + 0.08 * v } else { 0.82 + 0.14 * v };
            let mut b = if is_sunset { 0.96 - 0.12 * v } else { 0.97 - 0.05 * v };

            // Fluffy cumulus clouds (upper sky)
            let cloud_wave = (u * 9.5).sin() * 0.045 + (u * 21.0 + 1.2).cos() * 0.02;
            if v < 0.42 + cloud_wave && v > 0.12 - cloud_wave * 0.5 {
                let puff = ((u * 6.0).sin() * (u * 13.0 + 0.7).cos()).max(0.0);
                let c_mix = (puff * 0.55).clamp(0.0, 0.55);
                r = r * (1.0 - c_mix) + 0.99 * c_mix;
                g = g * (1.0 - c_mix) + 0.97 * c_mix;
                b = b * (1.0 - c_mix) + 0.93 * c_mix;
            }

            // Distant misty blue-green hills
            let far_hill = 0.66 + (u * 5.2).sin() * 0.045 + (u * 11.4).cos() * 0.02;
            if v > far_hill {
                r = 0.58;
                g = 0.71;
                b = 0.66;
            }
            // Midground lush Ghibli hill + tree silhouettes
            let mid_hill = 0.74 + (u * 7.4 + 2.1).sin() * 0.035 + (u * 19.0).sin() * 0.012;
            if v > mid_hill {
                r = 0.46;
                g = 0.64;
                b = 0.46;
            }

            let idx = ((y * width + x) * 4) as usize;
            rgba[idx] = (r.clamp(0.0, 1.0) * 255.0) as u8;
            rgba[idx + 1] = (g.clamp(0.0, 1.0) * 255.0) as u8;
            rgba[idx + 2] = (b.clamp(0.0, 1.0) * 255.0) as u8;
            rgba[idx + 3] = 255;
        }
    }
    rgba
}

fn ensure_image_texture(renderer: &mut RigRenderer, key: u64, path: &Path) -> bool {
    if renderer.has_texture(key) {
        return true;
    }
    if let Ok(img) = image::open(path) {
        let rgba = img.to_rgba8();
        renderer.upload_rgba_texture(key, rgba.width(), rgba.height(), rgba.as_raw());
        return true;
    }
    false
}

fn prop_box(model: Mat4, color: [f32; 4], outline: [f32; 4]) -> DrawItem {
    DrawItem {
        mesh_key: MESH_BOX_UNIT,
        model,
        base_color: color,
        shadow_color: derive_cel_shadow(color),
        outline_color: outline,
        outline_width: 0.009,
        rim_strength: 0.25,
        fog_strength: 0.22,
        texture_key: None,
        kind: DrawKind::Toon,
        ..Default::default()
    }
}

fn prop_sphere(model: Mat4, color: [f32; 4], outline: [f32; 4]) -> DrawItem {
    DrawItem {
        mesh_key: MESH_SPHERE,
        model,
        base_color: color,
        shadow_color: derive_cel_shadow(color),
        outline_color: outline,
        outline_width: 0.010,
        rim_strength: 0.35,
        fog_strength: 0.22,
        texture_key: None,
        kind: DrawKind::Toon,
        ..Default::default()
    }
}

/// Appends floor, 2.5D Ghibli parallax backdrop cards, and all 3D diorama props to `out`.
pub fn build_stage_draw_items(
    spec: &StageSpec,
    mode: &str,
    env: &StageEnvironment,
    camera: &Camera3D,
    project_root: Option<&Path>,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) -> Result<(), String> {
    build_stage_draw_items_at(spec, mode, env, camera, project_root, None, renderer, out)
}

/// Time-aware stage builder supporting resolved `PropSpec` animated transforms and `attachTo` overrides.
#[allow(clippy::too_many_arguments)]
pub fn build_stage_draw_items_at(
    spec: &StageSpec,
    mode: &str,
    env: &StageEnvironment,
    camera: &Camera3D,
    project_root: Option<&Path>,
    prop_overrides: Option<&std::collections::HashMap<String, (Vec3, Quat, f32)>>,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) -> Result<(), String> {
    let _ol = [0.18, 0.14, 0.12, 1.0];

    // 1. 2.5D Ghibli Parallax Backdrop Cards (custom PNGs if present, or procedural Ghibli card)
    let mut drew_backdrop = false;
    for layer in &spec.backdrop_layers {
        if let Some(root) = project_root {
            let p = root.join(&layer.image);
            let k = tex_key_for_label(&p.to_string_lossy());
            if ensure_image_texture(renderer, k, &p) {
                let px = camera.target.x * (1.0 - layer.parallax.clamp(0.0, 1.0)) + layer.offset[0];
                let py = layer.height * 0.44 + layer.offset[1];
                out.push(DrawItem {
                    mesh_key: MESH_QUAD_25D,
                    model: Mat4::from_scale_rotation_translation(
                        Vec3::new(layer.width, layer.height, 1.0),
                        Quat::IDENTITY,
                        Vec3::new(px, py, layer.depth_z),
                    ),
                    base_color: [1.0, 1.0, 1.0, 1.0],
                    shadow_color: [1.0; 4],
                    outline_color: [0.0; 4],
                    outline_width: 0.0,
                    rim_strength: 0.0,
                    fog_strength: 0.0,
                    texture_key: Some(k),
                    kind: DrawKind::Backdrop25d,
                    ..Default::default()
                });
                drew_backdrop = true;
            }
        }
    }
    if !drew_backdrop {
        if let (Some(ref rel), Some(root)) = (&spec.backdrop_25d, project_root) {
            let p = root.join(rel);
            let k = tex_key_for_label(&p.to_string_lossy());
            if ensure_image_texture(renderer, k, &p) {
                out.push(DrawItem {
                    mesh_key: MESH_QUAD_25D,
                    model: Mat4::from_scale_rotation_translation(
                        Vec3::new(16.0, 9.0, 1.0),
                        Quat::IDENTITY,
                        Vec3::new(camera.target.x * 0.65, 3.3, -6.5),
                    ),
                    base_color: [1.0, 1.0, 1.0, 1.0],
                    shadow_color: [1.0; 4],
                    outline_color: [0.0; 4],
                    outline_width: 0.0,
                    rim_strength: 0.0,
                    fog_strength: 0.0,
                    texture_key: Some(k),
                    kind: DrawKind::Backdrop25d,
                    ..Default::default()
                });
                drew_backdrop = true;
            }
        }
    }
    if !drew_backdrop && (mode.contains("2.5d") || env.has_backdrop) {
        let k = tex_key_for_label(&format!("proc_ghibli_{}", env.preset_id));
        if !renderer.has_texture(k) {
            let rgba = generate_procedural_ghibli_backdrop(env.is_sunset, 512, 288);
            renderer.upload_rgba_texture(k, 512, 288, &rgba);
        }
        out.push(DrawItem {
            mesh_key: MESH_QUAD_25D,
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(20.0, 10.5, 1.0),
                Quat::IDENTITY,
                Vec3::new(camera.target.x * 0.72, 3.6, -7.8),
            ),
            base_color: [1.0, 1.0, 1.0, 1.0],
            shadow_color: [1.0; 4],
            outline_color: [0.0; 4],
            outline_width: 0.0,
            rim_strength: 0.0,
            fog_strength: 0.0,
            texture_key: Some(k),
            kind: DrawKind::Backdrop25d,
            ..Default::default()
        });
    }

    // 2. Ground plane + subtle warm walkway strip
    out.push(DrawItem {
        mesh_key: MESH_GROUND_QUAD,
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(34.0, 1.0, 26.0),
            Quat::IDENTITY,
            Vec3::new(camera.target.x, 0.0, -2.0),
        ),
        base_color: env.ground_color,
        shadow_color: derive_cel_shadow(env.ground_color),
        outline_color: [0.0; 4],
        outline_width: 0.0,
        rim_strength: 0.0,
        fog_strength: 0.45,
        texture_key: None,
        kind: DrawKind::ToonNoOutline,
        ..Default::default()
    });
    if env.has_walkway {
        // Warm cream cobblestone park walkway along X axis
        out.push(DrawItem {
            mesh_key: MESH_GROUND_QUAD,
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(28.0, 1.0, 1.85),
                Quat::IDENTITY,
                Vec3::new(camera.target.x, 0.001, 0.15),
            ),
            base_color: [0.87, 0.83, 0.74, 1.0],
            shadow_color: [0.78, 0.74, 0.66, 1.0],
            outline_color: [0.0; 4],
            outline_width: 0.0,
            rim_strength: 0.0,
            fog_strength: 0.35,
            texture_key: None,
            kind: DrawKind::ToonNoOutline,
            ..Default::default()
        });
    }

    // 3. Declarative 3D Diorama Props
    build_stage_props_only(spec, project_root, prop_overrides, renderer, out)
}

/// Emits only `spec.props` without sky backdrop or ground planes (used by transparent turnaround baking).
pub fn build_stage_props_only(
    spec: &StageSpec,
    project_root: Option<&Path>,
    prop_overrides: Option<&std::collections::HashMap<String, (Vec3, Quat, f32)>>,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) -> Result<(), String> {
    let _ol = [0.18, 0.14, 0.12, 1.0];
    for prop in &spec.props {
        let override_tf = prop_overrides.and_then(|m| m.get(&prop.id).copied());
        append_prop(prop, override_tf, _ol, project_root, renderer, out)
            .map_err(|e| format!("Stage prop '{}': {}", prop.id, e))?;
    }
    Ok(())
}

/// Parses a static binary glTF (`.glb`) file into a merged world-space `MeshData` + optional first base-color RGBA texture.
pub fn load_static_glb_prop_mesh(
    bytes: &[u8],
    reference: &str,
) -> Result<(MeshData, Option<(u32, u32, Vec<u8>)>), String> {
    if bytes.get(..4) != Some(&b"glTF"[..]) {
        return Err(format!("Stage prop sdf_mesh '{}' is not a binary GLB file", reference));
    }
    let gltf = gltf::Gltf::from_slice(bytes)
        .map_err(|e| format!("Failed parsing Stage prop sdf_mesh '{}': {}", reference, e))?;
    let scene = gltf
        .document
        .default_scene()
        .or_else(|| gltf.document.scenes().next())
        .ok_or_else(|| format!("Stage prop sdf_mesh '{}' has no active scene", reference))?;
    let mut scene_nodes = vec![false; gltf.document.nodes().len()];
    let mut pending: Vec<_> = scene.nodes().collect();
    while let Some(node) = pending.pop() {
        let index = node.index();
        let Some(included) = scene_nodes.get_mut(index) else { continue };
        if *included {
            continue;
        }
        *included = true;
        pending.extend(node.children());
    }
    let loaded = LoadedGltfModel::load_from_bytes(bytes, reference)
        .map_err(|e| format!("Failed loading Stage prop sdf_mesh '{}': {}", reference, e))?;
    let tex = loaded
        .textures
        .first()
        .map(|t| (t.width, t.height, t.rgba.clone()));
    let (world, _) = crate::gltf_model::compute_rest_world_transforms(&loaded.nodes);
    let mut mesh = MeshData { vertices: Vec::new(), indices: Vec::new() };
    for (node_index, node) in loaded.nodes.iter().enumerate() {
        if !scene_nodes.get(node_index).copied().unwrap_or(false) {
            continue;
        }
        let Some(mesh_index) = node.mesh_idx else { continue };
        let Some(gltf_mesh) = loaded.meshes.get(mesh_index) else { continue };
        let transform = world.get(node_index).copied().unwrap_or(Mat4::IDENTITY);
        let linear = Mat3::from_mat4(transform);
        let normal_transform = if linear.determinant().abs() > 1e-8 {
            linear.inverse().transpose()
        } else {
            Mat3::IDENTITY
        };
        for primitive in &gltf_mesh.primitives {
            let base = mesh.vertices.len() as u32;
            mesh.vertices.extend(primitive.positions.iter().enumerate().map(|(i, pos)| {
                let normal = primitive.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]);
                let normal = (normal_transform * Vec3::from_array(normal)).normalize_or_zero().to_array();
                Vertex {
                    pos: transform.transform_point3(Vec3::from_array(*pos)).to_array(),
                    normal,
                    smooth_normal: normal,
                    uv: primitive.uvs.get(i).copied().unwrap_or([0.0; 2]),
                }
            }));
            mesh.indices.extend(primitive.indices.iter().map(|i| base + *i));
            if mesh.indices.len() / 3 > MAX_SDF_STAGE_TRIANGLES {
                return Err(format!(
                    "Stage prop sdf_mesh '{}' exceeds {} triangle limit",
                    reference, MAX_SDF_STAGE_TRIANGLES
                ));
            }
        }
    }
    if mesh.vertices.is_empty()
        || mesh.indices.is_empty()
        || mesh.indices.len() % 3 != 0
        || mesh.indices.iter().any(|i| *i as usize >= mesh.vertices.len())
    {
        return Err(format!("Stage prop sdf_mesh '{}' contains no valid triangle mesh", reference));
    }
    mesh.compute_welded_smooth_normals();
    Ok((mesh, tex))
}

fn append_prop(
    prop: &PropSpec,
    override_tf: Option<(Vec3, Quat, f32)>,
    ol: [f32; 4],
    project_root: Option<&Path>,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) -> Result<(), String> {
    let (base, rot, raw_scale) = override_tf.unwrap_or_else(|| {
        (
            Vec3::from_array(prop.pos),
            Quat::from_rotation_y(prop.yaw.to_radians()),
            prop.scale,
        )
    });
    let s = raw_scale.max(0.2);
    let tf = |local_pos: Vec3, size: Vec3| -> Mat4 {
        Mat4::from_scale_rotation_translation(size * s, rot, base + rot * (local_pos * s))
    };

    if let Some(reference) = prop.kind.strip_prefix("sdf_mesh:") {
        let mut tex_hasher = DefaultHasher::new();
        0x5D5F_7E81u64.hash(&mut tex_hasher);
        reference.hash(&mut tex_hasher);
        let tex_key = tex_hasher.finish();

        let key = if let Ok(id) = reference.parse::<u64>() {
            id
        } else {
            let mut path_hasher = DefaultHasher::new();
            reference.hash(&mut path_hasher);
            let key = path_hasher.finish();
            if !renderer.has_mesh(key) {
                let path = crate::scene_assets::resolve_isolated_file(
                    project_root, reference, "Stage prop", "sdf_mesh",
                )?;
                if !path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("glb")) {
                    return Err(format!("Stage prop sdf_mesh '{}' must reference a .glb file", reference));
                }
                let bytes = std::fs::read(&path)
                    .map_err(|e| format!("Failed reading Stage prop sdf_mesh '{}': {}", reference, e))?;
                let (mesh, tex_opt) = load_static_glb_prop_mesh(&bytes, reference)?;
                if let Some((tw, th, rgba)) = tex_opt {
                    renderer.upload_rgba_texture(tex_key, tw, th, &rgba);
                }
                renderer.upload_mesh(key, &mesh);
            }
            key
        };
        let bound_tex = renderer.has_texture(tex_key).then_some(tex_key);
        let default_tint = if bound_tex.is_some() { [1.0, 1.0, 1.0, 1.0] } else { [0.72, 0.72, 0.76, 1.0] };
        let color = prop.color.as_deref().map(|c| parse_hex_rgba(c, default_tint)).unwrap_or(default_tint);
        let shadow_col = if bound_tex.is_some() && prop.color.is_none() {
            [0.82, 0.80, 0.84, 1.0]
        } else {
            color
        };
        out.push(DrawItem {
            mesh_key: key,
            model: tf(Vec3::ZERO, Vec3::ONE),
            base_color: color,
            shadow_color: shadow_col,
            outline_color: ol,
            kind: if bound_tex.is_some() { DrawKind::MToon } else { DrawKind::Toon },
            texture_key: bound_tex,
            ..Default::default()
        });
        return Ok(());
    }
    match prop.kind.trim().to_ascii_lowercase().as_str() {
        "park_bench" | "bench" => {
            let seat_h = prop.seat_height.unwrap_or(0.28);
            let wood = prop
                .color
                .as_deref()
                .map(|c| parse_hex_rgba(c, [0.68, 0.47, 0.31, 1.0]))
                .unwrap_or([0.68, 0.47, 0.31, 1.0]);
            let iron = [0.22, 0.24, 0.27, 1.0];
            // Seat plank
            out.push(prop_box(tf(Vec3::new(0.0, seat_h, 0.0), Vec3::new(1.18, 0.055, 0.40)), wood, ol));
            // Backrest planks
            out.push(prop_box(tf(Vec3::new(0.0, seat_h + 0.24, -0.18), Vec3::new(1.18, 0.14, 0.045)), wood, ol));
            out.push(prop_box(tf(Vec3::new(0.0, seat_h + 0.42, -0.20), Vec3::new(1.18, 0.13, 0.045)), wood, ol));
            // Cast-iron legs & backrest supports
            for sx in [-0.48f32, 0.48f32] {
                out.push(prop_box(tf(Vec3::new(sx, seat_h * 0.5, 0.14), Vec3::new(0.05, seat_h, 0.05)), iron, ol));
                out.push(prop_box(tf(Vec3::new(sx, seat_h * 0.5, -0.14), Vec3::new(0.05, seat_h, 0.05)), iron, ol));
                out.push(prop_box(tf(Vec3::new(sx, seat_h + 0.26, -0.18), Vec3::new(0.045, 0.48, 0.045)), iron, ol));
            }
            // Contact shadow under bench
            out.push(DrawItem {
                mesh_key: MESH_GROUND_QUAD,
                model: Mat4::from_scale_rotation_translation(Vec3::new(1.4 * s, 1.0, 0.65 * s), rot, Vec3::new(base.x, 0.003, base.z)),
                base_color: [0.12, 0.10, 0.14, 0.35],
                shadow_color: [0.12, 0.10, 0.14, 0.35],
                outline_color: [0.0; 4],
                outline_width: 0.0,
                rim_strength: 0.0,
                fog_strength: 0.0,
                texture_key: None,
                kind: DrawKind::ContactShadow,
                ..Default::default()
            });
        }
        "table" => {
            let h = prop.seat_height.unwrap_or(0.58);
            let wood = prop
                .color
                .as_deref()
                .map(|c| parse_hex_rgba(c, [0.72, 0.52, 0.35, 1.0]))
                .unwrap_or([0.72, 0.52, 0.35, 1.0]);
            out.push(prop_box(tf(Vec3::new(0.0, h, 0.0), Vec3::new(1.0, 0.06, 0.65)), wood, ol));
            for (sx, sz) in [(-0.42, -0.25), (0.42, -0.25), (-0.42, 0.25), (0.42, 0.25)] {
                out.push(prop_box(tf(Vec3::new(sx, h * 0.5, sz), Vec3::new(0.055, h, 0.055)), wood, ol));
            }
        }
        "tree" => {
            let trunk = [0.46, 0.32, 0.22, 1.0];
            let leaf = prop
                .color
                .as_deref()
                .map(|c| parse_hex_rgba(c, [0.40, 0.64, 0.38, 1.0]))
                .unwrap_or([0.40, 0.64, 0.38, 1.0]);
            out.push(prop_box(tf(Vec3::new(0.0, 0.65, 0.0), Vec3::new(0.22, 1.3, 0.22)), trunk, ol));
            for (lp, r) in [
                (Vec3::new(0.0, 1.55, 0.0), 0.62),
                (Vec3::new(-0.38, 1.38, 0.12), 0.45),
                (Vec3::new(0.38, 1.40, -0.10), 0.46),
                (Vec3::new(0.0, 1.92, -0.05), 0.44),
            ] {
                out.push(prop_sphere(tf(lp, Vec3::splat(r)), leaf, ol));
            }
        }
        "lamp" | "street_lamp" => {
            let iron = [0.22, 0.24, 0.27, 1.0];
            let glow = [0.99, 0.91, 0.66, 1.0];
            out.push(prop_box(tf(Vec3::new(0.0, 1.1, 0.0), Vec3::new(0.07, 2.2, 0.07)), iron, ol));
            out.push(prop_sphere(tf(Vec3::new(0.0, 2.26, 0.0), Vec3::splat(0.16)), glow, ol));
        }
        "sphere" | "ball" => {
            let r = prop.seat_height.unwrap_or(0.35).max(0.05);
            let col = prop
                .color
                .as_deref()
                .map(|c| parse_hex_rgba(c, [0.92, 0.42, 0.24, 1.0]))
                .unwrap_or([0.92, 0.42, 0.24, 1.0]);
            out.push(prop_sphere(tf(Vec3::ZERO, Vec3::splat(r)), col, ol));
        }
        _ => {
            // Generic crate / podium / stool
            let h = prop.seat_height.unwrap_or(0.32);
            let col = prop
                .color
                .as_deref()
                .map(|c| parse_hex_rgba(c, [0.68, 0.56, 0.44, 1.0]))
                .unwrap_or([0.68, 0.56, 0.44, 1.0]);
            out.push(prop_box(tf(Vec3::new(0.0, h * 0.5, 0.0), Vec3::new(0.48, h, 0.48)), col, ol));
        }
    }
    Ok(())
}
