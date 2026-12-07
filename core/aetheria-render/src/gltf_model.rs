//! Pure-Rust glTF 2.0 / `.glb` / `.vrm` anime character loader (meshes, UV textures,
//! 4-bone skinning weights, morph BlendShapes, animations, VRM/Mixamo humanoid map).

use crate::skeleton::BoneId;
use crate::vrm_extensions::{
    find_vrm_eye_nodes, parse_mtoon_material_params, parse_vrm_expressions, MToonMaterialParams,
    VrmExpression,
};
use crate::vrm_spring::{parse_vrm_spring_chains, VrmSpringChain};
use glam::{Mat4, Quat, Vec3};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct GltfTexture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct GltfMorphTarget {
    pub name: String,
    pub pos_deltas: Vec<[f32; 3]>,
}

#[derive(Debug, Clone)]
pub struct GltfPrimitive {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub tangents: Vec<[f32; 4]>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub morph_targets: Vec<GltfMorphTarget>,
    pub base_color: [f32; 4],
    pub texture_idx: Option<usize>,
    pub normal_texture_idx: Option<usize>,
    pub normal_scale: f32,
    pub metallic_roughness_texture_idx: Option<usize>,
    pub occlusion_texture_idx: Option<usize>,
    pub occlusion_strength: f32,
    pub emissive_texture_idx: Option<usize>,
    pub metallic_factor: f32,
    pub roughness_factor: f32,
    pub has_explicit_pbr_factors: bool,
    pub has_explicit_metallic_factor: bool,
    pub double_sided: bool,
    pub alpha_cutout: bool,
    pub alpha_cutoff: f32,
    pub alpha_blend: bool,
    pub height_texture_idx: Option<usize>,
    pub height_scale: f32,
    pub opacity_texture_idx: Option<usize>,
    pub surface_mode: u8,
    pub surface_mode_explicit: bool,
    pub material_name: String,
    pub material_idx: Option<usize>,
    /// Authored VRM MToon outline width in world meters (`Some(0.0)` = disabled, `None` = non-VRM default).
    pub mtoon_outline_width: Option<f32>,
    pub mtoon: MToonMaterialParams,
    pub mtoon_matcap_tint: Option<[f32; 3]>,
    pub emissive_factor: [f32; 3],
}

#[derive(Debug, Clone)]
pub struct GltfMesh {
    pub primitives: Vec<GltfPrimitive>,
}

