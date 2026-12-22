
use glam::Quat;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const ARKIT_BLENDSHAPE_KEYS: &[&str] = &[
    "eyeBlinkLeft",
    "eyeLookDownLeft",
    "eyeLookInLeft",
    "eyeLookOutLeft",
    "eyeLookUpLeft",
    "eyeSquintLeft",
    "eyeWideLeft",
    "eyeBlinkRight",
    "eyeLookDownRight",
    "eyeLookInRight",
    "eyeLookOutRight",
    "eyeLookUpRight",
    "eyeSquintRight",
    "eyeWideRight",
    "jawForward",
    "jawLeft",
    "jawRight",
    "jawOpen",
    "mouthClose",
    "mouthFunnel",
    "mouthPucker",
    "mouthLeft",
    "mouthRight",
    "mouthSmileLeft",
    "mouthSmileRight",
    "mouthFrownLeft",
    "mouthFrownRight",
    "mouthDimpleLeft",
    "mouthDimpleRight",
    "mouthStretchLeft",
    "mouthStretchRight",
    "mouthRollLower",
    "mouthRollUpper",
    "mouthShrugLower",
    "mouthShrugUpper",
    "mouthPressLeft",
    "mouthPressRight",
    "mouthLowerDownLeft",
    "mouthLowerDownRight",
    "mouthUpperUpLeft",
    "mouthUpperUpRight",
    "browDownLeft",
    "browDownRight",
    "browInnerUp",
    "browOuterUpLeft",
    "browOuterUpRight",
    "cheekPuff",
    "cheekSquintLeft",
    "cheekSquintRight",
    "noseSneerLeft",
    "noseSneerRight",
    "tongueOut",
];

pub const ARKIT_STANDARD_KEYS: &[&str] = &[
    "blink_l",
    "blink_r",
    "brow_up",
    "brow_down",
    "jaw_open",
    "mouth_wide",
    "smile",
    "frown",
    "cheek_puff",
];

