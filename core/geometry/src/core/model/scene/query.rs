//! Part queries: clearance, BVH/surface-signal access, sections, and features.
use crate::bvh::MeshBvh;
use crate::features::MeshFeatures;
use crate::surface_signals::VertexSurfaceSignals;
use std::sync::Arc;

use super::types::{Scene, SceneError};

impl Scene {
    pub fn clearance(
        &self,
        a: &str,
        b: &str,
    ) -> Result<crate::spatial::ClearanceReport, SceneError> {
        let ea = self
            .parts
            .get(a)
            .ok_or_else(|| SceneError::UnknownPart(a.to_string(), self.part_list_str()))?;
        let eb = self
            .parts
            .get(b)
            .ok_or_else(|| SceneError::UnknownPart(b.to_string(), self.part_list_str()))?;
        Ok(crate::spatial::clearance_with_bvh(
            &ea.mesh,
            &eb.mesh,
            ea.bvh().as_ref(),
            eb.bvh().as_ref(),
        ))
    }

    /// Return lazily built, cached [`MeshBvh`] for an immutable part.
    pub fn part_bvh(&self, name: &str) -> Result<Arc<MeshBvh>, SceneError> {
        let entry = self
            .parts
            .get(name)
            .ok_or_else(|| SceneError::UnknownPart(name.to_string(), self.part_list_str()))?;
        Ok(Arc::clone(entry.bvh()))
    }

    /// Return lazily computed, cached [`VertexSurfaceSignals`] for an immutable part.
    pub fn part_surface_signals(
        &self,
        name: &str,
    ) -> Result<Arc<VertexSurfaceSignals>, SceneError> {
        let entry = self
            .parts
            .get(name)
            .ok_or_else(|| SceneError::UnknownPart(name.to_string(), self.part_list_str()))?;
        Ok(Arc::clone(entry.surface_signals()))
    }

    pub fn section_z(
        &self,
        part: &str,
        z: f64,
    ) -> Result<crate::spatial::SectionReport, SceneError> {
        let m = self.get_part(part)?;
        Ok(crate::spatial::section_z(m, z))
    }

    /// Return lazily compiled, cached geometric features for a named part (or the latest part if `None`).
    pub fn features(&self, part: Option<&str>) -> Result<(&str, &MeshFeatures), SceneError> {
        let target = match part {
            Some(name) if !name.is_empty() => name,
            _ => self.last_part_name().ok_or(SceneError::EmptyScene)?,
        };
        let (key, entry) = self
            .parts
            .get_key_value(target)
            .ok_or_else(|| SceneError::UnknownPart(target.to_string(), self.part_list_str()))?;
        Ok((key.as_str(), entry.features()))
    }
}
