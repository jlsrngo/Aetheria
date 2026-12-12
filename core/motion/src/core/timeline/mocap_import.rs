//! Mocap import (`aetheria-motion`, roadmap M05) — Biovision Hierarchy (BVH) parser that
//! turns motion-capture text into deterministic scalar tracks and FK joint positions.
//!
//! BVH is the interchange format produced by common mocap tools (and Blender's importer
//! under `io/fbx`/`io/usd`-adjacent motion paths). Parsing is strict: malformed hierarchy,
//! wrong channel counts, or frame-count mismatches are hard `[CHECK]` errors.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::core::timeline::interpolation::ScalarKeyframe;

/// One joint of a BVH hierarchy (Blender `io` mocap importer equivalent data).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BvhJoint {
    pub name: String,
    pub offset: [f32; 3],
    pub channels: Vec<String>,
    pub children: Vec<BvhJoint>,
    pub end_site: Option<[f32; 3]>,
}

/// A parsed BVH clip: hierarchy + raw per-frame channel values in declaration order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BvhClip {
    pub root: BvhJoint,
    pub fps: f32,
    /// `frames[i]` holds every channel value of frame `i`, in preorder declaration order.
    pub frames: Vec<Vec<f32>>,
}

struct TokenCursor<'a> {
    tokens: Vec<&'a str>,
    pos: usize,
}

impl<'a> TokenCursor<'a> {
    fn next(&mut self) -> Result<&'a str, String> {
        let tok = self
            .tokens
            .get(self.pos)
            .copied()
            .ok_or("[CHECK] Unexpected end of BVH data")?;
        self.pos += 1;
        Ok(tok)
    }

    fn peek(&self) -> Option<&'a str> {
        self.tokens.get(self.pos).copied()
    }

    fn expect(&mut self, expected: &str) -> Result<(), String> {
        let tok = self.next()?;
        if tok.eq_ignore_ascii_case(expected) {
            Ok(())
        } else {
            Err(format!("[CHECK] BVH parse: expected '{expected}', found '{tok}'"))
        }
    }

    fn number(&mut self) -> Result<f32, String> {
        let tok = self.next()?;
        tok.parse::<f32>()
            .map_err(|_| format!("[CHECK] BVH parse: expected number, found '{tok}'"))
    }
}

fn parse_joint_after_kind(
    cursor: &mut TokenCursor,
    depth: usize,
) -> Result<BvhJoint, String> {
    if depth > 256 {
        return Err("[CHECK] BVH hierarchy nesting too deep".into());
    }
    let name = cursor.next()?.to_string();
    cursor.expect("{")?;
    let mut offset = [0.0f32; 3];
    let mut channels: Vec<String> = Vec::new();
    let mut children: Vec<BvhJoint> = Vec::new();
    let mut end_site: Option<[f32; 3]> = None;
    loop {
        match cursor.peek() {
            Some(tok) if tok.eq_ignore_ascii_case("OFFSET") => {
                cursor.next()?;
                offset = [cursor.number()?, cursor.number()?, cursor.number()?];
            }
            Some(tok) if tok.eq_ignore_ascii_case("CHANNELS") => {
                cursor.next()?;
                let count_tok = cursor.next()?;
                let count: usize = count_tok
                    .parse()
                    .map_err(|_| format!("[CHECK] BVH parse: invalid channel count '{count_tok}'"))?;
                channels = Vec::with_capacity(count);
                for _ in 0..count {
                    channels.push(cursor.next()?.to_string());
                }
            }
            Some(tok) if tok.eq_ignore_ascii_case("JOINT") => {
                cursor.next()?;
                children.push(parse_joint_after_kind(cursor, depth + 1)?);
            }
            Some(tok) if tok.eq_ignore_ascii_case("End") => {
                cursor.next()?;
                cursor.expect("Site")?;
                cursor.expect("{")?;
                cursor.expect("OFFSET")?;
                end_site = Some([cursor.number()?, cursor.number()?, cursor.number()?]);
                cursor.expect("}")?;
            }
            Some("}") => {
                cursor.next()?;
                break;
            }
            Some(tok) => {
                return Err(format!("[CHECK] BVH parse: unexpected token '{tok}' in joint '{name}'"));
            }
            None => return Err("[CHECK] BVH parse: unterminated joint block".into()),
        }
    }
    Ok(BvhJoint {
        name,
        offset,
        channels,
        children,
        end_site,
    })
}

fn count_channels(joint: &BvhJoint) -> usize {
    joint.channels.len()
        + joint
            .children
            .iter()
            .map(count_channels)
            .sum::<usize>()
}

