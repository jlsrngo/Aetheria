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

    fn insert_local(
        &mut self,
        local_id: &str,
        payload: serde_json::Value,
        reuse_existing: bool,
    ) -> Result<(), String> {
        if let Some(existing) = self.local.get(local_id) {
            if reuse_existing {
                return Ok(());
            }
            if existing == &payload {
                return Err(format!("[CHECK] local block '{local_id}' already exists (identical payload; use reuse)"));
            }
            return Err(format!("[CHECK] local block '{local_id}' already exists with different payload"));
        }
        self.local.insert(local_id.to_string(), payload);
        Ok(())
    }

    /// Appends (copies) a linked block into the local store under `local_id`,
    /// disconnecting it from future source changes. Existing local ids are
    /// `[CHECK]` errors (K-WF3: no silent overwrite).
    pub fn append<F>(&mut self, id: &str, local_id: impl Into<String>, loader: &F) -> Result<(), String>
    where
        F: Fn(&str, &str) -> Result<serde_json::Value, String>,
    {
        let local_id = local_id.into();
        if local_id.trim().is_empty() {
            return Err("[CHECK] Appended block id must not be empty".into());
        }
        let resolved = self.resolve(id, loader)?;
        self.insert_local(&local_id, resolved, false)
    }

    /// Appends a block plus its transitive `dependencies` (K-WF3
    /// subtree): payloads may declare `"dependencies": ["Name", …]`
    /// naming sibling blocks in the same source file. Dependency
    /// cycles are `[CHECK]` errors. The root lands at `local_id`;
    /// dependencies at `"{local_id}:{name}"`. With
    /// `reuse_existing`, already-present local ids are kept as-is
    /// (Append Reuse dedup).
    pub fn append_subtree<F>(
        &mut self,
        id: &str,
        local_id: impl Into<String>,
        reuse_existing: bool,
        loader: &F,
    ) -> Result<Vec<String>, String>
    where
        F: Fn(&str, &str) -> Result<serde_json::Value, String>,
    {
        let local_id = local_id.into();
        if local_id.trim().is_empty() {
            return Err("[CHECK] Appended block id must not be empty".into());
        }
        let root = self
            .linked
            .get(id)
            .cloned()
            .ok_or_else(|| format!("[CHECK] Unknown linked block '{id}'"))?;
        let mut done: Vec<String> = Vec::new();
        let mut visiting: Vec<String> = Vec::new();
        self.append_node(
            &root.source_file,
            &root.block_name,
            &local_id,
            root.local_override.clone(),
            reuse_existing,
            loader,
            &mut visiting,
            &mut done,
        )?;
        Ok(done)
    }

    #[allow(clippy::too_many_arguments)]
    fn append_node<F>(
        &mut self,
        file: &str,
        name: &str,
        local_id: &str,
        over: Option<serde_json::Value>,
        reuse_existing: bool,
        loader: &F,
        visiting: &mut Vec<String>,
        done: &mut Vec<String>,
    ) -> Result<(), String>
    where
        F: Fn(&str, &str) -> Result<serde_json::Value, String>,
    {
        let key = format!("{file}:{name}");
        if visiting.contains(&key) {
            return Err(format!("[CHECK] dependency cycle at '{key}'"));
        }
        if done.contains(&key) {
            return Ok(());
        }
        visiting.push(key.clone());
        let mut payload = loader(file, name)?;
        if let Some(o) = over {
            payload = shallow_merge(payload, o);
        }
        let deps: Vec<String> = payload
            .get("dependencies")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        self.insert_local(local_id, payload, reuse_existing)?;
        done.push(key.clone());
        for dep in &deps {
            self.append_node(
                file,
                dep,
                &format!("{local_id}:{dep}"),
                None,
                reuse_existing,
                loader,
                visiting,
                done,
            )?;
        }
        visiting.pop();
        Ok(())
    }

    /// Relocates every linked block whose source starts with
    /// `old_prefix` to `new_prefix` (K-WF3); returns the count moved.
    pub fn relocate_source(&mut self, old_prefix: &str, new_prefix: &str) -> usize {
        let mut moved = 0;
        for block in self.linked.values_mut() {
            if let Some(rest) = block.source_file.strip_prefix(old_prefix) {
                block.source_file = format!("{new_prefix}{rest}");
                moved += 1;
            }
        }
        moved
    }

    /// Remaps one linked block to a new source file/block name.
    pub fn remap_block(
        &mut self,
        id: &str,
        new_source_file: &str,
        new_block_name: &str,
    ) -> Result<(), String> {
        if new_source_file.trim().is_empty() || new_block_name.trim().is_empty() {
            return Err("[CHECK] remap needs source file and block name".into());
        }
        let block = self
            .linked
            .get_mut(id)
            .ok_or_else(|| format!("[CHECK] Unknown linked block '{id}'"))?;
        block.source_file = new_source_file.to_string();
        block.block_name = new_block_name.to_string();
        Ok(())
    }

    /// Registers a block with a Blender-style relative source path
    /// (`//…` relative to the referencing file; resolved by
    /// `resolve_with_base`) (K-WF3).
    pub fn link_relative(&mut self, block: LinkedBlock) -> Result<(), String> {
        if !block.source_file.starts_with("//") {
            return Err(format!(
                "[CHECK] relative linked source must start with '//' (got '{}')",
                block.source_file
            ));
        }
        self.link(block)
    }

    /// Resolves a block whose stored source is `//relative/path`
    /// against `base_dir` (K-WF3 `USER_RELPATHS` semantics). Plain
    /// paths pass through unchanged.
    pub fn resolve_with_base<F>(
        &self,
        id: &str,
        base_dir: &str,
        loader: &F,
    ) -> Result<serde_json::Value, String>
    where
        F: Fn(&str, &str) -> Result<serde_json::Value, String>,
    {
        let block = self
            .linked
            .get(id)
            .ok_or_else(|| format!("[CHECK] Unknown linked block '{id}'"))?;
        let effective = resolve_relative_path(&block.source_file, base_dir);
        let source = loader(&effective, &block.block_name)?;
        Ok(match &block.local_override {
            Some(over) => shallow_merge(source, over.clone()),
            None => source,
        })
    }

    /// Make Local (K-WF3): appends the resolved block locally and
    /// unlinks the live reference. Returns the local id.
    pub fn make_local<F>(&mut self, id: &str, loader: &F) -> Result<String, String>
    where
        F: Fn(&str, &str) -> Result<serde_json::Value, String>,
    {
        let resolved = self.resolve(id, loader)?;
        self.insert_local(id, resolved, false)?;
        self.unlink(id);
        Ok(id.to_string())
    }

    /// Make Local for every linked block (K-WF3); returns local ids.
    pub fn make_local_all<F>(&mut self, loader: &F) -> Result<Vec<String>, String>
    where
        F: Fn(&str, &str) -> Result<serde_json::Value, String>,
    {
        let ids: Vec<String> = self.linked.keys().cloned().collect();
        let mut out = Vec::new();
        for id in &ids {
            out.push(self.make_local(id, loader)?);
        }
        Ok(out)
    }

    pub fn local(&self, local_id: &str) -> Option<&serde_json::Value> {
        self.local.get(local_id)
    }

    pub fn local_ids(&self) -> Vec<&str> {
        self.local.keys().map(|s| s.as_str()).collect()
    }

    /// All registered linked blocks, sorted by id (K-WF18 outliner).
    pub fn blocks(&self) -> Vec<&LinkedBlock> {
        self.linked.values().collect()
    }

    pub fn linked_ids(&self) -> Vec<&str> {
        self.linked.keys().map(|s| s.as_str()).collect()
    }
}

