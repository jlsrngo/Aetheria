//! Optional data-driven per-model secondary motion profile (`<model>.profile.json`).
//!
//! Without a profile, `gltf_actor` runs 100% generically from `humanoid_map` and `spring_chains`
//! with ZERO node-name-based heuristics (Prompt 20 M1 G7).

use crate::gltf_model::LoadedGltfModel;
use glam::{EulerRot, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::path::Path;

const MAX_PROFILE_BYTES: usize = 32 * 1024;
const MAX_SECONDARY_RULES: usize = 32;
const MAX_CLOTH_KEYWORDS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecondaryNodeKind {
    BackpackBounce,
    RopePendulum,
    HairSubBounce,
    PoleSway,
    ShoulderSweep,
    ArmApose,
    ForearmBend,
    HandWave,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecondaryNodeRule {
    #[serde(rename = "match")]
    pub pattern: String,
    #[serde(default)]
    pub exact: bool,
    pub kind: SecondaryNodeKind,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelProfileSpec {
    #[serde(default = "default_profile_version")]
    pub version: u32,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub mecha_finger_prefix: Option<String>,
    #[serde(default)]
    pub secondary_tau_prefix: Option<String>,
    #[serde(default)]
    pub ccd_chain_nodes: Option<[String; 3]>,
    #[serde(default)]
    pub apose_pair: Option<[String; 2]>,
    #[serde(default)]
    pub hem_band: Option<[f32; 2]>,
    #[serde(default)]
    pub cloth_material_keywords: Vec<String>,
    #[serde(default)]
    pub secondary_nodes: Vec<SecondaryNodeRule>,
}

fn default_profile_version() -> u32 {
    1
}

impl ModelProfileSpec {
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let meta = std::fs::metadata(path).map_err(|e| {
            format!(
                "[PERIKSA] Gagal membaca metadata profil {}: {e}",
                path.display()
            )
        })?;
        if meta.len() as usize > MAX_PROFILE_BYTES {
            return Err(format!(
                "[PERIKSA] Ukuran profil {} ({} byte) melebihi batas {} byte",
                path.display(),
                meta.len(),
                MAX_PROFILE_BYTES
            ));
        }
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("[PERIKSA] Gagal membaca profil {}: {e}", path.display()))?;
        let spec: Self = serde_json::from_str(&raw).map_err(|e| {
            format!(
                "[PERIKSA] JSON profil tidak valid ({}): {e}",
                path.display()
            )
        })?;
        spec.validate()?;
        Ok(spec)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!(
                "[PERIKSA] modelProfile.version={} tidak didukung (nilai valid: [1])",
                self.version
            ));
        }
        if self.secondary_nodes.len() > MAX_SECONDARY_RULES {
            return Err(format!(
                "[PERIKSA] modelProfile.secondaryNodes={} melebihi batas {}",
                self.secondary_nodes.len(),
                MAX_SECONDARY_RULES
            ));
        }
        if self.cloth_material_keywords.len() > MAX_CLOTH_KEYWORDS {
            return Err(format!(
                "[PERIKSA] modelProfile.clothMaterialKeywords={} melebihi batas {}",
                self.cloth_material_keywords.len(),
                MAX_CLOTH_KEYWORDS
            ));
        }
        if let Some([lo, hi]) = self.hem_band {
            if !lo.is_finite() || !hi.is_finite() || lo < 0.0 || hi > 1.0 || lo >= hi {
                return Err(format!(
                    "[PERIKSA] modelProfile.hemBand=[{}, {}] harus berada dalam 0.0..=1.0 dengan lo < hi",
                    lo, hi
                ));
            }
        }
        for (i, r) in self.secondary_nodes.iter().enumerate() {
            if r.pattern.trim().is_empty() {
                return Err(format!(
                    "[PERIKSA] modelProfile.secondaryNodes[{}].match tidak boleh kosong",
                    i
                ));
            }
        }
        Ok(())
    }

    pub fn is_mecha_finger(&self, node_name_lower: &str) -> bool {
        self.mecha_finger_prefix
            .as_deref()
            .filter(|p| !p.is_empty())
            .is_some_and(|p| node_name_lower.contains(&p.to_ascii_lowercase()))
    }

    pub fn is_secondary_tau_node(&self, node_name_lower: &str) -> bool {
        self.secondary_tau_prefix
            .as_deref()
            .filter(|p| !p.is_empty())
            .is_some_and(|p| node_name_lower.contains(&p.to_ascii_lowercase()))
    }
}

