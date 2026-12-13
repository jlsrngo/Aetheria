//! Project persistence: schema versioning + migrator, autosave
//! rotation with crash recovery, `//` relative paths, and a
//! generic multi-step undo stack (`scene_core::persistence`,
//! K-WF17; Blender `blenloader` versioning + `USER_AUTOSAVE` +
//! `USER_RELPATHS` + undo system semantics at the data layer).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Current on-disk schema version (K-WF17).
pub const CURRENT_SCHEMA_VERSION: u32 = 3;

/// Migrates a project document to `CURRENT_SCHEMA_VERSION`
/// (K-WF17 versioning): missing version is treated as v1;
/// v1→v2 adds `entityParents`, v2→v3 adds a default `stripStack`.
/// Documents newer than current are `[CHECK]` errors.
pub fn migrate_document(mut doc: Value) -> Result<Value, String> {
    let mut version = doc
        .get("schemaVersion")
        .and_then(|v| v.as_u64())
        .unwrap_or(1) as u32;
    if version > CURRENT_SCHEMA_VERSION {
        return Err(format!(
            "[CHECK] document schema version {version} is newer than supported {CURRENT_SCHEMA_VERSION}"
        ));
    }
    if !doc.is_object() {
        return Err("[CHECK] project document must be a JSON object".into());
    }
    while version < CURRENT_SCHEMA_VERSION {
        match version {
            1 => {
                // v1 -> v2: entityParents introduced.
                if let Some(obj) = doc.as_object_mut() {
                    obj.entry("entityParents").or_insert_with(|| json!({}));
                }
            }
            2 => {
                // v2 -> v3: stripStack introduced with safe defaults.
                if let Some(obj) = doc.as_object_mut() {
                    obj.entry("stripStack").or_insert_with(|| {
                        json!({"strips": [], "channels": [], "proxyScale": "full"})
                    });
                }
            }
            _ => unreachable!("version bounded by loop guard"),
        }
        version += 1;
    }
    if let Some(obj) = doc.as_object_mut() {
        obj.insert("schemaVersion".to_string(), json!(CURRENT_SCHEMA_VERSION));
    }
    Ok(doc)
}

/// Validates a project slug (no separators / traversal) (K-WF17).
fn check_slug(slug: &str) -> Result<(), String> {
    if slug.is_empty()
        || slug.contains(['/', '\\', '.'])
        || !slug.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!("[CHECK] invalid project slug '{slug}'"));
    }
    Ok(())
}

/// Autosave directory for a workspace (`<ws>/autosave/`, K-WF17).
pub fn autosave_dir(workspace: &Path) -> PathBuf {
    workspace.join("autosave")
}

/// Current autosave file for a project slug.
pub fn autosave_path(workspace: &Path, slug: &str) -> Result<PathBuf, String> {
    check_slug(slug)?;
    Ok(autosave_dir(workspace).join(format!("{slug}.json")))
}

fn backup_path(workspace: &Path, slug: &str, n: usize) -> PathBuf {
    autosave_dir(workspace).join(format!("{slug}.bak{n}.json"))
}

