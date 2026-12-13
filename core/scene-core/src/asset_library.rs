//! Asset library (`scene-core`, roadmap M17) — catalog of reusable production assets
//! (actions, rigs, materials, meshes, masks) organized by catalog paths, mirroring
//! Blender's `asset_system` (asset_library + catalog tree + disk hash service).
//!
//! Assets are registered by id with a content fingerprint; libraries can also be
//! scanned from a directory tree where folder structure becomes the catalog path.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AssetType {
    Action,
    Rig,
    Material,
    Mesh,
    Mask,
    GreasePencil,
    Image,
    Scene,
    Other,
}

impl AssetType {
    /// Classifies by full file name first (compound suffixes like `.action.json`),
    /// falling back to the plain extension.
    pub fn from_file_name(file_name: &str) -> Self {
        let lower = file_name.to_ascii_lowercase();
        if lower.ends_with(".action.json") {
            return AssetType::Action;
        }
        if lower.ends_with(".material.json") || lower.ends_with(".mat.json") {
            return AssetType::Material;
        }
        if lower.ends_with(".mask.json") {
            return AssetType::Mask;
        }
        if lower.ends_with(".gp.json") {
            return AssetType::GreasePencil;
        }
        if lower.ends_with(".rig.json") {
            return AssetType::Rig;
        }
        if lower == "scene.json" {
            return AssetType::Scene;
        }
        let ext = lower.rsplit('.').next().unwrap_or("");
        AssetType::from_extension(ext)
    }

    pub fn from_extension(ext: &str) -> Self {
        match ext.to_ascii_lowercase().as_str() {
            "glb" | "gltf" | "obj" | "stl" | "fbx" | "abc" | "usd" | "usda" => AssetType::Mesh,
            "blend" | "aetheria" | "scene.json" => AssetType::Scene,
            "material.json" | "mat.json" => AssetType::Material,
            "mask.json" => AssetType::Mask,
            "gp.json" => AssetType::GreasePencil,
            "action.json" | "bvh" => AssetType::Action,
            "rig.json" => AssetType::Rig,
            "png" | "jpg" | "jpeg" | "exr" | "hdr" => AssetType::Image,
            _ => AssetType::Other,
        }
    }
}

/// One cataloged asset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetCatalogEntry {
    pub id: String,
    pub name: String,
    pub asset_type: AssetType,
    /// Source file the asset lives in (may be empty for in-memory assets).
    pub source_path: String,
    /// Catalog folder path, e.g. `["Characters", "Hero", "Actions"]`.
    pub catalog_path: Vec<String>,
    pub tags: Vec<String>,
    /// FNV-1a content fingerprint (remote-change detection like Blender's disk hash).
    pub fingerprint: u64,
    /// UUID of the catalog node this entry sits under (K-WF5 `.cats` tree).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_uuid: Option<String>,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub license: String,
    /// Preview thumbnail path (file may not exist yet; carried for UI).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_path: Option<String>,
}

/// The five asset library kinds (K-WF5, Blender asset libraries).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryKind {
    All,
    LocalCurrentFile,
    Essentials,
    #[default]
    UserOnDisk,
    Remote,
}

/// How an asset drag/import materializes (K-WF5 `AssetImportSettings`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetImportMode {
    #[default]
    FollowPreferences,
    Link,
    Append,
    AppendReuse,
}

/// Resolves the effective import mode (K-WF5): FollowPreferences
/// defers to the preference, a nested FollowPreferences means Link.
pub fn effective_import_mode(mode: AssetImportMode, preference: AssetImportMode) -> AssetImportMode {
    match mode {
        AssetImportMode::FollowPreferences => match preference {
            AssetImportMode::FollowPreferences => AssetImportMode::Link,
            other => other,
        },
        other => other,
    }
}

/// One node of the UUID catalog tree (K-WF5 `.cats`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogNode {
    pub uuid: String,
    pub path: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_uuid: Option<String>,
}

