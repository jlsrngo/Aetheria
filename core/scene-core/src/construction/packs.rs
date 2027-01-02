use crate::construction::ir::{
    AnchorDef, ConstructionIr, PackRef, RoleBinding, SemanticConstraint, ToleranceLevel,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConstraintPackSpec {
    pub id: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tolerance_levels: BTreeMap<String, f64>,
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub anchors: BTreeMap<String, AnchorDef>,
    #[serde(default)]
    pub constraints: Vec<SemanticConstraint>,
}

impl ConstraintPackSpec {
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("[CHECK] constraint pack id must be non-empty".into());
        }
        for (k, &v) in &self.tolerance_levels {
            if !v.is_finite() || v <= 0.0 {
                return Err(format!(
                    "[CHECK] pack '{}' tolerance level '{k}' must be positive finite (got {v})",
                    self.id
                ));
            }
        }
        Ok(())
    }

    pub fn tolerance_multiplier(&self, level: ToleranceLevel) -> f64 {
        self.tolerance_levels
            .get(level.as_str())
            .copied()
            .unwrap_or(match level {
                ToleranceLevel::Ketat => 0.65,
                ToleranceLevel::Normal => 1.0,
                ToleranceLevel::Longgar => 1.4,
            })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConstraintPackCatalog {
    pub version: u32,
    pub packs: Vec<ConstraintPackSpec>,
}

impl ConstraintPackCatalog {
    pub fn load_embedded() -> Self {
        Self::from_json_str(include_str!("../../assets/constraint_packs.json"))
            .expect("embedded constraint_packs.json must be valid")
    }

    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let parsed: Self = serde_json::from_str(raw)
            .map_err(|e| format!("[CHECK] invalid constraint_packs.json: {e}"))?;
        if parsed.version != 1 {
            return Err("[CHECK] constraint_packs.json version must be 1".into());
        }
        for p in &parsed.packs {
            p.validate()?;
        }
        Ok(parsed)
    }

    pub fn find(&self, id: &str) -> Option<&ConstraintPackSpec> {
        let needle = id.trim();
        self.packs.iter().find(|p| p.id.eq_ignore_ascii_case(needle))
    }

    pub fn list_ids(&self) -> Vec<String> {
        self.packs.iter().map(|p| p.id.clone()).collect()
    }
}

fn resolve_isolated_pack_file(project_root: Option<&Path>, rel: &str) -> Result<PathBuf, String> {
    let root = project_root.ok_or_else(|| {
        format!("[CHECK] constraint pack path '{rel}' requires an isolated workspace project_root")
    })?;
    let rel_path = Path::new(rel);
    if rel_path.is_absolute()
        || rel_path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
    {
        return Err(format!(
            "[CHECK] constraint pack path traversal blocked: '{rel}'"
        ));
    }
    let canon_root = std::fs::canonicalize(root)
        .map_err(|e| format!("[CHECK] Invalid workspace root: {e}"))?;
    let joined = canon_root.join(rel_path);
    let canon = std::fs::canonicalize(&joined)
        .map_err(|e| format!("[CHECK] Failed to locate constraint pack '{rel}': {e}"))?;
    if !canon.starts_with(&canon_root) {
        return Err(format!(
            "[CHECK] constraint pack path escapes workspace root: '{rel}'"
        ));
    }
    Ok(canon)
}

pub fn resolve_constraint_pack(
    id_or_path: &str,
    project_root: Option<&Path>,
) -> Result<ConstraintPackSpec, String> {
    let trimmed = id_or_path.trim();
    if trimmed.ends_with(".json") {
        let path = resolve_isolated_pack_file(project_root, trimmed)?;
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| format!("[CHECK] Failed to read constraint pack '{trimmed}': {e}"))?;
        let pack: ConstraintPackSpec = serde_json::from_str(&raw)
            .map_err(|e| format!("[CHECK] Invalid constraint pack JSON '{trimmed}': {e}"))?;
        pack.validate()?;
        return Ok(pack);
    }
    let cat = ConstraintPackCatalog::load_embedded();
    if let Some(found) = cat.find(trimmed) {
        return Ok(found.clone());
    }
    let valid = cat.list_ids();
    Err(format!(
        "[CHECK] Unknown constraint pack '{trimmed}' (valid: {:?})",
        valid
    ))
}

