//! Shared `Arc`-Backed Scene Datablock Store (`DatablockStore`) for [`crate::engine::unified_scene::UnifiedScene`].
//!
//! Provides content-addressed and revision-keyed shared buffers so Conditioning, Rigging,
//! Material Baking, Rendering, and Export avoid redundant `PolyMesh -> MeshData` conversions,
//! repeated texture bakes, and duplicate frame evaluations.

use crate::engine::unified_scene::EvaluatedSceneFrame;
use aetheria_render::mesh::MeshData;
use material_core::{BakedMaterialMaps, ToonOverride};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, RwLock};

const MAX_CACHED_FRAMES: usize = 32;

/// Content-addressed key for a canonical Y-up rest [`MeshData`] view.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MeshDatablockKey {
    pub entity_id: String,
    pub geom_hash: u64,
}

/// Content + revision key for a baked Material Core datablock.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MaterialDatablockKey {
    pub entity_id: String,
    pub geom_hash: u64,
    pub mat_rev: u64,
    pub style_hash: u64,
}

/// Shared baked material maps + toon override payload stored in [`DatablockStore`].
#[derive(Debug, Clone)]
pub struct BakedMaterialDatablock {
    pub maps: BakedMaterialMaps,
    pub toon_override: Option<ToonOverride>,
}

/// Self-validating key for a cached [`EvaluatedSceneFrame`] snapshot.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EvaluatedFrameKey {
    pub pose_rev: u64,
    pub time_us: i64,
    pub state_hash: u64,
}

/// Telemetry summary of currently resident shared datablocks.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DatablockStoreSummary {
    pub rest_mesh_entries: usize,
    pub material_entries: usize,
    pub evaluated_frame_entries: usize,
}

#[derive(Debug, Default)]
struct DatablockInner {
    rest_meshes: BTreeMap<MeshDatablockKey, Arc<MeshData>>,
    materials: BTreeMap<MaterialDatablockKey, Arc<BakedMaterialDatablock>>,
    frames: BTreeMap<EvaluatedFrameKey, Arc<EvaluatedSceneFrame>>,
    frame_order: VecDeque<EvaluatedFrameKey>,
}

/// Thread-safe (`Send + Sync`) shared datablock registry owned by [`crate::engine::unified_scene::UnifiedScene`].
#[derive(Debug, Default)]
pub struct DatablockStore {
    inner: RwLock<DatablockInner>,
}

impl DatablockStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a shared canonical Y-up rest [`MeshData`] view for `(entity_id, geom_hash)`,
    /// building and caching it on miss. Returns `(mesh, was_cache_hit)`.
    pub fn get_or_build_rest_mesh(
        &self,
        entity_id: &str,
        geom_hash: u64,
        build: impl FnOnce() -> MeshData,
    ) -> (Arc<MeshData>, bool) {
        let key = MeshDatablockKey {
            entity_id: entity_id.to_string(),
            geom_hash,
        };
        if let Ok(guard) = self.inner.read() {
            if let Some(existing) = guard.rest_meshes.get(&key) {
                return (Arc::clone(existing), true);
            }
        }
        let built = Arc::new(build());
        if let Ok(mut guard) = self.inner.write() {
            // Keep only the latest hash per entity_id to bound memory across edits.
            guard
                .rest_meshes
                .retain(|k, _| k.entity_id != entity_id || k.geom_hash == geom_hash);
            guard.rest_meshes.insert(key, Arc::clone(&built));
        }
        (built, false)
    }

    /// Looks up a shared baked material datablock by exact `(entity_id, geom_hash, mat_rev, style_hash)`.
    pub fn get_material(&self, key: &MaterialDatablockKey) -> Option<Arc<BakedMaterialDatablock>> {
        self.inner
            .read()
            .ok()
            .and_then(|g| g.materials.get(key).map(Arc::clone))
    }

    /// Inserts a shared baked material datablock, evicting older entries for the same `entity_id`.
    pub fn insert_material(
        &self,
        key: MaterialDatablockKey,
        block: Arc<BakedMaterialDatablock>,
    ) {
        if let Ok(mut guard) = self.inner.write() {
            let eid = key.entity_id.clone();
            guard
                .materials
                .retain(|k, _| k.entity_id != eid || k == &key);
            guard.materials.insert(key, block);
        }
    }

    /// Evicts cached materials for a single entity (e.g., after a single-part material override).
    pub fn invalidate_entity_materials(&self, entity_id: &str) {
        if let Ok(mut guard) = self.inner.write() {
            guard.materials.retain(|k, _| k.entity_id != entity_id);
        }
    }

    /// Clears all cached baked materials (e.g., when a new Material Core document replaces the graph).
    pub fn clear_materials(&self) {
        if let Ok(mut guard) = self.inner.write() {
            guard.materials.clear();
        }
    }

    /// Looks up a cached evaluated scene frame by `(pose_rev, time_us, state_hash)`.
    pub fn get_frame(&self, key: &EvaluatedFrameKey) -> Option<Arc<EvaluatedSceneFrame>> {
        self.inner
            .read()
            .ok()
            .and_then(|g| g.frames.get(key).map(Arc::clone))
    }

    /// Inserts an evaluated frame into the bounded ring cache (`MAX_CACHED_FRAMES`).
    pub fn insert_frame(&self, key: EvaluatedFrameKey, frame: Arc<EvaluatedSceneFrame>) {
        if let Ok(mut guard) = self.inner.write() {
            if !guard.frames.contains_key(&key) {
                guard.frame_order.push_back(key.clone());
                while guard.frame_order.len() > MAX_CACHED_FRAMES {
                    if let Some(evicted) = guard.frame_order.pop_front() {
                        guard.frames.remove(&evicted);
                    }
                }
            }
            guard.frames.insert(key, frame);
        }
    }

    /// Invalidates all cached evaluated frames (called when pose, geometry, or rig changes).
    pub fn invalidate_frames(&self) {
        if let Ok(mut guard) = self.inner.write() {
            guard.frames.clear();
            guard.frame_order.clear();
        }
    }

    /// Returns counts of resident datablocks for diagnostics and testing.
    pub fn summary(&self) -> DatablockStoreSummary {
        self.inner
            .read()
            .map(|g| DatablockStoreSummary {
                rest_mesh_entries: g.rest_meshes.len(),
                material_entries: g.materials.len(),
                evaluated_frame_entries: g.frames.len(),
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_mesh() -> MeshData {
        MeshData {
            vertices: Vec::new(),
            indices: Vec::new(),
        }
    }

    #[test]
    fn rest_mesh_datablock_caches_by_content_hash_and_evicts_old_hash() {
        let store = DatablockStore::new();
        let (m1, hit1) = store.get_or_build_rest_mesh("head", 100, empty_mesh);
        assert!(!hit1);
        let (m2, hit2) = store.get_or_build_rest_mesh("head", 100, empty_mesh);
        assert!(hit2);
        assert!(Arc::ptr_eq(&m1, &m2));

        // New hash replaces old entry for "head" without leaking stale entries.
        let (m3, hit3) = store.get_or_build_rest_mesh("head", 200, empty_mesh);
        assert!(!hit3);
        assert!(!Arc::ptr_eq(&m1, &m3));
        assert_eq!(store.summary().rest_mesh_entries, 1);
    }
}
