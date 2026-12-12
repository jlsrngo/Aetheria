//! Point cache / simulation bake (`aetheria-motion`, roadmap M03) — deterministic
//! per-frame cache of simulation state (Blender `BKE_pointcache` equivalent).
//!
//! A bake records named numeric series per frame to memory and optionally to a JSON
//! file on disk; scrubbing, preview, and export then sample the cache (with linear
//! interpolation between cached frames) instead of re-simulating. Baking is a pure
//! function of the caller's step function, so identical inputs bake bit-identical caches.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

use crate::core::sim::particles::Particle3dSample;
use crate::core::sim::physics::ClothSim;

/// One cached simulation frame: named flat numeric series (positions, velocities, …).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PointCacheFrame {
    pub frame: i32,
    pub time: f32,
    pub series: BTreeMap<String, Vec<f32>>,
}

impl PointCacheFrame {
    pub fn new(frame: i32, time: f32) -> Self {
        Self {
            frame,
            time,
            series: BTreeMap::new(),
        }
    }

    pub fn with_series(mut self, name: impl Into<String>, values: Vec<f32>) -> Self {
        self.series.insert(name.into(), values);
        self
    }

    fn validate(&self) -> Result<(), String> {
        if !self.time.is_finite() {
            return Err("[CHECK] Point cache frame time is NaN/Inf".into());
        }
        for (name, values) in &self.series {
            if values.iter().any(|v| !v.is_finite()) {
                return Err(format!("[CHECK] Point cache series '{name}' contains NaN/Inf"));
            }
        }
        Ok(())
    }
}

/// In-memory point cache with optional JSON persistence.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PointCache {
    pub start_frame: i32,
    pub end_frame: i32,
    frames: BTreeMap<i32, PointCacheFrame>,
}

impl PointCache {
    pub fn new(start_frame: i32, end_frame: i32) -> Result<Self, String> {
        if end_frame < start_frame {
            return Err("[CHECK] Point cache end frame is before start frame".into());
        }
        Ok(Self {
            start_frame,
            end_frame,
            frames: BTreeMap::new(),
        })
    }

    /// Records (or replaces) one frame. Frames outside `[start_frame, end_frame]` are rejected.
    pub fn record(&mut self, frame: PointCacheFrame) -> Result<(), String> {
        frame.validate()?;
        if frame.frame < self.start_frame || frame.frame > self.end_frame {
            return Err(format!(
                "[CHECK] Point cache frame {} outside [{}, {}]",
                frame.frame, self.start_frame, self.end_frame
            ));
        }
        self.frames.insert(frame.frame, frame);
        Ok(())
    }

    pub fn frame(&self, frame: i32) -> Option<&PointCacheFrame> {
        self.frames.get(&frame)
    }

    pub fn is_baked(&self, frame: i32) -> bool {
        self.frames.contains_key(&frame)
    }

    pub fn baked_count(&self) -> usize {
        self.frames.len()
    }

    /// Contiguous baked range `(first, last)` if any frame is cached.
    pub fn baked_range(&self) -> Option<(i32, i32)> {
        let first = self.frames.keys().next().copied();
        let last = self.frames.keys().next_back().copied();
        match (first, last) {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        }
    }

    pub fn clear(&mut self) {
        self.frames.clear();
    }

    /// Samples a series at a fractional frame, linearly interpolating between the
    /// nearest cached frames. Returns `None` when the series is not cached around `frame`.
    pub fn sample_series(&self, name: &str, frame: f32) -> Option<Vec<f32>> {
        if !frame.is_finite() {
            return None;
        }
        let floored = frame.floor() as i32;
        let frac = frame - floored as f32;
        let a = self.frames.get(&floored)?.series.get(name)?;
        if frac <= 1e-6 {
            return Some(a.clone());
        }
        let b = self.frames.get(&(floored + 1))?.series.get(name)?;
        if a.len() != b.len() {
            return None;
        }
        Some(
            a.iter()
                .zip(b.iter())
                .map(|(x, y)| x + (y - x) * frac)
                .collect(),
        )
    }

