//! Multi-mode Scene Outliner model (`scene_core::outliner`, K-WF18).
//!
//! Builds inspectable node trees for the seven outliner display
//! modes (View Layer / Scenes / Data API / Libraries / Orphaned
//! Data / Library Overrides / Video Sequencer) from the owning
//! scene structures, plus a flattened visible-row projection the
//! Studio UI consumes (K-WF20). Pure data: no rendering here.

use crate::asset_library::{AssetLibrary, AssetType};
use crate::collection::CollectionTree;
use crate::lib_override::LibraryOverride;
use crate::linked_datablocks::LinkedBlockStore;
use crate::sequencer::strips::{Strip, StripKind, StripStack};
use crate::unified_scene::UnifiedScene;
use crate::viewlayer::{collection_contains,LightLinkState, ViewLayer};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

/// Outliner display mode (K-WF18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutlinerMode {
    ViewLayer,
    Scenes,
    DataApi,
    Libraries,
    OrphanedData,
    LibraryOverrides,
    VideoSequencer,
}

/// One outliner tree node (K-WF18).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutlinerNode {
    pub id: String,
    pub label: String,
    /// Node flavor: collection/object/light/camera/library/override/strip…
    pub kind: String,
    #[serde(default)]
    pub badges: Vec<String>,
    #[serde(default)]
    pub children: Vec<OutlinerNode>,
}

impl OutlinerNode {
    fn new(id: impl Into<String>, label: impl Into<String>, kind: &str) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: kind.to_string(),
            badges: Vec::new(),
            children: Vec::new(),
        }
    }

    fn badge(&mut self, b: &str) {
        if !self.badges.iter().any(|x| x == b) {
            self.badges.push(b.to_string());
        }
    }
}

/// Flattened visible row for UI rendering (K-WF18).
#[derive(Debug, Clone, PartialEq)]
pub struct OutlinerRow {
    pub id: String,
    pub label: String,
    pub depth: usize,
    pub has_children: bool,
    pub badges: Vec<String>,
}

/// Flattens a forest to visible rows, skipping subtrees whose id
/// is in `collapsed` (K-WF18 UI projection).
pub fn flatten_visible(nodes: &[OutlinerNode], collapsed: &HashSet<String>) -> Vec<OutlinerRow> {
    fn walk(node: &OutlinerNode, depth: usize, collapsed: &HashSet<String>, out: &mut Vec<OutlinerRow>) {
        out.push(OutlinerRow {
            id: node.id.clone(),
            label: node.label.clone(),
            depth,
            has_children: !node.children.is_empty(),
            badges: node.badges.clone(),
        });
        if collapsed.contains(&node.id) {
            return;
        }
        for c in &node.children {
            walk(c, depth + 1, collapsed, out);
        }
    }
    let mut out = Vec::new();
    for n in nodes {
        walk(n, 0, collapsed, &mut out);
    }
    out
}

fn collect_objects(tree: &CollectionTree, collection_id: &str, out: &mut Vec<String>, seen: &mut HashSet<String>) {
    let Some(col) = tree.get(collection_id) else {
        return;
    };
    for o in &col.objects {
        if seen.insert(o.clone()) {
            out.push(o.clone());
        }
    }
    for c in &col.children {
        collect_objects(tree, c, out, seen);
    }
}

