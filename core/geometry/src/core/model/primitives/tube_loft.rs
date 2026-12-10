//! Primitive generators: tube_loft (`geometry::core::model::primitives::tube_loft`, parity G42 split).

use super::*;
use super::thread_sweep::add_sweep_rings;
use super::loft_refine::*;

/// Sweep a circular tube along a 3D polyline using twist-free parallel transport frames and miter
/// joints (see `add_sweep_rings`).
pub fn make_tube(points: &[Vec3], radius: f64, ring_segs: usize, closed: bool, op_id: u32) -> Result<PolyMesh, String> {
    if !radius.is_finite() || radius <= 1e-9 {
        return Err(format!("tube requires radius > 0 (got {radius})"));
    }
    if points.len() < 2 {
        return Err("tube requires at least 2 path points".into());
    }
    if points.len() > 256 {
        return Err("tube path exceeds maximum of 256 points".into());
    }
    if let Some(bad) = points.iter().position(|p| !p.is_finite()) {
        return Err(format!("tube: path point {bad} is not finite"));
    }
    // Repeated consecutive points carry no direction and would stack two rings on one spot;
    // a path that returns to its first point is a closed loop (no caps), not two overlapping ends.
    let same_tol_sq = (radius * 1e-6).powi(2);
    let mut cleaned: Vec<Vec3> = Vec::with_capacity(points.len());
    for &p in points {
        if cleaned.last().is_none_or(|q| (p - *q).len_sq() > same_tol_sq) {
            cleaned.push(p);
        }
    }
    let mut closed = closed;
    if cleaned.len() >= 3 && (cleaned[0] - cleaned[cleaned.len() - 1]).len_sq() <= same_tol_sq {
        cleaned.pop();
        closed = true;
    }
    if cleaned.len() < 2 || (closed && cleaned.len() < 3) {
        return Err(format!(
            "tube: path has only {} distinct point(s) after removing repeats (need 2, or 3 for a closed loop)",
            cleaned.len()
        ));
    }
    let points: &[Vec3] = &cleaned;
    let ring_segs = ring_segs.clamp(6, 64);
    let n = points.len();
    let circle: Vec<(f64, f64)> = (0..ring_segs)
        .map(|j| {
            let a = 2.0 * PI * (j as f64) / (ring_segs as f64);
            let (s, c) = a.sin_cos();
            (radius * c, radius * s)
        })
        .collect();
    let mut m = PolyMesh::new();
    let rings = add_sweep_rings(&mut m, points, closed, Vec3::Y, "tube", &|_| circle.clone())?;

    let seg_count = if closed { n } else { n - 1 };
    let mut seg_face_ranges: Vec<(usize, usize, Vec3, Vec3)> = Vec::with_capacity(seg_count);
    for i in 0..seg_count {
        let ni = (i + 1) % n;
        let f_start = m.faces.len();
        for j in 0..ring_segs {
            let nj = (j + 1) % ring_segs;
            m.add_face(
                smallvec![rings[i][j], rings[ni][j], rings[ni][nj], rings[i][nj]],
                op_id,
                Some("tube"),
            );
        }
        let axis = (points[ni] - points[i]).normalized();
        seg_face_ranges.push((f_start, m.faces.len(), points[i], axis));
    }
    let cap_start_fi = if !closed {
        // Wall faces traverse rings[0] in reverse (nj -> j) and rings[n-1] forward (j -> nj),
        // so start_cap must traverse forward (j -> nj) and end_cap reverse (nj -> j) for consistent manifold winding.
        let start_cap: smallvec::SmallVec<[usize; 4]> = rings[0].iter().copied().collect();
        let fs = m.add_face(start_cap, op_id, Some("cap_start"));
        let end_cap: smallvec::SmallVec<[usize; 4]> = rings[n - 1].iter().rev().copied().collect();
        let fe = m.add_face(end_cap, op_id, Some("cap_end"));
        Some((fs, fe))
    } else {
        None
    };
    m.ensure_outward_winding();
    if crate::boolean::has_self_intersections(&m) {
        return Err(format!(
            "tube: sweep self-intersects (the path folds back or turns tighter than radius {radius} allows; widen the turn or reduce r)"
        ));
    }
    // Tag each straight cylindrical tube segment (exact even across mitered elbow joints!) and planar caps.
    // `tube()` defaults to `segs=12` in Sculta-Pipe, so lift any circular ring with >= 12 sides.
    if ring_segs >= 12 {
        for (f_start, f_end, orig, axis) in seg_face_ranges {
            if axis.len_sq() > 0.5 {
                let sid = m.add_surface(AnalyticSurface::cylinder(orig, axis, radius));
                let sr = SurfaceRef::new(sid, true);
                for face in &mut m.faces[f_start..f_end] {
                    face.surface = Some(sr);
                }
            }
        }
    }
    if let Some((fs, fe)) = cap_start_fi {
        for fi in [fs, fe] {
            let fnrm = m.face_normal(fi);
            if fnrm.len_sq() > 0.5 {
                let p0 = m.verts[m.faces[fi].verts[0]];
                let sid = m.add_surface(AnalyticSurface::plane(p0, fnrm));
                m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
            }
        }
    }
    Ok(m)
}

