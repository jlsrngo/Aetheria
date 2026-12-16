//! Full driver system (kernel parity K-RIG16): typed variables
//! (transform channel, distance, rotation difference, location
//! difference, single property, bone custom property), combination
//! shapes, and RBF / pose-space-deformation (PSD) corrective systems,
//! following Blender's driver model (`drivers` in `constraint.cc` /
//! `BKE_driver`). The legacy single-channel `RigConstraint::Driver`
//! variant remains unchanged for old stacks.

use crate::core::graph::skeleton::{BoneCustomProp, RigSkeleton};
use crate::shapekeys::ShapeKeyBank;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Bone channel read/written by drivers (superset of legacy `DriverChannel`
/// with scale channels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DrvChannel {
    RotX,
    RotY,
    RotZ,
    PosX,
    PosY,
    PosZ,
    ScaleX,
    ScaleY,
    ScaleZ,
}

impl DrvChannel {
    /// Parses lang-style channel names (`rot_x`, `pos_y`, `scale_z`, …).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "rot_x" | "rx" => Some(DrvChannel::RotX),
            "rot_y" | "ry" => Some(DrvChannel::RotY),
            "rot_z" | "rz" => Some(DrvChannel::RotZ),
            "pos_x" | "px" | "loc_x" => Some(DrvChannel::PosX),
            "pos_y" | "py" | "loc_y" => Some(DrvChannel::PosY),
            "pos_z" | "pz" | "loc_z" => Some(DrvChannel::PosZ),
            "scale_x" | "sx" => Some(DrvChannel::ScaleX),
            "scale_y" | "sy" => Some(DrvChannel::ScaleY),
            "scale_z" | "sz" => Some(DrvChannel::ScaleZ),
            _ => None,
        }
    }

    fn axis(self) -> usize {
        match self {
            DrvChannel::RotX | DrvChannel::PosX | DrvChannel::ScaleX => 0,
            DrvChannel::RotY | DrvChannel::PosY | DrvChannel::ScaleY => 1,
            _ => 2,
        }
    }
    fn is_rot(self) -> bool {
        matches!(self, DrvChannel::RotX | DrvChannel::RotY | DrvChannel::RotZ)
    }
    fn is_scale(self) -> bool {
        matches!(self, DrvChannel::ScaleX | DrvChannel::ScaleY | DrvChannel::ScaleZ)
    }
}

/// Space for transform-channel variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DriverSpace {
    /// Local pose channels on the bone.
    #[default]
    Pose,
    /// World-space transform components.
    World,
}

/// Typed driver variable source (Blender driver variable types subset).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DriverVariable {
    TransformChannel {
        bone: String,
        channel: DrvChannel,
        #[serde(default)]
        space: DriverSpace,
    },
    /// Euclidean distance between two bone heads (world).
    Distance { bone_a: String, bone_b: String },
    /// Rotation-difference magnitude in degrees between two bones.
    RotDiff { bone_a: String, bone_b: String },
    /// Signed location difference component (world) between two bone heads.
    LocDiff {
        bone_a: String,
        bone_b: String,
        axis: usize,
    },
    /// Named scalar control (legacy `source_ctrl` semantics).
    SingleProp { control: String },
    /// Typed custom property on a bone.
    CustomProp { bone: String, prop: String },
}

/// How multiple variables combine into one driver value
/// (Blender combination shapes subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DriverCombination {
    #[default]
    Single,
    Sum,
    Average,
    Min,
    Max,
}

/// Driver output destination.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DriverTarget {
    /// Shape-key weight in the named part's bank.
    ShapeKey { part: String, key: String },
    /// Bone local channel (rotations in degrees).
    BoneChannel { bone: String, channel: DrvChannel },
    /// Bone custom property (float; int rounds, bool thresholds at 0.5).
    CustomProp { bone: String, prop: String },
}

/// One driver: combine variables (or evaluate optional `expression`), scale + offset, write to target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverInstance {
    pub name: String,
    pub variables: Vec<DriverVariable>,
    #[serde(default)]
    pub combination: DriverCombination,
    #[serde(default = "default_one_f32_drv")]
    pub scale: f32,
    #[serde(default)]
    pub offset: f32,
    #[serde(default)]
    pub expression: Option<String>,
    pub target: DriverTarget,
}

