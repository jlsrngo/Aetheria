//! Bridge from Compositional Rig Kernel (`rig-core` + `rig-lang`) and Geometry Kernel (`forma-core`)
//! into GPU-ready `MeshData` for `aetheria-render` (`wgpu` MToon + inverted-hull outline pipeline).

use render_gpu::mesh::{compute_uv_tangents, MeshData, Vertex};
use super::forma_bridge::z_up_to_y_up;
use geometry::core::math::Vec3 as FVec3;
use geometry::core::PolyMesh;
use glam::Vec3;
use rigging::{
    compute_cor_centers, evaluate_cor_skinning, evaluate_deform_stack, evaluate_dqs_skinning,
    evaluate_dqs_skinning_scaled, evaluate_lbs_skinning, BoneWorldPose, DeformStackKind, RigSystem,
};

/// Skinning deform mode for the Forma→GPU bridge (kernel parity K-RIG9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeformMode {
    #[default]
    Lbs,
    Dqs,
    /// DQS with scale/shear correction (rigging `evaluate_dqs_skinning_scaled`).
    DqsScaled,
    /// Le & Hodgins centers-of-rotation skinning (rigging CoR kernel).
    Cor,
}
use rigging::lang::{eval_rig_script_with_meshes, RigObservation};
use std::collections::BTreeMap;

/// Deforms `mesh` (`part_name`) against pre-evaluated `poses` using volume-preserving DQS (or LBS),
/// converting Forma Z-up positions to Aetheria Y-up and preserving face-corner UVs and recomputed tangents.
pub fn build_skinned_mesh_data_with_poses(
    mesh: &PolyMesh,
    rig: &RigSystem,
    poses: &BTreeMap<String, BoneWorldPose>,
    part_name: &str,
    use_dqs: bool,
) -> Result<MeshData, String> {
    build_skinned_mesh_data_with_poses_mode(
        mesh,
        rig,
        poses,
        part_name,
        if use_dqs {
            DeformMode::Dqs
        } else {
            DeformMode::Lbs
        },
    )
}

/// Resolves the authoritative skinning mode/stack for `part_name` from `rig`
/// (`part_deform_stacks`, `part_deform_modes`, or automatic `DqsScaled` when any bound bone
/// has non-unit scale) and builds GPU-ready Y-up `MeshData`.
pub fn build_skinned_mesh_data_for_rig_part(
    mesh: &PolyMesh,
    rig: &RigSystem,
    poses: &BTreeMap<String, BoneWorldPose>,
    part_name: &str,
) -> Result<MeshData, String> {
    if let Some(stack) = rig.part_deform_stacks.get(part_name).filter(|s| !s.is_empty()) {
        let binding = rig
            .bindings
            .get(part_name)
            .ok_or_else(|| format!("rig_core_bridge: no SkinBinding found for part '{part_name}'"))?;
        let deformed = evaluate_deform_stack(mesh, &rig.skeleton, poses, binding, stack)?;
        return finalize_skinned_mesh_data(mesh, &deformed);
    }
    let mode = if let Some(kind) = rig.part_deform_modes.get(part_name) {
        match kind {
            DeformStackKind::Lbs => DeformMode::Lbs,
            DeformStackKind::Dqs => DeformMode::Dqs,
            DeformStackKind::DqsScaled => DeformMode::DqsScaled,
            DeformStackKind::Cor => DeformMode::Cor,
            DeformStackKind::BBone | DeformStackKind::Envelope => {
                let binding = rig.bindings.get(part_name).ok_or_else(|| {
                    format!("rig_core_bridge: no SkinBinding found for part '{part_name}'")
                })?;
                let single = [rigging::DeformStackEntry {
                    kind: *kind,
                    influence: 1.0,
                    mask: None,
                    invert_mask: false,
                }];
                let deformed = evaluate_deform_stack(mesh, &rig.skeleton, poses, binding, &single)?;
                return finalize_skinned_mesh_data(mesh, &deformed);
            }
        }
    } else {
        let has_bone_scale = poses.values().any(|p| {
            let m = p.skin_mat;
            (m.x_axis.truncate().length_squared() - 1.0).abs() > 1e-4
                || (m.y_axis.truncate().length_squared() - 1.0).abs() > 1e-4
                || (m.z_axis.truncate().length_squared() - 1.0).abs() > 1e-4
        });
        if has_bone_scale {
            DeformMode::DqsScaled
        } else {
            DeformMode::Dqs
        }
    };
    build_skinned_mesh_data_with_poses_mode(mesh, rig, poses, part_name, mode)
}

/// Mode-explicit variant (kernel parity K-RIG9): LBS / DQS / scale-corrected
/// DQS / CoR dispatch.
pub fn build_skinned_mesh_data_with_poses_mode(
    mesh: &PolyMesh,
    rig: &RigSystem,
    poses: &BTreeMap<String, BoneWorldPose>,
    part_name: &str,
    mode: DeformMode,
) -> Result<MeshData, String> {
    let binding = rig
        .bindings
        .get(part_name)
        .ok_or_else(|| format!("rig_core_bridge: no SkinBinding found for part '{part_name}'"))?;

    let deformed = match mode {
        DeformMode::Lbs => evaluate_lbs_skinning(mesh, poses, binding)?,
        DeformMode::Dqs => evaluate_dqs_skinning(mesh, &rig.skeleton, poses, binding)?,
        DeformMode::DqsScaled => {
            evaluate_dqs_skinning_scaled(mesh, &rig.skeleton, poses, binding)?
        }
        DeformMode::Cor => {
            let centers = compute_cor_centers(mesh, binding, 0.1);
            evaluate_cor_skinning(mesh, poses, binding, &centers)?
        }
    };
    finalize_skinned_mesh_data(mesh, &deformed)
}

fn finalize_skinned_mesh_data(mesh: &PolyMesh, deformed: &[Vec3]) -> Result<MeshData, String> {
    let deformed_yup: Vec<Vec3> = deformed
        .iter()
        .map(|p| Vec3::from_array(z_up_to_y_up(FVec3::new(p.x as f64, p.y as f64, p.z as f64))))
        .collect();

    // Smooth normal accumulation over source PolyMesh vertex indices so welded corners share normals cleanly.
    let mut normal_acc = vec![Vec3::ZERO; deformed_yup.len()];
    let mut face_tris = Vec::with_capacity(mesh.faces.len());
    let mut est_indices = 0usize;
    let mut est_corners = 0usize;
    for fi in 0..mesh.faces.len() {
        let tris = mesh.triangulate_face_corners(fi);
        if tris.is_empty() {
            face_tris.push(Vec::new());
            continue;
        }
        let fverts = &mesh.faces[fi].verts;
        for [c0, c1, c2] in &tris {
            let (Some(&i0), Some(&i1), Some(&i2)) =
                (fverts.get(*c0), fverts.get(*c1), fverts.get(*c2))
            else {
                continue;
            };
            if i0 >= deformed_yup.len() || i1 >= deformed_yup.len() || i2 >= deformed_yup.len() {
                continue;
            }
            let fn_vec = (deformed_yup[i1] - deformed_yup[i0])
                .cross(deformed_yup[i2] - deformed_yup[i0]);
            if fn_vec.length_squared() > 1e-12 {
                normal_acc[i0] += fn_vec;
                normal_acc[i1] += fn_vec;
                normal_acc[i2] += fn_vec;
            }
        }
        est_indices += tris.len() * 3;
        est_corners += fverts.len();
        face_tris.push(tris);
    }

    let mut vertices = Vec::with_capacity(est_corners);
    let mut indices = Vec::with_capacity(est_indices);
    for (fi, face) in mesh.faces.iter().enumerate() {
        let tris = &face_tris[fi];
        if tris.is_empty() {
            continue;
        }
        let base_idx = vertices.len() as u32;
        for (ci, &vi) in face.verts.iter().enumerate() {
            let pos = deformed_yup
                .get(vi)
                .copied()
                .unwrap_or(Vec3::ZERO)
                .to_array();
            let n_raw = normal_acc.get(vi).copied().unwrap_or(Vec3::Y).normalize_or_zero();
            let n = if n_raw.length_squared() > 1e-6 {
                n_raw
            } else {
                Vec3::Y
            };
            let uv = face
                .uvs
                .get(ci)
                .copied()
                .map(|[u, v]| [u as f32, v as f32])
                .unwrap_or([0.0, 0.0]);
            vertices.push(Vertex {
                pos,
                normal: n.to_array(),
                smooth_normal: n.to_array(),
                uv,
                tangent: [1.0, 0.0, 0.0, 1.0],
            });
        }
        for &[c0, c1, c2] in tris {
            indices.push(base_idx + c0 as u32);
            indices.push(base_idx + c1 as u32);
            indices.push(base_idx + c2 as u32);
        }
    }

    let mut out = MeshData { vertices, indices };
    out.compute_welded_smooth_normals();
    out.compute_tangents();
    Ok(out)
}

