//! Fase B — Custom Skeleton Extension (`custom_skeleton.rs`).
//!
//! Extends the 22-bone `WorldSkeleton` with declarative `CustomBoneChainSpec` hierarchies
//! (tails, wings, long ears, scarves, tentacles) supporting `mirrorX` symmetry, limits,
//! and spring presets, producing world rest/posed bone transforms & joint segments for skinning.

use crate::skeleton::{BoneId, WorldSkeleton, BONE_COUNT};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const MAX_CUSTOM_CHAINS: usize = 16;
pub const MAX_CHAIN_SEGMENTS: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomBoneChainSpec {
    pub name: String,
    pub attach: String,
    #[serde(default)]
    pub offset: [f32; 3],
    pub dir: [f32; 3],
    #[serde(default = "default_segments")]
    pub segments: usize,
    pub length: f32,
    #[serde(default)]
    pub spring: Option<String>,
    #[serde(default, alias = "limitsDeg")]
    pub limits_deg: Option<[f32; 2]>,
    #[serde(default, alias = "mirrorX")]
    pub mirror_x: Option<String>,
}

fn default_segments() -> usize {
    3
}

#[derive(Debug, Clone)]
pub struct CompiledChainBone {
    pub chain_name: String,
    pub seg_index: usize,
    pub parent_base_bone: Option<BoneId>,
    pub parent_custom_idx: Option<usize>,
    pub local_offset: Vec3,
    pub tip_offset: Vec3,
    pub limits_deg: [f32; 2],
    pub spring_preset: String,
}

#[derive(Debug, Clone)]
pub struct CompiledCustomSkeleton {
    pub bones: Vec<CompiledChainBone>,
    pub chain_ranges: HashMap<String, (usize, usize)>,
}

fn push_chain(
    name: &str,
    attach: BoneId,
    offset: Vec3,
    dir: Vec3,
    segments: usize,
    length: f32,
    limits_deg: [f32; 2],
    spring_preset: &str,
    out_bones: &mut Vec<CompiledChainBone>,
    ranges: &mut HashMap<String, (usize, usize)>,
) {
    let dir_n = if dir.length_squared() > 1e-6 { dir.normalize() } else { Vec3::Y };
    let seg_len = length / (segments as f32);
    let start_idx = out_bones.len();
    for s in 0..segments {
        let bone = CompiledChainBone {
            chain_name: name.to_string(),
            seg_index: s,
            parent_base_bone: if s == 0 { Some(attach) } else { None },
            parent_custom_idx: if s == 0 { None } else { Some(out_bones.len() - 1) },
            local_offset: if s == 0 { offset } else { dir_n * seg_len },
            tip_offset: dir_n * seg_len,
            limits_deg,
            spring_preset: spring_preset.to_string(),
        };
        out_bones.push(bone);
    }
    ranges.insert(name.to_string(), (start_idx, segments));
}

