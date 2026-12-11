//! Per-scene DFM audit, bed adhesion, and volume/center-of-mass helpers.
use super::prelude::*;
use super::*;

pub fn audit_scene(
    scene: &Scene,
    printer: &PrinterProfile,
    material: &MaterialProfile,
    options: &DfmOptions,
) -> DfmReport {
    let raw_parts: Vec<_> = scene
        .placed_nodes()
        .map(|node| (node.name, node.world_mesh()))
        .collect();
    if raw_parts.is_empty() {
        return audit_mesh(&PolyMesh::new(), printer, material, options);
    }

    let has_invalid_part = raw_parts.iter().any(|(_, part)| {
        part.verts.iter().any(|v| !v.is_finite())
            || part
                .faces
                .iter()
                .any(|f| f.verts.iter().any(|&vi| vi >= part.verts.len()))
    });
    if has_invalid_part {
        let total_faces: usize = raw_parts.iter().map(|(_, p)| p.faces.len()).sum();
        let mut checks = BTreeMap::new();
        checks.insert("watertight".into(), DfmCheckStatus::Fail);
        for key in [
            "build_volume",
            "overhangs",
            "floating_islands",
            "bridges",
            "wall_thickness",
            "bed_adhesion",
            "clearance",
            "material_and_swaps",
        ] {
            checks.insert(key.into(), DfmCheckStatus::Skipped);
        }
        return DfmReport {
            printable: false,
            printer_id: printer.id.into(),
            material_id: material.id.into(),
            checks,
            issues: vec![DfmIssue {
                check: "watertight".into(),
                severity: FaceSeverity::Critical,
                message:
                    "scene contains non-finite vertex coordinates or out-of-bounds vertex indices"
                        .into(),
                count: total_faces.max(1),
                affected_faces: Vec::new(),
                location_mm: None,
                measured_value: None,
                threshold_value: None,
            }],
            stats: PrintStats::default(),
            face_severities: vec![FaceSeverity::Critical; total_faces],
        };
    }

    let mut empty_part_names: Vec<String> = Vec::new();
    let mut merged = PolyMesh::new();
    let mut parts: Vec<(&str, &PolyMesh, std::ops::Range<usize>, Aabb)> =
        Vec::with_capacity(raw_parts.len());
    for &(name, ref part) in &raw_parts {
        if part.verts.is_empty() || part.faces.is_empty() {
            empty_part_names.push(name.to_owned());
            continue;
        }
        let start = merged.faces.len();
        merged.append_mesh(part);
        let end = merged.faces.len();
        parts.push((name, part, start..end, part.aabb()));
    }

    let mut report = audit_mesh(&merged, printer, material, options);
    if !empty_part_names.is_empty() {
        report
            .checks
            .insert("watertight".into(), DfmCheckStatus::Fail);
        report.issues.push(DfmIssue {
            check: "watertight".into(),
            severity: FaceSeverity::Critical,
            message: format!(
                "scene contains empty part(s) with no vertices or faces: {}",
                empty_part_names.join(", ")
            ),
            count: empty_part_names.len(),
            affected_faces: Vec::new(),
            location_mm: None,
            measured_value: None,
            threshold_value: None,
        });
        if parts.len() < 2 {
            report
                .checks
                .insert("clearance".into(), DfmCheckStatus::Skipped);
        }
        report.printable = false;
    }
    if parts.len() < 2 {
        return report;
    }

    let min_clearance = options
        .min_clearance_mm
        .unwrap_or_else(|| printer.min_clearance_mm.max(material.min_clearance_mm));

    let mut min_dist_seen = f64::INFINITY;
    let mut clearance_status = DfmCheckStatus::Pass;

    for i in 0..parts.len() {
        for j in (i + 1)..parts.len() {
            let (ref name_a, part_a, ref range_a, ref bb_a) = parts[i];
            let (ref name_b, part_b, ref range_b, ref bb_b) = parts[j];
            if !bb_a.is_valid() || !bb_b.is_valid() {
                continue;
            }
            let gx = (bb_a.min.x - bb_b.max.x)
                .max(bb_b.min.x - bb_a.max.x)
                .max(0.0);
            let gy = (bb_a.min.y - bb_b.max.y)
                .max(bb_b.min.y - bb_a.max.y)
                .max(0.0);
            let gz = (bb_a.min.z - bb_b.max.z)
                .max(bb_b.min.z - bb_a.max.z)
                .max(0.0);
            let aabb_dist = (gx * gx + gy * gy + gz * gz).sqrt();
            if aabb_dist > min_clearance + 1.0 && aabb_dist > min_dist_seen {
                continue;
            }

            let rep = clearance(part_a, part_b);
            if rep.min_distance < min_dist_seen {
                min_dist_seen = rep.min_distance;
            }

            if rep.intersecting {
                clearance_status = DfmCheckStatus::Fail;
                let mut affected = Vec::new();
                collect_overlapping_faces(part_a, range_a.start, bb_b, 0.5, &mut affected);
                collect_overlapping_faces(part_b, range_b.start, bb_a, 0.5, &mut affected);
                for &fi in &affected {
                    bump(&mut report.face_severities, fi, FaceSeverity::Critical);
                }
                report.issues.push(DfmIssue {
                    check: "clearance".into(),
                    severity: FaceSeverity::Critical,
                    message: format!("parts '{}' and '{}' intersect (collision)", name_a, name_b),
                    count: affected.len().max(1),
                    affected_faces: affected,
                    location_mm: Some(rep.closest_a),
                    measured_value: Some(0.0),
                    threshold_value: Some(min_clearance),
                });
            } else if rep.min_distance < min_clearance {
                let sev = if rep.min_distance < 0.5 * min_clearance {
                    clearance_status = DfmCheckStatus::Fail;
                    FaceSeverity::Critical
                } else {
                    if clearance_status == DfmCheckStatus::Pass {
                        clearance_status = DfmCheckStatus::Warn;
                    }
                    FaceSeverity::Warning
                };
                let pad = min_clearance + 0.5;
                let mut affected = Vec::new();
                collect_overlapping_faces(part_a, range_a.start, bb_b, pad, &mut affected);
                collect_overlapping_faces(part_b, range_b.start, bb_a, pad, &mut affected);
                for &fi in &affected {
                    bump(&mut report.face_severities, fi, sev);
                }
                report.issues.push(DfmIssue {
                    check: "clearance".into(),
                    severity: sev,
                    message: format!(
                        "clearance between '{}' and '{}' is {:.3} mm (< {:.2} mm limit)",
                        name_a, name_b, rep.min_distance, min_clearance
                    ),
                    count: affected.len().max(1),
                    affected_faces: affected,
                    location_mm: Some(rep.closest_a),
                    measured_value: Some(rep.min_distance),
                    threshold_value: Some(min_clearance),
                });
            }
        }
    }

    report.stats.min_part_clearance_mm = if min_dist_seen.is_finite() {
        Some(min_dist_seen)
    } else {
        None
    };
    report.checks.insert("clearance".into(), clearance_status);

    // Per-part FDM bed adhesion & CoM stability check so one wide part cannot mask another tipping part
    if printer.tech == Tech::Fdm {
        let layer_h = options
            .layer_height_mm
            .unwrap_or(printer.default_layer_height_mm)
            .max(0.01);
        let max_aspect = if matches!(
            printer.kinematics,
            crate::print::profiles::Kinematics::Bedslinger
        ) {
            3.0
        } else {
            4.0
        };
        let mut scene_bed_status = report
            .checks
            .get("bed_adhesion")
            .copied()
            .unwrap_or(DfmCheckStatus::Pass);

        for (name_i, part_i, range_i, _) in &parts {
            if part_i.verts.is_empty()
                || part_i.faces.is_empty()
                || part_i.verts.iter().any(|v| !v.is_finite())
                || part_i
                    .faces
                    .iter()
                    .any(|f| f.verts.iter().any(|&vi| vi >= part_i.verts.len()))
            {
                continue;
            }
            let part_inv = MeshInvariants::compute(part_i);
            let pn_faces = part_i.faces.len();
            let mut p_normals = Vec::with_capacity(pn_faces);
            let mut p_areas = Vec::with_capacity(pn_faces);
            let mut p_z_bounds = Vec::with_capacity(pn_faces);
            for fi in 0..pn_faces {
                p_normals.push(part_i.face_normal(fi));
                p_areas.push(part_i.face_area(fi));
                let mut f_bb = Aabb::empty();
                for &vi in &part_i.faces[fi].verts {
                    if vi < part_i.verts.len() {
                        f_bb.include(part_i.verts[vi]);
                    }
                }
                let zp = if f_bb.is_valid() {
                    (f_bb.min.z, f_bb.max.z)
                } else {
                    (0.0, 0.0)
                };
                p_z_bounds.push(zp);
            }
            let peval = evaluate_part_bed_adhesion(
                part_i,
                &part_inv,
                layer_h,
                &p_normals,
                &p_areas,
                &p_z_bounds,
            );
            let part_bed_faces: Vec<usize> = (0..pn_faces)
                .filter(|&fi| peval.is_bed_face[fi])
                .map(|fi| range_i.start + fi)
                .collect();

            if !peval.com_inside {
                scene_bed_status = DfmCheckStatus::Fail;
                for &fi in &part_bed_faces {
                    bump(&mut report.face_severities, fi, FaceSeverity::Critical);
                }
                report.issues.push(DfmIssue {
                    check: "bed_adhesion".into(),
                    severity: FaceSeverity::Critical,
                    message: format!(
                        "part '{}' center of mass ({:.2}, {:.2}, {:.2}) mm projects outside its own bed contact footprint — part will tip",
                        name_i, peval.com.x, peval.com.y, peval.com.z
                    ),
                    count: 1,
                    affected_faces: part_bed_faces.clone(),
                    location_mm: Some(peval.com.to_array()),
                    measured_value: Some(peval.bed_area),
                    threshold_value: None,
                });
            }

            if peval.bed_area < 4.0 {
                scene_bed_status = DfmCheckStatus::Fail;
                for &fi in &part_bed_faces {
                    bump(&mut report.face_severities, fi, FaceSeverity::Critical);
                }
                report.issues.push(DfmIssue {
                    check: "bed_adhesion".into(),
                    severity: FaceSeverity::Critical,
                    message: format!(
                        "part '{}' bed contact area is {:.2} mm^2 (< 4.0 mm^2; requires re-orientation or raft)",
                        name_i, peval.bed_area
                    ),
                    count: part_bed_faces.len().max(1),
                    affected_faces: part_bed_faces,
                    location_mm: Some([peval.com.x, peval.com.y, peval.z_min]),
                    measured_value: Some(peval.bed_area),
                    threshold_value: Some(4.0),
                });
            } else if peval.bed_area < 100.0 {
                if scene_bed_status == DfmCheckStatus::Pass {
                    scene_bed_status = DfmCheckStatus::Warn;
                }
                report.issues.push(DfmIssue {
                    check: "bed_adhesion".into(),
                    severity: FaceSeverity::Warning,
                    message: format!(
                        "part '{}' has low bed contact area ({:.2} mm^2 < 100.0 mm^2); consider brim or re-orientation",
                        name_i, peval.bed_area
                    ),
                    count: 1,
                    affected_faces: part_bed_faces,
                    location_mm: Some([peval.com.x, peval.com.y, peval.z_min]),
                    measured_value: Some(peval.bed_area),
                    threshold_value: Some(100.0),
                });
            }

            if peval.h_to_w > max_aspect {
                if scene_bed_status == DfmCheckStatus::Pass {
                    scene_bed_status = DfmCheckStatus::Warn;
                }
                report.issues.push(DfmIssue {
                    check: "bed_adhesion".into(),
                    severity: FaceSeverity::Warning,
                    message: format!(
                        "part '{}' tall/slender height-to-width ratio {:.2} exceeds {:.1} ({:?})",
                        name_i, peval.h_to_w, max_aspect, printer.kinematics
                    ),
                    count: 1,
                    affected_faces: Vec::new(),
                    location_mm: Some(peval.com.to_array()),
                    measured_value: Some(peval.h_to_w),
                    threshold_value: Some(max_aspect),
                });
            }
        }

        report
            .checks
            .insert("bed_adhesion".into(), scene_bed_status);
    }

    report.printable = !report
        .issues
        .iter()
        .any(|iss| iss.severity == FaceSeverity::Critical);
    report
}

