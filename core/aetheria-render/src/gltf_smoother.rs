//! Deterministic per-actor inertial joint smoother, stateful Verlet SpringBone runtime,
//! and stance-foot XZ anchor lock for `.vrm`/`.glb` actors.

use crate::gltf_model::LoadedGltfModel;
use crate::gltf_profile::ModelProfileSpec;
use crate::vrm_spring::VrmSpringRuntime;
use glam::{Quat, Vec2, Vec3};

#[derive(Debug, Clone, Default)]
pub struct GltfPoseSmoother {
    last_t: f32,
    node_t: Vec<Vec3>,
    node_r: Vec<Quat>,
    pub spring_rt: VrmSpringRuntime,
    stance_anchor_l: Option<Vec2>,
    stance_anchor_r: Option<Vec2>,
    pin_offset_xz: Vec2,
    smoothed_min_foot_y: Option<f32>,
}

impl GltfPoseSmoother {
    pub(crate) fn has_valid_history(&self, global_t: f32, n_t: usize, n_r: usize) -> bool {
        let dt = global_t - self.last_t;
        self.node_r.len() == n_r && self.node_t.len() == n_t && dt > 1e-5 && dt <= 0.25
    }

    pub(crate) fn smooth_min_foot_y(&mut self, raw_min_y: f32) -> f32 {
        if !raw_min_y.is_finite() {
            return self.smoothed_min_foot_y.unwrap_or(0.0);
        }
        let next = match self.smoothed_min_foot_y {
            Some(prev) if prev.is_finite() => {
                if raw_min_y < prev {
                    raw_min_y
                } else {
                    prev + (raw_min_y - prev) * 0.72
                }
            }
            _ => raw_min_y,
        };
        self.smoothed_min_foot_y = Some(next);
        next
    }

    pub(crate) fn solve_stance_xz_pin(
        &mut self,
        raw_fl: Option<(Vec3, f32)>,
        raw_fr: Option<(Vec3, f32)>,
        scale: f32,
    ) -> Vec2 {
        let update_foot = |slot: &mut Option<Vec2>, info: Option<(Vec3, f32)>| -> (Vec2, f32) {
            let Some((pos, h_above)) = info else {
                *slot = None;
                return (Vec2::ZERO, 0.0);
            };
            let xz = Vec2::new(pos.x, pos.z);
            let w = (1.0 - (h_above / (0.075 * scale.max(0.2))).clamp(0.0, 1.0)).powi(2);
            if w <= 0.02 {
                *slot = None;
                return (Vec2::ZERO, 0.0);
            }
            let anchor = *slot.get_or_insert(xz + self.pin_offset_xz);
            (anchor - xz, w)
        };

        let (corr_l, wl) = update_foot(&mut self.stance_anchor_l, raw_fl);
        let (corr_r, wr) = update_foot(&mut self.stance_anchor_r, raw_fr);
        let w_sum = wl + wr;
        let target_corr = if w_sum > 1e-4 {
            (corr_l * wl + corr_r * wr) / w_sum
        } else {
            self.pin_offset_xz * 0.88
        };
        let s = scale.max(0.2);
        let clamped = Vec2::new(
            target_corr.x.clamp(-0.14 * s, 0.14 * s),
            target_corr.y.clamp(-0.28 * s, 0.28 * s),
        );
        let lock_w = wl.max(wr);
        let blend = if lock_w > 0.78 { 1.0 } else { 0.35 };
        self.pin_offset_xz = self.pin_offset_xz.lerp(clamped, blend);
        self.pin_offset_xz
    }

    pub fn filter(
        &mut self,
        model: &LoadedGltfModel,
        profile: Option<&ModelProfileSpec>,
        global_t: f32,
        action_name: &str,
        node_t: &mut [Vec3],
        node_r: &mut [Quat],
    ) {
        let dt = global_t - self.last_t;
        if self.node_r.len() != node_r.len()
            || self.node_t.len() != node_t.len()
            || dt <= 1e-5
            || dt > 0.25
        {
            self.node_t = node_t.to_vec();
            self.node_r = node_r.to_vec();
            self.last_t = global_t;
            self.stance_anchor_l = None;
            self.stance_anchor_r = None;
            self.pin_offset_xz = Vec2::ZERO;
            self.smoothed_min_foot_y = None;
            return;
        }
        self.last_t = global_t;

        let crisp_scale = if action_name.eq_ignore_ascii_case("joy_dance") {
            0.78f32
        } else {
            1.0f32
        };
        for i in 0..node_r.len() {
            let nm = model.nodes[i].name.to_ascii_lowercase();
            let base_tau = if profile.is_some_and(|p| p.is_secondary_tau_node(&nm)) {
                0.140f32
            } else if nm.contains("hips")
                || nm.contains("pelvis")
                || nm.contains("root")
                || nm.contains("thigh")
                || nm.contains("shin")
                || nm.contains("leg")
                || nm.contains("knee")
                || nm.contains("foot")
                || nm.contains("ankle")
                || nm.contains("toe")
            {
                0.048f32
            } else if nm.contains("f_index")
                || nm.contains("f_middle")
                || nm.contains("f_ring")
                || nm.contains("f_pinky")
                || nm.contains("thumb")
            {
                0.065f32
            } else if nm.contains("arm")
                || nm.contains("hand")
                || nm.contains("shoulder")
                || nm.contains("clavicle")
            {
                0.095f32
            } else {
                0.080f32
            };
            let tau = (base_tau * crisp_scale).max(0.012);
            let alpha = (1.0 - (-dt / tau).exp()).clamp(0.05, 1.0);
            if node_t[i].is_finite() {
                if !self.node_t[i].is_finite() {
                    self.node_t[i] = node_t[i];
                } else {
                    self.node_t[i] = self.node_t[i].lerp(node_t[i], alpha);
                }
                node_t[i] = self.node_t[i];
            }
            let mut target_r = if node_r[i].is_finite() && node_r[i].length_squared() > 1e-6 {
                node_r[i].normalize()
            } else {
                model.nodes[i].rest_r
            };
            if !self.node_r[i].is_finite() || self.node_r[i].length_squared() < 1e-6 {
                self.node_r[i] = target_r;
            } else {
                let mut dot = self.node_r[i].dot(target_r);
                if dot < 0.0 {
                    target_r = -target_r;
                    dot = -dot;
                }
                let blended = if dot > 0.9995 {
                    self.node_r[i].lerp(target_r, alpha)
                } else {
                    self.node_r[i].slerp(target_r, alpha)
                };
                self.node_r[i] = if blended.is_finite() && blended.length_squared() > 1e-6 {
                    blended.normalize()
                } else {
                    target_r
                };
            }
            node_r[i] = self.node_r[i];
        }
    }
}
