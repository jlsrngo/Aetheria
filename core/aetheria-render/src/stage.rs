//! 3D Diorama stage props (park bench, table, tree, street lamp, ground) +
//! 2.5D Ghibli watercolor parallax backdrop cards.

use crate::camera::Camera3D;
use crate::catalog_meta::{CatalogMeta, StageMetaEntry};
use crate::character::{MESH_GROUND_QUAD, MESH_QUAD_25D};
use crate::renderer::{DrawItem, DrawKind, RigRenderer, TextureColorSpace};
use crate::schema::{derive_cel_shadow, parse_hex_rgba, PropSpec, StageSpec};
use crate::{
    gltf_model::LoadedGltfModel,
    mesh::{MeshData, Vertex},
};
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

/// Validates `StageSpec.preset` against `assets/catalog_meta.json` (fails loudly with `[CHECK]`).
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
            let mut r = if is_sunset {
                0.70 + 0.26 * v
            } else {
                0.62 + 0.30 * v
            };
            let mut g = if is_sunset {
                0.84 + 0.08 * v
            } else {
                0.82 + 0.14 * v
            };
            let mut b = if is_sunset {
                0.96 - 0.12 * v
            } else {
                0.97 - 0.05 * v
            };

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

struct StageGlbPrimBundle {
    mesh: MeshData,
    albedo: Option<(u32, u32, Vec<u8>)>,
    normal: Option<(u32, u32, Vec<u8>)>,
    orm: Option<(u32, u32, Vec<u8>)>,
    emissive: Option<(u32, u32, Vec<u8>)>,
    base_color: [f32; 4],
    normal_scale: f32,
    ao_strength: f32,
    roughness_factor: f32,
    metallic_factor: f32,
    has_explicit_pbr_factors: bool,
    emissive_factor: [f32; 3],
    double_sided: bool,
    alpha_cutoff: Option<f32>,
    alpha_blend: bool,
}

fn transform_glb_primitive(
    primitive: &crate::gltf_model::GltfPrimitive,
    transform: Mat4,
    normal_transform: Mat3,
    linear: Mat3,
) -> MeshData {
    let flip_handedness = if linear.determinant() < 0.0 { -1.0 } else { 1.0 };
    let vertices: Vec<Vertex> = primitive
        .positions
        .iter()
        .enumerate()
        .map(|(i, pos)| {
            let n_in = primitive.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]);
            let n_vec = (normal_transform * Vec3::from_array(n_in)).normalize_or_zero();
            let normal = if n_vec.length_squared() > 1e-6 {
                n_vec
            } else {
                Vec3::Y
            };
            let t_in = primitive
                .tangents
                .get(i)
                .copied()
                .unwrap_or([1.0, 0.0, 0.0, 1.0]);
            // Tangents transform with linear matrix M (NOT inverse-transpose normal_transform),
            // then orthogonalize against the transformed normal.
            let t_world = linear * Vec3::new(t_in[0], t_in[1], t_in[2]);
            let t_orth = (t_world - normal * t_world.dot(normal)).normalize_or_zero();
            let tangent = if t_orth.length_squared() > 1e-6 {
                [t_orth.x, t_orth.y, t_orth.z, t_in[3] * flip_handedness]
            } else {
                [1.0, 0.0, 0.0, 1.0]
            };
            let n_arr = normal.to_array();
            Vertex {
                pos: transform.transform_point3(Vec3::from_array(*pos)).to_array(),
                normal: n_arr,
                smooth_normal: n_arr,
                uv: primitive.uvs.get(i).copied().unwrap_or([0.0; 2]),
                tangent,
            }
        })
        .collect();
    MeshData {
        vertices,
        indices: primitive.indices.clone(),
    }
}