#[derive(Debug, Clone)]
pub struct GltfNode {
    pub name: String,
    pub parent: Option<usize>,
    pub rest_t: Vec3,
    pub rest_r: Quat,
    pub rest_s: Vec3,
    pub mesh_idx: Option<usize>,
    pub skin_idx: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct GltfSkin {
    pub joints: Vec<usize>,
    pub inverse_bind_matrices: Vec<Mat4>,
}

#[derive(Debug, Clone)]
pub enum GltfChannelValues {
    Translations(Vec<Vec3>),
    Rotations(Vec<Quat>),
    Scales(Vec<Vec3>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GltfInterpolation {
    Linear,
    Step,
    CubicSpline,
}

impl Default for GltfInterpolation {
    fn default() -> Self {
        Self::Linear
    }
}

#[derive(Debug, Clone)]
pub struct GltfAnimChannel {
    pub node_idx: usize,
    pub times: Vec<f32>,
    pub interpolation: GltfInterpolation,
    pub values: GltfChannelValues,
}

#[derive(Debug, Clone)]
pub struct GltfAnimClip {
    pub name: String,
    pub duration: f32,
    pub channels: Vec<GltfAnimChannel>,
}

#[derive(Debug, Clone)]
pub struct LoadedGltfModel {
    pub cache_id: String,
    pub nodes: Vec<GltfNode>,
    pub meshes: Vec<GltfMesh>,
    pub skins: Vec<GltfSkin>,
    pub textures: Vec<GltfTexture>,
    pub animations: Vec<GltfAnimClip>,
    pub humanoid_map: HashMap<BoneId, usize>,
    pub left_eye_node: Option<usize>,
    pub right_eye_node: Option<usize>,
    pub expressions: Vec<VrmExpression>,
    pub spring_chains: Vec<VrmSpringChain>,
    pub rest_world_rots: Vec<Quat>,
    pub rest_world_pos: Vec<Vec3>,
    pub min_y: f32,
    pub rest_height_m: f32,
    pub rest_hip_height_m: f32,
}

impl LoadedGltfModel {
    pub fn load_from_path(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path)
            .map_err(|e| format!("Failed to read glTF/VRM '{}': {}", path.display(), e))?;
        let raw_json = extract_gltf_json(&bytes);
        let (doc, buffers, images) = gltf::import(path)
            .map_err(|e| format!("Failed to parse glTF/VRM '{}': {}", path.display(), e))?;
        Self::from_imported(
            path.to_string_lossy().to_string(),
            doc,
            buffers,
            images,
            raw_json.as_ref(),
        )
    }

    pub fn load_from_bytes(bytes: &[u8], label: &str) -> Result<Self, String> {
        let raw_json = extract_gltf_json(bytes);
        let (doc, buffers, images) = gltf::import_slice(bytes)
            .map_err(|e| format!("Failed to parse glTF/VRM slice '{}': {}", label, e))?;
        Self::from_imported(label.to_string(), doc, buffers, images, raw_json.as_ref())
    }

    fn from_imported(
        cache_id: String,
        doc: gltf::Document,
        buffers: Vec<gltf::buffer::Data>,
        images: Vec<gltf::image::Data>,
        raw_json: Option<&Value>,
    ) -> Result<Self, String> {
        // 1. Convert decoded glTF images to tightly packed RGBA8
        let textures: Vec<GltfTexture> = images.into_iter().map(convert_gltf_image_rgba).collect();

        // 2. Build node hierarchy + parent pointers
        let mut nodes: Vec<GltfNode> = doc
            .nodes()
            .map(|n| {
                let (t, r, s) = n.transform().decomposed();
                GltfNode {
                    name: n.name().unwrap_or("").to_string(),
                    parent: None,
                    rest_t: Vec3::from_array(t),
                    rest_r: Quat::from_xyzw(r[0], r[1], r[2], r[3]).normalize(),
                    rest_s: Vec3::from_array(s),
                    mesh_idx: n.mesh().map(|m| m.index()),
                    skin_idx: n.skin().map(|sk| sk.index()),
                }
            })
            .collect();
        for n in doc.nodes() {
            let p_idx = n.index();
            for ch in n.children() {
                if let Some(child) = nodes.get_mut(ch.index()) {
                    child.parent = Some(p_idx);
                }
            }
        }

        // 3. Parse meshes, primitives, skinning attributes, and morph target names
        let mut meshes = Vec::with_capacity(doc.meshes().len());
        for mesh in doc.meshes() {
            let target_names = read_mesh_target_names(raw_json, mesh.index());
            let mut prims = Vec::new();
            for prim in mesh.primitives() {
                if prim.mode() != gltf::mesh::Mode::Triangles {
                    continue;
                }
                let reader = prim.reader(|b| buffers.get(b.index()).map(|d| d.0.as_slice()));
                let Some(positions_iter) = reader.read_positions() else {
                    continue;
                };
                let positions: Vec<[f32; 3]> = positions_iter.collect();
                let vcount = positions.len();
                if vcount == 0 {
                    continue;
                }
                let normals: Vec<[f32; 3]> = reader
                    .read_normals()
                    .map(|it| it.collect())
                    .filter(|v: &Vec<[f32; 3]>| v.len() == vcount)
                    .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; vcount]);
                let uvs: Vec<[f32; 2]> = reader
                    .read_tex_coords(0)
                    .map(|tc| tc.into_f32().collect())
                    .filter(|v: &Vec<[f32; 2]>| v.len() == vcount)
                    .unwrap_or_else(|| vec![[0.0, 0.0]; vcount]);
                let raw_tangents: Option<Vec<[f32; 4]>> = reader
                    .read_tangents()
                    .map(|it| it.collect())
                    .filter(|v: &Vec<[f32; 4]>| v.len() == vcount);
                let joints: Vec<[u16; 4]> = reader
                    .read_joints(0)
                    .map(|j| j.into_u16().collect())
                    .filter(|v: &Vec<[u16; 4]>| v.len() == vcount)
                    .unwrap_or_default();
                let weights: Vec<[f32; 4]> = reader
                    .read_weights(0)
                    .map(|w| w.into_f32().collect())
                    .filter(|v: &Vec<[f32; 4]>| v.len() == vcount)
                    .unwrap_or_default();
                let indices: Vec<u32> = reader
                    .read_indices()
                    .map(|i| i.into_u32().collect())
                    .unwrap_or_else(|| (0..vcount as u32).collect());
                let tangents: Vec<[f32; 4]> = raw_tangents.unwrap_or_else(|| {
                    crate::mesh::compute_uv_tangents(&positions, &normals, &uvs, &indices)
                });

                let mut morph_targets = Vec::new();
                for (mi, (pos_it, _, _)) in reader.read_morph_targets().enumerate() {
                    if let Some(it) = pos_it {
                        let deltas: Vec<[f32; 3]> = it.collect();
                        if deltas.len() == vcount {
                            let name = target_names
                                .get(mi)
                                .cloned()
                                .unwrap_or_else(|| format!("morph_{}", mi));
                            morph_targets.push(GltfMorphTarget {
                                name,
                                pos_deltas: deltas,
                            });
                        }
                    }
                }

                let mat = prim.material();
                let pbr = mat.pbr_metallic_roughness();
                // glTF 2.0 `baseColorFactor` is linear; convert RGB to Display sRGB for DrawItem/shaders.
                let linear_to_srgb = |c: f32| -> f32 {
                    let c = c.clamp(0.0, 1.0);
                    if c <= 0.0031308 {
                        c * 12.92
                    } else {
                        1.055 * c.powf(1.0 / 2.4) - 0.055
                    }
                };
                let bcf = pbr.base_color_factor();
                let base_color = [
                    linear_to_srgb(bcf[0]),
                    linear_to_srgb(bcf[1]),
                    linear_to_srgb(bcf[2]),
                    bcf[3].clamp(0.0, 1.0),
                ];
                let texture_idx = pbr
                    .base_color_texture()
                    .map(|info| info.texture().source().index());
                let normal_info = mat.normal_texture();
                let normal_texture_idx = normal_info
                    .as_ref()
                    .map(|info| info.texture().source().index());
                let normal_scale = normal_info.map(|info| info.scale()).unwrap_or(1.0);
                let metallic_roughness_texture_idx = pbr
                    .metallic_roughness_texture()
                    .map(|info| info.texture().source().index());
                let occlusion_info = mat.occlusion_texture();
                let occlusion_texture_idx = occlusion_info
                    .as_ref()
                    .map(|info| info.texture().source().index());
                let occlusion_strength = occlusion_info.map(|info| info.strength()).unwrap_or(1.0);
                let emissive_texture_idx = mat
                    .emissive_texture()
                    .map(|info| info.texture().source().index());
                let metallic_factor = pbr.metallic_factor();
                let roughness_factor = pbr.roughness_factor();
                let pbr_obj = mat
                    .index()
                    .and_then(|mi| raw_json?.pointer(&format!("/materials/{mi}/pbrMetallicRoughness")))
                    .and_then(|v| v.as_object());
                let has_explicit_pbr_factors = pbr_obj.is_some_and(|obj| {
                    obj.contains_key("metallicFactor") || obj.contains_key("roughnessFactor")
                });
                let has_explicit_metallic_factor =
                    pbr_obj.is_some_and(|obj| obj.contains_key("metallicFactor"));
                let alpha_cutout = mat.alpha_mode() == gltf::material::AlphaMode::Mask;
                let alpha_cutoff = if alpha_cutout {
                    mat.alpha_cutoff().unwrap_or(0.5)
                } else {
                    0.0
                };
                let alpha_blend = mat.alpha_mode() == gltf::material::AlphaMode::Blend;
                let material_name = mat.name().unwrap_or("").to_string();
                let material_idx = mat.index();
                let resolve_extra_tex = |key: &str| -> Option<usize> {
                    let j = raw_json?;
                    let mi = material_idx?;
                    let ti = j
                        .pointer(&format!("/materials/{mi}/extras/aetheria/{key}"))?
                        .as_u64()? as usize;
                    j.pointer(&format!("/textures/{ti}/source"))
                        .and_then(Value::as_u64)
                        .map(|s| s as usize)
                        .or_else(|| (ti < textures.len()).then_some(ti))
                };
                let height_texture_idx = resolve_extra_tex("heightTextureIndex");
                let height_scale = material_idx
                    .and_then(|mi| {
                        raw_json?
                            .pointer(&format!("/materials/{mi}/extras/aetheria/heightScale"))?
                            .as_f64()
                    })
                    .map(|v| (v as f32).clamp(0.0, 0.03))
                    .unwrap_or(0.015);
                let opacity_texture_idx = resolve_extra_tex("opacityTextureIndex");
                let explicit_surface_mode = material_idx
                    .and_then(|mi| {
                        raw_json?
                            .pointer(&format!("/materials/{mi}/extras/aetheria/surfaceMode"))?
                            .as_str()
                    })
                    .map(|s| match s {
                        "face_sdf" => 1u8,
                        "anisotropic_strand" => 2u8,
                        _ => 0u8,
                    });
                let surface_mode_explicit = explicit_surface_mode.is_some();
                let surface_mode = explicit_surface_mode.unwrap_or(0);
                let mtoon = raw_json
                    .map(|j| parse_mtoon_material_params(j, material_idx, &material_name))
                    .unwrap_or_default();
                let mtoon_outline_width = mtoon.outline_width;
                let mtoon_matcap_tint = mtoon
                    .matcap_tex_idx
                    .and_then(|ti| textures.get(ti))
                    .and_then(sample_matcap_highlight_tint);
                let emissive_factor = mat.emissive_factor();

                prims.push(GltfPrimitive {
                    positions,
                    normals,
                    uvs,
                    tangents,
                    joints,
                    weights,
                    indices,
                    morph_targets,
                    base_color,
                    texture_idx,
                    normal_texture_idx,
                    normal_scale,
                    metallic_roughness_texture_idx,
                    occlusion_texture_idx,
                    occlusion_strength,
                    emissive_texture_idx,
                    metallic_factor,
                    roughness_factor,
                    has_explicit_pbr_factors,
                    has_explicit_metallic_factor,
                    double_sided: mat.double_sided(),
                    alpha_cutout,
                    alpha_cutoff,
                    alpha_blend,
                    height_texture_idx,
                    height_scale,
                    opacity_texture_idx,
                    surface_mode,
                    surface_mode_explicit,
                    material_name,
                    material_idx,
                    mtoon_outline_width,
                    mtoon,
                    mtoon_matcap_tint,
                    emissive_factor,
                });
            }
            meshes.push(GltfMesh { primitives: prims });
        }