/// Saves a document with rotation (K-WF17 autosave timer target):
/// current → `.bak1` → `.bak2` … keeping `keep` backups, written
/// atomically (tmp + rename). Returns the current path.
pub fn save_autosave(
    workspace: &Path,
    slug: &str,
    doc: &Value,
    keep: usize,
) -> Result<PathBuf, String> {
    check_slug(slug)?;
    if keep == 0 {
        return Err("[CHECK] autosave keep count must be >= 1".into());
    }
    let dir = autosave_dir(workspace);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("[CHECK] autosave dir {} failed: {e}", dir.display()))?;
    let current = autosave_path(workspace, slug)?;
    // Rotate backups oldest-first so nothing is clobbered early.
    for n in (1..keep).rev() {
        let src = backup_path(workspace, slug, n);
        if src.exists() {
            let dst = backup_path(workspace, slug, n + 1);
            let _ = std::fs::remove_file(&dst);
            std::fs::rename(&src, &dst)
                .map_err(|e| format!("[CHECK] autosave rotate failed: {e}"))?;
        }
    }
    if current.exists() && keep >= 1 {
        let dst = backup_path(workspace, slug, 1);
        let _ = std::fs::remove_file(&dst);
        std::fs::rename(&current, &dst)
            .map_err(|e| format!("[CHECK] autosave rotate current failed: {e}"))?;
    }
    let text = serde_json::to_string_pretty(doc)
        .map_err(|e| format!("[CHECK] autosave serialize failed: {e}"))?;
    let tmp = current.with_extension("json.tmp");
    std::fs::write(&tmp, text)
        .map_err(|e| format!("[CHECK] autosave write {} failed: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &current)
        .map_err(|e| format!("[CHECK] autosave rename failed: {e}"))?;
    Ok(current)
}

/// Crash recovery (K-WF17 `quit/recover`): loads the current
/// autosave, falling back to `.bak1`, `.bak2`, …; the document is
/// migrated to the current schema before returning.
pub fn load_autosave(workspace: &Path, slug: &str) -> Result<Value, String> {
    check_slug(slug)?;
    let mut candidates = vec![autosave_path(workspace, slug)?];
    for n in 1..=8 {
        candidates.push(backup_path(workspace, slug, n));
    }
    for path in &candidates {
        if path.exists() {
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("[CHECK] autosave read {} failed: {e}", path.display()))?;
            let doc: Value = serde_json::from_str(&text)
                .map_err(|e| format!("[CHECK] autosave parse {} failed: {e}", path.display()))?;
            return migrate_document(doc);
        }
    }
    Err(format!("[CHECK] no autosave found for project '{slug}'"))
}

/// Converts an absolute in-workspace path to `//relative` form
/// (K-WF17 `USER_RELPATHS`); escaping paths are `[CHECK]`.
pub fn to_relative_path(abs: &Path, workspace: &Path) -> Result<String, String> {
    match abs.strip_prefix(workspace) {
        Ok(rel) => Ok(format!("//{}", rel.to_string_lossy().replace('\\', "/"))),
        Err(_) => Err(format!(
            "[CHECK] path {} escapes workspace {}",
            abs.display(),
            workspace.display()
        )),
    }
}

/// Resolves a `//relative` (or plain relative) path against the
/// workspace; absolute paths pass through (K-WF17).
pub fn from_relative_path(rel: &str, workspace: &Path) -> PathBuf {
    if let Some(rest) = rel.strip_prefix("//") {
        workspace.join(rest.replace('/', std::path::MAIN_SEPARATOR_STR))
    } else {
        let p = PathBuf::from(rel);
        if p.is_absolute() {
            p
        } else {
            workspace.join(p)
        }
    }
}

/// Generic multi-step undo stack (K-WF17 `UndoSystem` data layer):
/// `push` records a state (clearing redo), `undo`/`redo` swap the
/// current state with the stacks. Oldest states evict past capacity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UndoStack<T: Clone> {
    undo_stack: Vec<T>,
    redo_stack: Vec<T>,
    capacity: usize,
}

impl<T: Clone> Default for UndoStack<T> {
    fn default() -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            capacity: 64,
        }
    }
}

