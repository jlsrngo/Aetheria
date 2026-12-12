//! Pure-CPU, renderer-independent Transactional Forma Session (`forma_lang::session`).
//!
//! Owns sandboxed `crate::core::Scene` construction, 64 KiB / 64K-tri resource caps,
//! copy-on-write script evaluation with rollback, inspection, transactions, and exports.

use crate::lang::workflow::{
    eval_with_critique, inspect_route, tx_dispatch, EvalCritiqueResult, InspectQuery, TxAction,
};
use crate::lang::Dialect;
use crate::core::invariants::MeshInvariants;
use crate::core::mesh::PolyMesh;
use crate::core::scene::SceneTransaction;
use crate::core::{MeshFeatures, Scene};

/// Maximum Forma-Pipe/Compact script size (64 KiB) accepted from untrusted inputs.
pub const MAX_FORMA_SCRIPT_BYTES: usize = 65_536;
/// Maximum total triangles permitted per sandboxed Forma script evaluation.
pub const MAX_GENERATED_TRIS: usize = 65_536;

/// Canonical sandboxed `crate::core::Scene` constructor for all non-test Aetheria code.
/// Disables arbitrary filesystem imports (`allow_fs_import = false`).
pub fn new_sandboxed_forma_scene() -> Scene {
    let mut scene = Scene::new();
    scene.allow_fs_import = false;
    scene.fs_import_root = None;
    scene
}

/// Evaluates a Forma script transactionally on `scene` with script-size and triangle caps.
pub fn eval_sandboxed_script(
    scene: &mut Scene,
    dialect: Dialect,
    code: &str,
    strict: bool,
) -> Result<EvalCritiqueResult, String> {
    if code.len() > MAX_FORMA_SCRIPT_BYTES {
        return Err(format!(
            "[CHECK] Forma script ({} bytes) exceeds 64 KiB sandbox limit ({MAX_FORMA_SCRIPT_BYTES} bytes)",
            code.len()
        ));
    }
    let tx = scene.begin_transaction();
    let res = match eval_with_critique(scene, dialect, code, strict) {
        Ok(r) => r,
        Err(e) => {
            scene.abort_transaction(tx);
            return Err(format!("[CHECK] {e}"));
        }
    };
    let total_tris: usize = res.observation.parts.iter().map(|p| p.1.tris).sum();
    if total_tris > MAX_GENERATED_TRIS {
        scene.abort_transaction(tx);
        return Err(format!(
            "[CHECK] Forma script output ({total_tris} tris) exceeds MAX_GENERATED_TRIS ({MAX_GENERATED_TRIS})"
        ));
    }
    scene.commit_transaction(tx);
    Ok(res)
}

/// Runs a fallible batch of operations on `scene` inside a copy-on-write transaction.
pub fn run_scene_tx<F, T>(scene: &mut Scene, f: F) -> Result<T, String>
where
    F: FnOnce(&mut Scene) -> Result<T, String>,
{
    let tx = scene.begin_transaction();
    match f(scene) {
        Ok(v) => {
            scene.commit_transaction(tx);
            Ok(v)
        }
        Err(e) => {
            scene.abort_transaction(tx);
            Err(e)
        }
    }
}

/// Safely loads a workspace-relative mesh asset into `scene` after verifying no `..` traversal
/// and no symlink escape outside `workspace_root`.
#[cfg(not(target_arch = "wasm32"))]
pub fn insert_workspace_asset_into(
    scene: &mut Scene,
    workspace_root: &std::path::Path,
    rel_path: &str,
) -> Result<(), String> {
    let trimmed = rel_path.trim();
    if trimmed.is_empty()
        || trimmed.contains("..")
        || std::path::Path::new(trimmed).is_absolute()
    {
        return Err(format!(
            "[CHECK] asset path '{}' escapes isolated workspace",
            rel_path
        ));
    }
    let canon_root = std::fs::canonicalize(workspace_root)
        .map_err(|e| format!("[CHECK] invalid workspace root: {e}"))?;
    let canon_file = std::fs::canonicalize(workspace_root.join(trimmed))
        .map_err(|e| format!("[CHECK] cannot resolve asset '{}': {e}", trimmed))?;
    if !canon_file.starts_with(&canon_root) {
        return Err(format!(
            "[CHECK] symlink/path '{}' escapes isolated workspace",
            rel_path
        ));
    }
    let bytes = std::fs::read(&canon_file)
        .map_err(|e| format!("[CHECK] failed reading asset '{}': {e}", trimmed))?;
    scene.insert_asset(trimmed, bytes);
    Ok(())
}

/// Exports the active part or whole scene to a `.blend` file via local Blender CLI.
#[cfg(not(target_arch = "wasm32"))]
pub fn export_scene_blend_to_path(
    scene: &mut Scene,
    part: Option<&str>,
    is_scene: bool,
    out_abs: &std::path::Path,
) -> Result<usize, String> {
    let glb = if is_scene {
        scene
            .export_scene_glb_bytes(true)
            .map_err(|e| format!("[CHECK] {e}"))?
    } else {
        let mesh = scene.merged_mesh(part).map_err(|e| format!("[CHECK] {e}"))?;
        scene
            .export_mesh_bytes(&mesh, "glb")
            .map_err(|e| format!("[CHECK] {e}"))?
    };
    crate::core::export::write_blend_from_glb_bytes(&glb, out_abs)
        .map_err(|e| format!("[CHECK] {e}"))?;
    scene.mark_exported();
    let len = std::fs::metadata(out_abs)
        .map_err(|e| format!("[CHECK] .blend not written: {e}"))?
        .len() as usize;
    Ok(len)
}

