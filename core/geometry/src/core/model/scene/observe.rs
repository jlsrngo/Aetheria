//! Merged-mesh export, LLM observation channel, and lint reporting.
use crate::boolean::OverlapCheck;
use crate::export_opts::{export_mesh_with_options, export_mesh_with_options_named};
use crate::invariants::{DisplayVolume, MeshInvariants};
use crate::math::{Aabb, Vec3};
use crate::mesh::PolyMesh;
use crate::units::Unit;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use super::types::{
    observed_volume_delta, CachedPart, ContactMesh, Observation, Scene, SceneError,
};

impl Scene {
    /// Combine ALL named scene parts into a single `PolyMesh`, preserving every part's materials and colors.
    pub fn merged_scene_mesh(&self) -> Result<PolyMesh, SceneError> {
        if self.parts.is_empty() && self.instances.is_empty() {
            return Err(SceneError::EmptyScene);
        }
        let mut out: Option<PolyMesh> = None;
        for p in self.parts.values() {
            match &mut out {
                None => out = Some((*p.mesh).clone()),
                Some(acc) => acc.append_mesh(&p.mesh),
            }
        }
        for inst_list in self.instances.values() {
            for inst in inst_list {
                let transformed = inst.trs.transform_mesh(&inst.mesh);
                match &mut out {
                    None => out = Some(transformed),
                    Some(acc) => acc.append_mesh(&transformed),
                }
            }
        }
        out.ok_or(SceneError::EmptyScene)
    }

    /// Return the requested part, or the last modified part (avoiding exporting leaked temp operands).
    pub fn merged_mesh(&self, part_opt: Option<&str>) -> Result<PolyMesh, SceneError> {
        if let Some(p) = part_opt {
            return Ok((**self.get_part(p)?).clone());
        }
        if let Some(entry) = self.last_part_name().and_then(|last| self.parts.get(last)) {
            return Ok((*entry.mesh).clone());
        }
        self.merged_scene_mesh()
    }

    pub fn export(
        &self,
        path: &Path,
        part_opt: Option<&str>,
    ) -> Result<MeshInvariants, SceneError> {
        if let Some(p) = part_opt.or_else(|| self.last_part_name()) {
            let entry = self
                .parts
                .get(p)
                .ok_or_else(|| SceneError::UnknownPart(p.to_string(), self.part_list_str()))?;
            export_mesh_with_options_named(&entry.mesh, path, &self.glb_options(true), p)
                .map_err(SceneError::OpFailed)?;
            return Ok(entry.inv.clone());
        }
        let mesh = self.merged_scene_mesh()?;
        export_mesh_with_options(&mesh, path, &self.glb_options(true))
            .map_err(SceneError::OpFailed)?;
        Ok(MeshInvariants::compute(&mesh))
    }