        // 4. Parse skins & inverse bind matrices
        let mut skins = Vec::with_capacity(doc.skins().len());
        for skin in doc.skins() {
            let joints: Vec<usize> = skin.joints().map(|j| j.index()).collect();
            let reader = skin.reader(|b| buffers.get(b.index()).map(|d| d.0.as_slice()));
            let ibms: Vec<Mat4> = reader
                .read_inverse_bind_matrices()
                .map(|it| it.map(|m| Mat4::from_cols_array_2d(&m)).collect())
                .unwrap_or_else(|| vec![Mat4::IDENTITY; joints.len()]);
            skins.push(GltfSkin {
                joints,
                inverse_bind_matrices: ibms,
            });
        }

        // 5. Parse embedded animations (translation, rotation, scale)
        let mut animations = Vec::new();
        for (ai, anim) in doc.animations().enumerate() {
            let mut channels = Vec::new();
            let mut duration = 0.0f32;
            for ch in anim.channels() {
                let reader = ch.reader(|b| buffers.get(b.index()).map(|d| d.0.as_slice()));
                let Some(times) = reader.read_inputs().map(|it| it.collect::<Vec<f32>>()) else {
                    continue;
                };
                if let Some(&last_t) = times.last() {
                    duration = duration.max(last_t);
                }
                let values = match reader.read_outputs() {
                    Some(gltf::animation::util::ReadOutputs::Translations(it)) => {
                        GltfChannelValues::Translations(it.map(Vec3::from_array).collect())
                    }
                    Some(gltf::animation::util::ReadOutputs::Rotations(rot)) => {
                        GltfChannelValues::Rotations(
                            rot.into_f32()
                                .map(|q| Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize())
                                .collect(),
                        )
                    }
                    Some(gltf::animation::util::ReadOutputs::Scales(it)) => {
                        GltfChannelValues::Scales(it.map(Vec3::from_array).collect())
                    }
                    _ => continue,
                };
                let interpolation = match ch.sampler().interpolation() {
                    gltf::animation::Interpolation::Step => GltfInterpolation::Step,
                    gltf::animation::Interpolation::CubicSpline => GltfInterpolation::CubicSpline,
                    gltf::animation::Interpolation::Linear => GltfInterpolation::Linear,
                };
                channels.push(GltfAnimChannel {
                    node_idx: ch.target().node().index(),
                    times,
                    interpolation,
                    values,
                });
            }
            if !channels.is_empty() {
                animations.push(GltfAnimClip {
                    name: anim
                        .name()
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("anim_{}", ai)),
                    duration: duration.max(0.01),
                    channels,
                });
            }
        }