fn default_one_f32_drv() -> f32 {
    1.0
}

fn prop_value(prop: &BoneCustomProp) -> f32 {
    match prop {
        BoneCustomProp::Float { value, .. } => *value,
        BoneCustomProp::Int { value, .. } => *value as f32,
        BoneCustomProp::Bool { value, .. } => {
            if *value {
                1.0
            } else {
                0.0
            }
        }
    }
}

fn channel_value(
    skel: &RigSkeleton,
    poses: &BTreeMap<String, crate::core::graph::skeleton::BoneWorldPose>,
    bone: &str,
    channel: DrvChannel,
    space: DriverSpace,
) -> f32 {
    let Some(b) = skel.bones.get(bone) else {
        return 0.0;
    };
    let axis = channel.axis();
    match space {
        DriverSpace::Pose => {
            if channel.is_rot() {
                let (x, y, z) = b.local_rotation().to_euler(glam::EulerRot::XYZ);
                [x, y, z][axis].to_degrees()
            } else if channel.is_scale() {
                [b.scale.x, b.scale.y, b.scale.z][axis]
            } else {
                [b.local_pos.x, b.local_pos.y, b.local_pos.z][axis]
            }
        }
        DriverSpace::World => {
            let Some(p) = poses.get(bone) else { return 0.0 };
            if channel.is_rot() {
                let (x, y, z) = p.world_rot.to_euler(glam::EulerRot::XYZ);
                [x, y, z][axis].to_degrees()
            } else if channel.is_scale() {
                let lin = glam::Mat3::from_cols(
                    Vec3::new(p.skin_mat.col(0).x, p.skin_mat.col(0).y, p.skin_mat.col(0).z),
                    Vec3::new(p.skin_mat.col(1).x, p.skin_mat.col(1).y, p.skin_mat.col(1).z),
                    Vec3::new(p.skin_mat.col(2).x, p.skin_mat.col(2).y, p.skin_mat.col(2).z),
                );
                [lin.col(0).length(), lin.col(1).length(), lin.col(2).length()][axis]
            } else {
                [p.world_head.x, p.world_head.y, p.world_head.z][axis]
            }
        }
    }
}

fn variable_value(
    skel: &RigSkeleton,
    poses: &BTreeMap<String, crate::core::graph::skeleton::BoneWorldPose>,
    controls: &BTreeMap<String, f32>,
    var: &DriverVariable,
) -> f32 {
    match var {
        DriverVariable::TransformChannel {
            bone,
            channel,
            space,
        } => channel_value(skel, poses, bone, *channel, *space),
        DriverVariable::Distance { bone_a, bone_b } => {
            let (Some(pa), Some(pb)) = (poses.get(bone_a), poses.get(bone_b)) else {
                return 0.0;
            };
            (pb.world_head - pa.world_head).length()
        }
        DriverVariable::RotDiff { bone_a, bone_b } => {
            let (Some(pa), Some(pb)) = (poses.get(bone_a), poses.get(bone_b)) else {
                return 0.0;
            };
            let dq = (pa.world_rot.inverse() * pb.world_rot).normalize();
            let (_, ang) = dq.to_axis_angle();
            ang.to_degrees().abs()
        }
        DriverVariable::LocDiff {
            bone_a,
            bone_b,
            axis,
        } => {
            let (Some(pa), Some(pb)) = (poses.get(bone_a), poses.get(bone_b)) else {
                return 0.0;
            };
            let d = pb.world_head - pa.world_head;
            [d.x, d.y, d.z][(*axis).min(2)]
        }
        DriverVariable::SingleProp { control } => controls.get(control).copied().unwrap_or(0.0),
        DriverVariable::CustomProp { bone, prop } => skel
            .bones
            .get(bone)
            .and_then(|b| b.custom_props.get(prop))
            .map(prop_value)
            .unwrap_or(0.0),
    }
}

