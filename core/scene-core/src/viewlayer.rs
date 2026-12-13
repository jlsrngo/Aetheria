//! View layers, layer collections, cryptomatte flags and light
//! linking (`scene_core::viewlayer`, K-WF2).
//!
//! Builds on the K-WF1 collection tree and the legacy
//! `ViewLayerSpec` (unified_scene): a `ViewLayer` owns
//! `LayerCollection`s that exclude/hold out from primary
//! visibility, can hide from the viewport, carry a per-layer
//! material override, and select cryptomatte passes. `LightLinking`
//! decides per light/target whether light reaches an entity:
//! receivers restrict who is lit (default: everybody), blockers
//! shadow targets. This is the scene-level contract consumed by
//! lookdev/render passes (K-WF11).

use crate::collection::{CollectionTree, VisibilityMode};
use crate::unified_scene::ViewLayerSpec;
use serde::{Deserialize, Serialize};

/// One layer collection binding a collection (and/or direct
/// entities) into a view layer with visibility flags (K-WF2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerCollection {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection_id: Option<String>,
    /// Direct entity overrides (used when no collection is bound,
    /// e.g. migrated holdout/indirect lists from `ViewLayerSpec`).
    #[serde(default)]
    pub entities: Vec<String>,
    #[serde(default)]
    pub exclude: bool,
    #[serde(default)]
    pub holdout: bool,
    #[serde(default)]
    pub indirect_only: bool,
    #[serde(default)]
    pub hide_viewport: bool,
}

impl LayerCollection {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            collection_id: None,
            entities: Vec::new(),
            exclude: false,
            holdout: false,
            indirect_only: false,
            hide_viewport: false,
        }
    }

    pub fn for_collection(name: impl Into<String>, collection_id: impl Into<String>) -> Self {
        Self {
            collection_id: Some(collection_id.into()),
            ..Self::new(name)
        }
    }
}

/// Cryptomatte pass selection flags (K-WF2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CryptomatteFlags {
    #[serde(default)]
    pub object: bool,
    #[serde(default)]
    pub material: bool,
    #[serde(default)]
    pub asset: bool,
    /// Accurate (ray-traced id) cryptomatte vs rasterized approximation.
    #[serde(default)]
    pub accurate: bool,
}

impl Default for CryptomatteFlags {
    fn default() -> Self {
        Self {
            object: true,
            material: true,
            asset: false,
            accurate: false,
        }
    }
}

/// A render view layer (K-WF2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewLayer {
    pub name: String,
    #[serde(default)]
    pub layer_collections: Vec<LayerCollection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_override: Option<String>,
    #[serde(default)]
    pub cryptomatte: CryptomatteFlags,
    #[serde(default = "default_true")]
    pub use_for_rendering: bool,
}

fn default_true() -> bool {
    true
}

impl ViewLayer {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            layer_collections: Vec::new(),
            material_override: None,
            cryptomatte: CryptomatteFlags::default(),
            use_for_rendering: true,
        }
    }

    /// Migrates a legacy `ViewLayerSpec` (holdout/indirect entity
    /// lists + material override) into a full `ViewLayer` (K-WF2).
    pub fn from_legacy_spec(spec: &ViewLayerSpec) -> Self {
        let mut layer_collections = Vec::new();
        if !spec.holdout_entities.is_empty() {
            layer_collections.push(LayerCollection {
                name: "Holdout (legacy)".into(),
                entities: spec.holdout_entities.clone(),
                holdout: true,
                ..LayerCollection::new("holdout")
            });
        }
        if !spec.indirect_only_entities.is_empty() {
            layer_collections.push(LayerCollection {
                name: "Indirect Only (legacy)".into(),
                entities: spec.indirect_only_entities.clone(),
                indirect_only: true,
                ..LayerCollection::new("indirect")
            });
        }
        Self {
            name: spec.name.clone(),
            layer_collections,
            material_override: spec.material_override.clone(),
            cryptomatte: CryptomatteFlags::default(),
            use_for_rendering: spec.use_for_rendering,
        }
    }
}