    /// Build a compact (~80-150 token) spatial & topological observation of the scene.
    pub fn observe(
        &self,
        elapsed_ms: f64,
        prev: Option<&BTreeMap<String, MeshInvariants>>,
    ) -> Observation {
        let mut invs = BTreeMap::new();
        let mut warnings = self.eval_warnings.clone();
        let mut lines = vec![String::new()];

        let mut all_manifold = true;
        let collapse_unchanged = prev.is_some() && self.parts.len() > 2;
        let mut unchanged_names: Vec<&str> = Vec::new();
        for (name, entry) in &self.parts {
            let inv = &entry.inv;
            let mut part_has_issue = false;
            if entry.mesh.faces.is_empty() {
                // Same explanation strict mode gives when it rolls an empty result back (#242).
                all_manifold = false;
                part_has_issue = true;
                warnings.push(format!(
                    "part '{name}' is empty: no geometry is left (for cut/intersect the tool contains the part, \
                     the operands do not overlap, or what remains is thinner than the boolean tolerance)"
                ));
            } else if !inv.watertight
                || !inv.consistent_winding
                || inv.non_manifold_edges > 0
                || inv.nan_verts > 0
                || inv.has_negligible_volume()
            {
                all_manifold = false;
                part_has_issue = true;
                warnings.push(format!(
                    "part '{name}' invalid solid (WT={} CW={} NM={} B={} vol={:.3e})",
                    inv.watertight,
                    inv.consistent_winding,
                    inv.non_manifold_edges,
                    inv.boundary_edges,
                    inv.volume
                ));
            }
            let overlap = entry.overlap_check();
            if overlap == OverlapCheck::Overlap {
                all_manifold = false;
                part_has_issue = true;
                warnings.push(format!(
                    "part '{name}' has overlapping/self-intersecting shells ({} components; use union=true)",
                    inv.components
                ));
            }
            if overlap == OverlapCheck::Unverified {
                part_has_issue = true;
                warnings.push(format!(
                    "part '{name}': shell overlap check unverified (work budget exceeded; {} shells too densely interleaved to verify)",
                    inv.components
                ));
            }
            if overlap != OverlapCheck::Overlap {
                match entry.self_ix_check() {
                    OverlapCheck::Clear => {}
                    OverlapCheck::Overlap => {
                        all_manifold = false;
                        part_has_issue = true;
                        warnings.push(format!("part '{name}' has a self-intersecting surface (faces pass through each other)"));
                    }
                    OverlapCheck::Unverified => {
                        part_has_issue = true;
                        warnings.push(format!("part '{name}': self-intersection check unverified (work budget exceeded)"));
                    }
                }
            }
            if inv.degenerate_faces > 0 {
                part_has_issue = true;
                warnings.push(format!(
                    "part '{name}' has {} micro-sliver faces",
                    inv.degenerate_faces
                ));
            }
            let part_changed = match prev.and_then(|pm| pm.get(name)) {
                None => true,
                Some(old) => {
                    observed_volume_delta(old.volume, inv.volume) != 0.0
                        || inv.faces != old.faces
                        || inv.verts != old.verts
                        || inv.components != old.components
                        || (0..3).any(|k| {
                            (inv.bbox_min[k] - old.bbox_min[k]).abs() > 1e-5
                                || (inv.bbox_max[k] - old.bbox_max[k]).abs() > 1e-5
                        })
                }
            };
            if collapse_unchanged && !part_changed && !part_has_issue {
                unchanged_names.push(name.as_str());
            } else {
                lines.push(inv.summary_line(name));
            }
            invs.insert(name.clone(), inv.clone());
        }
        if !unchanged_names.is_empty() {
            const MAX_LISTED: usize = 12;
            let preview = if unchanged_names.len() <= MAX_LISTED {
                unchanged_names.join(", ")
            } else {
                format!(
                    "{}, +{} more",
                    unchanged_names[..MAX_LISTED].join(", "),
                    unchanged_names.len() - MAX_LISTED
                )
            };
            lines.push(format!(
                "unchanged({}): {} (all WT=ok)",
                unchanged_names.len(),
                preview
            ));
        }

        if !self.instances.is_empty() {
            let total_inst = self.total_instance_count();
            let summary: Vec<String> = self
                .instances
                .iter()
                .map(|(k, v)| {
                    if let Some(g) = v.first().and_then(|e| e.group.as_deref()) {
                        format!("{k} x{} [{g}]", v.len())
                    } else {
                        format!("{k} x{}", v.len())
                    }
                })
                .collect();
            lines.push(format!(
                "instances: {} ({} proto{}: {})",
                total_inst,
                self.instances.len(),
                if self.instances.len() == 1 { "" } else { "s" },
                summary.join(", ")
            ));
        }

        let status = if all_manifold { "OK" } else { "ERR" };
        let inst_suffix = if self.instances.is_empty() {
            String::new()
        } else {
            format!(" insts={}", self.total_instance_count())
        };
        lines[0] = if self.unit == Unit::default() {
            format!(
                "{status} [{elapsed_ms:.2}ms] parts={}{inst_suffix}",
                self.parts.len()
            )
        } else {
            format!(
                "{status} [{elapsed_ms:.2}ms] parts={}{inst_suffix} unit={}",
                self.parts.len(),
                self.unit
            )
        };

        let mut diff_parts = Vec::new();
        if let Some(prev_map) = prev {
            for (name, cur) in &invs {
                if let Some(old) = prev_map.get(name) {
                    let dv = observed_volume_delta(old.volume, cur.volume);
                    let df = cur.faces as i64 - old.faces as i64;
                    if dv != 0.0 || df != 0 {
                        diff_parts.push(format!(
                            "{name}: vol {:+} -> {} | F {df:+}",
                            DisplayVolume(dv),
                            DisplayVolume(cur.volume)
                        ));
                    } else if (0..3).any(|k| {
                        (cur.bbox_min[k] - old.bbox_min[k]).abs() > 1e-5
                            || (cur.bbox_max[k] - old.bbox_max[k]).abs() > 1e-5
                    }) {
                        diff_parts.push(format!(
                            "{name}: bbox=[{:.2},{:.2},{:.2}]..[{:.2},{:.2},{:.2}]",
                            cur.bbox_min[0],
                            cur.bbox_min[1],
                            cur.bbox_min[2],
                            cur.bbox_max[0],
                            cur.bbox_max[1],
                            cur.bbox_max[2],
                        ));
                    }
                } else {
                    diff_parts.push(format!("+{name} (vol={})", DisplayVolume(cur.volume)));
                }
            }
            for old_name in prev_map.keys() {
                if !invs.contains_key(old_name) {
                    diff_parts.push(format!("-{old_name}"));
                }
            }
        }
        let diff = diff_parts.join("; ");
        if !diff.is_empty() {
            lines.push(format!("diff: {diff}"));
        }
        if !warnings.is_empty() {
            lines.push(format!("WARN: {}", warnings.join(" | ")));
        }
        for note in &self.query_notes {
            lines.push(format!("query: {note}"));
        }
        if let Some(sync) = self.sync_status(true) {
            lines.push(sync);
        }

        Observation {
            ok: all_manifold,
            elapsed_ms,
            parts: invs,
            diff,
            warnings,
            text: lines.join("\n"),
        }
    }

