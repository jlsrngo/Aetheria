//! VSE preview frame cache + background prefetch
//! (`scene_core::sequencer::cache`, K-CMP14.2).
//!
//! Five-tier LRU cache (hottest tier first). `put` inserts into
//! tier 1; overflow demotes the least-recently-used entry to the
//! next tier, cascading down, and tier 5 overflow evicts. `get`
//! promotes a hit back to tier 1. This mirrors Blender's tiered
//! sequencer/preview caching at the data-structure level; the
//! tiers are CPU-memory only in v1 (GPU residency is deferred).
//!
//! Prefetch evaluates timeline frames on a background thread into
//! a shared cache so scrubbing/playback hits warm entries.

use crate::compositor::{DagEvalBackend, FloatImage};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Cache key: a namespace (`"__stack__"` for whole-stack frames,
/// or a strip id), a frame number, and a variant discriminant
/// (proxy percentage for stack frames; 0 otherwise).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub scope: String,
    pub frame: i32,
    pub variant: u8,
}

impl CacheKey {
    pub fn new(scope: impl Into<String>, frame: i32, variant: u8) -> Self {
        Self {
            scope: scope.into(),
            frame,
            variant,
        }
    }

    /// Key for a whole-stack evaluated frame at the stack's proxy scale.
    pub fn stack_frame(frame: i32, proxy_percent: u8) -> Self {
        Self {
            scope: "__stack__".to_string(),
            frame,
            variant: proxy_percent,
        }
    }
}

/// Five-tier LRU preview cache (K-CMP14.2).
#[derive(Debug, Clone)]
pub struct PreviewCache {
    levels: Vec<Vec<(CacheKey, FloatImage)>>,
    capacities: [usize; 5],
    hits: u64,
    misses: u64,
}

impl Default for PreviewCache {
    fn default() -> Self {
        Self {
            levels: vec![Vec::new(); 5],
            capacities: [16, 32, 64, 128, 256],
            hits: 0,
            misses: 0,
        }
    }
}

