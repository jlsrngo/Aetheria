//! Pure-Rust Mesh Modifiers:
//! - True normal-offset `solidify_mesh` (angle-weighted vertex pseudonormals + miter clamping)
//! - Non-linear deformers: `deform_simple` (bend, twist, taper), `deform_curve`, `deform_lattice`
//!   with automatic edge pre-subdivision so coarse primitives deform smoothly!

use crate::analytic::SurfaceRef;
use crate::math::Vec3;
use crate::mesh::{edge_key, PolyMesh};
use smallvec::{smallvec, SmallVec};
use std::collections::HashMap;

/// Subdivide edges longer than `max_edge_len` via midpoint triangle splitting (preserving watertightness).
pub fn subdivide_for_deform(mesh: &PolyMesh, axis: char, steps: usize, op_id: u32) -> PolyMesh {
    let steps = steps.clamp(1, 24);
    let bb = mesh.aabb();
    let sz = bb.size();
    let axis_len = match axis {
        'x' | 'X' => sz.x,
        'y' | 'Y' => sz.y,
        _ => sz.z,
    };
    let target_len = (axis_len / (steps as f64)).max(1e-4);

    // Triangulate first so midpoint splits never create T-junctions across shared edges
    let mut cur = PolyMesh::new();
    cur.verts = mesh.verts.clone();
    cur.materials = mesh.materials.clone();
    cur.smooth_angle_deg = mesh.smooth_angle_deg;
    cur.weighted_normals = mesh.weighted_normals;
    cur.pivot = mesh.pivot;
    for (fi, f) in mesh.faces.iter().enumerate() {
        for tri in mesh.triangulate_face(fi) {
            let nf = cur.add_face(SmallVec::from_slice(&tri), op_id, None);
            cur.faces[nf].mat_id = f.mat_id;
            cur.faces[nf].tags = f.tags.clone();
        }
    }

    // Up to 4 uniform midpoint-refinement passes until longest edge <= target_len (capped at 40k tris)
    for _pass in 0..4 {
        let mut max_e = 0.0f64;
        for f in &cur.faces {
            if f.verts.len() != 3 { continue; }
            for &(a, b) in &[(f.verts[0], f.verts[1]), (f.verts[1], f.verts[2]), (f.verts[2], f.verts[0])] {
                max_e = max_e.max((cur.verts[a] - cur.verts[b]).len());
            }
        }
        if max_e <= target_len * 1.15 || cur.faces.len() * 4 > 40_000 {
            break;
        }
        let mut next = PolyMesh::new();
        next.verts = cur.verts.clone();
        next.materials = cur.materials.clone();
        next.smooth_angle_deg = cur.smooth_angle_deg;
        next.weighted_normals = cur.weighted_normals;
        next.pivot = cur.pivot;
        let mut mid_cache: HashMap<(usize, usize), usize> = HashMap::with_capacity(cur.faces.len() * 2);
        let mut get_mid = |a: usize, b: usize, verts: &mut Vec<Vec3>| -> usize {
            let k = edge_key(a, b);
            *mid_cache.entry(k).or_insert_with(|| {
                let p = (verts[a] + verts[b]) * 0.5;
                let id = verts.len();
                verts.push(p);
                id
            })
        };
        for f in &cur.faces {
            if f.verts.len() != 3 { continue; }
            let (a, b, c) = (f.verts[0], f.verts[1], f.verts[2]);
            let ab = get_mid(a, b, &mut next.verts);
            let bc = get_mid(b, c, &mut next.verts);
            let ca = get_mid(c, a, &mut next.verts);
            for t in [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]] {
                let nf = next.add_face(SmallVec::from_slice(&t), op_id, None);
                next.faces[nf].mat_id = f.mat_id;
                next.faces[nf].tags = f.tags.clone();
            }
        }
        cur = next;
    }
    cur
}

/// True normal-offset Solidify modifier (angle-weighted vertex pseudonormals + miter clamping).
/// Works cleanly on concave L-shapes, curved vaults, and open shells without AABB distortion!
/// When `open_top == true` on a closed solid, removes top faces (`normal.z > 0.85` at `z_max`) first,
/// then offsets the remaining shell along exact vertex pseudonormals and bridges the rim cleanly.
pub fn solidify_mesh(
    mesh: &PolyMesh,
    thickness: f64,
    offset: f64,
    open_top: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if thickness.abs() < 1e-9 {
        return Err("solidify thickness must be non-zero".into());
    }
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("solidify: empty mesh".into());
    }

    let bb = mesh.aabb();
    let z_tol = (1e-4 * bb.size().z).max(1e-9);
    let mut keep_faces: Vec<usize> = Vec::with_capacity(mesh.faces.len());
    let mut skipped_top = 0usize;
    for (fi, f) in mesh.faces.iter().enumerate() {
        if open_top {
            let n = mesh.face_normal(fi);
            let z_avg = f.verts.iter().map(|&vi| mesh.verts[vi].z).sum::<f64>() / (f.verts.len().max(1) as f64);
            let all_at_top = f.verts.iter().all(|&vi| (mesh.verts[vi].z - bb.max.z).abs() < z_tol);
            if (n.z > 0.85 && (z_avg - bb.max.z).abs() < z_tol) || (n.len_sq() < 1e-12 && all_at_top) {
                skipped_top += 1;
                continue;
            }
        }
        keep_faces.push(fi);
    }
    if open_top && skipped_top == 0 {
        return Err("open_top=true found no flat top face to open (cut a flat top first or pass open_top=false)".into());
    }
    if keep_faces.is_empty() {
        return Err("solidify: no faces left after removing top".into());
    }

    // Compute angle-weighted vertex pseudonormals & even-thickness miter scale factor
    let nv = mesh.verts.len();
    let mut v_norm = vec![Vec3::ZERO; nv];
    let mut v_face_normals: Vec<Vec<Vec3>> = vec![Vec::new(); nv];

    for &fi in &keep_faces {
        let f = &mesh.faces[fi];
        let fnrm = mesh.face_normal(fi);
        if fnrm.len_sq() < 1e-12 { continue; }
        let k = f.verts.len();
        for ci in 0..k {
            let vi = f.verts[ci];
            let p = mesh.verts[vi];
            let prev = mesh.verts[f.verts[(ci + k - 1) % k]];
            let next = mesh.verts[f.verts[(ci + 1) % k]];
            let e1 = (prev - p).normalized();
            let e2 = (next - p).normalized();
            let ang = e1.dot(e2).clamp(-1.0, 1.0).acos().max(1e-4);
            v_norm[vi] += fnrm * ang;
            v_face_normals[vi].push(fnrm);
        }
    }

    // Even-thickness offset: d_v = thickness / mean(dot(n_v, n_f)), miter-clamped to [1.0, 2.2]
    let mut v_disp = vec![Vec3::ZERO; nv];
    for vi in 0..nv {
        let n = v_norm[vi].normalized();
        if n.len_sq() < 1e-12 {
            continue;
        }
        let mut min_dot = 1.0f64;
        for &fnrm in &v_face_normals[vi] {
            let d = n.dot(fnrm);
            if d > 0.1 {
                min_dot = min_dot.min(d);
            }
        }
        let miter = (1.0 / min_dot.max(0.45)).clamp(1.0, 2.2);
        v_disp[vi] = n * (thickness * miter);
    }

    // offset in [-1.0, +1.0]: -1.0 = inward only, 0.0 = centered, +1.0 = outward only
    let off = offset.clamp(-1.0, 1.0);
    let outer_fac = (off + 1.0) * 0.5;
    let inner_fac = (off - 1.0) * 0.5;

    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    out.pivot = mesh.pivot;

    // Precompute exact offset analytic surfaces for outer (`outer_fac`) and inner (`inner_fac`) shells.
    let mut outer_surf_map: Vec<Option<u32>> = vec![None; mesh.surfaces.len()];
    let mut inner_surf_map: Vec<Option<u32>> = vec![None; mesh.surfaces.len()];
    let mut outer_surf_neg_map: Vec<Option<u32>> = vec![None; mesh.surfaces.len()];
    let mut inner_surf_neg_map: Vec<Option<u32>> = vec![None; mesh.surfaces.len()];
    if !mesh.surfaces.is_empty() {
        for (idx, s) in mesh.surfaces.iter().enumerate() {
            if let Some(os) = s.offset(thickness * outer_fac) {
                outer_surf_map[idx] = Some(out.add_surface(os));
            }
            if let Some(is) = s.offset(thickness * inner_fac) {
                inner_surf_map[idx] = Some(out.add_surface(is));
            }
            if let Some(os_n) = s.offset(-thickness * outer_fac) {
                outer_surf_neg_map[idx] = Some(out.add_surface(os_n));
            }
            if let Some(is_n) = s.offset(-thickness * inner_fac) {
                inner_surf_neg_map[idx] = Some(out.add_surface(is_n));
            }
        }
    }

    let mut outer_map: Vec<Option<usize>> = vec![None; nv];
    let mut inner_map: Vec<Option<usize>> = vec![None; nv];

    for &fi in &keep_faces {
        for &vi in &mesh.faces[fi].verts {
            if outer_map[vi].is_none() {
                let p_out = mesh.verts[vi] + v_disp[vi] * outer_fac;
                let p_in = mesh.verts[vi] + v_disp[vi] * inner_fac;
                outer_map[vi] = Some(out.add_vert(p_out));
                inner_map[vi] = Some(out.add_vert(p_in));
            }
        }
    }

    // Track directed boundary edges of the kept face set so we bridge the rim deterministically
    let mut dir_count: std::collections::BTreeMap<(usize, usize), usize> =
        std::collections::BTreeMap::new();
    let mut has_pinched_face = false;
    for &fi in &keep_faces {
        let f = &mesh.faces[fi];
        let k = f.verts.len();
        // Outer shell face (original winding)
        let mut ov: SmallVec<[usize; 4]> = SmallVec::with_capacity(k);
        let mut iv: SmallVec<[usize; 4]> = SmallVec::with_capacity(k);
        for &vi in &f.verts {
            ov.push(outer_map[vi].expect("kept-face vertex mapped to outer shell"));
            iv.push(inner_map[vi].expect("kept-face vertex mapped to inner shell"));
        }
        let ofi = out.add_face(ov, op_id, Some("outer"));
        out.faces[ofi].mat_id = f.mat_id;
        for t in &f.tags { out.faces[ofi].add_tag(t.clone()); }
        if let Some(sr) = f.surface {
            let oid = if sr.same_sense {
                outer_surf_map.get(sr.id as usize).copied().flatten()
            } else {
                outer_surf_neg_map.get(sr.id as usize).copied().flatten()
            };
            if let Some(id) = oid {
                out.faces[ofi].surface = Some(SurfaceRef::new(id, sr.same_sense));
            }
        }

        // Inner shell face (reversed winding)
        iv.reverse();
        let ifi = out.add_face(iv, op_id, Some("cavity"));
        out.faces[ifi].mat_id = f.mat_id;
        if let Some(sr) = f.surface {
            let iid = if sr.same_sense {
                inner_surf_map.get(sr.id as usize).copied().flatten()
            } else {
                inner_surf_neg_map.get(sr.id as usize).copied().flatten()
            };
            if let Some(id) = iid {
                out.faces[ifi].surface = Some(SurfaceRef::new(id, !sr.same_sense));
            }
        }

        // Guard against excessive thickness folding/inverting outer or inner offset faces
        let orig_n = mesh.face_normal(fi);
        if orig_n.len_sq() > 1e-12 {
            let out_n = out.face_normal(ofi);
            let in_n = out.face_normal(ifi);
            if out_n.dot(orig_n) <= 1e-4 {
                return Err(format!(
                    "solidify thickness ({thickness}) inverts outer offset faces / self-intersects; reduce thickness"
                ));
            }
            if in_n.len_sq() < 1e-12 {
                has_pinched_face = true;
            } else if (-in_n).dot(orig_n) <= 1e-4 {
                // On densely sampled solids with flat Z caps (e.g. smooth lofts/revolves where
                // vertical ring spacing <= wall thickness), 1-to-1 vertex-miter offset pushes the
                // bottom/top cap rim past the adjacent side ring even though the surface curvature
                // easily accommodates `thickness`. Fall back to offsetting the side walls with
                // side-only normals and trimming/capping the inner cavity at the exact offset Z plane(s).
                if thickness > 0.0 && inner_fac < -1e-9 {
                    if let Some(trimmed) = solidify_trimmed_z_caps(
                        mesh,
                        &keep_faces,
                        &v_disp,
                        thickness,
                        outer_fac,
                        inner_fac,
                        open_top,
                        op_id,
                    ) {
                        return Ok(trimmed);
                    }
                }
                return Err(format!(
                    "solidify thickness ({thickness}) inverts offset faces / self-intersects; reduce thickness"
                ));
            }
        }

        for ci in 0..k {
            let a = f.verts[ci];
            let b = f.verts[(ci + 1) % k];
            *dir_count.entry((a, b)).or_insert(0) += 1;
        }
    }

    // Bridge every naked boundary half-edge (a -> b where (b -> a) is absent) with a rim quad
    for (&(a, b), &cnt) in &dir_count {
        if cnt == 1 && !dir_count.contains_key(&(b, a)) {
            let oa = outer_map[a].expect("boundary vertex mapped to outer shell");
            let ob = outer_map[b].expect("boundary vertex mapped to outer shell");
            let ib = inner_map[b].expect("boundary vertex mapped to inner shell");
            let ia = inner_map[a].expect("boundary vertex mapped to inner shell");
            // Outer face uses (oa -> ob), inner reversed face uses (ib -> ia), so rim uses (ob -> oa -> ia -> ib)
            out.add_face(smallvec![ob, oa, ia, ib], op_id, Some("rim"));
        }
    }

    if has_pinched_face {
        let tol = (bb.size().len() * 1e-7).clamp(1e-9, 1e-6);
        out.weld_and_clean(tol);
    }

    out.ensure_outward_winding();
    if out.faces.len() <= 8_000 && crate::boolean::has_self_intersections(&out) {
        return Err(format!(
            "solidify thickness ({thickness}) produces a self-intersecting shell; reduce thickness"
        ));
    }
    Ok(out)
}

