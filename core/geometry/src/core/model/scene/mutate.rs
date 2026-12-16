//! Part mutation: strict-solid validation, set/remove/group, instances, consumed operands.
use crate::boolean::OverlapCheck;
use crate::instancing::Trs;
use crate::invariants::MeshInvariants;
use crate::mesh::PolyMesh;
use std::sync::Arc;

use super::types::{CachedPart, Scene, SceneError, SceneInstance};

impl Scene {
    fn validate_strict_solid(
        name: &str,
        kind_label: &str,
        mesh: &PolyMesh,
        inv: &MeshInvariants,
    ) -> Result<(Option<OverlapCheck>, Option<OverlapCheck>), SceneError> {
        if mesh.faces.is_empty() {
            let reason = if kind_label == "result" {
                "empty result: no geometry is left (for cut/intersect the tool contains the part, the operands do not overlap, or what remains is thinner than the boolean tolerance)".to_string()
            } else {
                format!("empty {kind_label}")
            };
            return Err(SceneError::InvariantViolation {
                part: name.to_string(),
                reason,
            });
        }
        if !inv.watertight
            || !inv.consistent_winding
            || inv.non_manifold_edges > 0
            || inv.non_manifold_verts > 0
            || inv.nan_verts > 0
        {
            let diag = crate::boolean::diagnose_bad_edges(mesh)
                .map(|d| format!("; {d}"))
                .unwrap_or_default();
            return Err(SceneError::InvariantViolation {
                part: name.to_string(),
                reason: format!(
                    "non-manifold {kind_label} (WT={}, CW={}, NM={}, NMV={}, B={}, NaN={}){diag}",
                    inv.watertight,
                    inv.consistent_winding,
                    inv.non_manifold_edges,
                    inv.non_manifold_verts,
                    inv.boundary_edges,
                    inv.nan_verts
                ),
            });
        }
        if inv.has_negligible_volume() {
            return Err(SceneError::InvariantViolation {
                part: name.to_string(),
                reason: format!(
                    "zero or negligible volume {kind_label} (vol={:.3e}, vol/area^1.5={:.1e}, minimum {:.0e})",
                    inv.signed_volume,
                    inv.compactness(),
                    crate::invariants::MIN_COMPACTNESS
                ),
            });
        }
        // Audit E20/Batch38: strict mode must reject the same defects
        // is_valid_solid now gates on (Batch 35), otherwise ops producing
        // sliver faces pass transactionally and poison downstream checks.
        if inv.degenerate_faces > 0
            || inv.duplicate_faces > 0
            || inv.loose_verts > 0
            || inv.duplicate_verts_in_face > 0
            || inv.mat_id_out_of_bounds > 0
            || inv.non_finite_attrs > 0
        {
            return Err(SceneError::InvariantViolation {
                part: name.to_string(),
                reason: format!(
                    "degenerate/invalid {kind_label} (degen={}, dup_faces={}, loose={}, dup_verts={}, mat_oob={}, nonfinite_attrs={})",
                    inv.degenerate_faces,
                    inv.duplicate_faces,
                    inv.loose_verts,
                    inv.duplicate_verts_in_face,
                    inv.mat_id_out_of_bounds,
                    inv.non_finite_attrs
                ),
            });
        }
        let overlap = if inv.components > 1 {
            crate::boolean::check_overlapping_components(mesh)
        } else {
            OverlapCheck::Clear
        };
        if overlap == OverlapCheck::Overlap {
            return Err(SceneError::InvariantViolation {
                part: name.to_string(),
                reason: format!(
                    "overlapping/self-intersecting multi-shell {kind_label} ({} components overlap; use union=true or separate instances)",
                    inv.components
                ),
            });
        }
        if overlap == OverlapCheck::Unverified {
            return Err(SceneError::InvariantViolation {
                part: name.to_string(),
                reason: format!(
                    "shell overlap check exceeded its work budget ({} shells too densely interleaved to verify; union or split the part, or run without --strict)",
                    inv.components
                ),
            });
        }
        match crate::boolean::check_self_intersections_with_witness(
            mesh,
            crate::boolean::SELF_INTERSECTION_BUDGET,
        ) {
            (OverlapCheck::Clear, _) => Ok((Some(overlap), Some(OverlapCheck::Clear))),
            (OverlapCheck::Overlap, witness) => {
                let loc = witness
                    .filter(|p| p.is_finite())
                    .map(|p| {
                        format!(
                            " near ({:.3}, {:.3}, {:.3}); reduce bevel/shell/solidify thickness or widen overlap/clearance",
                            p.x, p.y, p.z
                        )
                    })
                    .unwrap_or_default();
                Err(SceneError::InvariantViolation {
                    part: name.to_string(),
                    reason: format!(
                        "self-intersecting surface on {kind_label} (faces of one shell pass through each other){loc}"
                    ),
                })
            }
            (OverlapCheck::Unverified, _) => Err(SceneError::InvariantViolation {
                part: name.to_string(),
                reason: "self-intersection check exceeded its work budget (mesh too dense to verify; simplify or run without --strict)".into(),
            }),
        }
    }

