//! Render previews and blueprint SVG export.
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

    /// Render a 2x2 studio quad preview PNG of ALL named parts in the scene combined.
    pub fn render_preview_scene(&self, path: &Path, size: usize) -> Result<(), SceneError> {
        let mesh = self.merged_scene_mesh()?;
        crate::render::render_quad_png(&mesh, path, size).map_err(SceneError::OpFailed)
    }

    /// Render a named view (`quad|front|back|right|left|top|iso`) of ALL named parts in the scene combined.
    pub fn render_preview_scene_view(
        &self,
        path: &Path,
        size: usize,
        view: &str,
    ) -> Result<(), SceneError> {
        let mesh = self.merged_scene_mesh()?;
        crate::render::render_view_png(&mesh, path, size, view).map_err(SceneError::OpFailed)
    }

    /// Render a named view (`quad|front|back|right|left|top|iso`) of a single part (or last modified part) to PNG bytes.
    pub fn render_preview_view_bytes(
        &self,
        part_opt: Option<&str>,
        size: usize,
        view: &str,
    ) -> Result<Vec<u8>, SceneError> {
        let mesh = self.merged_mesh(part_opt)?;
        crate::render::render_view_png_bytes(&mesh, size, view).map_err(SceneError::OpFailed)
    }

    /// Render a 2x2 studio quad preview PNG of ALL named parts in the scene directly to in-memory bytes.
    pub fn render_preview_scene_bytes(&self, size: usize) -> Result<Vec<u8>, SceneError> {
        let mesh = self.merged_scene_mesh()?;
        crate::render::render_quad_png_bytes(&mesh, size).map_err(SceneError::OpFailed)
    }

    /// Render a named view (`quad|front|back|right|left|top|iso`) of ALL named parts in the scene to PNG bytes.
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

    /// Export a 1200x900 engineering SVG blueprint of ALL named parts in the scene combined.
    pub fn export_blueprint_svg_scene(&self, path: &Path) -> Result<(), SceneError> {
        let mesh = self.merged_scene_mesh()?;
        crate::render::write_blueprint_svg_with_unit(&mesh, "sculta_scene", path, self.unit)
            .map_err(SceneError::OpFailed)
    }

    /// Render a 1200x900 engineering SVG blueprint of ALL named parts in the scene as a String.
    pub fn export_blueprint_svg_scene_string(&self) -> Result<String, SceneError> {
        let mesh = self.merged_scene_mesh()?;
        crate::render::render_blueprint_svg_string_with_unit(&mesh, "sculta_scene", self.unit)
            .map_err(SceneError::OpFailed)
    }
}