fn load_static_glb_prop_bundles(
    bytes: &[u8],
    reference: &str,
) -> Result<Vec<StageGlbPrimBundle>, String> {
    if bytes.get(..4) != Some(&b"glTF"[..]) {
        return Err(format!(
            "Stage prop sdf_mesh '{}' is not a binary GLB file",
            reference
        ));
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
        let Some(included) = scene_nodes.get_mut(index) else {
            continue;
        };
        if *included {
            continue;
        }
        *included = true;
        pending.extend(node.children());
    }
    let loaded = LoadedGltfModel::load_from_bytes(bytes, reference)
        .map_err(|e| format!("Failed loading Stage prop sdf_mesh '{}': {}", reference, e))?;
    let (world, _) = crate::gltf_model::compute_rest_world_transforms(&loaded.nodes);
    let mut total_tris = 0usize;
    let mut bundles = Vec::new();

    for (node_index, node) in loaded.nodes.iter().enumerate() {
        if !scene_nodes.get(node_index).copied().unwrap_or(false) {
            continue;
        }
        let Some(mesh_index) = node.mesh_idx else {
            continue;
        };
        let Some(gltf_mesh) = loaded.meshes.get(mesh_index) else {
            continue;
        };
        let transform = world.get(node_index).copied().unwrap_or(Mat4::IDENTITY);
        let linear = Mat3::from_mat4(transform);
        let normal_transform = if linear.determinant().abs() > 1e-8 {
            linear.inverse().transpose()
        } else {
            Mat3::IDENTITY
        };
        for primitive in &gltf_mesh.primitives {
            let mut prim_mesh = transform_glb_primitive(primitive, transform, normal_transform, linear);
            if prim_mesh.vertices.is_empty()
                || prim_mesh.indices.is_empty()
                || prim_mesh.indices.len() % 3 != 0
                || prim_mesh
                    .indices
                    .iter()
                    .any(|i| *i as usize >= prim_mesh.vertices.len())
            {
                continue;
            }
            total_tris += prim_mesh.indices.len() / 3;
            if total_tris > MAX_SDF_STAGE_TRIANGLES {
                return Err(format!(
                    "Stage prop sdf_mesh '{}' exceeds {} triangle limit",
                    reference, MAX_SDF_STAGE_TRIANGLES
                ));
            }
            prim_mesh.compute_welded_smooth_normals();
            let albedo = primitive
                .texture_idx
                .and_then(|ti| loaded.textures.get(ti))
                .map(|t| (t.width, t.height, t.rgba.clone()));
            let normal = primitive
                .normal_texture_idx
                .and_then(|ti| loaded.textures.get(ti))
                .map(|t| (t.width, t.height, t.rgba.clone()));
            let emissive = primitive
                .emissive_texture_idx
                .and_then(|ti| loaded.textures.get(ti))
                .map(|t| (t.width, t.height, t.rgba.clone()));
            let orm = match (
                primitive.metallic_roughness_texture_idx,
                primitive.occlusion_texture_idx,
            ) {
                (Some(mri), None) => loaded
                    .textures
                    .get(mri)
                    .map(|t| (t.width, t.height, t.rgba.clone())),
                (mr_opt, occ_opt) if mr_opt.is_some() || occ_opt.is_some() => {
                    let mr_tex = mr_opt.and_then(|ti| loaded.textures.get(ti));
                    let occ_tex = occ_opt.and_then(|ti| loaded.textures.get(ti));
                    let (w, h) = mr_tex
                        .or(occ_tex)
                        .map(|t| (t.width.max(1), t.height.max(1)))
                        .unwrap_or((1, 1));
                    let mut packed = vec![0u8; (w * h * 4) as usize];
                    let rf = primitive.roughness_factor.clamp(0.0, 1.0);
                    let mf = if mr_opt.is_none() && !primitive.has_explicit_metallic_factor {
                        0.0
                    } else {
                        primitive.metallic_factor.clamp(0.0, 1.0)
                    };
                    let def_r = (rf * 255.0).round() as u8;
                    let def_m = (mf * 255.0).round() as u8;
                    for y in 0..h {
                        for x in 0..w {
                            let dst = ((y * w + x) * 4) as usize;
                            let ao = occ_tex
                                .map(|t| {
                                    let sx = (x * t.width.max(1) / w).min(t.width - 1);
                                    let sy = (y * t.height.max(1) / h).min(t.height - 1);
                                    t.rgba[((sy * t.width + sx) * 4) as usize]
                                })
                                .unwrap_or(255);
                            let (rg, mt) = mr_tex
                                .map(|t| {
                                    let sx = (x * t.width.max(1) / w).min(t.width - 1);
                                    let sy = (y * t.height.max(1) / h).min(t.height - 1);
                                    let b = ((sy * t.width + sx) * 4) as usize;
                                    (
                                        ((t.rgba[b + 1] as f32 * rf).round()).clamp(0.0, 255.0) as u8,
                                        ((t.rgba[b + 2] as f32 * mf).round()).clamp(0.0, 255.0) as u8,
                                    )
                                })
                                .unwrap_or((def_r, def_m));
                            packed[dst] = ao;
                            packed[dst + 1] = rg;
                            packed[dst + 2] = mt;
                            packed[dst + 3] = 255;
                        }
                    }
                    Some((w, h, packed))
                }
                _ => None,
            };
            bundles.push(StageGlbPrimBundle {
                mesh: prim_mesh,
                albedo,
                normal,
                orm,
                emissive,
                base_color: primitive.base_color,
                normal_scale: primitive.normal_scale,
                ao_strength: primitive.occlusion_strength,
                roughness_factor: primitive.roughness_factor,
                metallic_factor: primitive.metallic_factor,
                has_explicit_pbr_factors: primitive.has_explicit_pbr_factors,
                emissive_factor: primitive.emissive_factor,
                double_sided: primitive.double_sided,
                alpha_cutoff: primitive.alpha_cutout.then_some(primitive.alpha_cutoff),
                alpha_blend: primitive.alpha_blend,
            });
        }
    }
    if bundles.is_empty() {
        return Err(format!(
            "Stage prop sdf_mesh '{}' contains no valid triangle mesh",
            reference
        ));
    }
    Ok(bundles)
}