fn view_layer_nodes(scene: &UnifiedScene) -> Vec<OutlinerNode> {
    let mut roots = Vec::new();
    // Full view layers (K-WF2) win when present; else legacy specs
    // become single-holdout layers for display.
    let layers: Vec<ViewLayer> = if scene.view_layers_full.is_empty() {
        scene
            .view_layers
            .iter()
            .map(crate::viewlayer::ViewLayer::from_legacy_spec)
            .collect()
    } else {
        scene.view_layers_full.clone()
    };
    for layer in &layers {
        let mut root = OutlinerNode::new(format!("vl:{}", layer.name), layer.name.clone(), "view-layer");
        if !layer.use_for_rendering {
            root.badge("exclude-from-render");
        }
        if let Some(mo) = &layer.material_override {
            root.badge(&format!("material-override:{mo}"));
        }
        for lc in &layer.layer_collections {
            let mut node = OutlinerNode::new(
                format!("vl:{}:{}", layer.name, lc.name),
                lc.name.clone(),
                "layer-collection",
            );
            if lc.exclude {
                node.badge("exclude");
            }
            if lc.holdout {
                node.badge("holdout");
            }
            if lc.indirect_only {
                node.badge("indirect-only");
            }
            if lc.hide_viewport {
                node.badge("hide-viewport");
            }
            let mut objs: Vec<String> = lc.entities.clone();
            let mut seen: HashSet<String> = objs.iter().cloned().collect();
            if let Some(cid) = &lc.collection_id {
                collect_objects(&scene.collections, cid, &mut objs, &mut seen);
            }
            node.children = objs
                .iter()
                .map(|e| OutlinerNode::new(format!("obj:{e}"), e.clone(), "object"))
                .collect();
            root.children.push(node);
        }
        // Lights group: entities matched by receiver entries.
        let mut lights = OutlinerNode::new(
            format!("vl:{}:lights", layer.name),
            "Lights (linked receivers)",
            "lights",
        );
        for entry in &scene.light_linking.receivers {
            let mut n = OutlinerNode::new(
                format!("recv:{}", entry.target_id),
                entry.target_id.clone(),
                "receiver",
            );
            if entry.state == LightLinkState::Exclude {
                n.badge("exclude");
            } else {
                n.badge("include");
            }
            lights.children.push(n);
        }
        if !lights.children.is_empty() {
            root.children.push(lights);
        }
        roots.push(root);
    }
    roots
}

fn scenes_nodes(scene: &UnifiedScene) -> Vec<OutlinerNode> {
    let mut children_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut roots: Vec<String> = Vec::new();
    for (id, ent) in &scene.entities {
        match &ent.parent_id {
            Some(p) if scene.entities.contains_key(p) => {
                children_of.entry(p.clone()).or_default().push(id.clone())
            }
            _ => roots.push(id.clone()),
        }
    }
    fn build(id: &str, scene: &UnifiedScene, children_of: &BTreeMap<String, Vec<String>>, guard: &mut HashSet<String>) -> OutlinerNode {
        let ent = &scene.entities[id];
        let mut node = OutlinerNode::new(format!("ent:{id}"), id.to_string(), "object");
        if !ent.role.is_empty() {
            node.badge(&ent.role);
        }
        guard.insert(id.to_string());
        if let Some(kids) = children_of.get(id) {
            for k in kids {
                if !guard.contains(k) {
                    node.children.push(build(k, scene, children_of, guard));
                }
            }
        }
        node
    }
    let mut guard = HashSet::new();
    roots.sort();
    roots
        .iter()
        .map(|id| build(id, scene, &children_of, &mut guard))
        .collect()
}

fn data_api_nodes(library: &AssetLibrary) -> Vec<OutlinerNode> {
    let mut by_type: BTreeMap<String, OutlinerNode> = BTreeMap::new();
    for entry in library.list_by_catalog(&[]) {
        let type_name = format!("{:?}", entry.asset_type);
        let group = by_type
            .entry(type_name.clone())
            .or_insert_with(|| OutlinerNode::new(format!("type:{type_name}"), type_name.clone(), "asset-type"));
        let mut node = OutlinerNode::new(format!("asset:{}", entry.id), entry.name.clone(), "asset");
        if let Some(uuid) = &entry.catalog_uuid {
            node.badge(&format!("uuid:{uuid}"));
        }
        for tag in &entry.tags {
            node.badge(tag);
        }
        group.children.push(node);
    }
    by_type.into_values().collect()
}