pub(crate) fn collect_overlapping_faces(
    part: &PolyMesh,
    offset: usize,
    other_bb: &Aabb,
    eps: f64,
    out: &mut Vec<usize>,
) {
    for (local_fi, f) in part.faces.iter().enumerate() {
        let mut f_bb = Aabb::empty();
        for &vi in &f.verts {
            if vi < part.verts.len() {
                f_bb.include(part.verts[vi]);
            }
        }
        if f_bb.is_valid() && f_bb.overlaps(other_bb, eps) {
            out.push(offset + local_fi);
        }
    }
}

// -----------------------------------------------------------------------------
// Geometry Helpers
// -----------------------------------------------------------------------------

pub(crate) struct PartBedEval {
    pub(crate) is_bed_face: Vec<bool>,
    pub(crate) bed_area: f64,
    pub(crate) com: Vec3,
    pub(crate) h_to_w: f64,
    pub(crate) com_inside: bool,
    pub(crate) z_min: f64,
    pub(crate) bed_tol: f64,
}

pub(crate) fn evaluate_part_bed_adhesion(
    mesh: &PolyMesh,
    inv: &MeshInvariants,
    layer_h: f64,
    face_normals: &[Vec3],
    face_areas: &[f64],
    face_z_bounds: &[(f64, f64)],
) -> PartBedEval {
    let n_faces = mesh.faces.len();
    let z_min = inv.bbox_min[2];
    let sz = inv.size[2];
    let bed_tol = (layer_h * 0.5).max(0.05);
    let mut is_bed_face = vec![false; n_faces];
    let mut bed_area = 0.0f64;
    let mut bed_pts_2d: Vec<(f64, f64)> = Vec::new();

    for fi in 0..n_faces {
        if face_normals[fi].z < -0.95 && face_z_bounds[fi].1 <= z_min + bed_tol {
            is_bed_face[fi] = true;
            bed_area += face_areas[fi];
            for &vi in &mesh.faces[fi].verts {
                if vi < mesh.verts.len() {
                    let p = mesh.verts[vi];
                    bed_pts_2d.push((p.x, p.y));
                }
            }
        }
    }
    if bed_pts_2d.is_empty() {
        for v in &mesh.verts {
            if v.z <= z_min + bed_tol {
                bed_pts_2d.push((v.x, v.y));
            }
        }
    }

    let com = compute_volumetric_com(mesh, inv);
    let hull = convex_hull_2d(&bed_pts_2d);
    let min_hull_width = if hull.len() >= 3 {
        min_hull_caliper_width(&hull)
    } else if hull.len() == 2 {
        (hull[1].0 - hull[0].0).hypot(hull[1].1 - hull[0].1)
    } else {
        0.0
    };
    let h_to_w = if min_hull_width > 1e-6 {
        sz / min_hull_width
    } else if sz > 1e-6 {
        9999.0
    } else {
        0.0
    };
    let com_inside = hull.len() >= 3
        && hull_area_2d(&hull) > 1e-6
        && point_in_convex_hull_2d((com.x, com.y), &hull, 1e-3);

    PartBedEval {
        is_bed_face,
        bed_area,
        com,
        h_to_w,
        com_inside,
        z_min,
        bed_tol,
    }
}

