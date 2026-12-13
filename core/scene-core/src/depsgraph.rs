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

// ---------------------------------------------------------------------------
// K-WF6: true dependency DAG (nodes/components, builder pipelines,
// cycle detection, dirty propagation, parallel batches, CoW).
// ---------------------------------------------------------------------------

/// Depsgraph component kinds (K-WF6, Blender DEG components subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DepsComponent {
    Id,
    Time,
    Transform,
    Geometry,
    RigPose,
    Shading,
    Parameters,
    Sequencer,
    Compositor,
    Volume,
}

impl DepsComponent {
    /// Deterministic tie-break rank for ready-set ordering.
    pub fn rank(&self) -> u8 {
        match self {
            DepsComponent::Id => 0,
            DepsComponent::Time => 1,
            DepsComponent::Transform => 2,
            DepsComponent::RigPose => 3,
            DepsComponent::Geometry => 4,
            DepsComponent::Parameters => 5,
            DepsComponent::Shading => 6,
            DepsComponent::Volume => 7,
            DepsComponent::Sequencer => 8,
            DepsComponent::Compositor => 9,
        }
    }
}

/// One depsgraph node (K-WF6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DepsNode {
    pub id: String,
    pub component: DepsComponent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_id: Option<String>,
}

impl DepsNode {
    pub fn new(id: impl Into<String>, component: DepsComponent) -> Self {
        Self {
            id: id.into(),
            component,
            entity_id: None,
        }
    }

    pub fn entity(id: impl Into<String>, component: DepsComponent, entity_id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            component,
            entity_id: Some(entity_id.into()),
        }
    }
}

/// Directed relation `from` must evaluate before `to` (K-WF6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DepsRelation {
    pub from: String,
    pub to: String,
}

/// Builder pipeline selector (K-WF6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildPipeline {
    AllObjects,
    Collection,
    ViewLayer,
    Compositor,
    Render,
}

/// True dependency DAG over scene components (K-WF6).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DepsGraph {
    pub nodes: BTreeMap<String, DepsNode>,
    pub relations: Vec<DepsRelation>,
}