/// Elliptical arc tube in the XZ plane (ideal for handles, arches, hooks).
#[expect(
    clippy::too_many_arguments,
    reason = "public primitive constructor API"
)]
pub fn make_arc_tube(
    center: Vec3,
    rx: f64,
    rz: f64,
    start_deg: f64,
    end_deg: f64,
    tube_r: f64,
    arc_segs: usize,
    ring_segs: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !tube_r.is_finite() || tube_r <= 1e-9 {
        return Err(format!("arc_tube requires r > 0 (got {tube_r})"));
    }
    if !rx.is_finite() || !rz.is_finite() || (rx.abs() <= 1e-9 && rz.abs() <= 1e-9) {
        return Err(format!("arc_tube requires non-zero rx or rz (got rx={rx}, rz={rz})"));
    }
    if !(end_deg - start_deg).is_finite() || (end_deg - start_deg).abs() <= 1e-6 {
        return Err("arc_tube requires non-zero angular span".into());
    }
    let arc_segs = arc_segs.clamp(4, 128);
    let ring_segs = ring_segs.clamp(6, 64);

    // Exact circular arc in XZ plane -> build directly on the true torus surface so vertices sit
    // on `TOROIDAL_SURFACE(center, +Y, rx, tube_r)` with exact circular planar end caps.
    let major_r = rx.abs();
    let span_deg = (end_deg - start_deg).abs();
    if (rx - rz).abs() <= 1e-6 * major_r.max(1.0)
        && major_r > tube_r * 1.001
        && span_deg < 360.0 - 1e-3
    {
        let mut m = PolyMesh::new();
        let mut rings: Vec<Vec<usize>> = Vec::with_capacity(arc_segs + 1);
        for i in 0..=arc_segs {
            let u = (start_deg + (end_deg - start_deg) * (i as f64) / (arc_segs as f64)).to_radians();
            let (su, cu) = u.sin_cos();
            let rad_dir = Vec3::new(cu, 0.0, su);
            let ring_c = center + rad_dir * major_r;
            let mut ring = Vec::with_capacity(ring_segs);
            for j in 0..ring_segs {
                let v = 2.0 * PI * (j as f64) / (ring_segs as f64);
                let (sv, cv) = v.sin_cos();
                let p = ring_c + rad_dir * (tube_r * cv) + Vec3::Y * (tube_r * sv);
                ring.push(m.add_vert(p));
            }
            rings.push(ring);
        }
        let wall_start = m.faces.len();
        for i in 0..arc_segs {
            for j in 0..ring_segs {
                let nj = (j + 1) % ring_segs;
                m.add_face(
                    smallvec![rings[i][j], rings[i + 1][j], rings[i + 1][nj], rings[i][nj]],
                    op_id,
                    Some("tube"),
                );
            }
        }
        let wall_end = m.faces.len();
        let start_cap: smallvec::SmallVec<[usize; 4]> = rings[0].iter().copied().collect();
        let fs = m.add_face(start_cap, op_id, Some("cap_start"));
        let end_cap: smallvec::SmallVec<[usize; 4]> = rings[arc_segs].iter().rev().copied().collect();
        let fe = m.add_face(end_cap, op_id, Some("cap_end"));
        m.ensure_outward_winding();
        if arc_segs >= 12 && ring_segs >= 12 {
            let sid = m.add_surface(AnalyticSurface::torus(center, Vec3::Y, major_r, tube_r));
            let sr = SurfaceRef::new(sid, true);
            for face in &mut m.faces[wall_start..wall_end] {
                face.surface = Some(sr);
            }
        }
        for fi in [fs, fe] {
            let fnrm = m.face_normal(fi);
            if fnrm.len_sq() > 0.5 {
                let p0 = m.verts[m.faces[fi].verts[0]];
                let sid = m.add_surface(AnalyticSurface::plane(p0, fnrm));
                m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
            }
        }
        return Ok(m);
    }

    let mut pts = Vec::with_capacity(arc_segs + 1);
    for i in 0..=arc_segs {
        let t = (start_deg + (end_deg - start_deg) * (i as f64) / (arc_segs as f64)).to_radians();
        pts.push(Vec3::new(center.x + rx * t.cos(), center.y, center.z + rz * t.sin()));
    }
    make_tube(&pts, tube_r, ring_segs, false, op_id)
}

