//! Part listing and invariant access.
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

    /// Audit B4: apply in-place vertex-position deltas to a stored part
    /// without cloning the whole `PolyMesh`. Topology/materials are
    /// untouched; invariants are recomputed and every derived cache
    /// (BVH, surface signals, overlap/self-intersection, features) is
    /// reset because vertex positions changed. Uses `Arc::make_mut`, so
    /// the mesh storage is cloned only if another owner still holds the
    /// same `Arc` (e.g. a caller-held snapshot from `get_part`).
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
        // CachedPart is not Clone (OnceLock caches), so detach the entry and
        // unwrap it; the common case (map is sole owner) mutates in place.
        let owned = self
            .parts
            .remove(name)
            .ok_or_else(|| SceneError::UnknownPart(name.to_string(), self.part_list_str()))?;
        let mut entry = match Arc::try_unwrap(owned) {
            Ok(entry) => entry,
            Err(arc) => {
                // Another owner holds this CachedPart: fall back to a fresh
                // entry over a cloned mesh (still correct, just not free).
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

    /// Return cached `MeshInvariants` for a named part without recomputing.
    pub fn get_invariants(&self, name: &str) -> Result<&MeshInvariants, SceneError> {
        self.parts
            .get(name)
            .map(|entry| &entry.inv)
            .ok_or_else(|| SceneError::UnknownPart(name.to_string(), self.part_list_str()))
    }

    /// Snapshot cached `MeshInvariants` for all named parts without recomputing.
    pub fn invariants_map(&self) -> BTreeMap<String, MeshInvariants> {
        self.parts
            .iter()
            .map(|(name, entry)| (name.clone(), entry.inv.clone()))
            .collect()
    }
}