pub fn compile_custom_chains(chains: &[CustomBoneChainSpec]) -> Result<CompiledCustomSkeleton, String> {
    if chains.len() > MAX_CUSTOM_CHAINS {
        return Err(format!(
            "[PERIKSA] skeleton.chains.len()={} melebihi batas {MAX_CUSTOM_CHAINS}",
            chains.len()
        ));
    }
    let mut seen_names = HashSet::new();
    let mut out_bones = Vec::new();
    let mut chain_ranges = HashMap::new();

    for (ci, c) in chains.iter().enumerate() {
        let name = c.name.trim();
        if name.is_empty() || !seen_names.insert(name.to_string()) {
            return Err(format!("[PERIKSA] skeleton.chains[{ci}].name '{}' kosong atau ganda", c.name));
        }
        let attach_bone = BoneId::from_name(&c.attach).ok_or_else(|| {
            format!("[PERIKSA] skeleton.chains[{ci}].attach='{}' bukan BoneId valid", c.attach)
        })?;
        if c.segments == 0 || c.segments > MAX_CHAIN_SEGMENTS {
            return Err(format!(
                "[PERIKSA] skeleton.chains[{ci}].segments={} harus 1..={MAX_CHAIN_SEGMENTS}",
                c.segments
            ));
        }
        if !c.length.is_finite() || c.length <= 0.01 || c.length > 4.0 {
            return Err(format!(
                "[PERIKSA] skeleton.chains[{ci}].length={} harus dalam (0.01..=4.0]",
                c.length
            ));
        }
        if c.offset.iter().any(|v| !v.is_finite()) || c.dir.iter().any(|v| !v.is_finite()) {
            return Err(format!("[PERIKSA] skeleton.chains[{ci}] offset/dir mengandung NaN/Inf"));
        }
        let dir = Vec3::from_array(c.dir);
        if dir.length_squared() <= 1e-6 {
            return Err(format!("[PERIKSA] skeleton.chains[{ci}].dir tidak boleh nol"));
        }
        let limits = c.limits_deg.unwrap_or([-45.0, 45.0]);
        if !limits[0].is_finite() || !limits[1].is_finite() || limits[0] > limits[1] {
            return Err(format!("[PERIKSA] skeleton.chains[{ci}].limitsDeg tidak valid"));
        }
        let spring = c.spring.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("cloth");
        if !matches!(spring.to_ascii_lowercase().as_str(), "cloth" | "fluffy" | "bouncy" | "stiff" | "none") {
            return Err(format!(
                "[PERIKSA] skeleton.chains[{ci}].spring='{spring}' tidak dikenal (nilai valid: [cloth, fluffy, bouncy, stiff, none])"
            ));
        }

        let offset = Vec3::from_array(c.offset);
        push_chain(name, attach_bone, offset, dir, c.segments, c.length, limits, spring, &mut out_bones, &mut chain_ranges);

        if let Some(ref mname) = c.mirror_x {
            let mtrimmed = mname.trim();
            if mtrimmed.is_empty() || !seen_names.insert(mtrimmed.to_string()) {
                return Err(format!("[PERIKSA] skeleton.chains[{ci}].mirrorX='{}' kosong/ganda", mname));
            }
            push_chain(
                mtrimmed,
                mirror_bone_x(attach_bone),
                Vec3::new(-offset.x, offset.y, offset.z),
                Vec3::new(-dir.x, dir.y, dir.z),
                c.segments,
                c.length,
                limits,
                spring,
                &mut out_bones,
                &mut chain_ranges,
            );
        }
    }

    Ok(CompiledCustomSkeleton { bones: out_bones, chain_ranges })
}

fn mirror_bone_x(b: BoneId) -> BoneId {
    match b {
        BoneId::ClavicleL => BoneId::ClavicleR,
        BoneId::UpperArmL => BoneId::UpperArmR,
        BoneId::ForeArmL => BoneId::ForeArmR,
        BoneId::HandL => BoneId::HandR,
        BoneId::ThighL => BoneId::ThighR,
        BoneId::ShinL => BoneId::ShinR,
        BoneId::FootL => BoneId::FootR,
        BoneId::ToeL => BoneId::ToeR,
        BoneId::ClavicleR => BoneId::ClavicleL,
        BoneId::UpperArmR => BoneId::UpperArmL,
        BoneId::ForeArmR => BoneId::ForeArmL,
        BoneId::HandR => BoneId::HandL,
        BoneId::ThighR => BoneId::ThighL,
        BoneId::ShinR => BoneId::ShinL,
        BoneId::FootR => BoneId::FootL,
        BoneId::ToeR => BoneId::ToeL,
        other => other,
    }
}

