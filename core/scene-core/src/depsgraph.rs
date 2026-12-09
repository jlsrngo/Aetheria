//! Incremental Scene Dependency Graph (`SceneDepsgraph`) for [`crate::unified_scene::UnifiedScene`].
//!
//! Tracks per-entity and scene-level revisions plus dirty flags across the 6-engine pipeline:
//! - **Geometry (`geom_rev` + deterministic `geometry::core::verify::mesh_deterministic_hash`)**: editing 1 `part_id`
//!   invalidates UV, Rig, Material, and Pose ONLY for that entity — untouched parts remain clean.
//! - **Material / Style (`mat_rev`, `style_rev`)**: editing materials or `StylePack` invalidates
//!   material baking without touching Geometry, UV, Rig, or Pose.
//! - **Rig (`rig_rev`)**: changing skeleton/bindings invalidates Rig + Pose without touching
//!   Geometry, UV, or baked Materials.
//! - **Pose / Motion / Physics (`pose_rev`)**: changing keyframes, motion timeline, Jolt, or XPBD
//!   invalidates ONLY Pose/Skinning evaluation without touching Geometry, UV, Rig, or Materials.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// Scene-wide monotonically increasing revision counters per evaluation stage.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SceneRevisions {
    pub geom_rev: u64,
    pub uv_rev: u64,
    pub rig_rev: u64,
    pub mat_rev: u64,
    pub style_rev: u64,
    pub pose_rev: u64,
}

/// Per-entity dependency state and dirty flags tracked by [`SceneDepsgraph`].
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EntityDirtyFlags {
    pub geometry_hash: u64,
    pub geom_rev: u64,
    pub uv_rev: u64,
    pub rig_rev: u64,
    pub mat_rev: u64,
    pub uv_dirty: bool,
    pub rig_dirty: bool,
    pub material_dirty: bool,
}

/// Lock-free hit/miss telemetry snapshot proving incremental evaluation skips unchanged stages.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DepsgraphStatsSnapshot {
    pub uv_hits: u64,
    pub uv_misses: u64,
    pub material_bake_hits: u64,
    pub material_bake_misses: u64,
    pub pose_eval_hits: u64,
    pub pose_eval_misses: u64,
    pub mesh_view_hits: u64,
    pub mesh_view_misses: u64,
}

#[derive(Debug, Default)]
struct AtomicDepsgraphStats {
    uv_hits: AtomicU64,
    uv_misses: AtomicU64,
    material_bake_hits: AtomicU64,
    material_bake_misses: AtomicU64,
    pose_eval_hits: AtomicU64,
    pose_eval_misses: AtomicU64,
    mesh_view_hits: AtomicU64,
    mesh_view_misses: AtomicU64,
}

impl AtomicDepsgraphStats {
    fn snapshot(&self) -> DepsgraphStatsSnapshot {
        DepsgraphStatsSnapshot {
            uv_hits: self.uv_hits.load(Ordering::Relaxed),
            uv_misses: self.uv_misses.load(Ordering::Relaxed),
            material_bake_hits: self.material_bake_hits.load(Ordering::Relaxed),
            material_bake_misses: self.material_bake_misses.load(Ordering::Relaxed),
            pose_eval_hits: self.pose_eval_hits.load(Ordering::Relaxed),
            pose_eval_misses: self.pose_eval_misses.load(Ordering::Relaxed),
            mesh_view_hits: self.mesh_view_hits.load(Ordering::Relaxed),
            mesh_view_misses: self.mesh_view_misses.load(Ordering::Relaxed),
        }
    }

    fn reset(&self) {
        self.uv_hits.store(0, Ordering::Relaxed);
        self.uv_misses.store(0, Ordering::Relaxed);
        self.material_bake_hits.store(0, Ordering::Relaxed);
        self.material_bake_misses.store(0, Ordering::Relaxed);
        self.pose_eval_hits.store(0, Ordering::Relaxed);
        self.pose_eval_misses.store(0, Ordering::Relaxed);
        self.mesh_view_hits.store(0, Ordering::Relaxed);
        self.mesh_view_misses.store(0, Ordering::Relaxed);
    }
}

