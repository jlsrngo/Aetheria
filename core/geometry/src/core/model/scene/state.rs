//! Scene construction, unit/scalar/asset state, and filesystem import resolution.
use crate::export_opts::ExportSettings;
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use crate::units::Unit;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::types::{Scene, SceneHistory};

impl Scene {
    pub fn new() -> Self {
        Self {
            parts: BTreeMap::new(),
            part_groups: BTreeMap::new(),
            instances: BTreeMap::new(),
            scalars: BTreeMap::new(),
            consumed_operands: BTreeSet::new(),
            last_modified: None,
            history: Box::new(SceneHistory::default()),
            op_counter: 0,
            revision: 0,
            last_rendered_rev: u64::MAX,
            last_exported_rev: u64::MAX,
            unit: Unit::default(),
            export_settings: ExportSettings::default(),
            strict_manifold: false,
            allow_fs_import: true,
            fs_import_root: None,
            fs_import_roots: None,
            max_faces_per_part: 200_000,
            max_statements: 4_096,
            assets: BTreeMap::new(),
            query_notes: Vec::new(),
            eval_warnings: Vec::new(),
        }
    }

    /// Monotonic revision counter bumped whenever scene geometry, units, or rollback/undo state mutates.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Change the model unit as a standalone, undoable edit.
    pub fn set_unit(&mut self, unit: Unit) {
        if self.unit != unit {
            self.push_undo();
            self.unit = unit;
            self.revision += 1;
        }
    }

    /// Record that the current scene revision has been visually rendered (e.g. PNG preview).
    pub fn mark_rendered(&mut self) {
        self.last_rendered_rev = self.revision;
    }

    /// Record that the current scene revision has been exported (e.g. GLB/STEP/3MF/STL/OBJ/SVG/BLEND).
    pub fn mark_exported(&mut self) {
        self.last_exported_rev = self.revision;
    }

    /// Revision number of the most recent recorded render, if any.
    pub fn last_rendered_revision(&self) -> Option<u64> {
        (self.last_rendered_rev != u64::MAX).then_some(self.last_rendered_rev)
    }

    /// Revision number of the most recent recorded export, if any.
    pub fn last_exported_revision(&self) -> Option<u64> {
        (self.last_exported_rev != u64::MAX).then_some(self.last_exported_rev)
    }

    /// True if a render was previously recorded and the scene has mutated since then.
    pub fn is_stale_since_render(&self) -> bool {
        self.last_rendered_revision()
            .is_some_and(|r| r < self.revision)
    }

    /// True if an export was previously recorded and the scene has mutated since then.
    pub fn is_stale_since_export(&self) -> bool {
        self.last_exported_revision()
            .is_some_and(|r| r < self.revision)
    }

    /// Configure multiple allowed root directories for filesystem imports (`load()`/`import()`).
    pub fn set_fs_import_roots(&mut self, roots: Vec<std::path::PathBuf>) {
        self.fs_import_roots = if roots.is_empty() {
            None
        } else {
            Some(roots.into_boxed_slice())
        };
    }

    /// Additional allowed root directories for filesystem imports.
    pub fn fs_import_roots(&self) -> &[std::path::PathBuf] {
        self.fs_import_roots.as_deref().unwrap_or(&[])
    }

    /// Compact verification/export freshness summary for agents and supervising Watchers.
    /// When `only_if_stale` is true, returns `None` unless the scene mutated after a prior render or export.
    pub fn sync_status(&self, only_if_stale: bool) -> Option<String> {
        let stale_r = self.is_stale_since_render();
        let stale_e = self.is_stale_since_export();
        if only_if_stale && !stale_r && !stale_e {
            return None;
        }
        let fmt_slot = |label: &str, rev: Option<u64>| match rev {
            None => format!("{label}=none"),
            Some(r) if r == self.revision => format!("{label}=r{r}(ok)"),
            Some(r) => format!("{label}=r{r}(stale)"),
        };
        Some(format!(
            "sync: rev=r{} {} {}",
            self.revision,
            fmt_slot("render", self.last_rendered_revision()),
            fmt_slot("export", self.last_exported_revision()),
        ))
    }

    /// Persist a scalar variable on the scene (participates in transactional checkpoints, rollbacks, and undo).
    pub fn set_scalar(&mut self, name: impl Into<String>, val: f64) {
        self.scalars.insert(name.into(), val);
    }

    /// Look up a persisted scalar variable on the scene.
    pub fn get_scalar(&self, name: &str) -> Option<f64> {
        self.scalars.get(name).copied()
    }

    /// Borrow all persisted scalar variables on the scene.
    pub fn scalars(&self) -> &BTreeMap<String, f64> {
        &self.scalars
    }

    /// Remove all persisted scalar variables from the scene.
    pub fn clear_scalars(&mut self) {
        self.scalars.clear();
    }