/// Check whether two 2D segments `(a, b)` and `(c, d)` properly cross.
#[inline]
fn segs_intersect_2d(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> bool {
    let orient = |p: (f64, f64), q: (f64, f64), r: (f64, f64)| -> f64 {
        (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)
    };
    let o1 = orient(a, b, c);
    let o2 = orient(a, b, d);
    let o3 = orient(c, d, a);
    let o4 = orient(c, d, b);
    (o1 * o2 < 0.0) && (o3 * o4 < 0.0)
}

/// Returns `true` if a closed 2D polygon loop has any non-adjacent self-intersecting edges.
fn loop_self_intersects_2d(pts: &[(f64, f64)]) -> bool {
    let n = pts.len();
    if n < 4 {
        return false;
    }
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        for j in (i + 2)..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let c = pts[j];
            let d = pts[(j + 1) % n];
            if segs_intersect_2d(a, b, c, d) {
                return true;
            }
        }
    }
    false
}

/// Clip an open triangle mesh (with original face normals) against half-space `dir · p <= d_plane`
/// (with `dir = ±Z`), cap the resulting open loop(s) on `z = z_plane` with outward normal `+dir`,
/// and preserve the vertex-index map for untouched vertices (e.g. open-top rim vertices).
fn clip_and_cap_wall_z(
    wall: &PolyMesh,
    orig_normals: &[Vec3],
    orig_to_wall: &mut [Option<usize>],
    z_plane: f64,
    keep_above: bool,
    cap_mat_id: u16,
    op_id: u32,
) -> Option<(PolyMesh, Vec<Vec3>)> {
    let bb = wall.aabb();
    if !bb.is_valid() {
        return None;
    }
    let eps = (1e-6 * bb.size().len()).max(1e-10);
    let dir = if keep_above { -Vec3::Z } else { Vec3::Z };
    let sd: Vec<f64> = wall
        .verts
        .iter()
        .map(|v| if keep_above { z_plane - v.z } else { v.z - z_plane })
        .collect();

    let mut out = PolyMesh::new();
    out.materials = wall.materials.clone();
    let mut out_normals: Vec<Vec3> = Vec::with_capacity(wall.faces.len());
    let mut vert_map: Vec<Option<usize>> = vec![None; wall.verts.len()];
    let mut edge_cut: std::collections::BTreeMap<(usize, usize), usize> = std::collections::BTreeMap::new();

    let get_kept_v = |vi: usize, vert_map: &mut [Option<usize>], out: &mut PolyMesh| -> usize {
        if let Some(id) = vert_map[vi] {
            return id;
        }
        let mut p = wall.verts[vi];
        if sd[vi].abs() <= eps {
            p.z = z_plane;
        }
        let id = out.add_vert(p);
        vert_map[vi] = Some(id);
        id
    };
    let get_cut_v = |u: usize,
                     v: usize,
                     edge_cut: &mut std::collections::BTreeMap<(usize, usize), usize>,
                     vert_map: &mut [Option<usize>],
                     out: &mut PolyMesh| -> usize {
        if sd[u].abs() <= eps {
            return get_kept_v(u, vert_map, out);
        }
        if sd[v].abs() <= eps {
            return get_kept_v(v, vert_map, out);
        }
        let key = edge_key(u, v);
        if let Some(&id) = edge_cut.get(&key) {
            return id;
        }
        let (a, b) = if u < v { (u, v) } else { (v, u) };
        let t = (sd[a] / (sd[a] - sd[b])).clamp(0.0, 1.0);
        let mut p = wall.verts[a].lerp(wall.verts[b], t);
        p.z = z_plane;
        let id = out.add_vert(p);
        edge_cut.insert(key, id);
        id
    };

    for (fi, f) in wall.faces.iter().enumerate() {
        if f.verts.len() != 3 {
            continue;
        }
        let tri = [f.verts[0], f.verts[1], f.verts[2]];
        let orig_n = orig_normals[fi];
        let mat_id = f.mat_id;
        let emit = |out: &mut PolyMesh, out_normals: &mut Vec<Vec3>, a: usize, b: usize, c: usize| -> bool {
            if a == b || b == c || c == a {
                return true;
            }
            let n = (out.verts[b] - out.verts[a]).cross(out.verts[c] - out.verts[a]);
            let nl = n.len();
            if nl > 1e-14 && orig_n.len_sq() > 1e-12 && (n / nl).dot(orig_n) <= 1e-4 {
                return false;
            }
            let id = out.add_face(smallvec![a, b, c], op_id, None);
            out.faces[id].mat_id = mat_id;
            out_normals.push(orig_n);
            true
        };

        let kept = [sd[tri[0]] <= eps, sd[tri[1]] <= eps, sd[tri[2]] <= eps];
        let n_kept = kept.iter().filter(|&&k| k).count();
        match n_kept {
            0 => {}
            3 => {
                if sd[tri[0]] < -eps || sd[tri[1]] < -eps || sd[tri[2]] < -eps {
                    let a = get_kept_v(tri[0], &mut vert_map, &mut out);
                    let b = get_kept_v(tri[1], &mut vert_map, &mut out);
                    let c = get_kept_v(tri[2], &mut vert_map, &mut out);
                    if !emit(&mut out, &mut out_normals, a, b, c) {
                        return None;
                    }
                }
            }
            1 => {
                let k = if kept[0] { 0 } else if kept[1] { 1 } else { 2 };
                let a_orig = tri[k];
                let b_orig = tri[(k + 1) % 3];
                let c_orig = tri[(k + 2) % 3];
                if sd[a_orig] < -eps {
                    let a = get_kept_v(a_orig, &mut vert_map, &mut out);
                    let p_ab = get_cut_v(a_orig, b_orig, &mut edge_cut, &mut vert_map, &mut out);
                    let p_ac = get_cut_v(a_orig, c_orig, &mut edge_cut, &mut vert_map, &mut out);
                    if !emit(&mut out, &mut out_normals, a, p_ab, p_ac) {
                        return None;
                    }
                }
            }
            2 => {
                let c_pos = if !kept[0] { 0 } else if !kept[1] { 1 } else { 2 };
                let a_orig = tri[(c_pos + 1) % 3];
                let b_orig = tri[(c_pos + 2) % 3];
                let c_orig = tri[c_pos];
                if sd[a_orig].abs() <= eps && sd[b_orig].abs() <= eps {
                    continue;
                }
                let a = get_kept_v(a_orig, &mut vert_map, &mut out);
                let b = get_kept_v(b_orig, &mut vert_map, &mut out);
                let p_bc = get_cut_v(b_orig, c_orig, &mut edge_cut, &mut vert_map, &mut out);
                let p_ac = get_cut_v(a_orig, c_orig, &mut edge_cut, &mut vert_map, &mut out);
                if !emit(&mut out, &mut out_normals, a, b, p_bc) {
                    return None;
                }
                if !emit(&mut out, &mut out_normals, a, p_bc, p_ac) {
                    return None;
                }
            }
            _ => unreachable!(),
        }
    }

    if out.faces.is_empty() {
        return None;
    }

    for slot in orig_to_wall.iter_mut() {
        *slot = slot.and_then(|old_vi| vert_map[old_vi]);
    }

    let plane_tol = (2.0 * eps).max(1e-9);
    let mut directed: std::collections::BTreeMap<(usize, usize), usize> = std::collections::BTreeMap::new();
    for f in &out.faces {
        let n = f.verts.len();
        for i in 0..n {
            let u = f.verts[i];
            let v = f.verts[(i + 1) % n];
            *directed.entry((u, v)).or_insert(0) += 1;
        }
    }
    let mut next_map: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
    let mut boundary_count = 0usize;
    for (&(u, v), &cnt) in &directed {
        let rev_cnt = directed.get(&(v, u)).copied().unwrap_or(0);
        if cnt > rev_cnt
            && (out.verts[u].z - z_plane).abs() <= plane_tol
            && (out.verts[v].z - z_plane).abs() <= plane_tol
        {
            if cnt - rev_cnt != 1 {
                return None;
            }
            next_map.entry(v).or_default().push(u);
            boundary_count += 1;
        }
    }
    if boundary_count < 3 {
        return None;
    }

    let bu = Vec3::X;
    let bv = dir.cross(bu);
    let proj2d = |vi: usize| -> (f64, f64) { (out.verts[vi].dot(bu), out.verts[vi].dot(bv)) };

    let mut loops: Vec<Vec<usize>> = Vec::new();
    while let Some((&start, nexts)) = next_map.iter().find(|(_, vs)| !vs.is_empty()) {
        let first_next = nexts[0];
        let mut loop_v = vec![start];
        if let Some(vs) = next_map.get_mut(&start) {
            vs.remove(0);
        }
        let mut prev = start;
        let mut cur = first_next;
        let mut guard = boundary_count + 2;
        while cur != start && guard > 0 {
            guard -= 1;
            loop_v.push(cur);
            let cands = next_map.get_mut(&cur)?;
            if cands.is_empty() {
                return None;
            }
            let pick = if cands.len() == 1 {
                0
            } else {
                let p_prev = proj2d(prev);
                let p_cur = proj2d(cur);
                let in_ang = (p_prev.1 - p_cur.1).atan2(p_prev.0 - p_cur.0);
                let mut best_i = 0usize;
                let mut best_ang = f64::INFINITY;
                for (ci, &nv) in cands.iter().enumerate() {
                    let pn = proj2d(nv);
                    let ang = (pn.1 - p_cur.1).atan2(pn.0 - p_cur.0);
                    let mut diff = ang - in_ang;
                    while diff <= 0.0 {
                        diff += std::f64::consts::TAU;
                    }
                    if diff < best_ang {
                        best_ang = diff;
                        best_i = ci;
                    }
                }
                best_i
            };
            let nxt = cands.remove(pick);
            prev = cur;
            cur = nxt;
        }
        if cur != start || loop_v.len() < 3 {
            return None;
        }
        loops.push(loop_v);
    }

    type OuterLoop2d = (Vec<(f64, f64)>, Vec<usize>, f64);
    let mut outers: Vec<OuterLoop2d> = Vec::new();
    let mut holes: Vec<crate::curves::HoleLoop2d> = Vec::new();
    for lv in loops {
        let pts: Vec<(f64, f64)> = lv.iter().map(|&vi| proj2d(vi)).collect();
        if loop_self_intersects_2d(&pts) {
            return None;
        }
        let area = crate::curves::poly_area_2d(&pts);
        if area > 1e-12 {
            outers.push((pts, lv, area));
        } else if area < -1e-12 {
            holes.push((pts, lv));
        }
    }
    if outers.is_empty() {
        return None;
    }

    let mut assigned_holes: Vec<Vec<crate::curves::HoleLoop2d>> = vec![Vec::new(); outers.len()];
    for (h_pts, h_idx) in holes {
        let probe = h_pts[0];
        let mut best_outer: Option<(usize, f64)> = None;
        for (oi, (o_pts, _, o_area)) in outers.iter().enumerate() {
            if crate::curves::pt_in_poly_2d(probe, o_pts)
                && best_outer.is_none_or(|(_, ba)| *o_area < ba)
            {
                best_outer = Some((oi, *o_area));
            }
        }
        let oi = best_outer?.0;
        assigned_holes[oi].push((h_pts, h_idx));
    }

    for ((o_pts, o_idx, _), o_holes) in outers.into_iter().zip(assigned_holes) {
        let cap_tris = crate::curves::triangulate_polygon_with_holes_2d(&o_pts, &o_idx, &o_holes);
        if cap_tris.is_empty() {
            return None;
        }
        for [a, b, c] in cap_tris {
            let fi = out.add_face(smallvec![a, b, c], op_id, None);
            out.faces[fi].mat_id = cap_mat_id;
            out_normals.push(dir);
        }
    }

    Some((out, out_normals))
}

