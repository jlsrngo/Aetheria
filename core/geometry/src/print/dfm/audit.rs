//! Per-mesh DFM audit pipeline and severity helpers.
use super::prelude::*;
use super::*;

#[inline]
pub(crate) fn bump(sevs: &mut [FaceSeverity], fi: usize, cand: FaceSeverity) {
    if fi < sevs.len() && cand > sevs[fi] {
        sevs[fi] = cand;
    }
}

#[inline]
pub(crate) fn finite_or_zero(v: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

pub fn audit_mesh(
    mesh: &PolyMesh,
    printer: &PrinterProfile,
    material: &MaterialProfile,
    options: &DfmOptions,
) -> DfmReport {
    let mut checks = BTreeMap::new();
    let mut issues = Vec::new();
    let mut stats = PrintStats::default();
    let mut face_severities = vec![FaceSeverity::Ok; mesh.faces.len()];

    let has_oob_index = mesh
        .faces
        .iter()
        .any(|f| f.verts.iter().any(|&vi| vi >= mesh.verts.len()));
    if mesh.verts.is_empty()
        || mesh.faces.is_empty()
        || mesh.verts.iter().any(|v| !v.is_finite())
        || has_oob_index
    {
        face_severities.fill(FaceSeverity::Critical);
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
        issues.push(DfmIssue {
            check: "watertight".into(),
            severity: FaceSeverity::Critical,
            message: "mesh is empty, contains non-finite vertex coordinates, or has out-of-bounds vertex indices".into(),
            count: mesh.faces.len().max(1),
            affected_faces: Vec::new(),
            location_mm: None,
            measured_value: None,
            threshold_value: None,
        });
        return DfmReport {
            printable: false,
            printer_id: printer.id.into(),
            material_id: material.id.into(),
            checks,
            issues,
            stats,
            face_severities,
        };
    }

    let layer_h = options
        .layer_height_mm
        .unwrap_or(printer.default_layer_height_mm)
        .max(0.01);
    let nozzle_mm = options
        .nozzle_mm
        .unwrap_or(printer.default_nozzle_mm)
        .max(0.01);

    let inv = MeshInvariants::compute(mesh);
    let adj = mesh.build_adjacency();
    let n_faces = mesh.faces.len();

    let mut face_normals = Vec::with_capacity(n_faces);
    let mut face_areas = Vec::with_capacity(n_faces);
    let mut face_z_bounds = Vec::with_capacity(n_faces);
    let mut face_aabbs = Vec::with_capacity(n_faces);
    for fi in 0..n_faces {
        face_normals.push(mesh.face_normal(fi));
        face_areas.push(mesh.face_area(fi));
        let mut f_bb = Aabb::empty();
        for &vi in &mesh.faces[fi].verts {
            if vi < mesh.verts.len() {
                f_bb.include(mesh.verts[vi]);
            }
        }
        let z_pair = if f_bb.is_valid() {
            (f_bb.min.z, f_bb.max.z)
        } else {
            (0.0, 0.0)
        };
        face_z_bounds.push(z_pair);
        face_aabbs.push(f_bb);
    }

    stats.volume_mm3 = finite_or_zero(inv.volume);
    stats.volume_cm3 = stats.volume_mm3 * 1e-3;
    stats.surface_area_mm2 = finite_or_zero(inv.surface_area);
    stats.bbox_min_mm = inv.bbox_min;
    stats.bbox_max_mm = inv.bbox_max;
    stats.size_mm = inv.size;

    // -------------------------------------------------------------------------
    // Check 1: Watertight & Manifold
    // -------------------------------------------------------------------------
    let is_watertight_ok = inv.watertight
        && inv.consistent_winding
        && inv.non_manifold_edges == 0
        && inv.boundary_edges == 0
        && inv.nan_verts == 0
        && !inv.has_negligible_volume();
    if is_watertight_ok {
        checks.insert("watertight".into(), DfmCheckStatus::Pass);
    } else {
        let mut bad_faces = BTreeSet::new();
        for inc in adj.edge_faces.values() {
            if inc.len() != 2 {
                for &fi in inc {
                    bad_faces.insert(fi);
                }
            }
        }
        for (&(u, v), &cnt) in &adj.directed_counts {
            if cnt > 1 || !adj.directed_counts.contains_key(&(v, u)) {
                let ek = if u < v { (u, v) } else { (v, u) };
                if let Some(inc) = adj.edge_faces.get(&ek) {
                    for &fi in inc {
                        bad_faces.insert(fi);
                    }
                }
            }
        }
        for (fi, f) in mesh.faces.iter().enumerate() {
            if f.verts
                .iter()
                .any(|&vi| vi >= mesh.verts.len() || !mesh.verts[vi].is_finite())
            {
                bad_faces.insert(fi);
            }
        }
        if bad_faces.is_empty() && inv.has_negligible_volume() {
            for fi in 0..n_faces {
                bad_faces.insert(fi);
            }
        }
        for &fi in &bad_faces {
            bump(&mut face_severities, fi, FaceSeverity::Critical);
        }
        let affected: Vec<usize> = bad_faces.into_iter().collect();
        checks.insert("watertight".into(), DfmCheckStatus::Fail);
        issues.push(DfmIssue {
            check: "watertight".into(),
            severity: FaceSeverity::Critical,
            message: format!(
                "mesh is not a valid watertight solid (B={}, NM={}, consistent_winding={}, nan_verts={}, signed_vol={:.3} mm^3)",
                inv.boundary_edges,
                inv.non_manifold_edges,
                inv.consistent_winding,
                inv.nan_verts,
                inv.signed_volume
            ),
            count: affected.len().max(1),
            affected_faces: affected,
            location_mm: None,
            measured_value: Some(inv.signed_volume),
            threshold_value: None,
        });
    }

    // -------------------------------------------------------------------------
    // Check 2: Build Volume & Exclusion Zones
    // -------------------------------------------------------------------------
    let usable_ox = printer.usable_origin_offset_mm[0];
    let usable_oy = printer.usable_origin_offset_mm[1];
    let usable_cx = usable_ox + 0.5 * printer.build_volume_mm[0];
    let usable_cy = usable_oy + 0.5 * printer.build_volume_mm[1];

    let (dx, dy) = if options.plate_center_xy {
        (
            usable_cx - 0.5 * (inv.bbox_min[0] + inv.bbox_max[0]),
            usable_cy - 0.5 * (inv.bbox_min[1] + inv.bbox_max[1]),
        )
    } else {
        let dx = if inv.bbox_min[0] >= 0.0 {
            0.0
        } else {
            usable_cx - 0.5 * (inv.bbox_min[0] + inv.bbox_max[0])
        };
        let dy = if inv.bbox_min[1] >= 0.0 {
            0.0
        } else {
            usable_cy - 0.5 * (inv.bbox_min[1] + inv.bbox_max[1])
        };
        (dx, dy)
    };
    let dz = -inv.bbox_min[2];

    let sx = inv.size[0];
    let sy = inv.size[1];
    let sz = inv.size[2];
    let bx = printer.build_volume_mm[0];
    let by = printer.build_volume_mm[1];
    let bz = printer.build_volume_mm[2];

    let eps_fit = 1e-4;
    let dims_fit = sx <= bx + eps_fit && sy <= by + eps_fit && sz <= bz + eps_fit;
    let mut oob_faces = BTreeSet::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        for &vi in &f.verts {
            if vi >= mesh.verts.len() {
                continue;
            }
            let p = mesh.verts[vi];
            let px = p.x + dx;
            let py = p.y + dy;
            let pz = p.z + dz;
            if px < usable_ox - eps_fit
                || px > usable_ox + bx + eps_fit
                || py < usable_oy - eps_fit
                || py > usable_oy + by + eps_fit
                || pz < -eps_fit
                || pz > bz + eps_fit
            {
                oob_faces.insert(fi);
                break;
            }
        }
    }

    let mut build_vol_failed = false;
    if !dims_fit || !oob_faces.is_empty() {
        build_vol_failed = true;
        for &fi in &oob_faces {
            bump(&mut face_severities, fi, FaceSeverity::Critical);
        }
        let rot_hint = if (sx > bx || sy > by)
            && sy <= bx + eps_fit
            && sx <= by + eps_fit
            && sz <= bz + eps_fit
        {
            " (fits if rotated 90 deg around Z)"
        } else {
            ""
        };
        let affected: Vec<usize> = oob_faces.into_iter().collect();
        issues.push(DfmIssue {
            check: "build_volume".into(),
            severity: FaceSeverity::Critical,
            message: format!(
                "part dimensions [{:.2} x {:.2} x {:.2}] mm exceed usable build volume [{:.2} x {:.2} x {:.2}] mm on {}{}",
                sx, sy, sz, bx, by, bz, printer.id, rot_hint
            ),
            count: affected.len().max(1),
            affected_faces: affected,
            location_mm: None,
            measured_value: Some(sx.max(sy).max(sz)),
            threshold_value: Some(bx.min(by).min(bz)),
        });
    }

    let shift = Vec3::new(dx, dy, dz);
    for ez in printer.exclusion_zones {
        let mut hit_faces = Vec::new();
        let pad = 1e-4;
        let ez_zmax = ez
            .z_max_mm
            .unwrap_or((inv.bbox_max[2] + dz + 1.0).max(bz + 1.0))
            - pad;
        let ez_box = Aabb {
            min: Vec3::new(ez.x_min_mm + pad, ez.y_min_mm + pad, ez.z_min_mm + pad),
            max: Vec3::new(ez.x_max_mm - pad, ez.y_max_mm - pad, ez_zmax),
        };
        if !ez_box.is_valid() {
            continue;
        }
        for (fi, f_bb) in face_aabbs.iter().enumerate() {
            if !f_bb.is_valid() {
                continue;
            }
            let fx0 = f_bb.min.x + dx;
            let fx1 = f_bb.max.x + dx;
            let fy0 = f_bb.min.y + dy;
            let fy1 = f_bb.max.y + dy;
            let fz0 = f_bb.min.z + dz;
            let fz1 = f_bb.max.z + dz;
            if fx1 <= ez_box.min.x
                || fx0 >= ez_box.max.x
                || fy1 <= ez_box.min.y
                || fy0 >= ez_box.max.y
                || fz1 <= ez_box.min.z
                || fz0 >= ez_box.max.z
            {
                continue;
            }
            let overlaps = mesh.triangulate_face(fi).into_iter().any(|[ia, ib, ic]| {
                ia < mesh.verts.len()
                    && ib < mesh.verts.len()
                    && ic < mesh.verts.len()
                    && tri_overlaps_aabb(
                        mesh.verts[ia] + shift,
                        mesh.verts[ib] + shift,
                        mesh.verts[ic] + shift,
                        &ez_box,
                    )
            });
            if overlaps {
                bump(&mut face_severities, fi, FaceSeverity::Critical);
                hit_faces.push(fi);
            }
        }
        if !hit_faces.is_empty() {
            build_vol_failed = true;
            issues.push(DfmIssue {
                check: "build_volume".into(),
                severity: FaceSeverity::Critical,
                message: format!(
                    "part overlaps printer exclusion zone '{}' ({})",
                    ez.name, ez.reason
                ),
                count: hit_faces.len(),
                affected_faces: hit_faces,
                location_mm: Some([
                    0.5 * (ez.x_min_mm + ez.x_max_mm),
                    0.5 * (ez.y_min_mm + ez.y_max_mm),
                    ez.z_min_mm,
                ]),
                measured_value: None,
                threshold_value: None,
            });
        }
    }

    checks.insert(
        "build_volume".into(),
        if build_vol_failed {
            DfmCheckStatus::Fail
        } else {
            DfmCheckStatus::Pass
        },
    );

    // -------------------------------------------------------------------------
    // Check 7 (early pass for bed faces): Bed Adhesion & Tipping Stability
    // -------------------------------------------------------------------------
    let bed_eval = evaluate_part_bed_adhesion(
        mesh,
        &inv,
        layer_h,
        &face_normals,
        &face_areas,
        &face_z_bounds,
    );
    let z_min = bed_eval.z_min;
    let bed_tol = bed_eval.bed_tol;
    let is_bed_face = bed_eval.is_bed_face;
    let bed_area = bed_eval.bed_area;
    let com = bed_eval.com;
    let h_to_w = bed_eval.h_to_w;
    let com_inside = bed_eval.com_inside;

    for (fi, &is_bed) in is_bed_face.iter().enumerate() {
        if is_bed {
            bump(&mut face_severities, fi, FaceSeverity::BedContact);
        }
    }

    stats.com_mm = com.to_array();
    stats.bed_contact_area_mm2 = finite_or_zero(bed_area);
    stats.height_to_width_ratio = finite_or_zero(h_to_w);

    let mut bed_status = DfmCheckStatus::Pass;

    if printer.tech == Tech::Fdm && !com_inside {
        bed_status = DfmCheckStatus::Fail;
        issues.push(DfmIssue {
            check: "bed_adhesion".into(),
            severity: FaceSeverity::Critical,
            message: format!(
                "center of mass ({:.2}, {:.2}, {:.2}) mm projects outside bed contact footprint — part will tip",
                com.x, com.y, com.z
            ),
            count: 1,
            affected_faces: (0..n_faces).filter(|&fi| is_bed_face[fi]).collect(),
            location_mm: Some(com.to_array()),
            measured_value: Some(bed_area),
            threshold_value: None,
        });
    }

    if printer.tech == Tech::Fdm {
        if bed_area < 4.0 {
            bed_status = DfmCheckStatus::Fail;
            let bed_faces: Vec<usize> = (0..n_faces).filter(|&fi| is_bed_face[fi]).collect();
            for &fi in &bed_faces {
                bump(&mut face_severities, fi, FaceSeverity::Critical);
            }
            issues.push(DfmIssue {
                check: "bed_adhesion".into(),
                severity: FaceSeverity::Critical,
                message: format!(
                    "bed contact area is {:.2} mm^2 (< 4.0 mm^2; point/edge contact requires re-orientation or raft)",
                    bed_area
                ),
                count: bed_faces.len().max(1),
                affected_faces: bed_faces,
                location_mm: Some([com.x, com.y, z_min]),
                measured_value: Some(bed_area),
                threshold_value: Some(4.0),
            });
        } else if bed_area < 100.0 {
            if bed_status == DfmCheckStatus::Pass {
                bed_status = DfmCheckStatus::Warn;
            }
            issues.push(DfmIssue {
                check: "bed_adhesion".into(),
                severity: FaceSeverity::Warning,
                message: format!(
                    "low bed contact area ({:.2} mm^2 < 100.0 mm^2); consider brim or re-orientation",
                    bed_area
                ),
                count: 1,
                affected_faces: (0..n_faces).filter(|&fi| is_bed_face[fi]).collect(),
                location_mm: Some([com.x, com.y, z_min]),
                measured_value: Some(bed_area),
                threshold_value: Some(100.0),
            });
        }

        let max_aspect = if matches!(
            printer.kinematics,
            crate::print::profiles::Kinematics::Bedslinger
        ) {
            3.0
        } else {
            4.0
        };
        if h_to_w > max_aspect {
            if bed_status == DfmCheckStatus::Pass {
                bed_status = DfmCheckStatus::Warn;
            }
            issues.push(DfmIssue {
                check: "bed_adhesion".into(),
                severity: FaceSeverity::Warning,
                message: format!(
                    "tall/slender height-to-width ratio {:.2} exceeds {:.1} ({:?}); risk of wobble or bed detachment",
                    h_to_w, max_aspect, printer.kinematics
                ),
                count: 1,
                affected_faces: Vec::new(),
                location_mm: Some(com.to_array()),
                measured_value: Some(h_to_w),
                threshold_value: Some(max_aspect),
            });
        }
    }
    checks.insert("bed_adhesion".into(), bed_status);

    // -------------------------------------------------------------------------
    // Check 5: Bridge Spans vs Unsupported Ceilings
    // -------------------------------------------------------------------------
    let max_bridge_mm = options
        .max_bridge_mm
        .unwrap_or_else(|| printer.max_bridge_mm.min(material.max_bridge_mm));

    let mut is_ceiling_face = vec![false; n_faces];
    let mut is_bridge_face = vec![false; n_faces];
    for fi in 0..n_faces {
        if !is_bed_face[fi] && face_normals[fi].z < -0.98 && face_z_bounds[fi].0 > z_min + bed_tol {
            is_ceiling_face[fi] = true;
        }
    }

    let mut visited_ceiling = vec![false; n_faces];
    let mut bridge_count = 0usize;
    let mut unsupported_ceiling_count = 0usize;
    let mut bridge_status = DfmCheckStatus::Pass;

    for start_fi in 0..n_faces {
        if !is_ceiling_face[start_fi] || visited_ceiling[start_fi] {
            continue;
        }
        // BFS connected coplanar ceiling faces
        let mut cluster = Vec::new();
        let mut queue = vec![start_fi];
        visited_ceiling[start_fi] = true;
        let z_ref = mesh.face_centroid(start_fi).z;

        while let Some(cur) = queue.pop() {
            cluster.push(cur);
            let verts = &mesh.faces[cur].verts;
            for i in 0..verts.len() {
                let u = verts[i];
                let v = verts[(i + 1) % verts.len()];
                let ek = if u < v { (u, v) } else { (v, u) };
                if let Some(inc) = adj.edge_faces.get(&ek) {
                    for &nf in inc {
                        if nf != cur
                            && is_ceiling_face[nf]
                            && !visited_ceiling[nf]
                            && (mesh.face_centroid(nf).z - z_ref).abs() <= 0.1
                        {
                            visited_ceiling[nf] = true;
                            queue.push(nf);
                        }
                    }
                }
            }
        }

        let cluster_set: BTreeSet<usize> = cluster.iter().copied().collect();
        let cluster_area: f64 = cluster.iter().map(|&fi| face_areas[fi]).sum();
        if cluster_area < 1e-4 {
            continue;
        }
        let z_c = cluster
            .iter()
            .map(|&fi| mesh.face_centroid(fi).z)
            .sum::<f64>()
            / (cluster.len() as f64);

        // Classify boundary edges of cluster
        let mut support_edges: Vec<(usize, usize)> = Vec::new();
        let mut unsupported_edges: Vec<(usize, usize)> = Vec::new();
        let mut all_boundary_verts: BTreeSet<usize> = BTreeSet::new();
        let mut unsupported_verts: BTreeSet<usize> = BTreeSet::new();

        for &fi in &cluster {
            let verts = &mesh.faces[fi].verts;
            for i in 0..verts.len() {
                let u = verts[i];
                let v = verts[(i + 1) % verts.len()];
                let ek = if u < v { (u, v) } else { (v, u) };
                let Some(inc) = adj.edge_faces.get(&ek) else {
                    continue;
                };
                let in_cluster = inc.iter().filter(|f| cluster_set.contains(f)).count();
                if in_cluster != 1 {
                    continue;
                }
                all_boundary_verts.insert(u);
                all_boundary_verts.insert(v);

                let downward_supported = inc.iter().any(|&adj_f| {
                    !cluster_set.contains(&adj_f)
                        && edge_is_downward_supported_by_face(
                            mesh,
                            adj_f,
                            face_normals[adj_f],
                            u,
                            v,
                            z_c,
                            layer_h,
                        )
                });
                if downward_supported {
                    support_edges.push((u, v));
                } else {
                    unsupported_edges.push((u, v));
                    unsupported_verts.insert(u);
                    unsupported_verts.insert(v);
                }
            }
        }

        if printer.tech == Tech::Sls {
            for &fi in &cluster {
                is_bridge_face[fi] = true;
                bump(&mut face_severities, fi, FaceSeverity::Bridge);
            }
            bridge_count += cluster.len();
            continue;
        }

        let chains = build_edge_chains(&support_edges);

        // Determine whether this is an unsupported ceiling/cantilever or a bridge with a span
        let mut is_unsupported = false;
        let mut span_mm = 0.0f64;

        if chains.is_empty() {
            is_unsupported = true;
        } else if chains.len() == 1 {
            let (ref chain_verts, is_closed) = chains[0];
            if is_closed && unsupported_verts.is_empty() {
                let pts_2d: Vec<(f64, f64)> = all_boundary_verts
                    .iter()
                    .filter_map(|&vi| mesh.verts.get(vi).map(|p| (p.x, p.y)))
                    .collect();
                let hull_c = convex_hull_2d(&pts_2d);
                span_mm = if hull_c.len() >= 3 {
                    min_hull_caliper_width(&hull_c)
                } else {
                    0.0
                };
            } else if is_closed {
                is_unsupported = true;
            } else {
                // Single open chain: check if support vertices are collinear or if any free corner lies outside support hull
                let c_pts: Vec<(f64, f64)> = chain_verts
                    .iter()
                    .filter_map(|&vi| mesh.verts.get(vi).map(|p| (p.x, p.y)))
                    .collect();
                let support_hull = convex_hull_2d(&c_pts);
                let free_corner_outside_hull = support_hull.len() < 3
                    || hull_area_2d(&support_hull) < 1e-6
                    || unsupported_verts.iter().any(|&vi| {
                        mesh.verts.get(vi).is_some_and(|p| {
                            !point_in_convex_hull_2d((p.x, p.y), &support_hull, 0.5 * nozzle_mm)
                        })
                    });
                if is_nearly_collinear_2d(&c_pts, 0.5) || free_corner_outside_hull {
                    is_unsupported = true;
                } else {
                    // Multi-sided open U-shaped alcove: measure max excursion and open chord gap
                    let max_d = unsupported_verts
                        .iter()
                        .filter_map(|&vi| mesh.verts.get(vi))
                        .map(|p| min_dist_to_points_2d((p.x, p.y), &c_pts))
                        .fold(0.0f64, f64::max);
                    let chord_gap = match (c_pts.first(), c_pts.last()) {
                        (Some(a), Some(b)) => (b.0 - a.0).hypot(b.1 - a.1),
                        _ => 0.0,
                    };
                    span_mm = (2.0 * max_d).max(chord_gap);
                }
            }
        } else {
            // 2+ support chains: compute combined support hull, worst gap between chains, and worst unsupported ceiling excursion
            let chain_pts: Vec<Vec<(f64, f64)>> = chains
                .iter()
                .map(|c| {
                    c.0.iter()
                        .filter_map(|&vi| mesh.verts.get(vi).map(|p| (p.x, p.y)))
                        .collect()
                })
                .collect();
            let all_support_pts: Vec<(f64, f64)> =
                chain_pts.iter().flat_map(|c| c.iter().copied()).collect();
            let combined_hull = convex_hull_2d(&all_support_pts);
            let free_corner_outside_hull = !unsupported_verts.is_empty()
                && (combined_hull.len() < 3
                    || hull_area_2d(&combined_hull) < 1e-6
                    || unsupported_verts.iter().any(|&vi| {
                        mesh.verts.get(vi).is_some_and(|p| {
                            !point_in_convex_hull_2d((p.x, p.y), &combined_hull, 0.5 * nozzle_mm)
                        })
                    }));
            if free_corner_outside_hull {
                is_unsupported = true;
            }
            let mut max_chain_gap = 0.0f64;
            for i in 0..chain_pts.len() {
                let mut nearest_from_i = f64::INFINITY;
                for j in 0..chain_pts.len() {
                    if i == j {
                        continue;
                    }
                    let d = chain_gap_2d(&chain_pts[i], &chain_pts[j]);
                    if d < nearest_from_i {
                        nearest_from_i = d;
                    }
                }
                if nearest_from_i.is_finite() && nearest_from_i > max_chain_gap {
                    max_chain_gap = nearest_from_i;
                }
            }

            let mut max_ceiling_dist = 0.0f64;
            let dist_to_chains = |q: (f64, f64)| -> f64 {
                chain_pts
                    .iter()
                    .map(|c| min_pt_to_polyline_2d(q, c))
                    .fold(f64::INFINITY, f64::min)
            };
            for &(u, v) in &unsupported_edges {
                if u >= mesh.verts.len() || v >= mesh.verts.len() {
                    continue;
                }
                let pa = (mesh.verts[u].x, mesh.verts[u].y);
                let pb = (mesh.verts[v].x, mesh.verts[v].y);
                let elen = (pb.0 - pa.0).hypot(pb.1 - pa.1);
                let segs = if elen > 2.0 {
                    (elen / 2.0).ceil().clamp(2.0, 16.0) as usize
                } else {
                    2usize
                };
                for s in 0..=segs {
                    let t = s as f64 / segs as f64;
                    let q = (pa.0 + t * (pb.0 - pa.0), pa.1 + t * (pb.1 - pa.1));
                    let d = dist_to_chains(q);
                    if d.is_finite() && d > max_ceiling_dist {
                        max_ceiling_dist = d;
                    }
                }
            }
            for &fi in &cluster {
                for [ia, ib, ic] in mesh.triangulate_face(fi) {
                    if ia >= mesh.verts.len() || ib >= mesh.verts.len() || ic >= mesh.verts.len() {
                        continue;
                    }
                    let c3 = (mesh.verts[ia] + mesh.verts[ib] + mesh.verts[ic]) * (1.0 / 3.0);
                    let d = dist_to_chains((c3.x, c3.y));
                    if d.is_finite() && d > max_ceiling_dist {
                        max_ceiling_dist = d;
                    }
                }
            }
            span_mm = max_chain_gap.max(2.0 * max_ceiling_dist);
        }

        if is_unsupported {
            let sev = if cluster_area > 4.0 * nozzle_mm * nozzle_mm {
                FaceSeverity::Critical
            } else {
                FaceSeverity::Warning
            };
            for &fi in &cluster {
                bump(&mut face_severities, fi, sev);
            }
            unsupported_ceiling_count += cluster.len();
            if sev == FaceSeverity::Critical {
                bridge_status = DfmCheckStatus::Fail;
            } else if bridge_status == DfmCheckStatus::Pass {
                bridge_status = DfmCheckStatus::Warn;
            }
            let c_pt = mesh.face_centroid(cluster[0]);
            issues.push(DfmIssue {
                check: "bridges".into(),
                severity: sev,
                message: format!(
                    "unsupported downward ceiling / cantilever at z={:.2} mm (area {:.2} mm^2) requires supports",
                    z_c, cluster_area
                ),
                count: cluster.len(),
                affected_faces: cluster,
                location_mm: Some(c_pt.to_array()),
                measured_value: Some(cluster_area),
                threshold_value: Some(0.0),
            });
        } else if span_mm <= max_bridge_mm + 1e-4 {
            for &fi in &cluster {
                is_bridge_face[fi] = true;
                bump(&mut face_severities, fi, FaceSeverity::Bridge);
            }
            bridge_count += cluster.len();
        } else {
            let sev = if span_mm > 1.5 * max_bridge_mm || printer.tech == Tech::Msla {
                FaceSeverity::Critical
            } else {
                FaceSeverity::Warning
            };
            for &fi in &cluster {
                bump(&mut face_severities, fi, sev);
            }
            if sev == FaceSeverity::Critical {
                bridge_status = DfmCheckStatus::Fail;
            } else if bridge_status == DfmCheckStatus::Pass {
                bridge_status = DfmCheckStatus::Warn;
            }
            let c_pt = mesh.face_centroid(cluster[0]);
            issues.push(DfmIssue {
                check: "bridges".into(),
                severity: sev,
                message: format!(
                    "bridge span {:.2} mm exceeds safe limit {:.2} mm at z={:.2} mm",
                    span_mm, max_bridge_mm, z_c
                ),
                count: cluster.len(),
                affected_faces: cluster,
                location_mm: Some(c_pt.to_array()),
                measured_value: Some(span_mm),
                threshold_value: Some(max_bridge_mm),
            });
        }
    }
    stats.bridge_face_count = bridge_count;
    stats.unsupported_ceiling_count = unsupported_ceiling_count;
    checks.insert("bridges".into(), bridge_status);

    // -------------------------------------------------------------------------
    // Check 3: Overhang Angles
    // -------------------------------------------------------------------------
    let limit_deg = options
        .overhang_deg
        .unwrap_or_else(|| printer.default_overhang_deg.min(material.max_overhang_deg));

    if printer.tech == Tech::Sls || limit_deg >= 89.9 {
        checks.insert("overhangs".into(), DfmCheckStatus::Pass);
    } else {
        let nz_warn = -limit_deg.to_radians().sin();
        let nz_crit = -(limit_deg + 15.0).min(85.0).to_radians().sin();

        let mut oh_faces = Vec::new();
        let mut oh_area = 0.0f64;
        let mut oh_crit_area = 0.0f64;
        let mut worst_nz = 0.0f64;

        for fi in 0..n_faces {
            if is_bed_face[fi] || is_bridge_face[fi] || is_ceiling_face[fi] {
                continue;
            }
            let nz = face_normals[fi].z;
            if nz < nz_warn {
                let area = face_areas[fi];
                oh_faces.push(fi);
                oh_area += area;
                if nz < worst_nz {
                    worst_nz = nz;
                }
                if nz < nz_crit {
                    oh_crit_area += area;
                    bump(&mut face_severities, fi, FaceSeverity::Critical);
                } else {
                    bump(&mut face_severities, fi, FaceSeverity::Warning);
                }
            }
        }

        stats.overhang_face_count = oh_faces.len();
        stats.overhang_area_mm2 = finite_or_zero(oh_area);

        let min_sig_area = (layer_h * nozzle_mm).min(1.0);
        if oh_faces.is_empty() || (oh_area < 1.0 && oh_area < min_sig_area) {
            checks.insert("overhangs".into(), DfmCheckStatus::Pass);
        } else if oh_crit_area >= 4.0 {
            let worst_deg = (-worst_nz).clamp(-1.0, 1.0).asin().to_degrees();
            checks.insert("overhangs".into(), DfmCheckStatus::Fail);
            issues.push(DfmIssue {
                check: "overhangs".into(),
                severity: FaceSeverity::Critical,
                message: format!(
                    "severe overhangs up to {:.1} deg from vertical (limit {:.1} deg, {:.2} mm^2 across {} faces)",
                    worst_deg,
                    limit_deg,
                    oh_area,
                    oh_faces.len()
                ),
                count: oh_faces.len(),
                affected_faces: oh_faces,
                location_mm: None,
                measured_value: Some(worst_deg),
                threshold_value: Some(limit_deg),
            });
        } else {
            let worst_deg = (-worst_nz).clamp(-1.0, 1.0).asin().to_degrees();
            checks.insert("overhangs".into(), DfmCheckStatus::Warn);
            issues.push(DfmIssue {
                check: "overhangs".into(),
                severity: FaceSeverity::Warning,
                message: format!(
                    "moderate overhangs up to {:.1} deg from vertical (limit {:.1} deg, {:.2} mm^2)",
                    worst_deg, limit_deg, oh_area
                ),
                count: oh_faces.len(),
                affected_faces: oh_faces,
                location_mm: None,
                measured_value: Some(worst_deg),
                threshold_value: Some(limit_deg),
            });
        }
    }

    // -------------------------------------------------------------------------
    // Check 4: Floating Islands (Prong A Vertex-Plateau DSU + Prong B 2D Slice Contours)
    // -------------------------------------------------------------------------
    if printer.tech == Tech::Sls {
        checks.insert("floating_islands".into(), DfmCheckStatus::Pass);
    } else {
        let mut island_faces = BTreeSet::new();
        let mut island_locations: Vec<[f64; 3]> = Vec::new();
        let mut plateau_z_levels: Vec<f64> = Vec::new();

        // Prong A: Vertex-Plateau Local Z-Minima
        let n_verts = mesh.verts.len();
        let mut dsu: Vec<usize> = (0..n_verts).collect();
        for &(u, v) in adj.edge_faces.keys() {
            if u < n_verts && v < n_verts && (mesh.verts[u].z - mesh.verts[v].z).abs() <= 1e-4 {
                dsu_union(&mut dsu, u, v);
            }
        }
        let mut plateau_verts: HashMap<usize, Vec<usize>> = HashMap::new();
        for vi in 0..n_verts {
            let root = dsu_find(&mut dsu, vi);
            plateau_verts.entry(root).or_default().push(vi);
        }

        // Build vertex->neighbors adjacency from edge keys
        let mut vert_neighbors: Vec<Vec<usize>> = vec![Vec::new(); n_verts];
        for &(u, v) in adj.edge_faces.keys() {
            if u < n_verts && v < n_verts {
                vert_neighbors[u].push(v);
                vert_neighbors[v].push(u);
            }
        }
        let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); n_verts];
        for (fi, f) in mesh.faces.iter().enumerate() {
            for &vi in &f.verts {
                if vi < n_verts {
                    vert_faces[vi].push(fi);
                }
            }
        }

        for p_verts in plateau_verts.values() {
            let z_p = p_verts
                .iter()
                .map(|&vi| mesh.verts[vi].z)
                .fold(f64::INFINITY, f64::min);
            if z_p <= z_min + bed_tol {
                continue;
            }
            let root_p = dsu_find(&mut dsu, p_verts[0]);
            let mut has_lower_neighbor = false;
            for &vi in p_verts {
                for &nb in &vert_neighbors[vi] {
                    if dsu_find(&mut dsu, nb) != root_p && mesh.verts[nb].z < z_p - 1e-4 {
                        has_lower_neighbor = true;
                        break;
                    }
                }
                if has_lower_neighbor {
                    break;
                }
            }
            let mut has_downward_face = false;
            for &vi in p_verts {
                for &fi in &vert_faces[vi] {
                    if face_normals[fi].z < -1e-3 {
                        has_downward_face = true;
                        break;
                    }
                }
                if has_downward_face {
                    break;
                }
            }
            if !has_lower_neighbor && has_downward_face {
                plateau_z_levels.push(z_p);
                let mut sum_x = 0.0;
                let mut sum_y = 0.0;
                for &vi in p_verts {
                    sum_x += mesh.verts[vi].x;
                    sum_y += mesh.verts[vi].y;
                    for &fi in &vert_faces[vi] {
                        island_faces.insert(fi);
                    }
                }
                let inv_len = 1.0 / (p_verts.len() as f64);
                island_locations.push([sum_x * inv_len, sum_y * inv_len, z_p]);
            }
        }

        // Prong B: Custom 2D Slice-Contour Extractor & Winding-Number XY Overlap
        let z_max = inv.bbox_max[2];
        if sz > layer_h * 0.5 {
            let mut z_sched = Vec::new();
            let dz_step = options
                .slice_step_mm
                .unwrap_or_else(|| (sz / 48.0).clamp(layer_h * 2.0, 2.5))
                .max(0.05);
            z_sched.push(z_min + 0.25 * layer_h);
            let mut z_cur = z_min + dz_step;
            while z_cur < z_max - 1e-4 && z_sched.len() < 96 {
                z_sched.push(z_cur);
                z_cur += dz_step;
            }
            for &zp in &plateau_z_levels {
                let z_above = zp + 0.25 * layer_h;
                if z_above > z_min + 1e-4 && z_above < z_max - 1e-4 {
                    z_sched.push(z_above);
                }
            }
            for fi in 0..n_faces {
                if face_normals[fi].z.abs() > 0.98 {
                    let z_above = face_z_bounds[fi].0 + 0.25 * layer_h;
                    if z_above > z_min + 1e-4 && z_above < z_max - 1e-4 {
                        z_sched.push(z_above);
                    }
                }
            }
            z_sched.sort_by(|a, b| a.total_cmp(b));
            let mut dedup_z: Vec<f64> = Vec::with_capacity(z_sched.len());
            for z in z_sched {
                if dedup_z.last().is_none_or(|&prev| (z - prev).abs() > 1e-3) {
                    dedup_z.push(z);
                }
                if dedup_z.len() >= 128 {
                    break;
                }
            }

            let support_tol = (0.5 * nozzle_mm).max(0.15);
            let mut prev_z = dedup_z.first().copied().unwrap_or(z_min);
            let mut prev_loops: Vec<SliceLoop> = if let Some(&z0) = dedup_z.first() {
                extract_slice_loops(mesh, z0)
            } else {
                Vec::new()
            };

            for &zk in dedup_z.iter().skip(1) {
                let cur_loops = extract_slice_loops(mesh, zk);
                let mut refine_loops_cache: Option<Vec<SliceLoop>> = None;
                for lp in &cur_loops {
                    if lp.is_hole || lp.pts.len() < 3 {
                        continue;
                    }
                    if !is_loop_supported_by_prev(lp, &cur_loops, &prev_loops, support_tol) {
                        let supported_at_layer = if zk - prev_z > layer_h + 1e-6 {
                            let z_ref = (zk - layer_h).max(z_min + 0.25 * layer_h);
                            let ref_loops = refine_loops_cache
                                .get_or_insert_with(|| extract_slice_loops(mesh, z_ref));
                            is_loop_supported_by_prev(lp, &cur_loops, ref_loops, support_tol)
                        } else {
                            false
                        };
                        if !supported_at_layer {
                            for &fi in &lp.face_indices {
                                island_faces.insert(fi);
                            }
                            if let Some(p0) = lp.pts.first() {
                                island_locations.push([p0.0, p0.1, zk]);
                            }
                        }
                    }
                }
                prev_loops = cur_loops;
                prev_z = zk;
            }
        }

        if island_faces.is_empty() {
            checks.insert("floating_islands".into(), DfmCheckStatus::Pass);
        } else {
            for &fi in &island_faces {
                bump(&mut face_severities, fi, FaceSeverity::Critical);
            }
            let island_count = island_locations.len().max(1);
            stats.floating_island_count = island_count;
            let loc = island_locations.first().copied();
            let affected: Vec<usize> = island_faces.into_iter().collect();
            checks.insert("floating_islands".into(), DfmCheckStatus::Fail);
            issues.push(DfmIssue {
                check: "floating_islands".into(),
                severity: FaceSeverity::Critical,
                message: format!(
                    "detected {} floating island region(s) disconnected from underlying layers/bed",
                    island_count
                ),
                count: island_count,
                affected_faces: affected,
                location_mm: loc,
                measured_value: Some(island_count as f64),
                threshold_value: Some(0.0),
            });
        }
    }

    // -------------------------------------------------------------------------
    // Check 6: Minimum Wall Thickness (5-Ray Cone BVH)
    // -------------------------------------------------------------------------
    let min_wall = options
        .min_wall_mm
        .unwrap_or_else(|| printer.min_wall_mm.max(material.min_wall_mm));

    if options.skip_wall_thickness {
        checks.insert("wall_thickness".into(), DfmCheckStatus::Skipped);
    } else {
        let bvh = TriBvh::build(mesh);
        let cone_angle = 12.0f64.to_radians();
        let cos_a = cone_angle.cos();
        let sin_a = cone_angle.sin();
        let cos_20 = 20.0f64.to_radians().cos();
        let edge_margin = 1.05 * min_wall;
        let large_face_area_thresh = (4.0 * min_wall).powi(2);
        let mut extra_sample_budget = 4096usize;

        let (patches, face_to_patch) = build_planar_patches(mesh, &adj, &face_normals, &face_areas);

        let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); mesh.verts.len()];
        for (fi, f) in mesh.faces.iter().enumerate() {
            for &vi in &f.verts {
                if vi < mesh.verts.len() {
                    vert_faces[vi].push(fi);
                }
            }
        }
        let mut vert_neighbors: Vec<Vec<(usize, f64)>> = vec![Vec::new(); mesh.verts.len()];
        for &(u, v) in adj.edge_faces.keys() {
            if u < mesh.verts.len() && v < mesh.verts.len() && u != v {
                let len = (mesh.verts[v] - mesh.verts[u]).len();
                if len.is_finite() {
                    vert_neighbors[u].push((v, len));
                    vert_neighbors[v].push((u, len));
                }
            }
        }

        let mut t_face_min = vec![f64::INFINITY; n_faces];
        let mut sample_pts: Vec<(Vec3, usize)> = Vec::with_capacity(32);

        for (patch_idx, patch) in patches.iter().enumerate() {
            let n_out = patch.normal;
            if !n_out.is_finite() || n_out.len_sq() < 0.5 || patch.area < 1e-6 {
                continue;
            }
            let inward = -n_out;
            let (u, v) = ortho_basis(inward);
            let dirs = [
                inward,
                (inward * cos_a + u * sin_a).normalized(),
                (inward * cos_a - u * sin_a).normalized(),
                (inward * cos_a + v * sin_a).normalized(),
                (inward * cos_a - v * sin_a).normalized(),
            ];

            let patch_tris = collect_patch_triangles(mesh, patch);
            if patch_tris.is_empty() {
                continue;
            }

            sample_pts.clear();

            // Tier A: Primary interior sample + interior grid samples (respecting edge_margin)
            let primary_sample =
                if patch.faces.len() == 1 && mesh.faces[patch.faces[0]].verts.len() <= 4 {
                    let fi = patch.faces[0];
                    (mesh.face_centroid(fi), fi)
                } else {
                    let mut best_d = -1.0f64;
                    let mut best_area2 = -1.0f64;
                    let mut best = None;
                    for tri in &patch_tris {
                        let c3 = (tri.va + tri.vb + tri.vc) * (1.0 / 3.0);
                        let c2 = (
                            (tri.a2.0 + tri.b2.0 + tri.c2.0) / 3.0,
                            (tri.a2.1 + tri.b2.1 + tri.c2.1) / 3.0,
                        );
                        let d_bnd = min_dist_to_patch_boundary_2d(c2, &patch.boundary_edges);
                        let key_d = d_bnd.min(edge_margin);
                        if key_d > best_d + 1e-9
                            || ((key_d - best_d).abs() <= 1e-9 && tri.area2 > best_area2)
                        {
                            best_d = key_d;
                            best_area2 = tri.area2;
                            best = Some((c3, tri.face_idx));
                        }
                    }
                    best.unwrap_or_else(|| {
                        let fi = patch.faces[0];
                        (mesh.face_centroid(fi), fi)
                    })
                };
            push_unique_sample(&mut sample_pts, primary_sample.0, primary_sample.1);

            if patch.area > large_face_area_thresh && extra_sample_budget > 0 {
                let added = collect_patch_interior_samples(
                    patch,
                    &patch_tris,
                    min_wall,
                    extra_sample_budget.min(25),
                    &mut sample_pts,
                );
                extra_sample_budget = extra_sample_budget.saturating_sub(added);
            }

            // Tier B: Narrow-region or <= 20 deg convex edge per-face centroid fallback
            for &fi in &patch.faces {
                if face_areas[fi] < 1e-6 {
                    continue;
                }
                let c3 = mesh.face_centroid(fi);
                let d_vec = c3 - patch.origin;
                let c2 = (d_vec.dot(patch.u_axis), d_vec.dot(patch.v_axis));
                let Some((nearest_be, d_bnd)) =
                    nearest_patch_boundary_edge_2d(c2, &patch.boundary_edges)
                else {
                    continue;
                };
                if d_bnd < edge_margin {
                    let is_razor_convex = nearest_be.adj_face.is_some_and(|af| {
                        is_convex_boundary_edge(mesh, n_out, nearest_be, face_normals[af])
                            && n_out.dot(face_normals[af]) <= -cos_20
                    });
                    if is_razor_convex
                        || local_patch_width_2d(patch, c2, nearest_be, d_bnd) < 2.0 * min_wall
                    {
                        push_unique_sample(&mut sample_pts, c3, fi);
                    }
                }
            }

            // Tier C: Explicit < 20 deg convex razor-edge & narrow-cap blunt-razor inward probe
            for be in &patch.boundary_edges {
                let Some(af) = be.adj_face else {
                    continue;
                };
                if !is_convex_boundary_edge(mesh, n_out, be, face_normals[af]) {
                    continue;
                }
                let direct_razor = n_out.dot(face_normals[af]) <= -cos_20;
                let blunt_razor = !direct_razor
                    && is_blunt_razor_boundary_edge(
                        mesh, &patches, patch_idx, be, n_out, min_wall, cos_20,
                    );
                if !direct_razor && !blunt_razor {
                    continue;
                }
                let ex = be.b2.0 - be.a2.0;
                let ey = be.b2.1 - be.a2.1;
                let elen = ex.hypot(ey);
                if elen < 1e-9 {
                    continue;
                }
                let mid2 = (0.5 * (be.a2.0 + be.b2.0), 0.5 * (be.a2.1 + be.b2.1));
                let inward2 = (-ey / elen, ex / elen);
                let probe_ds = if blunt_razor {
                    [0.15 * min_wall, 0.5 * min_wall]
                } else {
                    [0.5 * min_wall, 0.15 * min_wall]
                };
                for probe_d in probe_ds {
                    let q = (mid2.0 + inward2.0 * probe_d, mid2.1 + inward2.1 * probe_d);
                    if let Some((pt3, owner_fi)) = find_pt_in_patch_tris(q, &patch_tris) {
                        push_unique_sample(&mut sample_pts, pt3, owner_fi);
                        break;
                    }
                }
            }

            // Tier D: Acute/opposing-face boundary vertex tip probes (catches < 20 deg pointed cones, pyramids & wide/chisel spearheads)
            collect_patch_vertex_tip_samples(
                mesh,
                patch_idx,
                patch,
                &patch_tris,
                &vert_faces,
                &vert_neighbors,
                &face_to_patch,
                &face_normals,
                cos_20,
                min_wall,
                32,
                &mut sample_pts,
            );

            for &(origin, owner_fi) in &sample_pts {
                for dir in dirs {
                    if let Some(hit) = bvh.raycast_min_t(origin, dir, 1e-7, Some(owner_fi)) {
                        if hit.face_idx < n_faces && face_to_patch[hit.face_idx] == patch_idx {
                            continue;
                        }
                        if dir.dot(hit.normal) <= 0.25 || n_out.dot(hit.normal) >= -0.25 {
                            continue;
                        }
                        if hit.t < min_wall
                            && is_watertight_ok
                            && inv.signed_volume > 0.0
                            && n_out.dot(hit.normal) > -cos_20
                            && (is_convex_corner_self_hit(
                                mesh,
                                &patches,
                                &face_to_patch,
                                patch_idx,
                                origin,
                                &hit,
                                min_wall,
                            ) || is_convex_apex_self_hit(
                                mesh,
                                &patches,
                                &face_to_patch,
                                patch_idx,
                                origin,
                                &hit,
                                min_wall,
                            ))
                        {
                            continue;
                        }
                        if hit.t < t_face_min[owner_fi] {
                            t_face_min[owner_fi] = hit.t;
                        }
                    }
                }
            }
        }

        let mut thin_crit_faces = Vec::new();
        let mut thin_warn_faces = Vec::new();
        let mut min_wall_measured = f64::INFINITY;

        for (fi, &t_face_min) in t_face_min.iter().enumerate() {
            if t_face_min.is_finite() {
                if t_face_min < min_wall_measured {
                    min_wall_measured = t_face_min;
                }
                if t_face_min < min_wall {
                    if t_face_min < 0.5 * min_wall {
                        bump(&mut face_severities, fi, FaceSeverity::Critical);
                        thin_crit_faces.push(fi);
                    } else {
                        bump(&mut face_severities, fi, FaceSeverity::Warning);
                        thin_warn_faces.push(fi);
                    }
                }
            }
        }

        stats.min_wall_measured_mm = if min_wall_measured.is_finite() {
            Some(min_wall_measured)
        } else {
            None
        };
        let total_thin = thin_crit_faces.len() + thin_warn_faces.len();
        stats.thin_wall_face_count = total_thin;

        if total_thin == 0 {
            checks.insert("wall_thickness".into(), DfmCheckStatus::Pass);
        } else if !thin_crit_faces.is_empty() {
            checks.insert("wall_thickness".into(), DfmCheckStatus::Fail);
            let mut all_thin = thin_crit_faces;
            all_thin.extend(thin_warn_faces);
            issues.push(DfmIssue {
                check: "wall_thickness".into(),
                severity: FaceSeverity::Critical,
                message: format!(
                    "critically thin walls detected: min {:.3} mm < {:.2} mm limit ({} faces)",
                    stats.min_wall_measured_mm.unwrap_or(0.0),
                    min_wall,
                    all_thin.len()
                ),
                count: all_thin.len(),
                affected_faces: all_thin,
                location_mm: None,
                measured_value: stats.min_wall_measured_mm,
                threshold_value: Some(min_wall),
            });
        } else {
            checks.insert("wall_thickness".into(), DfmCheckStatus::Warn);
            issues.push(DfmIssue {
                check: "wall_thickness".into(),
                severity: FaceSeverity::Warning,
                message: format!(
                    "thin walls detected: min {:.3} mm < {:.2} mm recommended ({} faces)",
                    stats.min_wall_measured_mm.unwrap_or(0.0),
                    min_wall,
                    thin_warn_faces.len()
                ),
                count: thin_warn_faces.len(),
                affected_faces: thin_warn_faces,
                location_mm: None,
                measured_value: stats.min_wall_measured_mm,
                threshold_value: Some(min_wall),
            });
        }
    }

    // -------------------------------------------------------------------------
    // Check 8: Clearance (single mesh -> Pass)
    // -------------------------------------------------------------------------
    checks.insert("clearance".into(), DfmCheckStatus::Pass);

    // -------------------------------------------------------------------------
    // Check 9: Material Compatibility & AMS/MMU Swaps / Purge / Mass / Time
    // -------------------------------------------------------------------------
    let mut mat_status = DfmCheckStatus::Pass;
    let mut used_mats = BTreeSet::new();
    for f in &mesh.faces {
        used_mats.insert(f.mat_id);
    }
    let unique_mats = used_mats.len().max(1);
    stats.unique_materials = unique_mats;

    if material.tech != printer.tech {
        mat_status = DfmCheckStatus::Fail;
        issues.push(DfmIssue {
            check: "material_and_swaps".into(),
            severity: FaceSeverity::Critical,
            message: format!(
                "material '{}' ({:?}) is incompatible with printer '{}' ({:?})",
                material.id, material.tech, printer.id, printer.tech
            ),
            count: 1,
            affected_faces: Vec::new(),
            location_mm: None,
            measured_value: None,
            threshold_value: None,
        });
    }
    if material.requires_enclosure && !printer.enclosed {
        if mat_status == DfmCheckStatus::Pass {
            mat_status = DfmCheckStatus::Warn;
        }
        issues.push(DfmIssue {
            check: "material_and_swaps".into(),
            severity: FaceSeverity::Warning,
            message: format!(
                "material '{}' requires an enclosed chamber to prevent warping ('{}' is open-frame)",
                material.id, printer.id
            ),
            count: 1,
            affected_faces: Vec::new(),
            location_mm: None,
            measured_value: None,
            threshold_value: None,
        });
    }
    if material.requires_hardened_nozzle && !printer.hardened_nozzle {
        if mat_status == DfmCheckStatus::Pass {
            mat_status = DfmCheckStatus::Warn;
        }
        issues.push(DfmIssue {
            check: "material_and_swaps".into(),
            severity: FaceSeverity::Warning,
            message: format!(
                "abrasive material '{}' requires a hardened nozzle ('{}' ships with stock brass/stainless)",
                material.id, printer.id
            ),
            count: 1,
            affected_faces: Vec::new(),
            location_mm: None,
            measured_value: None,
            threshold_value: None,
        });
    }
    if unique_mats > printer.multi_material_slots as usize {
        let sev = if printer.tech == Tech::Fdm {
            if mat_status == DfmCheckStatus::Pass {
                mat_status = DfmCheckStatus::Warn;
            }
            FaceSeverity::Warning
        } else {
            mat_status = DfmCheckStatus::Fail;
            FaceSeverity::Critical
        };
        issues.push(DfmIssue {
            check: "material_and_swaps".into(),
            severity: sev,
            message: format!(
                "mesh uses {} materials, exceeding {} multi-material slot(s) on '{}'",
                unique_mats, printer.multi_material_slots, printer.id
            ),
            count: unique_mats,
            affected_faces: Vec::new(),
            location_mm: None,
            measured_value: Some(unique_mats as f64),
            threshold_value: Some(printer.multi_material_slots as f64),
        });
    }

    // Z-layer band swap count
    let num_layers = ((sz / layer_h).ceil() as usize).clamp(1, 50_000);
    let eff_layer_h = if num_layers == 50_000 && sz > 0.0 {
        sz / 50_000.0
    } else {
        layer_h
    };
    let mut layer_mats: Vec<Vec<u16>> = vec![Vec::new(); num_layers];
    for (fi, f) in mesh.faces.iter().enumerate() {
        let (fz0, fz1) = face_z_bounds[fi];
        let l0 = (((fz0 - z_min) / eff_layer_h).floor() as isize)
            .clamp(0, (num_layers - 1) as isize) as usize;
        let l1 = (((fz1 - z_min) / eff_layer_h).floor() as isize)
            .clamp(0, (num_layers - 1) as isize) as usize;
        for lm in &mut layer_mats[l0..=l1] {
            if !lm.contains(&f.mat_id) {
                lm.push(f.mat_id);
            }
        }
    }

    let mut swaps = 0usize;
    let mut active_mat: Option<u16> = None;
    for lm in &mut layer_mats {
        if lm.is_empty() {
            continue;
        }
        lm.sort_unstable();
        let k = lm.len();
        match active_mat {
            None => {
                swaps += k - 1;
                active_mat = lm.last().copied();
            }
            Some(cur) => {
                if lm.contains(&cur) {
                    if k > 1 {
                        swaps += k - 1;
                        // Prefer ending on another material in this layer
                        active_mat = lm.iter().copied().find(|&m| m != cur).or(Some(cur));
                    }
                } else {
                    swaps += k;
                    active_mat = lm.last().copied();
                }
            }
        }
    }
    stats.ams_swap_count = swaps;

    let (purge_vol_per_swap, swap_time_s) = if unique_mats <= 1 || !printer.purge.supported {
        (0.0, 0.0)
    } else if printer.toolheads >= unique_mats as u16 {
        (
            printer.purge.purge_volume_mm3_per_swap,
            printer.purge.swap_time_s,
        )
    } else if printer.toolheads > 1 {
        // Multi-nozzle machine forced to use AMS for >toolheads colors
        (450.0, 55.0)
    } else {
        (
            printer.purge.purge_volume_mm3_per_swap,
            printer.purge.swap_time_s,
        )
    };

    let purge_mass_g = swaps as f64 * purge_vol_per_swap * 1e-3 * material.density_g_cm3;
    let shell_vol =
        (inv.surface_area * (options.wall_loops.max(1) as f64 * nozzle_mm)).min(inv.volume);
    let extruded_vol = if printer.tech == Tech::Fdm {
        shell_vol + (inv.volume - shell_vol).max(0.0) * options.infill_ratio.clamp(0.05, 1.0)
    } else {
        inv.volume
    };
    let part_mass_g = extruded_vol * 1e-3 * material.density_g_cm3;
    let print_time_min = match printer.tech {
        Tech::Fdm => {
            extruded_vol / (material.max_volumetric_flow_mm3_s.max(1.0) * 0.65) / 60.0
                + (num_layers as f64) * 1.2 / 60.0
        }
        Tech::Msla => (num_layers as f64) * 3.5 / 60.0,
        Tech::Sls => (num_layers as f64) * 8.0 / 60.0,
    };
    let swap_time_min = (swaps as f64) * swap_time_s / 60.0;

    stats.part_mass_g = finite_or_zero(part_mass_g);
    stats.purge_mass_g = finite_or_zero(purge_mass_g);
    stats.total_mass_g = finite_or_zero(part_mass_g + purge_mass_g);
    stats.print_time_min = finite_or_zero(print_time_min);
    stats.swap_time_min = finite_or_zero(swap_time_min);
    stats.total_time_min = finite_or_zero(print_time_min + swap_time_min);

    if purge_mass_g > 0.5 * part_mass_g && swaps > 10 {
        if mat_status == DfmCheckStatus::Pass {
            mat_status = DfmCheckStatus::Warn;
        }
        issues.push(DfmIssue {
            check: "material_and_swaps".into(),
            severity: FaceSeverity::Warning,
            message: format!(
                "high AMS/MMU purge waste: {:.1} g purge for {:.1} g part across {} swaps",
                purge_mass_g, part_mass_g, swaps
            ),
            count: swaps,
            affected_faces: Vec::new(),
            location_mm: None,
            measured_value: Some(purge_mass_g),
            threshold_value: Some(0.5 * part_mass_g),
        });
    }
    checks.insert("material_and_swaps".into(), mat_status);

    let printable = !issues
        .iter()
        .any(|iss| iss.severity == FaceSeverity::Critical);

    DfmReport {
        printable,
        printer_id: printer.id.into(),
        material_id: material.id.into(),
        checks,
        issues,
        stats,
        face_severities,
    }
}