    /// Bakes frames `start..=end` (clamped to the cache range) by repeatedly invoking
    /// `step`. Returns the number of frames baked. Stops at the first step error.
    pub fn bake<F>(
        &mut self,
        start: i32,
        end: i32,
        step: &mut F,
    ) -> Result<usize, String>
    where
        F: FnMut(i32) -> Result<PointCacheFrame, String>,
    {
        let start = start.max(self.start_frame);
        let end = end.min(self.end_frame);
        if end < start {
            return Err(format!(
                "[CHECK] Point cache bake range [{start}, {end}] is empty or outside [{}, {}]",
                self.start_frame, self.end_frame
            ));
        }
        let mut count = 0usize;
        for frame in start..=end {
            let snapshot = step(frame)?;
            self.record(snapshot)?;
            count += 1;
        }
        Ok(count)
    }

    pub fn write_to_path(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("[CHECK] Point cache serialization failed: {e}"))?;
        std::fs::write(path, json)
            .map_err(|e| format!("[CHECK] Point cache write to {} failed: {e}", path.display()))
    }

    pub fn read_from_path(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("[CHECK] Point cache read from {} failed: {e}", path.display()))?;
        let cache: PointCache = serde_json::from_str(&text)
            .map_err(|e| format!("[CHECK] Point cache parse of {} failed: {e}", path.display()))?;
        for frame in cache.frames.values() {
            frame.validate()?;
        }
        Ok(cache)
    }
}

/// Out-of-range sampling mode for [`PointCache::sample_series_extrapolated`]
/// (Blender standalone volume/clip extrapolation equivalents).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CacheExtrapolation {
    /// Return `None` outside the baked range.
    #[default]
    Clip,
    /// Hold the nearest baked frame's values.
    Extend,
    /// Mirror back and forth across the baked range.
    PingPong,
    /// Wrap around the baked range.
    Repeat,
}

impl PointCache {
    /// Samples with an out-of-range extrapolation mode over the baked frame
    /// range `[start_frame, end_frame]` (frames actually recorded).
    pub fn sample_series_extrapolated(
        &self,
        name: &str,
        frame: f32,
        mode: CacheExtrapolation,
    ) -> Option<Vec<f32>> {
        if !frame.is_finite() {
            return None;
        }
        let (Some(lo), Some(hi)) = (self.frames.keys().next().copied(), self.frames.keys().next_back().copied()) else {
            return None;
        };
        if frame >= lo as f32 && frame <= hi as f32 {
            return self.sample_series(name, frame);
        }
        match mode {
            CacheExtrapolation::Clip => None,
            CacheExtrapolation::Extend => {
                let f = if frame < lo as f32 { lo } else { hi };
                self.frames.get(&f)?.series.get(name).cloned()
            }
            CacheExtrapolation::Repeat => {
                let span = (hi - lo + 1) as f32;
                if span <= 0.0 {
                    return None;
                }
                let mut f = lo as f32 + (frame - lo as f32).rem_euclid(span);
                if f > hi as f32 {
                    f = hi as f32;
                }
                self.sample_series(name, f)
            }
            CacheExtrapolation::PingPong => {
                let span = (hi - lo) as f32;
                if span <= 0.0 {
                    return self.sample_series(name, lo as f32);
                }
                let period = 2.0 * span;
                let mut t = (frame - lo as f32).rem_euclid(period);
                if t > span {
                    t = period - t;
                }
                self.sample_series(name, lo as f32 + t)
            }
        }
    }

    /// Drops all frames >= `frame` (Blender invalidate-from-frame).
    pub fn invalidate_from_frame(&mut self, frame: i32) {
        self.frames.retain(|&f, _| f < frame);
    }

    /// Copies baked frames from `src` into this cache over `[from, to]`
    /// (Blender Bake from Cache), replacing overlapping frames.
    pub fn bake_from_cache(&mut self, src: &PointCache, from: i32, to: i32) -> Result<usize, String> {
        if to < from {
            return Err(format!("[CHECK] bake_from_cache range [{from}, {to}] is empty"));
        }
        let mut copied = Vec::new();
        for f in from..=to {
            if let Some(fr) = src.frames.get(&f) {
                copied.push(fr.clone());
            }
        }
        let mut count = 0usize;
        for fr in copied {
            self.record(fr)?;
            count += 1;
        }
        Ok(count)
    }
}

/// K-SIM20 unified cache manager: multiple named point caches per scene /
/// object (Blender `PTCACHE_OT_add/remove` equivalents).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PointCacheSet {
    pub caches: BTreeMap<String, PointCache>,
}