pub(crate) fn tri_overlaps_aabb(v0: Vec3, v1: Vec3, v2: Vec3, bb: &Aabb) -> bool {
    let c = (bb.min + bb.max) * 0.5;
    let h = (bb.max - bb.min) * 0.5;
    let p0 = v0 - c;
    let p1 = v1 - c;
    let p2 = v2 - c;

    if p0.x.min(p1.x).min(p2.x) > h.x || p0.x.max(p1.x).max(p2.x) < -h.x {
        return false;
    }
    if p0.y.min(p1.y).min(p2.y) > h.y || p0.y.max(p1.y).max(p2.y) < -h.y {
        return false;
    }
    if p0.z.min(p1.z).min(p2.z) > h.z || p0.z.max(p1.z).max(p2.z) < -h.z {
        return false;
    }

    let edges = [p1 - p0, p2 - p1, p0 - p2];
    for e in edges {
        // axis_X x e = (0, -e.z, e.y)
        let a0 = -p0.y * e.z + p0.z * e.y;
        let a1 = -p1.y * e.z + p1.z * e.y;
        let a2 = -p2.y * e.z + p2.z * e.y;
        let rx = h.y * e.z.abs() + h.z * e.y.abs();
        if a0.min(a1).min(a2) > rx || a0.max(a1).max(a2) < -rx {
            return false;
        }

        // axis_Y x e = (e.z, 0, -e.x)
        let b0 = p0.x * e.z - p0.z * e.x;
        let b1 = p1.x * e.z - p1.z * e.x;
        let b2 = p2.x * e.z - p2.z * e.x;
        let ry = h.x * e.z.abs() + h.z * e.x.abs();
        if b0.min(b1).min(b2) > ry || b0.max(b1).max(b2) < -ry {
            return false;
        }

        // axis_Z x e = (-e.y, e.x, 0)
        let c0 = -p0.x * e.y + p0.y * e.x;
        let c1 = -p1.x * e.y + p1.y * e.x;
        let c2 = -p2.x * e.y + p2.y * e.x;
        let rz = h.x * e.y.abs() + h.y * e.x.abs();
        if c0.min(c1).min(c2) > rz || c0.max(c1).max(c2) < -rz {
            return false;
        }
    }

    let n = edges[0].cross(edges[1]);
    let rn = h.x * n.x.abs() + h.y * n.y.abs() + h.z * n.z.abs();
    n.dot(p0).abs() <= rn
}