/// Planar-trimmed cavity fallback for `solidify_mesh` on solids with flat Z bottom/top caps
/// meeting densely spaced side rings (where 1-to-1 vertex-miter offset folds the cap rim past
/// the adjacent side ring). Offsets side faces along side-only pseudonormals and trims/caps the
/// inner cavity at exact offset Z planes (`z_min + inward` / `z_max - inward`).
#[expect(
    clippy::too_many_arguments,
    reason = "internal solidify cap-trimming helper taking precomputed shell offsets"
)]
fn solidify_trimmed_z_caps(
    mesh: &PolyMesh,
    keep_faces: &[usize],
    outer_v_disp: &[Vec3],
    thickness: f64,
    outer_fac: f64,
    inner_fac: f64,
    open_top: bool,
    op_id: u32,
) -> Option<PolyMesh> {
    let bb = mesh.aabb();
    let z_tol = (1e-4 * bb.size().z).max(1e-9);
    let inward = thickness * (-inner_fac);
    if inward <= 1e-12 || inward >= bb.size().z - 2.0 * z_tol {
        return None;
    }

    let mut bot_faces: Vec<usize> = Vec::new();
    let mut top_faces: Vec<usize> = Vec::new();
    let mut side_faces: Vec<usize> = Vec::with_capacity(keep_faces.len());
    for &fi in keep_faces {
        let f = &mesh.faces[fi];
        let n = mesh.face_normal(fi);
        let z_avg = f.verts.iter().map(|&vi| mesh.verts[vi].z).sum::<f64>() / (f.verts.len().max(1) as f64);
        let all_bot = f.verts.iter().all(|&vi| (mesh.verts[vi].z - bb.min.z).abs() < z_tol);
        let all_top = f.verts.iter().all(|&vi| (mesh.verts[vi].z - bb.max.z).abs() < z_tol);
        if (n.z < -0.85 && (z_avg - bb.min.z).abs() < z_tol) || (n.len_sq() < 1e-12 && all_bot) {
            bot_faces.push(fi);
        } else if !open_top
            && ((n.z > 0.85 && (z_avg - bb.max.z).abs() < z_tol) || (n.len_sq() < 1e-12 && all_top))
        {
            top_faces.push(fi);
        } else {
            side_faces.push(fi);
        }
    }
    if side_faces.is_empty() || (bot_faces.is_empty() && top_faces.is_empty()) {
        return None;
    }

    let z_floor = if !bot_faces.is_empty() { Some(bb.min.z + inward) } else { None };
    let z_ceil = if !top_faces.is_empty() { Some(bb.max.z - inward) } else { None };
    if let (Some(zf), Some(zc)) = (z_floor, z_ceil) {
        if zf >= zc - 2.0 * z_tol {
            return None;
        }
    }

    let nv = mesh.verts.len();
    let mut v_norm = vec![Vec3::ZERO; nv];
    let mut v_face_normals: Vec<Vec<Vec3>> = vec![Vec::new(); nv];
    for &fi in &side_faces {
        let f = &mesh.faces[fi];
        let fnrm = mesh.face_normal(fi);
        if fnrm.len_sq() < 1e-12 {
            continue;
        }
        let k = f.verts.len();
        for ci in 0..k {
            let vi = f.verts[ci];
            let p = mesh.verts[vi];
            let prev = mesh.verts[f.verts[(ci + k - 1) % k]];
            let next = mesh.verts[f.verts[(ci + 1) % k]];
            let e1 = (prev - p).normalized();
            let e2 = (next - p).normalized();
            let ang = e1.dot(e2).clamp(-1.0, 1.0).acos().max(1e-4);
            v_norm[vi] += fnrm * ang;
            v_face_normals[vi].push(fnrm);
        }
    }
    let mut v_disp_side = vec![Vec3::ZERO; nv];
    for vi in 0..nv {
        let n = v_norm[vi].normalized();
        if n.len_sq() < 1e-12 {
            continue;
        }
        let mut min_dot = 1.0f64;
        for &fnrm in &v_face_normals[vi] {
            let d = n.dot(fnrm);
            if d > 0.1 {
                min_dot = min_dot.min(d);
            }
        }
        let miter = (1.0 / min_dot.max(0.45)).clamp(1.0, 2.2);
        v_disp_side[vi] = n * (thickness * miter);
    }

    let mut wall = PolyMesh::new();
    wall.materials = mesh.materials.clone();
    let mut orig_to_wall: Vec<Option<usize>> = vec![None; nv];
    let mut wall_orig_normals: Vec<Vec3> = Vec::with_capacity(side_faces.len() * 2);
    for &fi in &side_faces {
        let f = &mesh.faces[fi];
        let mat_id = f.mat_id;
        for [a, b, c] in mesh.triangulate_face(fi) {
            let orig_n = (mesh.verts[b] - mesh.verts[a])
                .cross(mesh.verts[c] - mesh.verts[a])
                .normalized();
            let mut tv = [0usize; 3];
            for (slot, &vi) in [a, b, c].iter().enumerate() {
                tv[slot] = match orig_to_wall[vi] {
                    Some(id) => id,
                    None => {
                        let p_in = mesh.verts[vi] + v_disp_side[vi] * inner_fac;
                        let id = wall.add_vert(p_in);
                        orig_to_wall[vi] = Some(id);
                        id
                    }
                };
            }
            let nfi = wall.add_face(smallvec![tv[0], tv[1], tv[2]], op_id, None);
            wall.faces[nfi].mat_id = mat_id;
            wall_orig_normals.push(orig_n);
        }
    }

    if let Some(zf) = z_floor {
        let bot_mat = mesh.faces[bot_faces[0]].mat_id;
        let (clipped, normals) =
            clip_and_cap_wall_z(&wall, &wall_orig_normals, &mut orig_to_wall, zf, true, bot_mat, op_id)?;
        wall = clipped;
        wall_orig_normals = normals;
    }
    if let Some(zc) = z_ceil {
        let top_mat = mesh.faces[top_faces[0]].mat_id;
        let (clipped, normals) =
            clip_and_cap_wall_z(&wall, &wall_orig_normals, &mut orig_to_wall, zc, false, top_mat, op_id)?;
        wall = clipped;
        let _ = normals;
    }

    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;

    let mut outer_map: Vec<Option<usize>> = vec![None; nv];
    let mut dir_count: std::collections::BTreeMap<(usize, usize), usize> = std::collections::BTreeMap::new();
    for &fi in keep_faces {
        let f = &mesh.faces[fi];
        let k = f.verts.len();
        let mut ov: SmallVec<[usize; 4]> = SmallVec::with_capacity(k);
        for &vi in &f.verts {
            let oid = match outer_map[vi] {
                Some(id) => id,
                None => {
                    let p_out = mesh.verts[vi] + outer_v_disp[vi] * outer_fac;
                    let id = out.add_vert(p_out);
                    outer_map[vi] = Some(id);
                    id
                }
            };
            ov.push(oid);
        }
        let ofi = out.add_face(ov, op_id, Some("outer"));
        out.faces[ofi].mat_id = f.mat_id;
        for t in &f.tags {
            out.faces[ofi].add_tag(t.clone());
        }
        let orig_n = mesh.face_normal(fi);
        if orig_n.len_sq() > 1e-12 && out.face_normal(ofi).dot(orig_n) <= 1e-4 {
            return None;
        }
        for ci in 0..k {
            let a = f.verts[ci];
            let b = f.verts[(ci + 1) % k];
            *dir_count.entry((a, b)).or_insert(0) += 1;
        }
    }

    let inner_base = out.verts.len();
    for &v in &wall.verts {
        out.add_vert(v);
    }
    for f in &wall.faces {
        let mut iv: SmallVec<[usize; 4]> = f.verts.iter().map(|&vi| inner_base + vi).collect();
        iv.reverse();
        let ifi = out.add_face(iv, op_id, Some("cavity"));
        out.faces[ifi].mat_id = f.mat_id;
    }

    for (&(a, b), &cnt) in &dir_count {
        if cnt == 1 && !dir_count.contains_key(&(b, a)) {
            let oa = outer_map[a]?;
            let ob = outer_map[b]?;
            let ia = inner_base + orig_to_wall[a]?;
            let ib = inner_base + orig_to_wall[b]?;
            out.add_face(smallvec![ob, oa, ia, ib], op_id, Some("rim"));
        }
    }

    out.ensure_outward_winding();
    let inv = crate::MeshInvariants::compute(&out);
    if !inv.watertight
        || !inv.consistent_winding
        || inv.non_manifold_edges != 0
        || inv.boundary_edges != 0
        || inv.signed_volume <= 0.0
    {
        return None;
    }
    if crate::boolean::check_self_intersections(&out, 4_000_000) == crate::boolean::OverlapCheck::Overlap {
        return None;
    }
    Some(out)
}

/// x, y or z in either case, as mirror and align take it. Any other letter used to mean z.
fn check_axis(axis: char) -> Result<(), String> {
    match axis.to_ascii_lowercase() {
        'x' | 'y' | 'z' => Ok(()),
        _ => Err(format!("invalid deform axis '{axis}' (use x, y, z)")),
    }
}