/// Applies optional profile-defined secondary node motions (e.g., backpack bounce, strap pendulum,
/// articulated companion arm). Returns a `Vec<bool>` marking nodes driven by the profile so finger
/// animation does not overwrite them.
pub(crate) fn apply_profile_secondary_nodes(
    model: &LoadedGltfModel,
    profile: &ModelProfileSpec,
    global_t: f32,
    action_name: &str,
    node_r: &mut [Quat],
) -> Vec<bool> {
    let mut handled = vec![false; model.nodes.len()];
    if profile.secondary_nodes.is_empty() {
        return handled;
    }

    let r_b0 = (global_t * 1.65).sin();
    let r_b1 = (global_t * 1.65 - 0.45).sin();
    let r_b2 = (global_t * 1.65 - 0.90).sin();
    let r_b3 = (global_t * 1.65 - 1.35).sin();
    let r_s0 = (global_t * 1.05 + 0.6).cos();
    let r_s1 = (global_t * 1.05 + 0.15).cos();
    let r_s2 = (global_t * 1.05 - 0.30).cos();

    let t_to_down = profile
        .apose_pair
        .as_ref()
        .and_then(|[upper_pat, fore_pat]| {
            let up_l = upper_pat.to_ascii_lowercase();
            let fo_l = fore_pat.to_ascii_lowercase();
            model
                .nodes
                .iter()
                .enumerate()
                .find(|(_, n)| n.name.to_ascii_lowercase().contains(&up_l))
                .and_then(|(ui, _)| {
                    model
                        .nodes
                        .iter()
                        .find(|cn| {
                            cn.parent == Some(ui) && cn.name.to_ascii_lowercase().contains(&fo_l)
                        })
                        .map(|cn| (model.rest_world_rots[ui] * cn.rest_t).normalize_or_zero())
                })
                .filter(|d| d.length_squared() > 0.5)
                .map(|d| Quat::from_rotation_arc(d, Vec3::NEG_Y))
        })
        .unwrap_or(Quat::IDENTITY);

    let is_walk_act =
        action_name.eq_ignore_ascii_case("walk") || action_name.eq_ignore_ascii_case("run");
    let is_joy_dance = action_name.eq_ignore_ascii_case("joy_dance");
    let bag_bounce = if is_joy_dance {
        (global_t * 14.4 - 0.35).sin() * 0.11
    } else if is_walk_act {
        (global_t * 7.2 - 0.35).sin() * 0.055
    } else {
        r_b0 * 0.022
    };
    let bag_sway = if is_joy_dance {
        (global_t * 7.2 - 0.45).cos() * 0.14
    } else if is_walk_act {
        (global_t * 3.6 - 0.45).cos() * 0.065
    } else {
        r_s0 * 0.032
    };

    for (ni, node) in model.nodes.iter().enumerate() {
        let nm = node.name.to_ascii_lowercase();
        let rule = profile.secondary_nodes.iter().find(|r| {
            let pat = r.pattern.to_ascii_lowercase();
            if r.exact {
                nm == pat
            } else {
                nm.contains(&pat)
            }
        });
        let Some(rule) = rule else { continue };

        let (world_delta, use_apose_parent) = match rule.kind {
            SecondaryNodeKind::BackpackBounce => (
                Quat::from_euler(EulerRot::YXZ, bag_sway * 0.7, bag_bounce, -bag_sway * 0.85),
                false,
            ),
            SecondaryNodeKind::RopePendulum => {
                let depth = if nm.contains(".002") {
                    2.0
                } else if nm.contains(".001") {
                    1.0
                } else {
                    0.0
                };
                let side = if nm.contains("_l") { 1.0 } else { -1.0 };
                let rope_w = (global_t * 2.6 - depth * 0.55 + side * 0.7).sin();
                let walk_amp = if is_walk_act { 0.16 } else { 0.08 };
                (
                    Quat::from_euler(
                        EulerRot::YXZ,
                        rope_w * walk_amp * 0.5,
                        rope_w * walk_amp * (1.0 + depth * 0.35),
                        side * rope_w * walk_amp * 0.65,
                    ),
                    false,
                )
            }
            SecondaryNodeKind::HairSubBounce => {
                let sub_depth = if nm.contains(".001") { 1.4 } else { 0.85 };
                let sub_w = (global_t * 3.8 - sub_depth * 0.45).sin();
                (
                    Quat::from_euler(
                        EulerRot::YXZ,
                        sub_w * 0.08 * sub_depth,
                        bag_bounce * 1.8 * sub_depth + sub_w * 0.12,
                        bag_sway * 1.4 * sub_depth,
                    ),
                    false,
                )
            }
            SecondaryNodeKind::PoleSway => (
                Quat::from_euler(
                    EulerRot::YXZ,
                    r_s0 * 0.08 + bag_sway * 0.6,
                    r_b0 * 0.06 + bag_bounce,
                    r_b0 * 0.05,
                ),
                false,
            ),
            SecondaryNodeKind::ShoulderSweep => (
                Quat::from_euler(
                    EulerRot::YXZ,
                    0.72 + r_s0 * 0.08 + bag_sway * 0.4,
                    0.16 + r_b0 * 0.06 + bag_bounce * 0.8,
                    -0.18 + r_b0 * 0.05,
                ),
                false,
            ),
            SecondaryNodeKind::ArmApose => {
                let poise = Quat::from_euler(
                    EulerRot::YXZ,
                    0.28 + r_s1 * 0.08,
                    0.44 + r_b1 * 0.08 + bag_bounce * 0.7,
                    0.48 + r_b1 * 0.08 + bag_sway * 0.4,
                );
                ((poise * t_to_down).normalize(), false)
            }
            SecondaryNodeKind::ForearmBend => {
                let pitch_f = if is_joy_dance { -1.25 } else { -1.62 };
                (
                    Quat::from_euler(
                        EulerRot::YXZ,
                        -0.24 + r_s2 * 0.12,
                        pitch_f + r_b2 * 0.16 + bag_bounce * 1.2,
                        0.26 + r_b2 * 0.10,
                    ),
                    true,
                )
            }
            SecondaryNodeKind::HandWave => (
                Quat::from_euler(EulerRot::YXZ, r_s2 * 0.15, -0.18 + r_b3 * 0.16, r_b3 * 0.12),
                true,
            ),
        };

        let parent_rest_world_r = node
            .parent
            .and_then(|p| model.rest_world_rots.get(p).copied())
            .unwrap_or(Quat::IDENTITY);
        let eff_parent_rest = if use_apose_parent {
            (t_to_down * parent_rest_world_r).normalize()
        } else {
            parent_rest_world_r
        };
        let delta_parent_local =
            (eff_parent_rest.inverse() * world_delta * eff_parent_rest).normalize();
        node_r[ni] = (delta_parent_local * model.nodes[ni].rest_r).normalize();
        handled[ni] = true;
    }

    handled
}
