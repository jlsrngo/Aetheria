//! Deterministic Construction Grammar (`ConstructionGrammar`).
//!
//! Validates a universal `ConstructionIr` and compiles every component intent, modifier stack,
//! relational placement, and material assignment into deterministic, valid **Forma-Pipe** code.
//! Zero hardcoded per-object templates; works identically across all 3D domains.

use crate::studio::universal_construction::ir::{
    BooleanOpKind, ComponentNode, ConstructionIr, GeometryIntent, LoftSectionSpec, MaterialSpec,
    ModifierOp, PrimitiveKind, SpatialRelation,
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
        return Err(format!("[PERIKSA] {ctx}: non-finite number"));
    }
    Ok(())
}

fn check_pos(v: f64, ctx: &str) -> Result<(), String> {
    check_finite(v, ctx)?;
    if v <= 1e-6 {
        return Err(format!("[PERIKSA] {ctx}: must be > 0 (got {v})"));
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
                        return Err(format!("[PERIKSA] {ctx}: cone top_ratio out of [0, 10]"));
                    }
                }
                PrimitiveKind::Torus { minor_ratio } => {
                    check_pos(*minor_ratio, &format!("{ctx}.minor_ratio"))?;
                    if *minor_ratio >= 0.95 {
                        return Err(format!("[PERIKSA] {ctx}: torus minor_ratio must be < 0.95"));
                    }
                }
                PrimitiveKind::Pipe { inner_ratio } => {
                    check_pos(*inner_ratio, &format!("{ctx}.inner_ratio"))?;
                    if *inner_ratio >= 0.98 {
                        return Err(format!("[PERIKSA] {ctx}: pipe inner_ratio must be < 0.98"));
                    }
                }
                PrimitiveKind::Gear {
                    teeth,
                    module,
                    bore_ratio,
                } => {
                    if *teeth < 6 || *teeth > 120 {
                        return Err(format!("[PERIKSA] {ctx}: gear teeth must be in 6..=120"));
                    }
                    check_pos(*module, &format!("{ctx}.module"))?;
                    check_finite(*bore_ratio, &format!("{ctx}.bore_ratio"))?;
                    if *bore_ratio < 0.0 || *bore_ratio >= 0.85 {
                        return Err(format!(
                            "[PERIKSA] {ctx}: gear bore_ratio must be in [0, 0.85)"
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
                    "[PERIKSA] {ctx}: revolve requires >= 3 profile points"
                ));
            }
            for (i, &[r, z]) in profile_2d.iter().enumerate() {
                check_finite(r, &format!("{ctx}.profile_2d[{i}].r"))?;
                check_finite(z, &format!("{ctx}.profile_2d[{i}].z"))?;
                if r < 0.0 {
                    return Err(format!("[PERIKSA] {ctx}: revolve radius must be >= 0"));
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
                return Err(format!("[PERIKSA] {ctx}: loft requires >= 2 sections"));
            }
            if let Some(t) = thickness {
                check_finite(*t, &format!("{ctx}.thickness"))?;
                if *t < 0.0 {
                    return Err(format!("[PERIKSA] {ctx}: loft thickness must be >= 0"));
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
                                "[PERIKSA] {ctx}.sections[{i}]: polygon requires >= 3 points"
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
                    "[PERIKSA] {ctx}: sweep path_3d must have 2..=256 points"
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
                        "[PERIKSA] {ctx}: sweep profiles requires >= 2 stations"
                    ));
                }
                for p in profs {
                    if p.len() < 3 {
                        return Err(format!(
                            "[PERIKSA] {ctx}: sweep station profile requires >= 3 points"
                        ));
                    }
                }
            } else if profile_2d.len() < 3 {
                return Err(format!(
                    "[PERIKSA] {ctx}: sweep requires >= 3 profile_2d points"
                ));
            }
            if let Some(sk) = scales {
                if sk.len() < 2 {
                    return Err(format!(
                        "[PERIKSA] {ctx}: sweep scales requires >= 2 keyframes"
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
                return Err(format!("[PERIKSA] {ctx}: surfaceSheet requires >= 2 rows"));
            }
            let cols = grid_rows[0].len();
            if cols < 2 {
                return Err(format!("[PERIKSA] {ctx}: surfaceSheet requires >= 2 cols"));
            }
            for (r, row) in grid_rows.iter().enumerate() {
                if row.len() != cols {
                    return Err(format!(
                        "[PERIKSA] {ctx}: surfaceSheet row {r} has {} cols (expected {cols})",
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
    }
}

/// Validate a `ConstructionIr` and compute a deterministic topological build order (rejecting cycles).
pub fn validate_and_order_ir(ir: &ConstructionIr) -> Result<Vec<usize>, String> {
    if ir.object_id.trim().is_empty() {
        return Err("[PERIKSA] ConstructionIr.object_id cannot be empty".into());
    }
    if ir.components.is_empty() {
        return Err("[PERIKSA] ConstructionIr must contain >= 1 component".into());
    }
    if !matches!(ir.unit.as_str(), "m" | "cm" | "mm" | "um" | "in" | "ft") {
        return Err(format!("[PERIKSA] invalid unit '{}'", ir.unit));
    }

    let mut id_to_idx: BTreeMap<String, usize> = BTreeMap::new();
    for (idx, c) in ir.components.iter().enumerate() {
        if !is_valid_forma_ident(&c.id) {
            return Err(format!(
                "[PERIKSA] component id '{}' is not a valid Forma-Pipe identifier",
                c.id
            ));
        }
        if id_to_idx.insert(c.id.clone(), idx).is_some() {
            return Err(format!("[PERIKSA] duplicate component id '{}'", c.id));
        }
        validate_geometry_intent(&c.geometry, &format!("component '{}'", c.id))?;
    }

    // Build dependency graph (parent + placement target) and run Kahn's topological sort.
    let n = ir.components.len();
    let mut in_deg = vec![0usize; n];
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];

    for (idx, c) in ir.components.iter().enumerate() {
        let mut deps: BTreeSet<usize> = BTreeSet::new();
        if let Some(ref p) = c.parent {
            let &pi = id_to_idx.get(p).ok_or_else(|| {
                format!(
                    "[PERIKSA] component '{}' references unknown parent '{}'",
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
                    "[PERIKSA] component '{}' placement references unknown target '{}'",
                    c.id, t
                )
            })?;
            deps.insert(ti);
        }
        if deps.contains(&idx) {
            return Err(format!("[PERIKSA] component '{}' depends on itself", c.id));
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
        return Err("[PERIKSA] cycle detected in component hierarchy/placement DAG".into());
    }
    Ok(order)
}

/// Compile a `GeometryIntent` into a valid Forma-Pipe geometry expression.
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
    }
}

/// Compile a `ModifierOp` into a Forma-Pipe stage.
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

/// Compile a `MaterialSpec` into a Forma-Pipe `mat(...)` stage.
pub fn emit_material_stage(name: &str, mat: &MaterialSpec) -> String {
    let [r, g, b] = mat.color;
    let mut parts = vec![
        format!("name=\"{name}\""),
        format!("color=({}, {}, {})", fmt_num(r), fmt_num(g), fmt_num(b)),
        format!("metallic={}", fmt_num(mat.metallic.clamp(0.0, 1.0))),
        format!("roughness={}", fmt_num(mat.roughness.clamp(0.04, 1.0))),
    ];
    if (mat.alpha - 1.0).abs() > 1e-4 {
        parts.push(format!("alpha={}", fmt_num(mat.alpha.clamp(0.0, 1.0))));
    }
    if mat.double_sided {
        parts.push("double_sided=1".to_string());
    }
    format!("mat({})", parts.join(", "))
}

/// Compile an entire validated `ConstructionIr` into a deterministic Forma-Pipe script.
pub fn compile_ir_to_forma_pipe(
    ir: &ConstructionIr,
    resolved_anchors: &BTreeMap<String, [f64; 3]>,
) -> Result<String, String> {
    let order = validate_and_order_ir(ir)?;
    let mut lines: Vec<String> = Vec::new();
    lines.push(format!("# Universal Construction IR: {}", ir.object_id));
    if ir.unit != "m" {
        lines.push(format!("units(\"{}\")", ir.unit));
    }

    for idx in order {
        let comp: &ComponentNode = &ir.components[idx];
        let mut stages: Vec<String> = Vec::new();

        match &comp.placement {
            SpatialRelation::SymmetricPair { mirror_of, axis } => {
                // Mirror the sibling part across the specified axis without duplicating geometry code.
                stages.push(mirror_of.clone());
                stages.push(format!("mirror(\"{axis}\", union=0)"));
            }
            _ => {
                stages.push(emit_geometry_expr(&comp.geometry));
                for m in &comp.modifiers {
                    stages.push(emit_modifier_stage(m));
                }
                match &comp.placement {
                    SpatialRelation::Absolute { position } => {
                        let [x, y, z] = *position;
                        if x.abs() > 1e-6 || y.abs() > 1e-6 || z.abs() > 1e-6 {
                            stages.push(format!(
                                "move({}, {}, {})",
                                fmt_num(x),
                                fmt_num(y),
                                fmt_num(z)
                            ));
                        }
                    }
                    SpatialRelation::RelativeTo { target, offset } => {
                        let base = resolved_anchors.get(target).copied().unwrap_or([0.0; 3]);
                        let x = base[0] + offset[0];
                        let y = base[1] + offset[1];
                        let z = base[2] + offset[2];
                        if x.abs() > 1e-6 || y.abs() > 1e-6 || z.abs() > 1e-6 {
                            stages.push(format!(
                                "move({}, {}, {})",
                                fmt_num(x),
                                fmt_num(y),
                                fmt_num(z)
                            ));
                        }
                    }
                    SpatialRelation::OnTopOf {
                        target,
                        gap,
                        xy_offset,
                    } => {
                        if gap.abs() > 1e-6 {
                            stages.push(format!("on({target}, gap={})", fmt_num(*gap)));
                        } else {
                            stages.push(format!("on({target})"));
                        }
                        if xy_offset[0].abs() > 1e-6 || xy_offset[1].abs() > 1e-6 {
                            stages.push(format!(
                                "move({}, {}, 0.0)",
                                fmt_num(xy_offset[0]),
                                fmt_num(xy_offset[1])
                            ));
                        }
                    }
                    SpatialRelation::FlushWith {
                        target,
                        axis,
                        side,
                        gap,
                        offset,
                    } => {
                        // Use resolved anchor offset computed by planner (exact face contact)
                        let pos = resolved_anchors
                            .get(&comp.id)
                            .copied()
                            .unwrap_or([offset[0], offset[1], offset[2]]);
                        let _ = (target, axis, side, gap);
                        if pos[0].abs() > 1e-6 || pos[1].abs() > 1e-6 || pos[2].abs() > 1e-6 {
                            stages.push(format!(
                                "move({}, {}, {})",
                                fmt_num(pos[0]),
                                fmt_num(pos[1]),
                                fmt_num(pos[2])
                            ));
                        }
                    }
                    SpatialRelation::SymmetricPair { .. } => unreachable!(),
                }
            }
        }

        if let Some(ref mat_key) = comp.material {
            if let Some(mat_spec) = ir.materials.get(mat_key) {
                stages.push(emit_material_stage(mat_key, mat_spec));
            }
        }

        lines.push(format!("{} = {}", comp.id, stages.join(" | ")));
    }

    Ok(lines.join("\n"))
}
