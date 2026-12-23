use std::path::Path;

use super::types::{Scene, SceneError};

impl Scene {
    pub fn render_preview(
        &self,
        path: &Path,
        part_opt: Option<&str>,
        size: usize,
    ) -> Result<(), SceneError> {
        let mesh = self.merged_mesh(part_opt)?;
        crate::render::render_quad_png(&mesh, path, size).map_err(SceneError::OpFailed)
    }

    pub fn render_preview_view(
        &self,
        path: &Path,
        part_opt: Option<&str>,
        size: usize,
        view: &str,
    ) -> Result<(), SceneError> {
        let mesh = self.merged_mesh(part_opt)?;
        crate::render::render_view_png(&mesh, path, size, view).map_err(SceneError::OpFailed)
    }

    pub fn render_preview_scene(&self, path: &Path, size: usize) -> Result<(), SceneError> {
        let mesh = self.merged_scene_mesh()?;
        crate::render::render_quad_png(&mesh, path, size).map_err(SceneError::OpFailed)
    }

    pub fn render_preview_scene_view(
        &self,
        path: &Path,
        size: usize,
        view: &str,
    ) -> Result<(), SceneError> {
        let mesh = self.merged_scene_mesh()?;
        crate::render::render_view_png(&mesh, path, size, view).map_err(SceneError::OpFailed)
    }

    pub fn render_preview_view_bytes(
        &self,
        part_opt: Option<&str>,
        size: usize,
        view: &str,
    ) -> Result<Vec<u8>, SceneError> {
        let mesh = self.merged_mesh(part_opt)?;
        crate::render::render_view_png_bytes(&mesh, size, view).map_err(SceneError::OpFailed)
    }

    pub fn render_preview_scene_bytes(&self, size: usize) -> Result<Vec<u8>, SceneError> {
        let mesh = self.merged_scene_mesh()?;
        crate::render::render_quad_png_bytes(&mesh, size).map_err(SceneError::OpFailed)
    }

    pub fn render_preview_scene_view_bytes(
        &self,
        size: usize,
        view: &str,
    ) -> Result<Vec<u8>, SceneError> {
        let mesh = self.merged_scene_mesh()?;
        crate::render::render_view_png_bytes(&mesh, size, view).map_err(SceneError::OpFailed)
    }

    pub fn export_blueprint_svg(
        &self,
        path: &Path,
        part_opt: Option<&str>,
    ) -> Result<(), SceneError> {
        let mesh = self.merged_mesh(part_opt)?;
        let title = part_opt
            .or_else(|| self.last_part_name())
            .unwrap_or("sculta_part");
        crate::render::write_blueprint_svg_with_unit(&mesh, title, path, self.unit)
            .map_err(SceneError::OpFailed)
    }

    pub fn export_blueprint_svg_scene(&self, path: &Path) -> Result<(), SceneError> {
        let mesh = self.merged_scene_mesh()?;
        crate::render::write_blueprint_svg_with_unit(&mesh, "sculta_scene", path, self.unit)
            .map_err(SceneError::OpFailed)
    }

    pub fn export_blueprint_svg_scene_string(&self) -> Result<String, SceneError> {
        let mesh = self.merged_scene_mesh()?;
        crate::render::render_blueprint_svg_string_with_unit(&mesh, "sculta_scene", self.unit)
            .map_err(SceneError::OpFailed)
    }
}