#[derive(Debug, Clone)]
pub struct EffectiveConstraint {
    pub id: String,
    pub constraint: SemanticConstraint,
    pub source_pack: Option<String>,
    pub lock_warning: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ExpandedPackPlan {
    pub roles: BTreeMap<String, RoleBinding>,
    pub anchors: BTreeMap<String, AnchorDef>,
    pub constraints: Vec<EffectiveConstraint>,
    pub warnings: Vec<String>,
}

fn resolve_single_part(
    role_or_part: &str,
    pack_roles: &BTreeMap<String, RoleBinding>,
    ir_roles: &BTreeMap<String, RoleBinding>,
) -> String {
    if let Some(rb) = pack_roles.get(role_or_part) {
        if let Some(p) = rb.first_part() {
            return p.to_string();
        }
    }
    if let Some(rb) = ir_roles.get(role_or_part) {
        if let Some(p) = rb.first_part() {
            return p.to_string();
        }
    }
    role_or_part.to_string()
}

fn resolve_role_key(
    role_name: &str,
    pack_prefix: &str,
    pack_roles: &BTreeMap<String, RoleBinding>,
    merged_roles: &mut BTreeMap<String, RoleBinding>,
) -> String {
    let scoped = format!("{pack_prefix}::{role_name}");
    if let Some(rb) = pack_roles.get(role_name) {
        merged_roles.insert(scoped.clone(), rb.clone());
        return scoped;
    }
    role_name.to_string()
}

fn scale_interval(min: f64, max: f64, mult: f64) -> (f64, f64) {
    let mid = 0.5 * (min + max);
    let half = 0.5 * (max - min).max(0.0) * mult;
    ((mid - half).max(0.0), mid + half)
}

fn scale_constraint(c: &SemanticConstraint, mult: f64) -> SemanticConstraint {
    match c.clone() {
        SemanticConstraint::Contact { a, b, max_gap } => SemanticConstraint::Contact {
            a,
            b,
            max_gap: (max_gap * mult).max(1e-6),
        },
        SemanticConstraint::Grounded { part, max_z_offset } => SemanticConstraint::Grounded {
            part,
            max_z_offset: (max_z_offset * mult).max(1e-6),
        },
        SemanticConstraint::Symmetry {
            left,
            right,
            axis,
            tolerance,
        } => SemanticConstraint::Symmetry {
            left,
            right,
            axis,
            tolerance: (tolerance * mult).max(1e-6),
        },
        SemanticConstraint::ProportionRatio {
            a,
            b,
            axis,
            min_ratio,
            max_ratio,
        } => {
            let (lo, hi) = scale_interval(min_ratio, max_ratio, mult);
            SemanticConstraint::ProportionRatio {
                a,
                b,
                axis,
                min_ratio: lo,
                max_ratio: hi,
            }
        }
        SemanticConstraint::Distance {
            id,
            a,
            b,
            axis,
            min,
            max,
        } => {
            let (lo, hi) = scale_interval(min, max, mult);
            SemanticConstraint::Distance {
                id,
                a,
                b,
                axis,
                min: lo,
                max: hi,
            }
        }
        SemanticConstraint::RatioOfDistances {
            id,
            num,
            den,
            axis,
            min,
            max,
        } => {
            let (lo, hi) = scale_interval(min, max, mult);
            SemanticConstraint::RatioOfDistances {
                id,
                num,
                den,
                axis,
                min: lo,
                max: hi,
            }
        }
        SemanticConstraint::Count { id, role, min, max } => {
            SemanticConstraint::Count { id, role, min, max }
        }
        SemanticConstraint::Regularity {
            id,
            group,
            axis,
            max_cv,
        } => SemanticConstraint::Regularity {
            id,
            group,
            axis,
            max_cv: (max_cv * mult).max(1e-6),
        },
        SemanticConstraint::Attachment {
            id,
            child_anchor,
            parent_part,
            max_gap,
        } => SemanticConstraint::Attachment {
            id,
            child_anchor,
            parent_part,
            max_gap: (max_gap * mult).max(1e-6),
        },
    }
}

pub(crate) fn constraint_default_id(c: &SemanticConstraint, index: usize) -> String {
    match c {
        SemanticConstraint::Contact { a, b, .. } => format!("contact:{a}:{b}"),
        SemanticConstraint::Grounded { part, .. } => format!("grounded:{part}"),
        SemanticConstraint::Symmetry {
            left, right, axis, ..
        } => format!("symmetry:{left}:{right}:{axis}"),
        SemanticConstraint::ProportionRatio { a, b, axis, .. } => {
            format!("proportionRatio:{a}:{b}:{axis}")
        }
        SemanticConstraint::Distance { id, a, b, .. } => id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("distance:{a}:{b}:{index}")),
        SemanticConstraint::RatioOfDistances { id, num, den, .. } => id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("ratio:{}_{}/{}_{}:{index}", num[0], num[1], den[0], den[1])),
        SemanticConstraint::Count { id, role, .. } => id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("count:{role}")),
        SemanticConstraint::Regularity {
            id, group, axis, ..
        } => id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("regularity:{group}:{axis}")),
        SemanticConstraint::Attachment {
            id,
            child_anchor,
            parent_part,
            ..
        } => id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("attachment:{child_anchor}:{parent_part}")),
    }
}

