//! Tier 2 data-driven free bone channels (`customChannels` in `ChannelMotionDoc`).
//!
//! Lets JSON documents bind named numeric degree channels directly to any 22-bone
//! `BoneId` (`pitch` | `yaw` | `roll`) via `SkeletonPose` Euler YXZ composition,
//! without adding Rust structs or DSL rules (Prompt 22 STOP-1 Tier 2).

use crate::control_channels::ControlChannels;
use crate::skeleton::{BoneId, SkeletonPose, BONE_COUNT};
use glam::{EulerRot, Quat};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const MAX_CUSTOM_BONE_CHANNELS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoneAxis {
    Pitch,
    Yaw,
    Roll,
}

impl BoneAxis {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pitch" | "x" => Some(Self::Pitch),
            "yaw" | "y" => Some(Self::Yaw),
            "roll" | "z" => Some(Self::Roll),
            _ => None,
        }
    }

    pub fn valid_names() -> &'static [&'static str] {
        &["pitch", "yaw", "roll"]
    }
}

/// Shared sanitization bounds for both Tier 1 registry channels and Tier 2 bone channels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChannelBounds {
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub wrap: bool,
}

pub fn sanitize_bounds_value(b: ChannelBounds, raw: f32) -> f32 {
    if !raw.is_finite() {
        return b.default;
    }
    if b.wrap {
        let span = (b.max - b.min).max(1e-6);
        let shifted = (raw - b.default).rem_euclid(span);
        if shifted > (b.max - b.default) {
            shifted - span + b.default
        } else {
            shifted + b.default
        }
    } else {
        raw.clamp(b.min, b.max)
    }
}

/// JSON declaration for a custom bone degree channel (`customChannels[]`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomBoneChannelDef {
    pub id: String,
    pub bone: String,
    pub axis: String,
    pub min: f32,
    pub max: f32,
    #[serde(default)]
    pub default: f32,
    #[serde(default)]
    pub wrap: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompiledBoneChannel {
    pub bone: BoneId,
    pub axis: BoneAxis,
    pub bounds: ChannelBounds,
}

fn valid_bone_names_csv() -> String {
    BoneId::ALL
        .iter()
        .map(|b| b.name())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Validates and indexes `customChannels` against Tier 1 `ControlChannels` to prevent collisions.
pub fn compile_custom_bone_channels(
    defs: &[CustomBoneChannelDef],
    reg: &ControlChannels,
) -> Result<(Vec<CompiledBoneChannel>, HashMap<String, usize>), String> {
    if defs.len() > MAX_CUSTOM_BONE_CHANNELS {
        return Err(format!(
            "[PERIKSA] channelMotion.customChannels.len()={} melebihi batas {MAX_CUSTOM_BONE_CHANNELS}",
            defs.len()
        ));
    }
    let mut compiled = Vec::with_capacity(defs.len());
    let mut by_id = HashMap::with_capacity(defs.len());
    for (ci, def) in defs.iter().enumerate() {
        let pfx = format!("customChannels[{ci}]");
        let id = def.id.trim();
        if id.is_empty() || id.chars().any(char::is_whitespace) {
            return Err(format!(
                "[PERIKSA] {pfx}.id='{}' tidak boleh kosong atau mengandung spasi",
                def.id
            ));
        }
        if reg.is_discrete(id) || reg.index_of(id).is_ok() {
            return Err(format!(
                "[PERIKSA] {pfx}.id='{id}' bentrok dengan kanal bawaan Tier 1"
            ));
        }
        if by_id.contains_key(id) {
            return Err(format!("[PERIKSA] {pfx}.id='{id}' terdefinisi ganda"));
        }
        let bone = BoneId::from_name(&def.bone).ok_or_else(|| {
            format!(
                "[PERIKSA] {pfx}.bone='{}' tidak dikenal (nilai valid: [{}])",
                def.bone,
                valid_bone_names_csv()
            )
        })?;
        let axis = BoneAxis::parse(&def.axis).ok_or_else(|| {
            format!(
                "[PERIKSA] {pfx}.axis='{}' tidak dikenal (nilai valid: [{}])",
                def.axis,
                BoneAxis::valid_names().join(", ")
            )
        })?;
        if !def.min.is_finite() || !def.max.is_finite() || !def.default.is_finite() {
            return Err(format!(
                "[PERIKSA] {pfx} ('{id}') min/max/default harus finite"
            ));
        }
        if def.min >= def.max {
            return Err(format!(
                "[PERIKSA] {pfx} ('{id}') min ({}) harus < max ({})",
                def.min, def.max
            ));
        }
        if def.min < -180.0 - 1e-4 || def.max > 180.0 + 1e-4 {
            return Err(format!(
                "[PERIKSA] {pfx} ('{id}') rentang derajat [{}, {}] di luar [-180, 180]",
                def.min, def.max
            ));
        }
        if def.default < def.min - 1e-5 || def.default > def.max + 1e-5 {
            return Err(format!(
                "[PERIKSA] {pfx} ('{id}') default ({}) di luar [{}, {}]",
                def.default, def.min, def.max
            ));
        }
        by_id.insert(id.to_string(), compiled.len());
        compiled.push(CompiledBoneChannel {
            bone,
            axis,
            bounds: ChannelBounds {
                min: def.min,
                max: def.max,
                default: def.default,
                wrap: def.wrap,
            },
        });
    }
    Ok((compiled, by_id))
}

/// Applies Tier 2 bone channel degree offsets onto `pose.local_rot` using `SkeletonPose::set_euler`
/// YXZ convention. Accumulates per-bone `(pitch, yaw, roll)` so multi-axis bindings combine cleanly.
pub fn apply_bone_channel_euler_deltas(
    pose: &mut SkeletonPose,
    samples: &[(CompiledBoneChannel, f32)],
) {
    if samples.is_empty() {
        return;
    }
    let mut accum = [[0.0f32; 3]; BONE_COUNT];
    let mut touched = [false; BONE_COUNT];
    for &(bc, deg) in samples {
        let val = sanitize_bounds_value(bc.bounds, deg);
        if !val.is_finite() {
            continue;
        }
        let bi = bc.bone.idx();
        touched[bi] = true;
        match bc.axis {
            BoneAxis::Pitch => accum[bi][0] += val,
            BoneAxis::Yaw => accum[bi][1] += val,
            BoneAxis::Roll => accum[bi][2] += val,
        }
    }
    for (bi, &is_touched) in touched.iter().enumerate() {
        if !is_touched {
            continue;
        }
        let [p_deg, y_deg, r_deg] = accum[bi];
        if p_deg.abs() <= 1e-5 && y_deg.abs() <= 1e-5 && r_deg.abs() <= 1e-5 {
            continue;
        }
        let delta = Quat::from_euler(
            EulerRot::YXZ,
            y_deg.to_radians(),
            p_deg.to_radians(),
            r_deg.to_radians(),
        );
        pose.local_rot[bi] = (pose.local_rot[bi] * delta).normalize();
    }
}
