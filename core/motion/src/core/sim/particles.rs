//! Deterministic closed-form 3D stylized particle kinematics (`aetheria.emitter/v1`).
//!
//! Owned by `motion-core` so ballistic gravity + exponential drag particle physics never execute
//! inside `aetheria-render` (single-authority Motion & Physics Kernel contract).

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub const MAX_PARTICLES_3D: usize = 4096;
pub const GRAVITY_Y: f32 = -9.81;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EmitterSourceShape {
    Point,
    Disc {
        #[serde(rename = "radiusM")]
        radius_m: f32,
    },
    Box {
        #[serde(rename = "halfExtentsM")]
        half_extents_m: [f32; 3],
    },
    Line {
        #[serde(rename = "lengthM")]
        length_m: f32,
    },
    /// K-SIM10 mesh vertex emission (points from `mesh_points`).
    MeshVertices,
    /// K-SIM10 mesh surface emission (area-weighted triangles).
    MeshSurface,
    /// K-SIM10 mesh volume emission (surface point pushed along the normal
    /// by up to `volume_thickness_m` — documented approximation of
    /// Blender's tetrahedra volume emission).
    MeshVolume,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmitterSpecV1 {
    pub schema: String,
    pub id: String,
    pub source_shape: EmitterSourceShape,
    #[serde(default)]
    pub rate_hz: f32,
    #[serde(default)]
    pub burst_count: usize,
    pub lifetime_range_sec: [f32; 2],
    pub speed_range_m_s: [f32; 2],
    #[serde(default)]
    pub cone_angle_deg: f32,
    pub direction: [f32; 3],
    #[serde(default)]
    pub gravity_scale: f32,
    #[serde(default)]
    pub drag: f32,
    pub size_curve: Vec<f32>,
    pub color_ramp: Vec<[f32; 4]>,
    pub sprite_kind: String,
    #[serde(default)]
    pub default_seed: u64,
    /// K-SIM10 mesh emission support points (world/object space).
    #[serde(default)]
    pub mesh_points: Vec<[f32; 3]>,
    /// K-SIM10 mesh emission triangles (indices into `mesh_points`).
    #[serde(default)]
    pub mesh_triangles: Vec<[u32; 3]>,
    /// K-SIM10 volume emission thickness in metres.
    #[serde(default, rename = "volumeThicknessM")]
    pub volume_thickness_m: f32,
    /// K-SIM10 particle texture slot multipliers (time/lifetime/density/
    /// size/velocity/force/gravity sampled-value equivalents).
    #[serde(default)]
    pub texture_slots: ParticleTextureSlots,
}

/// Scalar texture-slot multipliers (Blender Particle Texture slots,
/// bake-evaluator form: sampled texel values become plain multipliers).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ParticleTextureSlots {
    pub time: f32,
    pub lifetime: f32,
    pub density: f32,
    pub size: f32,
    pub velocity: f32,
    pub force: f32,
    pub gravity: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Particle3dSample {
    pub index: usize,
    pub world_pos: Vec3,
    pub size: f32,
    pub color: [f32; 4],
    pub age_norm: f32,
}

/// GPU-ready column-major instance record linking `motion::particles` to `render-gpu` instancing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticleRenderInstance {
    pub transform: [[f32; 4]; 4],
    pub color: [f32; 4],
    pub sprite_kind: String,
    pub age_norm: f32,
}

/// Lightweight bounding capsule for multi-character crowd separation in Y-up meters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterCapsule {
    pub entity_id: String,
    pub center_xz: [f32; 2],
    pub y_min: f32,
    pub y_max: f32,
    pub radius: f32,
}