pub(crate) fn edge_is_downward_supported_by_face(
    mesh: &PolyMesh,
    adj_f: usize,
    adj_normal: Vec3,
    u: usize,
    v: usize,
    z_c: f64,
    layer_h: f64,
) -> bool {
    let fv = &mesh.faces[adj_f].verts;
    if !fv
        .iter()
        .any(|&vi| vi < mesh.verts.len() && mesh.verts[vi].z < z_c - 0.5 * layer_h)
    {
        return false;
    }
    if !adj_normal.is_finite() || adj_normal.len_sq() < 0.5 || fv.len() < 3 {
        return false;
    }
    let mut edge_ab = None;
    for i in 0..fv.len() {
        let a = fv[i];
        let b = fv[(i + 1) % fv.len()];
        if (a == u && b == v) || (a == v && b == u) {
            edge_ab = Some((a, b));
            break;
        }
    }
    let Some((a, b)) = edge_ab else {
        return false;
    };
    if a >= mesh.verts.len() || b >= mesh.verts.len() {
        return false;
    }
    let e_adj = mesh.verts[b] - mesh.verts[a];
    if e_adj.len_sq() < 1e-12 {
        return false;
    }
    let inward_adj = adj_normal.cross(e_adj).normalized();
    if !inward_adj.is_finite() || inward_adj.z >= -0.1 {
        return false;
    }
    let m = (mesh.verts[a] + mesh.verts[b]) * 0.5;
    let step = (0.5 * layer_h / (-inward_adj.z)).min(2.0 * layer_h);
    let q = m + inward_adj * step;
    let tol = 0.05 * step + 1e-3;
    let tol_sq = tol * tol;
    mesh.triangulate_face(adj_f)
        .into_iter()
        .any(|[ia, ib, ic]| {
            ia < mesh.verts.len()
                && ib < mesh.verts.len()
                && ic < mesh.verts.len()
                && (crate::print::bvh::closest_pt_on_tri(
                    q,
                    mesh.verts[ia],
                    mesh.verts[ib],
                    mesh.verts[ic],
                ) - q)
                    .len_sq()
                    <= tol_sq
        })
}