/// Incremental dependency graph owned by [`crate::unified_scene::UnifiedScene`].
#[derive(Debug, Default)]
pub struct SceneDepsgraph {
    revisions: SceneRevisions,
    entities: BTreeMap<String, EntityDirtyFlags>,
    stats: AtomicDepsgraphStats,
}

impl SceneDepsgraph {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an initial entity with its deterministic Forma geometry hash and UV state.
    pub fn register_entity(&mut self, entity_id: &str, geom_hash: u64, has_uvs: bool) {
        self.revisions.geom_rev = self.revisions.geom_rev.max(1);
        let flags = EntityDirtyFlags {
            geometry_hash: geom_hash,
            geom_rev: self.revisions.geom_rev,
            uv_rev: if has_uvs { 1 } else { 0 },
            rig_rev: 0,
            mat_rev: 0,
            uv_dirty: !has_uvs,
            rig_dirty: true,
            material_dirty: true,
        };
        self.entities.insert(entity_id.to_string(), flags);
    }

    /// Marks ONLY `entity_id` dirty after a geometry edit (`new_geom_hash`).
    /// Returns `true` if geometry actually changed (or entity was newly registered).
    pub fn mark_part_geometry_dirty(&mut self, entity_id: &str, new_geom_hash: u64) -> bool {
        if let Some(ent) = self.entities.get(entity_id) {
            if ent.geometry_hash == new_geom_hash && !ent.uv_dirty && !ent.material_dirty {
                return false;
            }
        }
        self.revisions.geom_rev += 1;
        self.revisions.pose_rev += 1;
        let geom_rev = self.revisions.geom_rev;
        let entry = self.entities.entry(entity_id.to_string()).or_default();
        entry.geometry_hash = new_geom_hash;
        entry.geom_rev = geom_rev;
        entry.uv_dirty = true;
        entry.rig_dirty = true;
        entry.material_dirty = true;
        true
    }

    /// Records that UV unwrap/pack completed cleanly for `entity_id`.
    /// When `uvs_changed` is true, marks ONLY this entity's material dirty so textures rebake onto new UVs.
    pub fn mark_part_uv_clean(
        &mut self,
        entity_id: &str,
        new_geom_hash: u64,
        uvs_changed: bool,
    ) {
        if uvs_changed {
            self.revisions.uv_rev += 1;
        }
        let uv_rev = self.revisions.uv_rev.max(1);
        let entry = self.entities.entry(entity_id.to_string()).or_default();
        entry.geometry_hash = new_geom_hash;
        entry.uv_rev = uv_rev;
        entry.uv_dirty = false;
        if uvs_changed {
            entry.material_dirty = true;
        }
    }

    /// Marks Rig/Skeleton dirty without invalidating Geometry, UVs, or baked Materials.
    pub fn mark_rig_dirty(&mut self) {
        self.revisions.rig_rev += 1;
        self.revisions.pose_rev += 1;
        for ent in self.entities.values_mut() {
            ent.rig_dirty = true;
        }
    }

    /// Marks a single entity's rig binding clean at the current `rig_rev`.
    pub fn mark_part_rig_clean(&mut self, entity_id: &str) {
        let rig_rev = self.revisions.rig_rev.max(1);
        if let Some(ent) = self.entities.get_mut(entity_id) {
            ent.rig_rev = rig_rev;
            ent.rig_dirty = false;
        }
    }

    /// Marks all entities' rig bindings clean at the current `rig_rev`.
    pub fn mark_all_rig_clean(&mut self) {
        let rig_rev = self.revisions.rig_rev.max(1);
        for ent in self.entities.values_mut() {
            ent.rig_rev = rig_rev;
            ent.rig_dirty = false;
        }
    }