/// Whether an entity is inside a collection subtree (direct
/// objects plus descendant collections; hide flags ignored).
pub fn collection_contains(tree: &CollectionTree, collection_id: &str, entity_id: &str) -> bool {
    let Some(root) = tree.get(collection_id) else {
        return false;
    };
    if root.objects.iter().any(|o| o == entity_id) {
        return true;
    }
    root.children
        .iter()
        .any(|c| collection_contains(tree, c, entity_id))
}

fn in_layer_collection(tree: &CollectionTree, lc: &LayerCollection, entity_id: &str) -> bool {
    if lc.entities.iter().any(|e| e == entity_id) {
        return true;
    }
    match &lc.collection_id {
        Some(cid) => collection_contains(tree, cid, entity_id),
        None => false,
    }
}

/// Primary visibility of an entity in a view layer (K-WF2):
/// collection-tree visibility (mode) AND not excluded, held out,
/// or indirect-only by any layer collection. Hide-viewport layer
/// collections only affect `VisibilityMode::Viewport`.
pub fn entity_primary_visible(
    tree: &CollectionTree,
    layer: &ViewLayer,
    entity_id: &str,
    mode: VisibilityMode,
) -> bool {
    let in_tree = tree
        .resolve_objects(mode)
        .map(|objs| objs.iter().any(|o| o.entity_id == entity_id))
        .unwrap_or(false);
    if !in_tree {
        return false;
    }
    for lc in &layer.layer_collections {
        if mode == VisibilityMode::Viewport && lc.hide_viewport && in_layer_collection(tree, lc, entity_id) {
            return false;
        }
        if (lc.exclude || lc.holdout || lc.indirect_only) && in_layer_collection(tree, lc, entity_id) {
            return false;
        }
    }
    true
}

/// Light-linking include/exclude state (K-WF2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightLinkState {
    Include,
    Exclude,
}

/// One receiver/blocker entry: a collection id or a direct entity id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LightLinkEntry {
    pub target_id: String,
    pub state: LightLinkState,
}

impl LightLinkEntry {
    pub fn include(target: impl Into<String>) -> Self {
        Self {
            target_id: target.into(),
            state: LightLinkState::Include,
        }
    }

    pub fn exclude(target: impl Into<String>) -> Self {
        Self {
            target_id: target.into(),
            state: LightLinkState::Exclude,
        }
    }

    fn matches(&self, tree: &CollectionTree, entity_id: &str) -> bool {
        self.target_id == entity_id || collection_contains(tree, &self.target_id, entity_id)
    }
}

/// Receiver + blocker light-linking sets (K-WF2).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LightLinkingSet {
    #[serde(default)]
    pub receivers: Vec<LightLinkEntry>,
    #[serde(default)]
    pub blockers: Vec<LightLinkEntry>,
}

impl LightLinkingSet {
    /// Whether `light_entity`'s light reaches `target_entity`
    /// (K-WF2 v1 semantics): blockers with state Include shadow
    /// their targets first; then, if any receiver entries exist,
    /// the target must match an Include receiver and no Exclude
    /// receiver; with no receivers, everyone is lit.
    pub fn light_affects(
        &self,
        tree: &CollectionTree,
        _light_entity: &str,
        target_entity: &str,
    ) -> bool {
        for b in &self.blockers {
            if b.state == LightLinkState::Include && b.matches(tree, target_entity) {
                return false;
            }
        }
        if self.receivers.is_empty() {
            return true;
        }
        let mut included = false;
        for r in &self.receivers {
            if r.matches(tree, target_entity) {
                match r.state {
                    LightLinkState::Include => included = true,
                    LightLinkState::Exclude => return false,
                }
            }
        }
        included
    }
}

/// Scene entities primarily visible in `layer` (K-WF2), sorted.
pub fn visible_entities(
    scene: &crate::unified_scene::UnifiedScene,
    layer: &ViewLayer,
    mode: VisibilityMode,
) -> Vec<String> {
    let mut ids: Vec<String> = scene
        .entities
        .keys()
        .filter(|id| entity_primary_visible(&scene.collections, layer, id, mode))
        .cloned()
        .collect();
    ids.sort();
    ids
}