/// UUID catalog tree parsed from an Aetheria `.cats` file (K-WF5).
/// Format v1: optional `#` comments, lines
/// `UUID <uuid> | Seg/Sub/Path` (segments `/`-separated).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AssetCatalogTree {
    pub nodes: Vec<CatalogNode>,
}

impl AssetCatalogTree {
    pub fn parse_cats(text: &str) -> Result<Self, String> {
        let mut tree = AssetCatalogTree::default();
        for (i, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some(rest) = line.strip_prefix("UUID ") else {
                return Err(format!("[CHECK] .cats line {} must start with 'UUID '", i + 1));
            };
            let Some((uuid, path)) = rest.split_once('|') else {
                return Err(format!("[CHECK] .cats line {} missing '|' separator", i + 1));
            };
            let uuid = uuid.trim();
            let path: Vec<String> = path.trim().split('/').filter(|s| !s.trim().is_empty()).map(|s| s.trim().to_string()).collect();
            if uuid.is_empty() || path.is_empty() {
                return Err(format!("[CHECK] .cats line {} has empty uuid or path", i + 1));
            }
            tree.register_path(&path, uuid)?;
        }
        Ok(tree)
    }

    /// Registers (or re-registers identically) a catalog path.
    pub fn register_path(&mut self, path: &[String], uuid: &str) -> Result<(), String> {
        if uuid.trim().is_empty() || path.is_empty() {
            return Err("[CHECK] catalog path and UUID must be non-empty".into());
        }
        if let Some(existing) = self.nodes.iter().find(|n| n.uuid == uuid) {
            if existing.path == path {
                return Ok(());
            }
            return Err(format!("[CHECK] catalog UUID '{uuid}' already bound to {:?}", existing.path));
        }
        if self.nodes.iter().any(|n| n.path == path) {
            return Err(format!("[CHECK] catalog path {path:?} already registered"));
        }
        self.nodes.push(CatalogNode {
            uuid: uuid.to_string(),
            path: path.to_vec(),
            parent_uuid: None,
        });
        self.rebuild_parents();
        Ok(())
    }

    fn rebuild_parents(&mut self) {
        let by_path: BTreeMap<Vec<String>, String> = self
            .nodes
            .iter()
            .map(|n| (n.path.clone(), n.uuid.clone()))
            .collect();
        for node in &mut self.nodes {
            node.parent_uuid = if node.path.len() > 1 {
                by_path.get(&node.path[..node.path.len() - 1]).cloned()
            } else {
                None
            };
        }
    }

    pub fn uuid_for_path(&self, path: &[String]) -> Option<&str> {
        self.nodes.iter().find(|n| n.path == path).map(|n| n.uuid.as_str())
    }

    pub fn path_for_uuid(&self, uuid: &str) -> Option<&[String]> {
        self.nodes.iter().find(|n| n.uuid == uuid).map(|n| n.path.as_slice())
    }

    /// Longest registered prefix of `path` (for entry assignment).
    pub fn longest_prefix_uuid(&self, path: &[String]) -> Option<&str> {
        let mut best: Option<&CatalogNode> = None;
        for n in &self.nodes {
            if path.len() >= n.path.len() && path[..n.path.len()] == n.path[..] {
                if best.is_none_or(|b| n.path.len() > b.path.len()) {
                    best = Some(n);
                }
            }
        }
        best.map(|n| n.uuid.as_str())
    }
}

/// Weak (UUID-tolerant) reference to an asset (K-WF5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetWeakReference {
    pub library_name: String,
    pub asset_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_uuid: Option<String>,
    #[serde(default)]
    pub asset_name: String,
}