/// Evaluates `rig` once and deforms `mesh` (`part_name`) into GPU-ready Y-up `MeshData`
/// preserving corner UVs, welded smooth outline normals, and recomputed tangents.
pub fn build_skinned_mesh_data(
    mesh: &PolyMesh,
    rig: &mut RigSystem,
    part_name: &str,
    use_dqs: bool,
) -> Result<MeshData, String> {
    let poses = rig.evaluate()?;
    build_skinned_mesh_data_with_poses(mesh, rig, &poses, part_name, use_dqs)
}

/// Evaluates a Rig-Pipe script transactionally against `meshes`, runs `rig.evaluate()` once,
/// and builds GPU-ready `MeshData` for every bound mesh part using volume-preserving DQS.
pub fn eval_rig_pipe_to_render_meshes(
    rig: &mut RigSystem,
    rig_script: &str,
    meshes: &BTreeMap<String, PolyMesh>,
) -> Result<(RigObservation, BTreeMap<String, MeshData>), String> {
    let obs = eval_rig_script_with_meshes(rig, rig_script, meshes)?;
    let poses = rig.evaluate()?;
    let mut rendered = BTreeMap::new();
    for part in rig.bindings.keys() {
        if let Some(poly) = meshes.get(part) {
            let md = build_skinned_mesh_data_for_rig_part(poly, rig, &poses, part)?;
            rendered.insert(part.clone(), md);
        }
    }
    Ok((obs, rendered))
}

fn push_glb_view(
    bin: &mut Vec<u8>,
    buffer_views: &mut Vec<serde_json::Value>,
    bytes: &[u8],
    target: Option<u32>,
) -> usize {
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let byte_offset = bin.len();
    bin.extend_from_slice(bytes);
    let idx = buffer_views.len();
    let mut v = serde_json::json!({
        "buffer": 0,
        "byteOffset": byte_offset,
        "byteLength": bytes.len(),
    });
    if let Some(t) = target {
        v["target"] = serde_json::json!(t);
    }
    buffer_views.push(v);
    idx
}

fn push_glb_png_texture(
    bin: &mut Vec<u8>,
    buffer_views: &mut Vec<serde_json::Value>,
    gltf_images: &mut Vec<serde_json::Value>,
    gltf_textures: &mut Vec<serde_json::Value>,
    w: u32,
    h: u32,
    pixels: &[u8],
    name: &str,
) -> Result<usize, String> {
    let png = render_gpu::encode_rgba_png(w, h, pixels.to_vec())?;
    let bv = push_glb_view(bin, buffer_views, &png, None);
    let img_idx = gltf_images.len();
    gltf_images.push(serde_json::json!({
        "name": name,
        "bufferView": bv,
        "mimeType": "image/png"
    }));
    let tex_idx = gltf_textures.len();
    gltf_textures.push(serde_json::json!({
        "sampler": 0,
        "source": img_idx
    }));
    Ok(tex_idx)
}

/// Optional sampled keyframe animation clip (glTF Y-up space) embedded into exported rigged `.glb` files.
#[derive(Debug, Clone)]
pub struct RigGlbAnimationClip {
    pub name: String,
    pub times: Vec<f32>,
    /// Per-bone local rotation quaternions (`[x, y, z, w]`) matching `times.len()`.
    pub bone_rotations: BTreeMap<String, Vec<[f32; 4]>>,
    /// Per-bone local translations (`[x, y, z]`) matching `times.len()`.
    pub bone_translations: BTreeMap<String, Vec<[f32; 3]>>,
}

/// One pre-evaluated deformed mesh part + PBR material maps for posed `.glb` export (e.g. Studio / Jolteon).
pub struct EvaluatedGlbPart<'a> {
    pub name: String,
    pub mesh: &'a MeshData,
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub baked_maps: Option<&'a material::BakedMaterialMaps>,
}

/// Exports ANY arbitrary `rigging::RigSystem` + bound Forma `PolyMesh` parts into a valid
/// binary glTF 2.0 `.glb` (with `nodes`, `skins`, `JOINTS_0`, `WEIGHTS_0`, `inverseBindMatrices`,
/// and a subtle idle animation track) — completely free of 22-bone humanoid lock-in!
pub fn export_arbitrary_rig_glb_bytes(
    meshes: &BTreeMap<String, PolyMesh>,
    rig: &RigSystem,
) -> Result<Vec<u8>, String> {
    export_arbitrary_rig_glb_with_materials_and_animation(meshes, rig, None, None)
}