/// Non-linear Simple Deform modifiers (`bend`, `twist`, `taper`) matching Blender's SimpleDeform math.
pub fn deform_simple(
    mesh: &PolyMesh,
    mode: &str,
    axis: char,
    angle_deg: f64,
    factor: f64,
    subdivs: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    check_axis(axis)?;
    if mesh.faces.is_empty() {
        return Err("deform: empty mesh".into());
    }
    let m_low = mode.to_lowercase();
    let auto_steps = if subdivs > 0 {
        subdivs.clamp(2, 24)
    } else if m_low == "taper" {
        8
    } else {
        ((angle_deg.abs() / 12.0).ceil() as usize).clamp(8, 24)
    };

    // Subdivide along longitudinal axis for smooth curvature
    let mut out = subdivide_for_deform(mesh, axis, auto_steps, op_id);
    let bb = out.aabb();
    let c = bb.center();
    let sz = bb.size();

    let (min_t, span_t) = match axis {
        'x' | 'X' => (bb.min.x, sz.x.max(1e-6)),
        'y' | 'Y' => (bb.min.y, sz.y.max(1e-6)),
        _ => (bb.min.z, sz.z.max(1e-6)),
    };

    match m_low.as_str() {
        "twist" => {
            let total_rad = angle_deg.to_radians();
            for v in &mut out.verts {
                let rel = *v - c;
                let u = match axis {
                    'x' | 'X' => (v.x - min_t) / span_t - 0.5,
                    'y' | 'Y' => (v.y - min_t) / span_t - 0.5,
                    _ => (v.z - min_t) / span_t - 0.5,
                };
                let (s, cs) = (u * total_rad).sin_cos();
                *v = match axis {
                    'x' | 'X' => Vec3::new(v.x, c.y + rel.y * cs - rel.z * s, c.z + rel.y * s + rel.z * cs),
                    'y' | 'Y' => Vec3::new(c.x + rel.x * cs + rel.z * s, v.y, c.z - rel.x * s + rel.z * cs),
                    _ => Vec3::new(c.x + rel.x * cs - rel.y * s, c.y + rel.x * s + rel.y * cs, v.z),
                };
            }
        }
        "taper" => {
            let k = factor.clamp(-0.95, 4.0);
            for v in &mut out.verts {
                let rel = *v - c;
                let u = match axis {
                    'x' | 'X' => (v.x - min_t) / span_t,
                    'y' | 'Y' => (v.y - min_t) / span_t,
                    _ => (v.z - min_t) / span_t,
                };
                let sc = (1.0 + k * u).max(0.05);
                *v = match axis {
                    'x' | 'X' => Vec3::new(v.x, c.y + rel.y * sc, c.z + rel.z * sc),
                    'y' | 'Y' => Vec3::new(c.x + rel.x * sc, v.y, c.z + rel.z * sc),
                    _ => Vec3::new(c.x + rel.x * sc, c.y + rel.y * sc, v.z),
                };
            }
        }
        "bend" => {
            let total_rad = angle_deg.to_radians();
            if total_rad.abs() > 1e-5 {
                // Arc radius R = L / theta so arc length along neutral center axis is preserved!
                let radius = span_t / total_rad;
                for v in &mut out.verts {
                    let rel = *v - c;
                    match axis {
                        // Bend along X (curving toward +Z)
                        'x' | 'X' => {
                            let theta = rel.x / radius;
                            let r = radius - rel.z;
                            let (s, cs) = theta.sin_cos();
                            *v = Vec3::new(c.x + r * s, v.y, c.z + radius - r * cs);
                        }
                        // Bend along Y (curving toward +Z)
                        'y' | 'Y' => {
                            let theta = rel.y / radius;
                            let r = radius - rel.z;
                            let (s, cs) = theta.sin_cos();
                            *v = Vec3::new(v.x, c.y + r * s, c.z + radius - r * cs);
                        }
                        // Bend along Z (curving toward +X)
                        _ => {
                            let theta = rel.z / radius;
                            let r = radius - rel.x;
                            let (s, cs) = theta.sin_cos();
                            *v = Vec3::new(c.x + radius - r * cs, v.y, c.z + r * s);
                        }
                    }
                }
            }
        }
        "bulge" => {
            let k = factor.clamp(-0.9, 4.0);
            for v in &mut out.verts {
                let rel = *v - c;
                let u = match axis {
                    'x' | 'X' => (v.x - min_t) / span_t,
                    'y' | 'Y' => (v.y - min_t) / span_t,
                    _ => (v.z - min_t) / span_t,
                };
                let sc = (1.0 + k * (std::f64::consts::PI * u.clamp(0.0, 1.0)).sin()).max(0.05);
                *v = match axis {
                    'x' | 'X' => Vec3::new(v.x, c.y + rel.y * sc, c.z + rel.z * sc),
                    'y' | 'Y' => Vec3::new(c.x + rel.x * sc, v.y, c.z + rel.z * sc),
                    _ => Vec3::new(c.x + rel.x * sc, c.y + rel.y * sc, v.z),
                };
            }
        }
        "stretch" => {
            let k = factor.clamp(-0.85, 3.0);
            let axial = (1.0 + k).max(0.15);
            let radial = axial.powf(-0.5);
            for v in &mut out.verts {
                let rel = *v - c;
                *v = match axis {
                    'x' | 'X' => Vec3::new(c.x + rel.x * axial, c.y + rel.y * radial, c.z + rel.z * radial),
                    'y' | 'Y' => Vec3::new(c.x + rel.x * radial, c.y + rel.y * axial, c.z + rel.z * radial),
                    _ => Vec3::new(c.x + rel.x * radial, c.y + rel.y * radial, c.z + rel.z * axial),
                };
            }
        }
        "wave" => {
            let amp = factor.clamp(-2.0, 2.0) * span_t * 0.15;
            for v in &mut out.verts {
                let u = match axis {
                    'x' | 'X' => (v.x - min_t) / span_t,
                    'y' | 'Y' => (v.y - min_t) / span_t,
                    _ => (v.z - min_t) / span_t,
                };
                let d = amp * (u * 2.0 * std::f64::consts::PI).sin();
                *v = match axis {
                    'x' | 'X' => Vec3::new(v.x, v.y, v.z + d),
                    'y' | 'Y' => Vec3::new(v.x, v.y, v.z + d),
                    _ => Vec3::new(v.x + d, v.y, v.z),
                };
            }
        }
        "ripple" => {
            let amp = factor.clamp(-2.0, 2.0) * span_t * 0.12;
            let rad_max = (sz.x.hypot(sz.y).hypot(sz.z) * 0.5).max(1e-6);
            for v in &mut out.verts {
                let rel = *v - c;
                let r = match axis {
                    'x' | 'X' => rel.y.hypot(rel.z),
                    'y' | 'Y' => rel.x.hypot(rel.z),
                    _ => rel.x.hypot(rel.y),
                };
                let u = r / rad_max;
                let d = amp * (u * 4.0 * std::f64::consts::PI).sin() * (-u * 1.2).exp();
                *v = match axis {
                    'x' | 'X' => Vec3::new(v.x + d, v.y, v.z),
                    'y' | 'Y' => Vec3::new(v.x, v.y + d, v.z),
                    _ => Vec3::new(v.x, v.y, v.z + d),
                };
            }
        }
        "shear" => {
            let k = factor.clamp(-3.0, 3.0);
            for v in &mut out.verts {
                let rel = *v - c;
                *v = match axis {
                    'x' | 'X' => Vec3::new(v.x, v.y + rel.x * k, v.z),
                    'y' | 'Y' => Vec3::new(v.x + rel.y * k, v.y, v.z),
                    _ => Vec3::new(v.x + rel.z * k, v.y, v.z),
                };
            }
        }
        other => return Err(format!("deform: unknown mode '{other}' (expected bend|twist|taper|bulge|stretch|wave|ripple|shear|curve|lattice|worley)")),
    }

    out.ensure_outward_winding();
    Ok(out)
}

/// Deform a mesh smoothly along a 3D polyline/curve using twist-free parallel transport frames.
pub fn deform_curve(
    mesh: &PolyMesh,
    path: &[Vec3],
    axis: char,
    op_id: u32,
) -> Result<PolyMesh, String> {
    check_axis(axis)?;
    if path.len() < 2 {
        return Err("deform_curve requires at least 2 path points".into());
    }
    if path.len() > 256 {
        return Err("deform_curve exceeds 256 path points".into());
    }
    let mut out = subdivide_for_deform(mesh, axis, path.len().clamp(8, 24), op_id);
    let bb = out.aabb();
    let c = bb.center();
    let sz = bb.size();

    // Arc-length parameterization of path
    let mut cum = vec![0.0f64; path.len()];
    for i in 1..path.len() {
        cum[i] = cum[i - 1] + (path[i] - path[i - 1]).len();
    }
    let total_len = *cum.last().unwrap_or(&0.0);
    if total_len < 1e-6 {
        return Err("deform_curve path has zero length".into());
    }

    // Build parallel-transport frames (T, N, B) along path
    let n = path.len();
    let mut tangents = Vec::with_capacity(n);
    for i in 0..n {
        let t = if i == 0 {
            path[1] - path[0]
        } else if i == n - 1 {
            path[n - 1] - path[n - 2]
        } else {
            path[i + 1] - path[i - 1]
        };
        tangents.push(t.normalized());
    }
    let mut normals = Vec::with_capacity(n);
    let mut binormals = Vec::with_capacity(n);
    let mut cur_n = if tangents[0].z.abs() < 0.9 {
        tangents[0].cross(Vec3::Z).normalized()
    } else {
        tangents[0].cross(Vec3::Y).normalized()
    };
    let mut cur_b = tangents[0].cross(cur_n).normalized();
    normals.push(cur_n);
    binormals.push(cur_b);
    for i in 1..n {
        let ax = tangents[i - 1].cross(tangents[i]);
        let sa = ax.len();
        if sa > 1e-9 {
            let k = ax / sa;
            let ang = sa.atan2(tangents[i - 1].dot(tangents[i]).clamp(-1.0, 1.0));
            let (s, cs) = ang.sin_cos();
            cur_n = (cur_n * cs + k.cross(cur_n) * s + k * (k.dot(cur_n) * (1.0 - cs))).normalized();
            cur_b = tangents[i].cross(cur_n).normalized();
        }
        normals.push(cur_n);
        binormals.push(cur_b);
    }

    let (min_t, span_t) = match axis {
        'x' | 'X' => (bb.min.x, sz.x.max(1e-6)),
        'y' | 'Y' => (bb.min.y, sz.y.max(1e-6)),
        _ => (bb.min.z, sz.z.max(1e-6)),
    };

    for v in &mut out.verts {
        let (u, lx, ly) = match axis {
            'x' | 'X' => ((v.x - min_t) / span_t, v.y - c.y, v.z - c.z),
            'y' | 'Y' => ((v.y - min_t) / span_t, v.x - c.x, v.z - c.z),
            _ => ((v.z - min_t) / span_t, v.x - c.x, v.y - c.y),
        };
        let target_s = u.clamp(0.0, 1.0) * total_len;
        let idx = cum.partition_point(|&s| s < target_s).saturating_sub(1).min(n - 2);
        let seg_l = (cum[idx + 1] - cum[idx]).max(1e-9);
        let frac = ((target_s - cum[idx]) / seg_l).clamp(0.0, 1.0);
        let p = path[idx] * (1.0 - frac) + path[idx + 1] * frac;
        let nn = (normals[idx] * (1.0 - frac) + normals[idx + 1] * frac).normalized();
        let nb = (binormals[idx] * (1.0 - frac) + binormals[idx + 1] * frac).normalized();
        *v = p + nn * lx + nb * ly;
    }

    out.ensure_outward_winding();
    Ok(out)
}

/// Trilinear 3D Free-Form Deformation (FFD Lattice) mapping the mesh AABB into 8 deformed corner points:
/// order: `[000, 100, 010, 110, 001, 101, 011, 111]` in `(x, y, z)` bit order.
pub fn deform_lattice(mesh: &PolyMesh, corners: &[Vec3; 8], op_id: u32) -> Result<PolyMesh, String> {
    if mesh.faces.is_empty() {
        return Err("lattice: empty mesh".into());
    }
    let mut out = subdivide_for_deform(mesh, 'z', 6, op_id);
    let bb = out.aabb();
    let sz = bb.size();
    let sx = sz.x.max(1e-6);
    let sy = sz.y.max(1e-6);
    let sz_l = sz.z.max(1e-6);

    for v in &mut out.verts {
        let u = ((v.x - bb.min.x) / sx).clamp(0.0, 1.0);
        let w = ((v.y - bb.min.y) / sy).clamp(0.0, 1.0);
        let t = ((v.z - bb.min.z) / sz_l).clamp(0.0, 1.0);
        let c00 = corners[0] * (1.0 - u) + corners[1] * u;
        let c10 = corners[2] * (1.0 - u) + corners[3] * u;
        let c01 = corners[4] * (1.0 - u) + corners[5] * u;
        let c11 = corners[6] * (1.0 - u) + corners[7] * u;
        let c0 = c00 * (1.0 - w) + c10 * w;
        let c1 = c01 * (1.0 - w) + c11 * w;
        *v = c0 * (1.0 - t) + c1 * t;
    }
    out.ensure_outward_winding();
    Ok(out)
}

