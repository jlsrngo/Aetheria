//! Genuine glTF 2.0 rigged, skinned & animated `.glb` exporter + re-import verifier.
//!
//! Exports Forma-constructed meshes (`MeshData` parts) bound to Aetheria's 22-bone
//! `WorldSkeleton` hierarchy with normalized `JOINTS_0` / `WEIGHTS_0`, `skins`
//! (`inverseBindMatrices`), per-part PBR materials, VRM humanoid bone metadata,
//! and an embedded skeletal animation clip — then verifies every exported `.glb`
//! by re-importing it with `LoadedGltfModel::load_from_bytes`.

use crate::auto_weight::{
    compute_auto_skin_weights, compute_auto_skin_weights_geodesic, AutoWeightMode,
};
use crate::face_atlas::FaceState;
use crate::gltf_model::{GltfChannelValues, GltfInterpolation, LoadedGltfModel};
use crate::gltf_skinning::{build_skinned_mesh, compute_world_matrices};
use crate::mesh::MeshData;
use crate::skeleton::{BoneId, WorldSkeleton, BONE_COUNT};
use crate::vrm_extensions::EvaluatedVrmExpressions;
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Optional `VRMC_materials_mtoon` extension parameters written per material in `.glb`.
#[derive(Debug, Clone)]
pub struct RiggedMToonSpec {
    pub shade_color: [f32; 3],
    pub shading_shift: f32,
    pub shading_toony: f32,
    pub rim_color: [f32; 3],
    pub rim_power: f32,
    pub rim_lift: f32,
    pub outline_width: f32,
    pub shade_exact: bool,
    /// `0 = standard`, `1 = face_sdf`, `2 = anisotropic_strand` (mirrors `material_core::SurfaceShaderMode`).
    pub surface_mode: u8,
}

#[derive(Debug, Clone)]
pub struct RiggedGlbPart<'a> {
    pub name: &'a str,
    pub mesh: &'a MeshData,
    pub base_color_rgba: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub primary_bone: Option<&'a str>,
    /// Emissive glTF factor (`[0,0,0]` = none), e.g. glowing staff orbs.
    pub emissive_rgb: [f32; 3],
    /// When a projected texture is supplied, map this part's UVs orthographically onto it.
    pub projected: bool,
    /// UV sampled by back-facing vertices (`normal.z < -0.2`) instead of the front projection.
    pub back_uv: Option<[f32; 2]>,
    /// Optional per-part PNG texture embedded into the GLB (`baseColorTexture`).
    pub part_texture_png: Option<&'a [u8]>,
    /// Optional tangent-space OpenGL Y+ normal map PNG (`normalTexture`).
    pub normal_texture_png: Option<&'a [u8]>,
    /// Optional packed linear ORM PNG (`R=AO, G=roughness, B=metallic`), shared by
    /// `metallicRoughnessTexture` and `occlusionTexture`.
    pub orm_texture_png: Option<&'a [u8]>,
    /// Optional sRGB emissive texture PNG (`emissiveTexture`).
    pub emissive_texture_png: Option<&'a [u8]>,
    /// Optional 8-bit linear height/displacement texture PNG (`extras.aetheria.heightTextureIndex`).
    pub height_texture_png: Option<&'a [u8]>,
    /// Optional standalone ambient occlusion texture PNG (when omitted, `occlusionTexture` shares ORM).
    pub ao_texture_png: Option<&'a [u8]>,
    /// Optional 8-bit opacity mask PNG (`extras.aetheria.opacityTextureIndex`).
    pub opacity_texture_png: Option<&'a [u8]>,
    /// Optional glTF `alphaMode = "MASK"` cutoff threshold (`0.0..=1.0`).
    pub alpha_cutoff: Option<f32>,
    /// Emit `alphaMode = "BLEND"` when true.
    pub alpha_blend: bool,
    /// Emit `doubleSided = true` when true.
    pub double_sided: bool,
    /// Scalar multiplier for `normalTexture.scale` (default `1.0`).
    pub normal_scale: f32,
    /// Scalar multiplier for `occlusionTexture.strength` (default `1.0`).
    pub ao_strength: f32,
    /// Optional bone whitelist for per-part skinning:
    /// - `None`: full 22-bone heat auto-weighting.
    /// - `Some(&[b])`: 100% rigid binding (`weight = 1.0`) to bone `b`.
    /// - `Some(&[b0, b1, ...])`: heat auto-weighting restricted strictly to those bones.
    pub allowed_bones: Option<&'a [BoneId]>,
    /// Optional `VRMC_materials_mtoon` material extension + `extras.aetheria.shadeExact`.
    pub mtoon: Option<RiggedMToonSpec>,
}

/// Orthographic front texture projection: PNG bytes + `[min_x, max_x, min_y, max_y]` Y-up metres.
#[derive(Debug, Clone, Copy)]
pub struct GlbTextureProjection<'a> {
    pub png: &'a [u8],
    pub bounds_m: [f32; 4],
}