impl CompiledCustomSkeleton {
    /// Evaluates world `(pos, rot, tip_pos)` and 4x4 matrices for all 22 base bones + N custom chain bones.
    pub fn evaluate_world_matrices(&self, skel: &WorldSkeleton, time_sec: f32) -> (Vec<Mat4>, Vec<(Vec3, Vec3)>) {
        let total = BONE_COUNT + self.bones.len();
        let mut mats = Vec::with_capacity(total);
        let mut segs = Vec::with_capacity(total);

        for b in BoneId::ALL {
            let bi = b.idx();
            let p = skel.world_pos[bi];
            let r = skel.world_rot[bi];
            mats.push(Mat4::from_rotation_translation(r, p));
            let tip = p + r * (skel.props.local_bind_offset(b) * skel.scale);
            segs.push((p, tip));
        }

        let mut custom_pos = Vec::with_capacity(self.bones.len());
        let mut custom_rot = Vec::with_capacity(self.bones.len());
        for b in &self.bones {
            let (p_pos, p_rot) = if let Some(base) = b.parent_base_bone {
                (skel.world_pos[base.idx()], skel.world_rot[base.idx()])
            } else if let Some(ci) = b.parent_custom_idx {
                (custom_pos[ci], custom_rot[ci])
            } else {
                (Vec3::ZERO, Quat::IDENTITY)
            };

            let (amp_deg, hz) = match b.spring_preset.as_str() {
                "fluffy" => (7.5, 2.1),
                "bouncy" => (10.5, 3.0),
                "cloth" => (8.5, 2.5),
                "stiff" => (2.5, 1.5),
                _ => (0.0, 0.0),
            };
            let ph = b.seg_index as f32 * 0.55;
            let wave = if amp_deg > 0.0 {
                (amp_deg * (time_sec * std::f32::consts::TAU * hz - ph).sin())
                    .clamp(b.limits_deg[0], b.limits_deg[1])
            } else {
                0.0
            };
            let local_r = Quat::from_euler(glam::EulerRot::YXZ, 0.0, wave.to_radians(), (wave * 0.45).to_radians());
            let pos = p_pos + p_rot * (b.local_offset * skel.scale);
            let rot = (p_rot * local_r).normalize();
            custom_pos.push(pos);
            custom_rot.push(rot);
            mats.push(Mat4::from_rotation_translation(rot, pos));
            segs.push((pos, pos + rot * (b.tip_offset * skel.scale)));
        }
        (mats, segs)
    }

    pub fn chain_bone_indices(&self, name: &str) -> Option<Vec<usize>> {
        self.chain_ranges
            .get(name.trim())
            .map(|&(start, len)| (0..len).map(|i| BONE_COUNT + start + i).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::{RigProportions, SkeletonPose};

    #[test]
    fn custom_chains_expand_mirror_symmetry_and_reject_invalid() {
        let chains = vec![
            CustomBoneChainSpec {
                name: "tail".into(), attach: "Pelvis".into(), offset: [0.0, 0.02, -0.08],
                dir: [0.0, 0.2, -1.0], segments: 4, length: 0.55, spring: Some("fluffy".into()),
                limits_deg: Some([-35.0, 35.0]), mirror_x: None,
            },
            CustomBoneChainSpec {
                name: "ear_L".into(), attach: "Head".into(), offset: [-0.11, 0.16, 0.0],
                dir: [-0.35, 1.0, 0.0], segments: 2, length: 0.22, spring: Some("bouncy".into()),
                limits_deg: Some([-25.0, 25.0]), mirror_x: Some("ear_R".into()),
            },
        ];
        let compiled = compile_custom_chains(&chains).expect("valid chains");
        assert_eq!(compiled.chain_bone_indices("tail").unwrap(), vec![22, 23, 24, 25]);
        assert_eq!(compiled.chain_bone_indices("ear_L").unwrap(), vec![26, 27]);
        assert_eq!(compiled.chain_bone_indices("ear_R").unwrap(), vec![28, 29]);

        let skel = WorldSkeleton::solve(&SkeletonPose::default(), RigProportions::for_preset("fox_chibi", Some("chibi")), 1.0);
        let (mats_a, segs_a) = compiled.evaluate_world_matrices(&skel, 0.8);
        let (mats_b, _) = compiled.evaluate_world_matrices(&skel, 0.8);
        assert_eq!(mats_a.len(), 30);
        assert_eq!(segs_a.len(), 30);
        assert_eq!(mats_a, mats_b);

        let bad = vec![CustomBoneChainSpec {
            name: "bad".into(), attach: "NoSuchBone".into(), offset: [0.0; 3], dir: [0.0, 1.0, 0.0],
            segments: 2, length: 0.3, spring: None, limits_deg: None, mirror_x: None,
        }];
        assert!(compile_custom_chains(&bad).unwrap_err().contains("[PERIKSA]"));
    }
}