/// Declarative field-based localized sculpting modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SculptMode {
    Inflate,
    Grab,
    Pinch,
    Flatten,
    Crease,
    Smooth,
    ClayStrips,
    Layer,
    ClothFold,
    MultiplaneScrape,
    SnakeHook,
    Thumb,
    Pose,
    SlideRelax,
    DrawSharp,
    Rotate,
    Boundary,
    Fill,
    Draw,
    ElasticDeform,
    Nudge,
    Mask,
    FaceSets,
    Clay,
    ClayThumb,
    TopologyRake,
    DrawVectorDisplacement,
    EnhanceDetails,
    MultiresDisplacementEraser,
    MultiresDisplacementSmear,
    SceneProject,
    SmoothMask,
    SurfaceSmooth,
    TopologySlide,
}

fn compute_area_weighted_vertex_normals(mesh: &PolyMesh) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; mesh.verts.len()];
    for fi in 0..mesh.faces.len() {
        let n = mesh.face_normal(fi);
        let a = mesh.face_area(fi).max(1e-12);
        let wn = n * a;
        for &vi in &mesh.faces[fi].verts {
            if vi < normals.len() {
                normals[vi] = normals[vi] + wn;
            }
        }
    }
    for n in &mut normals {
        *n = n.normalized();
    }
    normals
}

#[inline]
fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (f64, f64, f64) {
    let h = h.rem_euclid(1.0) * 6.0;
    let i = h.floor() as i32 % 6;
    let f = h - h.floor();
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

fn wendland_c2_falloff(dist: f64, radius: f64) -> f64 {
    let u = (dist / radius).clamp(0.0, 1.0);
    let om = 1.0 - u;
    om * om * om * om * (4.0 * u + 1.0)
}

/// Vertex adjacency (neighbors via shared face edges, with duplicates) for sculpt modes.
fn sculpt_adjacency(mesh: &PolyMesh) -> Vec<Vec<usize>> {
    let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); mesh.verts.len()];
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a < adjacency.len() && b < adjacency.len() && a != b {
                adjacency[a].push(b);
                adjacency[b].push(a);
            }
        }
    }
    adjacency
}

/// Weighted average brush normal (falloff-weighted sum of vertex normals in radius).
fn sculpt_avg_normal(
    verts: &[Vec3],
    normals: &[Vec3],
    center: Vec3,
    radius: f64,
) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for (i, v) in verts.iter().enumerate() {
        let d = (*v - center).len();
        if d < radius {
            sum = sum + normals[i] * wendland_c2_falloff(d, radius);
        }
    }
    if sum.len_sq() > 1e-12 {
        sum.normalized()
    } else {
        Vec3::Z
    }
}

