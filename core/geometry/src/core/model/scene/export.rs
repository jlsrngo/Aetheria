//! Scene/part export (GLB/OBJ/STL/3MF/STEP/blend dispatch) and placed-node mapping.
use crate::export_opts::{write_glb_bytes_opts_named, GlbOptions};
use crate::instancing::{GlbSceneOptions, SceneExportNode, Trs};
use crate::invariants::MeshInvariants;
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use std::path::Path;
use std::sync::Arc;

use super::types::{Scene, SceneError};

impl Scene {
    /// Export `mesh` (typically from [`Scene::merged_mesh`]) to in-memory bytes by extension,
    /// using this scene's model unit.
    pub fn export_mesh_bytes(&self, mesh: &PolyMesh, ext: &str) -> Result<Vec<u8>, String> {
        crate::export_opts::export_mesh_bytes_opts(mesh, ext, &self.glb_options(true))
    }

    /// Per-node glTF `extras`: the part's validity and size (in model units) and its export pivot, so a
    /// downstream importer or QA step can trust the asset without re-checking it.
    fn node_extras(&self, mesh: &PolyMesh, inv: &MeshInvariants) -> serde_json::Value {
        serde_json::json!({
            "sculta": {
                "watertight": inv.watertight,
                "non_manifold_edges": inv.non_manifold_edges,
                "components": inv.components,
                "tris": inv.tris,
                "size": inv.size,
                "pivot": mesh.pivot.unwrap_or(self.export_settings.pivot).label(),
            }
        })
    }

    /// glTF writer options for this scene: model unit plus the scene's export settings.
    pub fn glb_options(&self, yup: bool) -> GlbOptions {
        GlbOptions::new(yup, self.unit).with_settings(self.export_settings)
    }

    /// Export the selected or last modified part as GLB, preserving its name.
    /// A scene with only instances is exported as a merged mesh.
    pub fn export_part_glb_bytes(&self, part: Option<&str>) -> Result<Vec<u8>, SceneError> {
        if let Some(name) = part.or_else(|| self.last_part_name()) {
            let mesh = self.get_part(name)?;
            return write_glb_bytes_opts_named(mesh, &self.glb_options(true), name)
                .map_err(SceneError::OpFailed);
        }
        let mesh = self.merged_scene_mesh()?;
        self.export_mesh_bytes(&mesh, "glb")
            .map_err(SceneError::OpFailed)
    }

    /// Export ALL named scene parts and lightweight instances as a hierarchical glTF 2.0 `.glb`
    /// with automatic O(V) structural/geometric deduplication.
    pub fn export_scene_glb_bytes(&self, yup: bool) -> Result<Vec<u8>, SceneError> {
        let opts = GlbSceneOptions {
            yup,
            ..Default::default()
        };
        self.export_scene_glb_bytes_with_options(opts)
    }