/// Scene entities lit by `light_entity` under the scene's linking
/// set (K-WF2), sorted.
pub fn lit_entities(
    scene: &crate::unified_scene::UnifiedScene,
    light_entity: &str,
) -> Vec<String> {
    let mut ids: Vec<String> = scene
        .entities
        .keys()
        .filter(|id| scene.light_linking.light_affects(&scene.collections, light_entity, id))
        .cloned()
        .collect();
    ids.sort();
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collection::CollectionTree;

    fn sample() -> (CollectionTree, String, String) {
        let mut tree = CollectionTree::new_root("Scene");
        let chars = tree.add_collection("root", "Characters").unwrap();
        tree.link_object(&chars, "hero").unwrap();
        let env = tree.add_collection("root", "Environment").unwrap();
        tree.link_object(&env, "ground").unwrap();
        tree.link_object(&env, "backdrop").unwrap();
        (tree, chars, env)
    }

    #[test]
    fn layer_exclude_holdout_and_hide_viewport() {
        let (tree, chars, env) = sample();
        let mut layer = ViewLayer::new("Beauty");
        assert!(entity_primary_visible(&tree, &layer, "hero", VisibilityMode::Render));
        // Exclude Characters collection.
        layer.layer_collections.push(LayerCollection {
            exclude: true,
            ..LayerCollection::for_collection("Chars", &chars)
        });
        assert!(!entity_primary_visible(&tree, &layer, "hero", VisibilityMode::Render));
        assert!(entity_primary_visible(&tree, &layer, "ground", VisibilityMode::Render));
        // Holdout ground directly.
        layer.layer_collections.push(LayerCollection {
            name: "GroundHoldout".into(),
            entities: vec!["ground".into()],
            holdout: true,
            ..LayerCollection::new("holdout")
        });
        assert!(!entity_primary_visible(&tree, &layer, "ground", VisibilityMode::Render));
        assert!(entity_primary_visible(&tree, &layer, "backdrop", VisibilityMode::Render));
        // Hide-viewport only affects Viewport mode.
        let mut layer2 = ViewLayer::new("Prev");
        layer2.layer_collections.push(LayerCollection {
            hide_viewport: true,
            ..LayerCollection::for_collection("Env", &env)
        });
        assert!(!entity_primary_visible(&tree, &layer2, "ground", VisibilityMode::Viewport));
        assert!(entity_primary_visible(&tree, &layer2, "ground", VisibilityMode::Render));
    }

    #[test]
    fn legacy_spec_migration() {
        let spec = ViewLayerSpec {
            name: "Legacy".into(),
            holdout_entities: vec!["ground".into()],
            indirect_only_entities: vec!["backdrop".into()],
            material_override: Some("clay".into()),
            ..Default::default()
        };
        let layer = ViewLayer::from_legacy_spec(&spec);
        assert_eq!(layer.layer_collections.len(), 2);
        assert!(layer.layer_collections[0].holdout);
        assert!(layer.layer_collections[1].indirect_only);
        assert_eq!(layer.material_override.as_deref(), Some("clay"));
        assert!(layer.cryptomatte.object && layer.cryptomatte.material);
        assert!(!layer.cryptomatte.accurate);
    }

    #[test]
    fn light_linking_receiver_blocker_rules() {
        let (tree, chars, env) = sample();
        // No linking: everyone lit.
        let open = LightLinkingSet::default();
        assert!(open.light_affects(&tree, "rim", "hero"));
        assert!(open.light_affects(&tree, "rim", "ground"));
        // Receiver = Characters only.
        let linked = LightLinkingSet {
            receivers: vec![LightLinkEntry::include(&chars)],
            blockers: vec![],
        };
        assert!(linked.light_affects(&tree, "rim", "hero"));
        assert!(!linked.light_affects(&tree, "rim", "ground"));
        // Blocker wins over receiver even when both match.
        let blocked = LightLinkingSet {
            receivers: vec![LightLinkEntry::include("root")],
            blockers: vec![LightLinkEntry::include(&env)],
        };
        assert!(blocked.light_affects(&tree, "rim", "hero"));
        assert!(!blocked.light_affects(&tree, "rim", "ground"), "blocker shadows env");
        // Exclude receiver removes a direct entity.
        let excl = LightLinkingSet {
            receivers: vec![
                LightLinkEntry::include(&chars),
                LightLinkEntry::exclude("hero"),
            ],
            blockers: vec![],
        };
        assert!(!excl.light_affects(&tree, "rim", "hero"));
    }
}