impl<T: Clone> UndoStack<T> {
    pub fn new(capacity: usize) -> Result<Self, String> {
        if capacity == 0 {
            return Err("[CHECK] undo capacity must be > 0".into());
        }
        Ok(Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            capacity,
        })
    }

    pub fn push(&mut self, state: T) {
        self.undo_stack.push(state);
        self.redo_stack.clear();
        while self.undo_stack.len() > self.capacity {
            self.undo_stack.remove(0);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn len(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn is_empty(&self) -> bool {
        self.undo_stack.is_empty()
    }

    /// Steps back: pops the previous state, parking `current` on
    /// the redo stack. Returns `None` at the bottom.
    pub fn undo(&mut self, current: T) -> Option<T> {
        let prev = self.undo_stack.pop()?;
        self.redo_stack.push(current);
        Some(prev)
    }

    /// Steps forward symmetrically to `undo`.
    pub fn redo(&mut self, current: T) -> Option<T> {
        let next = self.redo_stack.pop()?;
        self.undo_stack.push(current);
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_chain_and_future_rejection() {
        let v1 = json!({"schemaVersion": 1, "collections": {"root": {}}});
        let migrated = migrate_document(v1).unwrap();
        assert_eq!(migrated["schemaVersion"], CURRENT_SCHEMA_VERSION);
        assert!(migrated.get("entityParents").is_some());
        assert_eq!(migrated["stripStack"]["proxyScale"], "full");
        assert!(migrated.get("collections").is_some());
        // Missing version treated as v1.
        let unversioned = migrate_document(json!({"collections": {}})).unwrap();
        assert_eq!(unversioned["schemaVersion"], CURRENT_SCHEMA_VERSION);
        // v3 passthrough keeps existing data.
        let v3 = json!({"schemaVersion": 3, "entityParents": {"a": null}, "stripStack": {"strips": [1]}});
        let kept = migrate_document(v3.clone()).unwrap();
        assert_eq!(kept, v3);
        // Future + non-object rejected.
        assert!(migrate_document(json!({"schemaVersion": 99})).unwrap_err().contains("newer"));
        assert!(migrate_document(json!([1, 2, 3])).is_err());
    }

    #[test]
    fn autosave_rotation_and_recovery() {
        let ws = std::env::temp_dir().join(format!("aetheria_autosave_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        assert!(save_autosave(&ws, "../evil", &json!({}), 2).is_err());
        assert!(save_autosave(&ws, "proj", &json!({}), 0).is_err());
        save_autosave(&ws, "proj", &json!({"schemaVersion": 3, "v": 1}), 2).unwrap();
        save_autosave(&ws, "proj", &json!({"schemaVersion": 3, "v": 2}), 2).unwrap();
        let cur = autosave_path(&ws, "proj").unwrap();
        assert_eq!(load_autosave(&ws, "proj").unwrap()["v"], 2);
        save_autosave(&ws, "proj", &json!({"schemaVersion": 3, "v": 3}), 2).unwrap();
        assert_eq!(load_autosave(&ws, "proj").unwrap()["v"], 3);
        // Crash recovery: current lost -> newest backup wins.
        std::fs::remove_file(&cur).unwrap();
        assert_eq!(load_autosave(&ws, "proj").unwrap()["v"], 2);
        // Old-schema autosave migrates on load.
        std::fs::write(&cur, r#"{"schemaVersion":1,"collections":{}}"#).unwrap();
        let loaded = load_autosave(&ws, "proj").unwrap();
        assert_eq!(loaded["schemaVersion"], CURRENT_SCHEMA_VERSION);
        assert!(loaded.get("stripStack").is_some());
        assert!(load_autosave(&ws, "never-saved").is_err());
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn relative_paths_and_undo_stack() {
        let ws = Path::new("/proj");
        assert_eq!(to_relative_path(Path::new("/proj/assets/a.json"), ws).unwrap(), "//assets/a.json");
        assert!(to_relative_path(Path::new("/elsewhere/a.json"), ws).is_err());
        assert_eq!(
            from_relative_path("//assets/a.json", ws),
            Path::new("/proj/assets/a.json")
        );
        assert_eq!(from_relative_path("/abs/a.json", ws), Path::new("/abs/a.json"));

        assert!(UndoStack::<i32>::new(0).is_err());
        let mut undo = UndoStack::new(2).unwrap();
        assert!(!undo.can_undo());
        undo.push(1);
        undo.push(2);
        undo.push(3); // evicts 1 (capacity 2)
        assert_eq!(undo.len(), 2);
        assert_eq!(undo.undo(99), Some(3));
        assert_eq!(undo.undo(3), Some(2));
        assert_eq!(undo.undo(2), None, "bottom reached (1 evicted)");
        assert!(undo.can_redo());
        assert_eq!(undo.redo(2), Some(3));
        undo.push(50);
        assert!(!undo.can_redo(), "push clears redo");
    }
}
