//! Linked datablocks (`scene-core`, roadmap M18) — references to datablocks living in
//! external files (Blender linked libraries / append semantics): a linked block points
//! at `(source_file, block_name)` and resolves through a caller-supplied loader;
//! optional local overrides shallow-merge over the source payload. Appending copies
//! the resolved payload into a local owned store disconnected from the source — the
//! distinction Blender makes between linking (live reference) and appending (copy).
//!
//! Payloads are generic JSON values so any datablock kind (actions, rigs, materials,
//! masks, GP datablocks) can be linked without this module knowing its schema.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A live reference to a datablock in an external source file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedBlock {
    pub id: String,
    pub source_file: String,
    pub block_name: String,
    /// Local override object shallow-merged over the resolved source payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_override: Option<serde_json::Value>,
}

/// Store of linked blocks plus appended (copied) local blocks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LinkedBlockStore {
    linked: BTreeMap<String, LinkedBlock>,
    /// Appended copies owned locally, keyed by local id.
    local: BTreeMap<String, serde_json::Value>,
}

fn shallow_merge(base: serde_json::Value, over: serde_json::Value) -> serde_json::Value {
    match (base, over) {
        (serde_json::Value::Object(mut b), serde_json::Value::Object(o)) => {
            for (k, v) in o {
                b.insert(k, v);
            }
            serde_json::Value::Object(b)
        }
        (_, over) => over,
    }
}

impl LinkedBlockStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a linked block reference.
    pub fn link(&mut self, block: LinkedBlock) -> Result<(), String> {
        if block.id.trim().is_empty() {
            return Err("[CHECK] Linked block id must not be empty".into());
        }
        if block.source_file.trim().is_empty() || block.block_name.trim().is_empty() {
            return Err("[CHECK] Linked block needs source file and block name".into());
        }
        if self.linked.contains_key(&block.id) {
            return Err(format!("[CHECK] Duplicate linked block id '{}'", block.id));
        }
        self.linked.insert(block.id.clone(), block);
        Ok(())
    }

    pub fn unlink(&mut self, id: &str) -> Option<LinkedBlock> {
        self.linked.remove(id)
    }

    pub fn linked(&self, id: &str) -> Option<&LinkedBlock> {
        self.linked.get(id)
    }

    pub fn is_linked(&self, id: &str) -> bool {
        self.linked.contains_key(id)
    }

    /// Ids of blocks linked from one source file, sorted.
    pub fn list_by_source(&self, source_file: &str) -> Vec<String> {
        self.linked
            .values()
            .filter(|b| b.source_file == source_file)
            .map(|b| b.id.clone())
            .collect()
    }

    /// Resolves a linked block through `loader(source_file, block_name)`, applying the
    /// local override (shallow merge) when present.
    pub fn resolve<F>(&self, id: &str, loader: &F) -> Result<serde_json::Value, String>
    where
        F: Fn(&str, &str) -> Result<serde_json::Value, String>,
    {
        let block = self
            .linked
            .get(id)
            .ok_or_else(|| format!("[CHECK] Unknown linked block '{id}'"))?;
        let source = loader(&block.source_file, &block.block_name)?;
        Ok(match &block.local_override {
            Some(over) => shallow_merge(source, over.clone()),
            None => source,
        })
    }

    /// Appends (copies) a linked block into the local store under `local_id`,
    /// disconnecting it from future source changes.
    pub fn append<F>(&mut self, id: &str, local_id: impl Into<String>, loader: &F) -> Result<(), String>
    where
        F: Fn(&str, &str) -> Result<serde_json::Value, String>,
    {
        let local_id = local_id.into();
        if local_id.trim().is_empty() {
            return Err("[CHECK] Appended block id must not be empty".into());
        }
        let resolved = self.resolve(id, loader)?;
        self.local.insert(local_id, resolved);
        Ok(())
    }

    pub fn local(&self, local_id: &str) -> Option<&serde_json::Value> {
        self.local.get(local_id)
    }

    pub fn local_ids(&self) -> Vec<&str> {
        self.local.keys().map(|s| s.as_str()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn loader(file: &str, name: &str) -> Result<serde_json::Value, String> {
        match (file, name) {
            ("lib.blend", "Walk") => Ok(json!({"fps": 24, "keys": [1, 2, 3], "loop": true})),
            ("lib.blend", "Run") => Ok(json!({"fps": 30, "keys": [1, 2]})),
            _ => Err(format!("[CHECK] not found: {file}:{name}")),
        }
    }

    #[test]
    fn link_resolve_override_and_append_semantics() {
        let mut store = LinkedBlockStore::new();
        store
            .link(LinkedBlock {
                id: "walk".into(),
                source_file: "lib.blend".into(),
                block_name: "Walk".into(),
                local_override: Some(json!({"fps": 60})),
            })
            .unwrap();
        assert!(store.is_linked("walk"));
        assert_eq!(store.list_by_source("lib.blend"), vec!["walk".to_string()]);

        // Override shallow-merges: fps replaced, keys/loop preserved.
        let resolved = store.resolve("walk", &loader).unwrap();
        assert_eq!(resolved["fps"], 60);
        assert_eq!(resolved["loop"], true);

        // Append copies the resolved value locally, disconnected from the source.
        store.append("walk", "walk_local", &loader).unwrap();
        assert_eq!(store.local("walk_local"), Some(&resolved));

        // Unlinking does not affect the appended copy.
        assert!(store.unlink("walk").is_some());
        assert!(store.local("walk_local").is_some());
        assert!(store.resolve("walk", &loader).is_err());
    }

    #[test]
    fn invalid_links_are_rejected() {
        let mut store = LinkedBlockStore::new();
        assert!(store
            .link(LinkedBlock {
                id: "".into(),
                source_file: "f".into(),
                block_name: "b".into(),
                local_override: None,
            })
            .is_err());
        assert!(store
            .link(LinkedBlock {
                id: "x".into(),
                source_file: "".into(),
                block_name: "b".into(),
                local_override: None,
            })
            .is_err());
        store
            .link(LinkedBlock {
                id: "x".into(),
                source_file: "lib.blend".into(),
                block_name: "Run".into(),
                local_override: None,
            })
            .unwrap();
        assert!(store
            .link(LinkedBlock {
                id: "x".into(),
                source_file: "lib.blend".into(),
                block_name: "Run".into(),
                local_override: None,
            })
            .is_err());
        assert!(store.append("x", "", &loader).is_err());
    }
}