/// Extrude a 2D simple polygon along Z from z0 to z1.
pub fn make_extrude_2d(pts_2d: &[(f64, f64)], z0: f64, z1: f64, op_id: u32) -> Result<PolyMesh, String> {
    if pts_2d.len() < 3 {
        return Err("extrude_2d requires at least 3 2D points".into());
    }
    if !z0.is_finite() || !z1.is_finite() || (z1 - z0).abs() <= 1e-9 {
        return Err(format!("extrude_2d requires |z1 - z0| > 0 (got z0={z0}, z1={z1})"));
    }
    // Ensure CCW winding in XY
    let mut area2 = 0.0;
    let n = pts_2d.len();
    for i in 0..n {
        let (x0, y0) = pts_2d[i];
        let (x1, y1) = pts_2d[(i + 1) % n];
        area2 += x0 * y1 - x1 * y0;
    }
    if !area2.is_finite() || area2.abs() <= 1e-12 {
        return Err("extrude_2d requires non-degenerate 2D polygon with positive area".into());
    }
    let pts: Vec<(f64, f64)> = if area2 < 0.0 {
        pts_2d.iter().rev().copied().collect()
    } else {
        pts_2d.to_vec()
    };

    let mut m = PolyMesh::new();
    let mut bot = Vec::with_capacity(n);
    let mut top = Vec::with_capacity(n);
    for &(x, y) in &pts {
        bot.push(m.add_vert(Vec3::new(x, y, z0)));
        top.push(m.add_vert(Vec3::new(x, y, z1)));
    }
    for i in 0..n {
        let j = (i + 1) % n;
        m.add_face(smallvec![bot[i], bot[j], top[j], top[i]], op_id, Some("side"));
    }
    let bot_rev: smallvec::SmallVec<[usize; 4]> = bot.iter().rev().copied().collect();
    m.add_face(bot_rev, op_id, Some("bottom"));
    let top_f: smallvec::SmallVec<[usize; 4]> = top.iter().copied().collect();
    m.add_face(top_f, op_id, Some("top"));
    m.ensure_outward_winding();
    for fi in 0..m.faces.len() {
        let fnrm = m.face_normal(fi);
        if fnrm.len_sq() > 0.5 {
            let p0 = m.verts[m.faces[fi].verts[0]];
            let sid = m.add_surface(AnalyticSurface::plane(p0, fnrm));
            m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
        }
    }
    Ok(m)
}

