
use crate::unified_scene::EvaluatedSceneFrame;
use render_gpu::mesh::MeshData;
use material::{BakedMaterialMaps, ToonOverride};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, RwLock};

const MAX_CACHED_FRAMES: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MeshDatablockKey {
    pub entity_id: String,
    pub geom_hash: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MaterialDatablockKey {
    pub entity_id: String,
    pub geom_hash: u64,
    pub mat_rev: u64,
    pub style_hash: u64,
}

#[derive(Debug, Clone)]
pub struct BakedMaterialDatablock {
    pub maps: BakedMaterialMaps,
    pub toon_override: Option<ToonOverride>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EvaluatedFrameKey {
    pub pose_rev: u64,
    pub time_us: i64,
    pub state_hash: u64,
}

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

#[derive(Debug, Default)]
pub struct DatablockStore {
    inner: RwLock<DatablockInner>,
}

impl DatablockStore {
    pub fn new() -> Self {
        Self::default()
    }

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
            guard
                .rest_meshes
                .retain(|k, _| k.entity_id != entity_id || k.geom_hash == geom_hash);
            guard.rest_meshes.insert(key, Arc::clone(&built));
        }
        (built, false)
    }

    pub fn get_material(&self, key: &MaterialDatablockKey) -> Option<Arc<BakedMaterialDatablock>> {
        self.inner
            .read()
            .ok()
            .and_then(|g| g.materials.get(key).map(Arc::clone))
    }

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

    pub fn invalidate_entity_materials(&self, entity_id: &str) {
        if let Ok(mut guard) = self.inner.write() {
            guard.materials.retain(|k, _| k.entity_id != entity_id);
        }
    }

    pub fn clear_materials(&self) {
        if let Ok(mut guard) = self.inner.write() {
            guard.materials.clear();
        }
    }

    pub fn get_frame(&self, key: &EvaluatedFrameKey) -> Option<Arc<EvaluatedSceneFrame>> {
        self.inner
            .read()
            .ok()
            .and_then(|g| g.frames.get(key).map(Arc::clone))
    }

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

    pub fn invalidate_frames(&self) {
        if let Ok(mut guard) = self.inner.write() {
            guard.frames.clear();
            guard.frame_order.clear();
        }
    }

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

        let (m3, hit3) = store.get_or_build_rest_mesh("head", 200, empty_mesh);
        assert!(!hit3);
        assert!(!Arc::ptr_eq(&m1, &m3));
        assert_eq!(store.summary().rest_mesh_entries, 1);
    }
}
