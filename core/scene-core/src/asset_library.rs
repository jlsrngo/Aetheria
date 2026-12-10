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
    entries: BTreeMap<String, AssetCatalogEntry>,
}

impl AssetLibrary {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            entries: BTreeMap::new(),
        }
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
}