    /// Marks Material System dirty for all entities without touching Geometry, UV, Rig, or Pose.
    pub fn mark_material_dirty(&mut self) {
        self.revisions.mat_rev += 1;
        for ent in self.entities.values_mut() {
            ent.material_dirty = true;
        }
    }

    /// Marks ONLY a single entity's material dirty without touching other entities or Geometry/Rig/Pose.
    pub fn mark_part_material_dirty(&mut self, entity_id: &str) {
        self.revisions.mat_rev += 1;
        let entry = self.entities.entry(entity_id.to_string()).or_default();
        entry.material_dirty = true;
    }

    /// Records a StylePack update; only invalidates baked materials when `affects_baked_textures` is true.
    pub fn mark_style_dirty(&mut self, affects_baked_textures: bool) {
        self.revisions.style_rev += 1;
        if affects_baked_textures {
            self.mark_material_dirty();
        }
    }

    /// Marks a single entity's baked material clean at `(current_geom_hash, revisions.mat_rev)`.
    pub fn mark_part_material_clean(&mut self, entity_id: &str, geom_hash: u64) {
        let mat_rev = self.revisions.mat_rev;
        let entry = self.entities.entry(entity_id.to_string()).or_default();
        entry.geometry_hash = geom_hash;
        entry.mat_rev = mat_rev;
        entry.material_dirty = false;
    }

    /// Marks Pose/Motion/Physics dirty without touching Geometry, UV, Rig bindings, or Materials.
    pub fn mark_pose_dirty(&mut self) {
        self.revisions.pose_rev += 1;
    }

    /// Returns true if `entity_id` needs UV verification/unwrap (dirty flag or content hash changed).
    pub fn needs_uv_unwrap(&self, entity_id: &str, current_geom_hash: u64) -> bool {
        match self.entities.get(entity_id) {
            Some(ent) => ent.uv_dirty || ent.geometry_hash != current_geom_hash,
            None => true,
        }
    }

    /// Returns true if `entity_id` needs Material Core re-baking (dirty flag, `mat_rev`, or `geom_hash` changed).
    pub fn needs_material_bake(&self, entity_id: &str, current_geom_hash: u64) -> bool {
        match self.entities.get(entity_id) {
            Some(ent) => {
                ent.material_dirty
                    || ent.geometry_hash != current_geom_hash
                    || ent.mat_rev != self.revisions.mat_rev
            }
            None => true,
        }
    }

    pub fn revisions(&self) -> SceneRevisions {
        self.revisions.clone()
    }

    pub fn entity_flags(&self, entity_id: &str) -> Option<&EntityDirtyFlags> {
        self.entities.get(entity_id)
    }

    pub fn dirty_material_entities(&self) -> Vec<String> {
        self.entities
            .iter()
            .filter_map(|(id, f)| f.material_dirty.then_some(id.clone()))
            .collect()
    }

    pub fn stats(&self) -> DepsgraphStatsSnapshot {
        self.stats.snapshot()
    }

    pub fn reset_stats(&self) {
        self.stats.reset();
    }

    pub fn record_uv_hit(&self) {
        self.stats.uv_hits.fetch_add(1, Ordering::Relaxed);
    }
    pub fn record_uv_miss(&self) {
        self.stats.uv_misses.fetch_add(1, Ordering::Relaxed);
    }
    pub fn record_material_hit(&self) {
        self.stats
            .material_bake_hits
            .fetch_add(1, Ordering::Relaxed);
    }
    pub fn record_material_miss(&self) {
        self.stats
            .material_bake_misses
            .fetch_add(1, Ordering::Relaxed);
    }
    pub fn record_pose_hit(&self) {
        self.stats.pose_eval_hits.fetch_add(1, Ordering::Relaxed);
    }
    pub fn record_pose_miss(&self) {
        self.stats.pose_eval_misses.fetch_add(1, Ordering::Relaxed);
    }
    pub fn record_mesh_view_hit(&self) {
        self.stats.mesh_view_hits.fetch_add(1, Ordering::Relaxed);
    }
    pub fn record_mesh_view_miss(&self) {
        self.stats.mesh_view_misses.fetch_add(1, Ordering::Relaxed);
    }
}

