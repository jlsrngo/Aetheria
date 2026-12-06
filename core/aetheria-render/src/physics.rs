//! Deterministic 3D animation physics for Aetheria Rig:
//! 1. True ballistic gravity (`g = 9.81 m/s²`) with anticipation, parabolic air arc, landing
//!    impulse absorption, and volume-preserving squash & stretch (`sx * sy * sz == 1.0`).
//! 2. Stateless deterministic Verlet cloth/scarf/cape/hair chains with gravity, ambient breeze,
//!    travel wind drag, Gauss-Seidel distance constraints, and floor/body collision.

use glam::Vec3;
use std::f32::consts::TAU;

pub const GRAVITY_M_S2: f32 = 9.81;

#[derive(Debug, Clone, Copy)]
pub struct BallisticJumpSample {
    /// Pelvis vertical offset in meters (`< 0` crouch/landing squash, `> 0` airborne height).
    pub pelvis_y: f32,
    /// Vertical velocity in m/s (`> 0` rising, `< 0` falling).
    pub vel_y: f32,
    /// Airborne foot lift height above floor in meters (`0` when grounded).
    pub foot_air_y: f32,
    /// True when character is in parabolic free-fall flight.
    pub airborne: bool,
    /// Forward torso lean angle in radians (crouches forward on wind-up & landing, opens in air).
    pub torso_lean: f32,
    /// Volume-preserving squash & stretch multiplier `(sx, sy, sz)` with `sx * sy * sz ≈ 1.0`.
    pub squash_stretch: Vec3,
}

/// Builds a volume-preserving squash & stretch vector from vertical stretch factor `sy` (`0.84..=1.16`).
pub fn volume_preserving_squash(sy: f32) -> Vec3 {
    let sy = sy.clamp(0.84, 1.16);
    let sxz = (1.0 / sy).sqrt();
    Vec3::new(sxz, sy, sxz)
}

/// Evaluates a physically grounded jump (`anticipation -> ballistic gravity flight -> landing impulse`)
/// over normalized beat progress `p in [0, 1]` and total beat duration `dur_sec`.
pub fn evaluate_ballistic_jump(p: f32, dur_sec: f32, scale: f32) -> BallisticJumpSample {
    let p = p.clamp(0.0, 1.0);
    let dur = dur_sec.max(0.45);
    let antic_end = 0.20f32;
    let land_start = 0.78f32;

    if p < antic_end {
        // Stage 1: Anticipation crouch loading leg springs
        let u = p / antic_end;
        let s = u * u * (3.0 - 2.0 * u);
        let crouch = -0.145 * scale * s;
        BallisticJumpSample {
            pelvis_y: crouch,
            vel_y: 0.0,
            foot_air_y: 0.0,
            airborne: false,
            torso_lean: 0.30 * s,
            squash_stretch: volume_preserving_squash(1.0 - 0.09 * s),
        }
    } else if p <= land_start {
        // Stage 2: Exact parabolic gravity flight: y(tau) = v0 * tau - 0.5 * g * tau^2
        let air_dur = ((land_start - antic_end) * dur).clamp(0.32, 0.72);
        let u = (p - antic_end) / (land_start - antic_end);
        let tau = u * air_dur;
        let g = GRAVITY_M_S2;
        let v0 = 0.5 * g * air_dur;
        let raw_y = (v0 * tau - 0.5 * g * tau * tau).max(0.0);
        // Clamp apex sensibly to character scale (~0.42m for chibi, ~0.58m for anime hero)
        let max_h = 0.44 * scale;
        let peak_raw = (0.5 * v0 * v0 / g).max(1e-4);
        let y_scale = (max_h / peak_raw).min(1.0);
        let air_y = raw_y * y_scale;
        let vel_y = (v0 - g * tau) * y_scale;
        let v_norm = (vel_y.abs() / (v0 * y_scale).max(0.2)).clamp(0.0, 1.0);

        // Takeoff & pre-landing stretch along velocity; calm tuck at apex
        let sy = 1.0 + 0.09 * v_norm;
        // Blend smoothly out of anticipation crouch during first 10% of launch
        let launch_blend = (u / 0.12).clamp(0.0, 1.0);
        let pelvis_y = (-0.145 * scale) * (1.0 - launch_blend) + air_y;
        // Feet tuck slightly higher near apex (classic anime/cartoon jump silhouette!)
        let knee_tuck = (u * std::f32::consts::PI).sin().powf(1.2) * 0.14 * scale;
        let foot_air_y = (air_y * 0.92 + knee_tuck).max(0.0);

        BallisticJumpSample {
            pelvis_y,
            vel_y,
            foot_air_y,
            airborne: air_y > 0.015 * scale,
            torso_lean: 0.24 * (1.0 - u) - 0.08 * (u * std::f32::consts::PI).sin() + 0.16 * u,
            squash_stretch: volume_preserving_squash(sy),
        }
    } else {
        // Stage 3: Cushioned landing impulse absorption + elastic recovery to upright
        let u = (p - land_start) / (1.0 - land_start);
        let impact = (u * std::f32::consts::PI).sin() * (-1.6 * u).exp();
        let dip = -0.175 * scale * impact;
        let squash_sy = 1.0 - 0.11 * impact;
        BallisticJumpSample {
            pelvis_y: dip,
            vel_y: 0.0,
            foot_air_y: 0.0,
            airborne: false,
            torso_lean: 0.34 * impact,
            squash_stretch: volume_preserving_squash(squash_sy),
        }
    }
}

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

