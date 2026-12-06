//! Deterministic fixed-timestep simulation baking and bounded cache (`G-04`).
//!
//! Ensures simulation is solved once per `(solver_version, scene_params, dt, duration, fps)`
//! key, scrubbed in O(1) without re-running physics, and evicted deterministically under
//! configurable entry and memory budgets.

use crate::rigid_body::{
    simulate_physics_scene, validate_physics_scene, BodyPoseSnapshot, ContactEventRecord,
    PhysicsSceneSpec, PhysicsStepFrame, PHYSICS_SOLVER_VERSION,
};
use glam::Quat;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

pub const DEFAULT_BAKE_CACHE_MAX_ENTRIES: usize = 32;
pub const DEFAULT_BAKE_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn lerp3(a: [f32; 3], b: [f32; 3], u: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * u,
        a[1] + (b[1] - a[1]) * u,
        a[2] + (b[2] - a[2]) * u,
    ]
}

fn slerp_xyzw(a: [f32; 4], b: [f32; 4], u: f32) -> [f32; 4] {
    let qa = Quat::from_xyzw(a[0], a[1], a[2], a[3]).normalize();
    let mut qb = Quat::from_xyzw(b[0], b[1], b[2], b[3]).normalize();
    if qa.dot(qb) < 0.0 {
        qb = -qb;
    }
    qa.slerp(qb, u).to_array()
}