    /// Export ALL named scene parts and lightweight instances with explicit `GlbSceneOptions`
    /// (including opt-in `EXT_mesh_gpu_instancing` via the quantized `int4` packaging policy).
    pub fn export_scene_glb_bytes_with_options(
        &self,
        opts: GlbSceneOptions,
    ) -> Result<Vec<u8>, SceneError> {
        // Each part is written relative to its pivot (its own, else the scene default) and its node
        // is moved there, so world placement is unchanged. Instances keep their prototype's origin.
        let prepared: Vec<(Arc<PolyMesh>, crate::math::Vec3)> = self
            .parts
            .values()
            .map(|entry| crate::export_opts::prepare_part(&entry.mesh, &self.export_settings))
            .collect();
        let mut nodes: Vec<SceneExportNode<'_>> = Vec::with_capacity(
            self.parts.len() + self.instances.values().map(Vec::len).sum::<usize>(),
        );
        for (name, (mesh, pivot)) in self.parts.keys().zip(&prepared) {
            nodes.push(SceneExportNode {
                name: name.as_str(),
                group: self.part_groups.get(name).map(String::as_str),
                mesh,
                trs: Trs::from_translation(*pivot),
            });
        }
        for inst_list in self.instances.values() {
            for inst in inst_list {
                nodes.push(SceneExportNode {
                    name: inst.name.as_str(),
                    group: inst.group.as_deref(),
                    mesh: &inst.mesh,
                    trs: inst.trs,
                });
            }
        }
        // Deduplication re-derives each node's transform from a shared prototype, which would move
        // the node origin off the pivot that was asked for, so a scene that uses pivots keeps one
        // mesh per part. Explicit `inst(...)` instances still share their prototype.
        let mut opts = opts;
        if self.export_settings.pivot != crate::mesh::Pivot::Origin
            || self.parts.values().any(|e| e.mesh.pivot.is_some())
        {
            opts.deduplicate = false;
        }
        let glb = crate::export::write_scene_glb_bytes_with_options(&nodes, self.unit, opts)
            .map_err(SceneError::OpFailed)?;
        let extras: Vec<(&str, serde_json::Value)> = self
            .parts
            .iter()
            .map(|(name, entry)| (name.as_str(), self.node_extras(&entry.mesh, &entry.inv)))
            .collect();
        crate::export_opts::add_glb_provenance(&glb, self.unit, &extras)
            .map_err(SceneError::OpFailed)
    }

    /// Iterate named parts followed by lightweight instances, including each world placement.
    pub fn placed_nodes(&self) -> impl Iterator<Item = SceneExportNode<'_>> {
        let parts = self.parts.iter().map(|(name, entry)| SceneExportNode {
            name,
            group: self.part_group(name),
            mesh: &entry.mesh,
            trs: Trs::IDENTITY,
        });
        let instances = self
            .instances
            .values()
            .flatten()
            .map(|inst| SceneExportNode {
                name: &inst.name,
                group: inst.group.as_deref(),
                mesh: &inst.mesh,
                trs: inst.trs,
            });
        parts.chain(instances)
    }

    /// Build a new scene of named meshes by mapping every placed vertex in world space.
    /// Instances become independent parts. Groups and the selected named part are preserved.
    pub fn map_world_vertices(&self, map: impl Fn(Vec3) -> Vec3) -> Self {
        let mut out = Self::new();
        // Coordinate changes preserve face counts. Open meshes must remain available for diagnostics.
        out.strict_manifold = false;
        out.max_faces_per_part = 0;
        out.allow_fs_import = self.allow_fs_import;
        out.fs_import_root = self.fs_import_root.clone();
        out.fs_import_roots = self.fs_import_roots.clone();
        out.max_statements = self.max_statements;
        out.assets = self.assets.clone();
        out.query_notes = self.query_notes.clone();
        out.eval_warnings = self.eval_warnings.clone();
        out.unit = self.unit;

        for node in self.placed_nodes() {
            let mut mesh = node.world_mesh().into_owned();
            for point in &mut mesh.verts {
                *point = map(*point);
            }
            // An instance's generated name can coincide with an existing named part.
            let mut name = node.name.to_owned();
            let mut suffix = 2;
            while out.parts.contains_key(&name) {
                name = format!("{}_{suffix}", node.name);
                suffix += 1;
            }
            if let Some(group) = node.group {
                out.part_groups.insert(name.clone(), group.to_owned());
            }
            out.set_part(name, mesh)
                .expect("face budget and strict manifold checks are disabled");
        }
        if self.last_part_name().is_some() {
            out.last_modified.clone_from(&self.last_modified);
        }
        out.strict_manifold = self.strict_manifold;
        out.max_faces_per_part = self.max_faces_per_part;
        out
    }

    /// Collect every named scene part and transformed lightweight instance for multi-object export.
    fn collect_scene_meshes(
        &self,
    ) -> Result<Vec<(String, std::borrow::Cow<'_, PolyMesh>)>, SceneError> {
        if self.parts.is_empty() && self.instances.is_empty() {
            return Err(SceneError::EmptyScene);
        }
        Ok(self
            .placed_nodes()
            .map(|node| (node.name.to_owned(), node.world_mesh()))
            .collect())
    }

    /// Export ALL named scene parts and lightweight instances to in-memory bytes by extension
    /// (`glb`, `obj`, `stl`, `3mf`, `step`, `stp`, `png`, `svg`).
    pub fn export_scene_bytes(&self, ext: &str) -> Result<Vec<u8>, SceneError> {
        match ext.trim_start_matches('.').to_lowercase().as_str() {
            "glb" => self.export_scene_glb_bytes(true),
            "obj" => {
                let meshes = self.collect_scene_meshes()?;
                let refs: Vec<(&str, &PolyMesh)> = meshes
                    .iter()
                    .map(|(n, m)| (n.as_str(), m.as_ref()))
                    .collect();
                crate::export::write_scene_obj_bytes(&refs).map_err(SceneError::OpFailed)
            }
            "3mf" => {
                let meshes = self.collect_scene_meshes()?;
                let refs: Vec<(&str, &PolyMesh)> = meshes
                    .iter()
                    .map(|(n, m)| (n.as_str(), m.as_ref()))
                    .collect();
                crate::export::write_scene_3mf_bytes_with_unit(&refs, self.unit)
                    .map_err(SceneError::OpFailed)
            }
            "stl" => {
                let merged = self.merged_scene_mesh()?;
                crate::export::write_stl_binary_bytes(&merged).map_err(SceneError::OpFailed)
            }
            "step" | "stp" => {
                let meshes = self.collect_scene_meshes()?;
                let refs: Vec<(&str, &PolyMesh)> = meshes
                    .iter()
                    .map(|(n, m)| (n.as_str(), m.as_ref()))
                    .collect();
                crate::export::write_scene_step_bytes_with_unit(&refs, self.unit)
                    .map_err(SceneError::OpFailed)
            }
            "png" => self.render_preview_scene_bytes(512),
            "svg" => self
                .export_blueprint_svg_scene_string()
                .map(String::into_bytes),
            other => Err(SceneError::OpFailed(format!(
                "unsupported scene export extension '.{other}' (supported: .glb, .obj, .stl, .3mf, .step, .stp, .png, .svg)"
            ))),
        }
    }

    /// Export all named scene parts as a multi-part scene file
    /// (`.glb`, `.blend`, `.obj`, `.3mf`, `.stl`, `.step`, `.stp`, `.png`, `.svg`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn export_scene_path(&self, path: &Path) -> Result<usize, SceneError> {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "blend" => {
                let bytes = self.export_scene_glb_bytes(true)?;
                crate::export::write_blend_from_glb_bytes(&bytes, path)
                    .map_err(SceneError::OpFailed)?;
                let len = std::fs::metadata(path).map(|m| m.len() as usize).unwrap_or(0);
                Ok(len)
            }
            "glb" | "obj" | "3mf" | "stl" | "step" | "stp" | "png" | "svg" => {
                let bytes = self.export_scene_bytes(&ext)?;
                std::fs::write(path, &bytes).map_err(|e| SceneError::OpFailed(e.to_string()))?;
                Ok(bytes.len())
            }
            _ => Err(SceneError::OpFailed(format!(
                "unsupported scene export extension '.{ext}' (supported: .glb, .blend, .obj, .3mf, .stl, .step, .png, .svg)"
            ))),
        }
    }
}