    pub fn set_part(
        &mut self,
        name: impl Into<String>,
        mut mesh: PolyMesh,
    ) -> Result<MeshInvariants, SceneError> {
        let name = name.into();
        if self.max_faces_per_part > 0 && mesh.faces.len() > self.max_faces_per_part {
            return Err(SceneError::OpFailed(format!(
                "part '{name}' has {} faces, exceeding safety budget ({})",
                mesh.faces.len(),
                self.max_faces_per_part
            )));
        }
        let mut inv = MeshInvariants::compute(&mesh);
        if inv.boundary_edges == 0 && inv.signed_volume < 0.0 {
            mesh.flip_winding();
            inv = MeshInvariants::compute(&mesh);
        }
        let (cached_overlap, cached_self_ix) = if self.strict_manifold {
            Self::validate_strict_solid(&name, "result", &mesh, &inv)?
        } else {
            let ov = if inv.components <= 1 {
                Some(OverlapCheck::Clear)
            } else {
                None
            };
            (ov, None)
        };
        self.last_modified = Some(name.clone());
        self.scalars.remove(&name);
        self.consumed_operands.remove(&name);
        let entry = Arc::new(CachedPart::new(
            Arc::new(mesh),
            inv.clone(),
            cached_overlap,
            cached_self_ix,
        ));
        self.parts.insert(name, entry);
        self.revision += 1;
        Ok(inv)
    }

    /// Record that `name` was consumed as a boolean or in-place refinement operand of another part.
    /// Consumed helper parts are skipped by default in `Scene::lint` unless `include_consumed_helpers` is set.
    pub fn mark_consumed_operand(&mut self, name: &str) {
        if self.parts.contains_key(name) {
            self.consumed_operands.insert(name.to_string());
        }
    }

    /// Promote a previously consumed helper back to an active scene part.
    pub fn unmark_consumed_operand(&mut self, name: &str) {
        self.consumed_operands.remove(name);
    }

    /// True if `name` has been consumed as a boolean/refinement operand of a downstream part.
    pub fn is_consumed_operand(&self, name: &str) -> bool {
        self.consumed_operands.contains(name)
    }

    /// Sorted names of parts currently in the scene that were consumed as intermediate helpers.
    pub fn consumed_helper_names(&self) -> Vec<&str> {
        self.consumed_operands
            .iter()
            .filter(|n| self.parts.contains_key(n.as_str()))
            .map(String::as_str)
            .collect()
    }

    pub fn last_part_name(&self) -> Option<&str> {
        self.last_modified
            .as_deref()
            .filter(|n| self.parts.contains_key(*n))
    }