impl PointCacheSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, name: impl Into<String>, cache: PointCache) -> Result<(), String> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err("[CHECK] point cache name is required".into());
        }
        if self.caches.insert(name.clone(), cache).is_some() {
            return Err(format!("[CHECK] point cache '{name}' already exists"));
        }
        Ok(())
    }

    pub fn remove(&mut self, name: &str) -> Result<PointCache, String> {
        self.caches
            .remove(name)
            .ok_or_else(|| format!("[CHECK] unknown point cache '{name}'"))
    }

    pub fn get(&self, name: &str) -> Option<&PointCache> {
        self.caches.get(name)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut PointCache> {
        self.caches.get_mut(name)
    }

    pub fn names(&self) -> Vec<String> {
        self.caches.keys().cloned().collect()
    }

    /// Invalidates every cache from `frame` onward (`Free Bake` / invalidate).
    pub fn invalidate_all_from_frame(&mut self, frame: i32) {
        for c in self.caches.values_mut() {
            c.invalidate_from_frame(frame);
        }
    }

    pub fn clear_all(&mut self) {
        for c in self.caches.values_mut() {
            c.clear();
        }
    }
}

/// Builds a frame from named series (rigid transforms, volumes, ...).
pub fn frame_from_named_series(
    frame: i32,
    time: f32,
    series: BTreeMap<String, Vec<f32>>,
) -> PointCacheFrame {
    let mut f = PointCacheFrame::new(frame, time);
    f.series = series;
    f
}

/// Rigid-body transform snapshot series: per-body `[pos.xyz, quat.xyzw]`.
pub fn series_from_rigid_transforms(
    transforms: &BTreeMap<String, ([f32; 3], [f32; 4])>,
) -> BTreeMap<String, Vec<f32>> {
    let mut out = BTreeMap::new();
    for (name, (pos, quat)) in transforms {
        out.insert(
            format!("rigid.{name}"),
            vec![pos[0], pos[1], pos[2], quat[0], quat[1], quat[2], quat[3]],
        );
    }
    out
}

/// Snapshots a `ClothSim` (positions + previous positions, pinned mask) into a cache frame.
pub fn frame_from_cloth(frame: i32, time: f32, cloth: &ClothSim) -> PointCacheFrame {
    let flatten = |v: &[glam::Vec3]| -> Vec<f32> {
        v.iter().flat_map(|p| [p.x, p.y, p.z]).collect()
    };
    PointCacheFrame::new(frame, time)
        .with_series("cloth.positions", flatten(&cloth.positions))
        .with_series("cloth.prevPositions", flatten(&cloth.prev_positions))
        .with_series(
            "cloth.pinned",
            cloth.pinned.iter().map(|&p| if p { 1.0 } else { 0.0 }).collect(),
        )
        .with_series("cloth.grid", vec![cloth.nx as f32, cloth.ny as f32, cloth.ground_y])
}