/// Evaluates a Blender-style scripted driver expression (`+ - * / ^ ** %`,
/// parentheses, `var` / `x` / `var_0..var_N`, `pi` / `tau`, and standard
/// trig/math helpers) over the driver's evaluated variables and controls.
pub fn eval_driver_expression(
    expr: &str,
    values: &[f32],
    controls: &BTreeMap<String, f32>,
) -> Result<f32, String> {
    struct Parser<'a> {
        src: &'a [u8],
        pos: usize,
        values: &'a [f32],
        controls: &'a BTreeMap<String, f32>,
    }
    impl<'a> Parser<'a> {
        fn skip_ws(&mut self) {
            while self.pos < self.src.len() && self.src[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
        }
        fn peek(&mut self) -> Option<u8> {
            self.skip_ws();
            self.src.get(self.pos).copied()
        }
        fn parse_expr(&mut self) -> Result<f32, String> {
            let mut v = self.parse_term()?;
            while let Some(op) = self.peek() {
                if op == b'+' || op == b'-' {
                    self.pos += 1;
                    let r = self.parse_term()?;
                    v = if op == b'+' { v + r } else { v - r };
                } else {
                    break;
                }
            }
            Ok(v)
        }
        fn parse_term(&mut self) -> Result<f32, String> {
            let mut v = self.parse_power()?;
            while let Some(op) = self.peek() {
                if op == b'*' {
                    if self.src.get(self.pos + 1) == Some(&b'*') {
                        break;
                    }
                    self.pos += 1;
                    v *= self.parse_power()?;
                } else if op == b'/' || op == b'%' {
                    self.pos += 1;
                    let r = self.parse_power()?;
                    if op == b'/' {
                        v = if r.abs() > 1e-12 { v / r } else { 0.0 };
                    } else {
                        v = if r.abs() > 1e-12 { v % r } else { 0.0 };
                    }
                } else {
                    break;
                }
            }
            Ok(v)
        }
        fn parse_power(&mut self) -> Result<f32, String> {
            let base = self.parse_unary()?;
            self.skip_ws();
            if self.src.get(self.pos) == Some(&b'^') {
                self.pos += 1;
                return Ok(base.powf(self.parse_power()?));
            }
            if self.src.get(self.pos..self.pos + 2) == Some(b"**") {
                self.pos += 2;
                return Ok(base.powf(self.parse_power()?));
            }
            Ok(base)
        }
        fn parse_unary(&mut self) -> Result<f32, String> {
            match self.peek() {
                Some(b'-') => {
                    self.pos += 1;
                    Ok(-self.parse_unary()?)
                }
                Some(b'+') => {
                    self.pos += 1;
                    self.parse_unary()
                }
                _ => self.parse_primary(),
            }
        }
        fn parse_primary(&mut self) -> Result<f32, String> {
            match self.peek() {
                Some(b'(') => {
                    self.pos += 1;
                    let v = self.parse_expr()?;
                    if self.peek() != Some(b')') {
                        return Err("[CHECK] driver expression: missing ')'".into());
                    }
                    self.pos += 1;
                    Ok(v)
                }
                Some(c) if c.is_ascii_digit() || c == b'.' => {
                    let start = self.pos;
                    while self.pos < self.src.len()
                        && (self.src[self.pos].is_ascii_digit()
                            || self.src[self.pos] == b'.'
                            || self.src[self.pos] == b'e'
                            || self.src[self.pos] == b'E')
                    {
                        self.pos += 1;
                    }
                    let s = std::str::from_utf8(&self.src[start..self.pos])
                        .map_err(|_| "[CHECK] driver expression: invalid utf8".to_string())?;
                    s.parse::<f32>()
                        .map_err(|_| format!("[CHECK] driver expression: bad number '{s}'"))
                }
                Some(c) if c.is_ascii_alphabetic() || c == b'_' => {
                    let start = self.pos;
                    while self.pos < self.src.len()
                        && (self.src[self.pos].is_ascii_alphanumeric() || self.src[self.pos] == b'_')
                    {
                        self.pos += 1;
                    }
                    let ident = std::str::from_utf8(&self.src[start..self.pos])
                        .map_err(|_| "[CHECK] driver expression: invalid utf8".to_string())?;
                    if self.peek() == Some(b'(') {
                        self.pos += 1;
                        let mut args = Vec::new();
                        if self.peek() != Some(b')') {
                            loop {
                                args.push(self.parse_expr()?);
                                if self.peek() == Some(b',') {
                                    self.pos += 1;
                                } else {
                                    break;
                                }
                            }
                        }
                        if self.peek() != Some(b')') {
                            return Err(format!("[CHECK] driver expression: missing ')' in {ident}()"));
                        }
                        self.pos += 1;
                        let a0 = args.first().copied().unwrap_or(0.0);
                        let a1 = args.get(1).copied().unwrap_or(0.0);
                        let a2 = args.get(2).copied().unwrap_or(0.0);
                        return Ok(match ident {
                            "sin" => a0.sin(),
                            "cos" => a0.cos(),
                            "tan" => a0.tan(),
                            "asin" => a0.clamp(-1.0, 1.0).asin(),
                            "acos" => a0.clamp(-1.0, 1.0).acos(),
                            "atan" => a0.atan(),
                            "atan2" => a0.atan2(a1),
                            "sqrt" => a0.max(0.0).sqrt(),
                            "abs" => a0.abs(),
                            "floor" => a0.floor(),
                            "ceil" => a0.ceil(),
                            "round" => a0.round(),
                            "exp" => a0.exp(),
                            "log" | "ln" => a0.max(1e-12).ln(),
                            "pow" => a0.powf(a1),
                            "min" => a0.min(a1),
                            "max" => a0.max(a1),
                            "clamp" => a0.clamp(a1.min(a2), a1.max(a2)),
                            "lerp" => a0 + (a1 - a0) * a2,
                            "smoothstep" => {
                                let t = if (a1 - a0).abs() > 1e-12 {
                                    ((a2 - a0) / (a1 - a0)).clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                t * t * (3.0 - 2.0 * t)
                            }
                            _ => return Err(format!("[CHECK] driver expression: unknown fn '{ident}'")),
                        });
                    }
                    if ident == "pi" || ident == "PI" {
                        Ok(std::f32::consts::PI)
                    } else if ident == "tau" || ident == "TAU" {
                        Ok(std::f32::consts::TAU)
                    } else if ident == "var" || ident == "x" {
                        Ok(self.values.first().copied().unwrap_or(0.0))
                    } else if let Some(idx_s) = ident.strip_prefix("var_") {
                        let idx: usize = idx_s
                            .parse()
                            .map_err(|_| format!("[CHECK] driver expression: bad var '{ident}'"))?;
                        Ok(self.values.get(idx).copied().unwrap_or(0.0))
                    } else if let Some(&cv) = self.controls.get(ident) {
                        Ok(cv)
                    } else {
                        Ok(0.0)
                    }
                }
                _ => Err("[CHECK] driver expression: unexpected token".into()),
            }
        }
    }
    let mut p = Parser {
        src: expr.as_bytes(),
        pos: 0,
        values,
        controls,
    };
    let v = p.parse_expr()?;
    p.skip_ws();
    if p.pos != p.src.len() {
        return Err(format!("[CHECK] driver expression: trailing input '{}'", &expr[p.pos..]));
    }
    Ok(v)
}

/// Evaluates all drivers with multi-pass convergence (up to 3 passes when
/// bone channels or custom props are mutated so chained drivers read live
/// updated poses, RIG-04). Returns the number of applied drivers on the final pass.
pub fn evaluate_driver_system(
    skel: &mut RigSkeleton,
    controls: &BTreeMap<String, f32>,
    drivers: &[DriverInstance],
    banks: &mut BTreeMap<String, ShapeKeyBank>,
) -> Result<usize, String> {
    if drivers.is_empty() {
        return Ok(0);
    }
    let has_chained_writes = drivers.len() > 1
        && drivers.iter().any(|d| {
            matches!(
                d.target,
                DriverTarget::BoneChannel { .. } | DriverTarget::CustomProp { .. }
            )
        });
    let passes = if has_chained_writes { 3 } else { 1 };
    let mut applied = 0usize;
    for _pass in 0..passes {
        let poses = skel.evaluate_world_poses()?;
        applied = 0;
        for drv in drivers {
            if drv.variables.is_empty() {
                return Err(format!(
                    "[CHECK] driver '{}': no variables",
                    drv.name
                ));
            }
            let values: Vec<f32> = drv
                .variables
                .iter()
                .map(|v| variable_value(skel, &poses, controls, v))
                .collect();
            let combined = if let Some(expr) = &drv.expression {
                eval_driver_expression(expr, &values, controls)?
            } else {
                match drv.combination {
                    DriverCombination::Single => values[0],
                    DriverCombination::Sum => values.iter().sum(),
                    DriverCombination::Average => {
                        values.iter().sum::<f32>() / values.len() as f32
                    }
                    DriverCombination::Min => values.iter().copied().fold(f32::INFINITY, f32::min),
                    DriverCombination::Max => values.iter().copied().fold(f32::NEG_INFINITY, f32::max),
                }
            };
            let out = combined * drv.scale + drv.offset;
        if !out.is_finite() {
            continue;
        }
        match &drv.target {
            DriverTarget::ShapeKey { part, key } => {
                if let Some(bank) = banks.get_mut(part) {
                    if bank.set_weight(key, out) {
                        applied += 1;
                    }
                }
            }
            DriverTarget::BoneChannel { bone, channel } => {
                if let Some(b) = skel.bones.get_mut(bone) {
                    let axis = channel.axis();
                    if channel.is_rot() {
                        let mut e = b.euler_rot;
                        let rad = out.to_radians();
                        match axis {
                            0 => e.x = rad,
                            1 => e.y = rad,
                            _ => e.z = rad,
                        }
                        b.euler_rot = e;
                        let q = glam::Quat::from_euler(
                            glam::EulerRot::XYZ,
                            e.x,
                            e.y,
                            e.z,
                        );
                        b.set_local_rotation(q);
                    } else if channel.is_scale() {
                        match axis {
                            0 => b.scale.x = out,
                            1 => b.scale.y = out,
                            _ => b.scale.z = out,
                        }
                    } else {
                        match axis {
                            0 => b.local_pos.x = out,
                            1 => b.local_pos.y = out,
                            _ => b.local_pos.z = out,
                        }
                    }
                    applied += 1;
                }
            }
            DriverTarget::CustomProp { bone, prop } => {
                if let Some(b) = skel.bones.get_mut(bone) {
                    match b.custom_props.get_mut(prop) {
                        Some(BoneCustomProp::Float { value, .. }) => *value = out,
                        Some(BoneCustomProp::Int { value, .. }) => *value = out.round() as i64,
                        Some(BoneCustomProp::Bool { value, .. }) => *value = out > 0.5,
                        None => {
                            b.custom_props.insert(
                                prop.clone(),
                                BoneCustomProp::Float {
                                    value: out,
                                    min: f32::MIN,
                                    max: f32::MAX,
                                    soft_min: 0.0,
                                    soft_max: 1.0,
                                    default: 0.0,
                                },
                            );
                        }
                    }
                    applied += 1;
                }
            }
        }
        }
    }
    Ok(applied)
}

/// Pose descriptor for RBF/PSD inputs: per-bone local Euler XYZ degrees
/// flattened in `bone_names` order.
pub fn pose_descriptor(
    skel: &RigSkeleton,
    bone_names: &[String],
) -> Result<Vec<f32>, String> {
    let mut out = Vec::with_capacity(bone_names.len() * 3);
    for name in bone_names {
        let b = skel
            .bones
            .get(name)
            .ok_or_else(|| format!("[CHECK] pose_descriptor: bone '{name}' not found"))?;
        let (x, y, z) = b.local_rotation().to_euler(glam::EulerRot::XYZ);
        out.push(x.to_degrees());
        out.push(y.to_degrees());
        out.push(z.to_degrees());
    }
    Ok(out)
}

/// One RBF/PSD center: input pose descriptor + shape-key outputs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RbfCenter {
    pub name: String,
    pub input: Vec<f32>,
    #[serde(default)]
    pub shape_weights: BTreeMap<String, f32>,
}