fn libraries_nodes(library: &AssetLibrary, linked: &LinkedBlockStore) -> Vec<OutlinerNode> {
    let mut root = OutlinerNode::new(
        format!("library:{}", library.name),
        format!("{} ({:?}, {} assets)", library.name, library.kind, library.len()),
        "library",
    );
    let mut by_source: BTreeMap<String, Vec<&crate::linked_datablocks::LinkedBlock>> = BTreeMap::new();
    for b in linked.blocks() {
        by_source.entry(b.source_file.clone()).or_default().push(b);
    }
    for (source, blocks) in by_source {
        let mut node = OutlinerNode::new(format!("source:{source}"), source.clone(), "library-source");
        if source.starts_with("//") {
            node.badge("relative");
        }
        for b in blocks {
            let mut bn = OutlinerNode::new(format!("linked:{}", b.id), b.block_name.clone(), "linked-block");
            if b.local_override.is_some() {
                bn.badge("override");
            }
            node.children.push(bn);
        }
        root.children.push(node);
    }
    vec![root]
}

fn orphaned_nodes(
    library: &AssetLibrary,
    referenced: &HashSet<String>,
) -> Vec<OutlinerNode> {
    let mut root = OutlinerNode::new("orphaned", "Orphaned Data", "orphaned-root");
    for entry in library.list_by_catalog(&[]) {
        if !referenced.contains(&entry.id) {
            let mut node = OutlinerNode::new(format!("asset:{}", entry.id), entry.name.clone(), "asset");
            node.badge("orphaned");
            root.children.push(node);
        }
    }
    vec![root]
}

/// Purges unreferenced assets (K-WF18 `Purge Unused`); returns the
/// removed ids, sorted.
pub fn purge_unused(library: &mut AssetLibrary, referenced: &HashSet<String>) -> Vec<String> {
    let stale: Vec<String> = library
        .ids()
        .into_iter()
        .filter(|id| !referenced.contains(*id))
        .map(str::to_string)
        .collect();
    for id in &stale {
        library.remove(id);
    }
    stale
}

fn overrides_nodes(overrides: &[(String, LibraryOverride)]) -> Vec<OutlinerNode> {
    let mut root = OutlinerNode::new("overrides", "Library Overrides", "overrides-root");
    for (target, ov) in overrides {
        let mut node = OutlinerNode::new(format!("override:{target}"), target.clone(), "override-target");
        if !ov.auto_resync {
            node.badge("resync-off");
        }
        for p in &ov.properties {
            let mut pn = OutlinerNode::new(format!("{target}:{}", p.path), p.path.clone(), "property");
            pn.badge(&format!("{:?}", p.op).to_ascii_lowercase());
            if p.flags.locked {
                pn.badge("locked");
            }
            if p.flags.mandatory {
                pn.badge("mandatory");
            }
            node.children.push(pn);
        }
        root.children.push(node);
    }
    vec![root]
}

fn sequencer_nodes(stack: &StripStack) -> Vec<OutlinerNode> {
    fn leaves<'a>(strip: &'a Strip, out: &mut Vec<&'a Strip>) {
        if strip.kind != StripKind::Meta {
            out.push(strip);
        }
        for c in &strip.children {
            leaves(c, out);
        }
    }
    let mut all: Vec<&Strip> = Vec::new();
    for s in &stack.strips {
        leaves(s, &mut all);
    }
    let mut channels: Vec<i32> = all.iter().map(|s| s.channel).collect();
    channels.sort();
    channels.dedup();
    channels.reverse();
    let mut roots = Vec::new();
    for ch in channels {
        let mut node = OutlinerNode::new(format!("seq-ch:{ch}"), format!("CH{ch}"), "channel");
        let mut mine: Vec<&Strip> = all.iter().filter(|s| s.channel == ch).copied().collect();
        mine.sort_by_key(|s| s.start_frame);
        for s in mine {
            let mut sn = OutlinerNode::new(format!("strip:{}", s.id), s.name.clone(), "strip");
            sn.badge(&format!("{:?}", s.kind).to_ascii_lowercase());
            if s.mute {
                sn.badge("mute");
            }
            if s.locked {
                sn.badge("locked");
            }
            node.children.push(sn);
        }
        roots.push(node);
    }
    roots
}