fn constraint_semantic_key(c: &SemanticConstraint) -> String {
    match c {
        SemanticConstraint::Contact { a, b, .. } => format!("contact:{a}:{b}"),
        SemanticConstraint::Grounded { part, .. } => format!("grounded:{part}"),
        SemanticConstraint::Symmetry {
            left, right, axis, ..
        } => format!("symmetry:{left}:{right}:{axis}"),
        SemanticConstraint::ProportionRatio { a, b, axis, .. } => {
            format!("proportionRatio:{a}:{b}:{axis}")
        }
        SemanticConstraint::Distance { a, b, axis, .. } => {
            format!("distance:{a}:{b}:{}", axis.as_deref().unwrap_or("euclid"))
        }
        SemanticConstraint::RatioOfDistances { num, den, axis, .. } => format!(
            "ratio:{}:{}/{}:{}:{}",
            num[0],
            num[1],
            den[0],
            den[1],
            axis.as_deref().unwrap_or("euclid")
        ),
        SemanticConstraint::Count { role, .. } => format!("count:{role}"),
        SemanticConstraint::Regularity { group, axis, .. } => format!("regularity:{group}:{axis}"),
        SemanticConstraint::Attachment {
            child_anchor,
            parent_part,
            ..
        } => format!("attachment:{child_anchor}:{parent_part}"),
    }
}

