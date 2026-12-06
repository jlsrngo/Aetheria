//! Performance & Scalability (Part 13/19): bounded deterministic `OnceLock` cache
//! for parametric `MeshData` keyed by `hash_generator_spec` (`MAX_CACHE_ENTRIES = 256`).

use crate::mesh::MeshData;
use crate::parametric::domains::evaluate_generator;
use crate::parametric::generator::{
    GeneratorRegistry, ParametricGeneratorSpec, PARAMETRIC_ENGINE_VERSION,
};
use crate::parametric::scene_desc::hash_generator_spec;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

pub const MAX_CACHE_ENTRIES: usize = 256;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    pub entries: usize,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
}

#[derive(Default)]
struct BoundedMeshCache {
    map: BTreeMap<u64, Arc<MeshData>>,
    order: VecDeque<u64>,
    hits: u64,
    misses: u64,
    evictions: u64,
}

fn global_cache() -> &'static Mutex<BoundedMeshCache> {
    static CACHE: OnceLock<Mutex<BoundedMeshCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedMeshCache::default()))
}

fn mix_u64(acc: u64, val: u64) -> u64 {
    let mut h = acc ^ val;
    h = h.wrapping_mul(0x100000001b3);
    h ^ (h >> 33)
}

pub fn compute_cache_key(spec: &ParametricGeneratorSpec, registry: &GeneratorRegistry) -> u64 {
    let mut visited = BTreeSet::new();
    compute_key_rec(spec, registry, &mut visited)
}

fn compute_key_rec(
    spec: &ParametricGeneratorSpec,
    registry: &GeneratorRegistry,
    visited: &mut BTreeSet<String>,
) -> u64 {
    let mut h = mix_u64(hash_generator_spec(spec), PARAMETRIC_ENGINE_VERSION as u64);
    if !visited.insert(spec.id.clone()) {
        return h;
    }
    for child in &spec.children {
        if let Some(ref inline) = child.inline {
            h = mix_u64(h, compute_key_rec(inline, registry, visited));
        } else if let Some(ref rid) = child.ref_id {
            if let Some(target) = registry.get(rid) {
                h = mix_u64(h, compute_key_rec(target, registry, visited));
            }
        }
    }
    visited.remove(&spec.id);
    h
}

pub fn get_or_generate_mesh(
    spec: &ParametricGeneratorSpec,
    registry: &GeneratorRegistry,
) -> Result<(u64, Arc<MeshData>, bool), String> {
    let key = compute_cache_key(spec, registry);
    if let Ok(mut guard) = global_cache().lock() {
        if let Some(hit) = guard.map.get(&key).cloned() {
            guard.hits += 1;
            return Ok((key, hit, true));
        }
        guard.misses += 1;
    }
    let mesh = Arc::new(evaluate_generator(spec, registry)?);
    if let Ok(mut guard) = global_cache().lock() {
        if !guard.map.contains_key(&key) {
            if guard.order.len() >= MAX_CACHE_ENTRIES {
                if let Some(evict) = guard.order.pop_front() {
                    guard.map.remove(&evict);
                    guard.evictions += 1;
                }
            }
            guard.order.push_back(key);
            guard.map.insert(key, Arc::clone(&mesh));
        }
    }
    Ok((key, mesh, false))
}

pub fn invalidate_parametric_cache_key(key: u64) -> bool {
    if let Ok(mut guard) = global_cache().lock() {
        guard.order.retain(|&k| k != key);
        return guard.map.remove(&key).is_some();
    }
    false
}

pub fn parametric_cache_stats() -> CacheStats {
    if let Ok(guard) = global_cache().lock() {
        CacheStats {
            entries: guard.map.len(),
            hits: guard.hits,
            misses: guard.misses,
            evictions: guard.evictions,
        }
    } else {
        CacheStats::default()
    }
}

pub fn clear_parametric_cache() {
    if let Ok(mut guard) = global_cache().lock() {
        guard.map.clear();
        guard.order.clear();
        guard.hits = 0;
        guard.misses = 0;
        guard.evictions = 0;
    }
}