/// Resolves a weak reference in a library (K-WF5): exact id first,
/// then catalog UUID + asset name (survives id churn after moves).
pub fn resolve_weak_reference<'a>(
    lib: &'a AssetLibrary,
    weak: &AssetWeakReference,
) -> Result<&'a AssetCatalogEntry, String> {
    if let Some(e) = lib.get(&weak.asset_id) {
        return Ok(e);
    }
    if let Some(uuid) = &weak.catalog_uuid {
        if let Some(e) = lib
            .entries
            .values()
            .find(|e| e.catalog_uuid.as_deref() == Some(uuid.as_str()) && e.name == weak.asset_name)
        {
            return Ok(e);
        }
    }
    Err(format!(
        "[CHECK] weak reference '{}' not resolvable in library '{}'",
        weak.asset_id, weak.library_name
    ))
}

/// Quick asset shelf: curated weak references (K-WF5).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AssetShelf {
    pub items: Vec<AssetWeakReference>,
}

impl AssetShelf {
    /// Adds an asset to the shelf (must exist in the library).
    pub fn add(&mut self, lib: &AssetLibrary, asset_id: &str) -> Result<(), String> {
        let entry = lib
            .get(asset_id)
            .ok_or_else(|| format!("[CHECK] shelf asset '{asset_id}' not in library"))?;
        self.items.push(AssetWeakReference {
            library_name: lib.name.clone(),
            asset_id: entry.id.clone(),
            catalog_uuid: entry.catalog_uuid.clone(),
            asset_name: entry.name.clone(),
        });
        Ok(())
    }

    /// Resolved shelf entries in order (unresolvable refs skipped).
    pub fn items_resolved<'a>(&self, lib: &'a AssetLibrary) -> Vec<&'a AssetCatalogEntry> {
        self.items
            .iter()
            .filter_map(|w| resolve_weak_reference(lib, w).ok())
            .collect()
    }
}

/// FNV-1a 64-bit fingerprint used for asset identity/change detection.
pub fn asset_fingerprint(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// A registered asset library: entries indexed by id with catalog/tag search.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AssetLibrary {
    pub name: String,
    #[serde(default)]
    pub kind: LibraryKind,
    entries: BTreeMap<String, AssetCatalogEntry>,
}