/// Radial-basis corrective system (Blender PSD/RBF subset): Gaussian
/// kernels around authored pose centers, normalized to a partition when
/// `normalize` is set, blended into shape-key weights.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RbfSystem {
    pub name: String,
    pub centers: Vec<RbfCenter>,
    #[serde(default = "default_one_f32_drv")]
    pub sigma: f32,
    #[serde(default = "default_true_drv")]
    pub normalize: bool,
}

fn default_true_drv() -> bool {
    true
}

/// Evaluates an RBF system for `input`, writing blended weights into
/// `bank` via `set_weight`. Returns applied `(key, weight)` pairs.
pub fn evaluate_rbf_system(
    system: &RbfSystem,
    input: &[f32],
    bank: &mut ShapeKeyBank,
) -> Result<Vec<(String, f32)>, String> {
    if system.centers.is_empty() {
        return Ok(Vec::new());
    }
    let sigma = system.sigma.max(1e-6);
    let mut raw: Vec<f32> = system
        .centers
        .iter()
        .map(|c| {
            if c.input.len() != input.len() {
                return 0.0;
            }
            let d2: f32 = c
                .input
                .iter()
                .zip(input)
                .map(|(a, b)| (a - b) * (a - b))
                .sum();
            (-d2 / (2.0 * sigma * sigma)).exp()
        })
        .collect();
    let total: f32 = raw.iter().sum();
    if system.normalize && total > 1e-12 {
        for w in &mut raw {
            *w /= total;
        }
    } else if total <= 1e-12 {
        // Hard nearest-center fallback keeps the partition usable.
        let mut best = (0usize, f32::INFINITY);
        for (i, c) in system.centers.iter().enumerate() {
            if c.input.len() != input.len() {
                continue;
            }
            let d2: f32 = c
                .input
                .iter()
                .zip(input)
                .map(|(a, b)| (a - b) * (a - b))
                .sum();
            if d2 < best.1 {
                best = (i, d2);
            }
        }
        for (i, w) in raw.iter_mut().enumerate() {
            *w = if i == best.0 { 1.0 } else { 0.0 };
        }
    }
    let mut keys: std::collections::BTreeSet<String> = Default::default();
    for c in &system.centers {
        for k in c.shape_weights.keys() {
            keys.insert(k.clone());
        }
    }
    let mut applied = Vec::new();
    for key in keys {
        let mut v = 0.0f32;
        for (i, c) in system.centers.iter().enumerate() {
            v += raw[i] * c.shape_weights.get(&key).copied().unwrap_or(0.0);
        }
        if bank.set_weight(&key, v) {
            applied.push((key, v));
        }
    }
    Ok(applied)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::graph::skeleton::RigBone;
    use crate::shapekeys::{ShapeKeyBank, ShapeKeyDelta};

    fn two_bone() -> RigSkeleton {
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new("a", None, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)))
            .unwrap();
        skel.add_bone(RigBone::new(
            "b",
            Some("a".into()),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ))
        .unwrap();
        skel
    }

    fn bank_with(key: &str) -> BTreeMap<String, ShapeKeyBank> {
        let mut bank = ShapeKeyBank::new();
        bank.insert_target(
            key,
            vec![ShapeKeyDelta {
                vertex_index: 0,
                offset: [1.0, 0.0, 0.0],
            }],
        );
        if let Some(t) = bank.targets.get_mut(key) {
            t.slider_max = 10.0;
        }
        let mut map = BTreeMap::new();
        map.insert("face".to_string(), bank);
        map
    }

    #[test]
    fn driver_variable_kinds_and_combinations() {
        let mut skel = two_bone();
        skel.bones.get_mut("b").unwrap().local_rot =
            glam::Quat::from_axis_angle(Vec3::Z, 45f32.to_radians());
        skel.bones.get_mut("a").unwrap().custom_props.insert(
            "drive_amt".into(),
            BoneCustomProp::Float {
                value: 0.75,
                min: 0.0,
                max: 1.0,
                soft_min: 0.0,
                soft_max: 1.0,
                default: 0.0,
            },
        );
        let mut banks = bank_with("k");
        let drivers = vec![
            // TransformChannel RotZ in degrees (45) scaled 0.01 -> 0.45.
            DriverInstance {
                name: "rot".into(),
                variables: vec![DriverVariable::TransformChannel {
                    bone: "b".into(),
                    channel: DrvChannel::RotZ,
                    space: DriverSpace::Pose,
                }],
                combination: DriverCombination::Single,
                scale: 0.01,
                offset: 0.0,
                expression: None,
                target: DriverTarget::ShapeKey {
                    part: "face".into(),
                    key: "k".into(),
                },
            },
            // Distance a->b heads = 1.0 (world), Sum with prop 0.75 -> 1.75.
            DriverInstance {
                name: "dist".into(),
                variables: vec![
                    DriverVariable::Distance {
                        bone_a: "a".into(),
                        bone_b: "b".into(),
                    },
                    DriverVariable::CustomProp {
                        bone: "a".into(),
                        prop: "drive_amt".into(),
                    },
                ],
                combination: DriverCombination::Sum,
                scale: 1.0,
                offset: 0.0,
                expression: None,
                target: DriverTarget::ShapeKey {
                    part: "face".into(),
                    key: "k".into(),
                },
            },
            // RotDiff a->b = 45deg (b rotated, a identity), Max with SingleProp 10 -> 45; scale 0.01.
            DriverInstance {
                name: "rotdiff".into(),
                variables: vec![
                    DriverVariable::RotDiff {
                        bone_a: "a".into(),
                        bone_b: "b".into(),
                    },
                    DriverVariable::SingleProp {
                        control: "ctl".into(),
                    },
                ],
                combination: DriverCombination::Max,
                scale: 0.01,
                offset: 0.0,
                expression: None,
                target: DriverTarget::ShapeKey {
                    part: "face".into(),
                    key: "k".into(),
                },
            },
        ];
        let controls: BTreeMap<String, f32> = [("ctl".to_string(), 10.0)].into_iter().collect();
        // Evaluate one at a time to observe each stage's write.
        evaluate_driver_system(&mut skel, &controls, &drivers[0..1], &mut banks).unwrap();
        let w = banks["face"].targets["k"].weight;
        assert!((w - 0.45).abs() < 1e-4, "rot channel driver {w}");
        evaluate_driver_system(&mut skel, &controls, &drivers[1..2], &mut banks).unwrap();
        let w = banks["face"].targets["k"].weight;
        assert!((w - 1.75).abs() < 1e-4, "distance+prop sum {w}");
        evaluate_driver_system(&mut skel, &controls, &drivers[2..3], &mut banks).unwrap();
        let w = banks["face"].targets["k"].weight;
        assert!((w - 0.45).abs() < 1e-4, "rotdiff max {w}");
        // Empty variables error.
        let bad = vec![DriverInstance {
            name: "bad".into(),
            variables: vec![],
            combination: DriverCombination::Single,
            scale: 1.0,
            offset: 0.0,
            expression: None,
            target: DriverTarget::ShapeKey {
                part: "face".into(),
                key: "k".into(),
            },
        }];
        assert!(evaluate_driver_system(&mut skel, &controls, &bad, &mut banks).is_err());
    }

    #[test]
    fn driver_bone_and_prop_targets() {
        let mut skel = two_bone();
        let mut banks = bank_with("k");
        let controls: BTreeMap<String, f32> = [("amt".to_string(), 30.0)].into_iter().collect();
        let drivers = vec![
            DriverInstance {
                name: "to_bone".into(),
                variables: vec![DriverVariable::SingleProp {
                    control: "amt".into(),
                }],
                combination: DriverCombination::Single,
                scale: 1.0,
                offset: 0.0,
                expression: None,
                target: DriverTarget::BoneChannel {
                    bone: "b".into(),
                    channel: DrvChannel::RotZ,
                },
            },
            DriverInstance {
                name: "to_prop".into(),
                variables: vec![DriverVariable::SingleProp {
                    control: "amt".into(),
                }],
                combination: DriverCombination::Single,
                scale: 0.01,
                offset: 0.0,
                expression: None,
                target: DriverTarget::CustomProp {
                    bone: "a".into(),
                    prop: "driven".into(),
                },
            },
        ];
        let applied = evaluate_driver_system(&mut skel, &controls, &drivers, &mut banks).unwrap();
        assert_eq!(applied, 2);
        let (_, _, ez) = skel.bones["b"].local_rotation().to_euler(glam::EulerRot::XYZ);
        assert!((ez.to_degrees() - 30.0).abs() < 1e-3, "bone channel rz {}", ez.to_degrees());
        match skel.bones["a"].custom_props.get("driven") {
            Some(BoneCustomProp::Float { value, .. }) => {
                assert!((*value - 0.3).abs() < 1e-6, "prop written {value}")
            }
            other => panic!("expected float prop, got {other:?}"),
        }
    }

    #[test]
    fn rbf_psd_blends_correctives() {
        let mut bank = ShapeKeyBank::new();
        bank.insert_target(
            "bulge",
            vec![ShapeKeyDelta {
                vertex_index: 0,
                offset: [0.0, 1.0, 0.0],
            }],
        );
        bank.targets.get_mut("bulge").unwrap().slider_max = 10.0;
        let system = RbfSystem {
            name: "elbow".into(),
            centers: vec![
                RbfCenter {
                    name: "straight".into(),
                    input: vec![0.0],
                    shape_weights: [("bulge".to_string(), 0.0)].into_iter().collect(),
                },
                RbfCenter {
                    name: "bent".into(),
                    input: vec![10.0],
                    shape_weights: [("bulge".to_string(), 1.0)].into_iter().collect(),
                },
            ],
            sigma: 2.0,
            normalize: true,
        };
        evaluate_rbf_system(&system, &[0.0], &mut bank).unwrap();
        assert!(bank.targets["bulge"].weight < 0.01, "at straight {}", bank.targets["bulge"].weight);
        evaluate_rbf_system(&system, &[10.0], &mut bank).unwrap();
        assert!(bank.targets["bulge"].weight > 0.99, "at bent {}", bank.targets["bulge"].weight);
        evaluate_rbf_system(&system, &[5.0], &mut bank).unwrap();
        assert!((bank.targets["bulge"].weight - 0.5).abs() < 0.01, "mid blend {}", bank.targets["bulge"].weight);

        // PSD descriptor: joint angles in degrees flattened per bone.
        let mut skel = two_bone();
        skel.bones.get_mut("b").unwrap().local_rot =
            glam::Quat::from_axis_angle(Vec3::Z, 30f32.to_radians());
        let desc = pose_descriptor(&skel, &["a".to_string(), "b".to_string()]).unwrap();
        assert_eq!(desc.len(), 6);
        assert!((desc[5] - 30.0).abs() < 1e-3, "b euler z in descriptor: {}", desc[5]);
    }

    #[test]
    fn rig04_expression_and_chained_convergence() {
        let mut skel = two_bone();
        let mut banks = bank_with("k");
        let controls: BTreeMap<String, f32> = [("c".to_string(), 0.5)].into_iter().collect();
        // Driver 1 sets bone "a" PosX = smoothstep(0, 1, var) * 2.0 -> 1.0
        // Driver 2 (chained!) reads "a" World PosX and writes ShapeKey "k" = var_0 * 0.5 -> 0.5
        let drivers = vec![
            DriverInstance {
                name: "d1".into(),
                variables: vec![DriverVariable::SingleProp { control: "c".into() }],
                combination: DriverCombination::Single,
                scale: 1.0,
                offset: 0.0,
                expression: Some("smoothstep(0, 1, var) * 2.0".into()),
                target: DriverTarget::BoneChannel {
                    bone: "a".into(),
                    channel: DrvChannel::PosX,
                },
            },
            DriverInstance {
                name: "d2".into(),
                variables: vec![DriverVariable::TransformChannel {
                    bone: "a".into(),
                    channel: DrvChannel::PosX,
                    space: DriverSpace::World,
                }],
                combination: DriverCombination::Single,
                scale: 1.0,
                offset: 0.0,
                expression: Some("clamp(var_0 * 0.5, 0, 1)".into()),
                target: DriverTarget::ShapeKey {
                    part: "face".into(),
                    key: "k".into(),
                },
            },
        ];
        evaluate_driver_system(&mut skel, &controls, &drivers, &mut banks).unwrap();
        let w = banks["face"].targets["k"].weight;
        assert!((w - 0.5).abs() < 1e-4, "chained expression driver must converge to 0.5: got {w}");
    }
}
