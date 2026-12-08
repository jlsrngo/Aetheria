//! Deterministic 3D animation physics adapters for Aetheria Render.
//!
//! All physics solvers live in `motion-core` (`docs/RENDER.md` single-authority contract):
//! 1. Ballistic gravity & squash-and-stretch -> re-exported from `motion_core::secondary_physics`
//! 2. Verlet/XPBD cloth/scarf/cape/hair chains -> delegated to `motion_core::evaluate_xpbd_strand_chain`

use glam::Vec3;

pub use motion_core::secondary_physics::{
    evaluate_ballistic_jump, volume_preserving_squash, BallisticJumpSample, GRAVITY_M_S2,
};

/// Parameters for a stateless deterministic Verlet cloth / scarf / cape / hair ribbon chain.
#[derive(Debug, Clone, Copy)]
pub struct VerletChainParams {
    pub node_count: usize,
    pub seg_len: f32,
    /// Downward gravity acceleration (default `-9.81 m/s²`).
    pub gravity_y: f32,
    /// Velocity damping per substep (`0.90..=0.985`).
    pub damping: f32,
    /// Ambient directional wind acceleration `[x, y, z]` in `m/s²` (character-local backward breeze).
    pub wind_local: Vec3,
    /// Wind gust oscillation frequency (Hz).
    pub gust_hz: f32,
    /// Wind gust turbulence strength (`m/s²`).
    pub gust_amp: f32,
    /// Floor height `y` nodes cannot penetrate.
    pub floor_y: f32,
}

use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VerletPresetEntry {
    node_count: usize,
    seg_len: f32,
    gravity_scale: f32,
    damping: f32,
    wind_local: [f32; 3],
    gust_hz: f32,
    gust_amp: f32,
    floor_y: f32,
}

#[derive(Debug, Clone, Deserialize)]
struct VerletPresetsDoc {
    presets: BTreeMap<String, VerletPresetEntry>,
}

fn verlet_presets() -> &'static VerletPresetsDoc {
    static CACHE: OnceLock<VerletPresetsDoc> = OnceLock::new();
    CACHE.get_or_init(|| {
        serde_json::from_str(include_str!("../../../assets/physics/verlet_presets.json"))
            .expect("valid assets/physics/verlet_presets.json")
    })
}

impl VerletChainParams {
    /// Loads a named Verlet preset from `assets/physics/verlet_presets.json`.
    pub fn from_preset_name(name: &str, scale: f32) -> Option<Self> {
        let entry = verlet_presets().presets.get(name)?;
        Some(Self {
            node_count: entry.node_count,
            seg_len: entry.seg_len * scale,
            gravity_y: -GRAVITY_M_S2 * entry.gravity_scale,
            damping: entry.damping,
            wind_local: Vec3::from_array(entry.wind_local),
            gust_hz: entry.gust_hz,
            gust_amp: entry.gust_amp,
            floor_y: entry.floor_y,
        })
    }

    /// Flowing hero red scarf (loaded from `assets/physics/verlet_presets.json`).
    pub fn hero_scarf(scale: f32) -> Self {
        Self::from_preset_name("hero_scarf", scale).expect("hero_scarf preset")
    }

    /// Short layered teal shoulder cape (loaded from `assets/physics/verlet_presets.json`).
    pub fn hero_cape(scale: f32) -> Self {
        Self::from_preset_name("hero_cape", scale).expect("hero_cape preset")
    }
}

/// Evaluates a stateless deterministic Verlet ribbon/cloth chain at time `t` by integrating over
/// a bounded 18-frame lookback window (`4` substeps/frame, `3` distance constraint iterations).
///
/// `sample_anchor(tau)` returns `(world_anchor_pos, world_back_dir, world_right_dir)` at time `tau`.
pub fn evaluate_verlet_chain<F>(
    t: f32,
    fps: f32,
    params: VerletChainParams,
    sample_anchor: F,
) -> Vec<Vec3>
where
    F: Fn(f32) -> (Vec3, Vec3, Vec3),
{
    evaluate_verlet_chain_with_colliders(t, fps, params, &[], sample_anchor)
}

#[derive(Debug, Clone, Copy)]
pub struct CapsuleCollider {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub radius: f32,
}

/// Evaluates a stateless deterministic XPBD cloth/ribbon chain with optional body capsule colliders,
/// delegating all physics integration directly to `motion_core::evaluate_xpbd_strand_chain`.
pub fn evaluate_verlet_chain_with_colliders<F>(
    t: f32,
    fps: f32,
    params: VerletChainParams,
    body_capsules: &[CapsuleCollider],
    sample_anchor: F,
) -> Vec<Vec3>
where
    F: Fn(f32) -> (Vec3, Vec3, Vec3),
{
    let xpbd_params = motion_core::XpbdStrandParams {
        node_count: params.node_count,
        seg_len: params.seg_len,
        gravity_y: params.gravity_y,
        damping: params.damping,
        wind_local: params.wind_local.to_array(),
        gust_hz: params.gust_hz,
        gust_amp: params.gust_amp,
        floor_y: params.floor_y,
        edge_compliance: 1e-5,
    };
    let caps: Vec<motion_core::XpbdCapsuleCollider> = body_capsules
        .iter()
        .map(|c| motion_core::XpbdCapsuleCollider {
            a: c.a,
            b: c.b,
            radius: c.radius,
        })
        .collect();
    motion_core::evaluate_xpbd_strand_chain(t, fps, xpbd_params, &caps, sample_anchor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ballistic_jump_obeys_gravity_arc_and_preserves_volume() {
        let low = evaluate_ballistic_jump(0.10, 0.9, 1.0);
        let apex = evaluate_ballistic_jump(0.49, 0.9, 1.0);
        let land = evaluate_ballistic_jump(0.84, 0.9, 1.0);

        assert!(!low.airborne && low.pelvis_y < -0.05);
        assert!(apex.airborne && apex.pelvis_y > 0.25 && apex.foot_air_y > 0.25);
        assert!(!land.airborne && land.pelvis_y < -0.04);

        for s in [low, apex, land] {
            let vol = s.squash_stretch.x * s.squash_stretch.y * s.squash_stretch.z;
            assert!(
                (vol - 1.0).abs() < 0.01,
                "squash_stretch must preserve volume, got {}",
                vol
            );
        }
    }

    #[test]
    fn verlet_scarf_streams_behind_runner_and_is_deterministic() {
        let params = VerletChainParams::hero_scarf(1.0);
        let sample = |tau: f32| {
            // Runner sprinting along +Z at 1.6 m/s
            (Vec3::new(0.0, 1.25, tau * 1.6), Vec3::NEG_Z, Vec3::X)
        };
        let a = evaluate_verlet_chain(0.8, 24.0, params, sample);
        let b = evaluate_verlet_chain(0.8, 24.0, params, sample);

        // 100% deterministic across seeks
        assert_eq!(a, b);
        assert_eq!(a.len(), params.node_count);
        // Tip trails behind (-Z) the anchor when sprinting +Z!
        let tip = *a.last().unwrap();
        assert!(
            tip.z < a[0].z - 0.25,
            "scarf tip should trail behind runner: anchor={:?} tip={:?}",
            a[0],
            tip
        );
        // Distance constraints hold accurately & never penetrate floor
        for i in 0..(a.len() - 1) {
            let d = a[i].distance(a[i + 1]);
            assert!(
                (d - params.seg_len).abs() < 0.015,
                "segment {} stretched: {:.4} vs {:.4}",
                i,
                d,
                params.seg_len
            );
            assert!(a[i + 1].y >= params.floor_y - 1e-4);
        }
    }
}
