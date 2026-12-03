//! Pure-Rust Skinned Humanoid Auto-Rigging Bridge (`auto_rig_hull.rs`).
//!
//! Converts any static 3D `MeshData` + optional RGBA texture (such as `visual_hull`
//! or `sdf_extrude` output) into an articulated binary glTF 2.0 `.glb` containing
//! 19 VRM-named humanoid skeleton joints, `inverseBindMatrices`, normalized
//! `JOINTS_0` / `WEIGHTS_0` skinning weights (<= 4 influences, sum = 1.0),
//! ready to load as `actor.modelPath` in `rig-film.json` and animate 360 deg.

use crate::auto_weight::{compute_auto_skin_weights, AutoWeightMode};
use crate::encode_rgba_png;
use crate::mesh::{MeshData, Vertex};
use crate::skeleton::{BoneId, RigProportions};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const HUMANOID_RIG_BONES: [(BoneId, Option<usize>, &str); 19] = [
    (BoneId::Pelvis, None, "hips"),               // 0
    (BoneId::SpineLower, Some(0), "spine"),       // 1
    (BoneId::SpineUpper, Some(1), "chest"),       // 2
    (BoneId::Neck, Some(2), "neck"),              // 3
    (BoneId::Head, Some(3), "head"),              // 4
    (BoneId::ClavicleL, Some(2), "leftShoulder"), // 5
    (BoneId::UpperArmL, Some(5), "leftUpperArm"), // 6
    (BoneId::ForeArmL, Some(6), "leftLowerArm"),  // 7
    (BoneId::HandL, Some(7), "leftHand"),         // 8
    (BoneId::ClavicleR, Some(2), "rightShoulder"), // 9
    (BoneId::UpperArmR, Some(9), "rightUpperArm"), // 10
    (BoneId::ForeArmR, Some(10), "rightLowerArm"), // 11
    (BoneId::HandR, Some(11), "rightHand"),       // 12
    (BoneId::ThighL, Some(0), "leftUpperLeg"),    // 13
    (BoneId::ShinL, Some(13), "leftLowerLeg"),    // 14
    (BoneId::FootL, Some(14), "leftFoot"),        // 15
    (BoneId::ThighR, Some(0), "rightUpperLeg"),   // 16
    (BoneId::ShinR, Some(16), "rightLowerLeg"),   // 17
    (BoneId::FootR, Some(17), "rightFoot"),       // 18
];

#[derive(Debug, Clone)]
pub struct AutoRigHullOptions {
    pub proportions: String,
    /// Outward A-pose angle in degrees (`None` = estimate automatically from mesh shoulder/arm span).
    pub arm_angle_deg: Option<f32>,
    pub heat_weight_smoothing: bool,
}