/// Resolves pairwise horizontal overlaps between character bounding capsules with overlapping Y ranges.
pub fn resolve_multi_character_capsule_separation(characters: &mut [CharacterCapsule]) {
    let n = characters.len();
    for _iter in 0..3 {
        let mut any = false;
        for i in 0..n {
            for j in (i + 1)..n {
                if characters[i].y_max <= characters[j].y_min
                    || characters[j].y_max <= characters[i].y_min
                {
                    continue;
                }
                let min_dist = (characters[i].radius + characters[j].radius).max(0.01);
                let dx = characters[j].center_xz[0] - characters[i].center_xz[0];
                let dz = characters[j].center_xz[1] - characters[i].center_xz[1];
                let d2 = dx * dx + dz * dz;
                if d2 >= min_dist * min_dist {
                    continue;
                }
                let (nx, nz, dist) = if d2 > 1e-8 {
                    let d = d2.sqrt();
                    (dx / d, dz / d, d)
                } else {
                    (1.0, 0.0, 0.0)
                };
                let push = (min_dist - dist) * 0.5;
                characters[i].center_xz[0] -= nx * push;
                characters[i].center_xz[1] -= nz * push;
                characters[j].center_xz[0] += nx * push;
                characters[j].center_xz[1] += nz * push;
                any = true;
            }
        }
        if !any {
            break;
        }
    }
}

fn embedded_emitters() -> &'static BTreeMap<String, EmitterSpecV1> {
    static CACHE: OnceLock<BTreeMap<String, EmitterSpecV1>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let mut map = BTreeMap::new();
        for raw in [
            include_str!("../../../../../assets/fx/footstep_dust.emitter.json"),
            include_str!("../../../../../assets/fx/impact_spark.emitter.json"),
            include_str!("../../../../../assets/fx/anime_rain.emitter.json"),
            include_str!("../../../../../assets/fx/sakura_petal.emitter.json"),
            include_str!("../../../../../assets/fx/stylized_puff.emitter.json"),
        ] {
            let spec: EmitterSpecV1 =
                serde_json::from_str(raw).expect("valid embedded *.emitter.json");
            map.insert(spec.id.clone(), spec);
        }
        map
    })
}

pub fn available_emitter_ids() -> Vec<String> {
    embedded_emitters().keys().cloned().collect()
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut dp = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        dp[i][0] = i;
    }
    for j in 0..=b.len() {
        dp[0][j] = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let c = usize::from(a[i - 1] != b[j - 1]);
            dp[i][j] = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + c);
        }
    }
    dp[a.len()][b.len()]
}

pub fn load_emitter_preset(id: &str) -> Result<&'static EmitterSpecV1, String> {
    let key = id.trim();
    if let Some(found) = embedded_emitters().get(key) {
        return Ok(found);
    }
    let mut cands: Vec<(&str, usize)> = embedded_emitters()
        .keys()
        .map(|k| (k.as_str(), edit_distance(key, k)))
        .collect();
    cands.sort_by_key(|c| c.1);
    let did_you_mean: Vec<&str> = cands.into_iter().take(3).map(|c| c.0).collect();
    Err(format!(
        "[CHECK] Unknown 3D particle emitter '{}' (didYouMean: {:?})",
        id, did_you_mean
    ))
}

pub fn validate_emitter_spec(spec: &EmitterSpecV1) -> Result<(), String> {
    if spec.schema != "aetheria.emitter/v1" {
        return Err(format!(
            "[CHECK] emitter '{}' invalid schema '{}' (expected aetheria.emitter/v1)",
            spec.id, spec.schema
        ));
    }
    if spec.burst_count > MAX_PARTICLES_3D {
        return Err(format!(
            "[CHECK] emitter '{}' burstCount {} exceeds MAX_PARTICLES_3D {}",
            spec.id, spec.burst_count, MAX_PARTICLES_3D
        ));
    }
    if !spec.rate_hz.is_finite() || spec.rate_hz < 0.0 {
        return Err(format!("[CHECK] emitter '{}' invalid rateHz", spec.id));
    }
    if !spec.drag.is_finite() || spec.drag < 0.0 {
        return Err(format!("[CHECK] emitter '{}' invalid drag", spec.id));
    }
    Ok(())
}

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