    /// Return a compact invariant & tag report for a single named part (on-demand drill-down).
    pub fn observe_part(&self, name: &str) -> Result<String, SceneError> {
        let entry = self
            .parts
            .get(name)
            .ok_or_else(|| SceneError::UnknownPart(name.to_string(), self.part_list_str()))?;
        let mut lines = vec![entry.inv.summary_line(name)];
        if self.unit != Unit::default() {
            lines.push(format!("unit={}", self.unit));
        }
        if let Some(sync) = self.sync_status(false) {
            lines.push(sync);
        }
        Ok(lines.join("\n"))
    }

    /// Run deterministic Layer A geometric craftsmanship lint & pairwise assembly contact graph.
    pub fn lint(&self, opts: crate::invariants::LintOptions) -> crate::invariants::LintReport {
        use crate::invariants::{lint_part_invariants, LintFinding, LintReport, LintSeverity};
        use crate::spatial::{classify_contact_with_bvh, ContactKind, PartContact};

        let mut findings: Vec<LintFinding> = Vec::new();
        let active_parts: Vec<(&String, &Arc<CachedPart>)> = self
            .parts
            .iter()
            .filter(|(name, _)| {
                opts.include_consumed_helpers || !self.consumed_operands.contains(name.as_str())
            })
            .collect();
        let total_parts = active_parts.len();
        let total_objs = total_parts + self.instances.len();
        for &(name, entry) in &active_parts {
            lint_part_invariants(name, &entry.inv, total_objs, opts, &mut findings);
            if entry.inv.is_valid_solid() {
                if entry.overlap_check() == OverlapCheck::Overlap {
                    findings.push(LintFinding {
                        severity: LintSeverity::Warn,
                        code: "OVERLAPPING_SHELLS".into(),
                        part: name.clone(),
                        message: format!(
                            "overlapping multi-shell mesh ({} components overlap; boolean-union or split)",
                            entry.inv.components
                        ),
                    });
                } else if entry.self_ix_check() == OverlapCheck::Overlap {
                    findings.push(LintFinding {
                        severity: LintSeverity::Warn,
                        code: "SELF_INTERSECTION".into(),
                        part: name.clone(),
                        message:
                            "self-intersecting surface (faces of one shell pass through each other)"
                                .into(),
                    });
                }
            }
        }
        for (inst_name, list) in &self.instances {
            if let Some(first) = list.first() {
                let inv = MeshInvariants::compute(&first.mesh);
                lint_part_invariants(inst_name, &inv, total_objs, opts, &mut findings);
                if inv.is_valid_solid() {
                    let overlap = if inv.components > 1 {
                        crate::boolean::check_overlapping_components(&first.mesh)
                    } else {
                        OverlapCheck::Clear
                    };
                    if overlap == OverlapCheck::Overlap {
                        findings.push(LintFinding {
                            severity: LintSeverity::Warn,
                            code: "OVERLAPPING_SHELLS".into(),
                            part: inst_name.clone(),
                            message: format!(
                                "instance prototype has overlapping shells ({} components)",
                                inv.components
                            ),
                        });
                    } else if crate::boolean::check_self_intersections(
                        &first.mesh,
                        crate::boolean::SELF_INTERSECTION_BUDGET,
                    ) == OverlapCheck::Overlap
                    {
                        findings.push(LintFinding {
                            severity: LintSeverity::Warn,
                            code: "SELF_INTERSECTION".into(),
                            part: inst_name.clone(),
                            message: "self-intersecting instance prototype".into(),
                        });
                    }
                }
            }
        }

        let mut entries = Vec::with_capacity(total_parts + self.total_instance_count());
        for &(name, part) in &active_parts {
            entries.push(ContactMesh {
                name,
                source: &part.mesh,
                transform: None,
                bounds: Aabb {
                    min: Vec3::from_array(part.inv.bbox_min),
                    max: Vec3::from_array(part.inv.bbox_max),
                },
                cached_bvh: Some(part.bvh()),
                transformed: Default::default(),
                bvh_cell: Default::default(),
            });
        }
        for instances in self.instances.values() {
            let Some(first) = instances.first() else {
                continue;
            };
            let local = first.mesh.aabb();
            for inst in instances {
                entries.push(ContactMesh {
                    name: &inst.name,
                    source: &inst.mesh,
                    transform: (!inst.trs.is_identity()).then_some(inst.trs),
                    bounds: inst.trs.transform_aabb(local),
                    cached_bvh: None,
                    transformed: Default::default(),
                    bvh_cell: Default::default(),
                });
            }
        }
        entries.sort_by(|a, b| {
            a.bounds
                .min
                .x
                .total_cmp(&b.bounds.min.x)
                .then_with(|| a.name.cmp(b.name))
        });
        let mut scene_bounds = Aabb::empty();
        for entry in &entries {
            scene_bounds.include(entry.bounds.min);
            scene_bounds.include(entry.bounds.max);
        }
        // `DISJOINT` reporting has to look at every pair the budget allows, so it disables the
        // near-window prune instead of silently listing only the pairs that happened to fall in it.
        let margin = if opts.report_disjoint {
            f64::INFINITY
        } else {
            opts.contact_tolerance.map_or(
                opts.grazing_ratio * scene_bounds.size().len().max(1e-9),
                |t| t.max(1e-12),
            )
        };
        let mut candidate_pairs: Vec<(usize, usize)> = Vec::new();
        let mut incomplete = false;
        let mut remaining = 4096usize;
        'pairs: for (i, a) in entries.iter().enumerate() {
            for (offset, b) in entries[i + 1..].iter().enumerate() {
                if b.bounds.min.x > a.bounds.max.x + margin {
                    break;
                }
                if !opts.report_disjoint && !a.bounds.overlaps(&b.bounds, margin) {
                    continue;
                }
                if remaining == 0 {
                    incomplete = true;
                    break 'pairs;
                }
                remaining -= 1;
                let j = i + 1 + offset;
                if a.name <= b.name {
                    candidate_pairs.push((i, j));
                } else {
                    candidate_pairs.push((j, i));
                }
            }
        }
        candidate_pairs.sort_by(|&(i1, j1), &(i2, j2)| {
            entries[i1]
                .name
                .cmp(entries[i2].name)
                .then_with(|| entries[j1].name.cmp(entries[j2].name))
        });

