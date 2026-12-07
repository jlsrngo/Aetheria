//! Hip-Height Ratio & Rest-Conjugation External Clip Retargeting (Pilar 3.2).
//!
//! Retargets `.gltf`/`.glb` animation clips (e.g., Mixamo, Blender, third-party humanoids) onto
//! any loaded target `LoadedGltfModel`:
//!   - Normalizes joint names (strips namespace prefixes after last `:` / `|`, prefers `skins.joints`)
//!   - Scales root (`Hips` / shallowest humanoid node) translation deltas by true world hip-height
//!     ratio `(W_target_hip_y - min_y) / (W_source_hip_y - min_y)` clamped `[0.25, 4.0]`
//!   - Transforms both linear positions and `CubicSpline` `[inTangent, value, outTangent]` slots
//!     through parent linear basis conversion `Lin(W_target_parent)^-1 * Lin(W_source_parent) * ratio`
//!   - Conjugates rotation keyframes through parent/rest bases and drops `Scale` channels so
//!     source skeleton proportions never squash or stretch the target character.

use crate::gltf_model::{
    GltfAnimChannel, GltfAnimClip, GltfChannelValues, GltfInterpolation, LoadedGltfModel,
};
use crate::skeleton::BoneId;
use glam::{Mat3, Quat, Vec3};
use std::collections::{HashMap, HashSet};