/// Builds the outliner forest for `mode` (K-WF18).
pub fn build_outliner(
    mode: OutlinerMode,
    scene: &UnifiedScene,
    library: &AssetLibrary,
    linked: &LinkedBlockStore,
    overrides: &[(String, LibraryOverride)],
    strip_stack: Option<&StripStack>,
    referenced_assets: &HashSet<String>,
) -> Vec<OutlinerNode> {
    match mode {
        OutlinerMode::ViewLayer => view_layer_nodes(scene),
        OutlinerMode::Scenes => scenes_nodes(scene),
        OutlinerMode::DataApi => data_api_nodes(library),
        OutlinerMode::Libraries => libraries_nodes(library, linked),
        OutlinerMode::OrphanedData => orphaned_nodes(library, referenced_assets),
        OutlinerMode::LibraryOverrides => overrides_nodes(overrides),
        OutlinerMode::VideoSequencer => match strip_stack {
            Some(stack) => sequencer_nodes(stack),
            None => Vec::new(),
        },
    }
}

/// Asset types present in a library (mode helper for Data API filtering).
pub fn asset_types_present(library: &AssetLibrary) -> Vec<AssetType> {
    let mut seen: Vec<AssetType> = Vec::new();
    for e in library.list_by_catalog(&[]) {
        if !seen.contains(&e.asset_type) {
            seen.push(e.asset_type);
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collection::CollectionTree;
    use crate::lib_override::{LibraryOverride, OverrideFlags, OverrideOp, OverrideProperty};
    use crate::sequencer::strips::{Strip, StripKind};
    use crate::unified_scene::SceneEntity;
    use crate::viewlayer::{LightLinkEntry, ViewLayer};

    fn entity(id: &str, parent: Option<&str>, role: &str) -> (String, SceneEntity) {
        (
            id.to_string(),
            SceneEntity {
                id: id.into(),
                parent_id: parent.map(str::to_string),
                parent_bone: None,
                role: role.into(),
                rig_group: None,
                material_id: None,
                forma_part: id.into(),
                mesh_revision: 1,
                conditioning_provenance: None,
                bounds: ([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
            },
        )
    }

    fn scene() -> UnifiedScene {
        let mut scene = UnifiedScene::from_forma_script("outliner_test", None).unwrap();
        scene.entities.insert(entity("hero", None, "character").0, entity("hero", None, "character").1);
        let (gid, g) = entity("ground", None, "environment");
        scene.entities.insert(gid, g);
        let (cid, c) = entity("cape", Some("hero"), "garment");
        scene.entities.insert(cid, c);
        let chars = scene.collections.add_collection("root", "Characters").unwrap();
        scene.collections.link_object(&chars, "hero").unwrap();
        scene.light_linking.receivers.push(LightLinkEntry::include(&chars));
        scene
    }

    fn labels(nodes: &[OutlinerNode]) -> Vec<String> {
        nodes.iter().map(|n| n.label.clone()).collect()
    }

    #[test]
    fn outliner_modes_build_expected_trees() {
        let scene = scene();
        let empty_lib = AssetLibrary::new("studio");
        let linked = LinkedBlockStore::new();
        let no_refs: HashSet<String> = HashSet::new();

        // Scenes: hero root with cape child; ground root.
        let scenes = build_outliner(OutlinerMode::Scenes, &scene, &empty_lib, &linked, &[], None, &no_refs);
        assert_eq!(labels(&scenes), vec!["ground", "hero"]);
        let hero = scenes.iter().find(|n| n.label == "hero").unwrap();
        assert_eq!(labels(&hero.children), vec!["cape"]);

        // ViewLayer with no layers configured -> empty roots.
        let vl = build_outliner(OutlinerMode::ViewLayer, &scene, &empty_lib, &linked, &[], None, &no_refs);
        assert!(vl.is_empty());
    }

    #[test]
    fn outliner_viewlayer_orphans_overrides_sequencer() {
        let mut scene = scene();
        // Register a full K-WF2 view layer into the scene field.
        let chars_id = scene
            .collections
            .collections
            .values()
            .find(|c| c.name == "Characters")
            .unwrap()
            .id
            .clone();
        scene.view_layers_full = vec![crate::viewlayer::ViewLayer {
            name: "Beauty".into(),
            layer_collections: vec![crate::viewlayer::LayerCollection {
                holdout: true,
                ..crate::viewlayer::LayerCollection::for_collection("Chars", &chars_id)
            }],
            ..crate::viewlayer::ViewLayer::new("x")
        }];
        let lib = AssetLibrary::new("studio");
        let linked = LinkedBlockStore::new();
        let no_refs: HashSet<String> = HashSet::new();
        let vl = build_outliner(OutlinerMode::ViewLayer, &scene, &lib, &linked, &[], None, &no_refs);
        assert_eq!(vl.len(), 1);
        assert_eq!(vl[0].label, "Beauty");
        let lc = &vl[0].children[0];
        assert!(lc.badges.contains(&"holdout".to_string()));
        assert_eq!(lc.children[0].label, "hero");
        // Lights group present with receiver badge.
        let lights = vl[0].children.iter().find(|n| n.kind == "lights").unwrap();
        assert!(lights.children[0].badges.contains(&"include".to_string()));

        // Orphaned data + purge.
        let mut lib2 = AssetLibrary::new("studio");
        for id in ["used", "stale"] {
            lib2.register(crate::asset_library::AssetCatalogEntry {
                id: id.into(),
                name: id.into(),
                asset_type: crate::asset_library::AssetType::Mesh,
                source_path: String::new(),
                catalog_path: vec![],
                tags: vec![],
                fingerprint: 0,
                catalog_uuid: None,
                author: String::new(),
                license: String::new(),
                preview_path: None,
            })
            .unwrap();
        }
        let referenced: HashSet<String> = ["used".to_string()].into_iter().collect();
        let orphans = build_outliner(OutlinerMode::OrphanedData, &scene, &lib2, &linked, &[], None, &referenced);
        assert_eq!(orphans[0].children.len(), 1);
        assert_eq!(orphans[0].children[0].label, "stale");
        assert_eq!(purge_unused(&mut lib2, &referenced), vec!["stale"]);
        assert_eq!(lib2.len(), 1);

        // Overrides tree.
        let ov = LibraryOverride {
            target_id: "walk".into(),
            properties: vec![OverrideProperty {
                path: "rig.bones.spine.rotation".into(),
                op: OverrideOp::Replace,
                value: serde_json::json!(0.9),
                flags: OverrideFlags { locked: true, ..Default::default() },
            }],
            auto_resync: true,
        };
        let trees = build_outliner(
            OutlinerMode::LibraryOverrides,
            &scene,
            &lib,
            &linked,
            &[("walk".into(), ov)],
            None,
            &no_refs,
        );
        let target = &trees[0].children[0];
        assert_eq!(target.children[0].label, "rig.bones.spine.rotation");
        assert!(target.children[0].badges.contains(&"locked".to_string()));

        // Video sequencer lanes descending.
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("bg", "BG", StripKind::Image, 1, 0, 24)).unwrap();
        stack.add_strip(Strip::new("fg", "FG", StripKind::Image, 3, 0, 24)).unwrap();
        let seq = build_outliner(OutlinerMode::VideoSequencer, &scene, &lib, &linked, &[], Some(&stack), &no_refs);
        assert_eq!(labels(&seq), vec!["CH3", "CH1"]);

        // Data API grouping + types helper.
        assert_eq!(asset_types_present(&lib2), vec![AssetType::Mesh]);
        let data = build_outliner(OutlinerMode::DataApi, &scene, &lib2, &linked, &[], None, &no_refs);
        assert_eq!(data.len(), 1);
        assert_eq!(data[0].children[0].label, "used");

        // Flatten + collapse.
        let flat = flatten_visible(&seq, &HashSet::new());
        assert_eq!(flat.len(), 4);
        assert_eq!(flat[0].depth, 0);
        assert_eq!(flat[1].depth, 1);
        let collapsed: HashSet<String> = ["seq-ch:3".to_string()].into_iter().collect();
        let flat2 = flatten_visible(&seq, &collapsed);
        assert_eq!(flat2.len(), 3, "fg hidden under collapsed CH3: {flat2:?}");
    }
}