#[inline]
fn project_uv(bounds: [f32; 4], pos: [f32; 3]) -> [f32; 2] {
    let sx = (bounds[1] - bounds[0]).max(1e-5);
    let sy = (bounds[3] - bounds[2]).max(1e-5);
    [
        ((pos[0] - bounds[0]) / sx).clamp(0.002, 0.998),
        (1.0 - (pos[1] - bounds[2]) / sy).clamp(0.002, 0.998),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RiggedGlbVerification {
    pub valid_load: bool,
    pub mesh_count: usize,
    pub primitive_count: usize,
    pub skin_count: usize,
    pub joint_count: usize,
    pub ibm_count: usize,
    pub animation_count: usize,
    pub humanoid_bone_count: usize,
    pub skinned_vertex_count: usize,
    pub max_weight_sum_err: f32,
    pub animated_max_displacement_m: f32,
    pub nan_verts: usize,
    pub passed: bool,
}

fn vrm_bone_name(bone: BoneId) -> Option<&'static str> {
    match bone {
        BoneId::Root => None,
        BoneId::Pelvis => Some("hips"),
        BoneId::SpineLower => Some("spine"),
        BoneId::SpineUpper => Some("chest"),
        BoneId::Neck => Some("neck"),
        BoneId::Head => Some("head"),
        BoneId::ClavicleL => Some("leftShoulder"),
        BoneId::UpperArmL => Some("leftUpperArm"),
        BoneId::ForeArmL => Some("leftLowerArm"),
        BoneId::HandL => Some("leftHand"),
        BoneId::ClavicleR => Some("rightShoulder"),
        BoneId::UpperArmR => Some("rightUpperArm"),
        BoneId::ForeArmR => Some("rightLowerArm"),
        BoneId::HandR => Some("rightHand"),
        BoneId::ThighL => Some("leftUpperLeg"),
        BoneId::ShinL => Some("leftLowerLeg"),
        BoneId::FootL => Some("leftFoot"),
        BoneId::ToeL => Some("leftToes"),
        BoneId::ThighR => Some("rightUpperLeg"),
        BoneId::ShinR => Some("rightLowerLeg"),
        BoneId::FootR => Some("rightFoot"),
        BoneId::ToeR => Some("rightToes"),
    }
}

pub fn skeleton_bone_segments(skel: &WorldSkeleton) -> Vec<(Vec3, Vec3)> {
    let scale = (skel.bone_pos(BoneId::Head).y / 1.55).clamp(0.4, 2.5);
    let mut segs = Vec::with_capacity(BONE_COUNT);
    for bone in BoneId::ALL {
        let p0 = skel.bone_pos(bone);
        let mut child_sum = Vec3::ZERO;
        let mut child_cnt = 0usize;
        for cb in BoneId::ALL {
            if cb.parent() == Some(bone) {
                child_sum += skel.bone_pos(cb);
                child_cnt += 1;
            }
        }
        let p1 = if child_cnt > 0 {
            let avg = child_sum / (child_cnt as f32);
            if p0.distance_squared(avg) > 1e-5 {
                avg
            } else {
                p0 + skel.bone_rot(bone) * Vec3::Y * (0.14 * scale)
            }
        } else {
            p0 + skel.bone_rot(bone) * Vec3::Y * (0.14 * scale)
        };
        segs.push((p0, p1));
    }
    segs
}

fn push_aligned_bin(bin: &mut Vec<u8>, bytes: &[u8]) -> (usize, usize) {
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let off = bin.len();
    bin.extend_from_slice(bytes);
    (off, bytes.len())
}

/// Exports Forma-built character parts bound to Aetheria's 22-bone `WorldSkeleton` into
/// a valid, skinned, animated glTF 2.0 `.glb` binary with PBR materials & VRM humanoid metadata.
pub fn export_rigged_character_glb(
    parts: &[RiggedGlbPart<'_>],
    skel: &WorldSkeleton,
    auto_weight_mode: AutoWeightMode,
) -> Result<Vec<u8>, String> {
    export_rigged_character_glb_textured(parts, skel, auto_weight_mode, None)
}

/// Same as [`export_rigged_character_glb`] plus an optional embedded orthographic projected
/// `baseColorTexture` (source artwork) and per-part emissive factors.
pub fn export_rigged_character_glb_textured(
    parts: &[RiggedGlbPart<'_>],
    skel: &WorldSkeleton,
    auto_weight_mode: AutoWeightMode,
    texture: Option<&GlbTextureProjection<'_>>,
) -> Result<Vec<u8>, String> {
    let non_empty: Vec<&RiggedGlbPart<'_>> = parts
        .iter()
        .filter(|p| !p.mesh.vertices.is_empty() && !p.mesh.indices.is_empty())
        .collect();
    if non_empty.is_empty() {
        return Err(
            "[CHECK] export_rigged_character_glb requires >= 1 non-empty mesh part".into(),
        );
    }

    let bone_segments = skeleton_bone_segments(skel);
    let mut bin = Vec::<u8>::new();
    let mut buffer_views = Vec::<Value>::new();
    let mut accessors = Vec::<Value>::new();

    let mut add_bv_acc = |bytes: &[u8],
                          comp_type: u32,
                          count: usize,
                          acc_type: &str,
                          min_max: Option<([f32; 3], [f32; 3])>,
                          scalar_mm: Option<(f32, f32)>|
     -> usize {
        let (byte_offset, byte_length) = push_aligned_bin(&mut bin, bytes);
        let bv_idx = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": byte_offset,
            "byteLength": byte_length,
        }));
        let acc_idx = accessors.len();
        let mut acc = json!({
            "bufferView": bv_idx,
            "componentType": comp_type,
            "count": count,
            "type": acc_type,
        });
        if let Some((mn, mx)) = min_max {
            acc["min"] = json!(mn);
            acc["max"] = json!(mx);
        } else if let Some((smin, smax)) = scalar_mm {
            acc["min"] = json!([smin]);
            acc["max"] = json!([smax]);
        }
        accessors.push(acc);
        acc_idx
    };

    // 1. Skeleton local transforms, parent links, and inverse bind matrices
    let mut world_mats = [Mat4::IDENTITY; BONE_COUNT];
    for bone in BoneId::ALL {
        world_mats[bone.idx()] =
            Mat4::from_rotation_translation(skel.bone_rot(bone), skel.bone_pos(bone));
    }

    let mut local_rots = [Quat::IDENTITY; BONE_COUNT];
    let mut local_pos = [Vec3::ZERO; BONE_COUNT];
    let mut children_map: Vec<Vec<usize>> = vec![Vec::new(); BONE_COUNT];
    let mut ibm_bytes = Vec::<u8>::with_capacity(BONE_COUNT * 64);

    for bone in BoneId::ALL {
        let bi = bone.idx();
        let local_m = match bone.parent() {
            Some(p) => {
                children_map[p.idx()].push(bi);
                world_mats[p.idx()].inverse() * world_mats[bi]
            }
            None => world_mats[bi],
        };
        let (_s, r, t) = local_m.to_scale_rotation_translation();
        local_rots[bi] = r.normalize();
        local_pos[bi] = t;

        let ibm = world_mats[bi].inverse();
        for col in ibm.to_cols_array_2d() {
            for f in col {
                ibm_bytes.extend_from_slice(&f.to_le_bytes());
            }
        }
    }
    let acc_ibm = add_bv_acc(&ibm_bytes, 5126, BONE_COUNT, "MAT4", None, None);

    // 2. Pack each anatomical/clothing/prop part as a skinned primitive + PBR material
    let mut materials = Vec::<Value>::with_capacity(non_empty.len());
    let mut primitives = Vec::<Value>::with_capacity(non_empty.len());
    let mut embedded_pngs: Vec<&[u8]> = Vec::new();
    let mut uses_mtoon_ext = false;
    if let Some(tex) = texture {
        embedded_pngs.push(tex.png);
    }
    fn intern_png<'a>(pool: &mut Vec<&'a [u8]>, png: &'a [u8]) -> usize {
        if let Some(existing) = pool.iter().position(|b| *b == png) {
            existing
        } else {
            let idx = pool.len();
            pool.push(png);
            idx
        }
    }

    for (pi, part) in non_empty.iter().enumerate() {
        let vcount = part.mesh.vertices.len();
        let fallback_bone = part
            .primary_bone
            .and_then(BoneId::from_name)
            .unwrap_or(BoneId::Pelvis)
            .idx() as u16;
        let rigid_bone: Option<u16> = match part.allowed_bones {
            Some([single]) => Some(single.idx() as u16),
            _ => None,
        };
        let (weights, subset_map): (Vec<Vec<crate::skin25d::BoneInfluence>>, Option<Vec<usize>>) =
            if rigid_bone.is_some() {
                (Vec::new(), None)
            } else if let Some(allowed) = part.allowed_bones.filter(|a| a.len() >= 2) {
                let sub_segs: Vec<(Vec3, Vec3)> =
                    allowed.iter().map(|b| bone_segments[b.idx()]).collect();
                let map: Vec<usize> = allowed.iter().map(|b| b.idx()).collect();
                let w = if auto_weight_mode == AutoWeightMode::GeodesicVoxel {
                    compute_auto_skin_weights_geodesic(part.mesh, &sub_segs, &[], 20)
                } else {
                    compute_auto_skin_weights(&part.mesh.vertices, &sub_segs, &[], auto_weight_mode)
                };
                (w, Some(map))
            } else {
                let w = if auto_weight_mode == AutoWeightMode::GeodesicVoxel {
                    compute_auto_skin_weights_geodesic(part.mesh, &bone_segments, &[], 24)
                } else {
                    compute_auto_skin_weights(
                        &part.mesh.vertices,
                        &bone_segments,
                        &[],
                        auto_weight_mode,
                    )
                };
                (w, None)
            };

        // Precompute local bounding box & check if mesh already carries valid UVs
        let mut lmin = [f32::INFINITY; 3];
        let mut lmax = [f32::NEG_INFINITY; 3];
        let mut has_mesh_uvs = false;
        for v in &part.mesh.vertices {
            for k in 0..3 {
                lmin[k] = lmin[k].min(v.pos[k]);
                lmax[k] = lmax[k].max(v.pos[k]);
            }
            if v.uv[0].abs() > 1e-4 || v.uv[1].abs() > 1e-4 {
                has_mesh_uvs = true;
            }
        }
        if part.part_texture_png.is_some() && !part.projected && !has_mesh_uvs {
            return Err(format!(
                "[CHECK] part {} has no UVs; run Forma unwrap",
                part.name
            ));
        }
        let lcz = 0.5 * (lmin[2] + lmax[2]);
        let lspan_y = (lmax[1] - lmin[1]).max(1e-4);
        let lspan_z = (lmax[2] - lmin[2]).max(1e-4);

        let mut pos_bytes = Vec::with_capacity(vcount * 12);
        let mut norm_bytes = Vec::with_capacity(vcount * 12);
        let mut tan_bytes = Vec::with_capacity(vcount * 16);
        let mut uv_bytes = Vec::with_capacity(vcount * 8);
        let mut joint_bytes = Vec::with_capacity(vcount * 8);
        let mut weight_bytes = Vec::with_capacity(vcount * 16);
        let mut min_p = [f32::INFINITY; 3];
        let mut max_p = [f32::NEG_INFINITY; 3];

        for (vi, v) in part.mesh.vertices.iter().enumerate() {
            let n = Vec3::from_array(v.normal).normalize_or_zero();
            let n_arr = if n.length_squared() > 1e-6 {
                n.to_array()
            } else {
                [0.0, 1.0, 0.0]
            };
            let n_unit = Vec3::from_array(n_arr);
            let t_raw = Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2]);
            let t_ortho = (t_raw - n_unit * n_unit.dot(t_raw)).normalize_or_zero();
            let t_arr = if t_ortho.length_squared() > 1e-6 {
                [
                    t_ortho.x,
                    t_ortho.y,
                    t_ortho.z,
                    if v.tangent[3] < 0.0 { -1.0 } else { 1.0 },
                ]
            } else {
                let ref_axis = if n_unit.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
                let ft = ref_axis.cross(n_unit).normalize_or_zero();
                let ft = if ft.length_squared() > 1e-6 { ft } else { Vec3::Z };
                [ft.x, ft.y, ft.z, 1.0]
            };
            for k in 0..3 {
                min_p[k] = min_p[k].min(v.pos[k]);
                max_p[k] = max_p[k].max(v.pos[k]);
                pos_bytes.extend_from_slice(&v.pos[k].to_le_bytes());
                norm_bytes.extend_from_slice(&n_arr[k].to_le_bytes());
            }
            for c in t_arr {
                tan_bytes.extend_from_slice(&c.to_le_bytes());
            }
            let uv = if part.part_texture_png.is_some() {
                if part.projected {
                    // Front-hemisphere planar face UV projection: preserve eyes, nose, cheeks, AND
                    // downward-sloping mouth/chin while mapping only the true rear hemisphere to `back_uv`.
                    let is_back_hemisphere = v.pos[2] < lcz - 0.015 * lspan_z || n_arr[2] < -0.35;
                    if let Some(buv) = part.back_uv.filter(|_| is_back_hemisphere) {
                        buv
                    } else {
                        let lspan_x = (lmax[0] - lmin[0]).max(1e-4);
                        let u = ((v.pos[0] - lmin[0]) / lspan_x).clamp(0.002, 0.998);
                        let vv = (1.0 - (v.pos[1] - lmin[1]) / lspan_y).clamp(0.002, 0.998);
                        [u, vv]
                    }
                } else {
                    [v.uv[0].clamp(0.0, 1.0), v.uv[1].clamp(0.0, 1.0)]
                }
            } else {
                match texture {
                    Some(tex) if part.projected => match part.back_uv {
                        Some(buv) if n_arr[2] < -0.2 => buv,
                        _ => project_uv(tex.bounds_m, v.pos),
                    },
                    _ => v.uv,
                }
            };
            uv_bytes.extend_from_slice(&uv[0].to_le_bytes());
            uv_bytes.extend_from_slice(&uv[1].to_le_bytes());

            let (j4, w4) = if let Some(rb) = rigid_bone {
                ([rb, 0u16, 0u16, 0u16], [1.0f32, 0.0, 0.0, 0.0])
            } else {
                let mut j4 = [fallback_bone, 0u16, 0u16, 0u16];
                let mut w4 = [0.0f32; 4];
                if let Some(infs) = weights.get(vi) {
                    for (slot, inf) in infs.iter().take(4).enumerate() {
                        let real_bi = match subset_map.as_ref() {
                            Some(m) => m
                                .get(inf.bone_idx)
                                .copied()
                                .unwrap_or(fallback_bone as usize),
                            None => inf.bone_idx,
                        };
                        j4[slot] = (real_bi.min(BONE_COUNT - 1)) as u16;
                        w4[slot] = inf.weight.max(0.0);
                    }
                }
                let sum: f32 = w4.iter().sum();
                if sum > 1e-5 {
                    for w in &mut w4 {
                        *w /= sum;
                    }
                } else {
                    w4 = [1.0, 0.0, 0.0, 0.0];
                }
                (j4, w4)
            };
            for j in j4 {
                joint_bytes.extend_from_slice(&j.to_le_bytes());
            }
            for w in w4 {
                weight_bytes.extend_from_slice(&w.to_le_bytes());
            }
        }

        let mut idx_bytes = Vec::with_capacity(part.mesh.indices.len() * 4);
        for &idx in &part.mesh.indices {
            idx_bytes.extend_from_slice(&idx.to_le_bytes());
        }

        let acc_pos = add_bv_acc(&pos_bytes, 5126, vcount, "VEC3", Some((min_p, max_p)), None);
        let acc_nrm = add_bv_acc(&norm_bytes, 5126, vcount, "VEC3", None, None);
        let acc_tan = add_bv_acc(&tan_bytes, 5126, vcount, "VEC4", None, None);
        let acc_uv = add_bv_acc(&uv_bytes, 5126, vcount, "VEC2", None, None);
        let acc_jnt = add_bv_acc(&joint_bytes, 5123, vcount, "VEC4", None, None);
        let acc_wgt = add_bv_acc(&weight_bytes, 5126, vcount, "VEC4", None, None);
        let acc_idx = add_bv_acc(
            &idx_bytes,
            5125,
            part.mesh.indices.len(),
            "SCALAR",
            None,
            None,
        );

        let tex_idx: Option<usize> = if let Some(png) = part.part_texture_png {
            Some(intern_png(&mut embedded_pngs, png))
        } else if texture.is_some() && part.projected {
            Some(0)
        } else {
            None
        };
        let norm_tex_idx: Option<usize> = part
            .normal_texture_png
            .map(|p| intern_png(&mut embedded_pngs, p));
        let orm_tex_idx: Option<usize> = part
            .orm_texture_png
            .map(|p| intern_png(&mut embedded_pngs, p));
        let emis_tex_idx: Option<usize> = part
            .emissive_texture_png
            .map(|p| intern_png(&mut embedded_pngs, p));
        let height_tex_idx: Option<usize> = part
            .height_texture_png
            .map(|p| intern_png(&mut embedded_pngs, p));
        let ao_tex_idx: Option<usize> = part
            .ao_texture_png
            .map(|p| intern_png(&mut embedded_pngs, p));
        let opacity_tex_idx: Option<usize> = part
            .opacity_texture_png
            .map(|p| intern_png(&mut embedded_pngs, p));

        let srgb_to_linear = |c: f32| -> f32 {
            let c = c.clamp(0.0, 1.0);
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let bcf_linear = [
            srgb_to_linear(part.base_color_rgba[0]),
            srgb_to_linear(part.base_color_rgba[1]),
            srgb_to_linear(part.base_color_rgba[2]),
            part.base_color_rgba[3].clamp(0.0, 1.0),
        ];
        let mut pbr = json!({
            "baseColorFactor": if tex_idx.is_some() { [1.0, 1.0, 1.0, 1.0] } else { bcf_linear },
            "metallicFactor": if orm_tex_idx.is_some() { 1.0 } else { part.metallic.clamp(0.0, 1.0) },
            "roughnessFactor": if orm_tex_idx.is_some() { 1.0 } else { part.roughness.clamp(0.04, 1.0) },
        });
        if let Some(ti) = tex_idx {
            pbr["baseColorTexture"] = json!({ "index": ti });
        }
        if let Some(oi) = orm_tex_idx {
            pbr["metallicRoughnessTexture"] = json!({ "index": oi });
        }
        let mut mat = json!({ "name": part.name, "pbrMetallicRoughness": pbr });
        if let Some(ni) = norm_tex_idx {
            let scale = if part.normal_scale.is_finite() {
                part.normal_scale.max(0.0)
            } else {
                1.0
            };
            mat["normalTexture"] = json!({ "index": ni, "scale": scale });
        }
        // G5a: keep sharing orm_tex_idx when standalone ao_texture_png is None.
        if let Some(oi) = ao_tex_idx.or(orm_tex_idx) {
            let strength = if part.ao_strength.is_finite() {
                part.ao_strength.clamp(0.0, 1.0)
            } else {
                1.0
            };
            mat["occlusionTexture"] = json!({ "index": oi, "strength": strength });
        }
        if part.alpha_blend {
            mat["alphaMode"] = json!("BLEND");
        } else if let Some(cut) = part.alpha_cutoff {
            mat["alphaMode"] = json!("MASK");
            mat["alphaCutoff"] = json!(cut.clamp(0.0, 1.0));
        }
        if part.double_sided {
            mat["doubleSided"] = json!(true);
        }
        if let Some(ei) = emis_tex_idx {
            mat["emissiveTexture"] = json!({ "index": ei });
            let ef = if part.emissive_rgb.iter().any(|e| *e > 1e-3) {
                part.emissive_rgb.map(|e| e.clamp(0.0, 1.0))
            } else {
                [1.0, 1.0, 1.0]
            };
            mat["emissiveFactor"] = json!(ef);
        } else if part.emissive_rgb.iter().any(|e| *e > 1e-3) {
            mat["emissiveFactor"] = json!(part.emissive_rgb.map(|e| e.clamp(0.0, 1.0)));
        }
        let mut aetheria_extra = serde_json::Map::new();
        if let Some(ref mt) = part.mtoon {
            uses_mtoon_ext = true;
            let outline_mode = if mt.outline_width <= 1e-5 {
                "none"
            } else {
                "worldCoordinates"
            };
            mat["extensions"] = json!({
                "VRMC_materials_mtoon": {
                    "specVersion": "1.0",
                    "shadeColorFactor": mt.shade_color.map(|c| c.clamp(0.0, 1.0)),
                    "shadingShiftFactor": mt.shading_shift.clamp(-1.0, 1.0),
                    "shadingToonyFactor": mt.shading_toony.clamp(0.0, 1.0),
                    "parametricRimColorFactor": mt.rim_color.map(|c| c.clamp(0.0, 1.0)),
                    "parametricRimFresnelPowerFactor": mt.rim_power.clamp(0.5, 20.0),
                    "parametricRimLiftFactor": mt.rim_lift.clamp(-0.5, 1.0),
                    "outlineWidthMode": outline_mode,
                    "outlineWidthFactor": mt.outline_width.clamp(0.0, 0.015),
                }
            });
            if mt.shade_exact {
                aetheria_extra.insert("shadeExact".to_string(), json!(true));
            }
            let mode_str = match mt.surface_mode {
                1 => "face_sdf",
                2 => "anisotropic_strand",
                _ => "standard",
            };
            aetheria_extra.insert("surfaceMode".to_string(), json!(mode_str));
        }
        if let Some(hi) = height_tex_idx {
            aetheria_extra.insert("heightTextureIndex".to_string(), json!(hi));
        }
        if let Some(opi) = opacity_tex_idx {
            aetheria_extra.insert("opacityTextureIndex".to_string(), json!(opi));
        }
        if !aetheria_extra.is_empty() {
            mat["extras"] = json!({ "aetheria": Value::Object(aetheria_extra) });
        }
        materials.push(mat);
        primitives.push(json!({
            "attributes": {
                "POSITION": acc_pos,
                "NORMAL": acc_nrm,
                "TANGENT": acc_tan,
                "TEXCOORD_0": acc_uv,
                "JOINTS_0": acc_jnt,
                "WEIGHTS_0": acc_wgt,
            },
            "indices": acc_idx,
            "material": pi,
        }));
    }

    // 3. Embedded idle/wave animation clip (guarantees real multi-bone animated deformation)
    let key_times = [0.0f32, 0.5, 1.0, 1.5];
    let mut time_bytes = Vec::with_capacity(key_times.len() * 4);
    for t in key_times {
        time_bytes.extend_from_slice(&t.to_le_bytes());
    }
    let acc_time = add_bv_acc(
        &time_bytes,
        5126,
        key_times.len(),
        "SCALAR",
        None,
        Some((0.0, 1.5)),
    );

    let animated_bones: [(BoneId, [Quat; 4]); 4] = [
        (
            BoneId::SpineUpper,
            [
                Quat::IDENTITY,
                Quat::from_euler(glam::EulerRot::YXZ, 0.08, 0.04, 0.0),
                Quat::from_euler(glam::EulerRot::YXZ, -0.06, -0.02, 0.0),
                Quat::IDENTITY,
            ],
        ),
        (
            BoneId::Head,
            [
                Quat::IDENTITY,
                Quat::from_euler(glam::EulerRot::YXZ, -0.14, 0.06, 0.05),
                Quat::from_euler(glam::EulerRot::YXZ, 0.12, -0.04, -0.04),
                Quat::IDENTITY,
            ],
        ),
        (
            BoneId::UpperArmL,
            [
                Quat::IDENTITY,
                Quat::from_euler(glam::EulerRot::XYZ, 0.35, 0.0, 0.25),
                Quat::from_euler(glam::EulerRot::XYZ, -0.25, 0.0, 0.10),
                Quat::IDENTITY,
            ],
        ),
        (
            BoneId::UpperArmR,
            [
                Quat::IDENTITY,
                Quat::from_euler(glam::EulerRot::XYZ, -0.30, 0.0, -0.22),
                Quat::from_euler(glam::EulerRot::XYZ, 0.30, 0.0, -0.12),
                Quat::IDENTITY,
            ],
        ),
    ];

    let mut samplers = Vec::with_capacity(animated_bones.len());
    let mut channels = Vec::with_capacity(animated_bones.len());
    for (si, (bone, deltas)) in animated_bones.iter().enumerate() {
        let bi = bone.idx();
        let base_q = local_rots[bi];
        let mut rot_bytes = Vec::with_capacity(deltas.len() * 16);
        for d in deltas {
            let q = (base_q * *d).normalize();
            for f in [q.x, q.y, q.z, q.w] {
                rot_bytes.extend_from_slice(&f.to_le_bytes());
            }
        }
        let acc_rot = add_bv_acc(&rot_bytes, 5126, deltas.len(), "VEC4", None, None);
        samplers.push(json!({
            "input": acc_time,
            "output": acc_rot,
            "interpolation": "LINEAR",
        }));
        channels.push(json!({
            "sampler": si,
            "target": { "node": bi, "path": "rotation" },
        }));
    }

    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    // 3b. Embedded PNG textures (shared projection + per-part procedural/baked textures)
    let mut image_bvs = Vec::with_capacity(embedded_pngs.len());
    for png in &embedded_pngs {
        let off = bin.len();
        bin.extend_from_slice(png);
        let bv_i = buffer_views.len();
        buffer_views.push(json!({ "buffer": 0, "byteOffset": off, "byteLength": png.len() }));
        image_bvs.push(bv_i);
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
    }

    // 4. Nodes + Skin + VRM Humanoid Extension
    let mut nodes = Vec::<Value>::with_capacity(BONE_COUNT + 1);
    let mut human_bones = Vec::<Value>::new();
    for bone in BoneId::ALL {
        let bi = bone.idx();
        let p = local_pos[bi];
        let q = local_rots[bi];
        let mut node = json!({
            "name": bone.name(),
            "translation": [p.x, p.y, p.z],
            "rotation": [q.x, q.y, q.z, q.w],
        });
        if !children_map[bi].is_empty() {
            node["children"] = json!(children_map[bi]);
        }
        nodes.push(node);
        if let Some(vrm_name) = vrm_bone_name(bone) {
            human_bones.push(json!({ "bone": vrm_name, "node": bi }));
        }
    }
    let mesh_node_idx = nodes.len();
    nodes.push(json!({
        "name": "AetheriaCharacter",
        "mesh": 0,
        "skin": 0,
    }));

    let joint_indices: Vec<usize> = (0..BONE_COUNT).collect();
    let mut gltf_json = json!({
        "asset": { "version": "2.0", "generator": "Aetheria Forma+Rig Pipeline" },
        "scene": 0,
        "scenes": [{ "nodes": [0, mesh_node_idx] }],
        "nodes": nodes,
        "skins": [{
            "joints": joint_indices,
            "inverseBindMatrices": acc_ibm,
            "skeleton": 0,
        }],
        "materials": materials,
        "meshes": [{ "name": "FormaCharacterMesh", "primitives": primitives }],
        "animations": [{
            "name": "idle_motion",
            "channels": channels,
            "samplers": samplers,
        }],
        "extensions": {
            "VRM": {
                "humanoid": { "humanBones": human_bones }
            }
        },
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": buffer_views,
        "accessors": accessors,
    });
    if uses_mtoon_ext {
        gltf_json["extensionsUsed"] = json!(["VRMC_materials_mtoon"]);
    }
    if !image_bvs.is_empty() {
        let imgs: Vec<Value> = image_bvs
            .iter()
            .map(|&bv| json!({ "bufferView": bv, "mimeType": "image/png" }))
            .collect();
        let texs: Vec<Value> = (0..image_bvs.len())
            .map(|i| json!({ "source": i, "sampler": 0 }))
            .collect();
        gltf_json["images"] = json!(imgs);
        gltf_json["samplers"] =
            json!([{ "magFilter": 9729, "minFilter": 9729, "wrapS": 33071, "wrapT": 33071 }]);
        gltf_json["textures"] = json!(texs);
    }

    let mut json_bytes = serde_json::to_vec(&gltf_json).map_err(|e| e.to_string())?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(0x20);
    }
    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    glb.extend_from_slice(&bin);
    Ok(glb)
}