/// Exports ANY arbitrary `rigging::RigSystem` + bound Forma `PolyMesh` parts into a valid
/// binary glTF 2.0 `.glb`, optionally embedding Material Core PBR PNG textures (`baseColorTexture`,
/// `metallicRoughnessTexture`, `occlusionTexture`, `normalTexture`, `emissiveTexture`) and a real
/// multi-bone keyframed animation clip from `SimulationWorld` / `CharacterActionSequence`.
pub fn export_arbitrary_rig_glb_with_materials_and_animation(
    meshes: &BTreeMap<String, PolyMesh>,
    rig: &RigSystem,
    baked_materials: Option<&BTreeMap<String, material::BakedMaterialMaps>>,
    animation: Option<&RigGlbAnimationClip>,
) -> Result<Vec<u8>, String> {
    use super::forma_bridge::z_up_to_y_up;
    use glam::Mat4;
    use serde_json::{json, Value};

    let bone_order = rig.skeleton.topo_order()?;
    if bone_order.is_empty() {
        return Err("export_arbitrary_rig_glb: skeleton has no bones".into());
    }
    if rig.bindings.is_empty() {
        return Err("export_arbitrary_rig_glb: rig has no bound meshes".into());
    }

    let bone_to_node: BTreeMap<String, usize> = bone_order
        .iter()
        .enumerate()
        .map(|(i, id)| (id.clone(), i))
        .collect();
    let mesh_node_idx = bone_order.len();

    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();

    // Global morph target names (union across bound parts' banks, in
    // first-appearance order; per-part banks are name-sorted BTreeMaps).
    let mut global_target_names: Vec<String> = Vec::new();
    for part_name in rig.bindings.keys() {
        if let Some(bank) = rig.shape_keys.get(part_name) {
            for tname in bank.targets.keys() {
                if !global_target_names.contains(tname) {
                    global_target_names.push(tname.clone());
                }
            }
        }
    }
    // Mesh-level morph weights: first part bank containing each target
    // wins (muted targets export weight 0).
    let morph_weights: Vec<f32> = global_target_names
        .iter()
        .map(|tname| {
            for part_name in rig.bindings.keys() {
                if let Some(bank) = rig.shape_keys.get(part_name) {
                    if let Some(t) = bank.targets.get(tname) {
                        return if t.mute { 0.0 } else { t.clamped_weight() };
                    }
                }
            }
            0.0
        })
        .collect();
    let vrm_presets: BTreeMap<String, Vec<usize>> = {
        let mut map: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, tname) in global_target_names.iter().enumerate() {
            if let Some(preset) = rigging::shapekeys::vrm_expression_for_arkit(tname) {
                map.entry(preset.to_string()).or_default().push(i);
            }
        }
        map
    };

    // Build primitives and glTF materials for every bound mesh part (converting Forma Z-up -> glTF Y-up).
    let mut primitives: Vec<Value> = Vec::new();
    let mut gltf_materials: Vec<Value> = Vec::new();
    // K-MAT18: glTF material extensions used by any exported material.
    let mut used_extensions: std::collections::BTreeSet<&'static str> = std::collections::BTreeSet::new();
    let mut gltf_images: Vec<Value> = Vec::new();
    let mut gltf_textures: Vec<Value> = Vec::new();
    for (part_name, binding) in &rig.bindings {
        let Some(poly) = meshes.get(part_name) else {
            continue;
        };
        if poly.verts.is_empty() || poly.faces.is_empty() {
            continue;
        }
        let pos_yup: Vec<[f32; 3]> = poly.verts.iter().map(|&v| z_up_to_y_up(v)).collect();
        let mut nrm_acc = vec![Vec3::ZERO; pos_yup.len()];
        let mut face_tris = Vec::with_capacity(poly.faces.len());
        let mut indices: Vec<u32> = Vec::with_capacity(poly.faces.len() * 6);
        let mut corner_positions: Vec<[f32; 3]> = Vec::new();
        let mut corner_uvs: Vec<[f32; 2]> = Vec::new();
        let mut corner_src_verts: Vec<usize> = Vec::new();

        for fi in 0..poly.faces.len() {
            let tris = poly.triangulate_face_corners(fi);
            if tris.is_empty() {
                face_tris.push(Vec::new());
                continue;
            }
            let fverts = &poly.faces[fi].verts;
            for [c0, c1, c2] in &tris {
                let (Some(&a), Some(&b), Some(&c)) =
                    (fverts.get(*c0), fverts.get(*c1), fverts.get(*c2))
                else {
                    continue;
                };
                if a >= pos_yup.len() || b >= pos_yup.len() || c >= pos_yup.len() {
                    continue;
                }
                let pa = Vec3::from_array(pos_yup[a]);
                let pb = Vec3::from_array(pos_yup[b]);
                let pc = Vec3::from_array(pos_yup[c]);
                let fn_ = (pb - pa).cross(pc - pa);
                nrm_acc[a] += fn_;
                nrm_acc[b] += fn_;
                nrm_acc[c] += fn_;
            }
            face_tris.push(tris);
        }

        for (fi, face) in poly.faces.iter().enumerate() {
            let tris = &face_tris[fi];
            if tris.is_empty() {
                continue;
            }
            let base_idx = corner_positions.len() as u32;
            for (ci, &vi) in face.verts.iter().enumerate() {
                corner_positions.push(pos_yup.get(vi).copied().unwrap_or([0.0; 3]));
                corner_uvs.push(
                    face.uvs
                        .get(ci)
                        .copied()
                        .map(|[u, v]| [u as f32, v as f32])
                        .unwrap_or([0.0, 0.0]),
                );
                corner_src_verts.push(vi);
            }
            for &[c0, c1, c2] in tris {
                indices.push(base_idx + c0 as u32);
                indices.push(base_idx + c1 as u32);
                indices.push(base_idx + c2 as u32);
            }
        }
        if indices.is_empty() || corner_positions.is_empty() {
            continue;
        }

        let nv = corner_positions.len();
        let mut corner_normals: Vec<[f32; 3]> = Vec::with_capacity(nv);
        let mut pmin = [f32::INFINITY; 3];
        let mut pmax = [f32::NEG_INFINITY; 3];
        let mut pos_bytes = Vec::with_capacity(nv * 12);
        let mut nrm_bytes = Vec::with_capacity(nv * 12);
        let mut uv_bytes = Vec::with_capacity(nv * 8);
        let mut jnt_bytes = Vec::with_capacity(nv * 8);
        let mut wgt_bytes = Vec::with_capacity(nv * 16);

        for ci in 0..nv {
            let p = corner_positions[ci];
            let vi = corner_src_verts[ci];
            for k in 0..3 {
                pmin[k] = pmin[k].min(p[k]);
                pmax[k] = pmax[k].max(p[k]);
                pos_bytes.extend_from_slice(&p[k].to_le_bytes());
            }
            let n = nrm_acc.get(vi).copied().unwrap_or(Vec3::Y).normalize_or_zero();
            let n = if n.length_squared() > 1e-6 {
                n
            } else {
                Vec3::Y
            };
            let na = n.to_array();
            corner_normals.push(na);
            for k in 0..3 {
                nrm_bytes.extend_from_slice(&na[k].to_le_bytes());
            }
            let uv = corner_uvs[ci];
            uv_bytes.extend_from_slice(&uv[0].to_le_bytes());
            uv_bytes.extend_from_slice(&uv[1].to_le_bytes());

            let vw = binding
                .vertex_weights
                .get(vi)
                .copied()
                .unwrap_or(rigging::VertexWeights {
                    bones: [0; 4],
                    weights: [1.0, 0.0, 0.0, 0.0],
                });
            let mut j4 = [0u16; 4];
            let mut w4 = vw.weights;
            let mut wsum = 0.0f32;
            for slot in 0..4 {
                let bname = binding.bone_names.get(vw.bones[slot]);
                let joint_idx = bname
                    .and_then(|bn| bone_to_node.get(bn).copied())
                    .unwrap_or(0);
                j4[slot] = joint_idx as u16;
                wsum += w4[slot];
            }
            if wsum > 1e-6 {
                for w in &mut w4 {
                    *w /= wsum;
                }
            } else {
                w4 = [1.0, 0.0, 0.0, 0.0];
            }
            for j in j4 {
                jnt_bytes.extend_from_slice(&j.to_le_bytes());
            }
            for w in w4 {
                wgt_bytes.extend_from_slice(&w.to_le_bytes());
            }
        }
        let corner_tangents =
            compute_uv_tangents(&corner_positions, &corner_normals, &corner_uvs, &indices);
        let mut tan_bytes = Vec::with_capacity(nv * 16);
        for t in &corner_tangents {
            for f in t {
                tan_bytes.extend_from_slice(&f.to_le_bytes());
            }
        }
        let mut idx_bytes = Vec::with_capacity(indices.len() * 4);
        for i in &indices {
            idx_bytes.extend_from_slice(&i.to_le_bytes());
        }

        let bv_pos = push_glb_view(&mut bin, &mut buffer_views, &pos_bytes, Some(34962));
        let acc_pos = accessors.len();
        accessors.push(json!({
            "bufferView": bv_pos,
            "componentType": 5126,
            "count": nv,
            "type": "VEC3",
            "min": pmin,
            "max": pmax
        }));

        let bv_nrm = push_glb_view(&mut bin, &mut buffer_views, &nrm_bytes, Some(34962));
        let acc_nrm = accessors.len();
        accessors.push(json!({
            "bufferView": bv_nrm,
            "componentType": 5126,
            "count": nv,
            "type": "VEC3"
        }));

        let bv_uv = push_glb_view(&mut bin, &mut buffer_views, &uv_bytes, Some(34962));
        let acc_uv = accessors.len();
        accessors.push(json!({
            "bufferView": bv_uv,
            "componentType": 5126,
            "count": nv,
            "type": "VEC2"
        }));

        let bv_tan = push_glb_view(&mut bin, &mut buffer_views, &tan_bytes, Some(34962));
        let acc_tan = accessors.len();
        accessors.push(json!({
            "bufferView": bv_tan,
            "componentType": 5126,
            "count": nv,
            "type": "VEC4"
        }));

        let bv_jnt = push_glb_view(&mut bin, &mut buffer_views, &jnt_bytes, Some(34962));
        let acc_jnt = accessors.len();
        accessors.push(json!({
            "bufferView": bv_jnt,
            "componentType": 5123,
            "count": nv,
            "type": "VEC4"
        }));

        let bv_wgt = push_glb_view(&mut bin, &mut buffer_views, &wgt_bytes, Some(34962));
        let acc_wgt = accessors.len();
        accessors.push(json!({
            "bufferView": bv_wgt,
            "componentType": 5126,
            "count": nv,
            "type": "VEC4"
        }));

        // Morph targets (kernel parity K-RIG24): POSITION + NORMAL deltas
        // per global target name (union across parts, zero-filled where a
        // part lacks the target), in corner-vertex order.
        let morph_bank = rig.shape_keys.get(part_name);
        let mut prim_targets: Vec<Value> = Vec::new();
        if !global_target_names.is_empty() {
            // Source-vertex triangles for morphed-normal computation.
            let mut src_tris: Vec<[usize; 3]> = Vec::new();
            for (fi, face) in poly.faces.iter().enumerate() {
                for &[c0, c1, c2] in &face_tris[fi] {
                    src_tris.push([face.verts[c0], face.verts[c1], face.verts[c2]]);
                }
            }
            let base_normals_yup = rigging::shapekeys::shape_key_vertex_normals(
                &pos_yup,
                &src_tris,
            );
            for tname in &global_target_names {
                let morph = morph_bank.and_then(|bank| {
                    bank.targets
                        .get(tname)
                        .map(|t| (bank.gltf_morph_targets(pos_yup.len()), t))
                });
                let (mut tpos_bytes, mut tnrm_bytes) = (Vec::with_capacity(nv * 12), Vec::with_capacity(nv * 12));
                let mut tmin = [f32::INFINITY; 3];
                let mut tmax = [f32::NEG_INFINITY; 3];
                let morphed_normals: Vec<[f32; 3]> = match &morph {
                    Some((targets, _)) => {
                        let target = targets.iter().find(|t| &t.name == tname).unwrap();
                        let morphed_pos: Vec<[f32; 3]> = pos_yup
                            .iter()
                            .zip(&target.positions)
                            .map(|(p, d)| {
                                let dy = z_up_to_y_up(geometry::core::math::Vec3::new(
                                    d[0] as f64,
                                    d[1] as f64,
                                    d[2] as f64,
                                ));
                                [p[0] + dy[0] as f32, p[1] + dy[1] as f32, p[2] + dy[2] as f32]
                            })
                            .collect();
                        rigging::shapekeys::shape_key_vertex_normals(&morphed_pos, &src_tris)
                    }
                    None => Vec::new(),
                };
                for ci in 0..nv {
                    let vi = corner_src_verts[ci];
                    let delta_yup: [f32; 3] = match &morph {
                        Some((targets, _)) => {
                            let target = targets.iter().find(|t| &t.name == tname).unwrap();
                            let d = target.positions.get(vi).copied().unwrap_or([0.0; 3]);
                            let dy = z_up_to_y_up(geometry::core::math::Vec3::new(
                                d[0] as f64,
                                d[1] as f64,
                                d[2] as f64,
                            ));
                            [dy[0] as f32, dy[1] as f32, dy[2] as f32]
                        }
                        None => [0.0; 3],
                    };
                    for k in 0..3 {
                        tmin[k] = tmin[k].min(delta_yup[k]);
                        tmax[k] = tmax[k].max(delta_yup[k]);
                        tpos_bytes.extend_from_slice(&delta_yup[k].to_le_bytes());
                    }
                    let nd: [f32; 3] = if morphed_normals.is_empty() {
                        [0.0; 3]
                    } else {
                        let mn = morphed_normals[vi];
                        let bn = base_normals_yup
                            .get(vi)
                            .copied()
                            .unwrap_or([0.0, 1.0, 0.0]);
                        [mn[0] - bn[0], mn[1] - bn[1], mn[2] - bn[2]]
                    };
                    for k in 0..3 {
                        tnrm_bytes.extend_from_slice(&nd[k].to_le_bytes());
                    }
                }
                let bv_tpos = push_glb_view(&mut bin, &mut buffer_views, &tpos_bytes, Some(34962));
                let acc_tpos = accessors.len();
                accessors.push(json!({
                    "bufferView": bv_tpos,
                    "componentType": 5126,
                    "count": nv,
                    "type": "VEC3",
                    "min": if tmin.iter().all(|v| v.is_finite()) { tmin } else { [0.0, 0.0, 0.0] },
                    "max": if tmax.iter().all(|v| v.is_finite()) { tmax } else { [0.0, 0.0, 0.0] }
                }));
                let bv_tnrm = push_glb_view(&mut bin, &mut buffer_views, &tnrm_bytes, Some(34962));
                let acc_tnrm = accessors.len();
                accessors.push(json!({
                    "bufferView": bv_tnrm,
                    "componentType": 5126,
                    "count": nv,
                    "type": "VEC3"
                }));
                prim_targets.push(json!({ "POSITION": acc_tpos, "NORMAL": acc_tnrm }));
            }
        }

        let bv_idx = push_glb_view(&mut bin, &mut buffer_views, &idx_bytes, Some(34963));
        let acc_idx = accessors.len();
        accessors.push(json!({
            "bufferView": bv_idx,
            "componentType": 5125,
            "count": indices.len(),
            "type": "SCALAR"
        }));

        let dom_mat = poly
            .faces
            .first()
            .and_then(|f| poly.materials.get(f.mat_id as usize))
            .or_else(|| poly.materials.first());
        let mat_idx = gltf_materials.len();
        let baked_opt = baked_materials.and_then(|m| m.get(part_name));
        if let Some(maps) = baked_opt {
            let albedo_tex = push_glb_png_texture(
                &mut bin,
                &mut buffer_views,
                &mut gltf_images,
                &mut gltf_textures,
                maps.albedo.width,
                maps.albedo.height,
                &maps.albedo.pixels,
                &format!("{part_name}_albedo"),
            )?;
            let orm_tex = push_glb_png_texture(
                &mut bin,
                &mut buffer_views,
                &mut gltf_images,
                &mut gltf_textures,
                maps.orm.width,
                maps.orm.height,
                &maps.orm.pixels,
                &format!("{part_name}_orm"),
            )?;
            let normal_tex = push_glb_png_texture(
                &mut bin,
                &mut buffer_views,
                &mut gltf_images,
                &mut gltf_textures,
                maps.normal.width,
                maps.normal.height,
                &maps.normal.pixels,
                &format!("{part_name}_normal"),
            )?;
            let double_sided = dom_mat.map(|m| m.double_sided).unwrap_or(false);
            let mut mat_json = json!({
                "name": part_name,
                "pbrMetallicRoughness": {
                    "baseColorFactor": [1.0, 1.0, 1.0, 1.0],
                    "baseColorTexture": { "index": albedo_tex },
                    "metallicFactor": 1.0,
                    "roughnessFactor": 1.0,
                    "metallicRoughnessTexture": { "index": orm_tex }
                },
                "normalTexture": { "index": normal_tex, "scale": 1.0 },
                "occlusionTexture": { "index": orm_tex, "strength": 1.0 },
                "doubleSided": double_sided,
                "alphaMode": "OPAQUE"
            });
            if let Some(ref em) = maps.emissive {
                let em_tex = push_glb_png_texture(
                    &mut bin,
                    &mut buffer_views,
                    &mut gltf_images,
                    &mut gltf_textures,
                    em.width,
                    em.height,
                    &em.pixels,
                    &format!("{part_name}_emissive"),
                )?;
                mat_json["emissiveTexture"] = json!({ "index": em_tex });
                mat_json["emissiveFactor"] = json!([1.0, 1.0, 1.0]);
            }
            if let Some(m) = dom_mat {
                if let Some(exts) =
                    geometry::core::export::material_extensions_json(m, &mut used_extensions)
                {
                    mat_json["extensions"] = exts;
                }
            }
            gltf_materials.push(mat_json);
        } else if let Some(m) = dom_mat {
            let srgb_to_lin = |c: f32| {
                let c = c.clamp(0.0, 1.0);
                if c <= 0.040_45 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            let alpha_mode = if m.color[3] < 0.999 { "BLEND" } else { "OPAQUE" };
            let emissive_lin = [
                srgb_to_lin(m.emissive[0]),
                srgb_to_lin(m.emissive[1]),
                srgb_to_lin(m.emissive[2]),
            ];
            let mut plain_json = json!({
                "name": m.name,
                "pbrMetallicRoughness": {
                    "baseColorFactor": [
                        srgb_to_lin(m.color[0]),
                        srgb_to_lin(m.color[1]),
                        srgb_to_lin(m.color[2]),
                        m.color[3]
                    ],
                    "metallicFactor": m.metallic,
                    "roughnessFactor": m.roughness
                },
                "doubleSided": m.double_sided,
                "alphaMode": alpha_mode
            });
            if m.emissive.iter().any(|c| *c > 1e-6) {
                plain_json["emissiveFactor"] = json!(emissive_lin);
            }
            if let Some(exts) =
                geometry::core::export::material_extensions_json(m, &mut used_extensions)
            {
                plain_json["extensions"] = exts;
            }
            gltf_materials.push(plain_json);
        } else {
            gltf_materials.push(json!({
                "name": part_name,
                "pbrMetallicRoughness": {
                    "baseColorFactor": [0.8, 0.8, 0.8, 1.0],
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.6
                }
            }));
        }

        let mut prim_json = json!({
            "attributes": {
                "POSITION": acc_pos,
                "NORMAL": acc_nrm,
                "TEXCOORD_0": acc_uv,
                "TANGENT": acc_tan,
                "JOINTS_0": acc_jnt,
                "WEIGHTS_0": acc_wgt
            },
            "indices": acc_idx,
            "material": mat_idx,
            "mode": 4
        });
        if !prim_targets.is_empty() {
            prim_json["targets"] = json!(prim_targets);
        }
        primitives.push(prim_json);
    }

    if primitives.is_empty() {
        return Err("export_arbitrary_rig_glb: no non-empty bound meshes found".into());
    }

    // Build joint nodes + exact inverseBindMatrices (converting bone head Z-up -> glTF Y-up).
    let mut children_map: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut root_joints: Vec<usize> = Vec::new();
    let mut ibm_bytes: Vec<u8> = Vec::with_capacity(bone_order.len() * 64);

    let head_yup = |id: &str| -> Vec3 {
        let h = rig.skeleton.bones[id].head;
        let arr = z_up_to_y_up(geometry::core::math::Vec3::new(
            h.x as f64, h.y as f64, h.z as f64,
        ));
        Vec3::from_array(arr)
    };

    for (idx, id) in bone_order.iter().enumerate() {
        let bone = &rig.skeleton.bones[id];
        if let Some(ref pid) = bone.parent {
            if let Some(&pidx) = bone_to_node.get(pid) {
                children_map.entry(pidx).or_default().push(idx);
            } else {
                root_joints.push(idx);
            }
        } else {
            root_joints.push(idx);
        }
        let ibm = Mat4::from_translation(-head_yup(id));
        for col in ibm.to_cols_array() {
            ibm_bytes.extend_from_slice(&col.to_le_bytes());
        }
    }

    let bv_ibm = push_glb_view(&mut bin, &mut buffer_views, &ibm_bytes, None);
    let acc_ibm = accessors.len();
    accessors.push(json!({
        "bufferView": bv_ibm,
        "componentType": 5126,
        "count": bone_order.len(),
        "type": "MAT4"
    }));

    let mut nodes: Vec<Value> = Vec::with_capacity(bone_order.len() + 1);
    for (idx, id) in bone_order.iter().enumerate() {
        let bone = &rig.skeleton.bones[id];
        let my_h = head_yup(id);
        let local_t = if let Some(ref pid) = bone.parent {
            my_h - head_yup(pid)
        } else {
            my_h
        };
        let mut node = json!({
            "name": id,
            "translation": [local_t.x, local_t.y, local_t.z]
        });
        if let Some(ch) = children_map.get(&idx) {
            node["children"] = json!(ch);
        }
        nodes.push(node);
    }
    nodes.push(json!({
        "name": "arbitrary_rig_mesh",
        "mesh": 0,
        "skin": 0
    }));

    // Build glTF animations: embed real sampled SimulationWorld/CharacterActionSequence tracks when provided,
    // otherwise fall back to a 2-keyframe idle clip on the distal joint.
    let mut anim_channels: Vec<Value> = Vec::new();
    let mut anim_samplers: Vec<Value> = Vec::new();
    let mut anim_name = "idle".to_string();

    if let Some(clip) = animation.filter(|c| c.times.len() >= 2) {
        let mut t_bytes = Vec::with_capacity(clip.times.len() * 4);
        let mut t_min = f32::INFINITY;
        let mut t_max = f32::NEG_INFINITY;
        for &t in &clip.times {
            t_min = t_min.min(t);
            t_max = t_max.max(t);
            t_bytes.extend_from_slice(&t.to_le_bytes());
        }
        let bv_t = push_glb_view(&mut bin, &mut buffer_views, &t_bytes, None);
        let acc_t = accessors.len();
        accessors.push(json!({
            "bufferView": bv_t,
            "componentType": 5126,
            "count": clip.times.len(),
            "type": "SCALAR",
            "min": [t_min],
            "max": [t_max]
        }));
        anim_name = clip.name.clone();

        for (bone_name, rots) in &clip.bone_rotations {
            let Some(&node_idx) = bone_to_node.get(bone_name) else {
                continue;
            };
            if rots.len() != clip.times.len() {
                continue;
            }
            let mut r_bytes = Vec::with_capacity(rots.len() * 16);
            for q in rots {
                for f in q {
                    r_bytes.extend_from_slice(&f.to_le_bytes());
                }
            }
            let bv_r = push_glb_view(&mut bin, &mut buffer_views, &r_bytes, None);
            let acc_r = accessors.len();
            accessors.push(json!({
                "bufferView": bv_r,
                "componentType": 5126,
                "count": rots.len(),
                "type": "VEC4"
            }));
            let sampler_idx = anim_samplers.len();
            anim_samplers.push(json!({
                "input": acc_t,
                "interpolation": "LINEAR",
                "output": acc_r
            }));
            anim_channels.push(json!({
                "sampler": sampler_idx,
                "target": { "node": node_idx, "path": "rotation" }
            }));
        }

        for (bone_name, trans) in &clip.bone_translations {
            let Some(&node_idx) = bone_to_node.get(bone_name) else {
                continue;
            };
            if trans.len() != clip.times.len() {
                continue;
            }
            let mut p_bytes = Vec::with_capacity(trans.len() * 12);
            for p in trans {
                for f in p {
                    p_bytes.extend_from_slice(&f.to_le_bytes());
                }
            }
            let bv_p = push_glb_view(&mut bin, &mut buffer_views, &p_bytes, None);
            let acc_p = accessors.len();
            accessors.push(json!({
                "bufferView": bv_p,
                "componentType": 5126,
                "count": trans.len(),
                "type": "VEC3"
            }));
            let sampler_idx = anim_samplers.len();
            anim_samplers.push(json!({
                "input": acc_t,
                "interpolation": "LINEAR",
                "output": acc_p
            }));
            anim_channels.push(json!({
                "sampler": sampler_idx,
                "target": { "node": node_idx, "path": "translation" }
            }));
        }
    }

    if anim_channels.is_empty() {
        let anim_node = bone_order.len().saturating_sub(1);
        let times: [f32; 2] = [0.0, 1.0];
        let mut t_bytes = Vec::with_capacity(8);
        for t in times {
            t_bytes.extend_from_slice(&t.to_le_bytes());
        }
        let q0 = glam::Quat::IDENTITY;
        let q1 = glam::Quat::from_rotation_z(0.28);
        let mut r_bytes = Vec::with_capacity(32);
        for q in [q0, q1] {
            for f in [q.x, q.y, q.z, q.w] {
                r_bytes.extend_from_slice(&f.to_le_bytes());
            }
        }
        let bv_t = push_glb_view(&mut bin, &mut buffer_views, &t_bytes, None);
        let acc_t = accessors.len();
        accessors.push(json!({
            "bufferView": bv_t,
            "componentType": 5126,
            "count": 2,
            "type": "SCALAR",
            "min": [0.0],
            "max": [1.0]
        }));
        let bv_r = push_glb_view(&mut bin, &mut buffer_views, &r_bytes, None);
        let acc_r = accessors.len();
        accessors.push(json!({
            "bufferView": bv_r,
            "componentType": 5126,
            "count": 2,
            "type": "VEC4"
        }));
        anim_samplers.push(json!({ "input": acc_t, "interpolation": "LINEAR", "output": acc_r }));
        anim_channels.push(json!({
            "sampler": 0,
            "target": { "node": anim_node, "path": "rotation" }
        }));
    }

    let mut scene_nodes = root_joints;
    scene_nodes.push(mesh_node_idx);
    let joint_indices: Vec<usize> = (0..bone_order.len()).collect();

    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let mut gltf_json = json!({
        "asset": { "version": "2.0", "generator": "AetheriaNexus rig_core_bridge" },
        "scene": 0,
        "scenes": [{ "nodes": scene_nodes }],
        "nodes": nodes,
        "materials": gltf_materials,
        "meshes": [{
            "name": "arbitrary_rig_mesh",
            "primitives": primitives,
            "weights": morph_weights,
            "extras": {
                "targetNames": global_target_names,
                "vrmExpressionPresets": vrm_presets,
            }
        }],
        "skins": [{
            "name": "arbitrary_rig_skin",
            "inverseBindMatrices": acc_ibm,
            "joints": joint_indices,
            "skeleton": 0
        }],
        "animations": [{
            "name": anim_name,
            "channels": anim_channels,
            "samplers": anim_samplers
        }],
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{ "byteLength": bin.len() }]
    });
    if !gltf_textures.is_empty() {
        gltf_json["samplers"] = json!([{
            "magFilter": 9729,
            "minFilter": 9987,
            "wrapS": 10497,
            "wrapT": 10497
        }]);
        gltf_json["images"] = json!(gltf_images);
        gltf_json["textures"] = json!(gltf_textures);
    }
    if !used_extensions.is_empty() {
        gltf_json["extensionsUsed"] =
            json!(used_extensions.iter().copied().collect::<Vec<_>>());
    }

    let mut json_bytes = serde_json::to_vec(&gltf_json)
        .map_err(|e| format!("export_arbitrary_rig_glb json error: {e}"))?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes()); // JSON
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E4942u32.to_le_bytes()); // BIN
    glb.extend_from_slice(&bin);
    Ok(glb)
}