        // 6. Map humanoid bones, eye nodes, VRMC_vrm expressions, + VRM SpringBone secondary chains
        let humanoid_map = build_humanoid_bone_map(&nodes, raw_json);
        let (left_eye_node, right_eye_node) = find_vrm_eye_nodes(&nodes, raw_json);
        let expressions = parse_vrm_expressions(raw_json);
        let spring_chains = parse_vrm_spring_chains(&nodes, raw_json);

        // 7. Compute rest-pose world matrices, world rotations, world positions, and hip-height bounds
        let (rest_mats, rest_world_rots) = compute_rest_world_transforms(&nodes);
        let rest_world_pos: Vec<Vec3> = rest_mats.iter().map(|m| m.w_axis.truncate()).collect();
        let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
        for (ni, node) in nodes.iter().enumerate() {
            if let Some(mi) = node.mesh_idx {
                if let Some(m) = meshes.get(mi) {
                    let wm = rest_mats[ni];
                    for p in &m.primitives {
                        for &pos in &p.positions {
                            let wp = wm.transform_point3(Vec3::from_array(pos));
                            min_y = min_y.min(wp.y);
                            max_y = max_y.max(wp.y);
                        }
                    }
                }
            }
        }
        if !min_y.is_finite() || !max_y.is_finite() {
            for s in &skins {
                for &ji in &s.joints {
                    if let Some(wp) = rest_world_pos.get(ji) {
                        min_y = min_y.min(wp.y);
                        max_y = max_y.max(wp.y);
                    }
                }
            }
        }
        if !min_y.is_finite() || !max_y.is_finite() {
            min_y = 0.0;
            max_y = 1.65;
        }
        let rest_height_m = (max_y - min_y).max(0.1);
        let rest_hip_height_m = humanoid_map
            .get(&BoneId::Pelvis)
            .and_then(|&pel_ni| rest_world_pos.get(pel_ni))
            .map(|wp| (wp.y - min_y).max(0.05))
            .unwrap_or_else(|| (rest_height_m * 0.52).max(0.05));