/// Hollow cylinder / pipe aligned with Z, centered at origin (`z in [-h/2, +h/2]`).
/// Exact genus=1 manifold topology with zero booleans required.
pub fn make_pipe(r_out: f64, r_in: f64, height: f64, segs: usize, op_id: u32) -> Result<PolyMesh, String> {
    if r_out <= 1e-6 || r_in <= 1e-6 || r_in >= r_out - 1e-6 {
        return Err(format!("pipe requires 0 < r_in ({r_in}) < r_out ({r_out})"));
    }
    if height <= 1e-6 {
        return Err("pipe height must be positive".into());
    }
    let segs = segs.clamp(3, 128);
    let hz = height * 0.5;
    let mut m = PolyMesh::new();
    let mut ob = Vec::with_capacity(segs);
    let mut ot = Vec::with_capacity(segs);
    let mut ib = Vec::with_capacity(segs);
    let mut it = Vec::with_capacity(segs);
    for i in 0..segs {
        let a = 2.0 * PI * (i as f64) / (segs as f64);
        let (s, c) = a.sin_cos();
        ob.push(m.add_vert(Vec3::new(r_out * c, r_out * s, -hz)));
        ot.push(m.add_vert(Vec3::new(r_out * c, r_out * s, hz)));
        ib.push(m.add_vert(Vec3::new(r_in * c, r_in * s, -hz)));
        it.push(m.add_vert(Vec3::new(r_in * c, r_in * s, hz)));
    }
    let s_top = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, hz), Vec3::Z));
    let s_bot = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, -hz), -Vec3::Z));
    let (outer_sr, inner_sr) = if segs >= MIN_ANALYTIC_CURVED_SEGS {
        let so = m.add_surface(AnalyticSurface::cylinder(Vec3::ZERO, Vec3::Z, r_out));
        let si = m.add_surface(AnalyticSurface::cylinder(Vec3::ZERO, Vec3::Z, r_in));
        (Some(SurfaceRef::new(so, true)), Some(SurfaceRef::new(si, false)))
    } else {
        (None, None)
    };
    for i in 0..segs {
        let j = (i + 1) % segs;
        // Outer wall (outward normal)
        let fo = m.add_face(smallvec![ob[i], ob[j], ot[j], ot[i]], op_id, Some("side"));
        if let Some(sr) = outer_sr {
            m.faces[fo].surface = Some(sr);
        } else {
            let n = m.face_normal(fo);
            if n.len_sq() > 0.5 {
                let sid = m.add_surface(AnalyticSurface::plane(m.verts[ob[i]], n));
                m.faces[fo].surface = Some(SurfaceRef::new(sid, true));
            }
        }
        // Inner bore (inward normal toward Z axis)
        let fi = m.add_face(smallvec![ib[j], ib[i], it[i], it[j]], op_id, Some("bore"));
        if let Some(sr) = inner_sr {
            m.faces[fi].surface = Some(sr);
        } else {
            let n = m.face_normal(fi);
            if n.len_sq() > 0.5 {
                let sid = m.add_surface(AnalyticSurface::plane(m.verts[ib[j]], n));
                m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
            }
        }
        // Top annulus (+Z normal)
        let ft = m.add_face(smallvec![ot[i], ot[j], it[j], it[i]], op_id, Some("top"));
        m.faces[ft].surface = Some(SurfaceRef::new(s_top, true));
        // Bottom annulus (-Z normal)
        let fb = m.add_face(smallvec![ob[j], ob[i], ib[i], ib[j]], op_id, Some("bottom"));
        m.faces[fb].surface = Some(SurfaceRef::new(s_bot, true));
    }
    m.ensure_outward_winding();
    Ok(m)
}

/// Resample a closed 2D CCW polygon uniformly by perimeter arc-length to `n` vertices,
/// phase-aligned so vertex 0 sits closest to angle 0 (+X from centroid) to prevent loft twist.
fn resample_closed_2d(pts_raw: &[(f64, f64)], n: usize) -> Result<Vec<(f64, f64)>, String> {
    if pts_raw.len() < 3 {
        return Err("loft profile requires at least 3 2D points".into());
    }
    for &(x, y) in pts_raw {
        if !x.is_finite() || !y.is_finite() {
            return Err("loft profile contains non-finite coordinates".into());
        }
    }
    // Ensure CCW winding while keeping pts_raw[0] at index 0
    let mut area2 = 0.0;
    let m = pts_raw.len();
    for i in 0..m {
        let (x0, y0) = pts_raw[i];
        let (x1, y1) = pts_raw[(i + 1) % m];
        area2 += x0 * y1 - x1 * y0;
    }
    let pts: Vec<(f64, f64)> = if area2 < 0.0 {
        let mut rev: Vec<(f64, f64)> = pts_raw.iter().rev().copied().collect();
        rev.rotate_right(1);
        rev
    } else {
        pts_raw.to_vec()
    };
    let mut cum = Vec::with_capacity(m + 1);
    let mut total = 0.0f64;
    cum.push(total);
    for i in 0..m {
        let a = pts[i];
        let b = pts[(i + 1) % m];
        total += (b.0 - a.0).hypot(b.1 - a.1);
        cum.push(total);
    }
    if total < 1e-9 {
        return Err("loft profile has zero perimeter".into());
    }
    let mut sampled = Vec::with_capacity(n);
    let mut seg = 0usize;
    for k in 0..n {
        let target = total * (k as f64) / (n as f64);
        while seg + 1 < m && cum[seg + 1] < target {
            seg += 1;
        }
        let s0 = cum[seg];
        let s1 = cum[seg + 1];
        let t = if s1 - s0 > 1e-12 { (target - s0) / (s1 - s0) } else { 0.0 };
        let a = pts[seg];
        let b = pts[(seg + 1) % m];
        sampled.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
    }
    Ok(sampled)
}