/// Snapshots particle samples (world positions, sizes, ages) into a cache frame.
pub fn frame_from_particles(
    frame: i32,
    time: f32,
    samples: &[Particle3dSample],
) -> PointCacheFrame {
    let mut positions = Vec::with_capacity(samples.len() * 3);
    let mut meta = Vec::with_capacity(samples.len() * 2);
    for s in samples {
        positions.extend_from_slice(&[s.world_pos.x, s.world_pos.y, s.world_pos.z]);
        meta.extend_from_slice(&[s.size, s.age_norm]);
    }
    PointCacheFrame::new(frame, time)
        .with_series("particles.positions", positions)
        .with_series("particles.meta", meta)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_sample_interpolate_and_bake_roundtrip() {
        let mut cache = PointCache::new(0, 10).unwrap();
        cache
            .record(PointCacheFrame::new(0, 0.0).with_series("pos", vec![0.0, 10.0]))
            .unwrap();
        cache
            .record(PointCacheFrame::new(2, 0.5).with_series("pos", vec![2.0, 30.0]))
            .unwrap();

        assert!(cache.is_baked(0) && cache.is_baked(2) && !cache.is_baked(1));
        assert_eq!(cache.baked_range(), Some((0, 2)));
        // Exact frame and between-frame interpolation (frame 1 interpolates 0->2 step).
        assert_eq!(cache.sample_series("pos", 0.0), Some(vec![0.0, 10.0]));
        assert_eq!(cache.sample_series("pos", 1.0), None); // no frame 1 cached pair endpoint
        assert_eq!(cache.sample_series("missing", 0.0), None);

        // Bake remaining frames with a deterministic step function.
        let baked = cache
            .bake(0, 4, &mut |f| {
                Ok(PointCacheFrame::new(f, f as f32 * 0.25)
                    .with_series("pos", vec![f as f32, f as f32 * 10.0]))
            })
            .unwrap();
        assert_eq!(baked, 5);
        assert_eq!(cache.sample_series("pos", 1.5), Some(vec![1.5, 15.0]));

        // Disk roundtrip preserves everything bit-exactly (JSON rendering of f32 here is exact for these values).
        let path = std::env::temp_dir().join(format!("aetheria_pointcache_test_{}.json", std::process::id()));
        cache.write_to_path(&path).unwrap();
        let loaded = PointCache::read_from_path(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(loaded, cache);
        assert_eq!(loaded.sample_series("pos", 2.5), Some(vec![2.5, 25.0]));
    }

    #[test]
    fn kmot_sim20_set_extrapolation_and_bake_from_cache() {
        let mut cache = PointCache::new(0, 4).unwrap();
        for f in 0..=4 {
            cache
                .record(PointCacheFrame::new(f, f as f32).with_series("x", vec![f as f32 * 10.0]))
                .unwrap();
        }
        // Repeat wraps 5 -> frame 0 value; PingPong mirrors 5 -> frame 3 (30), 6 -> 20.
        assert_eq!(
            cache.sample_series_extrapolated("x", 5.0, CacheExtrapolation::Repeat),
            Some(vec![0.0])
        );
        assert_eq!(
            cache.sample_series_extrapolated("x", 5.0, CacheExtrapolation::PingPong),
            Some(vec![30.0])
        );
        assert_eq!(
            cache.sample_series_extrapolated("x", 6.0, CacheExtrapolation::PingPong),
            Some(vec![20.0])
        );
        assert_eq!(
            cache.sample_series_extrapolated("x", 99.0, CacheExtrapolation::Extend),
            Some(vec![40.0])
        );
        assert_eq!(cache.sample_series_extrapolated("x", 99.0, CacheExtrapolation::Clip), None);
        // Invalidate + bake-from-cache.
        let mut dst = PointCache::new(0, 4).unwrap();
        let copied = dst.bake_from_cache(&cache, 1, 3).unwrap();
        assert_eq!(copied, 3);
        assert_eq!(dst.sample_series("x", 2.0), Some(vec![20.0]));
        dst.invalidate_from_frame(2);
        assert!(!dst.is_baked(2) && dst.is_baked(1));

        let mut set = PointCacheSet::new();
        set.add("cloth_a", cache).unwrap();
        assert!(set.add("cloth_a", PointCache::new(0, 1).unwrap()).is_err_and(|e| e.contains("[CHECK]")));
        set.add("rigid_a", PointCache::new(0, 2).unwrap()).unwrap();
        assert_eq!(set.names(), vec!["cloth_a".to_string(), "rigid_a".to_string()]);
        set.invalidate_all_from_frame(3);
        assert!(!set.get("cloth_a").unwrap().is_baked(3));
        assert!(set.remove("rigid_a").is_ok());
        assert!(set.remove("rigid_a").is_err());
    }

    #[test]
    fn out_of_range_and_nan_frames_are_rejected() {
        let mut cache = PointCache::new(10, 20).unwrap();
        assert!(cache
            .record(PointCacheFrame::new(9, 0.0).with_series("x", vec![1.0]))
            .is_err());
        assert!(cache
            .record(PointCacheFrame::new(10, 0.0).with_series("x", vec![f32::NAN]))
            .is_err());
        assert!(PointCache::new(20, 10).is_err());
    }

    #[test]
    fn cloth_and_particle_snapshots_capture_state() {
        let cloth = ClothSim::new_grid(glam::Vec3::ZERO, 3, 2, 0.5);
        let frame = frame_from_cloth(7, 0.3, &cloth);
        assert_eq!(frame.series["cloth.grid"], vec![3.0, 2.0, cloth.ground_y]);
        assert_eq!(frame.series["cloth.positions"].len(), cloth.positions.len() * 3);
        assert_eq!(frame.series["cloth.pinned"].len(), cloth.pinned.len());

        let samples = vec![Particle3dSample {
            index: 0,
            world_pos: glam::Vec3::new(1.0, 2.0, 3.0),
            size: 0.25,
            color: [1.0, 1.0, 1.0, 1.0],
            age_norm: 0.5,
        }];
        let pframe = frame_from_particles(1, 0.1, &samples);
        assert_eq!(pframe.series["particles.positions"], vec![1.0, 2.0, 3.0]);
        assert_eq!(pframe.series["particles.meta"], vec![0.25, 0.5]);
    }
}