fn sample_clip_node_trs(model: &LoadedGltfModel, t: f32) -> (Vec<Vec3>, Vec<Quat>, Vec<Vec3>) {
    let mut nt: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_t).collect();
    let mut nr: Vec<Quat> = model.nodes.iter().map(|n| n.rest_r).collect();
    let mut ns: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_s).collect();

    if let Some(clip) = model.animations.first() {
        for ch in &clip.channels {
            if ch.node_idx >= model.nodes.len() || ch.times.is_empty() {
                continue;
            }
            let ts = &ch.times;
            let (i0, i1, alpha) = if t <= ts[0] || ts.len() == 1 {
                (0, 0, 0.0)
            } else if t >= ts[ts.len() - 1] {
                let last = ts.len() - 1;
                (last, last, 0.0)
            } else {
                let pos = ts.partition_point(|&x| x <= t).saturating_sub(1);
                let next = (pos + 1).min(ts.len() - 1);
                let dt = (ts[next] - ts[pos]).max(1e-6);
                let a = if ch.interpolation == GltfInterpolation::Step {
                    0.0
                } else {
                    ((t - ts[pos]) / dt).clamp(0.0, 1.0)
                };
                (pos, next, a)
            };
            match &ch.values {
                GltfChannelValues::Translations(vs) if !vs.is_empty() => {
                    let a = vs[i0.min(vs.len() - 1)];
                    let b = vs[i1.min(vs.len() - 1)];
                    nt[ch.node_idx] = a.lerp(b, alpha);
                }
                GltfChannelValues::Rotations(rs) if !rs.is_empty() => {
                    let a = rs[i0.min(rs.len() - 1)];
                    let b = rs[i1.min(rs.len() - 1)];
                    nr[ch.node_idx] = a.slerp(b, alpha).normalize();
                }
                GltfChannelValues::Scales(ss) if !ss.is_empty() => {
                    let a = ss[i0.min(ss.len() - 1)];
                    let b = ss[i1.min(ss.len() - 1)];
                    ns[ch.node_idx] = a.lerp(b, alpha);
                }
                _ => {}
            }
        }
    }
    (nt, nr, ns)
}

