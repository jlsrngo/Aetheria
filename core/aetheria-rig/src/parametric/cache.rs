//! Performance & Scalability (Part 13/19): bounded deterministic `OnceLock` cache
//! for parametric `MeshData` keyed by `hash_generator_spec` (`MAX_CACHE_ENTRIES = 256`).

use crate::mesh::MeshData;
use crate::parametric::domains::evaluate_generator;
use crate::parametric::generator::{GeneratorRegistry, ParametricGeneratorSpec};
use crate::parametric::scene_desc::hash_generator_spec;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

pub const MAX_CACHE_ENTRIES: usize = 256;

#[derive(Default)]
struct BoundedMeshCache {
    map: BTreeMap<u64, Arc<MeshData>>,
    order: VecDeque<u64>,
}

fn global_cache() -> &'static Mutex<BoundedMeshCache> {
    static CACHE: OnceLock<Mutex<BoundedMeshCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedMeshCache::default()))
}

pub fn get_or_generate_mesh(
    spec: &ParametricGeneratorSpec,
    registry: &GeneratorRegistry,
) -> Result<(u64, Arc<MeshData>, bool), String> {
    let key = hash_generator_spec(spec);
    if let Ok(guard) = global_cache().lock() {
        if let Some(hit) = guard.map.get(&key) {
            return Ok((key, Arc::clone(hit), true));
        }
    }
    let mesh = Arc::new(evaluate_generator(spec, registry)?);
    if let Ok(mut guard) = global_cache().lock() {
        if !guard.map.contains_key(&key) {
            if guard.order.len() >= MAX_CACHE_ENTRIES {
                if let Some(evict) = guard.order.pop_front() {
                    guard.map.remove(&evict);
                }
            }
            guard.order.push_back(key);
            guard.map.insert(key, Arc::clone(&mesh));
        }
    }
    Ok((key, mesh, false))
}

pub fn clear_parametric_cache() {
    if let Ok(mut guard) = global_cache().lock() {
        guard.map.clear();
        guard.order.clear();
    }
}