/// Declarative localized sculpting & proportional deformation around `center` within `radius`.
pub fn deform_sculpt(
    mesh: &PolyMesh,
    mode: SculptMode,
    center: Vec3,
    radius: f64,
    strength: f64,
    dir: Vec3,
    subdivs: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("sculpt: empty mesh".into());
    }
    if !radius.is_finite() || radius <= 1e-6 {
        return Err(format!("sculpt: radius must be finite and > 0 (got {radius})"));
    }
    if !strength.is_finite() {
        return Err(format!("sculpt: strength must be finite (got {strength})"));
    }
    let mut out = if subdivs > 0 {
        crate::ops::subsurf_catmull_clark(mesh, subdivs.min(2), op_id)
    } else {
        mesh.clone()
    };

    let normals = compute_area_weighted_vertex_normals(&out);
    match mode {
        SculptMode::Inflate => {
            for (i, v) in out.verts.iter_mut().enumerate() {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    *v = *v + normals[i] * (strength * w);
                }
            }
        }
        SculptMode::Grab => {
            let delta = if dir.len_sq() > 1e-12 { dir } else { Vec3::Z };
            for v in &mut out.verts {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    *v = *v + delta * (strength * w);
                }
            }
        }
        SculptMode::Pinch => {
            let s = strength.clamp(-0.95, 0.95);
            for v in &mut out.verts {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    *v = *v + (center - *v) * (s * w);
                }
            }
        }
        SculptMode::Flatten => {
            let plane_n = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                let mut sum = Vec3::ZERO;
                for (i, v) in out.verts.iter().enumerate() {
                    let d = (*v - center).len();
                    if d < radius {
                        sum = sum + normals[i] * wendland_c2_falloff(d, radius);
                    }
                }
                if sum.len_sq() > 1e-12 { sum.normalized() } else { Vec3::Z }
            };
            let s = strength.clamp(0.0, 1.0);
            for v in &mut out.verts {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    let signed = (*v - center).dot(plane_n);
                    *v = *v - plane_n * (signed * s * w);
                }
            }
        }
        SculptMode::Crease => {
            for (i, v) in out.verts.iter_mut().enumerate() {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    let pinch = (center - *v) * (0.40 * strength.abs().min(0.85) * w);
                    let indent = normals[i] * (-strength * w);
                    *v = *v + pinch + indent;
                }
            }
        }
        SculptMode::Smooth => {
            let iters = (strength.abs().ceil() as usize).clamp(1, 16);
            let orig = out.verts.clone();
            crate::ops::taubin_smooth_in_place(&mut out, iters, 0.5, -0.53);
            for i in 0..out.verts.len() {
                let d = (orig[i] - center).len();
                if d >= radius {
                    out.verts[i] = orig[i];
                } else {
                    let w = wendland_c2_falloff(d, radius);
                    out.verts[i] = orig[i] + (out.verts[i] - orig[i]) * w;
                }
            }
        }
        SculptMode::ClayStrips => {
            // Compute weighted brush plane normal + fill shallow plateau with squared falloff
            let mut sum_n = Vec3::ZERO;
            for (i, v) in out.verts.iter().enumerate() {
                let d = (*v - center).len();
                if d < radius {
                    sum_n = sum_n + normals[i] * wendland_c2_falloff(d, radius);
                }
            }
            let plane_n = if sum_n.len_sq() > 1e-12 {
                sum_n.normalized()
            } else {
                Vec3::Z
            };
            let target_h = strength;
            for v in &mut out.verts {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    let cur_h = (*v - center).dot(plane_n);
                    let delta = (target_h - cur_h) * (0.65 * w);
                    *v = *v + plane_n * delta;
                }
            }
        }
        SculptMode::Layer => {
            // Clamped height-step plateau relative to rest normal
            let max_h = strength;
            for (i, v) in out.verts.iter_mut().enumerate() {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    let disp = (strength * w).clamp(-max_h.abs(), max_h.abs());
                    *v = *v + normals[i] * disp;
                }
            }
        }
        SculptMode::ClothFold => {
            // Directional sinusoidal cloth pleats across tangent perpendicular to stroke direction
            let n_dir = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                Vec3::Z
            };
            let tangent = if n_dir.z.abs() < 0.9 {
                n_dir.cross(Vec3::Z).normalized()
            } else {
                n_dir.cross(Vec3::X).normalized()
            };
            let freq = std::f64::consts::TAU * 2.5 / radius;
            for (i, v) in out.verts.iter_mut().enumerate() {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    let phase = (*v - center).dot(tangent) * freq;
                    let fold = phase.sin() * strength * w;
                    *v = *v + normals[i] * fold;
                }
            }
        }
        SculptMode::MultiplaneScrape => {
            // Dual-plane bevel/scrape around a ridge angle around stroke direction
            let mut sum_n = Vec3::ZERO;
            for (i, v) in out.verts.iter().enumerate() {
                let d = (*v - center).len();
                if d < radius {
                    sum_n = sum_n + normals[i] * wendland_c2_falloff(d, radius);
                }
            }
            let base_n = if sum_n.len_sq() > 1e-12 {
                sum_n.normalized()
            } else {
                Vec3::Z
            };
            let axis = if dir.len_sq() > 1e-12 {
                let proj = dir - base_n * dir.dot(base_n);
                if proj.len_sq() > 1e-10 {
                    proj.normalized()
                } else {
                    Vec3::X
                }
            } else if base_n.z.abs() < 0.9 {
                base_n.cross(Vec3::Z).normalized()
            } else {
                Vec3::X
            };
            let side_dir = base_n.cross(axis).normalized();
            let s = strength.abs().clamp(0.0, 1.0);
            let tilt = 0.45f64;
            for v in &mut out.verts {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    let rel = *v - center;
                    let side = rel.dot(side_dir);
                    let plane_n = (base_n + side_dir * (tilt * side.signum())).normalized();
                    let signed = rel.dot(plane_n);
                    if signed > 0.0 {
                        *v = *v - plane_n * (signed * s * w);
                    }
                }
            }
        }
        SculptMode::SnakeHook => {
            // Extended-falloff pull: tentacle-like drag along stroke direction.
            let delta = if dir.len_sq() > 1e-12 { dir } else { Vec3::Z };
            let eff_radius = radius * 1.5;
            for v in &mut out.verts {
                let d = (*v - center).len();
                if d < eff_radius {
                    let u = 1.0 - d / eff_radius;
                    let w = u * u * (3.0 - 2.0 * u);
                    *v = *v + delta * (strength * w);
                }
            }
        }
        SculptMode::Thumb => {
            // Push perpendicular to the stroke direction, around the average normal.
            let stroke_dir = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X };
            let mut sum_n = Vec3::ZERO;
            for (i, v) in out.verts.iter().enumerate() {
                let d = (*v - center).len();
                if d < radius {
                    sum_n = sum_n + normals[i] * wendland_c2_falloff(d, radius);
                }
            }
            let avg_n = if sum_n.len_sq() > 1e-12 { sum_n.normalized() } else { Vec3::Z };
            let push_dir = avg_n.cross(stroke_dir);
            let push_dir = if push_dir.len_sq() > 1e-12 { push_dir.normalized() } else { Vec3::Y };
            for v in &mut out.verts {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    *v = *v + push_dir * (strength * w);
                }
            }
        }
        SculptMode::Pose => {
            // Rotate the falloff region around the average-normal axis through the center.
            let mut sum_n = Vec3::ZERO;
            for (i, v) in out.verts.iter().enumerate() {
                let d = (*v - center).len();
                if d < radius {
                    sum_n = sum_n + normals[i] * wendland_c2_falloff(d, radius);
                }
            }
            let axis = if sum_n.len_sq() > 1e-12 { sum_n.normalized() } else { Vec3::Z };
            let max_angle = strength.clamp(-1.5, 1.5);
            for v in &mut out.verts {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    let angle = max_angle * w;
                    let rel = *v - center;
                    let (s, c) = angle.sin_cos();
                    *v = center + rel * c + axis.cross(rel) * s + axis * (rel.dot(axis) * (1.0 - c));
                }
            }
        }
        SculptMode::SlideRelax => {
            // Tangential relaxation: neighbor-average displacement projected off the normal.
            let orig = out.verts.clone();
            let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); orig.len()];
            for face in &out.faces {
                let m = face.verts.len();
                for i in 0..m {
                    adjacency[face.verts[i]].push(face.verts[(i + 1) % m]);
                    adjacency[face.verts[(i + 1) % m]].push(face.verts[i]);
                }
            }
            for i in 0..out.verts.len() {
                let d = (orig[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let w = wendland_c2_falloff(d, radius);
                let mut avg = Vec3::ZERO;
                for &ni in &adjacency[i] {
                    avg = avg + orig[ni];
                }
                avg = avg * (1.0 / adjacency[i].len() as f64);
                let delta = avg - orig[i];
                let tangential = delta - normals[i] * delta.dot(normals[i]);
                out.verts[i] = orig[i] + tangential * (strength.clamp(0.0, 1.0) * w);
            }
        }
        SculptMode::DrawSharp => {
            // Linear-falloff inflate plus a center pinch for a sharp ridge (Draw Sharp).
            let s = strength.clamp(-0.95, 0.95);
            for (i, v) in out.verts.iter_mut().enumerate() {
                let d = (*v - center).len();
                if d < radius {
                    let linear_w = 1.0 - d / radius;
                    let pinch = (center - *v) * (0.35 * s * linear_w);
                    *v = *v + normals[i] * (s * linear_w) + pinch;
                }
            }
        }
        SculptMode::Rotate => {
            // Rotate the falloff region around the stroke-direction axis (Rotate brush).
            let axis = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::Z };
            let max_angle = strength.clamp(-1.5, 1.5);
            for v in &mut out.verts {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    let angle = max_angle * w;
                    let rel = *v - center;
                    let (s, c) = angle.sin_cos();
                    *v = center + rel * c + axis.cross(rel) * s + axis * (rel.dot(axis) * (1.0 - c));
                }
            }
        }
        SculptMode::Boundary => {
            // Smooth only boundary vertices (verts on single-face edges), tangentially.
            let mut edge_faces: std::collections::BTreeMap<(usize, usize), usize> =
                std::collections::BTreeMap::new();
            for face in &out.faces {
                let m = face.verts.len();
                for i in 0..m {
                    let a = face.verts[i];
                    let b = face.verts[(i + 1) % m];
                    let key = if a < b { (a, b) } else { (b, a) };
                    *edge_faces.entry(key).or_insert(0) += 1;
                }
            }
            let mut is_boundary = vec![false; out.verts.len()];
            for ((a, b), count) in &edge_faces {
                if *count == 1 {
                    is_boundary[*a] = true;
                    is_boundary[*b] = true;
                }
            }
            let orig = out.verts.clone();
            let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); orig.len()];
            for face in &out.faces {
                let m = face.verts.len();
                for i in 0..m {
                    adjacency[face.verts[i]].push(face.verts[(i + 1) % m]);
                    adjacency[face.verts[(i + 1) % m]].push(face.verts[i]);
                }
            }
            for i in 0..out.verts.len() {
                if !is_boundary[i] || adjacency[i].is_empty() {
                    continue;
                }
                let d = (orig[i] - center).len();
                if d >= radius {
                    continue;
                }
                let w = wendland_c2_falloff(d, radius);
                let mut avg = Vec3::ZERO;
                for &ni in &adjacency[i] {
                    avg = avg + orig[ni];
                }
                avg = avg * (1.0 / adjacency[i].len() as f64);
                let delta = avg - orig[i];
                let tangential = delta - normals[i] * delta.dot(normals[i]);
                out.verts[i] = orig[i] + tangential * (strength.clamp(0.0, 1.0) * w);
            }
        }
        SculptMode::Fill => {
            // Build up toward an absolute target height along the average brush normal.
            let mut sum_n = Vec3::ZERO;
            for (i, v) in out.verts.iter().enumerate() {
                let d = (*v - center).len();
                if d < radius {
                    sum_n = sum_n + normals[i] * wendland_c2_falloff(d, radius);
                }
            }
            let plane_n = if sum_n.len_sq() > 1e-12 { sum_n.normalized() } else { Vec3::Z };
            for v in &mut out.verts {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    let cur_h = (*v - center).dot(plane_n);
                    let delta = strength - cur_h;
                    if delta > 0.0 {
                        *v = *v + plane_n * (delta * 0.65 * w);
                    }
                }
            }
        }
        SculptMode::Draw => {
            // Linear-falloff draw: inflate along normals tapering to zero at brush edge.
            for (i, v) in out.verts.iter_mut().enumerate() {
                let d = (*v - center).len();
                if d < radius {
                    let w = 1.0 - d / radius;
                    *v = *v + normals[i] * (strength * w);
                }
            }
        }
        SculptMode::ElasticDeform => {
            // Rigid-ish elastic transform: rotate + translate the falloff region as one body.
            let mut sum_n = Vec3::ZERO;
            for (i, v) in out.verts.iter().enumerate() {
                let d = (*v - center).len();
                if d < radius {
                    sum_n = sum_n + normals[i] * wendland_c2_falloff(d, radius);
                }
            }
            let axis = if sum_n.len_sq() > 1e-12 { sum_n.normalized() } else { Vec3::Z };
            let delta = if dir.len_sq() > 1e-12 { dir } else { Vec3::Z };
            let angle = strength.clamp(-1.5, 1.5) * 0.5;
            for v in &mut out.verts {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    let rel = *v - center;
                    let a = angle * w;
                    let (s, c) = a.sin_cos();
                    let rotated = rel * c + axis.cross(rel) * s + axis * (rel.dot(axis) * (1.0 - c));
                    *v = center + rotated + delta * (strength * 0.5 * w);
                }
            }
        }
        SculptMode::Nudge => {
            // Tangential grab: stroke direction projected onto each vertex tangent plane.
            let stroke = if dir.len_sq() > 1e-12 { dir } else { Vec3::X };
            for (i, v) in out.verts.iter_mut().enumerate() {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    let tangential = stroke - normals[i] * stroke.dot(normals[i]);
                    *v = *v + tangential * (strength * w);
                }
            }
        }
        SculptMode::Mask => {
            // Paints a grayscale mask into face-corner color alpha by brush falloff.
            let amount = strength.clamp(0.0, 1.0);
            for face in &mut out.faces {
                let centroid = face
                    .verts
                    .iter()
                    .fold(Vec3::ZERO, |acc, &vi| acc + out.verts[vi])
                    * (1.0 / face.verts.len().max(1) as f64);
                let d = (centroid - center).len();
                if d >= radius {
                    continue;
                }
                let w = (wendland_c2_falloff(d, radius) * amount) as f32;
                if face.colors.len() != face.verts.len() {
                    face.colors = vec![[1.0, 1.0, 1.0, 0.0]; face.verts.len()];
                }
                for c in &mut face.colors {
                    c[3] = w;
                }
            }
        }
        SculptMode::FaceSets => {
            // Colors the whole connected face component containing the seed face.
            if !out.faces.is_empty() {
                let mut seed_face = 0usize;
                let mut best = f64::INFINITY;
                for (fi, face) in out.faces.iter().enumerate() {
                    let centroid = face
                        .verts
                        .iter()
                        .fold(Vec3::ZERO, |acc, &vi| acc + out.verts[vi])
                        * (1.0 / face.verts.len().max(1) as f64);
                    let d = (centroid - center).len();
                    if d < best {
                        best = d;
                        seed_face = fi;
                    }
                }
                // Face adjacency via shared edges.
                let mut edge_faces: std::collections::BTreeMap<(usize, usize), Vec<usize>> =
                    std::collections::BTreeMap::new();
                for (fi, face) in out.faces.iter().enumerate() {
                    let m = face.verts.len();
                    for i in 0..m {
                        let a = face.verts[i];
                        let b = face.verts[(i + 1) % m];
                        let key = if a < b { (a, b) } else { (b, a) };
                        edge_faces.entry(key).or_default().push(fi);
                    }
                }
                let mut visited: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
                let mut stack = vec![seed_face];
                visited.insert(seed_face);
                while let Some(fi) = stack.pop() {
                    let face = &out.faces[fi];
                    let m = face.verts.len();
                    for i in 0..m {
                        let a = face.verts[i];
                        let b = face.verts[(i + 1) % m];
                        let key = if a < b { (a, b) } else { (b, a) };
                        if let Some(neighbors) = edge_faces.get(&key) {
                            for &nb in neighbors {
                                if visited.insert(nb) {
                                    stack.push(nb);
                                }
                            }
                        }
                    }
                }
                // Deterministic set color from strength seed via HSV rotation.
                let hue = (strength * 7.13 + seed_face as f64 * 0.37).fract();
                let (r, g, b) = hsv_to_rgb(hue, 0.75, 0.95);
                for &fi in &visited {
                    let face = &mut out.faces[fi];
                    face.colors = vec![[r as f32, g as f32, b as f32, 1.0]; face.verts.len()];
                }
            }
        }
        SculptMode::Clay => {
            // Smooth incremental build-up along vertex normals, squared falloff (Clay).
            for (i, v) in out.verts.iter_mut().enumerate() {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    *v = *v + normals[i] * (strength * w * w);
                }
            }
        }
        SculptMode::ClayThumb => {
            // Thumb-print push perpendicular to the stroke direction (Clay Thumb):
            // direction is avg-normal × stroke, applied with squared falloff.
            let stroke_dir = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X };
            let avg_n = sculpt_avg_normal(&out.verts, &normals, center, radius);
            let push_dir = avg_n.cross(stroke_dir);
            let push_dir = if push_dir.len_sq() > 1e-12 {
                push_dir.normalized()
            } else {
                Vec3::Y
            };
            for v in &mut out.verts {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    *v = *v + push_dir * (strength * w * w);
                }
            }
        }
        SculptMode::TopologyRake => {
            // Rake topology along the stroke: slide each vertex toward its
            // neighbor most aligned with the stroke direction (BMesh topology rake).
            let stroke = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X };
            let orig = out.verts.clone();
            let adjacency = sculpt_adjacency(&out);
            let s = strength.clamp(0.0, 1.0);
            for i in 0..out.verts.len() {
                let d = (orig[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let w = wendland_c2_falloff(d, radius);
                let tangential = stroke - normals[i] * stroke.dot(normals[i]);
                let tlen = tangential.len();
                if tlen <= 1e-12 {
                    continue;
                }
                let tdir = tangential * (1.0 / tlen);
                let mut best: Option<(f64, Vec3)> = None;
                for &ni in &adjacency[i] {
                    let edge = orig[ni] - orig[i];
                    let elen = edge.len();
                    if elen <= 1e-12 {
                        continue;
                    }
                    let align = edge.dot(tdir) / elen;
                    if best.is_none_or(|(ba, _)| align > ba) {
                        best = Some((align, edge));
                    }
                }
                if let Some((align, edge)) = best {
                    if align > 0.0 {
                        out.verts[i] = orig[i] + edge * (s * w * align.min(1.0));
                    }
                }
            }
        }
        SculptMode::DrawVectorDisplacement => {
            // Displace along a normalized direction vector with linear falloff
            // (Draw Vector Displacement); zero dir falls back to brush +Z.
            let dir_unit = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                Vec3::Z
            };
            for v in &mut out.verts {
                let d = (*v - center).len();
                if d < radius {
                    let w = 1.0 - d / radius;
                    *v = *v + dir_unit * (strength * w);
                }
            }
        }
        SculptMode::EnhanceDetails => {
            // Unsharp-mask detail: amplify deviation from the neighbor average.
            let orig = out.verts.clone();
            let adjacency = sculpt_adjacency(&out);
            let s = strength.clamp(0.0, 1.0);
            for i in 0..out.verts.len() {
                let d = (orig[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let w = wendland_c2_falloff(d, radius);
                let mut avg = Vec3::ZERO;
                for &ni in &adjacency[i] {
                    avg = avg + orig[ni];
                }
                avg = avg * (1.0 / adjacency[i].len() as f64);
                out.verts[i] = orig[i] + (orig[i] - avg) * (s * w);
            }
        }
        SculptMode::MultiresDisplacementEraser => {
            // Relax normal-direction displacement present in the (subdivided)
            // mesh toward the neighbor-average surface (Multires displacement eraser).
            let orig = out.verts.clone();
            let adjacency = sculpt_adjacency(&out);
            let s = strength.clamp(0.0, 1.0);
            for i in 0..out.verts.len() {
                let d = (orig[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let w = wendland_c2_falloff(d, radius);
                let mut avg = Vec3::ZERO;
                for &ni in &adjacency[i] {
                    avg = avg + orig[ni];
                }
                avg = avg * (1.0 / adjacency[i].len() as f64);
                let delta = avg - orig[i];
                let normal_delta = normals[i] * delta.dot(normals[i]);
                out.verts[i] = orig[i] + normal_delta * (s * w);
            }
        }
        SculptMode::MultiresDisplacementSmear => {
            // Smear displacement along the stroke direction: tangential move
            // toward the neighbor average plus a stroke-direction drag.
            let orig = out.verts.clone();
            let adjacency = sculpt_adjacency(&out);
            let stroke = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X };
            let s = strength.clamp(0.0, 1.0);
            for i in 0..out.verts.len() {
                let d = (orig[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let w = wendland_c2_falloff(d, radius);
                let mut avg = Vec3::ZERO;
                for &ni in &adjacency[i] {
                    avg = avg + orig[ni];
                }
                avg = avg * (1.0 / adjacency[i].len() as f64);
                let delta = avg - orig[i];
                let tangential = delta - normals[i] * delta.dot(normals[i]);
                let stroke_t = stroke - normals[i] * stroke.dot(normals[i]);
                out.verts[i] = orig[i] + (tangential + stroke_t * 0.25) * (s * w);
            }
        }
        SculptMode::SceneProject => {
            // Headless approximation of Scene Project (no scene meshes in this
            // signature): project toward the brush plane through the center,
            // perpendicular to the projection direction (dir, else avg normal).
            let ray_dir = if dir.len_sq() > 1e-12 {
                dir.normalized()
            } else {
                sculpt_avg_normal(&out.verts, &normals, center, radius)
            };
            let s = strength.clamp(0.0, 1.0);
            for v in &mut out.verts {
                let d = (*v - center).len();
                if d < radius {
                    let w = 1.0 - d / radius;
                    let signed = (*v - center).dot(ray_dir);
                    *v = *v - ray_dir * (signed * s * w);
                }
            }
        }
        SculptMode::SmoothMask => {
            // Blur face-corner mask alpha toward edge-neighbor face averages.
            let s = strength.clamp(0.0, 1.0);
            let face_alpha: Vec<f64> = out
                .faces
                .iter()
                .map(|f| {
                    if f.colors.len() == f.verts.len() && !f.colors.is_empty() {
                        f.colors.iter().map(|c| c[3] as f64).sum::<f64>() / f.colors.len() as f64
                    } else {
                        0.0
                    }
                })
                .collect();
            let mut edge_faces: std::collections::BTreeMap<(usize, usize), Vec<usize>> =
                std::collections::BTreeMap::new();
            for (fi, face) in out.faces.iter().enumerate() {
                let m = face.verts.len();
                for i in 0..m {
                    let a = face.verts[i];
                    let b = face.verts[(i + 1) % m];
                    let key = if a < b { (a, b) } else { (b, a) };
                    edge_faces.entry(key).or_default().push(fi);
                }
            }
            let mut face_neighbors: Vec<Vec<usize>> = vec![Vec::new(); out.faces.len()];
            for faces in edge_faces.values() {
                for &f in faces {
                    for &g in faces {
                        if f != g {
                            face_neighbors[f].push(g);
                        }
                    }
                }
            }
            for fi in 0..out.faces.len() {
                let centroid = out.faces[fi]
                    .verts
                    .iter()
                    .fold(Vec3::ZERO, |acc, &vi| acc + out.verts[vi])
                    * (1.0 / out.faces[fi].verts.len().max(1) as f64);
                let d = (centroid - center).len();
                if d >= radius || face_neighbors[fi].is_empty() {
                    continue;
                }
                let w = wendland_c2_falloff(d, radius);
                let avg: f64 = face_neighbors[fi].iter().map(|&g| face_alpha[g]).sum::<f64>()
                    / face_neighbors[fi].len() as f64;
                let new_alpha = (face_alpha[fi] + (avg - face_alpha[fi]) * s * w).clamp(0.0, 1.0) as f32;
                let face = &mut out.faces[fi];
                if face.colors.len() != face.verts.len() {
                    face.colors = vec![[1.0, 1.0, 1.0, 0.0]; face.verts.len()];
                }
                for c in &mut face.colors {
                    c[3] = new_alpha;
                }
            }
        }
        SculptMode::SurfaceSmooth => {
            // Tangential-only smoothing: move toward the neighbor average
            // projected onto the tangent plane (preserves surface detail/volume
            // better than full Laplacian Smooth).
            let orig = out.verts.clone();
            let adjacency = sculpt_adjacency(&out);
            let s = strength.clamp(0.0, 1.0);
            for i in 0..out.verts.len() {
                let d = (orig[i] - center).len();
                if d >= radius || adjacency[i].is_empty() {
                    continue;
                }
                let w = wendland_c2_falloff(d, radius);
                let mut avg = Vec3::ZERO;
                for &ni in &adjacency[i] {
                    avg = avg + orig[ni];
                }
                avg = avg * (1.0 / adjacency[i].len() as f64);
                let delta = avg - orig[i];
                let tangential = delta - normals[i] * delta.dot(normals[i]);
                out.verts[i] = orig[i] + tangential * (s * w * 0.5);
            }
        }
        SculptMode::TopologySlide => {
            // Slide vertices along the surface in the stroke direction,
            // staying on the tangent plane (Topology Slide approximation).
            let stroke_dir = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X };
            let s = strength.clamp(0.0, 1.0);
            for (i, v) in out.verts.iter_mut().enumerate() {
                let d = (*v - center).len();
                if d < radius {
                    let w = wendland_c2_falloff(d, radius);
                    let tangential = stroke_dir - normals[i] * stroke_dir.dot(normals[i]);
                    *v = *v + tangential * (s * w);
                }
            }
        }
    }
    out.ensure_outward_winding();
    Ok(out)
}

/// Symmetrizes any mesh cleanly across the `X=0`, `Y=0`, or `Z=0` plane by keeping one half
/// (`positive_to_negative == true` keeps `+axis` and mirrors to `-axis`) and unioning cleanly.
pub fn symmetrize_mesh(
    mesh: &PolyMesh,
    axis: char,
    positive_to_negative: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    check_axis(axis)?;
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("symmetrize: empty mesh".into());
    }
    let bb = mesh.aabb();
    let span = bb.size().len().max(1.0) * 4.0;
    let mut clipper = crate::primitives::make_box(span, span, span, op_id);
    let half = span * 0.5;
    let sign = if positive_to_negative { 1.0 } else { -1.0 };
    let shift = match axis.to_ascii_lowercase() {
        'x' => Vec3::new(sign * half, 0.0, 0.0),
        'y' => Vec3::new(0.0, sign * half, 0.0),
        _ => Vec3::new(0.0, 0.0, sign * half),
    };
    clipper.translate(shift);
    let kept = crate::boolean::boolean_op(
        mesh,
        &clipper,
        crate::boolean::BoolOp::Intersect,
        Some("sym_half"),
        op_id,
    )?;
    if kept.faces.is_empty() {
        return Err("symmetrize: selected half-space has empty geometry".into());
    }
    crate::ops::mirror_mesh(&kept, axis, true, op_id)
}

/// Generates a helical / screw surface along `+Z` by revolving `profile_2d` `(radius, z)`
/// around Z by `turns` revolutions with axial pitch `height`.
pub fn screw_profile(
    profile_2d: &[(f64, f64)],
    steps: usize,
    turns: f64,
    height: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if profile_2d.len() < 3 {
        return Err("screw: profile requires at least 3 points".into());
    }
    let st = steps.clamp(8, 256);
    let tr = turns.clamp(0.1, 12.0);
    let h = if height.is_finite() { height } else { 0.0 };
    let n_prof = profile_2d.len();
    let mut out = PolyMesh::new();
    let total_angle = std::f64::consts::TAU * tr;

    for s in 0..=st {
        let u = (s as f64) / (st as f64);
        let ang = u * total_angle;
        let (sa, ca) = ang.sin_cos();
        let z_off = u * h;
        for &(r, z0) in profile_2d {
            out.add_vert(Vec3::new(r * ca, r * sa, z0 + z_off));
        }
    }
    for s in 0..st {
        let base0 = s * n_prof;
        let base1 = (s + 1) * n_prof;
        for i in 0..n_prof {
            let j = (i + 1) % n_prof;
            out.add_face(
                smallvec![base0 + i, base0 + j, base1 + j, base1 + i],
                op_id,
                None,
            );
        }
    }
    // Cap start and end cross-sections
    let start_cap: SmallVec<[usize; 4]> = (0..n_prof).rev().collect();
    let end_base = st * n_prof;
    let end_cap: SmallVec<[usize; 4]> = (0..n_prof).map(|i| end_base + i).collect();
    out.add_face(start_cap, op_id, None);
    out.add_face(end_cap, op_id, None);
    out.ensure_outward_winding();
    Ok(out)
}

#[inline]
fn hash_grid_3d(ix: i64, iy: i64, iz: i64, seed: u64) -> u64 {
    let mut h = seed
        .wrapping_add((ix as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add((iy as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9))
        .wrapping_add((iz as u64).wrapping_mul(0x94D0_49BB_1331_11EB));
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^ (h >> 31)
}

#[inline]
fn grad3_dot(ix: i64, iy: i64, iz: i64, dx: f64, dy: f64, dz: f64, seed: u64) -> f64 {
    let h = (hash_grid_3d(ix, iy, iz, seed) & 15) as usize;
    const GRADS: [(f64, f64, f64); 16] = [
        (1.0, 1.0, 0.0), (-1.0, 1.0, 0.0), (1.0, -1.0, 0.0), (-1.0, -1.0, 0.0),
        (1.0, 0.0, 1.0), (-1.0, 0.0, 1.0), (1.0, 0.0, -1.0), (-1.0, 0.0, -1.0),
        (0.0, 1.0, 1.0), (0.0, -1.0, 1.0), (0.0, 1.0, -1.0), (0.0, -1.0, -1.0),
        (1.0, 1.0, 0.0), (-1.0, 1.0, 0.0), (0.0, -1.0, 1.0), (0.0, -1.0, -1.0),
    ];
    let (gx, gy, gz) = GRADS[h];
    gx * dx + gy * dy + gz * dz
}

#[inline]
fn quintic_fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn gradient_noise_3d(p: Vec3, seed: u64) -> f64 {
    let ix = p.x.floor() as i64;
    let iy = p.y.floor() as i64;
    let iz = p.z.floor() as i64;
    let fx = p.x - ix as f64;
    let fy = p.y - iy as f64;
    let fz = p.z - iz as f64;
    let u = quintic_fade(fx);
    let v = quintic_fade(fy);
    let w = quintic_fade(fz);

    let n000 = grad3_dot(ix, iy, iz, fx, fy, fz, seed);
    let n100 = grad3_dot(ix + 1, iy, iz, fx - 1.0, fy, fz, seed);
    let n010 = grad3_dot(ix, iy + 1, iz, fx, fy - 1.0, fz, seed);
    let n110 = grad3_dot(ix + 1, iy + 1, iz, fx - 1.0, fy - 1.0, fz, seed);
    let n001 = grad3_dot(ix, iy, iz + 1, fx, fy, fz - 1.0, seed);
    let n101 = grad3_dot(ix + 1, iy, iz + 1, fx - 1.0, fy, fz - 1.0, seed);
    let n011 = grad3_dot(ix, iy + 1, iz + 1, fx, fy - 1.0, fz - 1.0, seed);
    let n111 = grad3_dot(ix + 1, iy + 1, iz + 1, fx - 1.0, fy - 1.0, fz - 1.0, seed);

    let nx00 = n000 + (n100 - n000) * u;
    let nx10 = n010 + (n110 - n010) * u;
    let nx01 = n001 + (n101 - n001) * u;
    let nx11 = n011 + (n111 - n011) * u;
    let nxy0 = nx00 + (nx10 - nx00) * v;
    let nxy1 = nx01 + (nx11 - nx01) * v;
    nxy0 + (nxy1 - nxy0) * w
}

/// Deterministic 3D gradient FBM noise displacement along area-weighted vertex normals.
pub fn deform_noise(
    mesh: &PolyMesh,
    scale: f64,
    amp: f64,
    octaves: usize,
    seed: u64,
    subdivs: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("noise deform: empty mesh".into());
    }
    if !scale.is_finite() || scale <= 0.0 || !amp.is_finite() {
        return Err(format!("noise deform: invalid scale={scale} or amp={amp}"));
    }
    let mut out = if subdivs > 0 {
        crate::ops::subsurf_catmull_clark(mesh, subdivs.min(2), op_id)
    } else {
        mesh.clone()
    };
    let oct = octaves.clamp(1, 6);
    let normals = compute_area_weighted_vertex_normals(&out);
    for (i, v) in out.verts.iter_mut().enumerate() {
        let mut freq = scale;
        let mut gain = 1.0;
        let mut norm_sum = 0.0;
        let mut val = 0.0;
        for o in 0..oct {
            val += gradient_noise_3d(*v * freq, seed.wrapping_add(o as u64 * 1013)) * gain;
            norm_sum += gain;
            freq *= 2.0;
            gain *= 0.5;
        }
        let disp = (val / norm_sum.max(1e-9)) * amp;
        *v = *v + normals[i] * disp;
    }
    out.ensure_outward_winding();
    Ok(out)
}

#[inline]
fn cell_jitter_hash(ix: i64, iy: i64, iz: i64, seed: u64) -> [f64; 3] {
    let mut h = (ix as u64).wrapping_mul(0x9e3779b97f4a7c15)
        ^ (iy as u64).wrapping_mul(0xbf58476d1ce4e5b9)
        ^ (iz as u64).wrapping_mul(0x94d049bb133111eb)
        ^ seed.wrapping_mul(0x517cc1b727220a95);
    let mut next_f = || -> f64 {
        h ^= h >> 30;
        h = h.wrapping_mul(0xbf58476d1ce4e5b9);
        h ^= h >> 27;
        h = h.wrapping_mul(0x94d049bb133111eb);
        h ^= h >> 31;
        ((h >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    };
    [next_f(), next_f(), next_f()]
}

/// Deterministic `f64` 3D Worley/Voronoi cellular noise returning `(f1, f2 - f1)`.
/// Adapted from Loverocks `geology.rs::crystal` (`MIT`, commit `2b0d00c`) into general-purpose `f64` Forma math.
pub fn worley_noise_3d(p: Vec3, seed: u64) -> (f64, f64) {
    let bx = p.x.floor() as i64;
    let by = p.y.floor() as i64;
    let bz = p.z.floor() as i64;
    let mut f1 = f64::INFINITY;
    let mut f2 = f64::INFINITY;
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let cx = bx + dx;
                let cy = by + dy;
                let cz = bz + dz;
                let j = cell_jitter_hash(cx, cy, cz, seed);
                let fp = Vec3::new(cx as f64 + j[0], cy as f64 + j[1], cz as f64 + j[2]);
                let d2 = (fp - p).len_sq();
                if d2 < f1 {
                    f2 = f1;
                    f1 = d2;
                } else if d2 < f2 {
                    f2 = d2;
                }
            }
        }
    }
    let d1 = f1.sqrt();
    let d2 = f2.sqrt();
    (d1, (d2 - d1).max(0.0))
}

/// Deterministic 3D Worley/Voronoi cellular displacement along area-weighted vertex normals.
/// When `ridge_mode == true`, displaces by `F2 - F1` (organic cell ridges / faceted seams);
/// otherwise displaces by `F1` (cellular bumps / organic dimples).
pub fn deform_worley(
    mesh: &PolyMesh,
    scale: f64,
    amp: f64,
    ridge_mode: bool,
    seed: u64,
    subdivs: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("worley deform: empty mesh".into());
    }
    if !scale.is_finite() || scale <= 0.0 || !amp.is_finite() {
        return Err(format!("worley deform: invalid scale={scale} or amp={amp}"));
    }
    let mut out = if subdivs > 0 {
        crate::ops::subsurf_catmull_clark(mesh, subdivs.min(2), op_id)
    } else {
        mesh.clone()
    };
    let normals = compute_area_weighted_vertex_normals(&out);
    for (i, v) in out.verts.iter_mut().enumerate() {
        let (f1, f2_f1) = worley_noise_3d(*v * scale, seed);
        let signal = if ridge_mode { f2_f1 - 0.35 } else { f1 - 0.5 };
        *v = *v + normals[i] * (signal * amp);
    }
    out.ensure_outward_winding();
    Ok(out)
}