        let mut contacts = Vec::new();
        for (ia, ib) in candidate_pairs {
            let a = &entries[ia];
            let b = &entries[ib];
            let (kind, dist) = classify_contact_with_bvh(
                a.mesh(),
                b.mesh(),
                a.bvh(),
                b.bvh(),
                opts.grazing_ratio,
                opts.contact_tolerance,
            );
            if kind != ContactKind::Disjoint || opts.report_disjoint {
                contacts.push(PartContact {
                    a: a.name.into(),
                    b: b.name.into(),
                    kind,
                    min_distance: dist,
                });
            }
            match kind {
                ContactKind::Intersecting => findings.push(LintFinding {
                    severity: LintSeverity::Warn,
                    code: "PART_INTERSECTION".into(),
                    part: format!("{}<->{}", a.name, b.name),
                    message: "parts volumetrically interpenetrate (add clearance or boolean-union)".into(),
                }),
                ContactKind::NearGap => findings.push(LintFinding {
                    severity: LintSeverity::Warn,
                    code: "GRAZING_GAP".into(),
                    part: format!("{}<->{}", a.name, b.name),
                    message: format!(
                        "unintended micro-gap (min_dist={dist:.5}); seat flush with on()/align() or widen clearance"
                    ),
                }),
                ContactKind::FlushContact | ContactKind::Disjoint => {}
            }
        }
        if incomplete {
            findings.push(LintFinding {
                severity: LintSeverity::Warn,
                code: "CONTACT_CHECK_INCOMPLETE".into(),
                part: "scene".into(),
                message: "contact check reached its pair budget; some pairs were not checked"
                    .into(),
            });
        }

        LintReport {
            clean: findings.is_empty(),
            findings,
            contacts,
        }
    }
}