impl DepsGraph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_node(&mut self, node: DepsNode) -> Result<(), String> {
        if node.id.trim().is_empty() {
            return Err("[CHECK] depsgraph node id must not be empty".into());
        }
        if self.nodes.contains_key(&node.id) {
            return Err(format!("[CHECK] duplicate depsgraph node '{}'", node.id));
        }
        self.nodes.insert(node.id.clone(), node);
        Ok(())
    }

    pub fn add_relation(&mut self, from: &str, to: &str) -> Result<(), String> {
        if from == to {
            return Err(format!("[CHECK] depsgraph self relation on '{from}'"));
        }
        if !self.nodes.contains_key(from) || !self.nodes.contains_key(to) {
            return Err(format!("[CHECK] depsgraph relation '{from}'->'{to}' references unknown node"));
        }
        if self.relations.iter().any(|r| r.from == from && r.to == to) {
            return Ok(());
        }
        self.relations.push(DepsRelation {
            from: from.to_string(),
            to: to.to_string(),
        });
        Ok(())
    }

    fn successors(&self) -> BTreeMap<String, Vec<String>> {
        let mut out: BTreeMap<String, Vec<String>> = self.nodes.keys().map(|k| (k.clone(), Vec::new())).collect();
        for r in &self.relations {
            if let Some(v) = out.get_mut(&r.from) {
                v.push(r.to.clone());
            }
        }
        out
    }

    fn predecessors(&self) -> BTreeMap<String, Vec<String>> {
        let mut out: BTreeMap<String, Vec<String>> = self.nodes.keys().map(|k| (k.clone(), Vec::new())).collect();
        for r in &self.relations {
            if let Some(v) = out.get_mut(&r.to) {
                v.push(r.from.clone());
            }
        }
        out
    }

    /// Kahn topological order (deterministic: ready set ordered by
    /// component rank then id). Cycles are `[CHECK]` errors naming
    /// the stuck nodes — never a hang.
    pub fn evaluation_order(&self) -> Result<Vec<String>, String> {
        let succ = self.successors();
        let pred = self.predecessors();
        let mut indeg: BTreeMap<String, usize> =
            pred.iter().map(|(k, v)| (k.clone(), v.len())).collect();
        let ready: std::collections::BTreeSet<(u8, String)> = self
            .nodes
            .values()
            .filter(|n| indeg[&n.id] == 0)
            .map(|n| (n.component.rank(), n.id.clone()))
            .collect();
        let mut ready: std::collections::BTreeSet<(u8, String)> = ready;
        let mut order = Vec::new();
        while let Some((_, id)) = ready.iter().next().cloned() {
            ready.remove(&(self.nodes[&id].component.rank(), id.clone()));
            order.push(id.clone());
            for s in &succ[&id] {
                let d = indeg.get_mut(s).expect("node present");
                *d -= 1;
                if *d == 0 {
                    ready.insert((self.nodes[s].component.rank(), s.clone()));
                }
            }
        }
        if order.len() != self.nodes.len() {
            let mut stuck: Vec<&String> = indeg
                .iter()
                .filter(|(_, d)| **d > 0)
                .map(|(k, _)| k)
                .collect();
            stuck.sort();
            return Err(format!(
                "[CHECK] depsgraph cycle involving {} node(s): {}",
                stuck.len(),
                stuck.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
            ));
        }
        Ok(order)
    }

    /// Parallel evaluation batches by topological level (K-WF6
    /// scheduler): nodes in one batch are mutually independent.
    pub fn parallel_batches(&self) -> Result<Vec<Vec<String>>, String> {
        let order = self.evaluation_order()?;
        let pred = self.predecessors();
        let mut level: BTreeMap<String, usize> = BTreeMap::new();
        for id in &order {
            let l = pred[id]
                .iter()
                .map(|p| level.get(p).copied().unwrap_or(0) + 1)
                .max()
                .unwrap_or(0);
            level.insert(id.clone(), l);
        }
        let max_level = level.values().copied().max().unwrap_or(0);
        let mut batches: Vec<Vec<String>> = vec![Vec::new(); max_level + 1];
        for (id, l) in &level {
            batches[*l].push(id.clone());
        }
        for b in &mut batches {
            b.sort();
        }
        Ok(batches)
    }

    /// Downstream dirty propagation (K-WF6): changed nodes plus
    /// every transitive dependent.
    pub fn dependents_of(&self, changed: &[String]) -> Result<std::collections::BTreeSet<String>, String> {
        self.evaluation_order()?;
        let succ = self.successors();
        let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        let mut stack: Vec<String> = Vec::new();
        for c in changed {
            if !self.nodes.contains_key(c) {
                return Err(format!("[CHECK] depsgraph unknown node '{c}'"));
            }
            if seen.insert(c.clone()) {
                stack.push(c.clone());
            }
        }
        while let Some(id) = stack.pop() {
            for s in &succ[&id] {
                if seen.insert(s.clone()) {
                    stack.push(s.clone());
                }
            }
        }
        Ok(seen)
    }

    /// Returns a graph retaining only nodes for visible entities
    /// (K-WF6 visibility sync) plus global (entity-less) nodes.
    pub fn filter_visible_entities(&self, visible: &std::collections::HashSet<String>) -> DepsGraph {
        let nodes: BTreeMap<String, DepsNode> = self
            .nodes
            .iter()
            .filter(|(_, n)| match &n.entity_id {
                None => true,
                Some(e) => visible.contains(e),
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let relations = self
            .relations
            .iter()
            .filter(|r| nodes.contains_key(&r.from) && nodes.contains_key(&r.to))
            .cloned()
            .collect();
        DepsGraph { nodes, relations }
    }

    fn entity_node(entity: &str, component: DepsComponent) -> String {
        let suffix = match component {
            DepsComponent::Time => "time",
            DepsComponent::Transform => "transform",
            DepsComponent::RigPose => "rig",
            DepsComponent::Geometry => "geometry",
            DepsComponent::Shading => "shading",
            DepsComponent::Parameters => "params",
            DepsComponent::Volume => "volume",
            _ => "node",
        };
        format!("{entity}:{suffix}")
    }

    /// Builds the standard per-entity pipeline (K-WF6 builder):
    /// time → transform → rig → geometry → shading, parameters →
    /// shading; collection/view-layer variants add group nodes;
    /// compositor/render add global sequencer → compositor nodes.
    /// `include` filters entities (ViewLayer); `collection_of`
    /// maps entity → collection id (Collection/ViewLayer).
    pub fn build(
        pipeline: BuildPipeline,
        entity_ids: &[String],
        include: &dyn Fn(&str) -> bool,
        collection_of: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Self, String> {
        let mut g = DepsGraph::new();
        let mut included: Vec<String> = Vec::new();
        for e in entity_ids {
            if !include(e) {
                continue;
            }
            included.push(e.clone());
            for comp in [
                DepsComponent::Time,
                DepsComponent::Transform,
                DepsComponent::RigPose,
                DepsComponent::Geometry,
                DepsComponent::Parameters,
                DepsComponent::Shading,
            ] {
                g.add_node(DepsNode::entity(Self::entity_node(e, comp), comp, e.clone()))?;
            }
            let n = |c: DepsComponent| Self::entity_node(e, c);
            g.add_relation(&n(DepsComponent::Time), &n(DepsComponent::Transform))?;
            g.add_relation(&n(DepsComponent::Transform), &n(DepsComponent::RigPose))?;
            g.add_relation(&n(DepsComponent::RigPose), &n(DepsComponent::Geometry))?;
            g.add_relation(&n(DepsComponent::Geometry), &n(DepsComponent::Shading))?;
            g.add_relation(&n(DepsComponent::Parameters), &n(DepsComponent::Shading))?;
        }
        if matches!(pipeline, BuildPipeline::Collection | BuildPipeline::ViewLayer) {
            let mut by_collection: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for e in &included {
                if let Some(c) = collection_of(e) {
                    by_collection.entry(c).or_default().push(e.clone());
                }
            }
            for (cid, members) in &by_collection {
                let cnode = format!("collection:{cid}");
                g.add_node(DepsNode::new(cnode.clone(), DepsComponent::Id))?;
                for e in members {
                    g.add_relation(&Self::entity_node(e, DepsComponent::Transform), &cnode)?;
                    g.add_relation(&cnode, &Self::entity_node(e, DepsComponent::Shading))?;
                }
            }
        }
        if matches!(pipeline, BuildPipeline::Compositor | BuildPipeline::Render) {
            g.add_node(DepsNode::new("sequencer", DepsComponent::Sequencer))?;
            g.add_node(DepsNode::new("compositor", DepsComponent::Compositor))?;
            g.add_relation("sequencer", "compositor")?;
            for e in &included {
                g.add_relation(&Self::entity_node(e, DepsComponent::Shading), "compositor")?;
                g.add_relation("sequencer", &Self::entity_node(e, DepsComponent::Time))?;
            }
        }
        g.evaluation_order()?;
        Ok(g)
    }
}

/// Copy-on-write evaluation snapshot (K-WF6): evaluations mutate a
/// working clone so authoring data is never disturbed; `commit`
/// writes back, `rollback` discards.
#[derive(Debug, Clone)]
pub struct CowSnapshot<S: Clone> {
    committed: S,
    working: Option<S>,
}

impl<S: Clone> CowSnapshot<S> {
    pub fn new(committed: S) -> Self {
        Self {
            committed,
            working: None,
        }
    }

    /// Starts (or returns) the isolated working copy.
    pub fn begin(&mut self) -> &mut S {
        if self.working.is_none() {
            self.working = Some(self.committed.clone());
        }
        self.working.as_mut().expect("working just set")
    }

    /// Effective state: working copy when begun, else committed.
    pub fn read(&self) -> &S {
        self.working.as_ref().unwrap_or(&self.committed)
    }

    /// Untouched authoring state (proof of isolation).
    pub fn peek_committed(&self) -> &S {
        &self.committed
    }

    pub fn is_isolated(&self) -> bool {
        self.working.is_some()
    }

    /// Writeback sync: working copy becomes committed.
    pub fn commit(&mut self) -> Option<S> {
        self.working.take().map(|w| {
            self.committed = w.clone();
            w
        })
    }

    /// Discards the working copy; committed state is untouched.
    pub fn rollback(&mut self) {
        self.working = None;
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

    /// K-WF6: DAG ordering, cycle detection, propagation, batches.
    #[test]
    fn dag_order_cycle_dependents_batches() {
        let mut g = DepsGraph::new();
        for (id, c) in [
            ("a", DepsComponent::Transform),
            ("b", DepsComponent::Geometry),
            ("c", DepsComponent::Shading),
            ("d", DepsComponent::Parameters),
        ] {
            g.add_node(DepsNode::new(id, c)).unwrap();
        }
        g.add_relation("a", "b").unwrap();
        g.add_relation("b", "c").unwrap();
        g.add_relation("d", "c").unwrap();
        assert!(g.add_relation("a", "a").is_err(), "self loop rejected");
        assert!(g.add_relation("a", "ghost").is_err(), "unknown node rejected");
        let order = g.evaluation_order().unwrap();
        let pos = |id: &str| order.iter().position(|x| x == id).unwrap();
        assert!(pos("a") < pos("b") && pos("b") < pos("c") && pos("d") < pos("c"));
        let deps = g.dependents_of(&["a".to_string()]).unwrap();
        assert!(deps.contains("a") && deps.contains("b") && deps.contains("c") && !deps.contains("d"));
        let batches = g.parallel_batches().unwrap();
        assert_eq!(batches[0], vec!["a".to_string(), "d".to_string()]);
        assert_eq!(batches[1], vec!["b".to_string()]);
        assert_eq!(batches[2], vec!["c".to_string()]);
        g.add_relation("c", "a").unwrap();
        let err = g.evaluation_order().unwrap_err();
        assert!(err.contains("cycle"), "{err}");
    }

    /// K-WF6: builder pipelines + visibility filter + CoW isolation.
    #[test]
    fn dag_builders_visibility_cow() {
        let entities = vec!["e1".to_string(), "e2".to_string()];
        let include_all = |_e: &str| true;
        let no_collection = |_e: &str| None;
        let g = DepsGraph::build(BuildPipeline::Render, &entities, &include_all, &no_collection).unwrap();
        let order = g.evaluation_order().unwrap();
        let pos = |id: &str| order.iter().position(|x| x == id).unwrap();
        assert!(pos("e1:time") < pos("e1:transform"));
        assert!(pos("e1:transform") < pos("e1:rig"));
        assert!(pos("e1:rig") < pos("e1:geometry"));
        assert!(pos("e1:geometry") < pos("e1:shading"));
        assert!(pos("e2:shading") < pos("compositor"), "compositor after all shading");
        assert!(pos("sequencer") < pos("compositor"));

        let only_e1 = |e: &str| e == "e1";
        let gv = DepsGraph::build(BuildPipeline::ViewLayer, &entities, &only_e1, &no_collection).unwrap();
        assert!(gv.nodes.keys().any(|k| k.starts_with("e1:")));
        assert!(!gv.nodes.keys().any(|k| k.starts_with("e2:")));

        let with_col = |e: &str| Some(if e == "e1" { "chars".to_string() } else { "env".to_string() });
        let gc = DepsGraph::build(BuildPipeline::Collection, &entities, &include_all, &with_col).unwrap();
        assert!(gc.nodes.contains_key("collection:chars"));
        let order = gc.evaluation_order().unwrap();
        let pos = |id: &str| order.iter().position(|x| x == id).unwrap();
        assert!(pos("e1:transform") < pos("collection:chars") && pos("collection:chars") < pos("e1:shading"));

        let visible: std::collections::HashSet<String> = ["e1".to_string()].into_iter().collect();
        let filtered = g.filter_visible_entities(&visible);
        assert!(!filtered.nodes.keys().any(|k| k.starts_with("e2:")));
        assert!(filtered.nodes.contains_key("compositor"));
        assert!(filtered.evaluation_order().is_ok());

        let mut cow = CowSnapshot::new(g.clone());
        cow.begin().relations.push(DepsRelation { from: "x".into(), to: "y".into() });
        assert!(cow.is_isolated());
        assert!(!cow.peek_committed().relations.iter().any(|r| r.from == "x"));
        cow.rollback();
        assert!(!cow.is_isolated());
        assert!(!cow.read().relations.iter().any(|r| r.from == "x"));
        cow.begin().relations.push(DepsRelation { from: "x".into(), to: "y".into() });
        let written = cow.commit().unwrap();
        assert!(written.relations.iter().any(|r| r.from == "x"));
        assert!(cow.peek_committed().relations.iter().any(|r| r.from == "x"));
    }
}