#[cfg(test)]
mod sculpt_parity_tests {
    use super::*;
    use crate::core::model::primitives::make_sphere;

    fn moved_any(a: &PolyMesh, b: &PolyMesh) -> bool {
        a.verts.iter().zip(b.verts.iter()).any(|(x, y)| (*x - *y).len() > 1e-6)
    }

    #[test]
    fn snake_hook_thumb_pose_and_slide_relax_change_geometry() {
        let base = make_sphere(1.0, 24, 12, 1);
        let top = Vec3::new(0.0, 1.0, 0.0);

        let hooked = deform_sculpt(&base, SculptMode::SnakeHook, top, 0.8, 0.4, Vec3::new(0.0, 1.0, 0.0), 0, 2).unwrap();
        assert!(moved_any(&base, &hooked));
        let hook_max_y = hooked.verts.iter().map(|v| v.y).fold(f64::NEG_INFINITY, f64::max);
        assert!(hook_max_y > 1.05, "snake hook pulls top verts out: {hook_max_y}");

        let thumbed = deform_sculpt(&base, SculptMode::Thumb, top, 0.8, 0.3, Vec3::X, 0, 3).unwrap();
        assert!(moved_any(&base, &thumbed));

        let posed = deform_sculpt(&base, SculptMode::Pose, top, 1.2, 0.8, Vec3::ZERO, 0, 4).unwrap();
        assert!(moved_any(&base, &posed));

        let relaxed = deform_sculpt(&base, SculptMode::SlideRelax, top, 1.2, 0.7, Vec3::ZERO, 0, 5).unwrap();
        assert!(moved_any(&base, &relaxed));
        // SlideRelax is tangential: vertex radii stay close to the unit sphere.
        for (a, b) in relaxed.verts.iter().zip(base.verts.iter()) {
            assert!((a.len() - b.len()).abs() < 0.25, "radial drift {} -> {}", b.len(), a.len());
        }

        let sharp = deform_sculpt(&base, SculptMode::DrawSharp, top, 0.8, 0.3, Vec3::ZERO, 0, 6).unwrap();
        assert!(moved_any(&base, &sharp));
        let rotated = deform_sculpt(&base, SculptMode::Rotate, top, 0.8, 0.8, Vec3::Y, 0, 7).unwrap();
        assert!(moved_any(&base, &rotated));
        // Boundary brush on a closed sphere has no boundary verts: mesh unchanged.
        let bounded = deform_sculpt(&base, SculptMode::Boundary, top, 2.0, 0.7, Vec3::ZERO, 0, 8).unwrap();
        assert!(!moved_any(&base, &bounded), "closed sphere has no boundary verts to relax");

        let filled = deform_sculpt(&base, SculptMode::Fill, top, 0.8, 1.2, Vec3::ZERO, 0, 9).unwrap();
        assert!(moved_any(&base, &filled));
        let drawn = deform_sculpt(&base, SculptMode::Draw, top, 0.8, 0.3, Vec3::ZERO, 0, 10).unwrap();
        assert!(moved_any(&base, &drawn));
        let elastic = deform_sculpt(&base, SculptMode::ElasticDeform, top, 0.8, 0.6, Vec3::Y, 0, 11).unwrap();
        assert!(moved_any(&base, &elastic));
        let nudged = deform_sculpt(&base, SculptMode::Nudge, top, 0.8, 0.3, Vec3::X, 0, 12).unwrap();
        assert!(moved_any(&base, &nudged));
        // Nudge is tangential: radii stay close to the unit sphere.
        for (a, b) in nudged.verts.iter().zip(base.verts.iter()) {
            assert!((a.len() - b.len()).abs() < 0.3, "nudge radial drift {} -> {}", b.len(), a.len());
        }

        // Mask paints alpha near the brush center only.
        let masked = deform_sculpt(&base, SculptMode::Mask, top, 0.8, 1.0, Vec3::ZERO, 0, 13).unwrap();
        let any_masked = masked.faces.iter().any(|f| f.colors.iter().any(|c| c[3] > 0.5));
        assert!(any_masked, "mask brush must paint alpha near the top");

        // FaceSets colors the whole connected component one color.
        let faced = deform_sculpt(&base, SculptMode::FaceSets, top, 0.8, 0.42, Vec3::ZERO, 0, 14).unwrap();
        assert!(faced.faces.iter().all(|f| !f.colors.is_empty()));
        let first_color = faced.faces[0].colors[0];
        assert!(faced.faces.iter().all(|f| f.colors.iter().all(|c| *c == first_color)));
    }