#[inline]
pub(crate) fn rand01(seed: u64, idx: usize, channel: u64) -> f32 {
    let h = splitmix64(
        seed ^ ((idx as u64).wrapping_mul(0x517cc1b727220a95))
            ^ (channel.wrapping_mul(0x94d049bb133111eb)),
    );
    ((h >> 40) as f32) / ((1u32 << 24) as f32)
}

#[inline]
fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub(crate) fn sample_curve(curve: &[f32], t: f32) -> f32 {
    if curve.is_empty() {
        return 0.04;
    }
    if curve.len() == 1 {
        return curve[0];
    }
    let scaled = t.clamp(0.0, 1.0) * (curve.len() - 1) as f32;
    let i0 = (scaled.floor() as usize).min(curve.len() - 1);
    let i1 = (i0 + 1).min(curve.len() - 1);
    lerp_f32(curve[i0], curve[i1], scaled - i0 as f32)
}

pub(crate) fn sample_color_ramp(ramp: &[[f32; 4]], t: f32) -> [f32; 4] {
    if ramp.is_empty() {
        return [1.0, 1.0, 1.0, 1.0];
    }
    if ramp.len() == 1 {
        return ramp[0];
    }
    let scaled = t.clamp(0.0, 1.0) * (ramp.len() - 1) as f32;
    let i0 = (scaled.floor() as usize).min(ramp.len() - 1);
    let i1 = (i0 + 1).min(ramp.len() - 1);
    let f = scaled - i0 as f32;
    [
        lerp_f32(ramp[i0][0], ramp[i1][0], f),
        lerp_f32(ramp[i0][1], ramp[i1][1], f),
        lerp_f32(ramp[i0][2], ramp[i1][2], f),
        lerp_f32(ramp[i0][3], ramp[i1][3], f),
    ]
}

fn orthonormal_basis(dir: Vec3) -> (Vec3, Vec3, Vec3) {
    let fwd = dir.normalize_or_zero();
    let fwd = if fwd.length_squared() < 1e-6 {
        Vec3::Y
    } else {
        fwd
    };
    let ref_up = if fwd.y.abs() > 0.92 { Vec3::X } else { Vec3::Y };
    let right = fwd.cross(ref_up).normalize();
    let up = right.cross(fwd).normalize();
    (fwd, right, up)
}

fn mesh_surface_offset(spec: &EmitterSpecV1, seed: u64, i: usize, volume: bool) -> Vec3 {
    if spec.mesh_points.is_empty() || spec.mesh_triangles.is_empty() {
        return Vec3::ZERO;
    }
    // Area-weighted triangle pick (deterministic per particle index).
    let mut total = 0.0f32;
    let mut areas: Vec<f32> = Vec::with_capacity(spec.mesh_triangles.len());
    for t in &spec.mesh_triangles {
        let a = Vec3::from_array(spec.mesh_points[t[0] as usize]);
        let b = Vec3::from_array(spec.mesh_points[t[1] as usize]);
        let c = Vec3::from_array(spec.mesh_points[t[2] as usize]);
        let area = 0.5 * (b - a).cross(c - a).length();
        areas.push(area);
        total += area;
    }
    if total <= 1e-12 {
        let idx = (rand01(seed, i, 20) * spec.mesh_points.len() as f32) as usize;
        return Vec3::from_array(spec.mesh_points[idx.min(spec.mesh_points.len() - 1)]);
    }
    let mut pick = rand01(seed, i, 21) * total;
    let mut tri = spec.mesh_triangles[0];
    for (k2, t) in spec.mesh_triangles.iter().enumerate() {
        pick -= areas[k2];
        if pick <= 0.0 {
            tri = *t;
            break;
        }
    }
    let (a, b, c) = (
        Vec3::from_array(spec.mesh_points[tri[0] as usize]),
        Vec3::from_array(spec.mesh_points[tri[1] as usize]),
        Vec3::from_array(spec.mesh_points[tri[2] as usize]),
    );
    let r1 = rand01(seed, i, 22).sqrt();
    let r2 = rand01(seed, i, 23);
    let p = a + (b - a) * r1 * (1.0 - r2) + (c - a) * (r1 * r2);
    if volume {
        let n = (b - a).cross(c - a).normalize_or_zero();
        let thickness = if spec.volume_thickness_m > 0.0 {
            spec.volume_thickness_m
        } else {
            0.1
        };
        p + n * ((rand01(seed, i, 24) - 0.5) * thickness)
    } else {
        p
    }
}