/// Cyclically rotate `curr` to minimize centered squared correspondence distance to `prev`.
/// Translation-invariant and twist-free on arbitrary concave, C-shaped, or pleated profiles.
fn align_ring_to_prev(prev: &[(f64, f64)], curr: &mut [(f64, f64)]) {
    let n = prev.len();
    if n == 0 || curr.len() != n {
        return;
    }
    let inv_n = 1.0 / (n as f64);
    let (mut px, mut py) = (0.0, 0.0);
    let (mut cx, mut cy) = (0.0, 0.0);
    for i in 0..n {
        px += prev[i].0;
        py += prev[i].1;
        cx += curr[i].0;
        cy += curr[i].1;
    }
    px *= inv_n;
    py *= inv_n;
    cx *= inv_n;
    cy *= inv_n;

    let mut best_shift = 0usize;
    let mut best_cost = f64::INFINITY;
    for shift in 0..n {
        let mut cost = 0.0;
        for (i, &(prev_x, prev_y)) in prev.iter().enumerate().take(n) {
            let j = (i + shift) % n;
            let dx = (curr[j].0 - cx) - (prev_x - px);
            let dy = (curr[j].1 - cy) - (prev_y - py);
            cost += dx * dx + dy * dy;
            if cost >= best_cost {
                break;
            }
        }
        if cost < best_cost - 1e-12 {
            best_cost = cost;
            best_shift = shift;
        }
    }
    curr.rotate_left(best_shift);
}

/// Watertight loft interpolating arbitrary 2D cross-section polygons across elevations `(z, poly_2d)`.
pub fn make_loft(sections: &[(f64, Vec<(f64, f64)>)], segs: usize, op_id: u32) -> Result<PolyMesh, String> {
    make_loft_ext(sections, segs, 0.0, true, op_id)
}

/// Extended watertight loft supporting concave-safe cyclic ring alignment (`align`),
/// open-ended thin-walled hollow shells (`thickness > 0`), and adaptive C²/monotone-cubic
/// ring refinement within the default face budget.
pub fn make_loft_ext(
    sections: &[(f64, Vec<(f64, f64)>)],
    segs: usize,
    thickness: f64,
    align: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    make_loft_ext_with_budget(sections, segs, thickness, align, op_id, 200_000).map(|(m, _)| m)
}

