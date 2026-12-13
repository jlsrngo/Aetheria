//! Hierarchical collections (`scene_core::collection`, K-WF1).
//!
//! Blender `Collection` trees: nested `CollectionChild` links,
//! `CollectionObject` membership (an entity may live in several
//! collections), per-collection hide flags (`hide_viewport` /
//! `hide_select` / `hide_render` inherited down the tree),
//! collection instancing (`instance_of` + `instance_offset`,
//! zero-duplication expansion at resolve time), a passive
//! `background_set` collection, and JSON import/export of subtrees.
//! Resolution is datablock-level: entity ids are carried verbatim
//! (existence in a scene is the caller's check).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

/// One collection datablock (K-WF1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub children: Vec<String>,
    #[serde(default)]
    pub objects: Vec<String>,
    #[serde(default)]
    pub hide_viewport: bool,
    #[serde(default)]
    pub hide_select: bool,
    #[serde(default)]
    pub hide_render: bool,
    /// Offset applied when this collection instances another (and
    /// accumulated down instance chains at resolve time).
    #[serde(default)]
    pub instance_offset: [f32; 3],
    /// Collection this one instances (zero-duplication expansion).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance_of: Option<String>,
    /// Previs proxy stand-in marker (K-WF7): hero asset this
    /// collection stands in for during blocking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_for_asset_id: Option<String>,
}

impl Collection {
    pub fn new(id: impl Into<String>, name: impl Into<String>, parent_id: Option<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            parent_id,
            children: Vec::new(),
            objects: Vec::new(),
            hide_viewport: false,
            hide_select: false,
            hide_render: false,
            instance_offset: [0.0; 3],
            instance_of: None,
            proxy_for_asset_id: None,
        }
    }
}

/// Visibility mode for resolution (K-WF1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisibilityMode {
    Viewport,
    Render,
    Select,
}

/// One object resolved through the tree (K-WF1).
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedObject {
    pub entity_id: String,
    /// Leaf collection that directly holds the object.
    pub collection_id: String,
    /// Accumulated instance offset (sum along instancing edges).
    pub offset: [f32; 3],
}

fn add3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// The collection forest owned by a scene (K-WF1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionTree {
    pub collections: BTreeMap<String, Collection>,
    pub root_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_set_id: Option<String>,
    #[serde(default)]
    pub next_id: u64,
}

impl Default for CollectionTree {
    fn default() -> Self {
        Self::new_root("Collection")
    }
}

impl CollectionTree {
    /// Fresh tree with a single root collection (`"root"`).
    pub fn new_root(name: &str) -> Self {
        let root = Collection::new("root", name, None);
        let mut collections = BTreeMap::new();
        collections.insert(root.id.clone(), root);
        Self {
            collections,
            root_id: "root".to_string(),
            background_set_id: None,
            next_id: 2,
        }
    }

    fn fresh_id(&mut self) -> String {
        let id = format!("col_{}", self.next_id);
        self.next_id += 1;
        id
    }

