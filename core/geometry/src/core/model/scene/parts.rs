use crate::invariants::MeshInvariants;
use crate::mesh::PolyMesh;
use std::collections::BTreeMap;
use std::sync::Arc;

use super::types::{Scene, SceneError};

impl Scene {
    pub fn part_names(&self) -> Vec<String> {
        self.parts.keys().cloned().collect()
    }

    pub(crate) fn part_list_str(&self) -> String {
        if self.parts.is_empty() {
            "none".into()
        } else {
            self.part_names().join(", ")
        }
    }

    pub fn get_part(&self, name: &str) -> Result<&Arc<PolyMesh>, SceneError> {
        self.parts
            .get(name)
            .map(|entry| &entry.mesh)
            .ok_or_else(|| SceneError::UnknownPart(name.to_string(), self.part_list_str()))
    }

    pub fn update_part_verts(
        &mut self,
        name: &str,
        deltas: &[(usize, crate::core::math::Vec3)],
    ) -> Result<MeshInvariants, SceneError> {
        let nv = self.get_part(name)?.verts.len();
        for &(idx, _) in deltas {
            if idx >= nv {
                return Err(SceneError::OpFailed(format!(
                    "update_part_verts '{name}': vertex index {idx} out of range ({nv} vertices)"
                )));
            }
        }
        let owned = self
            .parts
            .remove(name)
            .ok_or_else(|| SceneError::UnknownPart(name.to_string(), self.part_list_str()))?;
        let mut entry = match Arc::try_unwrap(owned) {
            Ok(entry) => entry,
            Err(arc) => {
                let mut mesh = (*arc.mesh).clone();
                for &(idx, pos) in deltas {
                    mesh.verts[idx] = pos;
                }
                let inv = MeshInvariants::compute(&mesh);
                let fresh = super::types::CachedPart::new(Arc::new(mesh), inv.clone(), None, None);
                self.parts.insert(name.to_string(), Arc::new(fresh));
                self.last_modified = Some(name.to_string());
                self.scalars.remove(name);
                self.consumed_operands.remove(name);
                return Ok(inv);
            }
        };
        {
            let mesh = Arc::make_mut(&mut entry.mesh);
            for &(idx, pos) in deltas {
                mesh.verts[idx] = pos;
            }
            entry.inv = MeshInvariants::compute(mesh);
        }
        entry.overlap = std::sync::OnceLock::new();
        entry.self_ix = std::sync::OnceLock::new();
        entry.features = std::sync::OnceLock::new();
        entry.bvh = std::sync::OnceLock::new();
        entry.surface_signals = std::sync::OnceLock::new();
        let inv = entry.inv.clone();
        self.parts.insert(name.to_string(), Arc::new(entry));
        self.last_modified = Some(name.to_string());
        self.scalars.remove(name);
        self.consumed_operands.remove(name);
        Ok(inv)
    }

    pub fn get_invariants(&self, name: &str) -> Result<&MeshInvariants, SceneError> {
        self.parts
            .get(name)
            .map(|entry| &entry.inv)
            .ok_or_else(|| SceneError::UnknownPart(name.to_string(), self.part_list_str()))
    }

    pub fn invariants_map(&self) -> BTreeMap<String, MeshInvariants> {
        self.parts
            .iter()
            .map(|(name, entry)| (name.clone(), entry.inv.clone()))
            .collect()
    }
}