/// Extended watertight loft with explicit `max_faces_per_part` budget cap, returning any
/// adaptive-budget warning string alongside the built `PolyMesh`.
pub fn make_loft_ext_with_budget(
    sections: &[(f64, Vec<(f64, f64)>)],
    segs: usize,
    thickness: f64,
    align: bool,
    op_id: u32,
    max_faces_per_part: usize,
) -> Result<(PolyMesh, Option<String>), String> {
    if sections.len() < 2 {
        return Err("loft requires at least 2 (z, profile) sections".into());
    }
    if !thickness.is_finite() || thickness < 0.0 {
        return Err(format!("loft thickness must be finite and >= 0 (got {thickness})"));
    }
    for (z, _) in sections {
        if !z.is_finite() {
            return Err("loft section z elevation must be finite".into());
        }
    }
    let segs = segs.clamp(8, 128);
    let mut ordered = sections.to_vec();
    ordered.sort_by(|a, b| a.0.total_cmp(&b.0));
    if let Some(pair) = ordered.windows(2).find(|pair| pair[0].0 == pair[1].0) {
        return Err(format!(
            "loft requires distinct section elevations (z={} is repeated)",
            pair[0].0
        ));
    }

    let mut rings_2d: Vec<(f64, Vec<(f64, f64)>)> = Vec::with_capacity(ordered.len());
    for (z, prof) in &ordered {
        let mut resampled = resample_closed_2d(prof, segs)?;
        if align {
            if let Some((_, prev)) = rings_2d.last() {
                align_ring_to_prev(prev, &mut resampled);
            }
        }
        rings_2d.push((*z, resampled));
    }

    let (refined, warning) = refine_loft_rings(&rings_2d, max_faces_per_part, thickness > 1e-9);
    rings_2d = refined;

    if thickness > 1e-9 {
        let n_rings = rings_2d.len();
        let outer_pts: Vec<Vec<Vec3>> = rings_2d
            .iter()
            .map(|(z, ring)| ring.iter().map(|&(x, y)| Vec3::new(x, y, *z)).collect())
            .collect();

        // Accumulate smooth outward vertex normals from all incident outer quads
        let mut normals = vec![vec![Vec3::ZERO; segs]; n_rings];
        for s in 0..(n_rings - 1) {
            for i in 0..segs {
                let j = (i + 1) % segs;
                let p00 = outer_pts[s][i];
                let p01 = outer_pts[s][j];
                let p11 = outer_pts[s + 1][j];
                let p10 = outer_pts[s + 1][i];
                let n_tri1 = (p01 - p00).cross(p11 - p00);
                let n_tri2 = (p11 - p00).cross(p10 - p00);
                let qn = n_tri1 + n_tri2;
                if qn.len_sq() > 1e-24 {
                    normals[s][i] += qn;
                    normals[s][j] += qn;
                    normals[s + 1][j] += qn;
                    normals[s + 1][i] += qn;
                }
            }
        }

        let mut m = PolyMesh::new();
        let mut outer_idx = Vec::with_capacity(n_rings);
        let mut inner_idx = Vec::with_capacity(n_rings);
        for s in 0..n_rings {
            let (mut cx, mut cy) = (0.0, 0.0);
            for p in &outer_pts[s] {
                cx += p.x;
                cy += p.y;
            }
            cx /= segs as f64;
            cy /= segs as f64;
            let mut o_ring = Vec::with_capacity(segs);
            let mut i_ring = Vec::with_capacity(segs);
            for i in 0..segs {
                let p = outer_pts[s][i];
                let mut n = normals[s][i];
                if n.len_sq() <= 1e-24 {
                    n = Vec3::new(p.x - cx, p.y - cy, 0.0);
                }
                let unit_n = if n.len_sq() > 1e-24 { n.normalized() } else { Vec3::X };
                o_ring.push(m.add_vert(p));
                i_ring.push(m.add_vert(p - unit_n * thickness));
            }
            outer_idx.push(o_ring);
            inner_idx.push(i_ring);
        }

        for s in 0..(n_rings - 1) {
            for i in 0..segs {
                let j = (i + 1) % segs;
                m.add_face(
                    smallvec![outer_idx[s][i], outer_idx[s][j], outer_idx[s + 1][j], outer_idx[s + 1][i]],
                    op_id,
                    Some("loft"),
                );
                m.add_face(
                    smallvec![inner_idx[s][i], inner_idx[s + 1][i], inner_idx[s + 1][j], inner_idx[s][j]],
                    op_id,
                    Some("inner"),
                );
            }
        }
        let last = n_rings - 1;
        for i in 0..segs {
            let j = (i + 1) % segs;
            m.add_face(
                smallvec![outer_idx[0][i], inner_idx[0][i], inner_idx[0][j], outer_idx[0][j]],
                op_id,
                Some("bottom"),
            );
            m.add_face(
                smallvec![outer_idx[last][i], outer_idx[last][j], inner_idx[last][j], inner_idx[last][i]],
                op_id,
                Some("top"),
            );
        }
        m.ensure_outward_winding();
        return Ok((m, warning));
    }

    let mut m = PolyMesh::new();
    let mut rings = Vec::with_capacity(rings_2d.len());
    for (z, resampled) in &rings_2d {
        let mut ring = Vec::with_capacity(segs);
        for &(x, y) in resampled {
            ring.push(m.add_vert(Vec3::new(x, y, *z)));
        }
        rings.push(ring);
    }
    for s in 0..(rings.len() - 1) {
        for i in 0..segs {
            let j = (i + 1) % segs;
            m.add_face(
                smallvec![rings[s][i], rings[s][j], rings[s + 1][j], rings[s + 1][i]],
                op_id,
                Some("loft"),
            );
        }
    }
    let bot_rev: smallvec::SmallVec<[usize; 4]> = rings[0].iter().rev().copied().collect();
    m.add_face(bot_rev, op_id, Some("bottom"));
    let top_f: smallvec::SmallVec<[usize; 4]> = rings
        .last()
        .expect("loft produces at least two rings")
        .iter()
        .copied()
        .collect();
    m.add_face(top_f, op_id, Some("top"));
    m.ensure_outward_winding();
    Ok((m, warning))
}