fn check_and_lock_override(
    pack_name: &str,
    id: &str,
    pack_c: &SemanticConstraint,
    ir_c: &SemanticConstraint,
) -> (SemanticConstraint, Option<String>) {
    match (pack_c, ir_c) {
        (
            SemanticConstraint::Contact { a, b, max_gap: p },
            SemanticConstraint::Contact { max_gap: u, .. },
        ) if *u > *p + 1e-9 => (
            SemanticConstraint::Contact {
                a: a.clone(),
                b: b.clone(),
                max_gap: *p,
            },
            Some(format!(
                "[CHECK] pack '{pack_name}' tolerance lock on '{id}': attempted to loosen max_gap from {p:.4} to {u:.4}; pack bound enforced"
            )),
        ),
        (
            SemanticConstraint::Grounded { part, max_z_offset: p },
            SemanticConstraint::Grounded { max_z_offset: u, .. },
        ) if *u > *p + 1e-9 => (
            SemanticConstraint::Grounded {
                part: part.clone(),
                max_z_offset: *p,
            },
            Some(format!(
                "[CHECK] pack '{pack_name}' tolerance lock on '{id}': attempted to loosen max_z_offset from {p:.4} to {u:.4}; pack bound enforced"
            )),
        ),
        (
            SemanticConstraint::Symmetry {
                left,
                right,
                axis,
                tolerance: p,
            },
            SemanticConstraint::Symmetry { tolerance: u, .. },
        ) if *u > *p + 1e-9 => (
            SemanticConstraint::Symmetry {
                left: left.clone(),
                right: right.clone(),
                axis: axis.clone(),
                tolerance: *p,
            },
            Some(format!(
                "[CHECK] pack '{pack_name}' tolerance lock on '{id}': attempted to loosen symmetry tolerance from {p:.4} to {u:.4}; pack bound enforced"
            )),
        ),
        (
            SemanticConstraint::ProportionRatio {
                a,
                b,
                axis,
                min_ratio: pmin,
                max_ratio: pmax,
            },
            SemanticConstraint::ProportionRatio {
                min_ratio: umin,
                max_ratio: umax,
                ..
            },
        ) if *umin < *pmin - 1e-9 || *umax > *pmax + 1e-9 => (
            SemanticConstraint::ProportionRatio {
                a: a.clone(),
                b: b.clone(),
                axis: axis.clone(),
                min_ratio: pmin.max(*umin),
                max_ratio: pmax.min(*umax),
            },
            Some(format!(
                "[CHECK] pack '{pack_name}' tolerance lock on '{id}': attempted to loosen ratio [{pmin:.4}, {pmax:.4}] to [{umin:.4}, {umax:.4}]; pack bound enforced"
            )),
        ),
        (
            SemanticConstraint::Distance {
                id: pid,
                a,
                b,
                axis,
                min: pmin,
                max: pmax,
            },
            SemanticConstraint::Distance {
                min: umin,
                max: umax,
                ..
            },
        ) if *umin < *pmin - 1e-9 || *umax > *pmax + 1e-9 => (
            SemanticConstraint::Distance {
                id: pid.clone(),
                a: a.clone(),
                b: b.clone(),
                axis: axis.clone(),
                min: pmin.max(*umin),
                max: pmax.min(*umax),
            },
            Some(format!(
                "[CHECK] pack '{pack_name}' tolerance lock on '{id}': attempted to loosen distance [{pmin:.4}, {pmax:.4}] to [{umin:.4}, {umax:.4}]; pack bound enforced"
            )),
        ),
        (
            SemanticConstraint::RatioOfDistances {
                id: pid,
                num,
                den,
                axis,
                min: pmin,
                max: pmax,
            },
            SemanticConstraint::RatioOfDistances {
                min: umin,
                max: umax,
                ..
            },
        ) if *umin < *pmin - 1e-9 || *umax > *pmax + 1e-9 => (
            SemanticConstraint::RatioOfDistances {
                id: pid.clone(),
                num: num.clone(),
                den: den.clone(),
                axis: axis.clone(),
                min: pmin.max(*umin),
                max: pmax.min(*umax),
            },
            Some(format!(
                "[CHECK] pack '{pack_name}' tolerance lock on '{id}': attempted to loosen ratio [{pmin:.4}, {pmax:.4}] to [{umin:.4}, {umax:.4}]; pack bound enforced"
            )),
        ),
        (
            SemanticConstraint::Count {
                id: pid,
                role,
                min: pmin,
                max: pmax,
            },
            SemanticConstraint::Count {
                min: umin,
                max: umax,
                ..
            },
        ) if *umin < *pmin || *umax > *pmax => (
            SemanticConstraint::Count {
                id: pid.clone(),
                role: role.clone(),
                min: (*pmin).max(*umin),
                max: (*pmax).min(*umax),
            },
            Some(format!(
                "[CHECK] pack '{pack_name}' tolerance lock on '{id}': attempted to loosen count [{pmin}, {pmax}] to [{umin}, {umax}]; pack bound enforced"
            )),
        ),
        (
            SemanticConstraint::Regularity {
                id: pid,
                group,
                axis,
                max_cv: p,
            },
            SemanticConstraint::Regularity { max_cv: u, .. },
        ) if *u > *p + 1e-9 => (
            SemanticConstraint::Regularity {
                id: pid.clone(),
                group: group.clone(),
                axis: axis.clone(),
                max_cv: *p,
            },
            Some(format!(
                "[CHECK] pack '{pack_name}' tolerance lock on '{id}': attempted to loosen max_cv from {p:.4} to {u:.4}; pack bound enforced"
            )),
        ),
        (
            SemanticConstraint::Attachment {
                id: pid,
                child_anchor,
                parent_part,
                max_gap: p,
            },
            SemanticConstraint::Attachment { max_gap: u, .. },
        ) if *u > *p + 1e-9 => (
            SemanticConstraint::Attachment {
                id: pid.clone(),
                child_anchor: child_anchor.clone(),
                parent_part: parent_part.clone(),
                max_gap: *p,
            },
            Some(format!(
                "[CHECK] pack '{pack_name}' tolerance lock on '{id}': attempted to loosen max_gap from {p:.4} to {u:.4}; pack bound enforced"
            )),
        ),
        _ => (ir_c.clone(), None),
    }
}