    pub fn remove_part(&mut self, name: &str) -> Result<(), SceneError> {
        let removed_part = self.parts.remove(name).is_some();
        let removed_inst = self.instances.remove(name).is_some();
        self.part_groups.remove(name);
        self.consumed_operands.remove(name);
        if removed_part || removed_inst {
            if self.last_modified.as_deref() == Some(name) {
                self.last_modified = self.parts.keys().next_back().cloned();
            }
            self.revision += 1;
            Ok(())
        } else {
            Err(SceneError::UnknownPart(
                name.to_string(),
                self.part_list_str(),
            ))
        }
    }

    /// Assign a hierarchical slash-separated group path (e.g. `"pavilion/drum"`) to an existing part
    /// or instance set. Used by glTF scene export to build clean parent/child node hierarchies.
    pub fn set_part_group(&mut self, name: &str, group: impl AsRef<str>) -> Result<(), SceneError> {
        let clean: String = group
            .as_ref()
            .split('/')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("/");
        let mut found = false;
        if self.parts.contains_key(name) {
            self.consumed_operands.remove(name);
            if clean.is_empty() {
                self.part_groups.remove(name);
            } else {
                self.part_groups.insert(name.to_string(), clean.clone());
            }
            found = true;
        }
        if let Some(list) = self.instances.get_mut(name) {
            let grp_opt = if clean.is_empty() { None } else { Some(clean) };
            for inst in list.iter_mut() {
                inst.group = grp_opt.clone();
            }
            found = true;
        }
        if !found {
            return Err(SceneError::UnknownPart(
                name.to_string(),
                self.part_list_str(),
            ));
        }
        self.revision += 1;
        Ok(())
    }

    /// Look up the hierarchical group path assigned to a named part, if any.
    pub fn part_group(&self, name: &str) -> Option<&str> {
        self.part_groups.get(name).map(String::as_str)
    }

    /// Register a lightweight instanced set sharing ONE `Arc<PolyMesh>` prototype across `transforms`.
    /// Under `strict_manifold`, validates the prototype ONCE (O(1) per instance!).
    pub fn add_instances(
        &mut self,
        name: impl Into<String>,
        mut proto: PolyMesh,
        transforms: Vec<Trs>,
        group: Option<String>,
    ) -> Result<usize, SceneError> {
        let name = name.into();
        if transforms.is_empty() {
            return Err(SceneError::OpFailed(format!(
                "inst '{name}' requires at least 1 transform"
            )));
        }
        if self.max_faces_per_part > 0 && proto.faces.len() > self.max_faces_per_part {
            return Err(SceneError::OpFailed(format!(
                "instance prototype '{name}' has {} faces, exceeding safety budget ({})",
                proto.faces.len(),
                self.max_faces_per_part
            )));
        }
        let mut inv = MeshInvariants::compute(&proto);
        if inv.boundary_edges == 0 && inv.signed_volume < 0.0 {
            proto.flip_winding();
            inv = MeshInvariants::compute(&proto);
        }
        if self.strict_manifold {
            let _ = Self::validate_strict_solid(&name, "instance prototype", &proto, &inv)?;
        }
        let clean_group = group.and_then(|g| {
            let s: String = g
                .split('/')
                .map(str::trim)
                .filter(|seg| !seg.is_empty())
                .collect::<Vec<_>>()
                .join("/");
            if s.is_empty() {
                None
            } else {
                Some(s)
            }
        });
        let arc_proto = Arc::new(proto);
        let count = transforms.len();
        let entries: Vec<SceneInstance> = transforms
            .into_iter()
            .enumerate()
            .map(|(i, trs)| SceneInstance {
                name: if count == 1 {
                    name.clone()
                } else {
                    format!("{name}_{i}")
                },
                mesh: Arc::clone(&arc_proto),
                trs,
                group: clean_group.clone(),
            })
            .collect();
        self.instances.insert(name, entries);
        self.revision += 1;
        Ok(count)
    }

    /// Total number of lightweight scene instances currently registered across all instance sets.
    pub fn total_instance_count(&self) -> usize {
        self.instances.values().map(Vec::len).sum()
    }
}
