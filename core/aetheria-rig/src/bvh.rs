//! Pure-Rust `.bvh` motion-capture parser and Mixamo / CMU -> 22-bone Aetheria Rig retargeter.

use crate::skeleton::{BoneId, SkeletonPose, BONE_COUNT};
use glam::{Quat, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BvhChannel {
    Xpos,
    Ypos,
    Zpos,
    Xrot,
    Yrot,
    Zrot,
}

#[derive(Debug, Clone)]
pub struct BvhJoint {
    pub name: String,
    pub mapped_bone: Option<BoneId>,
    pub offset: Vec3,
    pub channels: Vec<BvhChannel>,
    pub channel_start: usize,
}

#[derive(Debug, Clone)]
pub struct BvhClip {
    pub joints: Vec<BvhJoint>,
    pub frame_time: f32,
    pub frames: Vec<Vec<f32>>,
    pub total_channels: usize,
    pub auto_scale: f32,
}

/// Maps standard Mixamo (`mixamorig:*`), CMU, and Blender/Rigify joint names to `BoneId`.
pub fn map_bvh_joint_to_bone(raw_name: &str) -> Option<BoneId> {
    let stripped = raw_name
        .trim()
        .rsplit(':')
        .next()
        .unwrap_or(raw_name)
        .to_ascii_lowercase()
        .replace(['-', ' '], "_");

    match stripped.as_str() {
        "hips" | "pelvis" | "root" => Some(BoneId::Pelvis),
        "spine" | "lowerback" | "spine_lower" => Some(BoneId::SpineLower),
        "spine1" | "spine2" | "chest" | "upperback" | "spine_upper" => Some(BoneId::SpineUpper),
        "neck" | "neck1" => Some(BoneId::Neck),
        "head" => Some(BoneId::Head),
        "leftshoulder" | "lcollar" | "clavicle_l" | "clavicle.l" => Some(BoneId::ClavicleL),
        "leftarm" | "lshldr" | "leftupperarm" | "upperarm_l" | "upperarm.l" => Some(BoneId::UpperArmL),
        "leftforearm" | "lforearm" | "leftlowerarm" | "forearm_l" | "forearm.l" => Some(BoneId::ForeArmL),
        "lefthand" | "lhand" | "hand_l" | "hand.l" => Some(BoneId::HandL),
        "rightshoulder" | "rcollar" | "clavicle_r" | "clavicle.r" => Some(BoneId::ClavicleR),
        "rightarm" | "rshldr" | "rightupperarm" | "upperarm_r" | "upperarm.r" => Some(BoneId::UpperArmR),
        "rightforearm" | "rforearm" | "rightlowerarm" | "forearm_r" | "forearm.r" => Some(BoneId::ForeArmR),
        "righthand" | "rhand" | "hand_r" | "hand.r" => Some(BoneId::HandR),
        "leftupleg" | "lthigh" | "leftthigh" | "thigh_l" | "thigh.l" => Some(BoneId::ThighL),
        "leftleg" | "lshin" | "leftshin" | "shin_l" | "shin.l" => Some(BoneId::ShinL),
        "leftfoot" | "lfoot" | "foot_l" | "foot.l" => Some(BoneId::FootL),
        "lefttoebase" | "ltoe" | "toe_l" | "toe.l" => Some(BoneId::ToeL),
        "rightupleg" | "rthigh" | "rightthigh" | "thigh_r" | "thigh.r" => Some(BoneId::ThighR),
        "rightleg" | "rshin" | "rightshin" | "shin_r" | "shin.r" => Some(BoneId::ShinR),
        "rightfoot" | "rfoot" | "foot_r" | "foot.r" => Some(BoneId::FootR),
        "righttoebase" | "rtoe" | "toe_r" | "toe.r" => Some(BoneId::ToeR),
        _ => None,
    }
}

fn parse_channel(tok: &str) -> Option<BvhChannel> {
    match tok.trim().to_ascii_lowercase().as_str() {
        "xposition" => Some(BvhChannel::Xpos),
        "yposition" => Some(BvhChannel::Ypos),
        "zposition" => Some(BvhChannel::Zpos),
        "xrotation" => Some(BvhChannel::Xrot),
        "yrotation" => Some(BvhChannel::Yrot),
        "zrotation" => Some(BvhChannel::Zrot),
        _ => None,
    }
}

impl BvhClip {
    /// Parses an ASCII `.bvh` file into a retargetable `BvhClip`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut joints: Vec<BvhJoint> = Vec::new();
        let mut total_channels = 0usize;
        let mut in_motion = false;
        let mut in_end_site = false;
        let mut frame_time = 1.0 / 30.0f32;
        let mut frames: Vec<Vec<f32>> = Vec::new();

        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            if !in_motion {
                if line.eq_ignore_ascii_case("MOTION") {
                    in_motion = true;
                    continue;
                }
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.is_empty() {
                    continue;
                }
                match parts[0].to_ascii_uppercase().as_str() {
                    "ROOT" | "JOINT" => {
                        in_end_site = false;
                        let name = parts.get(1).copied().unwrap_or("Joint").to_string();
                        joints.push(BvhJoint {
                            mapped_bone: map_bvh_joint_to_bone(&name),
                            name,
                            offset: Vec3::ZERO,
                            channels: Vec::new(),
                            channel_start: total_channels,
                        });
                    }
                    "END" => {
                        in_end_site = true;
                    }
                    "}" => {
                        in_end_site = false;
                    }
                    "OFFSET" if !in_end_site => {
                        if let Some(j) = joints.last_mut() {
                            if parts.len() >= 4 {
                                let x = parts[1].parse::<f32>().unwrap_or(0.0);
                                let y = parts[2].parse::<f32>().unwrap_or(0.0);
                                let z = parts[3].parse::<f32>().unwrap_or(0.0);
                                j.offset = Vec3::new(x, y, z);
                            }
                        }
                    }
                    "CHANNELS" if !in_end_site => {
                        if let Some(j) = joints.last_mut() {
                            let count = parts.get(1).and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                            j.channel_start = total_channels;
                            for tok in parts.iter().skip(2).take(count) {
                                if let Some(ch) = parse_channel(tok) {
                                    j.channels.push(ch);
                                }
                            }
                            total_channels += j.channels.len();
                        }
                    }
                    _ => {}
                }
            } else {
                let upper = line.to_ascii_uppercase();
                if upper.starts_with("FRAMES:") {
                    continue;
                }
                if upper.starts_with("FRAME TIME:") {
                    if let Some(val) = line.split(':').nth(1).and_then(|s| s.trim().parse::<f32>().ok()) {
                        if val > 1e-4 && val < 2.0 {
                            frame_time = val;
                        }
                    }
                    continue;
                }
                let row: Vec<f32> = line
                    .split_whitespace()
                    .filter_map(|s| s.parse::<f32>().ok())
                    .collect();
                if row.len() >= total_channels && total_channels > 0 {
                    frames.push(row);
                }
            }
        }

        if joints.is_empty() || frames.is_empty() {
            return Err("BVH file contains no valid joints or motion frames".to_string());
        }

        // Auto-detect centimeter (Mixamo ~90cm hip) vs meter (~0.9m hip) unit scale
        let max_off = joints
            .iter()
            .map(|j| j.offset.length())
            .fold(0.0f32, f32::max);
        let auto_scale = if max_off > 5.0 { 0.006 } else { 0.62 };

        Ok(Self {
            joints,
            frame_time,
            frames,
            total_channels,
            auto_scale,
        })
    }

    pub fn duration_sec(&self) -> f32 {
        (self.frames.len().saturating_sub(1) as f32) * self.frame_time
    }

    fn eval_frame_pose(&self, frame_idx: usize) -> (Vec3, [Quat; BONE_COUNT]) {
        let row = &self.frames[frame_idx.min(self.frames.len() - 1)];
        let mut rots = [Quat::IDENTITY; BONE_COUNT];
        let mut root_trans = Vec3::ZERO;

        for j in &self.joints {
            let mut pos = Vec3::ZERO;
            let mut has_pos = false;
            let mut q = Quat::IDENTITY;
            for (ci, &ch) in j.channels.iter().enumerate() {
                let val = row.get(j.channel_start + ci).copied().unwrap_or(0.0);
                match ch {
                    BvhChannel::Xpos => { pos.x = val; has_pos = true; }
                    BvhChannel::Ypos => { pos.y = val; has_pos = true; }
                    BvhChannel::Zpos => { pos.z = val; has_pos = true; }
                    BvhChannel::Xrot => q *= Quat::from_rotation_x(val.to_radians()),
                    BvhChannel::Yrot => q *= Quat::from_rotation_y(val.to_radians()),
                    BvhChannel::Zrot => q *= Quat::from_rotation_z(val.to_radians()),
                }
            }
            if has_pos && j.mapped_bone == Some(BoneId::Pelvis) {
                root_trans = pos * self.auto_scale;
            }
            if let Some(bone) = j.mapped_bone {
                // Accumulate when Spine1 + Spine2 both map to SpineUpper
                let idx = bone.idx();
                rots[idx] = (rots[idx] * q).normalize();
            }
        }
        (root_trans, rots)
    }

    /// Samples a smoothly interpolated `SkeletonPose` at `local_t` (looped seamlessly).
    pub fn sample_pose(
        &self,
        local_t: f32,
        anchor_pos: Vec3,
        yaw_rad: f32,
    ) -> SkeletonPose {
        let n = self.frames.len();
        if n == 0 {
            return SkeletonPose::default();
        }
        let dur = self.duration_sec().max(self.frame_time);
        let wrapped_t = local_t.rem_euclid(dur);
        let f_pos = wrapped_t / self.frame_time;
        let i0 = (f_pos.floor() as usize).min(n - 1);
        let i1 = (i0 + 1).min(n - 1);
        let alpha = (f_pos - i0 as f32).clamp(0.0, 1.0);

        let (p0, r0) = self.eval_frame_pose(i0);
        let (p1, r1) = self.eval_frame_pose(i1);
        let (p_ref, _) = self.eval_frame_pose(0);

        let delta = p0.lerp(p1, alpha) - p_ref;
        let mut local_rot = [Quat::IDENTITY; BONE_COUNT];
        for i in 0..BONE_COUNT {
            local_rot[i] = r0[i].slerp(r1[i], alpha);
        }

        let rot_y = Quat::from_rotation_y(yaw_rad);
        SkeletonPose {
            root_pos: anchor_pos + rot_y * Vec3::new(delta.x, 0.0, delta.z),
            root_yaw_rad: yaw_rad,
            pelvis_offset: Vec3::new(0.0, delta.y.clamp(-0.28, 0.25), 0.0),
            squash_stretch: Vec3::ONE,
            local_rot,
            foot_ik_l: None,
            foot_ik_r: None,
            hand_ik_l: None,
            hand_ik_r: None,
        }
    }

    /// Samples a `.bvh` pose with automatic proportion-aware floor grounding & stance foot-locking:
    /// prevents mocap feet from sinking below `y = 0` or skating during low-velocity ground contact.
    pub fn sample_pose_grounded(
        &self,
        local_t: f32,
        anchor_pos: Vec3,
        yaw_rad: f32,
        props: crate::skeleton::RigProportions,
        scale: f32,
    ) -> SkeletonPose {
        let mut pose = self.sample_pose(local_t, anchor_pos, yaw_rad);
        let dt = self.frame_time.max(1.0 / 60.0);
        let prev_pose = self.sample_pose((local_t - dt).max(0.0), anchor_pos, yaw_rad);

        let fk_cur = crate::skeleton::WorldSkeleton::solve(&pose, props, scale);
        let fk_prev = crate::skeleton::WorldSkeleton::solve(&prev_pose, props, scale);

        let ankle_h = props.ankle_height * scale;
        let fl = fk_cur.bone_pos(BoneId::FootL);
        let fr = fk_cur.bone_pos(BoneId::FootR);
        let fl_prev = fk_prev.bone_pos(BoneId::FootL);
        let fr_prev = fk_prev.bone_pos(BoneId::FootR);

        // Lift pelvis smoothly if either retargeted mocap foot dips below floor
        let min_foot_y = fl.y.min(fr.y);
        let ground_lift = if min_foot_y < ankle_h {
            ankle_h - min_foot_y
        } else {
            0.0
        };
        pose.pelvis_offset.y += ground_lift;

        // Engage ground-locked Foot IK on stance foot (low height + low horizontal velocity)
        let make_foot_lock = |cur: Vec3, prev: Vec3| -> Option<crate::skeleton::FootIkTarget> {
            let lifted_y = cur.y + ground_lift;
            let horiz_speed = Vec3::new(cur.x - prev.x, 0.0, cur.z - prev.z).length() / dt;
            if lifted_y <= ankle_h + 0.032 * scale && horiz_speed < 0.30 {
                Some(crate::skeleton::FootIkTarget {
                    world_pos: Vec3::new(cur.x, ankle_h, cur.z),
                    ground_locked: true,
                    foot_yaw_rad: yaw_rad,
                    foot_pitch_rad: 0.0,
                })
            } else {
                None
            }
        };
        pose.foot_ik_l = make_foot_lock(fl, fl_prev);
        pose.foot_ik_r = make_foot_lock(fr, fr_prev);
        pose
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::{RigProportions, WorldSkeleton};

    const SAMPLE_MIXAMO_BVH: &str = r#"HIERARCHY
ROOT mixamorig:Hips
{
  OFFSET 0.0 90.0 0.0
  CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation
  JOINT mixamorig:Spine
  {
    OFFSET 0.0 12.0 0.0
    CHANNELS 3 Zrotation Xrotation Yrotation
    JOINT mixamorig:Spine2
    {
      OFFSET 0.0 18.0 0.0
      CHANNELS 3 Zrotation Xrotation Yrotation
      JOINT mixamorig:Head
      {
        OFFSET 0.0 16.0 0.0
        CHANNELS 3 Zrotation Xrotation Yrotation
        End Site
        {
          OFFSET 0.0 15.0 0.0
        }
      }
      JOINT mixamorig:RightArm
      {
        OFFSET 15.0 10.0 0.0
        CHANNELS 3 Zrotation Xrotation Yrotation
        JOINT mixamorig:RightForeArm
        {
          OFFSET 0.0 -22.0 0.0
          CHANNELS 3 Zrotation Xrotation Yrotation
          End Site
          {
            OFFSET 0.0 -20.0 0.0
          }
        }
      }
    }
  }
}
MOTION
Frames: 3
Frame Time: 0.0416667
0.0 90.0 0.0 0.0 0.0 0.0  0.0 5.0 0.0  0.0 0.0 0.0  0.0 0.0 0.0  30.0 -15.0 0.0  20.0 0.0 0.0
0.0 92.0 15.0 0.0 0.0 5.0  0.0 8.0 0.0  0.0 0.0 -4.0  0.0 -5.0 6.0  85.0 -25.0 0.0  45.0 0.0 0.0
0.0 90.0 30.0 0.0 0.0 0.0  0.0 5.0 0.0  0.0 0.0 0.0  0.0 0.0 0.0  30.0 -15.0 0.0  20.0 0.0 0.0
"#;

    #[test]
    fn bvh_parses_mixamo_hierarchy_retargets_and_interpolates_smoothly() {
        let clip = BvhClip::parse(SAMPLE_MIXAMO_BVH).expect("parse bvh");
        assert_eq!(clip.frames.len(), 3);
        assert_eq!(clip.total_channels, 21);
        assert!(clip.joints.iter().any(|j| j.mapped_bone == Some(BoneId::UpperArmR)));
        assert!(clip.joints.iter().any(|j| j.mapped_bone == Some(BoneId::Head)));

        let p_mid = clip.sample_pose(0.021, Vec3::ZERO, 0.0);
        assert!(p_mid.root_pos.z > 0.01, "expected forward root delta from BVH, got {:?}", p_mid.root_pos);
        let skel = WorldSkeleton::solve(&p_mid, RigProportions::default(), 1.0);
        assert!(skel.bone_pos(BoneId::Head).y > 0.8);

        // Grounded BVH retargeting clamps feet cleanly at or above ankle_height with zero floor penetration
        let props = RigProportions::anime_hero();
        let p_g = clip.sample_pose_grounded(0.0, Vec3::ZERO, 0.0, props, 1.0);
        let skel_g = WorldSkeleton::solve(&p_g, props, 1.0);
        assert!(skel_g.bone_pos(BoneId::FootL).y >= props.ankle_height - 0.002);
        assert!(skel_g.bone_pos(BoneId::FootR).y >= props.ankle_height - 0.002);
    }
}