/// Resolves a stored source path against a base directory
/// (K-WF3): `//rel/path` joins under `base_dir`; anything else
/// (absolute or plain relative) is returned unchanged.
pub fn resolve_relative_path(source_file: &str, base_dir: &str) -> String {
    match source_file.strip_prefix("//") {
        Some(rel) => {
            let base = base_dir.trim_end_matches(['/', '\\']);
            format!("{base}/{rel}")
        }
        None => source_file.to_string(),
    }
}

/// FNV-1a 64-bit hash (K-WF3 bundle integrity).
pub fn fnv1a64(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in data {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Packs files into one portable bundle (K-WF3 `PackedFile`):
/// magic `AETHPAK1`, LE count, then per file: LE u16 path len,
/// path bytes, LE u64 size, LE u64 FNV-1a hash, raw data.
pub fn pack_files(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"AETHPAK1");
    out.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for (path, data) in files {
        if path.len() > u16::MAX as usize {
            return Err(format!("[CHECK] packed path too long: '{path}'"));
        }
        out.extend_from_slice(&(path.len() as u16).to_le_bytes());
        out.extend_from_slice(path.as_bytes());
        out.extend_from_slice(&(data.len() as u64).to_le_bytes());
        out.extend_from_slice(&fnv1a64(data).to_le_bytes());
        out.extend_from_slice(data);
    }
    Ok(out)
}

/// Unpacks a bundle from `pack_files`, verifying magic, bounds and
/// per-file hashes (`[CHECK]` on any mismatch) (K-WF3).
pub fn unpack_files(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    fn take<'a>(bytes: &'a [u8], pos: &mut usize, n: usize, what: &str) -> Result<&'a [u8], String> {
        if *pos + n > bytes.len() {
            return Err(format!("[CHECK] packed bundle truncated at {what}"));
        }
        let s = &bytes[*pos..*pos + n];
        *pos += n;
        Ok(s)
    }
    if bytes.len() < 12 || &bytes[0..8] != b"AETHPAK1" {
        return Err("[CHECK] not an AETHPAK1 packed bundle".into());
    }
    let mut pos = 8usize;
    let count = u32::from_le_bytes(take(bytes, &mut pos, 4, "count")?.try_into().unwrap());
    let mut out = Vec::new();
    for i in 0..count {
        let plen = u16::from_le_bytes(take(bytes, &mut pos, 2, "path len")?.try_into().unwrap()) as usize;
        let path = String::from_utf8_lossy(take(bytes, &mut pos, plen, "path")?).into_owned();
        let size = u64::from_le_bytes(take(bytes, &mut pos, 8, "size")?.try_into().unwrap()) as usize;
        let hash = u64::from_le_bytes(take(bytes, &mut pos, 8, "hash")?.try_into().unwrap());
        let data = take(bytes, &mut pos, size, "data")?.to_vec();
        if fnv1a64(&data) != hash {
            return Err(format!("[CHECK] packed file '{path}' (entry {i}) hash mismatch"));
        }
        out.push((path, data));
    }
    Ok(out)
}