fn expand_single_pack(
    pack_ref: &PackRef,
    pack_idx: usize,
    ir_roles: &BTreeMap<String, RoleBinding>,
    merged_roles: &mut BTreeMap<String, RoleBinding>,
    merged_anchors: &mut BTreeMap<String, AnchorDef>,
    out_constraints: &mut Vec<EffectiveConstraint>,
    project_root: Option<&Path>,
) -> Result<(), String> {
    let spec = resolve_constraint_pack(&pack_ref.name, project_root)?;
    let level = pack_ref.tolerance_level.unwrap_or_default();
    let mult = spec.tolerance_multiplier(level);
    let prefix = format!("pack:{}:{pack_idx}", spec.id);

    for (k, v) in &pack_ref.role_map {
        merged_roles.entry(k.clone()).or_insert_with(|| v.clone());
    }

    let mut anchor_alias: BTreeMap<String, String> = BTreeMap::new();
    for (aname, adef) in &spec.anchors {
        let resolved_part = resolve_single_part(&adef.part, &pack_ref.role_map, ir_roles);
        let scoped_anchor = format!("{prefix}::{aname}");
        merged_anchors.insert(
            scoped_anchor.clone(),
            AnchorDef {
                part: resolved_part,
                rule: adef.rule.clone(),
            },
        );
        anchor_alias.insert(aname.clone(), scoped_anchor);
    }

    let map_anchor = |a: &str| -> String {
        anchor_alias
            .get(a)
            .cloned()
            .unwrap_or_else(|| a.to_string())
    };

    for (ci, raw_c) in spec.constraints.iter().enumerate() {
        let scaled = scale_constraint(raw_c, mult);
        let resolved = match scaled {
            SemanticConstraint::Contact { a, b, max_gap } => SemanticConstraint::Contact {
                a: resolve_single_part(&a, &pack_ref.role_map, ir_roles),
                b: resolve_single_part(&b, &pack_ref.role_map, ir_roles),
                max_gap,
            },
            SemanticConstraint::Grounded { part, max_z_offset } => SemanticConstraint::Grounded {
                part: resolve_single_part(&part, &pack_ref.role_map, ir_roles),
                max_z_offset,
            },
            SemanticConstraint::Symmetry {
                left,
                right,
                axis,
                tolerance,
            } => SemanticConstraint::Symmetry {
                left: resolve_single_part(&left, &pack_ref.role_map, ir_roles),
                right: resolve_single_part(&right, &pack_ref.role_map, ir_roles),
                axis,
                tolerance,
            },
            SemanticConstraint::ProportionRatio {
                a,
                b,
                axis,
                min_ratio,
                max_ratio,
            } => SemanticConstraint::ProportionRatio {
                a: resolve_single_part(&a, &pack_ref.role_map, ir_roles),
                b: resolve_single_part(&b, &pack_ref.role_map, ir_roles),
                axis,
                min_ratio,
                max_ratio,
            },
            SemanticConstraint::Distance {
                id,
                a,
                b,
                axis,
                min,
                max,
            } => SemanticConstraint::Distance {
                id,
                a: map_anchor(&a),
                b: map_anchor(&b),
                axis,
                min,
                max,
            },
            SemanticConstraint::RatioOfDistances {
                id,
                num,
                den,
                axis,
                min,
                max,
            } => SemanticConstraint::RatioOfDistances {
                id,
                num: [map_anchor(&num[0]), map_anchor(&num[1])],
                den: [map_anchor(&den[0]), map_anchor(&den[1])],
                axis,
                min,
                max,
            },
            SemanticConstraint::Count { id, role, min, max } => SemanticConstraint::Count {
                id,
                role: resolve_role_key(&role, &prefix, &pack_ref.role_map, merged_roles),
                min,
                max,
            },
            SemanticConstraint::Regularity {
                id,
                group,
                axis,
                max_cv,
            } => SemanticConstraint::Regularity {
                id,
                group: resolve_role_key(&group, &prefix, &pack_ref.role_map, merged_roles),
                axis,
                max_cv,
            },
            SemanticConstraint::Attachment {
                id,
                child_anchor,
                parent_part,
                max_gap,
            } => SemanticConstraint::Attachment {
                id,
                child_anchor: map_anchor(&child_anchor),
                parent_part: resolve_single_part(&parent_part, &pack_ref.role_map, ir_roles),
                max_gap,
            },
        };
        let base_id = constraint_default_id(&resolved, ci);
        let full_id = format!("{}:{}", spec.id, base_id);
        out_constraints.push(EffectiveConstraint {
            id: full_id,
            constraint: resolved,
            source_pack: Some(spec.id.clone()),
            lock_warning: None,
        });
    }

    Ok(())
}