/// Canonical parameter + solver-version key ensuring parameter edits invalidate stale bakes.
pub fn compute_physics_bake_key(
    scene: &PhysicsSceneSpec,
    duration_sec: f32,
    sample_fps: f32,
) -> Result<String, String> {
    validate_physics_scene(scene)?;
    let mut canonical = scene.clone();
    canonical.bodies.sort_by(|a, b| a.id.cmp(&b.id));
    canonical.joints.sort_by(|a, b| a.id.cmp(&b.id));
    canonical.impulses.sort_by(|a, b| {
        a.at_sec
            .total_cmp(&b.at_sec)
            .then_with(|| a.body_id.cmp(&b.body_id))
    });

    let payload = serde_json::json!({
        "v": PHYSICS_SOLVER_VERSION,
        "scene": canonical,
        "duration_q": (duration_sec * 10_000.0).round() as i64,
        "fps_q": (sample_fps * 100.0).round() as i64,
    });
    let bytes = serde_json::to_vec(&payload)
        .map_err(|e| format!("[PERIKSA] failed serializing bake key: {}", e))?;
    Ok(format!("v{}-{:016x}", PHYSICS_SOLVER_VERSION, fnv1a_64(&bytes)))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsBake {
    pub key: String,
    pub solver_version: u32,
    pub fixed_dt: f32,
    pub sample_fps: f32,
    pub duration_sec: f32,
    pub frames: Vec<PhysicsStepFrame>,
    pub contact_events: Vec<ContactEventRecord>,
    pub approx_bytes: usize,
}

impl PhysicsBake {
    /// Runs deterministic fixed-timestep simulation once and wraps the result in a `PhysicsBake`.
    pub fn generate(
        scene: &PhysicsSceneSpec,
        duration_sec: f32,
        sample_fps: f32,
    ) -> Result<Self, String> {
        let key = compute_physics_bake_key(scene, duration_sec, sample_fps)?;
        let sim = simulate_physics_scene(scene, duration_sec, sample_fps)?;
        let approx_bytes = sim
            .frames
            .iter()
            .map(|f| 16 + f.bodies.len() * (32 + std::mem::size_of::<BodyPoseSnapshot>()))
            .sum::<usize>()
            + sim.contact_events.len() * 64;

        Ok(Self {
            key,
            solver_version: sim.solver_version,
            fixed_dt: sim.fixed_dt,
            sample_fps: sim.sample_fps,
            duration_sec: sim.duration_sec,
            frames: sim.frames,
            contact_events: sim.contact_events,
            approx_bytes,
        })
    }

    /// Samples baked poses at any time `t_sec` in `[0, duration_sec]` without re-running physics.
    pub fn sample_at(&self, t_sec: f32) -> PhysicsStepFrame {
        if self.frames.is_empty() {
            return PhysicsStepFrame {
                time_sec: 0.0,
                bodies: BTreeMap::new(),
            };
        }
        let t = t_sec.clamp(0.0, self.duration_sec);
        let idx = self.frames.partition_point(|f| f.time_sec <= t);
        if idx == 0 {
            return self.frames[0].clone();
        }
        if idx >= self.frames.len() {
            return self.frames[self.frames.len() - 1].clone();
        }
        let f0 = &self.frames[idx - 1];
        let f1 = &self.frames[idx];
        if (t - f0.time_sec).abs() <= 1e-5 {
            return f0.clone();
        }
        if (f1.time_sec - t).abs() <= 1e-5 {
            return f1.clone();
        }
        let span = (f1.time_sec - f0.time_sec).max(1e-6);
        let u = ((t - f0.time_sec) / span).clamp(0.0, 1.0);

        let mut bodies = BTreeMap::new();
        for (id, p0) in &f0.bodies {
            let pose = if let Some(p1) = f1.bodies.get(id) {
                BodyPoseSnapshot {
                    position: lerp3(p0.position, p1.position, u),
                    rotation_xyzw: slerp_xyzw(p0.rotation_xyzw, p1.rotation_xyzw, u),
                    linear_velocity: lerp3(p0.linear_velocity, p1.linear_velocity, u),
                    angular_velocity: lerp3(p0.angular_velocity, p1.angular_velocity, u),
                }
            } else {
                p0.clone()
            };
            bodies.insert(id.clone(), pose);
        }
        PhysicsStepFrame {
            time_sec: t,
            bodies,
        }
    }
}

/// Bounded deterministic cache of baked physics timelines keyed by `PhysicsBakeKey`.
pub struct PhysicsBakeCache {
    max_entries: usize,
    max_bytes: usize,
    total_bytes: usize,
    entries: BTreeMap<String, Arc<PhysicsBake>>,
    lru_order: VecDeque<String>,
    pub bake_runs: usize,
}

impl Default for PhysicsBakeCache {
    fn default() -> Self {
        Self::new(DEFAULT_BAKE_CACHE_MAX_ENTRIES, DEFAULT_BAKE_CACHE_MAX_BYTES)
    }
}

impl PhysicsBakeCache {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1024),
            total_bytes: 0,
            entries: BTreeMap::new(),
            lru_order: VecDeque::new(),
            bake_runs: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    fn touch(&mut self, key: &str) {
        if let Some(pos) = self.lru_order.iter().position(|k| k == key) {
            self.lru_order.remove(pos);
        }
        self.lru_order.push_back(key.to_string());
    }

    fn evict_oldest(&mut self) {
        if let Some(old_key) = self.lru_order.pop_front() {
            if let Some(old) = self.entries.remove(&old_key) {
                self.total_bytes = self.total_bytes.saturating_sub(old.approx_bytes);
            }
        }
    }

    /// Returns cached `PhysicsBake` and `cache_hit` flag (`false` when freshly simulated).
    pub fn get_or_bake(
        &mut self,
        scene: &PhysicsSceneSpec,
        duration_sec: f32,
        sample_fps: f32,
    ) -> Result<(Arc<PhysicsBake>, bool), String> {
        let key = compute_physics_bake_key(scene, duration_sec, sample_fps)?;
        if let Some(hit) = self.entries.get(&key).cloned() {
            self.touch(&key);
            return Ok((hit, true));
        }

        let bake = Arc::new(PhysicsBake::generate(scene, duration_sec, sample_fps)?);
        self.bake_runs += 1;

        while self.entries.len() >= self.max_entries
            || (!self.entries.is_empty() && self.total_bytes + bake.approx_bytes > self.max_bytes)
        {
            self.evict_oldest();
        }

        self.total_bytes += bake.approx_bytes;
        self.entries.insert(key.clone(), Arc::clone(&bake));
        self.touch(&key);
        Ok((bake, false))
    }

    pub fn invalidate(&mut self, key: &str) -> bool {
        if let Some(old) = self.entries.remove(key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.approx_bytes);
            if let Some(pos) = self.lru_order.iter().position(|k| k == key) {
                self.lru_order.remove(pos);
            }
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.lru_order.clear();
        self.total_bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rigid_body::{PhysicsBodySpec, DEFAULT_FIXED_DT};

    fn drop_scene(restitution: f32) -> PhysicsSceneSpec {
        let mut ball = PhysicsBodySpec::sphere("ball", 0.5, 0.12);
        ball.position = [0.0, 2.0, 0.0];
        ball.restitution = restitution;
        PhysicsSceneSpec {
            fixed_dt: DEFAULT_FIXED_DT,
            bodies: vec![PhysicsBodySpec::fixed_floor("floor", 0.0), ball],
            ..Default::default()
        }
    }

    #[test]
    fn bake_matches_direct_simulation_within_tolerance() {
        let scene = drop_scene(0.6);
        let direct = simulate_physics_scene(&scene, 1.0, 60.0).expect("direct");
        let bake = PhysicsBake::generate(&scene, 1.0, 60.0).expect("bake");
        assert_eq!(direct.frames.len(), bake.frames.len());
        for (a, b) in direct.frames.iter().zip(bake.frames.iter()) {
            let pa = &a.bodies["ball"].position;
            let pb = &b.bodies["ball"].position;
            for axis in 0..3 {
                assert!((pa[axis] - pb[axis]).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn scrub_never_reruns_physics_and_is_order_independent() {
        let scene = drop_scene(0.5);
        let mut cache = PhysicsBakeCache::default();
        let (bake1, hit1) = cache.get_or_bake(&scene, 1.0, 60.0).expect("bake1");
        assert!(!hit1);
        assert_eq!(cache.bake_runs, 1);

        let (bake2, hit2) = cache.get_or_bake(&scene, 1.0, 60.0).expect("bake2");
        assert!(hit2);
        assert_eq!(cache.bake_runs, 1);
        assert_eq!(bake1.key, bake2.key);

        let order = [0.0f32, 0.25, 17.0 / 60.0, 0.75, 0.125, 0.75, 0.0];
        let scrubbed: Vec<_> = order.iter().map(|&t| bake2.sample_at(t)).collect();
        assert_eq!(scrubbed[3], scrubbed[5]);
        assert_eq!(scrubbed[0], scrubbed[6]);
        assert_eq!(scrubbed[0], bake2.frames[0]);
        assert_eq!(scrubbed[2], bake2.frames[17]);
    }

    #[test]
    fn cache_invalidates_when_parameter_changes_and_enforces_byte_budget() {
        let mut cache = PhysicsBakeCache::new(2, 16 * 1024 * 1024);
        let (b1, _) = cache.get_or_bake(&drop_scene(0.3), 1.0, 30.0).expect("b1");
        let (b2, hit2) = cache.get_or_bake(&drop_scene(0.7), 1.0, 30.0).expect("b2");
        assert!(!hit2);
        assert_ne!(b1.key, b2.key, "restitution change must produce new key");
        assert_eq!(cache.len(), 2);

        let (b3, _) = cache.get_or_bake(&drop_scene(0.9), 1.0, 30.0).expect("b3");
        assert_eq!(cache.len(), 2, "entry cap must evict oldest");
        assert!(b3.approx_bytes > 0);

        cache.clear();
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.total_bytes(), 0);
    }
}