pub const VISEME_PHONEME_KEYS: &[&str] = &[
    "viseme_rest",
    "viseme_A",
    "viseme_E",
    "viseme_I",
    "viseme_O",
    "viseme_U",
    "viseme_M",
    "viseme_F",
];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeKeyDelta {
    pub vertex_index: usize,
    pub offset: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyInterpolation {
    #[default]
    Linear,
    Cardinal,
    BSpline,
    CatmullRom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeKeyFrame {
    pub time: f32,
    #[serde(default)]
    pub weights: BTreeMap<String, f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeKeyFolder {
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeKeyTarget {
    pub name: String,
    #[serde(default)]
    pub weight: f32,
    pub deltas: Vec<ShapeKeyDelta>,
    #[serde(default)]
    pub slider_min: f32,
    #[serde(default = "default_one_f32_sk")]
    pub slider_max: f32,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub relative_from: Option<String>,
    #[serde(default)]
    pub vertex_group: Option<String>,
    #[serde(default)]
    pub folder: Option<String>,
}

fn default_one_f32_sk() -> f32 {
    1.0
}

impl ShapeKeyTarget {
    pub fn clamped_weight(&self) -> f32 {
        self.weight.clamp(self.slider_min.min(self.slider_max), self.slider_min.max(self.slider_max))
    }

    pub fn effective_delta_at(&self, bank: &ShapeKeyBank, vertex_index: usize) -> [f32; 3] {
        let own = self
            .deltas
            .iter()
            .find(|d| d.vertex_index == vertex_index)
            .map(|d| d.offset)
            .unwrap_or([0.0; 3]);
        if let Some(rel_name) = &self.relative_from {
            if let Some(rel) = bank.targets.get(rel_name) {
                let rel_delta = rel
                    .deltas
                    .iter()
                    .find(|d| d.vertex_index == vertex_index)
                    .map(|d| d.offset)
                    .unwrap_or([0.0; 3]);
                return [
                    own[0] - rel_delta[0],
                    own[1] - rel_delta[1],
                    own[2] - rel_delta[2],
                ];
            }
        }
        own
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GltfMorphTarget {
    pub name: String,
    pub positions: Vec<[f32; 3]>,
    pub slider_min: f32,
    pub slider_max: f32,
}

pub fn shape_key_vertex_normals(positions: &[[f32; 3]], faces: &[[usize; 3]]) -> Vec<[f32; 3]> {
    let mut normals = vec![[0.0f32; 3]; positions.len()];
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f32; 3], b: [f32; 3]| -> [f32; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    for f in faces {
        if f.iter().any(|&i| i >= positions.len()) {
            continue;
        }
        let n = cross(sub(positions[f[1]], positions[f[0]]), sub(positions[f[2]], positions[f[0]]));
        for &vi in f {
            normals[vi][0] += n[0];
            normals[vi][1] += n[1];
            normals[vi][2] += n[2];
        }
    }
    for n in &mut normals {
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 1e-12 {
            n[0] /= len;
            n[1] /= len;
            n[2] /= len;
        }
    }
    normals
}

pub fn vrm_expression_for_arkit(name: &str) -> Option<&'static str> {
    Some(match name {
        "jawOpen" => "aa",
        "eyeBlinkLeft" => "blinkLeft",
        "eyeBlinkRight" => "blinkRight",
        "mouthSmileLeft" | "mouthSmileRight" => "happy",
        "mouthFrownLeft" | "mouthFrownRight" => "sad",
        "browInnerUp" => "surprised",
        "browDownLeft" | "browDownRight" | "noseSneerLeft" | "noseSneerRight" => "angry",
        "eyeLookUpLeft" | "eyeLookUpRight" => "lookUp",
        "eyeLookDownLeft" | "eyeLookDownRight" => "lookDown",
        "eyeLookInLeft" | "eyeLookInRight" => "lookLeft",
        "eyeLookOutLeft" | "eyeLookOutRight" => "lookRight",
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoseCorrectiveDriver {
    pub shape_key: String,
    pub bone_name: String,
    #[serde(default)]
    pub secondary_bone_name: Option<String>,
    pub start_angle_deg: f32,
    pub full_angle_deg: f32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeKeyBank {
    pub targets: BTreeMap<String, ShapeKeyTarget>,
    #[serde(default)]
    pub pose_drivers: Vec<PoseCorrectiveDriver>,
    #[serde(default)]
    pub folders: Vec<ShapeKeyFolder>,
    #[serde(default)]
    pub timeline: Vec<ShapeKeyFrame>,
    #[serde(default)]
    pub timeline_interpolation: KeyInterpolation,
    #[serde(default)]
    pub pin: Option<(String, f32)>,
}

impl ShapeKeyBank {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert_target(&mut self, name: impl Into<String>, deltas: Vec<ShapeKeyDelta>) {
        let key = name.into();
        self.targets.insert(
            key.clone(),
            ShapeKeyTarget {
                name: key,
                weight: 0.0,
                deltas,
                slider_min: 0.0,
                slider_max: 1.0,
                mute: false,
                locked: false,
                relative_from: None,
                vertex_group: None,
                folder: None,
            },
        );
    }

    pub fn set_weight(&mut self, name: &str, weight: f32) -> bool {
        if let Some(t) = self.targets.get_mut(name) {
            if t.locked {
                return false;
            }
            t.weight = weight.clamp(t.slider_min.min(t.slider_max), t.slider_min.max(t.slider_max));
            true
        } else {
            false
        }
    }

    pub fn set_pin(&mut self, pin: Option<(String, f32)>) {
        self.pin = pin;
    }

    pub fn legacy_aliases_for_arkit(name: &str) -> &'static [&'static str] {
        match name {
            "eyeBlinkLeft" => &["blink_l"],
            "eyeBlinkRight" => &["blink_r"],
            "jawOpen" => &["jaw_open"],
            "browInnerUp" => &["brow_up"],
            "browDownLeft" | "browDownRight" => &["brow_down"],
            "mouthSmileLeft" | "mouthSmileRight" => &["smile"],
            "mouthFrownLeft" | "mouthFrownRight" => &["frown"],
            "mouthStretchLeft" | "mouthStretchRight" => &["mouth_wide"],
            "cheekPuff" => &["cheek_puff"],
            _ => &[],
        }
    }

    pub fn arkit_aliases_for_legacy(name: &str) -> &'static [&'static str] {
        match name {
            "blink_l" => &["eyeBlinkLeft"],
            "blink_r" => &["eyeBlinkRight"],
            "jaw_open" => &["jawOpen"],
            "brow_up" => &["browInnerUp"],
            "brow_down" => &["browDownLeft", "browDownRight"],
            "smile" => &["mouthSmileLeft", "mouthSmileRight"],
            "frown" => &["mouthFrownLeft", "mouthFrownRight"],
            "mouth_wide" => &["mouthStretchLeft", "mouthStretchRight"],
            "cheek_puff" => &["cheekPuff"],
            _ => &[],
        }
    }

    pub fn set_weight_aliased(&mut self, arkit_name: &str, weight: f32) -> bool {
        if self.set_weight(arkit_name, weight) {
            return true;
        }
        let mut any = false;
        for legacy in Self::legacy_aliases_for_arkit(arkit_name) {
            any |= self.set_weight(legacy, weight);
        }
        any
    }

    pub fn apply_arkit_weights(&mut self, weights: &BTreeMap<String, f32>) -> usize {
        let mut applied = 0;
        for (name, &w) in weights {
            if self.set_weight_aliased(name, w) {
                applied += 1;
            }
        }
        applied
    }

    pub fn arkit_weights(&self) -> BTreeMap<String, f32> {
        let mut out = BTreeMap::new();
        for &name in ARKIT_BLENDSHAPE_KEYS {
            if let Some(t) = self.targets.get(name) {
                out.insert(name.to_string(), t.clamped_weight());
                continue;
            }
            for legacy in Self::legacy_aliases_for_arkit(name) {
                if let Some(t) = self.targets.get(*legacy) {
                    out.insert(name.to_string(), t.clamped_weight());
                    break;
                }
            }
        }
        out
    }

    pub fn duplicate_key(&mut self, name: &str, new_name: impl Into<String>) -> bool {
        let new_name = new_name.into();
        if self.targets.contains_key(&new_name) {
            return false;
        }
        let Some(src) = self.targets.get(name).cloned() else {
            return false;
        };
        let mut copy = src;
        copy.name = new_name.clone();
        copy.weight = 0.0;
        self.targets.insert(new_name, copy);
        true
    }

    pub fn join_as_shapes(
        &mut self,
        names: &[&str],
        new_name: impl Into<String>,
    ) -> Result<bool, String> {
        let new_name = new_name.into();
        if self.targets.contains_key(&new_name) {
            return Ok(false);
        }
        let mut merged: BTreeMap<usize, [f32; 3]> = BTreeMap::new();
        for &name in names {
            let Some(src) = self.targets.get(name) else {
                return Err(format!("[CHECK] join_as_shapes: key '{name}' not found"));
            };
            if src.mute {
                continue;
            }
            let w = src.clamped_weight();
            for d in &src.deltas {
                let e = merged.entry(d.vertex_index).or_insert([0.0; 3]);
                e[0] += d.offset[0] * w;
                e[1] += d.offset[1] * w;
                e[2] += d.offset[2] * w;
            }
        }
        let deltas: Vec<ShapeKeyDelta> = merged
            .into_iter()
            .map(|(vertex_index, offset)| ShapeKeyDelta { vertex_index, offset })
            .collect();
        self.insert_target(new_name, deltas);
        Ok(true)
    }

    pub fn apply_to_basis(&mut self, positions: &mut [[f32; 3]]) {
        self.apply_in_place(positions);
        for t in self.targets.values_mut() {
            for d in &mut t.deltas {
                d.offset = [0.0; 3];
            }
            t.weight = 0.0;
        }
    }

    pub fn blend_from_shape(&self, name: &str, positions: &mut [[f32; 3]], factor: f32) {
        let Some(target) = self.targets.get(name) else {
            return;
        };
        for d in &target.deltas {
            if let Some(v) = positions.get_mut(d.vertex_index) {
                let eff = target.effective_delta_at(self, d.vertex_index);
                v[0] += eff[0] * factor;
                v[1] += eff[1] * factor;
                v[2] += eff[2] * factor;
            }
        }
    }

    pub fn mirror_shape_key(
        &mut self,
        name: &str,
        new_name: impl Into<String>,
        pairs: &BTreeMap<usize, usize>,
        axis: char,
    ) -> bool {
        let new_name = new_name.into();
        if self.targets.contains_key(&new_name) {
            return false;
        }
        let Some(src) = self.targets.get(name).cloned() else {
            return false;
        };
        let axis = axis.to_ascii_lowercase();
        let mirror_offset = |o: [f32; 3]| -> [f32; 3] {
            match axis {
                'x' => [-o[0], o[1], o[2]],
                'y' => [o[0], -o[1], o[2]],
                _ => [o[0], o[1], -o[2]],
            }
        };
        let mirrored_deltas: Vec<ShapeKeyDelta> = src
            .deltas
            .iter()
            .filter_map(|d| {
                pairs.get(&d.vertex_index).map(|&mv| ShapeKeyDelta {
                    vertex_index: mv,
                    offset: mirror_offset(d.offset),
                })
            })
            .collect();
        let mut copy = src;
        copy.name = new_name.clone();
        copy.weight = 0.0;
        copy.deltas = mirrored_deltas;
        self.targets.insert(new_name, copy);
        true
    }

    pub fn retime(&mut self, factor: f32) {
        for f in &mut self.timeline {
            f.time *= factor;
        }
    }

    pub fn evaluate_timeline(&mut self, time: f32) -> bool {
        if self.timeline.is_empty() {
            return false;
        }
        let mut frames: Vec<ShapeKeyFrame> = self.timeline.clone();
        frames.sort_by(|a, b| a.time.total_cmp(&b.time));
        let names: Vec<String> = {
            let mut all = std::collections::BTreeSet::new();
            for f in &frames {
                for k in f.weights.keys() {
                    all.insert(k.clone());
                }
            }
            all.into_iter().collect()
        };
        let interp_mode = self.timeline_interpolation;
        let value_at = |frames: &[ShapeKeyFrame], key: &str, t: f32| -> f32 {
            let vals: Vec<f32> = frames.iter().map(|f| f.weights.get(key).copied().unwrap_or(0.0)).collect();
            if frames.len() == 1 || t <= frames[0].time {
                return vals[0];
            }
            let last = frames.len() - 1;
            if t >= frames[last].time {
                return vals[last];
            }
            let mut seg = 0usize;
            while seg + 1 < frames.len() - 1 && t > frames[seg + 1].time {
                seg += 1;
            }
            let t0 = frames[seg].time;
            let t1 = frames[seg + 1].time;
            let u = if (t1 - t0).abs() > 1e-12 {
                ((t - t0) / (t1 - t0)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let get = |i: isize| -> f32 {
                if i < 0 {
                    vals[0]
                } else if i as usize >= vals.len() {
                    vals[vals.len() - 1]
                } else {
                    vals[i as usize]
                }
            };
            let (p0, p1, p2, p3) = (
                get(seg as isize - 1),
                get(seg as isize),
                get(seg as isize + 1),
                get(seg as isize + 2),
            );
            match interp_mode {
                KeyInterpolation::Linear => p1 + (p2 - p1) * u,
                KeyInterpolation::Cardinal | KeyInterpolation::CatmullRom => {
                    0.5 * ((2.0 * p1)
                        + (-p0 + p2) * u
                        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * u * u
                        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * u * u * u)
                }
                KeyInterpolation::BSpline => {
                    let u2 = u * u;
                    let u3 = u2 * u;
                    ((-u3 + 3.0 * u2 - 3.0 * u + 1.0) * p0
                        + (3.0 * u3 - 6.0 * u2 + 4.0) * p1
                        + (-3.0 * u3 + 3.0 * u2 + 3.0 * u + 1.0) * p2
                        + u3 * p3)
                        / 6.0
                }
            }
        };
        for name in &names {
            let v = value_at(&frames, name, time);
            let _ = self.set_weight(name, v);
        }
        true
    }

    pub fn gltf_morph_targets(&self, vertex_count: usize) -> Vec<GltfMorphTarget> {
        self.targets
            .values()
            .map(|t| {
                let mut positions = vec![[0.0f32; 3]; vertex_count];
                for d in &t.deltas {
                    if d.vertex_index < vertex_count {
                        positions[d.vertex_index] = t.effective_delta_at(self, d.vertex_index);
                    }
                }
                GltfMorphTarget {
                    name: t.name.clone(),
                    positions,
                    slider_min: t.slider_min,
                    slider_max: t.slider_max,
                }
            })
            .collect()
    }

    pub fn gltf_morph_weights(&self) -> Vec<f32> {
        self.targets.values().map(|t| t.clamped_weight()).collect()
    }

    pub fn evaluate_pose_drivers(&mut self, bone_rots: &BTreeMap<String, Quat>) {
        for drv in &self.pose_drivers {
            let Some(&q) = bone_rots.get(&drv.bone_name) else {
                continue;
            };
            let (_, angle_rad) = q.normalize().to_axis_angle();
            let mut angle_deg = angle_rad.to_degrees().abs();
            if let Some(ref sec_bone) = drv.secondary_bone_name {
                if let Some(&q2) = bone_rots.get(sec_bone) {
                    let (_, ang2) = q2.normalize().to_axis_angle();
                    angle_deg = 0.5 * (angle_deg + ang2.to_degrees().abs());
                }
            }
            let span = (drv.full_angle_deg - drv.start_angle_deg).abs().max(1e-3);
            let w = ((angle_deg - drv.start_angle_deg) / span).clamp(0.0, 1.0);
            if let Some(target) = self.targets.get_mut(&drv.shape_key) {
                target.weight = w.clamp(
                    target.slider_min.min(target.slider_max),
                    target.slider_min.max(target.slider_max),
                );
            }
        }
    }

    pub fn apply_viseme_weights(&mut self, active_viseme: &str, intensity: f32, blink: f32, brow: f32) {
        let lvl = intensity.clamp(0.0, 1.0);
        let norm = active_viseme.trim().to_ascii_uppercase();
        let target_key = match norm.as_str() {
            "A" => "viseme_A",
            "E" => "viseme_E",
            "I" => "viseme_I",
            "O" => "viseme_O",
            "U" => "viseme_U",
            "M" | "B" | "P" => "viseme_M",
            "F" | "V" => "viseme_F",
            _ => "viseme_rest",
        };
        for &vk in VISEME_PHONEME_KEYS {
            let w = if vk == target_key { lvl } else { 0.0 };
            let _ = self.set_weight(vk, w);
        }
        let (jaw, wide) = match norm.as_str() {
            "A" => (0.85 * lvl, 0.45 * lvl),
            "E" => (0.45 * lvl, 0.80 * lvl),
            "I" => (0.25 * lvl, 0.90 * lvl),
            "O" => (0.70 * lvl, 0.10 * lvl),
            "U" => (0.45 * lvl, 0.05 * lvl),
            "M" | "B" | "P" => (0.02 * lvl, 0.10 * lvl),
            "F" | "V" => (0.15 * lvl, 0.35 * lvl),
            _ => (0.0, 0.0),
        };
        let _ = self.set_weight("jaw_open", jaw);
        let _ = self.set_weight("mouth_wide", wide);
        let b_clamp = blink.clamp(0.0, 1.0);
        let _ = self.set_weight("blink_l", b_clamp);
        let _ = self.set_weight("blink_r", b_clamp);
        if brow >= 0.0 {
            let _ = self.set_weight("brow_up", brow.clamp(0.0, 1.0));
            let _ = self.set_weight("brow_down", 0.0);
        } else {
            let _ = self.set_weight("brow_up", 0.0);
            let _ = self.set_weight("brow_down", (-brow).clamp(0.0, 1.0));
        }
        let _ = self.set_weight_aliased("jawOpen", jaw);
        let _ = self.set_weight_aliased("mouthStretchLeft", wide);
        let _ = self.set_weight_aliased("mouthStretchRight", wide);
        let _ = self.set_weight_aliased("eyeBlinkLeft", b_clamp);
        let _ = self.set_weight_aliased("eyeBlinkRight", b_clamp);
        let brow_up_w = brow.clamp(0.0, 1.0);
        let brow_down_w = (-brow).clamp(0.0, 1.0);
        let _ = self.set_weight_aliased("browInnerUp", brow_up_w);
        let _ = self.set_weight_aliased("browDownLeft", brow_down_w);
        let _ = self.set_weight_aliased("browDownRight", brow_down_w);
    }

    pub fn apply_lipsync_rms(&mut self, rms: f32, smile_bias: f32) {
        let lvl = rms.clamp(0.0, 1.0);
        let smooth = lvl * lvl * (3.0 - 2.0 * lvl);
        let _ = self.set_weight("jaw_open", smooth);
        let _ = self.set_weight("mouth_wide", (smooth * 0.65).clamp(0.0, 1.0));
        let _ = self.set_weight("smile", smile_bias.clamp(0.0, 1.0));
        let _ = self.set_weight_aliased("jawOpen", smooth);
        let _ = self.set_weight_aliased("mouthStretchLeft", (smooth * 0.65).clamp(0.0, 1.0));
        let _ = self.set_weight_aliased("mouthStretchRight", (smooth * 0.65).clamp(0.0, 1.0));
        let _ = self.set_weight_aliased("mouthSmileLeft", smile_bias.clamp(0.0, 1.0));
        let _ = self.set_weight_aliased("mouthSmileRight", smile_bias.clamp(0.0, 1.0));
    }

    pub fn apply_in_place(&self, positions: &mut [[f32; 3]]) {
        self.apply_in_place_masked(positions, None);
    }

    pub fn apply_in_place_masked(
        &self,
        positions: &mut [[f32; 3]],
        masks: Option<&BTreeMap<String, Vec<f32>>>,
    ) {
        for target in self.targets.values() {
            if target.mute {
                continue;
            }
            let mut w = target.clamped_weight();
            if let Some((pin_name, pin_val)) = &self.pin {
                if *pin_name == target.name {
                    w = pin_val.clamp(
                        target.slider_min.min(target.slider_max),
                        target.slider_min.max(target.slider_max),
                    );
                }
            }
            if w.abs() <= 1e-9 {
                continue;
            }
            let group_mask = target
                .vertex_group
                .as_ref()
                .and_then(|g| masks.and_then(|m| m.get(g)));
            for d in &target.deltas {
                let eff = target.effective_delta_at(self, d.vertex_index);
                if eff == [0.0; 3] {
                    continue;
                }
                let mw = group_mask
                    .and_then(|m| m.get(d.vertex_index).copied())
                    .unwrap_or(1.0);
                let ew = w * mw;
                if let Some(v) = positions.get_mut(d.vertex_index) {
                    v[0] += eff[0] * ew;
                    v[1] += eff[1] * ew;
                    v[2] += eff[2] * ew;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapekeys_drive_lipsync_and_pose_correctives_deterministically() {
        let mut bank = ShapeKeyBank::new();
        bank.insert_target(
            "jaw_open",
            vec![ShapeKeyDelta {
                vertex_index: 0,
                offset: [0.0, 0.0, -0.04],
            }],
        );
        bank.insert_target(
            "elbow_bulge",
            vec![ShapeKeyDelta {
                vertex_index: 1,
                offset: [0.0, 0.02, 0.0],
            }],
        );
        bank.pose_drivers.push(PoseCorrectiveDriver {
            shape_key: "elbow_bulge".into(),
            bone_name: "forearm_l".into(),
            secondary_bone_name: None,
            start_angle_deg: 20.0,
            full_angle_deg: 110.0,
        });

        bank.apply_lipsync_rms(0.5, 0.0);
        let mut rots = BTreeMap::new();
        rots.insert(
            "forearm_l".to_string(),
            Quat::from_rotation_x(65.0_f32.to_radians()),
        );
        bank.evaluate_pose_drivers(&rots);

        let mut verts = vec![[0.0, 0.0, 1.5], [0.2, 0.0, 1.1]];
        bank.apply_in_place(&mut verts);
        assert!(verts[0][2] < 1.49, "jaw_open must displace mouth/jaw vertex");
        assert!(
            verts[1][1] > 0.008,
            "elbow corrective must preserve joint volume at 65 deg bend"
        );
    }

    fn delta(vi: usize, x: f32, y: f32, z: f32) -> ShapeKeyDelta {
        ShapeKeyDelta {
            vertex_index: vi,
            offset: [x, y, z],
        }
    }

    #[test]
    fn sliders_mute_lock_pin_and_relative() {
        let mut bank = ShapeKeyBank::new();
        bank.insert_target("wide", vec![delta(0, 1.0, 0.0, 0.0)]);
        {
            let t = bank.targets.get_mut("wide").unwrap();
            t.slider_min = -1.0;
            t.slider_max = 2.0;
        }
        assert!(bank.set_weight("wide", -0.5));
        assert_eq!(bank.targets["wide"].weight, -0.5);
        let mut verts = vec![[0.0, 0.0, 0.0]];
        bank.apply_in_place(&mut verts);
        assert_eq!(verts[0], [-0.5, 0.0, 0.0]);
        assert!(bank.set_weight("wide", 3.0));
        assert_eq!(bank.targets["wide"].weight, 2.0);

        bank.targets.get_mut("wide").unwrap().mute = true;
        let mut verts = vec![[0.0, 0.0, 0.0]];
        bank.apply_in_place(&mut verts);
        assert_eq!(verts[0], [0.0, 0.0, 0.0]);
        bank.targets.get_mut("wide").unwrap().mute = false;

        bank.targets.get_mut("wide").unwrap().locked = true;
        assert!(!bank.set_weight("wide", 0.25));
        assert_eq!(bank.targets["wide"].weight, 2.0);
        bank.targets.get_mut("wide").unwrap().locked = false;

        bank.set_pin(Some(("wide".into(), 0.5)));
        let mut verts = vec![[0.0, 0.0, 0.0]];
        bank.apply_in_place(&mut verts);
        assert_eq!(verts[0], [0.5, 0.0, 0.0]);
        bank.set_pin(None);

        bank.insert_target("base_a", vec![delta(0, 1.0, 0.0, 0.0)]);
        bank.insert_target("rel_b", vec![delta(0, 1.5, 0.0, 0.0)]);
        bank.targets
            .get_mut("rel_b")
            .unwrap()
            .relative_from = Some("base_a".into());
        bank.set_weight("rel_b", 1.0);
        let mut verts = vec![[0.0, 0.0, 0.0]];
        bank.apply_in_place(&mut verts);
        bank.set_weight("wide", 0.0);
        let mut verts = vec![[0.0, 0.0, 0.0]];
        bank.apply_in_place(&mut verts);
        assert_eq!(verts[0], [0.5, 0.0, 0.0], "relative delta 1.5-1.0");

        bank.insert_target("masked", vec![delta(0, 2.0, 0.0, 0.0)]);
        bank.targets.get_mut("masked").unwrap().vertex_group = Some("g".into());
        bank.set_weight("masked", 1.0);
        bank.set_weight("rel_b", 0.0);
        let mut masks = BTreeMap::new();
        masks.insert("g".to_string(), vec![0.25f32]);
        let mut verts = vec![[0.0, 0.0, 0.0]];
        bank.apply_in_place_masked(&mut verts, Some(&masks));
        assert_eq!(verts[0], [0.5, 0.0, 0.0], "masked 2.0*0.25");
    }

    #[test]
    fn timeline_interpolation_modes() {
        let mk = |interp: KeyInterpolation| {
            let mut bank = ShapeKeyBank::new();
            bank.insert_target("k", vec![delta(0, 1.0, 0.0, 0.0)]);
            bank.timeline_interpolation = interp;
            bank.timeline = vec![
                ShapeKeyFrame { time: 0.0, weights: [("k".into(), 0.0)].into_iter().collect() },
                ShapeKeyFrame { time: 10.0, weights: [("k".into(), 1.0)].into_iter().collect() },
                ShapeKeyFrame { time: 20.0, weights: [("k".into(), 0.0)].into_iter().collect() },
            ];
            bank
        };
        let mut bank = mk(KeyInterpolation::Linear);
        assert!(bank.evaluate_timeline(5.0));
        assert!((bank.targets["k"].weight - 0.5).abs() < 1e-6);
        let mut bank = mk(KeyInterpolation::CatmullRom);
        bank.evaluate_timeline(15.0);
        assert!((bank.targets["k"].weight - 0.5625).abs() < 1e-5, "cr {}", bank.targets["k"].weight);
        let mut bank = mk(KeyInterpolation::BSpline);
        bank.evaluate_timeline(15.0);
        let v = bank.targets["k"].weight;
        assert!(v > 0.3 && v < 0.75, "bspline midpoint {v}");
        let mut bank = mk(KeyInterpolation::Linear);
        bank.retime(2.0);
        assert_eq!(bank.timeline[1].time, 20.0);
        bank.evaluate_timeline(10.0);
        assert!((bank.targets["k"].weight - 0.5).abs() < 1e-6);
    }

    #[test]
    fn join_duplicate_basis_mirror_and_gltf() {
        let mut bank = ShapeKeyBank::new();
        bank.insert_target("a", vec![delta(0, 1.0, 0.0, 0.0), delta(1, 0.0, 1.0, 0.0)]);
        bank.insert_target("b", vec![delta(0, 0.0, 2.0, 0.0)]);
        bank.set_weight("a", 1.0);
        bank.set_weight("b", 0.5);
        assert!(bank.join_as_shapes(&["a", "b"], "joined").unwrap());
        let joined = &bank.targets["joined"];
        assert_eq!(joined.deltas.len(), 2);
        assert_eq!(joined.deltas[0].offset, [1.0, 1.0, 0.0]);
        assert!(bank.duplicate_key("a", "a_copy"));
        assert!(!bank.duplicate_key("a", "a_copy"));
        assert!(!bank.duplicate_key("missing", "x"));

        let mut verts = vec![[0.0, 0.0, 0.0], [0.0, 0.0, 0.0]];
        let mut bank2 = ShapeKeyBank::new();
        bank2.insert_target("k", vec![delta(0, 0.0, 3.0, 0.0)]);
        bank2.set_weight("k", 1.0);
        bank2.apply_to_basis(&mut verts);
        assert_eq!(verts[0], [0.0, 3.0, 0.0]);
        assert_eq!(bank2.targets["k"].deltas[0].offset, [0.0; 3]);
        assert_eq!(bank2.targets["k"].weight, 0.0);
        let mut verts2 = verts.clone();
        bank2.apply_in_place(&mut verts2);
        assert_eq!(verts2, verts, "second apply is a no-op after basis bake");

        let mut bank3 = ShapeKeyBank::new();
        bank3.insert_target("smile_l", vec![delta(0, 0.5, 1.0, 0.0)]);
        let mut pairs = BTreeMap::new();
        pairs.insert(0usize, 1usize);
        assert!(bank3.mirror_shape_key("smile_l", "smile_r", &pairs, 'x'));
        let mr = &bank3.targets["smile_r"];
        assert_eq!(mr.deltas[0].vertex_index, 1);
        assert_eq!(mr.deltas[0].offset, [-0.5, 1.0, 0.0]);

        let bank4 = {
            let mut b = ShapeKeyBank::new();
            b.insert_target("zeta", vec![delta(1, 0.0, 0.0, 9.0)]);
            b.insert_target("alpha", vec![delta(0, 1.0, 0.0, 0.0)]);
            b.set_weight("alpha", 0.25);
            b
        };
        let targets = bank4.gltf_morph_targets(2);
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].name, "alpha");
        assert_eq!(targets[0].positions[0], [1.0, 0.0, 0.0]);
        assert_eq!(targets[1].positions[1], [0.0, 0.0, 9.0]);
        assert_eq!(bank4.gltf_morph_weights(), vec![0.25, 0.0]);

        let normals = shape_key_vertex_normals(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[[0, 1, 2]],
        );
        assert!((normals[0][2] - 1.0).abs() < 1e-6, "normal {:?}", normals[0]);
    }

    #[test]
    fn arkit52_canonical_list_and_aliasing() {
        assert_eq!(ARKIT_BLENDSHAPE_KEYS.len(), 52);
        let uniq: std::collections::BTreeSet<_> = ARKIT_BLENDSHAPE_KEYS.iter().collect();
        assert_eq!(uniq.len(), 52, "no duplicates");
        assert!(ARKIT_BLENDSHAPE_KEYS.contains(&"eyeBlinkLeft"));
        assert!(ARKIT_BLENDSHAPE_KEYS.contains(&"tongueOut"));
        assert!(ARKIT_BLENDSHAPE_KEYS.contains(&"mouthUpperUpLeft"));

        let mut bank = ShapeKeyBank::new();
        bank.insert_target("eyeBlinkLeft", vec![delta(0, 0.0, 0.0, 1.0)]);
        bank.insert_target("jawOpen", vec![delta(0, 0.0, 0.0, 1.0)]);
        bank.insert_target("mouthSmileLeft", vec![delta(0, 0.0, 0.0, 1.0)]);
        bank.insert_target("mouthSmileRight", vec![delta(0, 0.0, 0.0, 1.0)]);
        bank.apply_viseme_weights("rest", 0.0, 1.0, 0.0);
        assert_eq!(bank.targets["eyeBlinkLeft"].weight, 1.0, "blink aliased to ARKit");
        bank.apply_lipsync_rms(1.0, 0.8);
        assert!(bank.targets["jawOpen"].weight > 0.9, "jawOpen aliased");
        assert_eq!(bank.targets["mouthSmileLeft"].weight, 0.8);
        assert_eq!(bank.targets["mouthSmileRight"].weight, 0.8);

        let mut legacy = ShapeKeyBank::new();
        legacy.insert_target("jaw_open", vec![delta(0, 0.0, 0.0, 1.0)]);
        legacy.insert_target("blink_l", vec![delta(0, 0.0, 0.0, 1.0)]);
        let applied = legacy.apply_arkit_weights(
            &[("jawOpen".to_string(), 0.7), ("eyeBlinkLeft".to_string(), 0.3)]
                .into_iter()
                .collect(),
        );
        assert_eq!(applied, 2);
        assert_eq!(legacy.targets["jaw_open"].weight, 0.7);
        let readback = legacy.arkit_weights();
        assert_eq!(readback.get("jawOpen"), Some(&0.7));
        assert_eq!(readback.get("eyeBlinkLeft"), Some(&0.3));
    }

    #[test]
    fn super_face_hierarchy_and_placement() {
        use crate::core::graph::skeleton::{side_of, BoneSide, RigSkeleton};
        let mut skel = RigSkeleton::new();
        let ids = skel
            .build_super_face(
                glam::Vec3::new(0.0, 0.0, 1.6),
                glam::Vec3::Y,
                glam::Vec3::Z,
                0.2,
            )
            .unwrap();
        assert_eq!(ids.len(), 19, "super_face bone count: {ids:?}");
        assert!(!skel.bones["super_face"].deform, "master control is non-deform");
        assert!(!skel.bones["jaw_master"].deform);
        assert!(skel.bones["eye.L"].deform);
        assert_eq!(skel.bones["chin"].parent.as_deref(), Some("jaw_master"));
        assert_eq!(skel.bones["lip_lower"].parent.as_deref(), Some("jaw_master"));
        assert_eq!(skel.bones["eye.R"].parent.as_deref(), Some("super_face"));
        let expect_eye = glam::Vec3::new(-0.054, 0.088, 1.62);
        let got = skel.bones["eye.L"].head;
        assert!((got - expect_eye).length() < 1e-5, "eye.L head {got:?} vs {expect_eye:?}");
        let left_count = skel
            .bones
            .keys()
            .filter(|n| side_of(n) == Some(BoneSide::Left))
            .count();
        assert_eq!(left_count, 6, "jaw/brow_inner/brow_outer/eye/cheek/mouth_corner .L");
        assert!(skel
            .build_super_face(glam::Vec3::ZERO, glam::Vec3::Y, glam::Vec3::Z, 0.2)
            .is_err());
        let mut skel2 = RigSkeleton::new();
        assert!(skel2
            .build_super_face(glam::Vec3::ZERO, glam::Vec3::Y, glam::Vec3::Y, 0.2)
            .is_err());
    }
}