fn slot_mult(v: f32) -> f32 {
    if v > 0.0 && v.is_finite() {
        v
    } else {
        1.0
    }
}

/// Evaluates all alive particles at relative time `t_rel` using closed-form ballistic kinematics
/// (gravity + exponential drag) deterministically for any timestamp.
pub fn evaluate_emitter_particles(
    spec: &EmitterSpecV1,
    origin: Vec3,
    t_rel: f32,
    duration_sec: f32,
    intensity: f32,
    seed_override: Option<u64>,
) -> Result<Vec<Particle3dSample>, String> {
    validate_emitter_spec(spec)?;
    if !intensity.is_finite() || intensity < 0.0 {
        return Err("[CHECK] emitter intensity must be finite >= 0".to_string());
    }
    if t_rel < 0.0 || t_rel > duration_sec {
        return Ok(Vec::new());
    }
    let seed = seed_override.unwrap_or(spec.default_seed);
    let burst = ((spec.burst_count as f32) * intensity).round() as usize;
    let eff_rate = spec.rate_hz * intensity;
    let stream_total = if eff_rate > 1e-5 {
        (eff_rate * duration_sec).ceil() as usize
    } else {
        0
    };
    let total_budget_check = burst + stream_total;
    if total_budget_check > MAX_PARTICLES_3D {
        return Err(format!(
            "[CHECK] emitter '{}' total particles {} exceeds MAX_PARTICLES_3D {}",
            spec.id, total_budget_check, MAX_PARTICLES_3D
        ));
    }

    let (fwd, right, up) = orthonormal_basis(Vec3::from_array(spec.direction));
    let cone_rad = spec
        .cone_angle_deg
        .to_radians()
        .clamp(0.0, std::f32::consts::PI);
    let acc = Vec3::new(
        0.0,
        GRAVITY_Y * spec.gravity_scale * slot_mult(spec.texture_slots.gravity),
        0.0,
    );
    let drag = spec.drag.max(0.0);

    let mut out = Vec::new();
    for i in 0..total_budget_check {
        let t_birth = if i < burst {
            0.0
        } else {
            ((i - burst) as f32) / eff_rate
        };
        let age = t_rel - t_birth;
        if age < 0.0 {
            continue;
        }
        let life = (lerp_f32(
            spec.lifetime_range_sec[0],
            spec.lifetime_range_sec[1],
            rand01(seed, i, 1),
        ) * slot_mult(spec.texture_slots.lifetime))
        .max(1e-3);
        if age > life {
            continue;
        }

        let offset = match spec.source_shape {
            EmitterSourceShape::Point => Vec3::ZERO,
            EmitterSourceShape::MeshVertices => {
                if spec.mesh_points.is_empty() {
                    Vec3::ZERO
                } else {
                    let idx = (rand01(seed, i, 20) * spec.mesh_points.len() as f32) as usize;
                    let idx = idx.min(spec.mesh_points.len() - 1);
                    Vec3::from_array(spec.mesh_points[idx])
                }
            }
            EmitterSourceShape::MeshSurface | EmitterSourceShape::MeshVolume => {
                mesh_surface_offset(spec, seed, i, spec.source_shape == EmitterSourceShape::MeshVolume)
            }
            EmitterSourceShape::Disc { radius_m } => {
                let r = radius_m * rand01(seed, i, 2).sqrt();
                let th = rand01(seed, i, 3) * std::f32::consts::TAU;
                Vec3::new(r * th.cos(), 0.0, r * th.sin())
            }
            EmitterSourceShape::Box { half_extents_m } => Vec3::new(
                (rand01(seed, i, 2) * 2.0 - 1.0) * half_extents_m[0],
                (rand01(seed, i, 3) * 2.0 - 1.0) * half_extents_m[1],
                (rand01(seed, i, 4) * 2.0 - 1.0) * half_extents_m[2],
            ),
            EmitterSourceShape::Line { length_m } => {
                Vec3::new((rand01(seed, i, 2) - 0.5) * length_m, 0.0, 0.0)
            }
        };
        let p0 = origin + offset;

        let speed = lerp_f32(
            spec.speed_range_m_s[0],
            spec.speed_range_m_s[1],
            rand01(seed, i, 5),
        ) * slot_mult(spec.texture_slots.velocity);
        let theta = cone_rad * rand01(seed, i, 6).sqrt();
        let phi = rand01(seed, i, 7) * std::f32::consts::TAU;
        let dir_i =
            (fwd * theta.cos() + (right * phi.cos() + up * phi.sin()) * theta.sin()).normalize();
        let v0 = dir_i * speed;

        let world_pos = if drag <= 1e-6 {
            p0 + v0 * age + acc * (0.5 * age * age)
        } else {
            let v_inf = acc / drag;
            let decay = 1.0 - (-drag * age).exp();
            p0 + v_inf * age + ((v0 - v_inf) / drag) * decay
        };

        let age_norm = (age / life).clamp(0.0, 1.0);
        out.push(Particle3dSample {
            index: i,
            world_pos,
            size: (sample_curve(&spec.size_curve, age_norm) * slot_mult(spec.texture_slots.size)).max(0.001),
            color: sample_color_ramp(&spec.color_ramp, age_norm),
            age_norm,
        });
    }
    Ok(out)
}