#[inline]
pub(super) fn catmull_rom_val(p0: f64, p1: f64, p2: f64, p3: f64, t: f64) -> f64 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

#[inline]
pub(super) fn catmull_rom_vec3(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f64) -> Vec3 {
    Vec3::new(
        catmull_rom_val(p0.x, p1.x, p2.x, p3.x, t),
        catmull_rom_val(p0.y, p1.y, p2.y, p3.y, t),
        catmull_rom_val(p0.z, p1.z, p2.z, p3.z, t),
    )
}

/// C1-continuous smooth loft using cubic Catmull-Rom spline interpolation along the elevation axis.
/// Each span between consecutive `(z, profile)` sections is subdivided into `v_segs` smooth rings.
pub fn make_loft_smooth(
    sections: &[(f64, Vec<(f64, f64)>)],
    segs: usize,
    v_segs: usize,
    thickness: f64,
    align: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if sections.len() < 3 || v_segs <= 1 {
        return make_loft_ext(sections, segs, thickness, align, op_id);
    }
    let segs_c = segs.clamp(8, 128);
    let sub = v_segs.clamp(2, 16);
    let mut ordered = sections.to_vec();
    ordered.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut base_rings: Vec<(f64, Vec<(f64, f64)>)> = Vec::with_capacity(ordered.len());
    for (z, prof) in &ordered {
        let mut resampled = resample_closed_2d(prof, segs_c)?;
        if align {
            if let Some((_, prev)) = base_rings.last() {
                align_ring_to_prev(prev, &mut resampled);
            }
        }
        base_rings.push((*z, resampled));
    }

    let n_sec = base_rings.len();
    let mut smooth_sections: Vec<(f64, Vec<(f64, f64)>)> =
        Vec::with_capacity((n_sec - 1) * sub + 1);
    for s in 0..(n_sec - 1) {
        let i0 = s.saturating_sub(1);
        let i1 = s;
        let i2 = s + 1;
        let i3 = (s + 2).min(n_sec - 1);
        let z0 = base_rings[i0].0;
        let z1 = base_rings[i1].0;
        let z2 = base_rings[i2].0;
        let z3 = base_rings[i3].0;
        let step_end = if s + 1 == n_sec - 1 { sub + 1 } else { sub };
        for k in 0..step_end {
            let t = k as f64 / sub as f64;
            // Monotonic linear z keeps elevation ordering strictly increasing while x,y follow cubic Catmull-Rom
            let z = z1 + (z2 - z1) * t;
            let _ = (z0, z3);
            let mut ring = Vec::with_capacity(segs_c);
            for j in 0..segs_c {
                let p0 = base_rings[i0].1[j];
                let p1 = base_rings[i1].1[j];
                let p2 = base_rings[i2].1[j];
                let p3 = base_rings[i3].1[j];
                let x = catmull_rom_val(p0.0, p1.0, p2.0, p3.0, t);
                let y = catmull_rom_val(p0.1, p1.1, p2.1, p3.1, t);
                ring.push((x, y));
            }
            smooth_sections.push((z, ring));
        }
    }
    make_loft_ext(&smooth_sections, segs_c, thickness, false, op_id)
}