impl PreviewCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Cache with explicit per-tier capacities (all must be > 0).
    pub fn with_capacities(capacities: [usize; 5]) -> Result<Self, String> {
        if capacities.iter().any(|&c| c == 0) {
            return Err(format!(
                "[CHECK] cache tier capacities must all be > 0 (got {capacities:?})"
            ));
        }
        Ok(Self {
            levels: vec![Vec::new(); 5],
            capacities,
            hits: 0,
            misses: 0,
        })
    }

    fn remove_anywhere(&mut self, key: &CacheKey) -> Option<FloatImage> {
        for level in self.levels.iter_mut() {
            if let Some(pos) = level.iter().position(|(k, _)| k == key) {
                return Some(level.remove(pos).1);
            }
        }
        None
    }

    fn insert_cascade(&mut self, level: usize, key: CacheKey, value: FloatImage) {
        if level >= 5 {
            return;
        }
        self.levels[level].insert(0, (key, value));
        while self.levels[level].len() > self.capacities[level] {
            let evicted = self.levels[level].pop().expect("level was over capacity");
            if level + 1 < 5 {
                self.insert_cascade(level + 1, evicted.0, evicted.1);
            }
        }
    }

    /// Lookup with promotion to tier 1 on hit (K-CMP14.2).
    pub fn get(&mut self, key: &CacheKey) -> Option<FloatImage> {
        match self.remove_anywhere(key) {
            Some(value) => {
                self.hits += 1;
                let cloned = value.clone();
                self.insert_cascade(0, key.clone(), value);
                Some(cloned)
            }
            None => {
                self.misses += 1;
                None
            }
        }
    }

    /// Insert or replace an entry (starts at tier 1, cascades down).
    pub fn put(&mut self, key: CacheKey, value: FloatImage) {
        self.remove_anywhere(&key);
        self.insert_cascade(0, key, value);
    }

    pub fn contains(&self, key: &CacheKey) -> bool {
        self.levels.iter().any(|l| l.iter().any(|(k, _)| k == key))
    }

    /// Total live entries across all tiers.
    pub fn len(&self) -> usize {
        self.levels.iter().map(|l| l.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Per-tier entry counts (tier 1 = hottest).
    pub fn level_sizes(&self) -> [usize; 5] {
        [
            self.levels[0].len(),
            self.levels[1].len(),
            self.levels[2].len(),
            self.levels[3].len(),
            self.levels[4].len(),
        ]
    }

    /// `(hits, misses)` counters.
    pub fn stats(&self) -> (u64, u64) {
        (self.hits, self.misses)
    }

    pub fn clear(&mut self) {
        for level in &mut self.levels {
            level.clear();
        }
    }
}

impl PartialEq for PreviewCache {
    fn eq(&self, other: &Self) -> bool {
        self.capacities == other.capacities
            && self.level_sizes() == other.level_sizes()
            && self.hits == other.hits
            && self.misses == other.misses
    }
}

/// Thread-shared preview cache used by evaluation + prefetch.
pub type SharedCache = Arc<Mutex<PreviewCache>>;

pub fn shared_cache() -> SharedCache {
    Arc::new(Mutex::new(PreviewCache::new()))
}

fn proxy_percent(scale: super::proxy::ProxyScale) -> u8 {
    match scale {
        super::proxy::ProxyScale::P25 => 25,
        super::proxy::ProxyScale::P50 => 50,
        super::proxy::ProxyScale::P75 => 75,
        super::proxy::ProxyScale::Full => 100,
    }
}

/// Evaluates one stack frame through the shared cache (K-CMP14.2):
/// cache hit returns the stored frame; miss computes via
/// `StripStack::evaluate_frame` and stores it.
pub fn evaluate_frame_cached(
    stack: &super::strips::StripStack,
    frame: i32,
    sources: &BTreeMap<String, FloatImage>,
    backend: DagEvalBackend,
    cache: &SharedCache,
) -> Result<FloatImage, String> {
    let key = CacheKey::stack_frame(frame, proxy_percent(stack.proxy_scale));
    if let Ok(mut guard) = cache.lock() {
        if let Some(hit) = guard.get(&key) {
            return Ok(hit);
        }
    }
    let computed = stack.evaluate_frame(frame, sources, backend)?;
    if let Ok(mut guard) = cache.lock() {
        guard.put(key, computed.clone());
    }
    Ok(computed)
}

/// Spawns a background prefetcher (K-CMP14.2): evaluates `frames`
/// in order on a worker thread into `cache`, returning the number
/// of frames successfully cached. The caller joins via the
/// returned handle (deterministic completion, no sleeps).
pub fn spawn_prefetch(
    stack: super::strips::StripStack,
    sources: BTreeMap<String, FloatImage>,
    backend: DagEvalBackend,
    cache: SharedCache,
    frames: Vec<i32>,
) -> std::thread::JoinHandle<usize> {
    std::thread::spawn(move || {
        let mut done = 0usize;
        for frame in frames {
            if evaluate_frame_cached(&stack, frame, &sources, backend, &cache).is_ok() {
                done += 1;
            }
        }
        done
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sequencer::strips::{Strip, StripKind, StripStack};

    fn solid(v: f32) -> FloatImage {
        FloatImage {
            width: 1,
            height: 1,
            data: vec![v, v, v, 1.0],
        }
    }

    #[test]
    fn five_tier_lru_cascade_promote_evict() {
        let mut cache = PreviewCache::with_capacities([2, 2, 2, 2, 2]).unwrap();
        let key = |n: i32| CacheKey::new("s", n, 0);
        cache.put(key(1), solid(0.1));
        cache.put(key(2), solid(0.2));
        cache.put(key(3), solid(0.3));
        // Tier1 full (2), key(1) demoted to tier2.
        assert_eq!(cache.level_sizes(), [2, 1, 0, 0, 0]);
        assert!(cache.contains(&key(1)));
        // Hit promotes key(1) to tier1; key(2) demotes to tier2.
        let v = cache.get(&key(1)).unwrap();
        assert!((v.data[0] - 0.1).abs() < 1e-6);
        assert_eq!(cache.stats(), (1, 0));
        assert_eq!(cache.level_sizes(), [2, 1, 0, 0, 0]);
        // Miss counted.
        assert!(cache.get(&key(99)).is_none());
        assert_eq!(cache.stats(), (1, 1));
        // Replace keeps length stable.
        cache.put(key(1), solid(0.9));
        assert_eq!(cache.len(), 3);
        // Overflow evicts beyond total capacity 10.
        for n in 10..20 {
            cache.put(key(n), solid(n as f32));
        }
        assert_eq!(cache.len(), 10);
        assert!(!cache.contains(&key(1)), "oldest evicted");
        assert!(cache.contains(&key(19)));
        // Zero capacity rejected.
        assert!(PreviewCache::with_capacities([0, 1, 1, 1, 1]).is_err());
    }

    #[test]
    fn evaluate_cached_and_prefetch_thread() {
        let mut stack = StripStack::new();
        stack
            .add_strip(Strip::new("s", "S", StripKind::Image, 1, 0, 9))
            .unwrap();
        let mut sources = BTreeMap::new();
        sources.insert("s".to_string(), solid(0.5));
        let cache = shared_cache();
        let first = evaluate_frame_cached(&stack, 5, &sources, DagEvalBackend::Cpu, &cache).unwrap();
        let second = evaluate_frame_cached(&stack, 5, &sources, DagEvalBackend::Cpu, &cache).unwrap();
        assert_eq!(first.data, second.data);
        {
            let guard = cache.lock().unwrap();
            assert_eq!(guard.stats(), (1, 1), "second call is a hit");
        }
        // Background prefetch of frames 0..3, joined deterministically.
        let handle = spawn_prefetch(
            stack.clone(),
            sources.clone(),
            DagEvalBackend::Cpu,
            cache.clone(),
            vec![0, 1, 2],
        );
        assert_eq!(handle.join().unwrap(), 3);
        let guard = cache.lock().unwrap();
        for f in [0, 1, 2, 5] {
            assert!(guard.contains(&CacheKey::stack_frame(f, 100)), "frame {f} cached");
        }
    }
}