impl AssetLibrary {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            kind: LibraryKind::UserOnDisk,
            entries: BTreeMap::new(),
        }
    }

    /// Assigns catalog UUIDs from a `.cats` tree (K-WF5): each
    /// entry gets the longest registered catalog prefix UUID.
    /// Returns how many entries were assigned.
    pub fn assign_catalog_uuids(&mut self, tree: &AssetCatalogTree) -> usize {
        let mut assigned = 0;
        for entry in self.entries.values_mut() {
            if let Some(uuid) = tree.longest_prefix_uuid(&entry.catalog_path) {
                entry.catalog_uuid = Some(uuid.to_string());
                assigned += 1;
            }
        }
        assigned
    }

    /// Disk-hash service (K-WF5): recomputes fingerprints via
    /// `read(source_path)` and returns ids whose content changed.
    pub fn rescan_fingerprints<F>(&mut self, read: &F) -> Vec<String>
    where
        F: Fn(&str) -> Result<Vec<u8>, String>,
    {
        let mut changed = Vec::new();
        for entry in self.entries.values_mut() {
            if entry.source_path.is_empty() {
                continue;
            }
            if let Ok(bytes) = read(&entry.source_path) {
                let fp = asset_fingerprint(&bytes);
                if fp != entry.fingerprint {
                    entry.fingerprint = fp;
                    changed.push(entry.id.clone());
                }
            }
        }
        changed.sort();
        changed
    }

    /// Registers an entry; duplicate ids and empty names/ids are `[CHECK]` errors.
    pub fn register(&mut self, entry: AssetCatalogEntry) -> Result<(), String> {
        if entry.id.trim().is_empty() {
            return Err("[CHECK] Asset id must not be empty".into());
        }
        if entry.name.trim().is_empty() {
            return Err("[CHECK] Asset name must not be empty".into());
        }
        if self.entries.contains_key(&entry.id) {
            return Err(format!("[CHECK] Duplicate asset id '{}'", entry.id));
        }
        self.entries.insert(entry.id.clone(), entry);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&AssetCatalogEntry> {
        self.entries.get(id)
    }

    pub fn remove(&mut self, id: &str) -> Option<AssetCatalogEntry> {
        self.entries.remove(id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn ids(&self) -> Vec<&str> {
        self.entries.keys().map(|s| s.as_str()).collect()
    }

    /// Entries whose catalog path starts with `prefix` (empty prefix = all), sorted by name.
    pub fn list_by_catalog(&self, prefix: &[String]) -> Vec<&AssetCatalogEntry> {
        let mut out: Vec<&AssetCatalogEntry> = self
            .entries
            .values()
            .filter(|e| e.catalog_path.len() >= prefix.len() && e.catalog_path[..prefix.len()] == *prefix)
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        out
    }

    /// All distinct catalog paths present in the library, sorted.
    pub fn catalog_paths(&self) -> Vec<Vec<String>> {
        let mut paths: Vec<Vec<String>> = self
            .entries
            .values()
            .map(|e| e.catalog_path.clone())
            .collect();
        paths.sort();
        paths.dedup();
        paths
    }

    /// Case-insensitive substring search over name, tags, and catalog path segments.
    pub fn search(&self, query: &str) -> Vec<&AssetCatalogEntry> {
        let q = query.trim().to_ascii_lowercase();
        let mut out: Vec<&AssetCatalogEntry> = self
            .entries
            .values()
            .filter(|e| {
                q.is_empty()
                    || e.name.to_ascii_lowercase().contains(&q)
                    || e.tags.iter().any(|t| t.to_ascii_lowercase().contains(&q))
                    || e.catalog_path.iter().any(|c| c.to_ascii_lowercase().contains(&q))
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        out
    }

    /// Entries of one asset type.
    pub fn list_by_type(&self, asset_type: AssetType) -> Vec<&AssetCatalogEntry> {
        self.entries
            .values()
            .filter(|e| e.asset_type == asset_type)
            .collect()
    }

    /// Scans a directory tree: relative folders become catalog paths, file stems become
    /// names, extensions map to asset types, ids derive from the relative path.
    /// Fingerprints are computed from file bytes.
    pub fn scan_directory(&mut self, root: &Path) -> Result<Vec<String>, String> {
        fn walk(
            dir: &Path,
            root: &Path,
            out: &mut Vec<(PathBuf, Vec<String>)>,
            depth: usize,
        ) -> Result<(), String> {
            if depth > 16 {
                return Err("[CHECK] Asset library scan nesting too deep".into());
            }
            let read = std::fs::read_dir(dir)
                .map_err(|e| format!("[CHECK] Cannot read asset directory {}: {e}", dir.display()))?;
            let mut entries: Vec<PathBuf> = read
                .filter_map(|e| e.ok().map(|e| e.path()))
                .collect();
            entries.sort();
            for path in entries {
                if path.is_dir() {
                    walk(&path, root, out, depth + 1)?;
                } else if path.is_file() {
                    let rel = path.strip_prefix(root).unwrap_or(&path);
                    let catalog: Vec<String> = rel
                        .parent()
                        .map(|p| {
                            p.components()
                                .filter_map(|c| match c {
                                    std::path::Component::Normal(s) => {
                                        Some(s.to_string_lossy().into_owned())
                                    }
                                    _ => None,
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    out.push((path, catalog));
                }
            }
            Ok(())
        }

        if !root.is_dir() {
            return Err(format!("[CHECK] Asset library root '{}' is not a directory", root.display()));
        }
        let mut found = Vec::new();
        walk(root, root, &mut found, 0)?;
        let mut registered = Vec::new();
        for (path, catalog) in found {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let file_name = path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let bytes = std::fs::read(&path)
                .map_err(|e| format!("[CHECK] Cannot read asset file {}: {e}", path.display()))?;
            let entry = AssetCatalogEntry {
                id: format!("{}:{}", self.name, rel),
                name: path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| rel.clone()),
                asset_type: AssetType::from_file_name(&file_name),
                source_path: path.to_string_lossy().into_owned(),
                catalog_path: catalog,
                tags: Vec::new(),
                fingerprint: asset_fingerprint(&bytes),
                catalog_uuid: None,
                author: String::new(),
                license: String::new(),
                preview_path: None,
            };
            self.register(entry)?;
            registered.push(rel);
        }
        registered.sort();
        Ok(registered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, name: &str, catalog: &[&str]) -> AssetCatalogEntry {
        AssetCatalogEntry {
            id: id.into(),
            name: name.into(),
            asset_type: AssetType::Action,
            source_path: String::new(),
            catalog_path: catalog.iter().map(|s| s.to_string()).collect(),
            tags: vec!["hero".into()],
            fingerprint: asset_fingerprint(name.as_bytes()),
            catalog_uuid: None,
            author: "aetheria".into(),
            license: "CC0".into(),
            preview_path: None,
        }
    }

    #[test]
    fn register_search_and_catalog_listing() {
        let mut lib = AssetLibrary::new("studio");
        lib.register(entry("a1", "Run Cycle", &["Characters", "Hero", "Actions"])).unwrap();
        lib.register(entry("a2", "Idle Breathing", &["Characters", "Hero", "Actions"])).unwrap();
        let mut mesh_entry = entry("m1", "Hero Mesh", &["Characters", "Hero"]);
        mesh_entry.asset_type = AssetType::Mesh;
        lib.register(mesh_entry).unwrap();

        assert!(lib.register(entry("a1", "Dup", &[])).is_err());
        assert!(lib.register(entry("", "NoId", &[])).is_err());
        assert_eq!(lib.len(), 3);
        assert_eq!(lib.list_by_catalog(&["Characters".into(), "Hero".into(), "Actions".into()]).len(), 2);
        assert_eq!(lib.list_by_catalog(&[]).len(), 3);
        assert_eq!(lib.search("run").len(), 1);
        assert_eq!(lib.search("HERO").len(), 3);
        assert_eq!(lib.catalog_paths().len(), 2);
        assert_eq!(lib.list_by_type(AssetType::Action).len(), 2);
        assert!(lib.remove("a1").is_some());
        assert!(lib.get("a1").is_none());
    }

    #[test]
    fn scan_directory_builds_catalog_from_folders() {
        let root = std::env::temp_dir().join(format!("aetheria_assetlib_test_{}", std::process::id()));
        let actions = root.join("Characters/Hero/Actions");
        std::fs::create_dir_all(&actions).unwrap();
        std::fs::write(actions.join("run.glb"), b"glb-bytes").unwrap();
        std::fs::write(actions.join("idle.action.json"), b"{}").unwrap();
        std::fs::write(root.join("notes.txt"), b"hello").unwrap();

        let mut lib = AssetLibrary::new("testlib");
        let registered = lib.scan_directory(&root).unwrap();
        assert_eq!(registered.len(), 3);
        let by_catalog = lib.list_by_catalog(&["Characters".into(), "Hero".into(), "Actions".into()]);
        assert_eq!(by_catalog.len(), 2);
        assert!(by_catalog.iter().any(|e| e.asset_type == AssetType::Mesh));
        assert!(by_catalog.iter().any(|e| e.asset_type == AssetType::Action));
        // Fingerprint changes with content.
        let before = lib.get("testlib:Characters/Hero/Actions/run.glb").unwrap().fingerprint;
        std::fs::write(actions.join("run.glb"), b"changed").unwrap();
        assert_ne!(asset_fingerprint(b"changed"), before);

        std::fs::remove_dir_all(&root).ok();
        assert!(lib.scan_directory(&root.join("does-not-exist")).is_err());
    }

    /// K-WF5: .cats tree, weak refs, rescan, import modes, shelf.
    #[test]
    fn catalog_tree_weak_refs_and_rescan() {
        let text = "# comment\nUUID u-chars | Characters\nUUID u-hero | Characters/Hero\nUUID u-actions | Characters/Hero/Actions\n";
        let tree = AssetCatalogTree::parse_cats(text).unwrap();
        assert_eq!(tree.nodes.len(), 3);
        assert_eq!(tree.uuid_for_path(&["Characters".into()]), Some("u-chars"));
        let hero = tree.nodes.iter().find(|n| n.uuid == "u-hero").unwrap();
        assert_eq!(hero.parent_uuid.as_deref(), Some("u-chars"));
        assert_eq!(tree.path_for_uuid("u-actions").unwrap(), ["Characters", "Hero", "Actions"].as_slice());
        assert!(AssetCatalogTree::parse_cats("garbage line").is_err());
        assert!(AssetCatalogTree::parse_cats("UUID u-x | A\nUUID u-x | B").is_err());

        let mut lib = AssetLibrary::new("studio");
        assert_eq!(lib.kind, LibraryKind::UserOnDisk);
        let mut e = entry("a1", "Run Cycle", &["Characters", "Hero", "Actions"]);
        e.source_path = "assets/run.json".into();
        e.fingerprint = asset_fingerprint(b"v1");
        lib.register(e).unwrap();
        lib.register(entry("a2", "Idle", &["Characters", "Hero"])).unwrap();
        assert_eq!(lib.assign_catalog_uuids(&tree), 2);
        assert_eq!(lib.get("a1").unwrap().catalog_uuid.as_deref(), Some("u-actions"));
        assert_eq!(lib.get("a2").unwrap().catalog_uuid.as_deref(), Some("u-hero"));

        // Weak ref resolves by id, and by catalog+name after id churn.
        let weak = AssetWeakReference {
            library_name: "studio".into(),
            asset_id: "a1".into(),
            catalog_uuid: Some("u-actions".into()),
            asset_name: "Run Cycle".into(),
        };
        assert_eq!(resolve_weak_reference(&lib, &weak).unwrap().id, "a1");
        let mut lib2 = AssetLibrary::new("studio");
        let mut moved = entry("renamed-id", "Run Cycle", &["Characters", "Hero", "Actions"]);
        moved.catalog_uuid = Some("u-actions".into());
        lib2.register(moved).unwrap();
        assert_eq!(resolve_weak_reference(&lib2, &weak).unwrap().id, "renamed-id");
        let lost = AssetWeakReference { asset_id: "nope".into(), catalog_uuid: None, ..weak.clone() };
        assert!(resolve_weak_reference(&lib2, &lost).is_err());

        // Import mode resolution.
        assert_eq!(effective_import_mode(AssetImportMode::Link, AssetImportMode::Append), AssetImportMode::Link);
        assert_eq!(effective_import_mode(AssetImportMode::FollowPreferences, AssetImportMode::AppendReuse), AssetImportMode::AppendReuse);
        assert_eq!(effective_import_mode(AssetImportMode::FollowPreferences, AssetImportMode::FollowPreferences), AssetImportMode::Link);

        // Shelf add + resolved order, missing skipped.
        let mut shelf = AssetShelf::default();
        shelf.add(&lib, "a2").unwrap();
        assert!(shelf.add(&lib, "ghost").is_err());
        shelf.items.push(AssetWeakReference {
            library_name: "studio".into(),
            asset_id: "ghost".into(),
            catalog_uuid: None,
            asset_name: String::new(),
        });
        assert_eq!(shelf.items_resolved(&lib).len(), 1);

        // Rescan detects changed content only for tracked paths.
        let reader = |path: &str| -> Result<Vec<u8>, String> {
            match path {
                "assets/run.json" => Ok(b"v2".to_vec()),
                _ => Err("missing".into()),
            }
        };
        let changed = lib.rescan_fingerprints(&reader);
        assert_eq!(changed, vec!["a1".to_string()]);
        assert_eq!(lib.rescan_fingerprints(&reader), Vec::<String>::new());
    }
}