/// Parses a complete BVH document (hierarchy + motion frames).
pub fn parse_bvh(text: &str) -> Result<BvhClip, String> {
    let spaced = text.replace('{', " { ").replace('}', " } ");
    let owned_tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut cursor = TokenCursor {
        tokens: owned_tokens,
        pos: 0,
    };

    cursor.expect("HIERARCHY")?;
    let root_kind = cursor.next()?;
    if !root_kind.eq_ignore_ascii_case("ROOT") {
        return Err(format!("[CHECK] BVH parse: expected ROOT joint, found '{root_kind}'"));
    }
    let root = parse_joint_after_kind(&mut cursor, 0)?;

    cursor.expect("MOTION")?;
    cursor.expect("Frames:")?;
    let frame_count_tok = cursor.next()?;
    let frame_count: usize = frame_count_tok
        .parse()
        .map_err(|_| format!("[CHECK] BVH parse: invalid frame count '{frame_count_tok}'"))?;
    cursor.expect("Frame")?;
    cursor.expect("Time:")?;
    let frame_time = cursor.number()?;
    if !(frame_time > 0.0 && frame_time.is_finite()) {
        return Err("[CHECK] BVH frame time must be positive and finite".into());
    }

    let channels_per_frame = count_channels(&root);
    let _total_values = frame_count.checked_mul(channels_per_frame).ok_or("[CHECK] BVH frame count overflow")?;
    let mut frames: Vec<Vec<f32>> = Vec::with_capacity(frame_count);
    for _ in 0..frame_count {
        let mut row = Vec::with_capacity(channels_per_frame);
        for _ in 0..channels_per_frame {
            row.push(cursor.number()?);
        }
        frames.push(row);
    }
    if cursor.peek().is_some() {
        return Err("[CHECK] BVH motion data has trailing values beyond declared frames/channels".into());
    }
    Ok(BvhClip {
        root,
        fps: 1.0 / frame_time,
        frames,
    })
}

fn collect_joint_names(joint: &BvhJoint, out: &mut Vec<String>) {
    out.push(joint.name.clone());
    for child in &joint.children {
        collect_joint_names(child, out);
    }
}

/// Flat preorder joint names (matches channel declaration order).
pub fn bvh_joint_names(clip: &BvhClip) -> Vec<String> {
    let mut out = Vec::new();
    collect_joint_names(&clip.root, &mut out);
    out
}

fn collect_tracks(
    joint: &BvhJoint,
    clip: &BvhClip,
    cursor: &mut usize,
    out: &mut Vec<(String, Vec<ScalarKeyframe>)>,
) {
    for channel in &joint.channels {
        let idx = *cursor;
        *cursor += 1;
        let keys: Vec<ScalarKeyframe> = clip
            .frames
            .iter()
            .enumerate()
            .map(|(f, row)| ScalarKeyframe {
                t: f as f32 / clip.fps,
                value: row[idx],
                ease: Some("linear".into()),
                bezier: None,
                ..Default::default()
            })
            .collect();
        out.push((format!("{}.{}", joint.name, channel), keys));
    }
    for child in &joint.children {
        collect_tracks(child, clip, cursor, out);
    }
}

/// Converts every BVH channel into a `(joint.channel, keyframes)` scalar track.
pub fn bvh_to_scalar_tracks(clip: &BvhClip) -> Vec<(String, Vec<ScalarKeyframe>)> {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    collect_tracks(&clip.root, clip, &mut cursor, &mut out);
    out
}

fn rotation_quat_for_channels(channels: &[String], values: &[f64]) -> Quat {
    let mut q = Quat::IDENTITY;
    let mut vals = values.iter();
    for name in channels {
        let is_rotation = name.ends_with("rotation");
        if !is_rotation {
            continue;
        }
        let Some(value) = vals.next() else { break };
        let axis_value = (*value as f32).to_radians();
        let local = if name.eq_ignore_ascii_case("Xrotation") {
            Quat::from_rotation_x(axis_value)
        } else if name.eq_ignore_ascii_case("Yrotation") {
            Quat::from_rotation_y(axis_value)
        } else {
            Quat::from_rotation_z(axis_value)
        };
        q *= local;
    }
    q
}