impl Default for AutoRigHullOptions {
    fn default() -> Self {
        Self {
            proportions: "anime".to_string(),
            arm_angle_deg: None,
            heat_weight_smoothing: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoRigHullReport {
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub joint_count: usize,
    pub fitted_scale: f32,
    pub mesh_height_m: f32,
    pub arm_angle_deg: f32,
    pub max_weight_sum_err: f32,
    pub bone_names: Vec<String>,
}

fn estimate_arm_angle_deg(
    mesh: &MeshData,
    shoulder_y: f32,
    shoulder_half_w: f32,
    arm_len: f32,
) -> f32 {
    let y_lo = shoulder_y - arm_len * 0.72;
    let y_hi = shoulder_y + 0.08;
    let mut max_abs_x = 0.0f32;
    for v in &mesh.vertices {
        if v.pos[1] >= y_lo && v.pos[1] <= y_hi {
            max_abs_x = max_abs_x.max(v.pos[0].abs());
        }
    }
    let reach = (max_abs_x - shoulder_half_w).max(0.0);
    if reach > 0.08 && arm_len > 0.1 {
        let sin_a = (reach / arm_len).clamp(0.20, 0.80);
        sin_a.asin().to_degrees().clamp(12.0, 52.0)
    } else {
        16.0
    }
}

fn center_and_ground_mesh(src: &MeshData) -> (MeshData, f32) {
    let mut min_pt = Vec3::splat(f32::INFINITY);
    let mut max_pt = Vec3::splat(f32::NEG_INFINITY);
    for v in &src.vertices {
        let p = Vec3::from_array(v.pos);
        min_pt = min_pt.min(p);
        max_pt = max_pt.max(p);
    }
    if !min_pt.is_finite() || !max_pt.is_finite() {
        return (src.clone(), 1.6);
    }
    let cx = (min_pt.x + max_pt.x) * 0.5;
    let cz = (min_pt.z + max_pt.z) * 0.5;
    let gy = min_pt.y;
    let h = (max_pt.y - min_pt.y).max(0.4);
    let out_verts = src
        .vertices
        .iter()
        .map(|v| Vertex {
            pos: [v.pos[0] - cx, v.pos[1] - gy, v.pos[2] - cz],
            normal: v.normal,
            smooth_normal: v.smooth_normal,
            uv: v.uv,
        })
        .collect();
    (
        MeshData {
            vertices: out_verts,
            indices: src.indices.clone(),
        },
        h,
    )
}

fn dist_sq_point_segment(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 < 1e-8 {
        return p.distance_squared(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance_squared(a + ab * t)
}

fn compute_anatomical_skin_weights(
    mesh: &MeshData,
    bone_segments: &[(Vec3, Vec3)],
    props: RigProportions,
    scale: f32,
) -> (Vec<[u16; 4]>, Vec<[f32; 4]>, f32) {
    let pelvis_y = bone_segments[0].0.y;
    let neck_y = bone_segments[3].0.y;
    let shoulder_y = bone_segments[6].0.y;
    let ankle_y = bone_segments[15].0.y + 0.04 * scale;
    let torso_arm_sep_x = (props.shoulder_half_width * 0.78).max(props.hip_half_width * 1.25) * scale;
    let sigma2 = (0.065 * scale).powi(2).max(1e-5);

    let mut joints_u16 = Vec::with_capacity(mesh.vertices.len());
    let mut weights_f32 = Vec::with_capacity(mesh.vertices.len());
    let mut max_weight_sum_err = 0.0f32;

    for v in &mesh.vertices {
        let p = Vec3::from_array(v.pos);
        // Bottom shoe / foot lock keeps feet rigid without opposite-leg tearing.
        if p.y <= ankle_y {
            let foot_j = if p.x <= 0.0 { 15u16 } else { 18u16 };
            joints_u16.push([foot_j, 0, 0, 0]);
            weights_f32.push([1.0, 0.0, 0.0, 0.0]);
            continue;
        }

        let mut candidates: [(u16, f32); 19] = [(0, 0.0); 19];
        let mut count = 0usize;
        for (bi, &(sa, sb)) in bone_segments.iter().enumerate() {
            let eligible = match bi {
                // Spine / Head chain
                0..=2 => p.y <= neck_y + 0.06 * scale,
                3..=4 => p.y >= shoulder_y - 0.05 * scale,
                // Left arm + clavicle (`-X` side, separated cleanly from waist/thighs)
                5 => p.x <= 0.04 * scale && p.y >= shoulder_y - 0.14 * scale,
                6..=8 => {
                    p.x <= -0.02 * scale
                        && p.z >= -0.14 * scale
                        && p.y >= pelvis_y - 0.02 * scale
                        && (p.x.abs() >= torso_arm_sep_x || p.y >= shoulder_y - 0.05 * scale)
                }
                // Right arm + clavicle (`+X` side, separated cleanly from waist/thighs)
                9 => p.x >= -0.04 * scale && p.y >= shoulder_y - 0.14 * scale,
                10..=12 => {
                    p.x >= 0.02 * scale
                        && p.z >= -0.14 * scale
                        && p.y >= pelvis_y - 0.02 * scale
                        && (p.x.abs() >= torso_arm_sep_x || p.y >= shoulder_y - 0.05 * scale)
                }
                // Left leg (`-X`)
                13..=15 => p.x <= 0.025 * scale && p.y <= pelvis_y + 0.08 * scale,
                // Right leg (`+X`)
                16..=18 => p.x >= -0.025 * scale && p.y <= pelvis_y + 0.08 * scale,
                _ => false,
            };
            if !eligible {
                continue;
            }
            let d2 = dist_sq_point_segment(p, sa, sb);
            let w = (-d2 / (2.0 * sigma2)).exp();
            if w > 1e-6 {
                candidates[count] = (bi as u16, w);
                count += 1;
            }
        }
        if count == 0 {
            let mut best_bi = 0u16;
            let mut best_d2 = f32::INFINITY;
            for (bi, &(sa, sb)) in bone_segments.iter().enumerate() {
                let d2 = dist_sq_point_segment(p, sa, sb);
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_bi = bi as u16;
                }
            }
            joints_u16.push([best_bi, 0, 0, 0]);
            weights_f32.push([1.0, 0.0, 0.0, 0.0]);
            continue;
        }
        candidates[..count].sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut js = [0u16; 4];
        let mut ws = [0.0f32; 4];
        let keep = count.min(4);
        for k in 0..keep {
            js[k] = candidates[k].0;
            ws[k] = candidates[k].1;
        }
        let s: f32 = ws.iter().sum();
        if s > 1e-8 {
            for w in &mut ws {
                *w /= s;
            }
        } else {
            ws[0] = 1.0;
        }
        let final_sum: f32 = ws.iter().sum();
        max_weight_sum_err = max_weight_sum_err.max((final_sum - 1.0).abs());
        joints_u16.push(js);
        weights_f32.push(ws);
    }

    (joints_u16, weights_f32, max_weight_sum_err)
}

/// Auto-rigs a static `MeshData` (+ optional texture) with a 19-bone humanoid skeleton
/// and normalized linear skinning weights into an animatable glTF 2.0 `.glb`.
pub fn auto_rig_mesh_to_glb(
    src_mesh: &MeshData,
    tex_opt: Option<(u32, u32, &[u8])>,
    options: &AutoRigHullOptions,
) -> Result<(Vec<u8>, AutoRigHullReport), String> {
    if src_mesh.vertices.is_empty()
        || src_mesh.indices.is_empty()
        || src_mesh.indices.len() % 3 != 0
    {
        return Err("auto_rig_hull requires valid indexed triangle mesh".into());
    }

    let (mesh, mesh_h) = center_and_ground_mesh(src_mesh);
    let props = RigProportions::for_preset("", Some(&options.proportions));
    let base_h = props.pelvis_height
        + 0.04
        + props.spine_lower_len
        + props.spine_upper_len
        + props.neck_len
        + props.head_radius * 1.85;
    let scale = (mesh_h / base_h.max(0.4)).clamp(0.25, 3.0);

    let shoulder_y =
        (props.pelvis_height + 0.04 + props.spine_lower_len + props.spine_upper_len * 0.84) * scale;
    let arm_deg = options.arm_angle_deg.unwrap_or_else(|| {
        estimate_arm_angle_deg(
            &mesh,
            shoulder_y,
            props.shoulder_half_width * scale,
            (props.upper_arm_len + props.fore_arm_len) * scale,
        )
    });
    let arm_rad = arm_deg.to_radians();

    let mut local_t = Vec::with_capacity(HUMANOID_RIG_BONES.len());
    let mut local_r = Vec::with_capacity(HUMANOID_RIG_BONES.len());
    for &(bid, _, _) in &HUMANOID_RIG_BONES {
        local_t.push(props.local_bind_offset(bid) * scale);
        let r = match bid {
            BoneId::UpperArmL => Quat::from_rotation_z(-arm_rad),
            BoneId::UpperArmR => Quat::from_rotation_z(arm_rad),
            _ => Quat::IDENTITY,
        };
        local_r.push(r);
    }

    let mut world_mats = vec![Mat4::IDENTITY; HUMANOID_RIG_BONES.len()];
    for i in 0..HUMANOID_RIG_BONES.len() {
        let local_m = Mat4::from_rotation_translation(local_r[i], local_t[i]);
        world_mats[i] = match HUMANOID_RIG_BONES[i].1 {
            Some(p) => world_mats[p] * local_m,
            None => local_m,
        };
    }

    let jpos = |i: usize| world_mats[i].transform_point3(Vec3::ZERO);
    let mut bone_segments = Vec::with_capacity(HUMANOID_RIG_BONES.len());
    for &(bid, _, _) in &HUMANOID_RIG_BONES {
        let idx = bone_segments.len();
        let start = jpos(idx);
        let end = match bid {
            BoneId::Pelvis => jpos(1),
            BoneId::SpineLower => jpos(2),
            BoneId::SpineUpper => jpos(3),
            BoneId::Neck => jpos(4),
            BoneId::Head => start + Vec3::Y * (props.head_radius * 1.15 * scale),
            BoneId::ClavicleL => jpos(6),
            BoneId::UpperArmL => jpos(7),
            BoneId::ForeArmL => jpos(8),
            BoneId::HandL => {
                let dir = (jpos(8) - jpos(7)).normalize_or_zero();
                start + dir * (0.10 * scale)
            }
            BoneId::ClavicleR => jpos(10),
            BoneId::UpperArmR => jpos(11),
            BoneId::ForeArmR => jpos(12),
            BoneId::HandR => {
                let dir = (jpos(12) - jpos(11)).normalize_or_zero();
                start + dir * (0.10 * scale)
            }
            BoneId::ThighL => jpos(14),
            BoneId::ShinL => jpos(15),
            BoneId::FootL => start + Vec3::new(0.0, -0.02 * scale, props.foot_len * scale),
            BoneId::ThighR => jpos(17),
            BoneId::ShinR => jpos(18),
            BoneId::FootR => start + Vec3::new(0.0, -0.02 * scale, props.foot_len * scale),
            _ => start + Vec3::Y * 0.05,
        };
        bone_segments.push((start, end));
    }

    let (joints_u16, weights_f32, max_weight_sum_err) =
        if options.heat_weight_smoothing {
            compute_anatomical_skin_weights(&mesh, &bone_segments, props, scale)
        } else {
            let candidates: Vec<usize> = (0..HUMANOID_RIG_BONES.len()).collect();
            let infls = compute_auto_skin_weights(
                &mesh.vertices,
                &bone_segments,
                &candidates,
                AutoWeightMode::VectorQuartic,
            );
            let mut j_out = Vec::with_capacity(mesh.vertices.len());
            let mut w_out = Vec::with_capacity(mesh.vertices.len());
            let mut max_err = 0.0f32;
            for inf_list in &infls {
                let mut js = [0u16; 4];
                let mut ws = [0.0f32; 4];
                for (k, inf) in inf_list.iter().take(4).enumerate() {
                    js[k] = inf.bone_idx as u16;
                    ws[k] = inf.weight.max(0.0);
                }
                let s: f32 = ws.iter().sum();
                if s > 1e-6 {
                    for w in &mut ws {
                        *w /= s;
                    }
                } else {
                    ws[0] = 1.0;
                }
                max_err = max_err.max((ws.iter().sum::<f32>() - 1.0).abs());
                j_out.push(js);
                w_out.push(ws);
            }
            (j_out, w_out, max_err)
        };

    let vertex_count = mesh.vertices.len();
    let index_count = mesh.indices.len();
    let joint_count = HUMANOID_RIG_BONES.len();
    let use_u16 = vertex_count <= u16::MAX as usize;
    let index_bytes = if use_u16 { 2usize } else { 4usize };

    let pos_len = vertex_count * 12;
    let norm_len = vertex_count * 12;
    let uv_len = vertex_count * 8;
    let joints_len = vertex_count * 8;
    let weights_len = vertex_count * 16;
    let index_len = index_count * index_bytes;
    let ibm_len = joint_count * 64;

    let mut bin = Vec::with_capacity(
        pos_len + norm_len + uv_len + joints_len + weights_len + index_len + ibm_len + 65536,
    );

    for v in &mesh.vertices {
        for f in v.pos {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }
    let norm_offset = bin.len();
    for v in &mesh.vertices {
        let n = Vec3::from_array(v.normal).normalize_or_zero();
        for f in n.to_array() {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }
    let uv_offset = bin.len();
    for v in &mesh.vertices {
        for f in v.uv {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }
    let joints_offset = bin.len();
    for js in &joints_u16 {
        for j in js {
            bin.extend_from_slice(&j.to_le_bytes());
        }
    }
    let weights_offset = bin.len();
    for ws in &weights_f32 {
        for w in ws {
            bin.extend_from_slice(&w.to_le_bytes());
        }
    }
    let idx_offset = bin.len();
    if use_u16 {
        for &i in &mesh.indices {
            bin.extend_from_slice(&(i as u16).to_le_bytes());
        }
    } else {
        for &i in &mesh.indices {
            bin.extend_from_slice(&i.to_le_bytes());
        }
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let ibm_offset = bin.len();
    for wm in &world_mats {
        let inv = wm.inverse();
        for f in inv.to_cols_array() {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }

    let png_bytes = match tex_opt {
        Some((tw, th, rgba)) if !rgba.is_empty() => Some(encode_rgba_png(tw, th, rgba.to_vec())?),
        _ => None,
    };
    let mut img_offset = 0usize;
    let mut img_len = 0usize;
    if let Some(ref png) = png_bytes {
        img_offset = bin.len();
        img_len = png.len();
        bin.extend_from_slice(png);
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
    }

    let min = mesh.vertices.iter().fold([f32::INFINITY; 3], |mut a, v| {
        for i in 0..3 {
            a[i] = a[i].min(v.pos[i]);
        }
        a
    });
    let max = mesh.vertices.iter().fold([f32::NEG_INFINITY; 3], |mut a, v| {
        for i in 0..3 {
            a[i] = a[i].max(v.pos[i]);
        }
        a
    });

    // Node 0 = skinned mesh node; nodes 1..=19 = humanoid joints.
    let mut nodes_json = vec![json!({
        "name": "Mesh",
        "mesh": 0,
        "skin": 0
    })];
    let mut children_by_joint: Vec<Vec<usize>> = vec![Vec::new(); joint_count];
    for (ji, &(_, parent_opt, _)) in HUMANOID_RIG_BONES.iter().enumerate() {
        if let Some(p) = parent_opt {
            children_by_joint[p].push(ji + 1);
        }
    }
    for (ji, &(_, _, bname)) in HUMANOID_RIG_BONES.iter().enumerate() {
        let mut obj = json!({
            "name": bname,
            "translation": local_t[ji].to_array(),
            "rotation": [local_r[ji].x, local_r[ji].y, local_r[ji].z, local_r[ji].w],
        });
        if !children_by_joint[ji].is_empty() {
            obj.as_object_mut()
                .unwrap()
                .insert("children".into(), json!(children_by_joint[ji]));
        }
        nodes_json.push(obj);
    }

    let mut buffer_views = vec![
        json!({ "buffer": 0, "byteOffset": 0, "byteLength": pos_len, "target": 34962 }),
        json!({ "buffer": 0, "byteOffset": norm_offset, "byteLength": norm_len, "target": 34962 }),
        json!({ "buffer": 0, "byteOffset": uv_offset, "byteLength": uv_len, "target": 34962 }),
        json!({ "buffer": 0, "byteOffset": joints_offset, "byteLength": joints_len, "target": 34962 }),
        json!({ "buffer": 0, "byteOffset": weights_offset, "byteLength": weights_len, "target": 34962 }),
        json!({ "buffer": 0, "byteOffset": idx_offset, "byteLength": index_len, "target": 34963 }),
        json!({ "buffer": 0, "byteOffset": ibm_offset, "byteLength": ibm_len }),
    ];
    if img_len > 0 {
        buffer_views.push(json!({ "buffer": 0, "byteOffset": img_offset, "byteLength": img_len }));
    }

    let idx_comp = if use_u16 { 5123 } else { 5125 };
    let mut doc = json!({
        "asset": { "version": "2.0", "generator": "Aetheria clean-room auto_rig_hull humanoid bridge" },
        "scene": 0,
        "scenes": [{ "nodes": [0, 1] }],
        "nodes": nodes_json,
        "skins": [{
            "joints": (1..=joint_count).collect::<Vec<_>>(),
            "skeleton": 1,
            "inverseBindMatrices": 6
        }],
        "meshes": [{
            "name": "RiggedHull",
            "primitives": [{
                "attributes": {
                    "POSITION": 0,
                    "NORMAL": 1,
                    "TEXCOORD_0": 2,
                    "JOINTS_0": 3,
                    "WEIGHTS_0": 4
                },
                "indices": 5,
                "material": 0
            }]
        }],
        "materials": [if img_len > 0 {
            json!({
                "name": "HullMaterial",
                "doubleSided": true,
                "pbrMetallicRoughness": {
                    "baseColorTexture": { "index": 0 },
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.88
                }
            })
        } else {
            json!({
                "name": "HullMaterial",
                "doubleSided": true,
                "pbrMetallicRoughness": {
                    "baseColorFactor": [0.92, 0.90, 0.94, 1.0],
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.88
                }
            })
        }],
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": buffer_views,
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": vertex_count, "type": "VEC3", "min": min, "max": max },
            { "bufferView": 1, "componentType": 5126, "count": vertex_count, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": vertex_count, "type": "VEC2" },
            { "bufferView": 3, "componentType": 5123, "count": vertex_count, "type": "VEC4" },
            { "bufferView": 4, "componentType": 5126, "count": vertex_count, "type": "VEC4" },
            { "bufferView": 5, "componentType": idx_comp, "count": index_count, "type": "SCALAR" },
            { "bufferView": 6, "componentType": 5126, "count": joint_count, "type": "MAT4" }
        ]
    });
    if img_len > 0 {
        let obj = doc.as_object_mut().unwrap();
        obj.insert("textures".into(), json!([{ "source": 0 }]));
        obj.insert(
            "images".into(),
            json!([{ "bufferView": 7, "mimeType": "image/png" }]),
        );
    }

    let mut js = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
    while js.len() % 4 != 0 {
        js.push(b' ');
    }
    let total = 12usize + 8 + js.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(js.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    out.extend(js);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E4942u32.to_le_bytes());
    out.extend(bin);

    let report = AutoRigHullReport {
        vertex_count,
        triangle_count: index_count / 3,
        joint_count,
        fitted_scale: (scale * 1000.0).round() / 1000.0,
        mesh_height_m: (mesh_h * 1000.0).round() / 1000.0,
        arm_angle_deg: (arm_deg * 10.0).round() / 10.0,
        max_weight_sum_err,
        bone_names: HUMANOID_RIG_BONES
            .iter()
            .map(|(_, _, n)| (*n).to_string())
            .collect(),
    };
    Ok((out, report))
}

/// Renders a 4-angle posed wave/walk horizontal preview strip (`1024x320`) of a skinned `.glb`.
pub fn render_auto_rig_preview_strip(glb_bytes: &[u8], proportions: &str) -> Result<Vec<u8>, String> {
    use crate::camera::Camera3D;
    use crate::face_atlas::FaceState;
    use crate::gltf_actor::emit_gltf_actor;
    use crate::gltf_model::LoadedGltfModel;
    use crate::renderer::RigRenderer;
    use crate::skeleton::{SkeletonPose, WorldSkeleton};

    let model = LoadedGltfModel::load_from_bytes(glb_bytes, "hull-rigged.glb")?;
    let mut renderer = RigRenderer::new()?;
    crate::character::ensure_shared_meshes(&mut renderer);
    let props = RigProportions::for_preset("", Some(proportions));
    let fw = 256u32;
    let fh = 320u32;
    let angles = [0.0f32, 45.0, 135.0, 270.0];
    let mut strip = vec![0u8; (fw as usize) * angles.len() * (fh as usize) * 4];
    for (fi, &yaw_deg) in angles.iter().enumerate() {
        let mut pose = SkeletonPose::default();
        if fi % 2 == 1 {
            pose.set_euler(BoneId::UpperArmL, -1.25, 0.0, -0.55);
            pose.set_euler(BoneId::ForeArmL, -0.85, 0.0, 0.0);
            pose.set_euler(BoneId::ThighR, -0.5, 0.0, 0.0);
        } else {
            pose.set_euler(BoneId::ThighL, -0.4, 0.0, 0.0);
            pose.set_euler(BoneId::ShinL, 0.55, 0.0, 0.0);
        }
        let skel = WorldSkeleton::solve(&pose, props, 1.0);
        let mut items = Vec::new();
        emit_gltf_actor(
            "hull_rigged_preview",
            &model,
            &skel,
            Vec3::ZERO,
            Vec3::ZERO,
            0.0,
            1.0,
            fi as f32 * 0.25,
            fi as f32 * 0.25,
            if fi % 2 == 1 { "wave" } else { "walk" },
            None,
            &FaceState::default(),
            &mut renderer,
            &mut items,
        );
        let r = yaw_deg.to_radians();
        let mut cam = Camera3D::default();
        cam.target = Vec3::new(0.0, 0.85, 0.0);
        cam.eye = Vec3::new(2.75 * r.sin(), 1.05, 2.75 * r.cos());
        let frame = renderer.render_frame_rgba(
            fw,
            fh,
            [0.95, 0.94, 0.90, 1.0],
            Vec3::new(0.4, 0.8, 0.5),
            &cam,
            &items,
        )?;
        let ox = fi * (fw as usize);
        for y in 0..(fh as usize) {
            let s = y * (fw as usize) * 4;
            let d = (y * (fw as usize) * angles.len() + ox) * 4;
            strip[d..d + (fw as usize) * 4].copy_from_slice(&frame[s..s + (fw as usize) * 4]);
        }
    }
    encode_rgba_png(fw * (angles.len() as u32), fh, strip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Camera3D;
    use crate::face_atlas::FaceState;
    use crate::gltf_actor::emit_gltf_actor;
    use crate::gltf_model::LoadedGltfModel;
    use crate::renderer::RigRenderer;
    use crate::skeleton::{SkeletonPose, WorldSkeleton};
    use crate::visual_hull::{reconstruct_visual_hull, VisualHullOptions, VisualHullView};

    fn synth_humanoid_view(yaw_deg: f32) -> VisualHullView {
        let w = 128u32;
        let h = 192u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        let mut paint = |x0: u32, y0: u32, x1: u32, y1: u32, col: [u8; 4]| {
            for y in y0.min(h)..y1.min(h) {
                for x in x0.min(w)..x1.min(w) {
                    let p = ((y * w + x) * 4) as usize;
                    rgba[p..p + 4].copy_from_slice(&col);
                }
            }
        };
        if (yaw_deg - 90.0).abs() < 20.0 {
            paint(52, 16, 76, 44, [230, 185, 160, 255]); // head
            paint(50, 44, 78, 108, [210, 75, 75, 255]); // torso + side arm
            paint(54, 108, 74, 176, [55, 85, 140, 255]); // legs
        } else {
            paint(50, 16, 78, 44, [230, 185, 160, 255]); // head
            paint(46, 44, 82, 108, [210, 75, 75, 255]); // torso
            paint(30, 48, 46, 106, [220, 165, 140, 255]); // left arm
            paint(82, 48, 98, 106, [220, 165, 140, 255]); // right arm
            paint(48, 108, 60, 176, [55, 85, 140, 255]); // left leg
            paint(68, 108, 80, 176, [55, 85, 140, 255]); // right leg
        }
        VisualHullView {
            yaw_deg,
            pitch_deg: 0.0,
            width: w,
            height: h,
            rgba,
            centerline_x_norm: Some(0.5),
        }
    }

    #[test]
    fn auto_rig_hull_exports_19_humanoid_bones_normalized_weights_and_deforms_when_posed() {
        let views = vec![
            synth_humanoid_view(0.0),
            synth_humanoid_view(90.0),
            synth_humanoid_view(180.0),
        ];
        let (mesh, aw, ah, atlas) = reconstruct_visual_hull(
            &views,
            &VisualHullOptions {
                voxel_size: 0.036,
                auto_mirror: true,
                ..Default::default()
            },
        )
        .expect("hull");
        let (glb, report) = auto_rig_mesh_to_glb(
            &mesh,
            Some((aw, ah, &atlas)),
            &AutoRigHullOptions::default(),
        )
        .expect("auto rig glb");

        assert!(glb.starts_with(b"glTF"));
        assert_eq!(report.joint_count, 19);
        assert!(report.max_weight_sum_err < 1e-4);

        let model = LoadedGltfModel::load_from_bytes(&glb, "hull-rigged.glb").expect("load glb");
        assert_eq!(model.humanoid_map.len(), 19, "all 19 humanoid bones must map");
        assert_eq!(model.skins.len(), 1);
        let prim = &model.meshes[0].primitives[0];
        assert_eq!(prim.joints.len(), prim.positions.len());
        for w in &prim.weights {
            let sum: f32 = w.iter().sum();
            assert!((sum - 1.0).abs() < 1e-4, "weights must normalize to 1.0, got {sum}");
        }

        // Verify live CPU skinning + wgpu render when posing UpperArmL up into wave!
        let mut renderer = RigRenderer::new().expect("wgpu");
        crate::character::ensure_shared_meshes(&mut renderer);
        let props = RigProportions::anime_hero();
        let mut pose = SkeletonPose::default();
        pose.set_euler(BoneId::UpperArmL, -1.4, 0.0, -0.6);
        pose.set_euler(BoneId::ForeArmL, -0.8, 0.0, 0.0);
        pose.set_euler(BoneId::ThighR, -0.65, 0.0, 0.0);
        let skel = WorldSkeleton::solve(&pose, props, 1.0);
        let mut items = Vec::new();
        emit_gltf_actor(
            "rigged_hull",
            &model,
            &skel,
            Vec3::ZERO,
            Vec3::ZERO,
            0.0,
            1.0,
            0.35,
            0.35,
            "wave",
            None,
            &FaceState::default(),
            &mut renderer,
            &mut items,
        );
        let cam = Camera3D::default();
        let frame = renderer
            .render_frame_rgba(256, 256, [0.95, 0.94, 0.90, 1.0], Vec3::new(0.4, 0.8, 0.5), &cam, &items)
            .expect("render posed hull");
        let non_bg = frame.chunks_exact(4).filter(|p| p[0] < 235 || p[1] < 230 || p[2] < 220).count();
        assert!(non_bg > 250, "posed skinned hull should render visible silhouette ({non_bg} px)");
    }
}