/// Packs every distinct linked source file of the store through
/// `read_file` into one portable bundle (K-WF3).
pub fn pack_linked_sources<F>(store: &LinkedBlockStore, read_file: &F) -> Result<Vec<u8>, String>
where
    F: Fn(&str) -> Result<Vec<u8>, String>,
{
    let mut seen: Vec<String> = Vec::new();
    for b in store.linked.values() {
        if !seen.contains(&b.source_file) {
            seen.push(b.source_file.clone());
        }
    }
    let mut files = Vec::new();
    for src in seen {
        files.push((src.clone(), read_file(&src)?));
    }
    pack_files(&files)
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

    fn subtree_loader(file: &str, name: &str) -> Result<serde_json::Value, String> {
        match (file, name) {
            ("lib.blend", "Walk") => Ok(json!({"fps": 24, "dependencies": ["Base", "Run"]})),
            ("lib.blend", "Base") => Ok(json!({"fps": 24})),
            ("lib.blend", "Run") => Ok(json!({"fps": 30, "dependencies": ["Base"]})),
            ("lib.blend", "LoopA") => Ok(json!({"dependencies": ["LoopB"]})),
            ("lib.blend", "LoopB") => Ok(json!({"dependencies": ["LoopA"]})),
            _ => Err(format!("[CHECK] not found: {file}:{name}")),
        }
    }

    /// K-WF3: subtree append with reuse dedup, relocate, make-local.
    #[test]
    fn subtree_append_reuse_relocate_make_local() {
        let mut store = LinkedBlockStore::new();
        store
            .link(LinkedBlock {
                id: "walk".into(),
                source_file: "libA/Walk.blend".into(),
                block_name: "Walk".into(),
                local_override: None,
            })
            .unwrap();
        let plain = |file: &str, name: &str| subtree_loader(file, name);
        // Source file must match loader keys: relink under lib.blend via remap.
        store.remap_block("walk", "lib.blend", "Walk").unwrap();
        let ids = store.append_subtree("walk", "walk_local", false, &plain).unwrap();
        assert_eq!(ids.len(), 3, "root Walk + Base + Run (Base deduped): {ids:?}");
        assert!(store.local("walk_local").is_some());
        assert!(store.local("walk_local:Base").is_some());
        assert!(store.local("walk_local:Run").is_some());
        // Reuse: second subtree append with reuse keeps existing.
        let ids2 = store.append_subtree("walk", "walk_local", true, &plain).unwrap();
        assert_eq!(ids2.len(), 3);
        // Conflicting append without reuse errors.
        assert!(store.append_subtree("walk", "walk_local", false, &plain).is_err());
        // Cycle detection.
        store
            .link(LinkedBlock {
                id: "loop".into(),
                source_file: "lib.blend".into(),
                block_name: "LoopA".into(),
                local_override: None,
            })
            .unwrap();
        let err = store.append_subtree("loop", "loop_local", false, &plain).unwrap_err();
        assert!(err.contains("cycle"), "{err}");

        // Relocate + remap.
        assert_eq!(store.relocate_source("lib.blend", "libB"), 2);
        assert_eq!(store.list_by_source("libB").len(), 2);
        store.remap_block("walk", "libC/Walk.blend", "Walk").unwrap();
        assert_eq!(store.linked("walk").unwrap().source_file, "libC/Walk.blend");

        // Make local: linked gone, local kept under same id.
        let by_name = |_file: &str, name: &str| subtree_loader("lib.blend", name);
        store.remap_block("walk", "lib.blend", "Walk").unwrap();
        store.make_local("walk", &by_name).unwrap();
        assert!(!store.is_linked("walk"));
        assert!(store.local("walk").is_some());
        // make_local_all empties the linked store.
        store.make_local_all(&by_name).unwrap();
        assert!(!store.is_linked("loop"));
        assert!(store.local("loop").is_some());
    }

    /// K-WF3: `//` relative paths + PackedFile bundle round-trip/hash.
    #[test]
    fn relative_paths_and_packed_bundle() {
        assert_eq!(resolve_relative_path("//lib/a.blend", "/proj"), "/proj/lib/a.blend");
        assert_eq!(resolve_relative_path("lib/a.blend", "/proj"), "lib/a.blend");
        assert_eq!(resolve_relative_path("/abs/a.blend", "/proj"), "/abs/a.blend");

        let mut store = LinkedBlockStore::new();
        // Non-// rejected by link_relative.
        assert!(store
            .link_relative(LinkedBlock {
                id: "bad".into(),
                source_file: "lib/a.blend".into(),
                block_name: "Walk".into(),
                local_override: None,
            })
            .is_err());
        store
            .link_relative(LinkedBlock {
                id: "rel".into(),
                source_file: "//lib/a.blend".into(),
                block_name: "Walk".into(),
                local_override: None,
            })
            .unwrap();
        let seen = std::cell::RefCell::new(String::new());
        let resolved = store
            .resolve_with_base("rel", "/proj", &|file: &str, name: &str| {
                *seen.borrow_mut() = format!("{file}:{name}");
                Ok(json!({"ok": true}))
            })
            .unwrap();
        assert_eq!(seen.into_inner(), "/proj/lib/a.blend:Walk");
        assert_eq!(resolved["ok"], true);

        // Packed bundle round-trip + hash corruption detection.
        let files = vec![
            ("a.txt".to_string(), b"hello".to_vec()),
            ("dir/b.bin".to_string(), vec![0u8, 1, 2, 255]),
        ];
        let packed = pack_files(&files).unwrap();
        assert_eq!(unpack_files(&packed).unwrap(), files);
        let mut corrupt = packed.clone();
        let last = corrupt.len() - 1;
        corrupt[last] ^= 0xFF;
        assert!(unpack_files(&corrupt).unwrap_err().contains("hash mismatch"));
        assert!(unpack_files(b"junk").is_err());
        assert_eq!(fnv1a64(b""), 0xcbf29ce484222325);

        // pack_linked_sources dedups source files.
        let reader = |path: &str| -> Result<Vec<u8>, String> { Ok(format!("data:{path}").into_bytes()) };
        let bundle = pack_linked_sources(&store, &reader).unwrap();
        let entries = unpack_files(&bundle).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0, "//lib/a.blend");
    }
}
