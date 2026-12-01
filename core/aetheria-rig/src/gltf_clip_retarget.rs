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

use crate::gltf_model::{GltfAnimChannel, GltfAnimClip, GltfChannelValues, GltfInterpolation, LoadedGltfModel};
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
    tail.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn canonical_mixamo_or_humanoid_alias(norm: &str) -> Option<BoneId> {
    match norm {
        "hips" | "pelvis" | "rootpelvis" => Some(BoneId::Pelvis),
        "spine" => Some(BoneId::SpineLower),
        "spine1" | "spine2" | "spine01" | "spine02" | "chest" | "upperchest" => Some(BoneId::SpineUpper),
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

fn build_target_lookup(model: &LoadedGltfModel) -> (HashMap<BoneId, usize>, HashMap<String, usize>) {
    let skinned = skinned_joint_set(model);
    let mut by_name: HashMap<String, usize> = HashMap::new();
    // Pass 1: skinned joints have strict priority over auxiliary/IK helper nodes
    for (ni, n) in model.nodes.iter().enumerate() {
        if skinned.contains(&ni) {
            let k = normalize_bone_key(&n.name);
            if !k.is_empty() {
                by_name.entry(k).or_insert(ni);
            }
        }
    }
    // Pass 2: non-skinned nodes fill remaining names
    for (ni, n) in model.nodes.iter().enumerate() {
        let k = normalize_bone_key(&n.name);
        if !k.is_empty() {
            by_name.entry(k).or_insert(ni);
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
            .or_else(|| (!s_key.is_empty()).then(|| tgt_by_name.get(&s_key).copied()).flatten());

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
                .find(|(_, n)| canonical_mixamo_or_humanoid_alias(&normalize_bone_key(&n.name)) == Some(BoneId::Pelvis))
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
        .unwrap_or_else(|| model.nodes.get(hip_idx).map(|n| n.rest_t).unwrap_or(Vec3::ZERO))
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
        .unwrap_or_else(|| (tgt.rest_hip_height_m / src.rest_hip_height_m.max(1e-4)).clamp(0.25, 4.0));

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
                            let conj_delta = (q_parent_transfer * q_local_delta * q_parent_transfer.inverse()).normalize();
                            (conj_delta * t_rest).normalize()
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
        let src = make_two_bone_model("mixamorig:", 0.50, Quat::from_rotation_y(std::f32::consts::FRAC_PI_2));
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
                        Vec3::ZERO, src_hip_rest, Vec3::new(0.0, 0.05, 0.0),
                        Vec3::new(0.0, 0.05, 0.0), src_hip_rest + Vec3::new(0.0, 0.10, 0.0), Vec3::ZERO,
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
        assert!((trans[4].y - 1.20).abs() < 1e-4, "expected y=1.20, got {:?}", trans[4]);
        // CubicSpline tangent index 2: scaled by ratio(2.0) -> 0.10m/s
        assert!((trans[2].y - 0.10).abs() < 1e-4, "expected tangent y=0.10, got {:?}", trans[2]);

        let GltfChannelValues::Rotations(ref rots) = out.channels[1].values else {
            panic!("expected Rotations");
        };
        // Rest frame preserves rest, and world-space 90-deg parent Y conjugated x-rot becomes z-rot
        let ang = rots[1].angle_between(Quat::from_rotation_z(-0.8))
            .min(rots[1].angle_between(Quat::from_rotation_z(0.8)));
        assert!(ang < 1e-3, "expected conjugated 90-deg world axis transfer, got {:?}", rots[1]);
    }
}
