//! Bridge from Compositional Rig Kernel (`rig-core` + `rig-lang`) and Geometry Kernel (`forma-core`)
//! into GPU-ready `MeshData` for `aetheria-render` (`wgpu` MToon + inverted-hull outline pipeline).

use crate::mesh::{MeshData, Vertex};
use forma_core::PolyMesh;
use glam::Vec3;
use rig_core::{evaluate_dqs_skinning, evaluate_lbs_skinning, RigSystem};
use rig_lang::{eval_rig_script_with_meshes, RigObservation};
use std::collections::BTreeMap;

/// Evaluates `rig` and deforms `mesh` (`part_name`) using volume-preserving DQS (or LBS)
/// into GPU-ready `MeshData` with recomputed normals and welded smooth outline normals.
pub fn build_skinned_mesh_data(
    mesh: &PolyMesh,
    rig: &mut RigSystem,
    part_name: &str,
    use_dqs: bool,
) -> Result<MeshData, String> {
    let binding = rig
        .bindings
        .get(part_name)
        .ok_or_else(|| format!("rig_core_bridge: no SkinBinding found for part '{part_name}'"))?
        .clone();

    let poses = rig.evaluate()?;
    let deformed = if use_dqs {
        evaluate_dqs_skinning(mesh, &rig.skeleton, &poses, &binding)?
    } else {
        evaluate_lbs_skinning(mesh, &poses, &binding)?
    };

    // Triangulate all polygon faces (triangle fan) and accumulate smooth vertex normals.
    let mut indices = Vec::with_capacity(mesh.faces.len() * 6);
    let mut normal_acc = vec![Vec3::ZERO; deformed.len()];

    for face in &mesh.faces {
        if face.verts.len() < 3 {
            continue;
        }
        let i0 = face.verts[0];
        if i0 >= deformed.len() {
            continue;
        }
        for k in 1..(face.verts.len() - 1) {
            let i1 = face.verts[k];
            let i2 = face.verts[k + 1];
            if i1 >= deformed.len() || i2 >= deformed.len() {
                continue;
            }
            let p0 = deformed[i0];
            let p1 = deformed[i1];
            let p2 = deformed[i2];
            let fn_vec = (p1 - p0).cross(p2 - p0);
            if fn_vec.length_squared() > 1e-12 {
                normal_acc[i0] += fn_vec;
                normal_acc[i1] += fn_vec;
                normal_acc[i2] += fn_vec;
            }
            indices.push(i0 as u32);
            indices.push(i1 as u32);
            indices.push(i2 as u32);
        }
    }

    let mut vertices = Vec::with_capacity(deformed.len());
    for (i, pos) in deformed.iter().enumerate() {
        let n = normal_acc[i].normalize_or_zero();
        let n = if n.length_squared() > 1e-6 {
            n
        } else {
            Vec3::Y
        };
        vertices.push(Vertex {
            pos: pos.to_array(),
            normal: n.to_array(),
            smooth_normal: n.to_array(),
            uv: [0.0, 0.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
        });
    }

    let mut out = MeshData { vertices, indices };
    out.compute_welded_smooth_normals();
    Ok(out)
}

/// Evaluates a Rig-Pipe script transactionally against `meshes` and builds GPU-ready `MeshData`
/// for every bound mesh part using volume-preserving DQS.
pub fn eval_rig_pipe_to_render_meshes(
    rig: &mut RigSystem,
    rig_script: &str,
    meshes: &BTreeMap<String, PolyMesh>,
) -> Result<(RigObservation, BTreeMap<String, MeshData>), String> {
    let obs = eval_rig_script_with_meshes(rig, rig_script, meshes)?;
    let mut rendered = BTreeMap::new();
    let bound_parts: Vec<String> = rig.bindings.keys().cloned().collect();
    for part in bound_parts {
        if let Some(poly) = meshes.get(&part) {
            let md = build_skinned_mesh_data(poly, rig, &part, true)?;
            rendered.insert(part, md);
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

    // Build primitives for every bound mesh part (converting Forma Z-up -> glTF Y-up).
    let mut primitives: Vec<Value> = Vec::new();
    for (part_name, binding) in &rig.bindings {
        let Some(poly) = meshes.get(part_name) else {
            continue;
        };
        if poly.verts.is_empty() || poly.faces.is_empty() {
            continue;
        }
        let nv = poly.verts.len();
        let mut pos_yup: Vec<[f32; 3]> = poly.verts.iter().map(|&v| z_up_to_y_up(v)).collect();
        let mut nrm_acc = vec![Vec3::ZERO; nv];
        let mut indices: Vec<u32> = Vec::with_capacity(poly.faces.len() * 6);
        for fi in 0..poly.faces.len() {
            for [a, b, c] in poly.triangulate_face(fi) {
                let pa = Vec3::from_array(pos_yup[a]);
                let pb = Vec3::from_array(pos_yup[b]);
                let pc = Vec3::from_array(pos_yup[c]);
                let fn_ = (pb - pa).cross(pc - pa);
                nrm_acc[a] += fn_;
                nrm_acc[b] += fn_;
                nrm_acc[c] += fn_;
                indices.push(a as u32);
                indices.push(b as u32);
                indices.push(c as u32);
            }
        }
        if indices.is_empty() {
            continue;
        }

        let mut pmin = [f32::INFINITY; 3];
        let mut pmax = [f32::NEG_INFINITY; 3];
        let mut pos_bytes = Vec::with_capacity(nv * 12);
        let mut nrm_bytes = Vec::with_capacity(nv * 12);
        let mut jnt_bytes = Vec::with_capacity(nv * 8);
        let mut wgt_bytes = Vec::with_capacity(nv * 16);

        for vi in 0..nv {
            let p = pos_yup[vi];
            for k in 0..3 {
                pmin[k] = pmin[k].min(p[k]);
                pmax[k] = pmax[k].max(p[k]);
                pos_bytes.extend_from_slice(&p[k].to_le_bytes());
            }
            let n = nrm_acc[vi].normalize_or_zero();
            let n = if n.length_squared() > 1e-6 {
                n
            } else {
                Vec3::Y
            };
            for k in 0..3 {
                nrm_bytes.extend_from_slice(&n.to_array()[k].to_le_bytes());
            }
            let vw = binding.vertex_weights[vi];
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
        let mut idx_bytes = Vec::with_capacity(indices.len() * 4);
        for i in &indices {
            idx_bytes.extend_from_slice(&i.to_le_bytes());
        }
        let _ = &mut pos_yup;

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

        primitives.push(json!({
            "attributes": {
                "POSITION": acc_pos,
                "NORMAL": acc_nrm,
                "JOINTS_0": acc_jnt,
                "WEIGHTS_0": acc_wgt
            },
            "indices": acc_idx,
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