/// Parses a static binary glTF (`.glb`) file into a merged world-space `MeshData` + optional base-color RGBA texture.
pub fn load_static_glb_prop_mesh(
    bytes: &[u8],
    reference: &str,
) -> Result<(MeshData, Option<(u32, u32, Vec<u8>)>), String> {
    let bundles = load_static_glb_prop_bundles(bytes, reference)?;
    let mut tex = None;
    let mut mesh = MeshData {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    for b in bundles {
        if tex.is_none() {
            tex = b.albedo;
        }
        let base = mesh.vertices.len() as u32;
        mesh.vertices.extend(b.mesh.vertices);
        mesh.indices.extend(b.mesh.indices.into_iter().map(|i| base + i));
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
    if let Some(ref gen) = prop.generator {
        return crate::parametric::scene_desc::emit_parametric_prop_draw_items(
            prop, gen, base, rot, raw_scale, ol, renderer, out,
        );
    }
    let tf = |local_pos: Vec3, size: Vec3| -> Mat4 {
        Mat4::from_scale_rotation_translation(size * s, rot, base + rot * (local_pos * s))
    };

    if let Some(reference) = prop.kind.strip_prefix("sdf_mesh:") {
        if let Ok(key) = reference.parse::<u64>() {
            let default_tint = [0.72, 0.72, 0.76, 1.0];
            let color = prop
                .color
                .as_deref()
                .map(|c| parse_hex_rgba(c, default_tint))
                .unwrap_or(default_tint);
            out.push(DrawItem {
                mesh_key: key,
                model: tf(Vec3::ZERO, Vec3::ONE),
                base_color: color,
                shadow_color: color,
                outline_color: ol,
                kind: DrawKind::Toon,
                ..Default::default()
            });
            return Ok(());
        }

        let path = crate::scene_assets::resolve_isolated_file(
            project_root,
            reference,
            "Stage prop",
            "sdf_mesh",
        )?;
        if !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("glb"))
        {
            return Err(format!(
                "Stage prop sdf_mesh '{}' must reference a .glb file",
                reference
            ));
        }
        let bytes = std::fs::read(&path).map_err(|e| {
            format!("Failed reading Stage prop sdf_mesh '{}': {}", reference, e)
        })?;
        let bundles = load_static_glb_prop_bundles(&bytes, reference)?;
        let mut base_hasher = DefaultHasher::new();
        0x5D5F_7E81u64.hash(&mut base_hasher);
        reference.hash(&mut base_hasher);
        let base_key = base_hasher.finish();

        for (pi, b) in bundles.iter().enumerate() {
            let salt = (pi as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mkey = base_key ^ salt;
            let akey = b.albedo.as_ref().map(|_| base_key ^ salt ^ 0xA1B0);
            let nkey = b.normal.as_ref().map(|_| base_key ^ salt ^ 0xA1B1);
            let okey = b.orm.as_ref().map(|_| base_key ^ salt ^ 0xA1B2);
            let ekey = b.emissive.as_ref().map(|_| base_key ^ salt ^ 0xA1B3);
            if !renderer.has_mesh(mkey) {
                renderer.upload_mesh(mkey, &b.mesh);
            }
            if let (Some(k), Some((tw, th, rgba))) = (akey, b.albedo.as_ref()) {
                if !renderer.has_texture(k) {
                    renderer.upload_rgba_texture_with_space(k, *tw, *th, rgba, TextureColorSpace::Srgb);
                }
            }
            if let (Some(k), Some((tw, th, rgba))) = (nkey, b.normal.as_ref()) {
                if !renderer.has_texture(k) {
                    renderer.upload_rgba_texture_with_space(k, *tw, *th, rgba, TextureColorSpace::Normal);
                }
            }
            if let (Some(k), Some((tw, th, rgba))) = (okey, b.orm.as_ref()) {
                if !renderer.has_texture(k) {
                    renderer.upload_rgba_texture_with_space(k, *tw, *th, rgba, TextureColorSpace::Linear);
                }
            }
            if let (Some(k), Some((tw, th, rgba))) = (ekey, b.emissive.as_ref()) {
                if !renderer.has_texture(k) {
                    renderer.upload_rgba_texture_with_space(k, *tw, *th, rgba, TextureColorSpace::Srgb);
                }
            }
            let color = prop
                .color
                .as_deref()
                .map(|c| parse_hex_rgba(c, b.base_color))
                .unwrap_or(b.base_color);
            let shadow_col = if akey.is_some() && prop.color.is_none() {
                [0.82, 0.80, 0.84, 1.0]
            } else {
                derive_cel_shadow(color)
            };
            out.push(DrawItem {
                mesh_key: mkey,
                model: tf(Vec3::ZERO, Vec3::ONE),
                base_color: color,
                shadow_color: shadow_col,
                outline_color: ol,
                kind: if akey.is_some() {
                    if b.double_sided || b.alpha_cutoff.is_some() {
                        DrawKind::MToonNoOutline
                    } else {
                        DrawKind::MToon
                    }
                } else if b.double_sided {
                    DrawKind::ToonNoOutline
                } else {
                    DrawKind::Toon
                },
                texture_key: akey,
                normal_texture_key: nkey,
                orm_texture_key: okey,
                emissive_texture_key: ekey,
                normal_scale: b.normal_scale,
                ao_strength: b.ao_strength,
                alpha_cutoff: b.alpha_cutoff.unwrap_or(-1.0),
                double_sided: b.double_sided,
                alpha_blend: b.alpha_blend,
                pbr_factors: [
                    b.roughness_factor,
                    b.metallic_factor,
                    if b.alpha_blend { 1.0 } else { 0.0 },
                    if okey.is_none() && b.has_explicit_pbr_factors {
                        1.0
                    } else {
                        0.0
                    },
                ],
                emissive_factor: if ekey.is_some() && !b.emissive_factor.iter().any(|&v| v > 1e-4) {
                    [1.0, 1.0, 1.0]
                } else {
                    b.emissive_factor
                },
                ..Default::default()
            });
        }
        return Ok(());
    }
    crate::world_catalog::emit_data_prop(prop, base, rot, s, ol, project_root, renderer, out)
}