pub(crate) fn dsu_find(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

pub(crate) fn dsu_union(parent: &mut [usize], a: usize, b: usize) {
    let ra = dsu_find(parent, a);
    let rb = dsu_find(parent, b);
    if ra != rb {
        parent[rb] = ra;
    }
}

pub(crate) fn compute_volumetric_com(mesh: &PolyMesh, inv: &MeshInvariants) -> Vec3 {
    let p_ref = Vec3::new(
        0.5 * (inv.bbox_min[0] + inv.bbox_max[0]),
        0.5 * (inv.bbox_min[1] + inv.bbox_max[1]),
        0.5 * (inv.bbox_min[2] + inv.bbox_max[2]),
    );
    let mut vol6_sum = 0.0f64;
    let mut com_acc = Vec3::ZERO;
    for fi in 0..mesh.faces.len() {
        for [ia, ib, ic] in mesh.triangulate_face(fi) {
            if ia >= mesh.verts.len() || ib >= mesh.verts.len() || ic >= mesh.verts.len() {
                continue;
            }
            let a = mesh.verts[ia] - p_ref;
            let b = mesh.verts[ib] - p_ref;
            let c = mesh.verts[ic] - p_ref;
            let v6 = a.dot(b.cross(c));
            if v6.is_finite() {
                vol6_sum += v6;
                com_acc += (a + b + c) * v6;
            }
        }
    }
    if vol6_sum.abs() > 1e-12 && com_acc.is_finite() {
        p_ref + com_acc / (4.0 * vol6_sum)
    } else {
        p_ref
    }
}