/// Re-imports an exported `.glb` byte buffer using `LoadedGltfModel::load_from_bytes` and verifies
/// skins, inverse bind matrices, normalized weights, animation playback, and real mesh deformation.
pub fn verify_rigged_glb_bytes(
    glb_bytes: &[u8],
    label: &str,
) -> Result<RiggedGlbVerification, String> {
    let model = LoadedGltfModel::load_from_bytes(glb_bytes, label)?;
    let mesh_count = model.meshes.len();
    let primitive_count: usize = model.meshes.iter().map(|m| m.primitives.len()).sum();
    let skin_count = model.skins.len();
    let (joint_count, ibm_count) = model
        .skins
        .first()
        .map(|s| (s.joints.len(), s.inverse_bind_matrices.len()))
        .unwrap_or((0, 0));
    let animation_count = model.animations.len();
    let humanoid_bone_count = model.humanoid_map.len();

    let mut skinned_vertex_count = 0usize;
    let mut max_weight_sum_err = 0.0f32;
    for mesh in &model.meshes {
        for prim in &mesh.primitives {
            if prim.joints.len() == prim.positions.len()
                && prim.weights.len() == prim.positions.len()
                && !prim.positions.is_empty()
            {
                skinned_vertex_count += prim.positions.len();
                for (js, ws) in prim.joints.iter().zip(prim.weights.iter()) {
                    let sum: f32 = ws.iter().sum();
                    max_weight_sum_err = max_weight_sum_err.max((sum - 1.0).abs());
                    if js.iter().any(|&j| (j as usize) >= joint_count.max(1)) {
                        max_weight_sum_err = max_weight_sum_err.max(1.0);
                    }
                }
            }
        }
    }

    let (t0_t, t0_r, t0_s) = sample_clip_node_trs(&model, 0.0);
    let rest_world = compute_world_matrices(&model, &t0_t, &t0_r, &t0_s);

    let mid_t = model
        .animations
        .first()
        .map(|c| c.duration * 0.35)
        .unwrap_or(0.5);
    let (t1_t, t1_r, t1_s) = sample_clip_node_trs(&model, mid_t);
    let anim_world = compute_world_matrices(&model, &t1_t, &t1_r, &t1_s);

    let compute_skin_mats = |world: &[Mat4]| -> Vec<Mat4> {
        model
            .skins
            .first()
            .map(|skin| {
                skin.joints
                    .iter()
                    .enumerate()
                    .map(|(ji, &ni)| {
                        let w = world.get(ni).copied().unwrap_or(Mat4::IDENTITY);
                        let ibm = skin
                            .inverse_bind_matrices
                            .get(ji)
                            .copied()
                            .unwrap_or(Mat4::IDENTITY);
                        w * ibm
                    })
                    .collect()
            })
            .unwrap_or_default()
    };

    let skin_rest = compute_skin_mats(&rest_world);
    let skin_anim = compute_skin_mats(&anim_world);
    let face = FaceState::default();
    let expr = EvaluatedVrmExpressions::default();

    let mut max_disp = 0.0f32;
    let mut nan_verts = 0usize;
    for (mi, mesh) in model.meshes.iter().enumerate() {
        for prim in &mesh.primitives {
            let (m0, _) = build_skinned_mesh(
                prim,
                mi,
                (!skin_rest.is_empty()).then_some(skin_rest.as_slice()),
                None,
                Mat4::IDENTITY,
                &face,
                0.0,
                "rest",
                &expr,
            );
            let (m1, _) = build_skinned_mesh(
                prim,
                mi,
                (!skin_anim.is_empty()).then_some(skin_anim.as_slice()),
                None,
                Mat4::IDENTITY,
                &face,
                mid_t,
                "idle_motion",
                &expr,
            );
            for (v0, v1) in m0.vertices.iter().zip(m1.vertices.iter()) {
                let p0 = Vec3::from_array(v0.pos);
                let p1 = Vec3::from_array(v1.pos);
                if !p1.is_finite() || !Vec3::from_array(v1.normal).is_finite() {
                    nan_verts += 1;
                } else {
                    max_disp = max_disp.max(p0.distance(p1));
                }
            }
        }
    }

    let passed = mesh_count >= 1
        && primitive_count >= 1
        && skin_count == 1
        && joint_count == BONE_COUNT
        && ibm_count == BONE_COUNT
        && animation_count >= 1
        && humanoid_bone_count >= 15
        && skinned_vertex_count > 0
        && max_weight_sum_err <= 1e-3
        && max_disp > 0.01
        && nan_verts == 0;

    Ok(RiggedGlbVerification {
        valid_load: true,
        mesh_count,
        primitive_count,
        skin_count,
        joint_count,
        ibm_count,
        animation_count,
        humanoid_bone_count,
        skinned_vertex_count,
        max_weight_sum_err,
        animated_max_displacement_m: max_disp,
        nan_verts,
        passed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::box_mesh;
    use crate::skeleton::{RigProportions, SkeletonPose};

    #[test]
    fn rigged_character_glb_exports_and_reimports_with_valid_skin_and_animation() {
        let skel = WorldSkeleton::solve(
            &SkeletonPose::default(),
            RigProportions::for_preset("aria", None),
            1.0,
        );
        let torso = box_mesh([0.28, 0.55, 0.18]);
        let mut arm = box_mesh([0.12, 0.42, 0.12]);
        for v in &mut arm.vertices {
            v.pos[0] += 0.30;
            v.pos[1] += 1.25;
        }
        let mut head = box_mesh([0.22, 0.24, 0.22]);
        for v in &mut head.vertices {
            v.pos[1] += 1.56;
        }
        let mut t = torso;
        for v in &mut t.vertices {
            v.pos[1] += 1.15;
        }

        let glb = export_rigged_character_glb_textured(
            &[
                RiggedGlbPart {
                    name: "torso",
                    mesh: &t,
                    base_color_rgba: [0.3, 0.5, 0.85, 1.0],
                    metallic: 0.05,
                    roughness: 0.65,
                    primary_bone: Some("SpineUpper"),
                    emissive_rgb: [0.0; 3],
                    projected: true,
                    back_uv: None,
                    part_texture_png: None,
                    normal_texture_png: None,
                    orm_texture_png: None,
                    emissive_texture_png: None,
                    height_texture_png: None,
                    ao_texture_png: None,
                    opacity_texture_png: None,
                    alpha_cutoff: None,
                    alpha_blend: false,
                    double_sided: false,
                    normal_scale: 1.0,
                    ao_strength: 1.0,
                    allowed_bones: None,
                    mtoon: None,
                },
                RiggedGlbPart {
                    name: "arm_l",
                    mesh: &arm,
                    base_color_rgba: [0.95, 0.80, 0.72, 1.0],
                    metallic: 0.0,
                    roughness: 0.55,
                    primary_bone: Some("UpperArmL"),
                    emissive_rgb: [0.2, 0.8, 0.7],
                    projected: false,
                    back_uv: None,
                    part_texture_png: None,
                    normal_texture_png: None,
                    orm_texture_png: None,
                    emissive_texture_png: None,
                    height_texture_png: None,
                    ao_texture_png: None,
                    opacity_texture_png: None,
                    alpha_cutoff: None,
                    alpha_blend: false,
                    double_sided: false,
                    normal_scale: 1.0,
                    ao_strength: 1.0,
                    allowed_bones: None,
                    mtoon: None,
                },
                RiggedGlbPart {
                    name: "head",
                    mesh: &head,
                    base_color_rgba: [0.95, 0.80, 0.72, 1.0],
                    metallic: 0.0,
                    roughness: 0.55,
                    primary_bone: Some("Head"),
                    emissive_rgb: [0.0; 3],
                    projected: true,
                    back_uv: Some([0.5, 0.05]),
                    part_texture_png: None,
                    normal_texture_png: None,
                    orm_texture_png: None,
                    emissive_texture_png: None,
                    height_texture_png: None,
                    ao_texture_png: None,
                    opacity_texture_png: None,
                    alpha_cutoff: None,
                    alpha_blend: false,
                    double_sided: false,
                    normal_scale: 1.0,
                    ao_strength: 1.0,
                    allowed_bones: None,
                    mtoon: None,
                },
            ],
            &skel,
            AutoWeightMode::GeodesicVoxel,
            Some(&GlbTextureProjection {
                png: &crate::encode_rgba_png(4, 4, vec![200u8; 64]).expect("png"),
                bounds_m: [-0.4, 0.4, 0.0, 1.8],
            }),
        )
        .expect("export rigged glb");

        let model =
            LoadedGltfModel::load_from_bytes(&glb, "unit_textured.glb").expect("load textured");
        assert_eq!(
            model.textures.len(),
            1,
            "projected PNG texture must be embedded"
        );

        let ver = verify_rigged_glb_bytes(&glb, "unit_test_rigged.glb").expect("re-import glb");
        assert!(ver.passed, "rigged GLB verification failed: {ver:?}");
        assert_eq!(ver.primitive_count, 3);
        assert_eq!(ver.skin_count, 1);
        assert_eq!(ver.joint_count, BONE_COUNT);
        assert_eq!(ver.animation_count, 1);
        assert!(ver.animated_max_displacement_m > 0.02);
    }
}
