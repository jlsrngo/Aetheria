
use crate::universal_construction::ir::{
    BooleanOpKind, ConstructionIr, GeometryIntent, LoftSectionSpec, MaterialSpec, ModifierOp,
    PrimitiveKind, SpatialRelation,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::f64::consts::PI;

fn is_valid_forma_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn check_finite(v: f64, ctx: &str) -> Result<(), String> {
    if !v.is_finite() {
        return Err(format!("[CHECK] {ctx}: non-finite number"));
    }
    Ok(())
}

fn check_pos(v: f64, ctx: &str) -> Result<(), String> {
    check_finite(v, ctx)?;
    if v <= 1e-6 {
        return Err(format!("[CHECK] {ctx}: must be > 0 (got {v})"));
    }
    Ok(())
}

fn fmt_num(v: f64) -> String {
    let clean = if v.abs() < 1e-9 { 0.0 } else { v };
    format!("{clean:.5}")
}

fn validate_geometry_intent(intent: &GeometryIntent, ctx: &str) -> Result<(), String> {
    match intent {
        GeometryIntent::Primitive {
            primitive, dims, ..
        } => {
            for (i, &d) in dims.iter().enumerate() {
                check_pos(d, &format!("{ctx}.dims[{i}]"))?;
            }
            match primitive {
                PrimitiveKind::Cone { top_ratio } => {
                    check_finite(*top_ratio, &format!("{ctx}.top_ratio"))?;
                    if *top_ratio < 0.0 || *top_ratio > 10.0 {
                        return Err(format!("[CHECK] {ctx}: cone top_ratio out of [0, 10]"));
                    }
                }
                PrimitiveKind::Torus { minor_ratio } => {
                    check_pos(*minor_ratio, &format!("{ctx}.minor_ratio"))?;
                    if *minor_ratio >= 0.95 {
                        return Err(format!("[CHECK] {ctx}: torus minor_ratio must be < 0.95"));
                    }
                }
                PrimitiveKind::Pipe { inner_ratio } => {
                    check_pos(*inner_ratio, &format!("{ctx}.inner_ratio"))?;
                    if *inner_ratio >= 0.98 {
                        return Err(format!("[CHECK] {ctx}: pipe inner_ratio must be < 0.98"));
                    }
                }
                PrimitiveKind::Gear {
                    teeth,
                    module,
                    bore_ratio,
                } => {
                    if *teeth < 6 || *teeth > 120 {
                        return Err(format!("[CHECK] {ctx}: gear teeth must be in 6..=120"));
                    }
                    check_pos(*module, &format!("{ctx}.module"))?;
                    check_finite(*bore_ratio, &format!("{ctx}.bore_ratio"))?;
                    if *bore_ratio < 0.0 || *bore_ratio >= 0.85 {
                        return Err(format!(
                            "[CHECK] {ctx}: gear bore_ratio must be in [0, 0.85)"
                        ));
                    }
                }
                _ => {}
            }
            Ok(())
        }
        GeometryIntent::Revolve { profile_2d, .. } => {
            if profile_2d.len() < 3 {
                return Err(format!(
                    "[CHECK] {ctx}: revolve requires >= 3 profile points"
                ));
            }
            for (i, &[r, z]) in profile_2d.iter().enumerate() {
                check_finite(r, &format!("{ctx}.profile_2d[{i}].r"))?;
                check_finite(z, &format!("{ctx}.profile_2d[{i}].z"))?;
                if r < 0.0 {
                    return Err(format!("[CHECK] {ctx}: revolve radius must be >= 0"));
                }
            }
            Ok(())
        }
        GeometryIntent::Loft {
            sections,
            thickness,
            ..
        } => {
            if sections.len() < 2 {
                return Err(format!("[CHECK] {ctx}: loft requires >= 2 sections"));
            }
            if let Some(t) = thickness {
                check_finite(*t, &format!("{ctx}.thickness"))?;
                if *t < 0.0 {
                    return Err(format!("[CHECK] {ctx}: loft thickness must be >= 0"));
                }
            }
            for (i, sec) in sections.iter().enumerate() {
                match sec {
                    LoftSectionSpec::Ellipse { z, rx, ry, cx, cy } => {
                        check_finite(*z, &format!("{ctx}.sections[{i}].z"))?;
                        check_pos(*rx, &format!("{ctx}.sections[{i}].rx"))?;
                        check_pos(*ry, &format!("{ctx}.sections[{i}].ry"))?;
                        check_finite(*cx, &format!("{ctx}.sections[{i}].cx"))?;
                        check_finite(*cy, &format!("{ctx}.sections[{i}].cy"))?;
                    }
                    LoftSectionSpec::Polygon { z, points } => {
                        check_finite(*z, &format!("{ctx}.sections[{i}].z"))?;
                        if points.len() < 3 {
                            return Err(format!(
                                "[CHECK] {ctx}.sections[{i}]: polygon requires >= 3 points"
                            ));
                        }
                        for &[x, y] in points {
                            check_finite(x, &format!("{ctx}.sections[{i}].x"))?;
                            check_finite(y, &format!("{ctx}.sections[{i}].y"))?;
                        }
                    }
                }
            }
            Ok(())
        }
        GeometryIntent::Sweep {
            profile_2d,
            profiles,
            path_3d,
            scales,
            ..
        } => {
            if path_3d.len() < 2 || path_3d.len() > 256 {
                return Err(format!(
                    "[CHECK] {ctx}: sweep path_3d must have 2..=256 points"
                ));
            }
            for &[x, y, z] in path_3d {
                check_finite(x, &format!("{ctx}.path.x"))?;
                check_finite(y, &format!("{ctx}.path.y"))?;
                check_finite(z, &format!("{ctx}.path.z"))?;
            }
            if let Some(profs) = profiles {
                if profs.len() < 2 {
                    return Err(format!(
                        "[CHECK] {ctx}: sweep profiles requires >= 2 stations"
                    ));
                }
                for p in profs {
                    if p.len() < 3 {
                        return Err(format!(
                            "[CHECK] {ctx}: sweep station profile requires >= 3 points"
                        ));
                    }
                }
            } else if profile_2d.len() < 3 {
                return Err(format!(
                    "[CHECK] {ctx}: sweep requires >= 3 profile_2d points"
                ));
            }
            if let Some(sk) = scales {
                if sk.len() < 2 {
                    return Err(format!(
                        "[CHECK] {ctx}: sweep scales requires >= 2 keyframes"
                    ));
                }
                for &[u, sc] in sk {
                    check_finite(u, &format!("{ctx}.scales.u"))?;
                    check_pos(sc, &format!("{ctx}.scales.scale"))?;
                }
            }
            Ok(())
        }
        GeometryIntent::SurfaceSheet {
            grid_rows,
            thickness,
            ..
        } => {
            check_pos(*thickness, &format!("{ctx}.thickness"))?;
            if grid_rows.len() < 2 {
                return Err(format!("[CHECK] {ctx}: surfaceSheet requires >= 2 rows"));
            }
            let cols = grid_rows[0].len();
            if cols < 2 {
                return Err(format!("[CHECK] {ctx}: surfaceSheet requires >= 2 cols"));
            }
            for (r, row) in grid_rows.iter().enumerate() {
                if row.len() != cols {
                    return Err(format!(
                        "[CHECK] {ctx}: surfaceSheet row {r} has {} cols (expected {cols})",
                        row.len()
                    ));
                }
                for &[x, y, z] in row {
                    check_finite(x, &format!("{ctx}.grid.x"))?;
                    check_finite(y, &format!("{ctx}.grid.y"))?;
                    check_finite(z, &format!("{ctx}.grid.z"))?;
                }
            }
            Ok(())
        }
        GeometryIntent::BooleanCombine {
            base,
            tool,
            tool_offset,
            ..
        } => {
            validate_geometry_intent(base, &format!("{ctx}.base"))?;
            validate_geometry_intent(tool, &format!("{ctx}.tool"))?;
            for &v in tool_offset {
                check_finite(v, &format!("{ctx}.tool_offset"))?;
            }
            Ok(())
        }
        GeometryIntent::SdfBlend {
            base,
            tool,
            tool_offset,
            blend_radius,
            voxel_size,
            ..
        } => {
            validate_geometry_intent(base, &format!("{ctx}.base"))?;
            validate_geometry_intent(tool, &format!("{ctx}.tool"))?;
            for &v in tool_offset {
                check_finite(v, &format!("{ctx}.tool_offset"))?;
            }
            check_pos(*blend_radius, &format!("{ctx}.blend_radius"))?;
            if let Some(vs) = voxel_size {
                check_pos(*vs, &format!("{ctx}.voxel_size"))?;
            }
            Ok(())
        }
        GeometryIntent::SdfHalfspace {
            planes,
            blend_k,
            bounds_min,
            bounds_max,
            voxel_size,
            ..
        } => {
            if planes.len() < 4 {
                return Err(format!(
                    "[CHECK] {ctx}: sdfHalfspace requires >= 4 oriented planes"
                ));
            }
            check_finite(*blend_k, &format!("{ctx}.blend_k"))?;
            if *blend_k < 0.0 {
                return Err(format!("[CHECK] {ctx}: blend_k must be >= 0"));
            }
            check_pos(*voxel_size, &format!("{ctx}.voxel_size"))?;
            for i in 0..3 {
                check_finite(bounds_min[i], &format!("{ctx}.bounds_min[{i}]"))?;
                check_finite(bounds_max[i], &format!("{ctx}.bounds_max[{i}]"))?;
                if bounds_max[i] <= bounds_min[i] {
                    return Err(format!(
                        "[CHECK] {ctx}: bounds_max[{i}] must exceed bounds_min[{i}]"
                    ));
                }
            }
            for (pi, (n, off)) in planes.iter().enumerate() {
                for c in n {
                    check_finite(*c, &format!("{ctx}.planes[{pi}].normal"))?;
                }
                if n[0] * n[0] + n[1] * n[1] + n[2] * n[2] <= 1e-12 {
                    return Err(format!("[CHECK] {ctx}.planes[{pi}]: zero normal"));
                }
                check_finite(*off, &format!("{ctx}.planes[{pi}].offset"))?;
            }
            Ok(())
        }
        GeometryIntent::UnionAll { items } => {
            if items.len() < 2 {
                return Err(format!(
                    "[CHECK] {ctx}: unionAll requires >= 2 geometry items"
                ));
            }
            for (i, item) in items.iter().enumerate() {
                validate_geometry_intent(item, &format!("{ctx}.items[{i}]"))?;
            }
            Ok(())
        }
        GeometryIntent::DynamicRibbon {
            nodes,
            widths,
            thickness,
            ref_normal,
        } => {
            if nodes.len() < 2 {
                return Err(format!(
                    "[CHECK] {ctx}: dynamicRibbon requires >= 2 chain nodes"
                ));
            }
            if widths.is_empty() {
                return Err(format!(
                    "[CHECK] {ctx}: dynamicRibbon requires >= 1 width value"
                ));
            }
            check_pos(*thickness, &format!("{ctx}.thickness"))?;
            for (i, &[x, y, z]) in nodes.iter().enumerate() {
                check_finite(x, &format!("{ctx}.nodes[{i}].x"))?;
                check_finite(y, &format!("{ctx}.nodes[{i}].y"))?;
                check_finite(z, &format!("{ctx}.nodes[{i}].z"))?;
            }
            for (i, &w) in widths.iter().enumerate() {
                check_pos(w, &format!("{ctx}.widths[{i}]"))?;
            }
            if let Some(rn) = ref_normal {
                for c in rn {
                    check_finite(*c, &format!("{ctx}.ref_normal"))?;
                }
            }
            Ok(())
        }
        GeometryIntent::ConformalPatch {
            radius,
            yaw_half_deg,
            pitch_half_deg,
            radial_scale,
            thickness,
            ..
        } => {
            check_pos(*radius, &format!("{ctx}.radius"))?;
            check_pos(*yaw_half_deg, &format!("{ctx}.yaw_half_deg"))?;
            check_pos(*pitch_half_deg, &format!("{ctx}.pitch_half_deg"))?;
            if let Some(rs) = radial_scale {
                check_pos(*rs, &format!("{ctx}.radial_scale"))?;
            }
            if let Some(t) = thickness {
                check_pos(*t, &format!("{ctx}.thickness"))?;
            }
            Ok(())
        }
        GeometryIntent::TaperedCapsule {
            r_bottom,
            r_top,
            length,
            ..
        } => {
            check_pos(*r_bottom, &format!("{ctx}.r_bottom"))?;
            check_pos(*r_top, &format!("{ctx}.r_top"))?;
            check_pos(*length, &format!("{ctx}.length"))?;
            Ok(())
        }
        GeometryIntent::OpenSheet {
            grid_rows,
            thickness,
            ..
        } => {
            if grid_rows.len() < 2 {
                return Err(format!("[CHECK] {ctx}: openSheet requires >= 2 rows"));
            }
            let cols = grid_rows[0].len();
            if cols < 2 {
                return Err(format!("[CHECK] {ctx}: openSheet requires >= 2 cols"));
            }
            for (r, row) in grid_rows.iter().enumerate() {
                if row.len() != cols {
                    return Err(format!(
                        "[CHECK] {ctx}: openSheet row {r} has {} cols (expected {cols})",
                        row.len()
                    ));
                }
                for &[x, y, z] in row {
                    check_finite(x, &format!("{ctx}.grid.x"))?;
                    check_finite(y, &format!("{ctx}.grid.y"))?;
                    check_finite(z, &format!("{ctx}.grid.z"))?;
                }
            }
            if let Some(t) = thickness {
                check_pos(*t, &format!("{ctx}.thickness"))?;
            }
            Ok(())
        }
        GeometryIntent::StrokeFx { points, .. } => {
            if points.len() < 2 {
                return Err(format!("[CHECK] {ctx}: strokeFx requires >= 2 points"));
            }
            for (i, pt) in points.iter().enumerate() {
                for c in pt.pos {
                    check_finite(c, &format!("{ctx}.points[{i}].pos"))?;
                }
                check_pos(pt.radius, &format!("{ctx}.points[{i}].radius"))?;
            }
            Ok(())
        }
        GeometryIntent::SlashArc {
            origin,
            radius,
            start_deg,
            end_deg,
            max_width,
            ..
        } => {
            for c in origin {
                check_finite(*c, &format!("{ctx}.origin"))?;
            }
            check_pos(*radius, &format!("{ctx}.radius"))?;
            check_finite(*start_deg, &format!("{ctx}.start_deg"))?;
            check_finite(*end_deg, &format!("{ctx}.end_deg"))?;
            check_pos(*max_width, &format!("{ctx}.max_width"))?;
            Ok(())
        }
        GeometryIntent::ParametricSpec { builder, spec, .. } => {
            if builder.trim().is_empty() {
                return Err(format!("[CHECK] {ctx}.builder must not be empty"));
            }
            if !spec.is_object() {
                return Err(format!("[CHECK] {ctx}.spec must be a JSON object"));
            }
            Ok(())
        }
        GeometryIntent::TwoViewContourLoft {
            slices,
            z_min,
            z_max,
            ..
        } => {
            check_finite(*z_min, &format!("{ctx}.z_min"))?;
            check_finite(*z_max, &format!("{ctx}.z_max"))?;
            if *z_max <= *z_min + 1e-6 {
                return Err(format!("[CHECK] {ctx}: z_max must exceed z_min"));
            }
            validate_contour_slices(slices, ctx)
        }
    }
}

fn validate_contour_slices(
    slices: &[geometry::core::contour_fit::ContourSlice2View],
    ctx: &str,
) -> Result<(), String> {
    if slices.len() < 2 {
        return Err(format!("[CHECK] {ctx}: requires >= 2 contour slices"));
    }
    for (i, s) in slices.iter().enumerate() {
        check_finite(s.t, &format!("{ctx}.slices[{i}].t"))?;
        check_finite(s.x_min, &format!("{ctx}.slices[{i}].x_min"))?;
        check_finite(s.x_max, &format!("{ctx}.slices[{i}].x_max"))?;
        check_finite(s.y_min, &format!("{ctx}.slices[{i}].y_min"))?;
        check_finite(s.y_max, &format!("{ctx}.slices[{i}].y_max"))?;
        if s.t < 0.0 || s.t > 1.0 {
            return Err(format!(
                "[CHECK] {ctx}.slices[{i}].t={} out of [0, 1]",
                s.t
            ));
        }
        if s.x_max <= s.x_min + 1e-6 || s.y_max <= s.y_min + 1e-6 {
            return Err(format!(
                "[CHECK] {ctx}.slices[{i}]: x_max must exceed x_min and y_max must exceed y_min"
            ));
        }
    }
    Ok(())
}

fn validate_modifier_op(op: &ModifierOp, ctx: &str) -> Result<(), String> {
    match op {
        ModifierOp::Sculpt {
            center,
            radius,
            strength,
            direction,
            ..
        } => {
            for &c in center {
                check_finite(c, &format!("{ctx}.sculpt.center"))?;
            }
            for &d in direction {
                check_finite(d, &format!("{ctx}.sculpt.direction"))?;
            }
            check_pos(*radius, &format!("{ctx}.sculpt.radius"))?;
            check_finite(*strength, &format!("{ctx}.sculpt.strength"))?;
            Ok(())
        }
        ModifierOp::NoiseDisplace { scale, amp, .. }
        | ModifierOp::WorleyDisplace { scale, amp, .. } => {
            check_pos(*scale, &format!("{ctx}.displace.scale"))?;
            check_finite(*amp, &format!("{ctx}.displace.amp"))?;
            Ok(())
        }
        ModifierOp::SmoothNormals { angle_deg, .. } => {
            check_finite(*angle_deg, &format!("{ctx}.smoothNormals.angle_deg"))?;
            Ok(())
        }
        ModifierOp::Pivot { mode, at } => {
            if mode.is_none() && at.is_none() {
                return Err(format!("[CHECK] {ctx}.pivot: requires mode or at"));
            }
            if let Some(p) = at {
                for &c in p {
                    check_finite(c, &format!("{ctx}.pivot.at"))?;
                }
            }
            Ok(())
        }
        ModifierOp::ContourFit {
            slices,
            strength,
            preserve_sharp_deg,
            ..
        } => {
            validate_contour_slices(slices, &format!("{ctx}.contourFit"))?;
            if let Some(st) = strength {
                check_finite(*st, &format!("{ctx}.contourFit.strength"))?;
                if *st < 0.0 || *st > 1.0 {
                    return Err(format!(
                        "[CHECK] {ctx}.contourFit.strength must be in [0, 1]"
                    ));
                }
            }
            if let Some(deg) = preserve_sharp_deg {
                check_finite(*deg, &format!("{ctx}.contourFit.preserve_sharp_deg"))?;
                if *deg < 5.0 || *deg > 175.0 {
                    return Err(format!(
                        "[CHECK] {ctx}.contourFit.preserve_sharp_deg must be in [5, 175]"
                    ));
                }
            }
            Ok(())
        }
        ModifierOp::SharpFair {
            iterations,
            crease_deg,
        } => {
            if *iterations > 32 {
                return Err(format!(
                    "[CHECK] {ctx}.sharpFair.iterations must be <= 32"
                ));
            }
            if let Some(deg) = crease_deg {
                check_finite(*deg, &format!("{ctx}.sharpFair.crease_deg"))?;
                if *deg < 5.0 || *deg > 175.0 {
                    return Err(format!(
                        "[CHECK] {ctx}.sharpFair.crease_deg must be in [5, 175]"
                    ));
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

pub fn validate_and_order_ir(ir: &ConstructionIr) -> Result<Vec<usize>, String> {
    if ir.object_id.trim().is_empty() {
        return Err("[CHECK] ConstructionIr.object_id cannot be empty".into());
    }
    if ir.components.is_empty() {
        return Err("[CHECK] ConstructionIr must contain >= 1 component".into());
    }
    if !matches!(ir.unit.as_str(), "m" | "cm" | "mm" | "um" | "in" | "ft") {
        return Err(format!("[CHECK] invalid unit '{}'", ir.unit));
    }

    let mut id_to_idx: BTreeMap<String, usize> = BTreeMap::new();
    for (idx, c) in ir.components.iter().enumerate() {
        if !is_valid_forma_ident(&c.id) {
            return Err(format!(
                "[CHECK] component id '{}' is not a valid Forma-Pipe identifier",
                c.id
            ));
        }
        if id_to_idx.insert(c.id.clone(), idx).is_some() {
            return Err(format!("[CHECK] duplicate component id '{}'", c.id));
        }
        validate_geometry_intent(&c.geometry, &format!("component '{}'", c.id))?;
        for (mi, m) in c.modifiers.iter().enumerate() {
            validate_modifier_op(m, &format!("component '{}'.modifiers[{mi}]", c.id))?;
        }
    }

    let n = ir.components.len();
    let mut in_deg = vec![0usize; n];
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];

    for (idx, c) in ir.components.iter().enumerate() {
        let mut deps: BTreeSet<usize> = BTreeSet::new();
        if let Some(ref p) = c.parent {
            let &pi = id_to_idx.get(p).ok_or_else(|| {
                format!(
                    "[CHECK] component '{}' references unknown parent '{}'",
                    c.id, p
                )
            })?;
            deps.insert(pi);
        }
        let target_opt = match &c.placement {
            SpatialRelation::Absolute { .. } => None,
            SpatialRelation::RelativeTo { target, .. }
            | SpatialRelation::OnTopOf { target, .. }
            | SpatialRelation::FlushWith { target, .. } => Some(target.as_str()),
            SpatialRelation::SymmetricPair { mirror_of, .. } => Some(mirror_of.as_str()),
        };
        if let Some(t) = target_opt {
            let &ti = id_to_idx.get(t).ok_or_else(|| {
                format!(
                    "[CHECK] component '{}' placement references unknown target '{}'",
                    c.id, t
                )
            })?;
            deps.insert(ti);
        }
        if deps.contains(&idx) {
            return Err(format!("[CHECK] component '{}' depends on itself", c.id));
        }
        for dep in deps {
            adj[dep].push(idx);
            in_deg[idx] += 1;
        }
    }

    let mut q: VecDeque<usize> = VecDeque::new();
    for (idx, &deg) in in_deg.iter().enumerate() {
        if deg == 0 {
            q.push_back(idx);
        }
    }
    let mut order = Vec::with_capacity(n);
    while let Some(u) = q.pop_front() {
        order.push(u);
        for &v in &adj[u] {
            in_deg[v] -= 1;
            if in_deg[v] == 0 {
                q.push_back(v);
            }
        }
    }
    if order.len() != n {
        return Err("[CHECK] cycle detected in component hierarchy/placement DAG".into());
    }

    if let Some([lo, hi]) = ir.overall_bounds_tolerance {
        if !lo.is_finite() || !hi.is_finite() || lo <= 0.0 || hi < lo {
            return Err(format!(
                "[CHECK] invalid overallBoundsTolerance [{lo}, {hi}] (expected 0 < min <= max)"
            ));
        }
    }

    for (idx, p) in ir.packs.iter().enumerate() {
        if p.name.trim().is_empty() {
            return Err(format!("[CHECK] packs[{idx}].name cannot be empty"));
        }
        if !p.name.trim().ends_with(".json") {
            let cat = crate::construction::packs::ConstraintPackCatalog::load_embedded();
            if cat.find(&p.name).is_none() {
                return Err(format!(
                    "[CHECK] packs[{idx}] unknown pack '{}' (valid: {:?})",
                    p.name,
                    cat.list_ids()
                ));
            }
        }
    }

    for (aname, adef) in &ir.anchors {
        if aname.trim().is_empty() {
            return Err("[CHECK] anchor name cannot be empty".into());
        }
        if adef.part.trim().is_empty() {
            return Err(format!("[CHECK] anchor '{aname}' part/role cannot be empty"));
        }
    }

    for (ci, c) in ir.constraints.iter().enumerate() {
        match c {
            crate::construction::ir::SemanticConstraint::Distance { min, max, .. }
            | crate::construction::ir::SemanticConstraint::RatioOfDistances { min, max, .. } => {
                if !min.is_finite() || !max.is_finite() || *min < 0.0 || *max < *min {
                    return Err(format!(
                        "[CHECK] constraints[{ci}] requires finite 0 <= min <= max (got [{min}, {max}])"
                    ));
                }
            }
            crate::construction::ir::SemanticConstraint::Count { min, max, .. } => {
                if max < min {
                    return Err(format!(
                        "[CHECK] constraints[{ci}] count requires min <= max (got [{min}, {max}])"
                    ));
                }
            }
            crate::construction::ir::SemanticConstraint::Regularity { max_cv, .. } => {
                if !max_cv.is_finite() || *max_cv < 0.0 {
                    return Err(format!(
                        "[CHECK] constraints[{ci}] regularity maxCv must be finite >= 0"
                    ));
                }
            }
            crate::construction::ir::SemanticConstraint::Attachment { max_gap, .. } => {
                if !max_gap.is_finite() || *max_gap < 0.0 {
                    return Err(format!(
                        "[CHECK] constraints[{ci}] attachment maxGap must be finite >= 0"
                    ));
                }
            }
            _ => {}
        }
    }

    Ok(order)
}

pub const CONSTRUCTION_CONSTRAINTS_SPEC: &str = r#"ConstructionIr Measurable Constraints Schema:
- roles: { "<role>": "<partId>" | ["<partId>", ...] }
- anchors: { "<name>": { "part": "<partId|role>", "rule": { "kind": "extremum", "axis": "x|y|z", "dir": "min|max" } | { "kind": "centroid" } | { "kind": "section_stat", "axis": "x|y|z", "at": 0..1, "stat_axis"?: "x|y|z", "stat": "center|min|max" } | { "kind": "b_box_corner", "x": "min|max", "y": "min|max", "z": "min|max" } } }
- packs: [{ "name": "<packId|workspace.json>", "roleMap": { "<packRole>": "<partId>" | [...] }, "scaleRole"?: "<role>", "toleranceLevel"?: "ketat"|"normal"|"longgar" }]
- overallBoundsTolerance?: [minRatio, maxRatio] (recommended e.g. [0.85, 1.15])
- constraints:
  * { "type": "distance", "id"?, "a": "<anchor>", "b": "<anchor>", "axis"?: "x|y|z", "min", "max" }
  * { "type": "ratioOfDistances", "id"?, "num": ["<a0>","<a1>"], "den": ["<b0>","<b1>"], "axis"?: "x|y|z", "min", "max" }
  * { "type": "count", "id"?, "role": "<role>", "min", "max" }
  * { "type": "regularity", "id"?, "group": "<role>", "axis": "x|y|z", "maxCv" }
  * { "type": "attachment", "id"?, "childAnchor": "<anchor>", "parentPart": "<partId|role>", "maxGap" }
  * { "type": "symmetry", "left": "<part|role>", "right": "<part|role>", "axis": "x|y|z", "tolerance" } (surface mirror distance via geometry::measure)
  * { "type": "contact", "a", "b", "max_gap" } | { "type": "grounded", "part", "max_z_offset" } | { "type": "proportionRatio", "a", "b", "axis", "min_ratio", "max_ratio" }
- Pack tolerance lock: IR constraints cannot loosen pack tolerances (attempts emit [CHECK] warnings and keep strict pack bounds).
- Report: ConstraintEvalResult { id, kind, measured, targetMin, targetMax, error, passed, hint, summary, warning? }."#;

pub fn emit_geometry_expr(intent: &GeometryIntent) -> String {
    match intent {
        GeometryIntent::Primitive {
            primitive,
            dims,
            segments,
        } => {
            let [dx, dy, dz] = *dims;
            let segs = segments.unwrap_or(24).clamp(6, 96);
            match primitive {
                PrimitiveKind::Box => {
                    format!("box({}, {}, {})", fmt_num(dx), fmt_num(dy), fmt_num(dz))
                }
                PrimitiveKind::Cylinder => {
                    let r = 0.5 * dx;
                    let base = format!("cyl(r={}, h={}, segs={segs})", fmt_num(r), fmt_num(dz));
                    if (dx - dy).abs() > 1e-5 {
                        format!("{base} | scale(1.0, {}, 1.0)", fmt_num(dy / dx))
                    } else {
                        base
                    }
                }
                PrimitiveKind::Cone { top_ratio } => {
                    let r0 = 0.5 * dx;
                    let r1 = (r0 * (*top_ratio)).max(0.0);
                    let base = format!(
                        "cone(r0={}, r1={}, h={}, segs={segs})",
                        fmt_num(r0),
                        fmt_num(r1),
                        fmt_num(dz)
                    );
                    if (dx - dy).abs() > 1e-5 {
                        format!("{base} | scale(1.0, {}, 1.0)", fmt_num(dy / dx))
                    } else {
                        base
                    }
                }
                PrimitiveKind::Sphere => {
                    let base = format!("sphere(r=0.5, segs={segs})");
                    format!(
                        "{base} | scale({}, {}, {})",
                        fmt_num(dx),
                        fmt_num(dy),
                        fmt_num(dz)
                    )
                }
                PrimitiveKind::Torus { minor_ratio } => {
                    let major = 0.5 * dx;
                    let minor = major * (*minor_ratio);
                    format!(
                        "torus(R={}, r={}, segs={segs})",
                        fmt_num(major),
                        fmt_num(minor)
                    )
                }
                PrimitiveKind::Pipe { inner_ratio } => {
                    let ro = 0.5 * dx;
                    let ri = ro * (*inner_ratio);
                    format!(
                        "pipe(r_out={}, r_in={}, h={}, segs={segs})",
                        fmt_num(ro),
                        fmt_num(ri),
                        fmt_num(dz)
                    )
                }
                PrimitiveKind::Gear {
                    teeth,
                    module,
                    bore_ratio,
                } => {
                    let pitch_r = 0.5 * (*teeth as f64) * (*module);
                    let bore_r = pitch_r * (*bore_ratio);
                    if bore_r > 1e-5 {
                        format!(
                            "gear(teeth={teeth}, module={}, h={}, bore={})",
                            fmt_num(*module),
                            fmt_num(dz),
                            fmt_num(bore_r)
                        )
                    } else {
                        format!(
                            "gear(teeth={teeth}, module={}, h={})",
                            fmt_num(*module),
                            fmt_num(dz)
                        )
                    }
                }
            }
        }
        GeometryIntent::Revolve {
            profile_2d,
            segments,
        } => {
            let segs = segments.unwrap_or(28).clamp(8, 96);
            let pts: Vec<String> = profile_2d
                .iter()
                .map(|&[r, z]| format!("({}, {})", fmt_num(r), fmt_num(z)))
                .collect();
            format!("revolve([{}], segs={segs})", pts.join(", "))
        }
        GeometryIntent::Loft {
            sections,
            segments,
            thickness,
            smooth,
        } => {
            let segs = segments.unwrap_or(20).clamp(8, 64);
            let mut sec_strs = Vec::with_capacity(sections.len());
            for sec in sections {
                match sec {
                    LoftSectionSpec::Ellipse { z, rx, ry, cx, cy } => {
                        let ring: Vec<String> = (0..segs)
                            .map(|i| {
                                let a = 2.0 * PI * (i as f64) / (segs as f64);
                                format!(
                                    "({}, {})",
                                    fmt_num(cx + rx * a.cos()),
                                    fmt_num(cy + ry * a.sin())
                                )
                            })
                            .collect();
                        sec_strs.push(format!("({}, [{}])", fmt_num(*z), ring.join(", ")));
                    }
                    LoftSectionSpec::Polygon { z, points } => {
                        let ring: Vec<String> = points
                            .iter()
                            .map(|&[x, y]| format!("({}, {})", fmt_num(x), fmt_num(y)))
                            .collect();
                        sec_strs.push(format!("({}, [{}])", fmt_num(*z), ring.join(", ")));
                    }
                }
            }
            let mut args = vec![format!("[{}]", sec_strs.join(", ")), format!("segs={segs}")];
            if let Some(t) = thickness {
                if *t > 1e-6 {
                    args.push(format!("thickness={}", fmt_num(*t)));
                }
            }
            if smooth.unwrap_or(true) {
                args.push("smooth=1".to_string());
            }
            format!("loft({})", args.join(", "))
        }
        GeometryIntent::Sweep {
            profile_2d,
            profiles,
            path_3d,
            scale_end,
            scales,
            twist_deg,
            closed,
        } => {
            let path_s: Vec<String> = path_3d
                .iter()
                .map(|&[x, y, z]| format!("({}, {}, {})", fmt_num(x), fmt_num(y), fmt_num(z)))
                .collect();
            let mut args = Vec::new();
            if let Some(profs) = profiles {
                let ps: Vec<String> = profs
                    .iter()
                    .map(|p| {
                        let pts: Vec<String> = p
                            .iter()
                            .map(|&[x, y]| format!("({}, {})", fmt_num(x), fmt_num(y)))
                            .collect();
                        format!("[{}]", pts.join(", "))
                    })
                    .collect();
                args.push(format!("profiles=[{}]", ps.join(", ")));
                args.push(format!("path=[{}]", path_s.join(", ")));
            } else {
                let prof_s: Vec<String> = profile_2d
                    .iter()
                    .map(|&[x, y]| format!("({}, {})", fmt_num(x), fmt_num(y)))
                    .collect();
                args.push(format!("profile=[{}]", prof_s.join(", ")));
                args.push(format!("path=[{}]", path_s.join(", ")));
            }
            if let Some(sk) = scales {
                let ss: Vec<String> = sk
                    .iter()
                    .map(|&[u, s]| format!("({}, {})", fmt_num(u), fmt_num(s)))
                    .collect();
                args.push(format!("scales=[{}]", ss.join(", ")));
            } else if let Some(se) = scale_end {
                args.push(format!("scale_end={}", fmt_num(*se)));
            }
            if let Some(tw) = twist_deg {
                if tw.abs() > 1e-6 {
                    args.push(format!("twist={}", fmt_num(*tw)));
                }
            }
            if closed.unwrap_or(false) {
                args.push("closed=1".to_string());
            }
            format!("sweep({})", args.join(", "))
        }
        GeometryIntent::SurfaceSheet {
            grid_rows,
            thickness,
            wrap_u,
            smooth,
        } => {
            let rows_s: Vec<String> = grid_rows
                .iter()
                .map(|row| {
                    let pts: Vec<String> = row
                        .iter()
                        .map(|&[x, y, z]| {
                            format!("({}, {}, {})", fmt_num(x), fmt_num(y), fmt_num(z))
                        })
                        .collect();
                    format!("[{}]", pts.join(", "))
                })
                .collect();
            let mut args = vec![
                format!("[{}]", rows_s.join(", ")),
                format!("thickness={}", fmt_num(*thickness)),
            ];
            if wrap_u.unwrap_or(false) {
                args.push("wrap_u=1".to_string());
            }
            if smooth.unwrap_or(true) {
                args.push("smooth=1".to_string());
            }
            format!("sheet({})", args.join(", "))
        }
        GeometryIntent::BooleanCombine {
            op,
            base,
            tool,
            tool_offset,
        } => {
            let base_expr = emit_geometry_expr(base);
            let tool_expr = emit_geometry_expr(tool);
            let op_name = match op {
                BooleanOpKind::Union => "add",
                BooleanOpKind::Subtract => "sub",
                BooleanOpKind::Intersect => "intersect",
            };
            let [ox, oy, oz] = *tool_offset;
            if ox.abs() > 1e-6 || oy.abs() > 1e-6 || oz.abs() > 1e-6 {
                format!(
                    "{base_expr} | {op_name}({tool_expr}, at=({}, {}, {}))",
                    fmt_num(ox),
                    fmt_num(oy),
                    fmt_num(oz)
                )
            } else {
                format!("{base_expr} | {op_name}({tool_expr})")
            }
        }
        GeometryIntent::SdfBlend {
            op,
            base,
            tool,
            tool_offset,
            blend_radius,
            voxel_size,
        } => {
            let base_expr = emit_geometry_expr(base);
            let tool_expr = emit_geometry_expr(tool);
            let op_name = match op {
                BooleanOpKind::Union => "union",
                BooleanOpKind::Subtract => "cut",
                BooleanOpKind::Intersect => "intersect",
            };
            let mut args = vec![tool_expr, format!("blend={}", fmt_num(*blend_radius))];
            if let Some(vs) = voxel_size {
                args.push(format!("voxel_size={}", fmt_num(*vs)));
            }
            let [ox, oy, oz] = *tool_offset;
            if ox.abs() > 1e-6 || oy.abs() > 1e-6 || oz.abs() > 1e-6 {
                args.push(format!("at=({}, {}, {})", fmt_num(ox), fmt_num(oy), fmt_num(oz)));
            }
            format!("{base_expr} | {op_name}({})", args.join(", "))
        }
        GeometryIntent::UnionAll { items } => {
            let exprs: Vec<String> = items.iter().map(emit_geometry_expr).collect();
            format!("union([{}])", exprs.join(", "))
        }
        GeometryIntent::SdfHalfspace { .. } => "# direct:geometry::core::sdf::extract_sdf_field".to_string(),
        GeometryIntent::DynamicRibbon { .. } => "# direct:geometry::core::surfaces::make_ribbon_from_chain".to_string(),
        GeometryIntent::ConformalPatch { .. } => "# direct:geometry::core::surfaces::make_conformal_spherical_patch".to_string(),
        GeometryIntent::TaperedCapsule { .. } => "# direct:geometry::core::surfaces::make_tapered_capsule".to_string(),
        GeometryIntent::OpenSheet { .. } => "# direct:geometry::core::surfaces::make_open_sheet".to_string(),
        GeometryIntent::StrokeFx { .. } => "# direct:geometry::stroke_fx::stroke_to_polymesh".to_string(),
        GeometryIntent::SlashArc { .. } => "# direct:geometry::stroke_fx::generate_slash_arc_mesh".to_string(),
        GeometryIntent::ParametricSpec { builder, .. } => format!("# direct:parametric_spec:{builder}"),
        GeometryIntent::TwoViewContourLoft { .. } => {
            "# direct:geometry::core::contour_fit::build_two_view_contour_loft".to_string()
        }
    }
}

pub fn materialize_direct_geometry_intent(
    intent: &GeometryIntent,
    op_id: u32,
) -> Result<Option<geometry::core::PolyMesh>, String> {
    use geometry::core::{sdf, surfaces};
    use geometry::core::math::Vec3 as FVec3;
    match intent {
        GeometryIntent::SdfHalfspace {
            planes,
            blend_k,
            bounds_min,
            bounds_max,
            voxel_size,
            smooth_iters,
        } => {
            let hs: Vec<sdf::HalfSpacePlane> = planes
                .iter()
                .map(|&(n, off)| sdf::HalfSpacePlane::new(FVec3::new(n[0], n[1], n[2]), off))
                .collect();
            let bmin = FVec3::new(bounds_min[0], bounds_min[1], bounds_min[2]);
            let bmax = FVec3::new(bounds_max[0], bounds_max[1], bounds_max[2]);
            let bk = *blend_k;
            let mesh = sdf::extract_sdf_field(
                bmin,
                bmax,
                *voxel_size,
                |p| sdf::smooth_halfspace_sdf(p, &hs, bk),
                smooth_iters.unwrap_or(2),
                op_id,
            )?;
            Ok(Some(mesh))
        }
        GeometryIntent::DynamicRibbon {
            nodes,
            widths,
            thickness,
            ref_normal,
        } => {
            let pts: Vec<FVec3> = nodes
                .iter()
                .map(|&[x, y, z]| FVec3::new(x, y, z))
                .collect();
            let rn = ref_normal
                .map(|[x, y, z]| FVec3::new(x, y, z))
                .unwrap_or_else(|| FVec3::new(0.0, -1.0, 0.0));
            let mesh = surfaces::make_ribbon_from_chain(&pts, widths, *thickness, rn, op_id)?;
            Ok(Some(mesh))
        }
        GeometryIntent::ConformalPatch {
            radius,
            yaw_half_deg,
            pitch_half_deg,
            segs_u,
            segs_v,
            radial_scale,
            thickness,
        } => {
            let patch = surfaces::make_conformal_spherical_patch(
                *radius,
                yaw_half_deg.to_radians(),
                pitch_half_deg.to_radians(),
                segs_u.unwrap_or(10),
                segs_v.unwrap_or(8),
                radial_scale.unwrap_or(1.015),
                op_id,
            );
            let out = if let Some(t) = thickness {
                if *t > 1e-5 {
                    geometry::core::deform::solidify_mesh(&patch, *t, 1.0, false, op_id.saturating_add(1))?
                } else {
                    patch
                }
            } else {
                patch
            };
            Ok(Some(out))
        }
        GeometryIntent::TaperedCapsule {
            r_bottom,
            r_top,
            length,
            segments,
            hemi_rings,
        } => {
            let mesh = surfaces::make_tapered_capsule(
                *r_bottom,
                *r_top,
                *length,
                segments.unwrap_or(16),
                hemi_rings.unwrap_or(5),
                op_id,
            );
            Ok(Some(mesh))
        }
        GeometryIntent::OpenSheet {
            grid_rows,
            wrap_u,
            thickness,
        } => {
            let grid: Vec<Vec<FVec3>> = grid_rows
                .iter()
                .map(|row| row.iter().map(|&[x, y, z]| FVec3::new(x, y, z)).collect())
                .collect();
            let sheet = surfaces::make_open_sheet(&grid, wrap_u.unwrap_or(false), op_id)?;
            let out = if let Some(t) = thickness {
                if *t > 1e-5 {
                    geometry::core::deform::solidify_mesh(&sheet, *t, 0.0, false, op_id.saturating_add(1))?
                } else {
                    sheet
                }
            } else {
                sheet
            };
            Ok(Some(out))
        }
        GeometryIntent::StrokeFx {
            points,
            radial_sides,
            color,
            emissive,
        } => {
            let spec = geometry::stroke_fx::StrokeSpec {
                points: points.clone(),
                radial_sides: radial_sides.unwrap_or(4),
                color: color.unwrap_or([1.0, 0.96, 0.85, 1.0]),
                emissive: emissive.unwrap_or([0.45, 0.42, 0.35]),
            };
            let mesh = geometry::stroke_fx::stroke_to_polymesh(&spec, op_id)?;
            Ok(Some(mesh))
        }
        GeometryIntent::SlashArc {
            origin,
            radius,
            start_deg,
            end_deg,
            max_width,
            segments,
            color,
        } => {
            let mesh = geometry::stroke_fx::generate_slash_arc_mesh(
                *origin,
                *radius,
                *start_deg,
                *end_deg,
                *max_width,
                segments.unwrap_or(18),
                color.unwrap_or([1.0, 0.96, 0.85, 1.0]),
                op_id,
            )?;
            Ok(Some(mesh))
        }
        GeometryIntent::ParametricSpec {
            builder,
            spec,
            ..
        } => {
            let mesh = crate::construction::parametric_maps::materialize_parametric_spec(
                builder, spec, op_id,
            )?;
            Ok(Some(mesh))
        }
        GeometryIntent::TwoViewContourLoft {
            slices,
            z_min,
            z_max,
            segments,
        } => {
            let mesh = geometry::core::contour_fit::build_two_view_contour_loft(
                slices,
                *z_min,
                *z_max,
                segments.unwrap_or(28),
                op_id,
            )?;
            Ok(Some(mesh))
        }
        _ => Ok(None),
    }
}

pub fn emit_modifier_stage_opt(op: &ModifierOp) -> Option<String> {
    if matches!(
        op,
        ModifierOp::Condition { .. }
            | ModifierOp::Stack { .. }
            | ModifierOp::ContourFit { .. }
            | ModifierOp::SharpFair { .. }
    ) {
        return None;
    }
    Some(emit_modifier_stage(op))
}

pub fn emit_modifier_stage(op: &ModifierOp) -> String {
    match op {
        ModifierOp::Bevel {
            edges,
            width,
            segments,
        } => {
            let segs = segments.unwrap_or(2).clamp(1, 8);
            format!("bevel(\"{edges}\", w={}, segs={segs})", fmt_num(*width))
        }
        ModifierOp::Shell {
            thickness,
            open_top,
        } => {
            if open_top.unwrap_or(false) {
                format!("shell(t={}, open_top=1)", fmt_num(*thickness))
            } else {
                format!("shell(t={})", fmt_num(*thickness))
            }
        }
        ModifierOp::Solidify { thickness } => format!("solidify(t={})", fmt_num(*thickness)),
        ModifierOp::Subsurf { levels } => format!("subsurf(levels={})", (*levels).clamp(1, 3)),
        ModifierOp::Smooth {
            iterations,
            lambda: _,
        } => {
            let iters = (*iterations).clamp(1, 12);
            format!("repair(smooth={iters})")
        }
        ModifierOp::Deform { kind, amount, axis } => {
            let param_key = match kind {
                super::ir::DeformKind::Bend | super::ir::DeformKind::Twist => "angle",
                _ => "factor",
            };
            format!(
                "deform(\"{}\", \"{}\", {}={})",
                kind.as_forma_str(),
                axis,
                param_key,
                fmt_num(*amount)
            )
        }
        ModifierOp::Sculpt {
            mode,
            center,
            radius,
            strength,
            direction,
            subdivs,
        } => {
            let mut args = vec![
                format!("\"{}\"", mode.as_forma_str()),
                format!(
                    "at=({}, {}, {})",
                    fmt_num(center[0]),
                    fmt_num(center[1]),
                    fmt_num(center[2])
                ),
                format!("radius={}", fmt_num(*radius)),
                format!("strength={}", fmt_num(*strength)),
            ];
            if direction[0].abs() > 1e-6 || direction[1].abs() > 1e-6 || direction[2].abs() > 1e-6 {
                args.push(format!(
                    "dir=({}, {}, {})",
                    fmt_num(direction[0]),
                    fmt_num(direction[1]),
                    fmt_num(direction[2])
                ));
            }
            if let Some(sd) = subdivs {
                if *sd > 0 {
                    args.push(format!("subdivs={}", (*sd).min(2)));
                }
            }
            format!("deform({})", args.join(", "))
        }
        ModifierOp::NoiseDisplace {
            scale,
            amp,
            octaves,
            seed,
            subdivs,
        } => {
            let mut args = vec![
                "\"noise\"".to_string(),
                format!("scale={}", fmt_num(*scale)),
                format!("amp={}", fmt_num(*amp)),
                format!("octaves={}", octaves.unwrap_or(3).clamp(1, 6)),
                format!("seed={}", seed.unwrap_or(42)),
            ];
            if let Some(sd) = subdivs {
                if *sd > 0 {
                    args.push(format!("subdivs={}", (*sd).min(2)));
                }
            }
            format!("deform({})", args.join(", "))
        }
        ModifierOp::WorleyDisplace {
            scale,
            amp,
            ridge,
            seed,
            subdivs,
        } => {
            let mut args = vec![
                "\"worley\"".to_string(),
                format!("scale={}", fmt_num(*scale)),
                format!("amp={}", fmt_num(*amp)),
                format!("ridge={}", if *ridge { 1 } else { 0 }),
                format!("seed={}", seed.unwrap_or(42)),
            ];
            if let Some(sd) = subdivs {
                if *sd > 0 {
                    args.push(format!("subdivs={}", (*sd).min(2)));
                }
            }
            format!("deform({})", args.join(", "))
        }
        ModifierOp::VertexColor {
            color,
            low,
            high,
            axis,
            ao,
            sun,
            faces,
        } => {
            let mut args = Vec::new();
            if let Some([r, g, b]) = color {
                args.push(format!("color=({}, {}, {})", fmt_num(*r), fmt_num(*g), fmt_num(*b)));
            }
            if let (Some([lr, lg, lb]), Some([hr, hg, hb])) = (low, high) {
                args.push(format!("low=({}, {}, {})", fmt_num(*lr), fmt_num(*lg), fmt_num(*lb)));
                args.push(format!("high=({}, {}, {})", fmt_num(*hr), fmt_num(*hg), fmt_num(*hb)));
            }
            if let Some(ax) = axis {
                args.push(format!("axis=\"{ax}\""));
            }
            if let Some(a) = ao {
                args.push(format!("ao={}", fmt_num(*a)));
            }
            if let Some([sx, sy, sz]) = sun {
                args.push(format!("sun=({}, {}, {})", fmt_num(*sx), fmt_num(*sy), fmt_num(*sz)));
            }
            if let Some(sel) = faces {
                args.push(format!("faces=\"{sel}\""));
            }
            format!("vcolor({})", args.join(", "))
        }
        ModifierOp::Pivot { mode, at } => {
            if let Some([x, y, z]) = at {
                format!("pivot(at=({}, {}, {}))", fmt_num(*x), fmt_num(*y), fmt_num(*z))
            } else {
                let m = mode.as_deref().unwrap_or("base");
                format!("pivot(\"{m}\")")
            }
        }
        ModifierOp::SmoothNormals {
            angle_deg,
            weighted,
        } => {
            format!(
                "smooth(angle={}, weighted={})",
                fmt_num(angle_deg.clamp(0.0, 180.0)),
                if *weighted { 1 } else { 0 }
            )
        }
        ModifierOp::FlatNormals => "flat()".to_string(),
        ModifierOp::Condition { .. }
        | ModifierOp::Stack { .. }
        | ModifierOp::ContourFit { .. }
        | ModifierOp::SharpFair { .. } => "repair()".to_string(),
        ModifierOp::Mirror { axis, merge } => {
            let u = if *merge { 1 } else { 0 };
            format!("mirror(\"{axis}\", union={u})")
        }
        ModifierOp::LinearArray { count, step } => format!(
            "array({}, ({}, {}, {}))",
            (*count).clamp(2, 64),
            fmt_num(step[0]),
            fmt_num(step[1]),
            fmt_num(step[2])
        ),
        ModifierOp::RadialArray { count, axis } => {
            format!("radial({}, \"{}\")", (*count).clamp(2, 64), axis)
        }
        ModifierOp::Remesh { voxel_size } => format!("remesh({})", fmt_num(*voxel_size)),
        ModifierOp::Scale { factors } => format!(
            "scale({}, {}, {})",
            fmt_num(factors[0]),
            fmt_num(factors[1]),
            fmt_num(factors[2])
        ),
        ModifierOp::Rotate { euler_deg } => format!(
            "rot({}, {}, {})",
            fmt_num(euler_deg[0]),
            fmt_num(euler_deg[1]),
            fmt_num(euler_deg[2])
        ),
    }
}

pub fn emit_material_stage(name: &str, mat: &MaterialSpec) -> String {
    let [r, g, b] = mat.color;
    let mut parts = vec![
        format!("name=\"{name}\""),
        format!("color=({}, {}, {})", fmt_num(r), fmt_num(g), fmt_num(b)),
        format!("metallic={}", fmt_num(mat.metallic.clamp(0.0, 1.0))),
        format!("roughness={}", fmt_num(mat.roughness.clamp(0.0, 1.0))),
    ];
    if (mat.alpha - 1.0).abs() > 1e-4 {
        parts.push(format!("alpha={}", fmt_num(mat.alpha.clamp(0.0, 1.0))));
    }
    if mat.double_sided {
        parts.push("double_sided=1".to_string());
    }
    format!("mat({})", parts.join(", "))
}