pub fn expand_packs(
    ir: &ConstructionIr,
    project_root: Option<&Path>,
) -> Result<ExpandedPackPlan, String> {
    let mut merged_roles = ir.roles.clone();
    let mut merged_anchors: BTreeMap<String, AnchorDef> = BTreeMap::new();
    let mut effective: Vec<EffectiveConstraint> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    for (pi, pack_ref) in ir.packs.iter().enumerate() {
        expand_single_pack(
            pack_ref,
            pi,
            &ir.roles,
            &mut merged_roles,
            &mut merged_anchors,
            &mut effective,
            project_root,
        )?;
    }

    for (aname, adef) in &ir.anchors {
        let resolved_part = resolve_single_part(&adef.part, &BTreeMap::new(), &merged_roles);
        merged_anchors.insert(
            aname.clone(),
            AnchorDef {
                part: resolved_part,
                rule: adef.rule.clone(),
            },
        );
    }

    for (ci, raw_c) in ir.constraints.iter().enumerate() {
        let user_id = constraint_default_id(raw_c, ci);
        let user_key = constraint_semantic_key(raw_c);
        let mut matched_idx: Option<usize> = None;
        for (ei, eff) in effective.iter().enumerate() {
            if eff.source_pack.is_none() {
                continue;
            }
            let suffix = eff
                .id
                .split_once(':')
                .map(|(_, r)| r)
                .unwrap_or(eff.id.as_str());
            if eff.id == user_id
                || suffix == user_id
                || constraint_semantic_key(&eff.constraint) == user_key
            {
                matched_idx = Some(ei);
                break;
            }
        }
        if let Some(ei) = matched_idx {
            let pack_name = effective[ei]
                .source_pack
                .clone()
                .unwrap_or_else(|| "pack".into());
            let (locked_c, warn) =
                check_and_lock_override(&pack_name, &effective[ei].id, &effective[ei].constraint, raw_c);
            effective[ei].constraint = locked_c;
            if let Some(w) = warn {
                warnings.push(w.clone());
                effective[ei].lock_warning = Some(w);
            }
        } else {
            effective.push(EffectiveConstraint {
                id: user_id,
                constraint: raw_c.clone(),
                source_pack: None,
                lock_warning: None,
            });
        }
    }

    Ok(ExpandedPackPlan {
        roles: merged_roles,
        anchors: merged_anchors,
        constraints: effective,
        warnings,
    })
}
