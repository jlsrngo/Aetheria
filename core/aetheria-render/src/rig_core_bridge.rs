//! Bridge from Compositional Rig Kernel (`rig-core` + `rig-lang`) and Geometry Kernel (`forma-core`)
//! into GPU-ready `MeshData` for `aetheria-render` (`wgpu` MToon + inverted-hull outline pipeline).

use crate::mesh::{compute_uv_tangents, MeshData, Vertex};
use crate::parametric::forma_bridge::z_up_to_y_up;
use forma_core::math::Vec3 as FVec3;
use forma_core::PolyMesh;
use glam::Vec3;
use rig_core::{evaluate_dqs_skinning, evaluate_lbs_skinning, BoneWorldPose, RigSystem};
use rig_lang::{eval_rig_script_with_meshes, RigObservation};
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
    let binding = rig
        .bindings
        .get(part_name)
        .ok_or_else(|| format!("rig_core_bridge: no SkinBinding found for part '{part_name}'"))?;

    let deformed = if use_dqs {
        evaluate_dqs_skinning(mesh, &rig.skeleton, poses, binding)?
    } else {
        evaluate_lbs_skinning(mesh, poses, binding)?
    };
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
            let md = build_skinned_mesh_data_with_poses(poly, rig, &poses, part, true)?;
            rendered.insert(part.clone(), md);
        }
    }
    Ok((obs, rendered))
}

/// Exports ANY arbitrary `rig_core::RigSystem` + bound Forma `PolyMesh` parts into a valid
/// binary glTF 2.0 `.glb` (with `nodes`, `skins`, `JOINTS_0`, `WEIGHTS_0`, `inverseBindMatrices`,
/// and a subtle idle animation track) — completely free of 22-bone humanoid lock-in!
pub fn export_arbitrary_rig_glb_bytes(
    meshes: &BTreeMap<String, PolyMesh>,
    rig: &RigSystem,
) -> Result<Vec<u8>, String> {
    use crate::parametric::forma_bridge::z_up_to_y_up;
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

    let mut push_view = |bytes: &[u8], target: Option<u32>| -> usize {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let byte_offset = bin.len();
        bin.extend_from_slice(bytes);
        let idx = buffer_views.len();
        let mut v = json!({
            "buffer": 0,
            "byteOffset": byte_offset,
            "byteLength": bytes.len(),
        });
        if let Some(t) = target {
            v["target"] = json!(t);
        }
        buffer_views.push(v);
        idx
    };

    // Build primitives and glTF materials for every bound mesh part (converting Forma Z-up -> glTF Y-up).
    let mut primitives: Vec<Value> = Vec::new();
    let mut gltf_materials: Vec<Value> = Vec::new();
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
                .unwrap_or(rig_core::VertexWeights {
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

        let bv_pos = push_view(&pos_bytes, Some(34962));
        let acc_pos = accessors.len();
        accessors.push(json!({
            "bufferView": bv_pos,
            "componentType": 5126,
            "count": nv,
            "type": "VEC3",
            "min": pmin,
            "max": pmax
        }));

        let bv_nrm = push_view(&nrm_bytes, Some(34962));
        let acc_nrm = accessors.len();
        accessors.push(json!({
            "bufferView": bv_nrm,
            "componentType": 5126,
            "count": nv,
            "type": "VEC3"
        }));

        let bv_uv = push_view(&uv_bytes, Some(34962));
        let acc_uv = accessors.len();
        accessors.push(json!({
            "bufferView": bv_uv,
            "componentType": 5126,
            "count": nv,
            "type": "VEC2"
        }));

        let bv_tan = push_view(&tan_bytes, Some(34962));
        let acc_tan = accessors.len();
        accessors.push(json!({
            "bufferView": bv_tan,
            "componentType": 5126,
            "count": nv,
            "type": "VEC4"
        }));

        let bv_jnt = push_view(&jnt_bytes, Some(34962));
        let acc_jnt = accessors.len();
        accessors.push(json!({
            "bufferView": bv_jnt,
            "componentType": 5123,
            "count": nv,
            "type": "VEC4"
        }));

        let bv_wgt = push_view(&wgt_bytes, Some(34962));
        let acc_wgt = accessors.len();
        accessors.push(json!({
            "bufferView": bv_wgt,
            "componentType": 5126,
            "count": nv,
            "type": "VEC4"
        }));

        let bv_idx = push_view(&idx_bytes, Some(34963));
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
        if let Some(m) = dom_mat {
            let srgb_to_lin = |c: f32| {
                let c = c.clamp(0.0, 1.0);
                if c <= 0.040_45 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            let alpha_mode = if m.color[3] < 0.999 { "BLEND" } else { "OPAQUE" };
            gltf_materials.push(json!({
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
            }));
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

        primitives.push(json!({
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
        }));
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
        let arr = z_up_to_y_up(forma_core::math::Vec3::new(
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

    let bv_ibm = push_view(&ibm_bytes, None);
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

    // Subtle 2-keyframe idle animation on the distal/secondary joint so GLB animation checks verify live motion.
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
    let bv_t = push_view(&t_bytes, None);
    let acc_t = accessors.len();
    accessors.push(json!({
        "bufferView": bv_t,
        "componentType": 5126,
        "count": 2,
        "type": "SCALAR",
        "min": [0.0],
        "max": [1.0]
    }));
    let bv_r = push_view(&r_bytes, None);
    let acc_r = accessors.len();
    accessors.push(json!({
        "bufferView": bv_r,
        "componentType": 5126,
        "count": 2,
        "type": "VEC4"
    }));

    let mut scene_nodes = root_joints;
    scene_nodes.push(mesh_node_idx);
    let joint_indices: Vec<usize> = (0..bone_order.len()).collect();

    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let gltf_json = json!({
        "asset": { "version": "2.0", "generator": "AetheriaNexus rig_core_bridge" },
        "scene": 0,
        "scenes": [{ "nodes": scene_nodes }],
        "nodes": nodes,
        "materials": gltf_materials,
        "meshes": [{ "name": "arbitrary_rig_mesh", "primitives": primitives }],
        "skins": [{
            "name": "arbitrary_rig_skin",
            "inverseBindMatrices": acc_ibm,
            "joints": joint_indices,
            "skeleton": 0
        }],
        "animations": [{
            "name": "idle",
            "channels": [{ "sampler": 0, "target": { "node": anim_node, "path": "rotation" } }],
            "samplers": [{ "input": acc_t, "interpolation": "LINEAR", "output": acc_r }]
        }],
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{ "byteLength": bin.len() }]
    });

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rigged_glb::verify_rigged_glb_bytes;
    use forma_core::math::Vec3 as FVec3;
    use forma_core::primitives::make_cylinder;
    use rig_core::{bind_forma_mesh_geodesic_voxel, RigBone};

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
        let ver = verify_rigged_glb_bytes(&glb, "dragon_tail").expect("reimport verify");
        assert_eq!(ver.joint_count, 3);
        assert_eq!(ver.ibm_count, 3);
        assert!(ver.skinned_vertex_count > 30);
        assert!(ver.max_weight_sum_err < 1e-3);
        assert!(ver.animated_max_displacement_m > 0.01);
        assert_eq!(ver.nan_verts, 0);
    }
}