/// Normalizes external bone names by stripping prefixes (`mixamorig:`, `Armature|`) and punctuation.
pub fn normalize_bone_key(name: &str) -> String {
    let tail = name
        .rsplit([':', '|'])
        .next()
        .unwrap_or(name)
        .trim()
        .to_ascii_lowercase();
    tail.chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

fn canonical_finger_key(norm: &str) -> Option<&'static str> {
    match norm {
        "lefthandthumb1" | "leftthumbmetacarpal" | "thumb01l" => Some("finger_l_thumb1"),
        "lefthandthumb2" | "leftthumbproximal" | "thumb02l" => Some("finger_l_thumb2"),
        "lefthandthumb3" | "leftthumbdistal" | "thumb03l" => Some("finger_l_thumb3"),
        "lefthandindex1" | "leftindexproximal" | "index01l" => Some("finger_l_index1"),
        "lefthandindex2" | "leftindexintermediate" | "index02l" => Some("finger_l_index2"),
        "lefthandindex3" | "leftindexdistal" | "index03l" => Some("finger_l_index3"),
        "lefthandmiddle1" | "leftmiddleproximal" | "middle01l" => Some("finger_l_middle1"),
        "lefthandmiddle2" | "leftmiddleintermediate" | "middle02l" => Some("finger_l_middle2"),
        "lefthandmiddle3" | "leftmiddledistal" | "middle03l" => Some("finger_l_middle3"),
        "lefthandring1" | "leftringproximal" | "ring01l" => Some("finger_l_ring1"),
        "lefthandring2" | "leftringintermediate" | "ring02l" => Some("finger_l_ring2"),
        "lefthandring3" | "leftringdistal" | "ring03l" => Some("finger_l_ring3"),
        "lefthandpinky1" | "leftlittleproximal" | "pinky01l" => Some("finger_l_pinky1"),
        "lefthandpinky2" | "leftlittleintermediate" | "pinky02l" => Some("finger_l_pinky2"),
        "lefthandpinky3" | "leftlittledistal" | "pinky03l" => Some("finger_l_pinky3"),
        "righthandthumb1" | "rightthumbmetacarpal" | "thumb01r" => Some("finger_r_thumb1"),
        "righthandthumb2" | "rightthumbproximal" | "thumb02r" => Some("finger_r_thumb2"),
        "righthandthumb3" | "rightthumbdistal" | "thumb03r" => Some("finger_r_thumb3"),
        "righthandindex1" | "rightindexproximal" | "index01r" => Some("finger_r_index1"),
        "righthandindex2" | "rightindexintermediate" | "index02r" => Some("finger_r_index2"),
        "righthandindex3" | "rightindexdistal" | "index03r" => Some("finger_r_index3"),
        "righthandmiddle1" | "rightmiddleproximal" | "middle01r" => Some("finger_r_middle1"),
        "righthandmiddle2" | "rightmiddleintermediate" | "middle02r" => Some("finger_r_middle2"),
        "righthandmiddle3" | "rightmiddledistal" | "middle03r" => Some("finger_r_middle3"),
        "righthandring1" | "rightringproximal" | "ring01r" => Some("finger_r_ring1"),
        "righthandring2" | "rightringintermediate" | "ring02r" => Some("finger_r_ring2"),
        "righthandring3" | "rightringdistal" | "ring03r" => Some("finger_r_ring3"),
        "righthandpinky1" | "rightlittleproximal" | "pinky01r" => Some("finger_r_pinky1"),
        "righthandpinky2" | "rightlittleintermediate" | "pinky02r" => Some("finger_r_pinky2"),
        "righthandpinky3" | "rightlittledistal" | "pinky03r" => Some("finger_r_pinky3"),
        _ => None,
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnatomicalAxesReport {
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub forward: [f32; 3],
    pub basis_det: f32,
    pub is_left_handed_or_reflected: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetargetAlignmentReport {
    pub source_det: f32,
    pub target_det: f32,
    pub alignment_det: f32,
    pub is_reflection_mismatch: bool,
    pub facing_yaw_delta_deg: f32,
}

/// Measures anatomical `[right | up | forward]` basis from rest humanoid landmarks without polar flip.
pub fn measure_model_anatomical_axes(model: &LoadedGltfModel) -> Option<AnatomicalAxesReport> {
    let pos = |bone: BoneId| -> Option<Vec3> {
        let &ni = model.humanoid_map.get(&bone)?;
        model.rest_world_pos.get(ni).copied()
    };
    let hip_l = pos(BoneId::ThighL)?;
    let hip_r = pos(BoneId::ThighR)?;
    let pelvis = pos(BoneId::Pelvis)?;
    let spine_top = pos(BoneId::Neck)
        .or_else(|| pos(BoneId::Head))
        .or_else(|| pos(BoneId::SpineUpper))?;

    let up = (spine_top - pelvis).normalize_or_zero();
    if up.length_squared() < 0.5 {
        return None;
    }
    let raw_right = hip_r - hip_l;
    let right_rej = raw_right - up * raw_right.dot(up);
    let right = right_rej.normalize_or_zero();
    if right.length_squared() < 0.5 {
        return None;
    }

    let toe_hint = pos(BoneId::ToeL)
        .zip(pos(BoneId::FootL))
        .map(|(t, f)| t - f)
        .or_else(|| {
            pos(BoneId::ToeR)
                .zip(pos(BoneId::FootR))
                .map(|(t, f)| t - f)
        })
        .unwrap_or(Vec3::Z);
    let fwd_ru = right.cross(up).normalize_or_zero();
    let fwd_ur = up.cross(right).normalize_or_zero();
    let forward = if toe_hint.dot(fwd_ur) >= toe_hint.dot(fwd_ru) {
        fwd_ur
    } else {
        fwd_ru
    };
    let basis = Mat3::from_cols(right, up, forward);
    let basis_det = basis.determinant();
    Some(AnatomicalAxesReport {
        right: right.to_array(),
        up: up.to_array(),
        forward: forward.to_array(),
        basis_det,
        is_left_handed_or_reflected: basis_det < 0.0,
    })
}

/// Compares anatomical orientation and chirality between source and target rigs (`det < 0` flags mirror mismatch).
pub fn measure_retarget_alignment(
    src: &LoadedGltfModel,
    tgt: &LoadedGltfModel,
) -> Option<RetargetAlignmentReport> {
    let s = measure_model_anatomical_axes(src)?;
    let t = measure_model_anatomical_axes(tgt)?;
    let b_s = Mat3::from_cols(
        Vec3::from_array(s.right),
        Vec3::from_array(s.up),
        Vec3::from_array(s.forward),
    );
    let b_t = Mat3::from_cols(
        Vec3::from_array(t.right),
        Vec3::from_array(t.up),
        Vec3::from_array(t.forward),
    );
    let align_det = (b_t * b_s.transpose()).determinant();
    let syaw = s.forward[0].atan2(s.forward[2]);
    let tyaw = t.forward[0].atan2(t.forward[2]);
    let mut dyaw = (tyaw - syaw).to_degrees();
    while dyaw > 180.0 {
        dyaw -= 360.0;
    }
    while dyaw < -180.0 {
        dyaw += 360.0;
    }
    Some(RetargetAlignmentReport {
        source_det: s.basis_det,
        target_det: t.basis_det,
        alignment_det: align_det,
        is_reflection_mismatch: align_det < 0.0,
        facing_yaw_delta_deg: (dyaw * 100.0).round() / 100.0,
    })
}

fn canonical_mixamo_or_humanoid_alias(norm: &str) -> Option<BoneId> {
    match norm {
        "hips" | "pelvis" | "rootpelvis" => Some(BoneId::Pelvis),
        "spine" => Some(BoneId::SpineLower),
        "spine1" | "spine2" | "spine01" | "spine02" | "chest" | "upperchest" => {
            Some(BoneId::SpineUpper)
        }
        "neck" => Some(BoneId::Neck),
        "head" => Some(BoneId::Head),
        "leftshoulder" | "lshoulder" | "claviclel" | "leftclavicle" => Some(BoneId::ClavicleL),
        "leftarm" | "leftupperarm" | "upperarml" => Some(BoneId::UpperArmL),
        "leftforearm" | "leftlowerarm" | "forearml" => Some(BoneId::ForeArmL),
        "lefthand" | "handl" => Some(BoneId::HandL),
        "rightshoulder" | "rshoulder" | "clavicler" | "rightclavicle" => Some(BoneId::ClavicleR),
        "rightarm" | "rightupperarm" | "upperarmr" => Some(BoneId::UpperArmR),
        "rightforearm" | "rightlowerarm" | "forearmr" => Some(BoneId::ForeArmR),
        "righthand" | "handr" => Some(BoneId::HandR),
        "leftupleg" | "leftthigh" | "thighl" => Some(BoneId::ThighL),
        "leftleg" | "leftshin" | "leftcalf" | "shinl" => Some(BoneId::ShinL),
        "leftfoot" | "footl" => Some(BoneId::FootL),
        "lefttoebase" | "lefttoe" | "toel" => Some(BoneId::ToeL),
        "rightupleg" | "rightthigh" | "thighr" => Some(BoneId::ThighR),
        "rightleg" | "rightshin" | "rightcalf" | "shinr" => Some(BoneId::ShinR),
        "rightfoot" | "footr" => Some(BoneId::FootR),
        "righttoebase" | "righttoe" | "toer" => Some(BoneId::ToeR),
        _ => None,
    }
}

fn skinned_joint_set(model: &LoadedGltfModel) -> HashSet<usize> {
    let mut set = HashSet::new();
    for s in &model.skins {
        for &j in &s.joints {
            set.insert(j);
        }
    }
    set
}

fn node_depth(model: &LoadedGltfModel, mut idx: usize) -> usize {
    let mut depth = 0usize;
    let mut guard = 0usize;
    while let Some(p) = model.nodes.get(idx).and_then(|n| n.parent) {
        if p == idx || guard > model.nodes.len() {
            break;
        }
        depth += 1;
        idx = p;
        guard += 1;
    }
    depth
}

fn build_target_lookup(
    model: &LoadedGltfModel,
) -> (HashMap<BoneId, usize>, HashMap<String, usize>) {
    let skinned = skinned_joint_set(model);
    let mut by_name: HashMap<String, usize> = HashMap::new();
    // Pass 1: skinned joints have strict priority over auxiliary/IK helper nodes
    for (ni, n) in model.nodes.iter().enumerate() {
        if skinned.contains(&ni) {
            let k = normalize_bone_key(&n.name);
            if !k.is_empty() {
                by_name.entry(k.clone()).or_insert(ni);
                if let Some(fk) = canonical_finger_key(&k) {
                    by_name.entry(fk.to_string()).or_insert(ni);
                }
            }
        }
    }
    // Pass 2: non-skinned nodes fill remaining names
    for (ni, n) in model.nodes.iter().enumerate() {
        let k = normalize_bone_key(&n.name);
        if !k.is_empty() {
            by_name.entry(k.clone()).or_insert(ni);
            if let Some(fk) = canonical_finger_key(&k) {
                by_name.entry(fk.to_string()).or_insert(ni);
            }
        }
    }
    let mut by_bone = model.humanoid_map.clone();
    for (ni, n) in model.nodes.iter().enumerate() {
        if skinned.is_empty() || skinned.contains(&ni) {
            if let Some(bid) = canonical_mixamo_or_humanoid_alias(&normalize_bone_key(&n.name)) {
                by_bone.entry(bid).or_insert(ni);
            }
        }
    }
    (by_bone, by_name)
}

fn source_to_target_node_map(
    src: &LoadedGltfModel,
    tgt: &LoadedGltfModel,
) -> (HashMap<usize, usize>, Option<usize>) {
    let src_skinned = skinned_joint_set(src);
    let (tgt_by_bone, tgt_by_name) = build_target_lookup(tgt);
    let mut map: HashMap<usize, usize> = HashMap::new();

    // Reverse source humanoid map first
    let mut src_node_to_bone: HashMap<usize, BoneId> = HashMap::new();
    for (&bid, &ni) in &src.humanoid_map {
        src_node_to_bone.insert(ni, bid);
    }

    for (s_ni, s_node) in src.nodes.iter().enumerate() {
        let s_key = normalize_bone_key(&s_node.name);
        let bid_opt = src_node_to_bone
            .get(&s_ni)
            .copied()
            .or_else(|| canonical_mixamo_or_humanoid_alias(&s_key));
        let candidate = bid_opt
            .and_then(|bid| tgt_by_bone.get(&bid).copied())
            .or_else(|| {
                (!s_key.is_empty())
                    .then(|| {
                        tgt_by_name.get(&s_key).copied().or_else(|| {
                            canonical_finger_key(&s_key).and_then(|fk| tgt_by_name.get(fk).copied())
                        })
                    })
                    .flatten()
            });

        if let Some(t_ni) = candidate {
            // If another source node already claimed `t_ni`, prefer skinned joints
            let replace = !map.values().any(|&v| v == t_ni) || src_skinned.contains(&s_ni);
            if replace {
                map.insert(s_ni, t_ni);
            }
        }
    }

    // Identify single shallowest root translation node (Hips / Pelvis preferred)
    let hips_src = src
        .humanoid_map
        .get(&BoneId::Pelvis)
        .copied()
        .or_else(|| {
            src.nodes
                .iter()
                .enumerate()
                .find(|(_, n)| {
                    canonical_mixamo_or_humanoid_alias(&normalize_bone_key(&n.name))
                        == Some(BoneId::Pelvis)
                })
                .map(|(i, _)| i)
        })
        .filter(|i| map.contains_key(i));

    let root_trans_src = hips_src.or_else(|| {
        map.keys()
            .copied()
            .min_by_key(|&ni| (node_depth(src, ni), ni))
    });

    (map, root_trans_src)
}

fn rest_parent_world_rot(model: &LoadedGltfModel, node_idx: usize) -> Quat {
    model
        .nodes
        .get(node_idx)
        .and_then(|n| n.parent)
        .and_then(|pi| model.rest_world_rots.get(pi).copied())
        .unwrap_or(Quat::IDENTITY)
}

fn rest_world_hip_vec(model: &LoadedGltfModel, hip_idx: usize) -> Vec3 {
    model
        .rest_world_pos
        .get(hip_idx)
        .copied()
        .unwrap_or_else(|| {
            model
                .nodes
                .get(hip_idx)
                .map(|n| n.rest_t)
                .unwrap_or(Vec3::ZERO)
        })
}

pub fn compute_hip_height_ratio(
    src: &LoadedGltfModel,
    tgt: &LoadedGltfModel,
    src_hip_idx: usize,
    tgt_hip_idx: usize,
) -> f32 {
    let s_hip_p = rest_world_hip_vec(src, src_hip_idx);
    let t_hip_p = rest_world_hip_vec(tgt, tgt_hip_idx);
    let s_h = (s_hip_p.y - src.min_y).max(0.0);
    let t_h = (t_hip_p.y - tgt.min_y).max(0.0);
    if s_h > 1e-6 && t_h > 1e-6 {
        return (t_h / s_h).clamp(0.25, 4.0);
    }
    let s_len = s_hip_p.length();
    let t_len = t_hip_p.length();
    if s_len > 1e-6 && t_len > 1e-6 {
        return (t_len / s_len).clamp(0.25, 4.0);
    }
    let fallback_s = src.rest_hip_height_m;
    let fallback_t = tgt.rest_hip_height_m;
    if fallback_s > 1e-6 && fallback_t > 1e-6 {
        (fallback_t / fallback_s).clamp(0.25, 4.0)
    } else {
        1.0
    }
}

/// Retargets an external `GltfAnimClip` from `src` onto `tgt` using normalized joint matching,
/// hip-height-ratio root displacement scaling (preserving `CubicSpline` tangents), parent-space
/// basis conjugation for rotations, and dropping `Scale` channels.
pub fn retarget_gltf_clip_to_target(
    clip: &GltfAnimClip,
    src: &LoadedGltfModel,
    tgt: &LoadedGltfModel,
) -> GltfAnimClip {
    let (node_map, root_trans_src) = source_to_target_node_map(src, tgt);
    let ratio = root_trans_src
        .and_then(|s_hip| node_map.get(&s_hip).map(|&t_hip| (s_hip, t_hip)))
        .map(|(s_hip, t_hip)| compute_hip_height_ratio(src, tgt, s_hip, t_hip))
        .unwrap_or_else(|| {
            (tgt.rest_hip_height_m / src.rest_hip_height_m.max(1e-4)).clamp(0.25, 4.0)
        });

    let mut out_channels = Vec::with_capacity(clip.channels.len());
    for ch in &clip.channels {
        let Some(&t_ni) = node_map.get(&ch.node_idx) else {
            continue;
        };
        let r_s_parent = rest_parent_world_rot(src, ch.node_idx);
        let r_t_parent = rest_parent_world_rot(tgt, t_ni);
        // Basis transfer matrix: maps local vector/rotation from source parent space into target parent space
        let q_parent_transfer = (r_t_parent.inverse() * r_s_parent).normalize();

        match &ch.values {
            GltfChannelValues::Translations(vs) => {
                // Keep translation only for shallowest humanoid root (`Hips`) so target bone lengths stay intact
                if Some(ch.node_idx) != root_trans_src {
                    continue;
                }
                let delta_mat = Mat3::from_quat(q_parent_transfer) * ratio;
                let s_rest = src.nodes[ch.node_idx].rest_t;
                let t_rest = tgt.nodes[t_ni].rest_t;
                let is_cubic = ch.interpolation == GltfInterpolation::CubicSpline;
                let mapped: Vec<Vec3> = vs
                    .iter()
                    .enumerate()
                    .map(|(k, &v)| {
                        if is_cubic && (k % 3 != 1) {
                            delta_mat * v
                        } else {
                            t_rest + delta_mat * (v - s_rest)
                        }
                    })
                    .collect();
                out_channels.push(GltfAnimChannel {
                    node_idx: t_ni,
                    times: ch.times.clone(),
                    interpolation: ch.interpolation,
                    values: GltfChannelValues::Translations(mapped),
                });
            }
            GltfChannelValues::Rotations(qs) => {
                let s_rest_inv = src.nodes[ch.node_idx].rest_r.inverse();
                let t_rest = tgt.nodes[t_ni].rest_r;
                let is_cubic = ch.interpolation == GltfInterpolation::CubicSpline;
                let mut prev_val: Option<Quat> = None;
                let mapped: Vec<Quat> = qs
                    .iter()
                    .enumerate()
                    .map(|(k, &q_s)| {
                        if is_cubic && (k % 3 != 1) {
                            // Tangent vector in quaternion xyzw space rotated cleanly by parent conjugation
                            let v = q_parent_transfer * Vec3::new(q_s.x, q_s.y, q_s.z);
                            Quat::from_xyzw(v.x, v.y, v.z, q_s.w)
                        } else {
                            // Local delta on source conjugated into target parent space, anchored at target rest
                            let q_local_delta = (q_s * s_rest_inv).normalize();
                            let conj_delta =
                                (q_parent_transfer * q_local_delta * q_parent_transfer.inverse())
                                    .normalize();
                            let mut q_out = (conj_delta * t_rest).normalize();
                            // Double-cover sign continuity so SLERP never wraps the long way around
                            if let Some(prev) = prev_val {
                                if q_out.dot(prev) < 0.0 {
                                    q_out = -q_out;
                                }
                            }
                            prev_val = Some(q_out);
                            q_out
                        }
                    })
                    .collect();
                out_channels.push(GltfAnimChannel {
                    node_idx: t_ni,
                    times: ch.times.clone(),
                    interpolation: ch.interpolation,
                    values: GltfChannelValues::Rotations(mapped),
                });
            }
            GltfChannelValues::Scales(_) => {
                // Intentionally drop Scale tracks so source scaling never distorts target skeletal proportions
            }
        }
    }

    GltfAnimClip {
        name: clip.name.clone(),
        duration: clip.duration,
        channels: out_channels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gltf_model::{compute_rest_world_transforms, GltfNode};

    fn make_two_bone_model(name_prefix: &str, hip_y: f32, parent_rot: Quat) -> LoadedGltfModel {
        let nodes = vec![
            GltfNode {
                name: format!("{name_prefix}Armature"),
                parent: None,
                rest_t: Vec3::ZERO,
                rest_r: parent_rot,
                rest_s: Vec3::ONE,
                mesh_idx: None,
                skin_idx: None,
            },
            GltfNode {
                name: format!("{name_prefix}Hips"),
                parent: Some(0),
                rest_t: parent_rot.inverse() * Vec3::new(0.0, hip_y, 0.0),
                rest_r: Quat::IDENTITY,
                rest_s: Vec3::ONE,
                mesh_idx: None,
                skin_idx: None,
            },
            GltfNode {
                name: format!("{name_prefix}LeftArm"),
                parent: Some(1),
                rest_t: Vec3::new(-0.2, 0.4, 0.0),
                rest_r: Quat::IDENTITY,
                rest_s: Vec3::ONE,
                mesh_idx: None,
                skin_idx: None,
            },
        ];
        let (mats, rots) = compute_rest_world_transforms(&nodes);
        let world_pos: Vec<Vec3> = mats.iter().map(|m| m.w_axis.truncate()).collect();
        LoadedGltfModel {
            cache_id: "test".into(),
            nodes,
            meshes: Vec::new(),
            skins: Vec::new(),
            textures: Vec::new(),
            animations: Vec::new(),
            humanoid_map: HashMap::from([(BoneId::Pelvis, 1), (BoneId::UpperArmL, 2)]),
            left_eye_node: None,
            right_eye_node: None,
            expressions: Vec::new(),
            spring_chains: Vec::new(),
            rest_world_rots: rots,
            rest_world_pos: world_pos,
            min_y: 0.0,
            rest_height_m: hip_y * 1.9,
            rest_hip_height_m: hip_y,
        }
    }

    #[test]
    fn retargets_mixamo_prefixed_cubic_spline_by_hip_height_ratio_and_drops_scale() {
        // Source hip 0.50m, Target hip 1.00m => ratio = 2.0, with 90-deg parent Y rotation mismatch
        let src = make_two_bone_model(
            "mixamorig:",
            0.50,
            Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
        );
        let tgt = make_two_bone_model("VRM_", 1.00, Quat::IDENTITY);

        let src_hip_rest = src.nodes[1].rest_t;
        // Source moves +0.10m upward in Y (with tangent = 0.05 upward) in CubicSpline `[in, val, out]`
        let clip = GltfAnimClip {
            name: "Jump".into(),
            duration: 1.0,
            channels: vec![
                GltfAnimChannel {
                    node_idx: 1,
                    times: vec![0.0, 1.0],
                    interpolation: GltfInterpolation::CubicSpline,
                    values: GltfChannelValues::Translations(vec![
                        Vec3::ZERO,
                        src_hip_rest,
                        Vec3::new(0.0, 0.05, 0.0),
                        Vec3::new(0.0, 0.05, 0.0),
                        src_hip_rest + Vec3::new(0.0, 0.10, 0.0),
                        Vec3::ZERO,
                    ]),
                },
                GltfAnimChannel {
                    node_idx: 2,
                    times: vec![0.0, 1.0],
                    interpolation: GltfInterpolation::Linear,
                    values: GltfChannelValues::Scales(vec![Vec3::splat(2.5), Vec3::splat(2.5)]),
                },
                GltfAnimChannel {
                    node_idx: 2,
                    times: vec![0.0, 1.0],
                    interpolation: GltfInterpolation::Linear,
                    values: GltfChannelValues::Rotations(vec![
                        Quat::IDENTITY,
                        Quat::from_rotation_x(0.8),
                    ]),
                },
            ],
        };

        let out = retarget_gltf_clip_to_target(&clip, &src, &tgt);
        // Scale track MUST be dropped => 2 tracks remain (root Translation + arm Rotation)
        assert_eq!(out.channels.len(), 2);

        let GltfChannelValues::Translations(ref trans) = out.channels[0].values else {
            panic!("expected Translations");
        };
        // Key 1 value: tgt rest (0, 1.0, 0) + ratio(2.0) * 0.10 Y = 1.20m!
        assert!(
            (trans[4].y - 1.20).abs() < 1e-4,
            "expected y=1.20, got {:?}",
            trans[4]
        );
        // CubicSpline tangent index 2: scaled by ratio(2.0) -> 0.10m/s
        assert!(
            (trans[2].y - 0.10).abs() < 1e-4,
            "expected tangent y=0.10, got {:?}",
            trans[2]
        );

        let GltfChannelValues::Rotations(ref rots) = out.channels[1].values else {
            panic!("expected Rotations");
        };
        // Rest frame preserves rest, and world-space 90-deg parent Y conjugated x-rot becomes z-rot
        let ang = rots[1]
            .angle_between(Quat::from_rotation_z(-0.8))
            .min(rots[1].angle_between(Quat::from_rotation_z(0.8)));
        assert!(
            ang < 1e-3,
            "expected conjugated 90-deg world axis transfer, got {:?}",
            rots[1]
        );
    }

    #[test]
    fn measures_anatomical_axes_finger_aliases_and_quaternion_continuity() {
        // 1. Finger alias matching (Mixamo LeftHandIndex1 <-> VRM leftIndexProximal) + quat sign continuity
        let mut src = make_two_bone_model("mixamorig:", 0.80, Quat::IDENTITY);
        src.nodes.push(GltfNode {
            name: "mixamorig:LeftHandIndex1".into(),
            parent: Some(1),
            rest_t: Vec3::ZERO,
            rest_r: Quat::IDENTITY,
            rest_s: Vec3::ONE,
            mesh_idx: None,
            skin_idx: None,
        });
        let (s_mats, s_rots) = compute_rest_world_transforms(&src.nodes);
        src.rest_world_rots = s_rots;
        src.rest_world_pos = s_mats.iter().map(|m| m.w_axis.truncate()).collect();

        let mut tgt = make_two_bone_model("VRM_", 0.80, Quat::IDENTITY);
        tgt.nodes.push(GltfNode {
            name: "leftIndexProximal".into(),
            parent: Some(1),
            rest_t: Vec3::ZERO,
            rest_r: Quat::IDENTITY,
            rest_s: Vec3::ONE,
            mesh_idx: None,
            skin_idx: None,
        });
        let (t_mats, t_rots) = compute_rest_world_transforms(&tgt.nodes);
        tgt.rest_world_rots = t_rots;
        tgt.rest_world_pos = t_mats.iter().map(|m| m.w_axis.truncate()).collect();

        let q0 = Quat::from_rotation_x(0.2);
        let q1_flipped = -Quat::from_rotation_x(0.3); // antipodal representation of close rotation!
        let clip = GltfAnimClip {
            name: "FingerWave".into(),
            duration: 0.5,
            channels: vec![GltfAnimChannel {
                node_idx: 3,
                times: vec![0.0, 0.5],
                interpolation: GltfInterpolation::Linear,
                values: GltfChannelValues::Rotations(vec![q0, q1_flipped]),
            }],
        };
        let out = retarget_gltf_clip_to_target(&clip, &src, &tgt);
        assert_eq!(
            out.channels.len(),
            1,
            "finger Mixamo->VRM alias must map cleanly"
        );
        assert_eq!(out.channels[0].node_idx, 3);
        let GltfChannelValues::Rotations(ref rq) = out.channels[0].values else {
            panic!("expected Rotations");
        };
        assert!(
            rq[0].dot(rq[1]) >= 0.0,
            "antipodal quaternion sign flip must be normalized for SLERP"
        );

        // 2. Anatomical axes & reflection detection (Right vs Left hip lateral placement)
        let build_full_lr = |hip_l_x: f32, hip_r_x: f32| -> LoadedGltfModel {
            let nodes = vec![
                GltfNode {
                    name: "Hips".into(),
                    parent: None,
                    rest_t: Vec3::new(0.0, 0.9, 0.0),
                    rest_r: Quat::IDENTITY,
                    rest_s: Vec3::ONE,
                    mesh_idx: None,
                    skin_idx: None,
                },
                GltfNode {
                    name: "Neck".into(),
                    parent: Some(0),
                    rest_t: Vec3::new(0.0, 0.45, 0.0),
                    rest_r: Quat::IDENTITY,
                    rest_s: Vec3::ONE,
                    mesh_idx: None,
                    skin_idx: None,
                },
                GltfNode {
                    name: "LeftUpLeg".into(),
                    parent: Some(0),
                    rest_t: Vec3::new(hip_l_x, -0.05, 0.0),
                    rest_r: Quat::IDENTITY,
                    rest_s: Vec3::ONE,
                    mesh_idx: None,
                    skin_idx: None,
                },
                GltfNode {
                    name: "RightUpLeg".into(),
                    parent: Some(0),
                    rest_t: Vec3::new(hip_r_x, -0.05, 0.0),
                    rest_r: Quat::IDENTITY,
                    rest_s: Vec3::ONE,
                    mesh_idx: None,
                    skin_idx: None,
                },
                GltfNode {
                    name: "LeftFoot".into(),
                    parent: Some(2),
                    rest_t: Vec3::new(0.0, -0.8, 0.0),
                    rest_r: Quat::IDENTITY,
                    rest_s: Vec3::ONE,
                    mesh_idx: None,
                    skin_idx: None,
                },
                GltfNode {
                    name: "LeftToeBase".into(),
                    parent: Some(4),
                    rest_t: Vec3::new(0.0, -0.05, 0.14),
                    rest_r: Quat::IDENTITY,
                    rest_s: Vec3::ONE,
                    mesh_idx: None,
                    skin_idx: None,
                },
            ];
            let (mats, rots) = compute_rest_world_transforms(&nodes);
            LoadedGltfModel {
                cache_id: "axes".into(),
                nodes,
                meshes: Vec::new(),
                skins: Vec::new(),
                textures: Vec::new(),
                animations: Vec::new(),
                humanoid_map: HashMap::from([
                    (BoneId::Pelvis, 0),
                    (BoneId::Neck, 1),
                    (BoneId::ThighL, 2),
                    (BoneId::ThighR, 3),
                    (BoneId::FootL, 4),
                    (BoneId::ToeL, 5),
                ]),
                left_eye_node: None,
                right_eye_node: None,
                expressions: Vec::new(),
                spring_chains: Vec::new(),
                rest_world_rots: rots,
                rest_world_pos: mats.iter().map(|m| m.w_axis.truncate()).collect(),
                min_y: 0.0,
                rest_height_m: 1.65,
                rest_hip_height_m: 0.9,
            }
        };
        let rig_mixamo_lh = build_full_lr(0.10, -0.10);
        let rig_mirrored = build_full_lr(-0.10, 0.10);
        let rep = measure_retarget_alignment(&rig_mixamo_lh, &rig_mirrored).expect("alignment");
        assert!(
            rep.is_reflection_mismatch,
            "opposite L/R hip chirality must flag reflection mismatch: {:?}",
            rep
        );
    }
}