/// Deterministic 64-bit FNV-1a hasher helper for self-validating depsgraph/datablock keys.
pub struct DeterministicHasher {
    state: u64,
}

impl Default for DeterministicHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl DeterministicHasher {
    pub fn new() -> Self {
        Self {
            state: 0xcbf29ce484222325,
        }
    }

    pub fn write_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.state ^= b as u64;
            self.state = self.state.wrapping_mul(0x100000001b3);
        }
    }

    pub fn write_u64(&mut self, v: u64) {
        self.write_bytes(&v.to_le_bytes());
    }

    pub fn write_f32(&mut self, v: f32) {
        let norm = if v == 0.0 { 0.0f32 } else { v };
        self.write_bytes(&norm.to_bits().to_le_bytes());
    }

    pub fn write_str(&mut self, s: &str) {
        self.write_u64(s.len() as u64);
        self.write_bytes(s.as_bytes());
    }

    pub fn finish(&self) -> u64 {
        self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_edit_invalidates_only_target_entity_not_siblings() {
        let mut dg = SceneDepsgraph::new();
        dg.register_entity("head", 111, true);
        dg.register_entity("torso", 222, true);
        dg.mark_part_material_clean("head", 111);
        dg.mark_part_material_clean("torso", 222);
        dg.mark_all_rig_clean();

        assert!(!dg.needs_material_bake("head", 111));
        assert!(!dg.needs_material_bake("torso", 222));

        let changed = dg.mark_part_geometry_dirty("head", 999);
        assert!(changed);
        assert!(dg.needs_uv_unwrap("head", 999));
        assert!(dg.needs_material_bake("head", 999));
        assert!(dg.entity_flags("head").unwrap().rig_dirty);

        // Sibling entity "torso" remains completely clean across UV, Rig, and Material.
        assert!(!dg.needs_uv_unwrap("torso", 222));
        assert!(!dg.needs_material_bake("torso", 222));
        assert!(!dg.entity_flags("torso").unwrap().rig_dirty);
    }

    #[test]
    fn pose_and_material_edits_do_not_invalidate_upstream_stages() {
        let mut dg = SceneDepsgraph::new();
        dg.register_entity("body", 42, true);
        dg.mark_all_rig_clean();
        dg.mark_part_material_clean("body", 42);
        let r0 = dg.revisions();

        // Pose edit bumps ONLY pose_rev.
        dg.mark_pose_dirty();
        let r1 = dg.revisions();
        assert_eq!(r1.geom_rev, r0.geom_rev);
        assert_eq!(r1.uv_rev, r0.uv_rev);
        assert_eq!(r1.rig_rev, r0.rig_rev);
        assert_eq!(r1.mat_rev, r0.mat_rev);
        assert_eq!(r1.pose_rev, r0.pose_rev + 1);
        assert!(!dg.needs_material_bake("body", 42));
        assert!(!dg.needs_uv_unwrap("body", 42));

        // Material edit bumps ONLY mat_rev; geometry, UV, rig, and pose stay intact.
        dg.mark_material_dirty();
        let r2 = dg.revisions();
        assert_eq!(r2.geom_rev, r1.geom_rev);
        assert_eq!(r2.uv_rev, r1.uv_rev);
        assert_eq!(r2.rig_rev, r1.rig_rev);
        assert_eq!(r2.pose_rev, r1.pose_rev);
        assert_eq!(r2.mat_rev, r1.mat_rev + 1);
        assert!(dg.needs_material_bake("body", 42));
        assert!(!dg.needs_uv_unwrap("body", 42));
        assert!(!dg.entity_flags("body").unwrap().rig_dirty);
    }
}