/// Converts evaluated emitter particles into GPU-ready column-major 4x4 transform instances.
pub fn extract_particle_render_instances(
    spec: &EmitterSpecV1,
    origin: Vec3,
    t_rel: f32,
    duration_sec: f32,
    intensity: f32,
    seed_override: Option<u64>,
) -> Result<Vec<ParticleRenderInstance>, String> {
    let samples =
        evaluate_emitter_particles(spec, origin, t_rel, duration_sec, intensity, seed_override)?;
    Ok(samples
        .into_iter()
        .map(|s| {
            let m = glam::Mat4::from_scale_rotation_translation(
                Vec3::splat(s.size),
                glam::Quat::IDENTITY,
                s.world_pos,
            );
            ParticleRenderInstance {
                transform: m.to_cols_array_2d(),
                color: s.color,
                sprite_kind: spec.sprite_kind.clone(),
                age_norm: s.age_norm,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particle_render_instances_and_crowd_capsules_work() {
        let id = available_emitter_ids().into_iter().next().expect("embedded emitter");
        let spec = load_emitter_preset(&id).expect("spec");
        let instances = extract_particle_render_instances(&spec, Vec3::ZERO, 0.25, 2.0, 1.0, Some(7))
            .expect("instances");
        assert!(!instances.is_empty());
        assert!(instances.iter().all(|p| p.transform[3][3] == 1.0));

        let mut actors = vec![
            CharacterCapsule {
                entity_id: "hero_a".into(),
                center_xz: [0.0, 0.0],
                y_min: 0.0,
                y_max: 1.7,
                radius: 0.35,
            },
            CharacterCapsule {
                entity_id: "hero_b".into(),
                center_xz: [0.1, 0.0],
                y_min: 0.0,
                y_max: 1.7,
                radius: 0.35,
            },
        ];
        resolve_multi_character_capsule_separation(&mut actors);
        let dx = actors[1].center_xz[0] - actors[0].center_xz[0];
        let dz = actors[1].center_xz[1] - actors[0].center_xz[1];
        assert!((dx * dx + dz * dz).sqrt() >= 0.699);
    }
}