    /// Attach an in-memory binary asset (e.g. `.glb`, `.obj`, `.stl`) for zero-disk `load("name")` in servers/WASM.
    pub fn insert_asset(&mut self, name: impl Into<String>, bytes: Vec<u8>) {
        let key = name.into();
        if !self.assets.contains_key(&key) && self.assets.len() >= 32 {
            if let Some(first) = self.assets.keys().next().cloned() {
                self.assets.remove(&first);
            }
        }
        self.assets.insert(key, bytes);
    }

    /// Load a mesh from attached in-memory assets or (if `allow_fs_import`) from disk,
    /// with an optional explicit `yup` override for `.glb` imports.
    pub fn load_asset_mesh_with_opts(
        &self,
        path_or_key: &str,
        yup: Option<bool>,
    ) -> Result<PolyMesh, String> {
        let ext = Path::new(path_or_key).extension().and_then(|s| s.to_str());
        let mut mesh = if let Some(bytes) = self.assets.get(path_or_key) {
            crate::import::import_mesh_bytes_with_opts(bytes, ext.unwrap_or("glb"), yup)?
        } else {
            crate::import::import_mesh_with_opts(&self.resolve_import_path(path_or_key)?, yup)?
        };
        // glTF positions are always metres (and `.glb` export scales to
        // metres), so convert them back to the scene unit. `.obj`/`.stl`
        // carry no unit and are read as model units, matching their export.
        let is_glb = ext.map_or(self.assets.contains_key(path_or_key), |e| {
            e.eq_ignore_ascii_case("glb")
        });
        let k = self.unit.meters_per_unit();
        if is_glb && k != 1.0 {
            let s = 1.0 / k;
            mesh.scale(Vec3::new(s, s, s));
        }
        Ok(mesh)
    }

    fn resolve_import_path(&self, path_or_key: &str) -> Result<std::path::PathBuf, String> {
        if !self.allow_fs_import {
            return Err(format!(
                "filesystem import disabled in sandboxed mode; upload '{path_or_key}' in request assets"
            ));
        }
        let target = Path::new(path_or_key);
        let extra_roots = self.fs_import_roots();
        if self.fs_import_root.is_none() && extra_roots.is_empty() {
            return Ok(target.to_owned());
        }
        let canon_file = std::fs::canonicalize(target)
            .map_err(|e| format!("cannot resolve import path '{path_or_key}': {e}"))?;
        if let Some(root) = &self.fs_import_root {
            let canon_root = std::fs::canonicalize(root)
                .map_err(|e| format!("invalid filesystem import root '{}': {e}", root.display()))?;
            if canon_file.starts_with(&canon_root) {
                return Ok(canon_file);
            }
            if extra_roots.is_empty() {
                return Err(format!(
                    "filesystem import path '{path_or_key}' escapes allowed directory '{}'",
                    root.display()
                ));
            }
        }
        for root in extra_roots {
            if let Ok(canon_root) = std::fs::canonicalize(root) {
                if canon_file.starts_with(&canon_root) {
                    return Ok(canon_file);
                }
            }
        }
        let list: Vec<String> = self
            .fs_import_root
            .iter()
            .chain(extra_roots.iter())
            .map(|r| r.display().to_string())
            .collect();
        Err(format!(
            "filesystem import path '{path_or_key}' is outside the allowed --root folder(s): {}",
            list.join(", ")
        ))
    }

    /// Read a GLB as named, static CAD parts. Positions use the current scene's unit.
    pub fn load_glb_parts(
        &self,
        path_or_key: &str,
        yup: Option<bool>,
    ) -> Result<Vec<(String, PolyMesh)>, String> {
        let mut parts = if let Some(bytes) = self.assets.get(path_or_key) {
            crate::import::read_glb_parts(bytes, yup)?
        } else {
            let path = self.resolve_import_path(path_or_key)?;
            // Use the same bounded file read as single-part imports.
            crate::import::read_glb_parts_file(&path, yup)?
        };
        let scale = 1.0 / self.unit.meters_per_unit();
        if scale != 1.0 {
            for (_, mesh) in &mut parts {
                mesh.scale(Vec3::new(scale, scale, scale));
            }
        }
        Ok(parts)
    }

    /// Load a mesh from attached in-memory assets or (if `allow_fs_import`) from disk.
    pub fn load_asset_mesh(&self, path_or_key: &str) -> Result<PolyMesh, String> {
        self.load_asset_mesh_with_opts(path_or_key, None)
    }

    pub fn push_note(&mut self, note: impl Into<String>) {
        self.query_notes.push(note.into());
    }

    pub fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.query_notes)
    }

    pub fn push_warning(&mut self, warn: impl Into<String>) {
        self.eval_warnings.push(warn.into());
    }

    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.eval_warnings)
    }
}