fn fk_traverse(
    joint: &BvhJoint,
    frame_values: &[f32],
    cursor: &mut usize,
    parent_pos: Vec3,
    parent_rot: Quat,
    is_root: bool,
    out: &mut Vec<(String, Vec3)>,
) {
    let mut pos_offset = Vec3::new(joint.offset[0], joint.offset[1], joint.offset[2]);
    let mut rotation_values: Vec<f64> = Vec::new();
    for channel in &joint.channels {
        let v = frame_values.get(*cursor).copied().unwrap_or(0.0);
        *cursor += 1;
        if channel.eq_ignore_ascii_case("Xposition") {
            pos_offset.x = v;
        } else if channel.eq_ignore_ascii_case("Yposition") {
            pos_offset.y = v;
        } else if channel.eq_ignore_ascii_case("Zposition") {
            pos_offset.z = v;
        } else if channel.ends_with("rotation") {
            rotation_values.push(v as f64);
        }
    }
    let local_rot = rotation_quat_for_channels(&joint.channels, &rotation_values);
    let (world_pos, world_rot) = if is_root {
        (pos_offset, local_rot)
    } else {
        (
            parent_pos + parent_rot * pos_offset,
            parent_rot * local_rot,
        )
    };
    out.push((joint.name.clone(), world_pos));
    for child in &joint.children {
        fk_traverse(child, frame_values, cursor, world_pos, world_rot, false, out);
    }
}

/// Forward-kinematics joint world positions for one frame (preorder, joint names included).
pub fn bvh_frame_positions(clip: &BvhClip, frame_index: usize) -> Result<Vec<(String, Vec3)>, String> {
    let row = clip
        .frames
        .get(frame_index)
        .ok_or_else(|| format!("[CHECK] BVH frame {frame_index} out of range ({} frames)", clip.frames.len()))?;
    let mut out = Vec::new();
    let mut cursor = 0usize;
    fk_traverse(&clip.root, row, &mut cursor, Vec3::ZERO, Quat::IDENTITY, true, &mut out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "HIERARCHY\nROOT Hips\n{\n OFFSET 0 100 0\n CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation\n JOINT Spine\n {\n  OFFSET 0 10 0\n  CHANNELS 3 Xrotation Yrotation Zrotation\n  End Site\n  {\n   OFFSET 0 20 0\n  }\n }\n}\nMOTION\nFrames: 3\nFrame Time: 0.0333333\n0 100 0 0 0 0 0 0 0\n0 100 0 90 0 0 0 0 0\n1 101 0 0 0 0 10 0 0\n";

    #[test]
    fn parses_hierarchy_frames_and_channel_tracks() {
        let clip = parse_bvh(SAMPLE).unwrap();
        assert_eq!(bvh_joint_names(&clip), vec!["Hips".to_string(), "Spine".to_string()]);
        assert_eq!(clip.frames.len(), 3);
        assert!((clip.fps - 30.0).abs() < 0.01);
        let tracks = bvh_to_scalar_tracks(&clip);
        assert_eq!(tracks.len(), 9);
        let (name, keys) = &tracks[0];
        assert_eq!(name, "Hips.Xposition");
        assert_eq!(keys.len(), 3);
        assert_eq!(keys[2].value, 1.0);
        assert!((keys[1].t - 1.0 / 30.0).abs() < 1e-5);
    }

    #[test]
    fn fk_positions_apply_offsets_and_rotations() {
        let clip = parse_bvh(SAMPLE).unwrap();
        let f0 = bvh_frame_positions(&clip, 0).unwrap();
        assert_eq!(f0[0].1, Vec3::new(0.0, 100.0, 0.0));
        assert_eq!(f0[1].1, Vec3::new(0.0, 110.0, 0.0));

        // Frame 1: hips Z-rotation 90 degrees -> spine offset (0,10,0) maps to (-10,0,0) direction.
        let f1 = bvh_frame_positions(&clip, 1).unwrap();
        let spine = f1[1].1;
        assert!((spine.x + 10.0).abs() < 1e-3 && (spine.y - 100.0).abs() < 1e-3, "spine={spine}");
        assert!(bvh_frame_positions(&clip, 3).is_err());
    }

    #[test]
    fn malformed_bvh_is_rejected() {
        assert!(parse_bvh("").is_err());
        assert!(parse_bvh("HIERARCHY ROOT Hips { OFFSET 0 0 0 CHANNELS 1 Xposition }").is_err());
        // Declared 3 frames of 9 channels, but only 2 rows of data.
        let short = SAMPLE.replace("1 101 0 0 0 0 10 0 0", "");
        assert!(parse_bvh(&short).is_err());
        // Trailing garbage after declared data.
        let long = format!("{SAMPLE}999 ");
        assert!(parse_bvh(&long).is_err());
    }
}