/// Renderer-independent transactional modeling session backed by `crate::core::Scene`.
#[derive(Clone)]
pub struct FormaSession {
    pub scene: Scene,
}

impl Default for FormaSession {
    fn default() -> Self {
        Self::new()
    }
}

impl FormaSession {
    pub fn new() -> Self {
        Self {
            scene: new_sandboxed_forma_scene(),
        }
    }

    pub fn from_scene(scene: Scene) -> Self {
        Self { scene }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn insert_workspace_asset(
        &mut self,
        workspace_root: &std::path::Path,
        rel_path: &str,
    ) -> Result<(), String> {
        insert_workspace_asset_into(&mut self.scene, workspace_root, rel_path)
    }

    pub fn set_poly_part(&mut self, name: &str, poly: PolyMesh) -> Result<MeshInvariants, String> {
        self.scene
            .set_part(name, poly)
            .map_err(|e| format!("[CHECK] {e}"))
    }

    /// Audit B4: in-place vertex-position update of a stored part
    /// (sculpt-dab fast path; no full-mesh clone). See
    /// `Scene::update_part_verts`.
    pub fn update_poly_verts(
        &mut self,
        name: &str,
        deltas: &[(usize, crate::core::math::Vec3)],
    ) -> Result<MeshInvariants, String> {
        self.scene
            .update_part_verts(name, deltas)
            .map_err(|e| format!("[CHECK] {e}"))
    }

    pub fn get_poly_part(&self, name: &str) -> Result<std::sync::Arc<PolyMesh>, String> {
        self.scene
            .get_part(name)
            .cloned()
            .map_err(|e| format!("[CHECK] {e}"))
    }

    pub fn part_names(&self) -> Vec<String> {
        self.scene.part_names()
    }

    pub fn export_scene_glb_bytes(&self) -> Result<Vec<u8>, String> {
        self.scene
            .export_scene_glb_bytes(true)
            .map_err(|e| format!("[CHECK] {e}"))
    }

    pub fn export_scene_preview_png_bytes(&self, size: usize) -> Result<Vec<u8>, String> {
        let poly = self
            .scene
            .merged_scene_mesh()
            .map_err(|e| format!("[CHECK] {e}"))?;
        crate::core::render::render_quad_png_bytes(&poly, size).map_err(|e| format!("[CHECK] {e}"))
    }

    pub fn eval_script(
        &mut self,
        dialect: Dialect,
        code: &str,
        strict: bool,
    ) -> Result<EvalCritiqueResult, String> {
        eval_sandboxed_script(&mut self.scene, dialect, code, strict)
    }

    pub fn inspect(&self, query: InspectQuery<'_>) -> Result<String, String> {
        inspect_route(&self.scene, query).map_err(|e| format!("[CHECK] {e}"))
    }

    pub fn features(&self, part: Option<&str>) -> Result<(&str, &MeshFeatures), String> {
        self.scene
            .features(part)
            .map_err(|e| format!("[CHECK] {e}"))
    }

    pub fn tx(&mut self, action: TxAction<'_>) -> Result<String, String> {
        let is_reset = matches!(action, TxAction::Reset);
        let out = tx_dispatch(&mut self.scene, action).map_err(|e| format!("[CHECK] {e}"))?;
        if is_reset {
            self.scene = new_sandboxed_forma_scene();
        }
        Ok(out)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn export_blend_to_path(
        &mut self,
        part: Option<&str>,
        is_scene: bool,
        out_abs: &std::path::Path,
    ) -> Result<usize, String> {
        export_scene_blend_to_path(&mut self.scene, part, is_scene, out_abs)
    }

    pub fn export_target(
        &mut self,
        target: crate::lang::workflow::ExportTarget<'_>,
    ) -> Result<(String, Vec<u8>, Option<String>), String> {
        crate::lang::workflow::export_target_bytes(&mut self.scene, target)
            .map_err(|e| format!("[CHECK] {e}"))
    }

    pub fn begin_transaction(&mut self) -> SceneTransaction {
        self.scene.begin_transaction()
    }

    pub fn commit_transaction(&mut self, tx: SceneTransaction) {
        self.scene.commit_transaction(tx);
    }

    pub fn abort_transaction(&mut self, tx: SceneTransaction) {
        self.scene.abort_transaction(tx);
    }

    pub fn run_transactional<F, T>(&mut self, f: F) -> Result<T, String>
    where
        F: FnOnce(&mut Scene) -> Result<T, String>,
    {
        run_scene_tx(&mut self.scene, f)
    }

    pub fn apply_boolean_tx(
        &mut self,
        target: &str,
        tool: &str,
        op: crate::core::boolean::BoolOp,
        keep_tool: bool,
    ) -> Result<MeshInvariants, String> {
        self.run_transactional(|scene| {
            scene
                .boolean_parts(target, tool, op, keep_tool)
                .map_err(|e| format!("[CHECK] {e}"))
        })
    }
}