    pub fn get(&self, id: &str) -> Option<&Collection> {
        self.collections.get(id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Collection> {
        self.collections.get_mut(id)
    }

    /// Adds a child collection under `parent_id`; returns its id.
    pub fn add_collection(&mut self, parent_id: &str, name: &str) -> Result<String, String> {
        if !self.collections.contains_key(parent_id) {
            return Err(format!("[CHECK] parent collection '{parent_id}' not found"));
        }
        let id = self.fresh_id();
        self.collections
            .insert(id.clone(), Collection::new(id.clone(), name, Some(parent_id.to_string())));
        self.collections
            .get_mut(parent_id)
            .expect("parent checked")
            .children
            .push(id.clone());
        Ok(id)
    }

    /// Links an entity object into a collection (duplicates within
    /// the same collection are `[CHECK]`; across collections allowed).
    pub fn link_object(&mut self, collection_id: &str, entity_id: &str) -> Result<(), String> {
        let col = self
            .collections
            .get_mut(collection_id)
            .ok_or_else(|| format!("[CHECK] collection '{collection_id}' not found"))?;
        if col.objects.iter().any(|o| o == entity_id) {
            return Err(format!(
                "[CHECK] object '{entity_id}' already in collection '{collection_id}'"
            ));
        }
        col.objects.push(entity_id.to_string());
        Ok(())
    }

    pub fn unlink_object(&mut self, collection_id: &str, entity_id: &str) -> Result<(), String> {
        let col = self
            .collections
            .get_mut(collection_id)
            .ok_or_else(|| format!("[CHECK] collection '{collection_id}' not found"))?;
        let pos = col
            .objects
            .iter()
            .position(|o| o == entity_id)
            .ok_or_else(|| format!("[CHECK] object '{entity_id}' not in collection '{collection_id}'"))?;
        col.objects.remove(pos);
        Ok(())
    }

    pub fn set_hide_viewport(&mut self, id: &str, v: bool) -> Result<(), String> {
        self.get_mut(id).map(|c| c.hide_viewport = v).ok_or_else(|| format!("[CHECK] collection '{id}' not found"))
    }

    pub fn set_hide_select(&mut self, id: &str, v: bool) -> Result<(), String> {
        self.get_mut(id).map(|c| c.hide_select = v).ok_or_else(|| format!("[CHECK] collection '{id}' not found"))
    }

    pub fn set_hide_render(&mut self, id: &str, v: bool) -> Result<(), String> {
        self.get_mut(id).map(|c| c.hide_render = v).ok_or_else(|| format!("[CHECK] collection '{id}' not found"))
    }

    /// Makes `collection_id` instance `target_id` at `offset`
    /// (`None` clears instancing).
    pub fn set_instance(
        &mut self,
        collection_id: &str,
        target_id: Option<&str>,
        offset: [f32; 3],
    ) -> Result<(), String> {
        if let Some(t) = target_id {
            if !self.collections.contains_key(t) {
                return Err(format!("[CHECK] instance target collection '{t}' not found"));
            }
        }
        let col = self
            .get_mut(collection_id)
            .ok_or_else(|| format!("[CHECK] collection '{collection_id}' not found"))?;
        col.instance_of = target_id.map(str::to_string);
        col.instance_offset = offset;
        Ok(())
    }

    /// Sets the passive background-set collection (K-WF1).
    pub fn set_background_set(&mut self, collection_id: Option<&str>) -> Result<(), String> {
        if let Some(id) = collection_id {
            if !self.collections.contains_key(id) {
                return Err(format!("[CHECK] background collection '{id}' not found"));
            }
        }
        self.background_set_id = collection_id.map(str::to_string);
        Ok(())
    }

    /// Validates referential integrity + acyclicity (parent chains
    /// and instance links); cycles are `[CHECK]` errors.
    pub fn validate(&self) -> Result<(), String> {
        if !self.collections.is_empty() && !self.collections.contains_key(&self.root_id) {
            return Err(format!("[CHECK] root collection '{}' missing", self.root_id));
        }
        if let Some(bg) = &self.background_set_id {
            if !self.collections.contains_key(bg) {
                return Err(format!("[CHECK] background set collection '{bg}' missing"));
            }
        }
        for col in self.collections.values() {
            if let Some(p) = &col.parent_id {
                if !self.collections.contains_key(p) {
                    return Err(format!("[CHECK] collection '{}' parent '{p}' missing", col.id));
                }
            }
            for child in &col.children {
                if !self.collections.contains_key(child) {
                    return Err(format!("[CHECK] collection '{}' child '{child}' missing", col.id));
                }
            }
            if let Some(t) = &col.instance_of {
                if !self.collections.contains_key(t) {
                    return Err(format!("[CHECK] collection '{}' instance target '{t}' missing", col.id));
                }
            }
            // Parent-chain cycle check.
            let mut seen: HashSet<&str> = HashSet::new();
            let mut cur: Option<&Collection> = Some(col);
            while let Some(c) = cur {
                if !seen.insert(c.id.as_str()) {
                    return Err(format!("[CHECK] collection parent cycle at '{}'", c.id));
                }
                cur = c.parent_id.as_ref().and_then(|p| self.collections.get(p));
            }
            // Instance cycle check.
            let mut seen2: HashSet<&str> = HashSet::new();
            let mut inst = col.instance_of.as_ref().map(|s| s.as_str());
            while let Some(t) = inst {
                if !seen2.insert(t) {
                    return Err(format!("[CHECK] collection instance cycle at '{t}'"));
                }
                inst = self
                    .collections
                    .get(t)
                    .and_then(|c| c.instance_of.as_ref().map(|s| s.as_str()));
            }
        }
        Ok(())
    }

    fn hidden_for(col: &Collection, mode: VisibilityMode) -> bool {
        match mode {
            VisibilityMode::Viewport => col.hide_viewport,
            VisibilityMode::Render => col.hide_render,
            VisibilityMode::Select => col.hide_select,
        }
    }

    /// Resolves visible objects from the root (K-WF1): ancestor
    /// hide flags inherit; instance targets expand with cumulative
    /// offsets. Validates first (`[CHECK]` on dangling links).
    pub fn resolve_objects(&self, mode: VisibilityMode) -> Result<Vec<ResolvedObject>, String> {
        self.validate()?;
        let mut out = Vec::new();
        if self.collections.contains_key(&self.root_id) {
            self.collect(&self.root_id, mode, false, true, [0.0; 3], &mut Vec::new(), &mut out)?;
        }
        Ok(out)
    }

    fn collect(
        &self,
        id: &str,
        mode: VisibilityMode,
        hidden: bool,
        honor_hide: bool,
        offset: [f32; 3],
        stack: &mut Vec<String>,
        out: &mut Vec<ResolvedObject>,
    ) -> Result<(), String> {
        let col = &self.collections[id];
        let hidden = hidden || (honor_hide && Self::hidden_for(col, mode));
        if let Some(target) = &col.instance_of {
            if stack.iter().any(|s| s == target) {
                return Err(format!("[CHECK] collection instance cycle at '{target}'"));
            }
            stack.push(target.clone());
            let inst_offset = add3(offset, col.instance_offset);
            self.collect(target, mode, hidden, true, inst_offset, stack, out)?;
            stack.pop();
        }
        if !hidden {
            for obj in &col.objects {
                out.push(ResolvedObject {
                    entity_id: obj.clone(),
                    collection_id: id.to_string(),
                    offset,
                });
            }
        }
        for child in &col.children {
            self.collect(child, mode, hidden, true, offset, stack, out)?;
        }
        Ok(())
    }

    /// Objects of the passive background set (K-WF1): subtree
    /// collection with descendant `hide_render` honored, but the
    /// set root's own hide flag ignored (it is meant to render as
    /// background). Empty when no background set is configured.
    pub fn background_objects(&self) -> Result<Vec<ResolvedObject>, String> {
        self.validate()?;
        let Some(bg) = &self.background_set_id else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        // The set root's own hide_render is ignored (passive set);
        // descendants still honor theirs.
        self.collect(bg, VisibilityMode::Render, false, false, [0.0; 3], &mut Vec::new(), &mut out)?;
        Ok(out)
    }

    /// Exports a collection subtree as JSON (K-WF1 CollectionExport).
    pub fn export_collection(&self, id: &str) -> Result<serde_json::Value, String> {
        self.validate()?;
        let col = self
            .collections
            .get(id)
            .ok_or_else(|| format!("[CHECK] collection '{id}' not found"))?;
        let mut children = Vec::new();
        for child in &col.children {
            children.push(self.export_collection(child)?);
        }
        Ok(serde_json::json!({
            "name": col.name,
            "objects": col.objects,
            "hideViewport": col.hide_viewport,
            "hideSelect": col.hide_select,
            "hideRender": col.hide_render,
            "instanceOffset": col.instance_offset,
            "children": children,
        }))
    }

    /// Imports an exported subtree under `parent_id` with fresh
    /// ids (K-WF1 CollectionImport); returns the new root id.
    pub fn import_collection(
        &mut self,
        json: &serde_json::Value,
        parent_id: &str,
    ) -> Result<String, String> {
        if !self.collections.contains_key(parent_id) {
            return Err(format!("[CHECK] parent collection '{parent_id}' not found"));
        }
        self.import_node(json, parent_id)
    }

    fn import_node(&mut self, json: &serde_json::Value, parent_id: &str) -> Result<String, String> {
        let name = json
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "[CHECK] imported collection missing string \"name\"".to_string())?
            .to_string();
        let id = self.add_collection(parent_id, &name)?;
        {
            let col = self.get_mut(&id).expect("just inserted");
            if let Some(objs) = json.get("objects").and_then(|v| v.as_array()) {
                for o in objs {
                    if let Some(s) = o.as_str() {
                        if !col.objects.iter().any(|x| x == s) {
                            col.objects.push(s.to_string());
                        }
                    }
                }
            }
            col.hide_viewport = json.get("hideViewport").and_then(|v| v.as_bool()).unwrap_or(false);
            col.hide_select = json.get("hideSelect").and_then(|v| v.as_bool()).unwrap_or(false);
            col.hide_render = json.get("hideRender").and_then(|v| v.as_bool()).unwrap_or(false);
            if let Some(off) = json.get("instanceOffset").and_then(|v| v.as_array()) {
                if off.len() == 3 {
                    col.instance_offset = [
                        off[0].as_f64().unwrap_or(0.0) as f32,
                        off[1].as_f64().unwrap_or(0.0) as f32,
                        off[2].as_f64().unwrap_or(0.0) as f32,
                    ];
                }
            }
        }
        if let Some(children) = json.get("children").and_then(|v| v.as_array()) {
            for child in children {
                self.import_node(child, &id)?;
            }
        }
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tree() -> CollectionTree {
        let mut tree = CollectionTree::new_root("Scene Collection");
        let chars = tree.add_collection("root", "Characters").unwrap();
        let hero = tree.add_collection(&chars, "Hero").unwrap();
        tree.link_object(&hero, "hero_body").unwrap();
        tree.link_object(&hero, "hero_prop").unwrap();
        let env = tree.add_collection("root", "Environment").unwrap();
        tree.link_object(&env, "ground").unwrap();
        let props = tree.add_collection(&env, "Props").unwrap();
        tree.link_object(&props, "crate_1").unwrap();
        tree
    }

    #[test]
    fn visibility_inheritance_modes() {
        let mut tree = sample_tree();
        let chars = tree
            .collections
            .values()
            .find(|c| c.name == "Characters")
            .unwrap()
            .id
            .clone();
        tree.set_hide_render(&chars, true).unwrap();
        let rendered_all = tree.resolve_objects(VisibilityMode::Render).unwrap();
        let rendered: Vec<&str> =
            rendered_all.iter().map(|o| o.entity_id.as_str()).collect();
        assert!(!rendered.contains(&"hero_body"), "hide_render inherits: {rendered:?}");
        assert!(rendered.contains(&"ground"));
        // Viewport still sees it.
        let viewed_all = tree.resolve_objects(VisibilityMode::Viewport).unwrap();
        let viewed: Vec<&str> = viewed_all.iter().map(|o| o.entity_id.as_str()).collect();
        assert!(viewed.contains(&"hero_body"));
        // hide_select only affects Select mode.
        tree.set_hide_select(&chars, true).unwrap();
        let selected_all = tree.resolve_objects(VisibilityMode::Select).unwrap();
        let selected: Vec<&str> =
            selected_all.iter().map(|o| o.entity_id.as_str()).collect();
        assert!(!selected.contains(&"hero_body"));
    }

    #[test]
    fn instancing_offsets_accumulate_and_background() {
        let mut tree = sample_tree();
        let props = tree
            .collections
            .values()
            .find(|c| c.name == "Props")
            .unwrap()
            .id
            .clone();
        let crowd = tree.add_collection("root", "Crowd").unwrap();
        tree.set_instance(&crowd, Some(&props), [10.0, 0.0, 0.0]).unwrap();
        let resolved = tree.resolve_objects(VisibilityMode::Render).unwrap();
        let instanced: Vec<&ResolvedObject> = resolved
            .iter()
            .filter(|o| o.entity_id == "crate_1")
            .collect();
        // Once via Environment/Props (offset 0), once via Crowd instance (offset 10).
        assert_eq!(instanced.len(), 2, "expanded instances: {resolved:?}");
        assert!(instanced.iter().any(|o| o.offset == [10.0, 0.0, 0.0]));
        // Background set resolves its subtree passively.
        let env = tree
            .collections
            .values()
            .find(|c| c.name == "Environment")
            .unwrap()
            .id
            .clone();
        tree.set_background_set(Some(&env)).unwrap();
        tree.set_hide_render(&env, true).unwrap();
        let bg = tree.background_objects().unwrap();
        assert!(bg.iter().any(|o| o.entity_id == "ground"), "bg ignores own hide: {bg:?}");
        assert!(bg.iter().any(|o| o.entity_id == "crate_1"));
    }

    #[test]
    fn validation_cycles_and_links() {
        let mut tree = sample_tree();
        // Duplicate link in same collection.
        let hero = tree
            .collections
            .values()
            .find(|c| c.name == "Hero")
            .unwrap()
            .id
            .clone();
        assert!(tree.link_object(&hero, "hero_body").unwrap_err().contains("already"));
        // Parent cycle constructed directly.
        tree.collections.insert(
            "loop".to_string(),
            Collection::new("loop", "Loop", Some("loop".to_string())),
        );
        assert!(tree.validate().unwrap_err().contains("cycle"));
        tree.collections.remove("loop");
        // Instance cycle.
        let a = tree.add_collection("root", "A").unwrap();
        let b = tree.add_collection("root", "B").unwrap();
        tree.set_instance(&a, Some(&b), [0.0; 3]).unwrap();
        tree.set_instance(&b, Some(&a), [0.0; 3]).unwrap();
        assert!(tree.validate().unwrap_err().contains("instance cycle"));
    }

    #[test]
    fn export_import_roundtrip_and_serde() {
        let tree = sample_tree();
        let exported = tree.export_collection("root").unwrap();
        let mut target = CollectionTree::new_root("Target");
        let new_root = target.import_collection(&exported, "root").unwrap();
        assert_ne!(new_root, "root");
        let names_all = target.resolve_objects(VisibilityMode::Render).unwrap();
        let names: Vec<&str> = names_all.iter().map(|o| o.entity_id.as_str()).collect();
        assert!(names.contains(&"hero_body") && names.contains(&"ground"), "{names:?}");
        // Serde round-trip of the whole tree.
        let json = serde_json::to_string(&tree).unwrap();
        let back: CollectionTree = serde_json::from_str(&json).unwrap();
        assert_eq!(back, tree);
    }
}