    #[test]
    fn remaining_brushes_change_geometry_as_documented() {
        let base = make_sphere(1.0, 24, 12, 1);
        let top = Vec3::new(0.0, 1.0, 0.0);

        // Clay builds up along normals near the top.
        let clay = deform_sculpt(&base, SculptMode::Clay, top, 0.8, 0.2, Vec3::ZERO, 0, 21).unwrap();
        assert!(moved_any(&base, &clay));
        assert!(clay.verts.iter().map(|v| v.y).fold(f64::NEG_INFINITY, f64::max) > 1.02);

        let thumb = deform_sculpt(&base, SculptMode::ClayThumb, top, 0.8, 0.3, Vec3::X, 0, 22).unwrap();
        assert!(moved_any(&base, &thumb));

        // Topology rake/slide move verts tangentially (radii roughly preserved).
        for (mode, seed) in [
            (SculptMode::TopologyRake, 23),
            (SculptMode::TopologySlide, 24),
            (SculptMode::SurfaceSmooth, 25),
        ] {
            let out = deform_sculpt(&base, mode, top, 1.0, 0.7, Vec3::X, 0, seed).unwrap();
            assert!(moved_any(&base, &out), "{mode:?} must move verts");
            for (a, b) in out.verts.iter().zip(base.verts.iter()) {
                assert!((a.len() - b.len()).abs() < 0.45, "{mode:?} radial drift {} -> {}", b.len(), a.len());
            }
        }

        // Draw vector displacement moves along +X near the top.
        let dvd = deform_sculpt(&base, SculptMode::DrawVectorDisplacement, top, 0.8, 0.3, Vec3::X, 0, 26).unwrap();
        assert!(moved_any(&base, &dvd));
        let top_vert = dvd
            .verts
            .iter()
            .max_by(|a, b| a.y.partial_cmp(&b.y).unwrap())
            .unwrap();
        assert!(top_vert.x > 0.05, "top verts displaced toward +X: {top_vert:?}");

        // Enhance details / multires eraser / smear move verts on a displaced sphere.
        let displaced_base = deform_sculpt(&base, SculptMode::Inflate, top, 1.2, 0.2, Vec3::ZERO, 0, 27).unwrap();
        for (mode, seed) in [
            (SculptMode::EnhanceDetails, 28),
            (SculptMode::MultiresDisplacementEraser, 29),
            (SculptMode::MultiresDisplacementSmear, 30),
        ] {
            let out = deform_sculpt(&displaced_base, mode, top, 1.0, 0.7, Vec3::X, 0, seed).unwrap();
            assert!(moved_any(&displaced_base, &out), "{mode:?} must move verts");
        }

        // Scene project flattens toward the brush plane (verts near top move in Y toward center plane y=1... plane through top perpendicular Y: y values shrink toward 1 from above-side verts).
        let projected = deform_sculpt(&base, SculptMode::SceneProject, top, 1.2, 1.0, Vec3::Y, 0, 31).unwrap();
        assert!(moved_any(&base, &projected));

        // SmoothMask blurs painted alpha: after Mask, SmoothMask spreads alpha to neighbors.
        let masked = deform_sculpt(&base, SculptMode::Mask, Vec3::new(0.0, 1.0, 0.0), 0.8, 1.0, Vec3::ZERO, 0, 32).unwrap();
        let smoothed = deform_sculpt(&masked, SculptMode::SmoothMask, top, 1.6, 1.0, Vec3::ZERO, 0, 33).unwrap();
        let max_alpha_before = masked.faces.iter().flat_map(|f| f.colors.iter()).map(|c| c[3]).fold(0.0f32, f32::max);
        let nonzero_before = masked.faces.iter().filter(|f| f.colors.iter().any(|c| c[3] > 0.01)).count();
        let nonzero_after = smoothed.faces.iter().filter(|f| f.colors.iter().any(|c| c[3] > 0.01)).count();
        assert!(max_alpha_before > 0.5);
        assert!(nonzero_after >= nonzero_before, "smooth mask spreads alpha: {nonzero_before} -> {nonzero_after}");
    }
}