/// Evaluates a stateless deterministic Verlet chain with optional body capsule colliders.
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
    let n = params.node_count.clamp(2, 16);
    let dt = 1.0 / fps.clamp(12.0, 60.0);
    let lookback = 18usize;
    let substeps = 4usize;
    let h = dt / substeps as f32;
    let h2 = h * h;

    let t_start = (t - lookback as f32 * dt).max(0.0);
    let (a0, back0, _) = sample_anchor(t_start);
    let init_dir = (back0 * 0.65 + Vec3::new(0.0, -0.76, 0.0)).normalize_or_zero();

    let mut pos: Vec<Vec3> = (0..n)
        .map(|i| a0 + init_dir * (i as f32 * params.seg_len))
        .collect();
    let mut prev = pos.clone();

    let total_frames = if t <= 1e-4 {
        1
    } else {
        (((t - t_start) / dt).round() as usize).clamp(1, lookback)
    };

    for step_idx in 1..=total_frames {
        let tau0 = t_start + (step_idx - 1) as f32 * dt;
        let tau1 = (t_start + step_idx as f32 * dt).min(t);
        let (anc0, back_a, right_a) = sample_anchor(tau0);
        let (anc1, back_b, right_b) = sample_anchor(tau1);

        for sub in 0..substeps {
            let f = (sub + 1) as f32 / substeps as f32;
            let anc = anc0.lerp(anc1, f);
            let back = back_a.lerp(back_b, f).normalize_or_zero();
            let right = right_a.lerp(right_b, f).normalize_or_zero();
            let tau_sub = tau0 + (tau1 - tau0) * f;

            // Pin node 0 firmly to moving collar/shoulder anchor
            pos[0] = anc;
            prev[0] = anc;

            // Verlet integration with gravity + traveling wave wind gust
            for i in 1..n {
                let wave_phase = tau_sub * params.gust_hz * TAU - i as f32 * 0.72;
                let gust = wave_phase.sin() * params.gust_amp;
                let side_gust = (wave_phase * 0.67 + 1.1).cos() * (params.gust_amp * 0.35);

                // Transform local breeze into world space aligned with character facing
                let wind_world = right * (params.wind_local.x + side_gust)
                    + Vec3::Y * (params.wind_local.y + gust * 0.28)
                    + back * (-params.wind_local.z + gust.abs() * 0.55);
                let acc = Vec3::new(0.0, params.gravity_y, 0.0) + wind_world;

                let cur = pos[i];
                let vel = (cur - prev[i]) * params.damping;
                prev[i] = cur;
                pos[i] = cur + vel + acc * h2;
            }

            // 3 Gauss-Seidel distance & floor collision iterations (inextensible cloth feel!)
            for _ in 0..3 {
                pos[0] = anc;
                for i in 0..(n - 1) {
                    let delta = pos[i + 1] - pos[i];
                    let dist = delta.length().max(1e-5);
                    let diff = (dist - params.seg_len) / dist;
                    if i == 0 {
                        pos[i + 1] -= delta * diff;
                    } else {
                        pos[i] += delta * (diff * 0.5);
                        pos[i + 1] -= delta * (diff * 0.5);
                    }
                    if pos[i + 1].y < params.floor_y {
                        pos[i + 1].y = params.floor_y;
                    }
                    for cap in body_capsules {
                        let a = Vec3::from_array(cap.a);
                        let b = Vec3::from_array(cap.b);
                        let ab = b - a;
                        let ab2 = ab.length_squared();
                        let t_seg = if ab2 > 1e-8 {
                            ((pos[i + 1] - a).dot(ab) / ab2).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let closest = a + ab * t_seg;
                        let diff = pos[i + 1] - closest;
                        let d = diff.length();
                        if d < cap.radius {
                            let n = if d > 1e-6 { diff / d } else { Vec3::Y };
                            pos[i + 1] = closest + n * cap.radius;
                        }
                    }
                }
            }
        }
    }

    pos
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
            assert!((vol - 1.0).abs() < 0.01, "squash_stretch must preserve volume, got {}", vol);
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
        assert!(tip.z < a[0].z - 0.25, "scarf tip should trail behind runner: anchor={:?} tip={:?}", a[0], tip);
        // Distance constraints hold accurately & never penetrate floor
        for i in 0..(a.len() - 1) {
            let d = a[i].distance(a[i + 1]);
            assert!((d - params.seg_len).abs() < 0.015, "segment {} stretched: {:.4} vs {:.4}", i, d, params.seg_len);
            assert!(a[i + 1].y >= params.floor_y - 1e-4);
        }
    }
}