/// Exports pre-evaluated deformed `MeshData` parts (already in glTF Y-up meters) together with
/// embedded Material Core PBR PNG textures (`albedo`, `orm`, `normal`, `emissive`) into a binary glTF 2.0 `.glb`.
/// Used for posed-frame `.glb` export AND `JolteonCpu` offline lookdev parity.
pub fn export_evaluated_parts_glb_bytes(parts: &[EvaluatedGlbPart<'_>]) -> Result<Vec<u8>, String> {
    use serde_json::{json, Value};

    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut gltf_materials: Vec<Value> = Vec::new();
    let mut gltf_images: Vec<Value> = Vec::new();
    let mut gltf_textures: Vec<Value> = Vec::new();
    let mut primitives: Vec<Value> = Vec::new();

    let srgb_to_lin = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };

    for part in parts {
        if part.mesh.vertices.is_empty() || part.mesh.indices.is_empty() {
            continue;
        }
        let nv = part.mesh.vertices.len();
        let mut pmin = [f32::INFINITY; 3];
        let mut pmax = [f32::NEG_INFINITY; 3];
        let mut pos_bytes = Vec::with_capacity(nv * 12);
        let mut nrm_bytes = Vec::with_capacity(nv * 12);
        let mut uv_bytes = Vec::with_capacity(nv * 8);
        let mut tan_bytes = Vec::with_capacity(nv * 16);
        for v in &part.mesh.vertices {
            for k in 0..3 {
                pmin[k] = pmin[k].min(v.pos[k]);
                pmax[k] = pmax[k].max(v.pos[k]);
                pos_bytes.extend_from_slice(&v.pos[k].to_le_bytes());
                nrm_bytes.extend_from_slice(&v.normal[k].to_le_bytes());
            }
            uv_bytes.extend_from_slice(&v.uv[0].to_le_bytes());
            uv_bytes.extend_from_slice(&v.uv[1].to_le_bytes());
            for f in v.tangent {
                tan_bytes.extend_from_slice(&f.to_le_bytes());
            }
        }
        let mut idx_bytes = Vec::with_capacity(part.mesh.indices.len() * 4);
        for &i in &part.mesh.indices {
            idx_bytes.extend_from_slice(&i.to_le_bytes());
        }

        let bv_pos = push_glb_view(&mut bin, &mut buffer_views, &pos_bytes, Some(34962));
        let acc_pos = accessors.len();
        accessors.push(json!({
            "bufferView": bv_pos,
            "componentType": 5126,
            "count": nv,
            "type": "VEC3",
            "min": pmin,
            "max": pmax
        }));

        let bv_nrm = push_glb_view(&mut bin, &mut buffer_views, &nrm_bytes, Some(34962));
        let acc_nrm = accessors.len();
        accessors.push(json!({
            "bufferView": bv_nrm,
            "componentType": 5126,
            "count": nv,
            "type": "VEC3"
        }));

        let bv_uv = push_glb_view(&mut bin, &mut buffer_views, &uv_bytes, Some(34962));
        let acc_uv = accessors.len();
        accessors.push(json!({
            "bufferView": bv_uv,
            "componentType": 5126,
            "count": nv,
            "type": "VEC2"
        }));

        let bv_tan = push_glb_view(&mut bin, &mut buffer_views, &tan_bytes, Some(34962));
        let acc_tan = accessors.len();
        accessors.push(json!({
            "bufferView": bv_tan,
            "componentType": 5126,
            "count": nv,
            "type": "VEC4"
        }));

        let bv_idx = push_glb_view(&mut bin, &mut buffer_views, &idx_bytes, Some(34963));
        let acc_idx = accessors.len();
        accessors.push(json!({
            "bufferView": bv_idx,
            "componentType": 5125,
            "count": part.mesh.indices.len(),
            "type": "SCALAR"
        }));

        let mat_idx = gltf_materials.len();
        if let Some(maps) = part.baked_maps {
            let albedo_tex = push_glb_png_texture(
                &mut bin,
                &mut buffer_views,
                &mut gltf_images,
                &mut gltf_textures,
                maps.albedo.width,
                maps.albedo.height,
                &maps.albedo.pixels,
                &format!("{}_albedo", part.name),
            )?;
            let orm_tex = push_glb_png_texture(
                &mut bin,
                &mut buffer_views,
                &mut gltf_images,
                &mut gltf_textures,
                maps.orm.width,
                maps.orm.height,
                &maps.orm.pixels,
                &format!("{}_orm", part.name),
            )?;
            let normal_tex = push_glb_png_texture(
                &mut bin,
                &mut buffer_views,
                &mut gltf_images,
                &mut gltf_textures,
                maps.normal.width,
                maps.normal.height,
                &maps.normal.pixels,
                &format!("{}_normal", part.name),
            )?;
            let mut mat_json = json!({
                "name": part.name,
                "pbrMetallicRoughness": {
                    "baseColorFactor": [1.0, 1.0, 1.0, 1.0],
                    "baseColorTexture": { "index": albedo_tex },
                    "metallicFactor": 1.0,
                    "roughnessFactor": 1.0,
                    "metallicRoughnessTexture": { "index": orm_tex }
                },
                "normalTexture": { "index": normal_tex, "scale": 1.0 },
                "occlusionTexture": { "index": orm_tex, "strength": 1.0 },
                "alphaMode": "OPAQUE"
            });
            if let Some(ref em) = maps.emissive {
                let em_tex = push_glb_png_texture(
                    &mut bin,
                    &mut buffer_views,
                    &mut gltf_images,
                    &mut gltf_textures,
                    em.width,
                    em.height,
                    &em.pixels,
                    &format!("{}_emissive", part.name),
                )?;
                mat_json["emissiveTexture"] = json!({ "index": em_tex });
                mat_json["emissiveFactor"] = json!([1.0, 1.0, 1.0]);
            }
            gltf_materials.push(mat_json);
        } else {
            let alpha_mode = if part.base_color[3] < 0.999 { "BLEND" } else { "OPAQUE" };
            gltf_materials.push(json!({
                "name": part.name,
                "pbrMetallicRoughness": {
                    "baseColorFactor": [
                        srgb_to_lin(part.base_color[0]),
                        srgb_to_lin(part.base_color[1]),
                        srgb_to_lin(part.base_color[2]),
                        part.base_color[3]
                    ],
                    "metallicFactor": part.metallic,
                    "roughnessFactor": part.roughness
                },
                "emissiveFactor": part.emissive,
                "alphaMode": alpha_mode
            }));
        }

        primitives.push(json!({
            "attributes": {
                "POSITION": acc_pos,
                "NORMAL": acc_nrm,
                "TEXCOORD_0": acc_uv,
                "TANGENT": acc_tan
            },
            "indices": acc_idx,
            "material": mat_idx,
            "mode": 4
        }));
    }

    if primitives.is_empty() {
        return Err("export_evaluated_parts_glb: no non-empty meshes found".into());
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let mut gltf_json = json!({
        "asset": { "version": "2.0", "generator": "AetheriaNexus rig_core_bridge" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "evaluated_character", "mesh": 0 }],
        "materials": gltf_materials,
        "meshes": [{ "name": "evaluated_character_mesh", "primitives": primitives }],
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{ "byteLength": bin.len() }]
    });
    if !gltf_textures.is_empty() {
        gltf_json["samplers"] = json!([{
            "magFilter": 9729,
            "minFilter": 9987,
            "wrapS": 10497,
            "wrapT": 10497
        }]);
        gltf_json["images"] = json!(gltf_images);
        gltf_json["textures"] = json!(gltf_textures);
    }

    let mut json_bytes = serde_json::to_vec(&gltf_json)
        .map_err(|e| format!("export_evaluated_parts_glb json error: {e}"))?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E4942u32.to_le_bytes());
    glb.extend_from_slice(&bin);
    Ok(glb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::glb_reader::LoadedGltfModel;
    use geometry::core::math::Vec3 as FVec3;
    use geometry::core::primitives::make_cylinder;
    use rigging::{bind_forma_mesh_geodesic_voxel, RigBone};

    #[test]
    fn arbitrary_non_humanoid_rig_exports_and_verifies_skinned_glb() {
        // Non-humanoid 3-bone dragon tail built in Forma Core + bound via BoneDry GVB
        let mut tail = make_cylinder(0.10, 1.2, 16, 1);
        tail.translate(FVec3::new(0.0, 0.0, 0.6));
        let mut meshes = BTreeMap::new();
        meshes.insert("dragon_tail".to_string(), tail.clone());

        let mut rig = RigSystem::new();
        rig.skeleton
            .add_bone(RigBone::new(
                "tail_0",
                None,
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 0.4),
            ))
            .unwrap();
        rig.skeleton
            .add_bone(RigBone::new(
                "tail_1",
                Some("tail_0".into()),
                Vec3::new(0.0, 0.0, 0.4),
                Vec3::new(0.0, 0.0, 0.8),
            ))
            .unwrap();
        rig.skeleton
            .add_bone(RigBone::new(
                "tail_2",
                Some("tail_1".into()),
                Vec3::new(0.0, 0.0, 0.8),
                Vec3::new(0.0, 0.0, 1.2),
            ))
            .unwrap();
        let binding =
            bind_forma_mesh_geodesic_voxel("dragon_tail", &tail, &rig.skeleton, None, 20, 3.0)
                .expect("GVB bind");
        rig.bindings.insert("dragon_tail".into(), binding);

        let glb = export_arbitrary_rig_glb_bytes(&meshes, &rig).expect("arbitrary rig glb");
        assert_eq!(&glb[0..4], b"glTF");
        let parsed =
            LoadedGltfModel::load_from_bytes(&glb, "dragon_tail.glb").expect("reimport verify");
        assert_eq!(parsed.skins.len(), 1);
        assert_eq!(parsed.skins[0].joints.len(), 3);
        assert_eq!(parsed.skins[0].inverse_bind_matrices.len(), 3);
        let prim = &parsed.meshes[0].primitives[0];
        assert!(prim.positions.len() > 30);
        for w in &prim.weights {
            let sum = w[0] + w[1] + w[2] + w[3];
            assert!((sum - 1.0).abs() < 1e-3, "non-unit weight sum: {sum}");
        }
    }

    #[test]
    fn glb_export_includes_morph_targets_and_vrm_presets() {
        use rigging::shapekeys::{ShapeKeyBank, ShapeKeyDelta};
        let mut rig = rigging::RigSystem::new();
        rig.skeleton
            .add_bone(rigging::RigBone::new(
                "root",
                None,
                Vec3::ZERO,
                Vec3::new(0.0, 0.0, 1.0),
            ))
            .unwrap();
        let mut mesh = PolyMesh::new();
        for p in [(0.0f64, 0.0f64, 0.0f64), (1.0, 0.0, 0.0), (0.0, 1.0, 0.0)] {
            mesh.add_vert(geometry::core::math::Vec3::new(p.0, p.1, p.2));
        }
        mesh.faces.push(geometry::core::model::mesh::Face::new(
            vec![0usize, 1, 2].into_iter().collect::<Vec<usize>>(),
            0,
            1,
        ));
        let binding = rigging::SkinBinding {
            part_name: "p".into(),
            bone_names: vec!["root".into()],
            vertex_weights: vec![
                rigging::VertexWeights { bones: [0; 4], weights: [1.0, 0.0, 0.0, 0.0] };
                3
            ],
        };
        rig.bindings.insert("p".into(), binding);
        let mut bank = ShapeKeyBank::new();
        bank.insert_target(
            "jawOpen",
            vec![ShapeKeyDelta {
                vertex_index: 0,
                offset: [0.0, 0.0, 0.5],
            }],
        );
        bank.set_weight("jawOpen", 0.5);
        rig.shape_keys.insert("p".into(), bank);

        let mut meshes = BTreeMap::new();
        meshes.insert("p".to_string(), mesh);
        let glb = export_arbitrary_rig_glb_bytes(&meshes, &rig).unwrap();
        // Parse the JSON chunk.
        let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let json: serde_json::Value =
            serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
        let prim = &json["meshes"][0]["primitives"][0];
        let targets = prim["targets"].as_array().expect("primitive targets present");
        assert_eq!(targets.len(), 1);
        assert!(targets[0].get("POSITION").is_some(), "morph POSITION accessor");
        assert!(targets[0].get("NORMAL").is_some(), "morph NORMAL accessor");
        assert_eq!(json["meshes"][0]["weights"], serde_json::json!([0.5]));
        assert_eq!(
            json["meshes"][0]["extras"]["targetNames"],
            serde_json::json!(["jawOpen"])
        );
        assert_eq!(
            json["meshes"][0]["extras"]["vrmExpressionPresets"]["aa"],
            serde_json::json!([0])
        );
        // Morph POSITION min/max present (required by glTF spec).
        let acc_idx = targets[0]["POSITION"].as_u64().unwrap() as usize;
        let acc = &json["accessors"][acc_idx];
        assert!(acc.get("min").is_some() && acc.get("max").is_some(), "morph acc bounds: {acc}");
    }

    #[test]
    fn kmot_mat18_rig_glb_emits_khr_material_extensions() {
        // K-MAT18: clearcoat car paint + transmission glass + MToon character
        // material extensions must land in the rig GLB JSON with
        // extensionsUsed registration.
        let mut mesh = make_cylinder(0.10, 1.2, 12, 1);
        mesh.materials = vec![geometry::core::mesh::Material {
            name: "car_paint".into(),
            color: [0.8, 0.05, 0.05, 1.0],
            metallic: 0.9,
            roughness: 0.35,
            emissive: [0.0, 0.0, 0.0],
            emissive_strength: 2.5,
            transmission: 0.0,
            ior: 1.5,
            double_sided: false,
            clearcoat: 1.0,
            clearcoat_roughness: 0.08,
            sheen: 0.0,
            sheen_color: [1.0, 1.0, 1.0],
            sheen_roughness: 0.5,
            iridescence: 0.0,
            anisotropy: 0.6,
            mtoon: None,
        }];
        // Emissive color so the strength extension has a factor to scale.
        mesh.materials[0].emissive = [0.2, 0.0, 0.0];
        let mut rig = RigSystem::new();
        rig.skeleton
            .add_bone(RigBone::new("root", None, Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.2)))
            .unwrap();
        let binding = bind_forma_mesh_geodesic_voxel("p", &mesh, &rig.skeleton, None, 20, 3.0).expect("bind");
        rig.bindings.insert("p".into(), binding);
        let mut meshes = BTreeMap::new();
        meshes.insert("p".to_string(), mesh);
        let glb = export_arbitrary_rig_glb_bytes(&meshes, &rig).unwrap();
        let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let json: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
        let used = json["extensionsUsed"].as_array().expect("extensionsUsed present");
        let used_names: Vec<&str> = used.iter().filter_map(|v| v.as_str()).collect();
        assert!(used_names.contains(&"KHR_materials_clearcoat"), "used: {used_names:?}");
        assert!(used_names.contains(&"KHR_materials_anisotropy"), "used: {used_names:?}");
        assert!(used_names.contains(&"KHR_materials_emissive_strength"), "used: {used_names:?}");
        let mat = &json["materials"][0];
        let exts = &mat["extensions"];
        assert_eq!(exts["KHR_materials_clearcoat"]["clearcoatFactor"], serde_json::json!(1.0));
        let ccr = exts["KHR_materials_clearcoat"]["clearcoatRoughnessFactor"].as_f64().unwrap();
        assert!((ccr - 0.08).abs() < 1e-6, "clearcoat roughness factor: {ccr}");
        let aniso = exts["KHR_materials_anisotropy"]["anisotropyStrength"].as_f64().unwrap();
        assert!((aniso - 0.6).abs() < 1e-6, "anisotropy strength: {aniso}");
        assert_eq!(
            exts["KHR_materials_emissive_strength"]["emissiveStrength"],
            serde_json::json!(2.5)
        );
        assert!(mat["emissiveFactor"].is_array(), "emissive factor emitted: {mat}");
    }
}