        Ok(Self {
            cache_id,
            nodes,
            meshes,
            skins,
            textures,
            animations,
            humanoid_map,
            left_eye_node,
            right_eye_node,
            expressions,
            spring_chains,
            rest_world_rots,
            rest_world_pos,
            min_y,
            rest_height_m,
            rest_hip_height_m,
        })
    }

    /// Finds an embedded animation clip by exact/case-insensitive or substring match.
    pub fn find_animation(&self, query: &str) -> Option<&GltfAnimClip> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return None;
        }
        self.animations
            .iter()
            .find(|a| a.name.to_ascii_lowercase() == q)
            .or_else(|| {
                self.animations
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().contains(&q))
            })
    }
}

fn extract_gltf_json(bytes: &[u8]) -> Option<Value> {
    if bytes.len() >= 20 && &bytes[0..4] == b"glTF" {
        let json_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
        if &bytes[16..20] == b"JSON" && 20 + json_len <= bytes.len() {
            return serde_json::from_slice(&bytes[20..20 + json_len]).ok();
        }
        None
    } else {
        serde_json::from_slice(bytes).ok()
    }
}

fn read_mesh_target_names(raw_json: Option<&Value>, mesh_idx: usize) -> Vec<String> {
    raw_json
        .and_then(|v| {
            v.get("meshes")?
                .get(mesh_idx)?
                .get("extras")?
                .get("targetNames")?
                .as_array()
        })
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn convert_gltf_image_rgba(img: gltf::image::Data) -> GltfTexture {
    let px_count = (img.width as usize) * (img.height as usize);
    let rgba = match img.format {
        gltf::image::Format::R8G8B8A8 => img.pixels,
        gltf::image::Format::R8G8B8 => {
            let mut out = Vec::with_capacity(px_count * 4);
            for c in img.pixels.chunks_exact(3) {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        gltf::image::Format::R8 => {
            let mut out = Vec::with_capacity(px_count * 4);
            for &g in &img.pixels {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        gltf::image::Format::R8G8 => {
            let mut out = Vec::with_capacity(px_count * 4);
            for c in img.pixels.chunks_exact(2) {
                out.extend_from_slice(&[c[0], c[0], c[0], c[1]]);
            }
            out
        }
        _ => vec![255u8; px_count.max(1) * 4],
    };
    GltfTexture {
        width: img.width.max(1),
        height: img.height.max(1),
        rgba,
    }
}

fn map_vrm_bone_name(name: &str) -> Option<BoneId> {
    match name.trim().to_ascii_lowercase().as_str() {
        "hips" | "pelvis" => Some(BoneId::Pelvis),
        "spine" => Some(BoneId::SpineLower),
        "chest" | "upperchest" | "spine1" | "spine2" => Some(BoneId::SpineUpper),
        "neck" => Some(BoneId::Neck),
        "head" => Some(BoneId::Head),
        "leftshoulder" => Some(BoneId::ClavicleL),
        "leftupperarm" | "leftarm" => Some(BoneId::UpperArmL),
        "leftlowerarm" | "leftforearm" => Some(BoneId::ForeArmL),
        "lefthand" => Some(BoneId::HandL),
        "rightshoulder" => Some(BoneId::ClavicleR),
        "rightupperarm" | "rightarm" => Some(BoneId::UpperArmR),
        "rightlowerarm" | "rightforearm" => Some(BoneId::ForeArmR),
        "righthand" => Some(BoneId::HandR),
        "leftupperleg" | "leftupleg" | "leftthigh" => Some(BoneId::ThighL),
        "leftlowerleg" | "leftleg" | "leftshin" => Some(BoneId::ShinL),
        "leftfoot" => Some(BoneId::FootL),
        "rightupperleg" | "rightupleg" | "rightthigh" => Some(BoneId::ThighR),
        "rightlowerleg" | "rightleg" | "rightshin" => Some(BoneId::ShinR),
        "rightfoot" => Some(BoneId::FootR),
        _ => None,
    }
}

fn normalize_rigify_or_generic_bone(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    let stripped = lower
        .trim_start_matches("mixamorig:")
        .trim_start_matches("def-")
        .trim_start_matches("def_")
        .replace("j_bip_c_", "")
        .replace("j_bip_l_", "left")
        .replace("j_bip_r_", "right");
    // Move Blender `.l`/`.r` or `_l`/`_r` side suffix to `left`/`right` prefix
    let side_prefixed = if let Some(base) = stripped
        .strip_suffix(".l")
        .or_else(|| stripped.strip_suffix("_l"))
    {
        format!("left{}", base)
    } else if let Some(base) = stripped
        .strip_suffix(".r")
        .or_else(|| stripped.strip_suffix("_r"))
    {
        format!("right{}", base)
    } else {
        stripped
    };
    let norm: String = side_prefixed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    match norm.as_str() {
        "spine001" => "spine".to_string(),
        "spine002" | "spine003" => "chest".to_string(),
        _ => norm,
    }
}

fn build_humanoid_bone_map(nodes: &[GltfNode], raw_json: Option<&Value>) -> HashMap<BoneId, usize> {
    let mut map = HashMap::new();
    // 1. VRM 0.x (`extensions.VRM.humanoid.humanBones`: array of `{ bone, node }`)
    if let Some(arr) = raw_json.and_then(|v| {
        v.get("extensions")?
            .get("VRM")?
            .get("humanoid")?
            .get("humanBones")?
            .as_array()
    }) {
        for entry in arr {
            if let (Some(b), Some(ni)) = (
                entry.get("bone").and_then(|x| x.as_str()),
                entry.get("node").and_then(|x| x.as_u64()),
            ) {
                if let Some(bid) = map_vrm_bone_name(b) {
                    if (ni as usize) < nodes.len() {
                        map.entry(bid).or_insert(ni as usize);
                    }
                }
            }
        }
    }
    // 2. VRM 1.0 (`extensions.VRMC_vrm.humanoid.humanBones`: object `{ boneName: { node } }`)
    if let Some(obj) = raw_json.and_then(|v| {
        v.get("extensions")?
            .get("VRMC_vrm")?
            .get("humanoid")?
            .get("humanBones")?
            .as_object()
    }) {
        for (b, val) in obj {
            if let (Some(bid), Some(ni)) = (
                map_vrm_bone_name(b),
                val.get("node").and_then(|x| x.as_u64()),
            ) {
                if (ni as usize) < nodes.len() {
                    map.entry(bid).or_insert(ni as usize);
                }
            }
        }
    }
    // 3. Fallback: Mixamo / Blender Rigify (`DEF-*`) / Unity node name heuristics
    for (ni, node) in nodes.iter().enumerate() {
        let norm = normalize_rigify_or_generic_bone(&node.name);
        if let Some(bid) = map_vrm_bone_name(&norm) {
            map.entry(bid).or_insert(ni);
        }
    }
    map
}

/// Extracts a normalized highlight tint from an embedded MToon matcap / `_SphereAdd` sphere texture.
fn sample_matcap_highlight_tint(tex: &GltfTexture) -> Option<[f32; 3]> {
    let w = tex.width as usize;
    let h = tex.height as usize;
    if w == 0 || h == 0 || tex.rgba.len() < w * h * 4 {
        return None;
    }
    let (mut acc, mut cnt) = ([0.0f32; 3], 0.0f32);
    for y in (h / 8)..(h / 2).max(1) {
        for x in (w / 4)..((3 * w) / 4).max(1) {
            let idx = (y * w + x) * 4;
            let r = tex.rgba[idx] as f32 / 255.0;
            let g = tex.rgba[idx + 1] as f32 / 255.0;
            let b = tex.rgba[idx + 2] as f32 / 255.0;
            let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            if lum > 0.25 {
                acc[0] += r;
                acc[1] += g;
                acc[2] += b;
                cnt += 1.0;
            }
        }
    }
    if cnt > 0.5 {
        Some([
            (acc[0] / cnt).clamp(0.0, 1.0),
            (acc[1] / cnt).clamp(0.0, 1.0),
            (acc[2] / cnt).clamp(0.0, 1.0),
        ])
    } else {
        None
    }
}

pub(crate) fn compute_rest_world_transforms(nodes: &[GltfNode]) -> (Vec<Mat4>, Vec<Quat>) {
    let n = nodes.len();
    let mut mats = vec![Mat4::IDENTITY; n];
    let mut rots = vec![Quat::IDENTITY; n];
    let mut done = vec![false; n];

    fn resolve(
        i: usize,
        nodes: &[GltfNode],
        mats: &mut [Mat4],
        rots: &mut [Quat],
        done: &mut [bool],
    ) {
        if done[i] {
            return;
        }
        let local_m = Mat4::from_scale_rotation_translation(
            nodes[i].rest_s,
            nodes[i].rest_r,
            nodes[i].rest_t,
        );
        if let Some(p) = nodes[i].parent {
            if p < nodes.len() && p != i {
                resolve(p, nodes, mats, rots, done);
                mats[i] = mats[p] * local_m;
                rots[i] = (rots[p] * nodes[i].rest_r).normalize();
                done[i] = true;
                return;
            }
        }
        mats[i] = local_m;
        rots[i] = nodes[i].rest_r.normalize();
        done[i] = true;
    }

    for i in 0..n {
        resolve(i, nodes, &mut mats, &mut rots, &mut done);
    }
    (mats, rots)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_rigify_def_prefixed_quaternius_humanoid_bones() {
        let names = [
            "DEF-hips",
            "DEF-spine.001",
            "DEF-spine.002",
            "DEF-neck",
            "DEF-head",
            "DEF-shoulder.L",
            "DEF-upper_arm.L",
            "DEF-forearm.L",
            "DEF-hand.L",
            "DEF-shoulder.R",
            "DEF-upper_arm.R",
            "DEF-forearm.R",
            "DEF-hand.R",
            "DEF-thigh.L",
            "DEF-shin.L",
            "DEF-foot.L",
            "DEF-thigh.R",
            "DEF-shin.R",
            "DEF-foot.R",
        ];
        let nodes: Vec<GltfNode> = names
            .iter()
            .map(|&n| GltfNode {
                name: n.to_string(),
                parent: None,
                rest_t: Vec3::ZERO,
                rest_r: Quat::IDENTITY,
                rest_s: Vec3::ONE,
                mesh_idx: None,
                skin_idx: None,
            })
            .collect();
        let map = build_humanoid_bone_map(&nodes, None);
        assert_eq!(
            map.len(),
            19,
            "all 19 Rigify DEF-* humanoid bones should map: {:?}",
            map
        );
        assert_eq!(map.get(&BoneId::Pelvis), Some(&0));
        assert_eq!(map.get(&BoneId::UpperArmL), Some(&6));
        assert_eq!(map.get(&BoneId::HandR), Some(&12));
        assert_eq!(map.get(&BoneId::FootR), Some(&18));
    }
}
