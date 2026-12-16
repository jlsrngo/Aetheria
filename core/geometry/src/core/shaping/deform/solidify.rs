//! True normal-offset Solidify (pseudonormals, miter clamping, trimmed Z caps).
use crate::analytic::SurfaceRef;
use crate::core::math::Vec3;
use crate::mesh::{edge_key, PolyMesh};
use smallvec::{smallvec, SmallVec};

/// Blender even-thickness multipliers (`MOD_solidify_extrude`, kernel parity K6):
/// per vertex, the corner-angle-weighted mean of
/// `shell_v3v3_normalized_to_dist(n_v, n_f) = 1/|cos(n_v . n_f)|` over incident
/// faces, so offsetting along `n_v` by `thickness * m(v)` keeps the
/// perpendicular distance to each incident face plane at `thickness`
/// (exactly, when the incident cosines agree). `v_unit` holds the
/// angle-weighted unit vertex normals over the same face set.
fn solidify_even_multipliers(mesh: &PolyMesh, faces: &[usize], v_unit: &[Vec3]) -> Vec<f64> {
    let nv = mesh.verts.len();
    let mut accum = vec![0.0f64; nv];
    let mut weighted = vec![0.0f64; nv];
    for &fi in faces {
        let f = &mesh.faces[fi];
        let fnrm = mesh.face_normal(fi);
        if fnrm.len_sq() < 1e-12 {
            continue;
        }
        let k = f.verts.len();
        for ci in 0..k {
            let vi = f.verts[ci];
            if vi >= nv {
                continue;
            }
            let p = mesh.verts[vi];
            let prev = mesh.verts[f.verts[(ci + k - 1) % k]];
            let next = mesh.verts[f.verts[(ci + 1) % k]];
            let e1 = (prev - p).normalized();
            let e2 = (next - p).normalized();
            if e1.len_sq() < 1e-24 || e2.len_sq() < 1e-24 {
                continue;
            }
            let ang = e1.dot(e2).clamp(-1.0, 1.0).acos().max(f32::EPSILON as f64);
            accum[vi] += ang;
            let c = v_unit[vi].dot(fnrm).abs();
            let fac = if c < 1e-8 { 1.0 } else { 1.0 / c };
            weighted[vi] += ang * fac;
        }
    }
    (0..nv)
        .map(|vi| {
            if accum[vi] > 0.0 {
                weighted[vi] / accum[vi]
            } else {
                1.0
            }
        })
        .collect()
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
    solidify_mesh_ex(mesh, thickness, offset, open_top, false, false, op_id)
}

/// [`solidify_mesh`] with explicit even-thickness mode and rim crease output
/// (kernel parity K6, Blender `MOD_solidify` `use_even_offset` / `edge_crease_rim`):
/// - `even_thickness`: per-vertex displacement scaled by the Blender
///   [`solidify_even_multipliers`] instead of the clamped min-dot miter;
/// - `rim_crease`: tag rim faces with `rim_crease` (in addition to `rim`) in
///   the main builder (the trimmed-Z-caps fallback path does not tag).
pub fn solidify_mesh_ex(
    mesh: &PolyMesh,
    thickness: f64,
    offset: f64,
    open_top: bool,
    even_thickness: bool,
    rim_crease: bool,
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
            let z_avg = f.verts.iter().map(|&vi| mesh.verts[vi].z).sum::<f64>()
                / (f.verts.len().max(1) as f64);
            let all_at_top = f
                .verts
                .iter()
                .all(|&vi| (mesh.verts[vi].z - bb.max.z).abs() < z_tol);
            if (n.z > 0.85 && (z_avg - bb.max.z).abs() < z_tol)
                || (n.len_sq() < 1e-12 && all_at_top)
            {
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

    // Displacement along the pseudonormal: min-dot miter clamped to [1.0, 2.2]
    // by default; Blender even-thickness multipliers when `even_thickness`.
    let v_unit: Vec<Vec3> = v_norm.iter().map(|n| n.normalized()).collect();
    let even_mult: Vec<f64> = if even_thickness {
        solidify_even_multipliers(mesh, &keep_faces, &v_unit)
    } else {
        vec![1.0; nv]
    };
    let mut v_disp = vec![Vec3::ZERO; nv];
    for vi in 0..nv {
        let n = v_unit[vi];
        if n.len_sq() < 1e-12 {
            continue;
        }
        if even_thickness {
            v_disp[vi] = n * (thickness * even_mult[vi]);
        } else {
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
        for t in &f.tags {
            out.faces[ofi].add_tag(t.clone());
        }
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
                        even_thickness,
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
            let rim_fi = out.add_face(smallvec![ob, oa, ia, ib], op_id, Some("rim"));
            if rim_crease {
                out.faces[rim_fi].add_tag("rim_crease");
            }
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
        .map(|v| {
            if keep_above {
                z_plane - v.z
            } else {
                v.z - z_plane
            }
        })
        .collect();

    let mut out = PolyMesh::new();
    out.materials = wall.materials.clone();
    let mut out_normals: Vec<Vec3> = Vec::with_capacity(wall.faces.len());
    let mut vert_map: Vec<Option<usize>> = vec![None; wall.verts.len()];
    let mut edge_cut: std::collections::BTreeMap<(usize, usize), usize> =
        std::collections::BTreeMap::new();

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
                     out: &mut PolyMesh|
     -> usize {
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
        let emit = |out: &mut PolyMesh,
                    out_normals: &mut Vec<Vec3>,
                    a: usize,
                    b: usize,
                    c: usize|
         -> bool {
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
                let k = if kept[0] {
                    0
                } else if kept[1] {
                    1
                } else {
                    2
                };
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
                let c_pos = if !kept[0] {
                    0
                } else if !kept[1] {
                    1
                } else {
                    2
                };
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
    let mut directed: std::collections::BTreeMap<(usize, usize), usize> =
        std::collections::BTreeMap::new();
    for f in &out.faces {
        let n = f.verts.len();
        for i in 0..n {
            let u = f.verts[i];
            let v = f.verts[(i + 1) % n];
            *directed.entry((u, v)).or_insert(0) += 1;
        }
    }
    let mut next_map: std::collections::BTreeMap<usize, Vec<usize>> =
        std::collections::BTreeMap::new();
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

/// Non-manifold-aware Solidify entry (kernel parity K6; Blender
/// `MOD_solidify_nonmanifold.cc` subset): meshes whose only defect is
/// T-junctions (a vertex lying on another face's edge without being
/// referenced by that face) are first split at those vertices so every
/// face loop references them, then delegated to [`solidify_mesh_ex`].
/// Boundary edges (open shells) are supported by the delegate. Edges
/// still shared by more than two faces after the split (true
/// non-manifold edges needing Blender's edge-group shell splitting)
/// are rejected with an explicit error instead of silently producing
/// a broken solid.
pub fn solidify_mesh_nonmanifold(
    mesh: &PolyMesh,
    thickness: f64,
    offset: f64,
    even_thickness: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("solidify: empty mesh".into());
    }
    let nv = mesh.verts.len();
    let mut edge_faces: std::collections::BTreeMap<(usize, usize), usize> =
        std::collections::BTreeMap::new();
    for face in &mesh.faces {
        let m = face.verts.len();
        for k in 0..m {
            let a = face.verts[k];
            let b = face.verts[(k + 1) % m];
            if a == b || a >= nv || b >= nv {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_faces.entry(key).or_insert(0) += 1;
        }
    }
    // T-junction insertions per undirected edge: (t along a->b, vert),
    // collinear and strictly between the endpoints (relative tolerance).
    let mut splits: std::collections::BTreeMap<(usize, usize), Vec<(f64, usize)>> =
        std::collections::BTreeMap::new();
    for &(a, b) in edge_faces.keys() {
        let pa = mesh.verts[a];
        let ab = mesh.verts[b] - pa;
        let len = ab.len();
        if len <= 1e-12 {
            continue;
        }
        for v in 0..nv {
            if v == a || v == b {
                continue;
            }
            let av = mesh.verts[v] - pa;
            let t = av.dot(ab) / (len * len);
            if !(t > 1e-9 && t < 1.0 - 1e-9) {
                continue;
            }
            if (av - ab * t).len() < 1e-7 * len {
                splits.entry((a, b)).or_default().push((t, v));
            }
        }
    }
    let work = if splits.is_empty() {
        mesh.clone()
    } else {
        for vlist in splits.values_mut() {
            vlist.sort_by(|x, y| x.0.total_cmp(&y.0));
        }
        let mut out = mesh.clone();
        for face in &mut out.faces {
            let m = face.verts.len();
            if m < 3 {
                continue;
            }
            let has_uvs = face.uvs.len() == m;
            let has_colors = face.colors.len() == m;
            let mut new_verts: Vec<usize> = Vec::with_capacity(m + 4);
            let mut new_uvs: Vec<[f32; 2]> = Vec::new();
            let mut new_colors: Vec<[f32; 4]> = Vec::new();
            for k in 0..m {
                let a = face.verts[k];
                let b = face.verts[(k + 1) % m];
                new_verts.push(a);
                if has_uvs {
                    new_uvs.push(face.uvs[k]);
                }
                if has_colors {
                    new_colors.push(face.colors[k]);
                }
                let key = if a < b { (a, b) } else { (b, a) };
                if let Some(vlist) = splits.get(&key) {
                    // Insert in face direction a->b: ascending t when a
                    // is the low endpoint, descending otherwise. Corner
                    // data interpolates at the matching edge parameter.
                    let ordered: Vec<(f64, usize)> = if a == key.0 {
                        vlist.clone()
                    } else {
                        vlist.iter().rev().map(|&(t, v)| (1.0 - t, v)).collect()
                    };
                    for (tab, v) in ordered {
                        new_verts.push(v);
                        if has_uvs {
                            let (ua, ub) = (face.uvs[k], face.uvs[(k + 1) % m]);
                            new_uvs.push([
                                (ua[0] as f64 + (ub[0] as f64 - ua[0] as f64) * tab) as f32,
                                (ua[1] as f64 + (ub[1] as f64 - ua[1] as f64) * tab) as f32,
                            ]);
                        }
                        if has_colors {
                            let (ca, cb) = (face.colors[k], face.colors[(k + 1) % m]);
                            new_colors.push([
                                (ca[0] as f64 + (cb[0] as f64 - ca[0] as f64) * tab) as f32,
                                (ca[1] as f64 + (cb[1] as f64 - ca[1] as f64) * tab) as f32,
                                (ca[2] as f64 + (cb[2] as f64 - ca[2] as f64) * tab) as f32,
                                (ca[3] as f64 + (cb[3] as f64 - ca[3] as f64) * tab) as f32,
                            ]);
                        }
                    }
                }
            }
            face.verts = new_verts.into_iter().collect();
            if has_uvs {
                face.uvs = new_uvs;
            }
            if has_colors {
                face.colors = new_colors;
            }
        }
        out
    };
    // Any edge still shared by >2 faces is a true non-manifold edge:
    // Blender splits shells per edge group there; we reject explicitly.
    let mut recount: std::collections::BTreeMap<(usize, usize), usize> =
        std::collections::BTreeMap::new();
    for face in &work.faces {
        let m = face.verts.len();
        for k in 0..m {
            let a = face.verts[k];
            let b = face.verts[(k + 1) % m];
            if a == b {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            *recount.entry(key).or_insert(0) += 1;
        }
    }
    let has_nm_edges = recount.values().any(|&c| c > 2);
    if !has_nm_edges {
        return solidify_mesh_ex(&work, thickness, offset, false, even_thickness, false, op_id);
    }

    // True non-manifold edges (count > 2, e.g. T-wall / 3-way fin):
    // partition faces into manifold sheet components by BFS across ONLY
    // manifold edges (count <= 2), solidify each manifold sheet into a
    // clean closed slab, and union the slabs via exact IMesh boolean!
    let mut manifold_edge_faces: std::collections::BTreeMap<(usize, usize), Vec<usize>> =
        std::collections::BTreeMap::new();
    for (fi, face) in work.faces.iter().enumerate() {
        let m = face.verts.len();
        for k in 0..m {
            let a = face.verts[k];
            let b = face.verts[(k + 1) % m];
            if a == b {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            if recount.get(&key).copied().unwrap_or(0) <= 2 {
                manifold_edge_faces.entry(key).or_default().push(fi);
            }
        }
    }
    let nf = work.faces.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nf];
    for flist in manifold_edge_faces.values() {
        if flist.len() == 2 {
            adj[flist[0]].push(flist[1]);
            adj[flist[1]].push(flist[0]);
        }
    }
    let mut visited = vec![false; nf];
    let mut sheets: Vec<PolyMesh> = Vec::new();
    for start in 0..nf {
        if visited[start] {
            continue;
        }
        let mut comp = Vec::new();
        let mut q = std::collections::VecDeque::new();
        visited[start] = true;
        q.push_back(start);
        while let Some(u) = q.pop_front() {
            comp.push(u);
            for &w in &adj[u] {
                if !visited[w] {
                    visited[w] = true;
                    q.push_back(w);
                }
            }
        }
        let mut vmap: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
        let mut sheet = PolyMesh::new();
        sheet.materials = work.materials.clone();
        sheet.surfaces = work.surfaces.clone();
        sheet.smooth_angle_deg = work.smooth_angle_deg;
        sheet.weighted_normals = work.weighted_normals;
        for &fi in &comp {
            let mut f = work.faces[fi].clone();
            f.verts = f
                .verts
                .iter()
                .map(|&vi| {
                    let next = sheet.verts.len();
                    *vmap.entry(vi).or_insert_with(|| {
                        sheet.verts.push(work.verts[vi]);
                        next
                    })
                })
                .collect();
            sheet.faces.push(f);
        }
        let slab = solidify_mesh_ex(&sheet, thickness, offset, false, even_thickness, false, op_id)?;
        sheets.push(slab);
    }
    let mut acc = sheets.remove(0);
    for slab in sheets {
        // Audit BD-N5: direct exact calls obey the same 4000-face cap as
        // Auto's exact attempts (EARLY_EXACT_MAX_FACES in boolean::ops);
        // above it, go straight to the Auto pipeline.
        acc = if acc.faces.len() + slab.faces.len() <= 4000 {
            crate::boolean::imesh_boolean_op(&acc, &slab, crate::boolean::BoolOp::Union, op_id, false, true)
                .or_else(|_| crate::boolean::boolean_op(&acc, &slab, crate::boolean::BoolOp::Union, None, op_id))?
        } else {
            crate::boolean::boolean_op(&acc, &slab, crate::boolean::BoolOp::Union, None, op_id)?
        };
    }
    Ok(acc)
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
    even_thickness: bool,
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
        let z_avg =
            f.verts.iter().map(|&vi| mesh.verts[vi].z).sum::<f64>() / (f.verts.len().max(1) as f64);
        let all_bot = f
            .verts
            .iter()
            .all(|&vi| (mesh.verts[vi].z - bb.min.z).abs() < z_tol);
        let all_top = f
            .verts
            .iter()
            .all(|&vi| (mesh.verts[vi].z - bb.max.z).abs() < z_tol);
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

    let z_floor = if !bot_faces.is_empty() {
        Some(bb.min.z + inward)
    } else {
        None
    };
    let z_ceil = if !top_faces.is_empty() {
        Some(bb.max.z - inward)
    } else {
        None
    };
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
    let v_unit_side: Vec<Vec3> = v_norm.iter().map(|n| n.normalized()).collect();
    let even_mult_side: Vec<f64> = if even_thickness {
        solidify_even_multipliers(mesh, &side_faces, &v_unit_side)
    } else {
        vec![1.0; nv]
    };
    let mut v_disp_side = vec![Vec3::ZERO; nv];
    for vi in 0..nv {
        let n = v_unit_side[vi];
        if n.len_sq() < 1e-12 {
            continue;
        }
        if even_thickness {
            v_disp_side[vi] = n * (thickness * even_mult_side[vi]);
        } else {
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
        let (clipped, normals) = clip_and_cap_wall_z(
            &wall,
            &wall_orig_normals,
            &mut orig_to_wall,
            zf,
            true,
            bot_mat,
            op_id,
        )?;
        wall = clipped;
        wall_orig_normals = normals;
    }
    if let Some(zc) = z_ceil {
        let top_mat = mesh.faces[top_faces[0]].mat_id;
        let (clipped, normals) = clip_and_cap_wall_z(
            &wall,
            &wall_orig_normals,
            &mut orig_to_wall,
            zc,
            false,
            top_mat,
            op_id,
        )?;
        wall = clipped;
        let _ = normals;
    }

    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;

    let mut outer_map: Vec<Option<usize>> = vec![None; nv];
    let mut dir_count: std::collections::BTreeMap<(usize, usize), usize> =
        std::collections::BTreeMap::new();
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
    if crate::boolean::check_self_intersections(&out, 4_000_000)
        == crate::boolean::OverlapCheck::Overlap
    {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::mesh::Face;

    fn roof_strip(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> PolyMesh {
        // 3 columns along X x 3 cross-section points (y,z) = a (left), b (ridge), c (right).
        let mut mesh = PolyMesh::new();
        for x in [0.0f64, 1.0, 2.0] {
            for &(y, z) in &[a, b, c] {
                mesh.add_vert(Vec3::new(x, y, z));
            }
        }
        let idx = |xi: usize, ri: usize| xi * 3 + ri;
        for xi in 0..2 {
            // Left slope quad: A_i, A_i+1, B_i+1, B_i
            mesh.faces.push(Face::new(
                smallvec![idx(xi, 0), idx(xi + 1, 0), idx(xi + 1, 1), idx(xi, 1)],
                1,
                1,
            ));
            // Right slope quad: B_i, B_i+1, C_i+1, C_i (consistent winding)
            mesh.faces.push(Face::new(
                smallvec![idx(xi, 1), idx(xi + 2 - 1, 1), idx(xi + 1, 2), idx(xi, 2)],
                1,
                1,
            ));
        }
        mesh
    }

    fn find_vert(mesh: &PolyMesh, expect: Vec3) -> Option<usize> {
        mesh.verts
            .iter()
            .position(|&p| (p - expect).len() < 1e-9)
    }

    #[test]
    fn solidify_even_thickness_matches_blender_multiplier_on_asymmetric_ridge() {
        // Bent sheet: left slope drops 0.5 over 1.5, right drops 0.5 over 1.0,
        // and the right slope only covers x in [1,2]. At the ridge vertex x=1
        // the corner-angle weights are 2:1 (left:right), so the Blender
        // angle-weighted multiplier differs from the legacy min-dot miter.
        let mut mesh = PolyMesh::new();
        // Rows: A (left edge), B (ridge), C (right edge, x=1..2 only).
        for x in [0.0f64, 1.0, 2.0] {
            mesh.add_vert(Vec3::new(x, -1.5, 0.0)); // A: 0,1,2
        }
        for x in [0.0f64, 1.0, 2.0] {
            mesh.add_vert(Vec3::new(x, 0.0, 0.5)); // B: 3,4,5
        }
        mesh.add_vert(Vec3::new(1.0, 1.0, 0.0)); // C at x=1: 6
        mesh.add_vert(Vec3::new(2.0, 1.0, 0.0)); // C at x=2: 7
        // Left slope quads [A_i, A_{i+1}, B_{i+1}, B_i]
        mesh.faces.push(Face::new(smallvec![0, 1, 4, 3], 1, 1));
        mesh.faces.push(Face::new(smallvec![1, 2, 5, 4], 1, 1));
        // Right slope quad over x in [1,2] only: [B_1, B_2, C_2, C_1]
        mesh.faces.push(Face::new(smallvec![4, 5, 7, 6], 1, 1));

        let t = 0.1f64;
        // Independent oracle from the Blender formulas: slope normals, then
        // n_v = angle-weighted normal (weights pi, pi/2 at ridge x=1 since all
        // corners are right angles), m = weighted mean of 1/|cos(n_v . n_f)|.
        let bl = Vec3::new(0.0, -1.5, -0.5).normalized();
        let br = Vec3::new(0.0, 1.0, -0.5).normalized();
        let mut nl = Vec3::X.cross(bl).normalized();
        if nl.z < 0.0 {
            nl = -nl;
        }
        let mut nr = br.cross(Vec3::X).normalized();
        if nr.z < 0.0 {
            nr = -nr;
        }
        let nv = (nl * 2.0 + nr).normalized();
        let m = (2.0 / nv.dot(nl).abs() + 1.0 / nv.dot(nr).abs()) / 3.0;
        let ridge = Vec3::new(1.0, 0.0, 0.5);
        let expect_inner = ridge - nv * (t * m);
        let out = solidify_mesh_ex(&mesh, t, -1.0, false, true, false, 1).unwrap();
        assert!(
            find_vert(&out, expect_inner).is_some(),
            "even inner ridge at {expect_inner:?}; verts={:?}",
            out.verts
        );
        // Legacy clamped min-dot miter predicts a genuinely different point.
        let min_dot = nv.dot(nl).min(nv.dot(nr));
        let legacy = ridge - nv * (t * (1.0 / min_dot.max(0.45)).clamp(1.0, 2.2));
        assert!(
            (legacy - expect_inner).len() > 1e-3,
            "fixture must discriminate even vs legacy: legacy={legacy:?} even={expect_inner:?}"
        );
        let legacy_out = solidify_mesh_ex(&mesh, t, -1.0, false, false, false, 1).unwrap();
        assert!(find_vert(&legacy_out, expect_inner).is_none());
        assert!(find_vert(&legacy_out, legacy).is_some());
    }

    #[test]
    fn solidify_even_thickness_constant_on_symmetric_roof() {
        let mesh = roof_strip((-1.0, 0.0), (0.0, 1.0), (1.0, 0.0));
        let t = 0.1f64;
        let out = solidify_mesh_ex(&mesh, t, -1.0, false, true, false, 1).unwrap();
        // Inner ridge vertex: straight down by t*sqrt(2) from the apex.
        let inner = find_vert(&out, Vec3::new(1.0, 0.0, 1.0 - t * std::f64::consts::SQRT_2))
            .expect("inner ridge vertex");
        let p = out.verts[inner];
        // Perpendicular distances to both original slope planes equal t.
        let a0 = Vec3::new(0.0, -1.0, 0.0);
        let ridge0 = Vec3::new(0.0, 0.0, 1.0);
        let nl = Vec3::new(0.0, -1.0, 1.0).normalized();
        let nr = Vec3::new(0.0, 1.0, 1.0).normalized();
        let dl = ((p - a0).dot(nl)).abs();
        let dr = ((p - ridge0).dot(nr)).abs();
        assert!((dl - t).abs() < 1e-9, "left distance {dl}");
        assert!((dr - t).abs() < 1e-9, "right distance {dr}");
    }

    #[test]
    fn solidify_nonmanifold_splits_t_junctions_and_rejects_true_nonmanifold_edges() {
        // Audit K6 (Blender `MOD_solidify_nonmanifold.cc` subset): a sheet
        // whose left quad spans the T-junction vertex on its right edge.
        // Verts: 0:(0,0) 1:(2,0) 2:(2,2) 3:(0,2) 4:(2,1) 5:(3,0) 6:(3,1) 7:(3,2)
        let mut mesh = PolyMesh::new();
        for &(x, y) in &[
            (0.0, 0.0),
            (2.0, 0.0),
            (2.0, 2.0),
            (0.0, 2.0),
            (2.0, 1.0),
            (3.0, 0.0),
            (3.0, 1.0),
            (3.0, 2.0),
        ] {
            mesh.add_vert(Vec3::new(x, y, 0.0));
        }
        mesh.faces.push(Face::new(smallvec![0, 1, 2, 3], 1, 1));
        mesh.faces.push(Face::new(smallvec![1, 5, 6, 4], 1, 1));
        mesh.faces.push(Face::new(smallvec![4, 6, 7, 2], 1, 1));
        let out = solidify_mesh_nonmanifold(&mesh, 0.2, 0.0, false, 1).unwrap();
        let inv = crate::invariants::MeshInvariants::compute(&out);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "T-split solid must be watertight: {inv:?}");
        assert!((inv.volume.abs() - 1.2).abs() < 1e-6, "volume = area 6 * thickness 0.2: {}", inv.volume);
        // The direct 1-1 path cannot represent the T-junction: its
        // self-intersection guard rejects the fixture outright, which is
        // exactly the gap the non-manifold entry closes.
        let direct_err = solidify_mesh_ex(&mesh, 0.2, 0.0, false, false, false, 1).unwrap_err();
        assert!(direct_err.contains("self-intersecting"), "direct path guard: {direct_err}");
        // True non-manifold edge (three sheets meeting at a shared spine edge,
        // T-wall / 3-way fin): decomposes into manifold sheets, solidifies each,
        // and unions via exact IMesh boolean into a watertight closed solid!
        let mut nm_fin = PolyMesh::new();
        for &(x, y, z) in &[
            (0.0, 0.0, 0.0),
            (1.0, 0.0, 0.0),
            (1.0, 1.0, 0.0),
            (0.0, 1.0, 0.0),
            (1.0, -1.0, 0.0),
            (0.0, -1.0, 0.0),
            (1.0, 0.0, 1.0),
            (0.0, 0.0, 1.0),
        ] {
            nm_fin.add_vert(Vec3::new(x, y, z));
        }
        nm_fin.faces.push(Face::new(smallvec![0, 1, 2, 3], 1, 1));
        nm_fin.faces.push(Face::new(smallvec![0, 1, 4, 5], 1, 1));
        nm_fin.faces.push(Face::new(smallvec![0, 1, 6, 7], 1, 1));
        let fin_solid = solidify_mesh_nonmanifold(&nm_fin, 0.2, 0.0, false, 1)
            .expect("true non-manifold 3-way fin must solidify cleanly");
        let fin_inv = crate::invariants::MeshInvariants::compute(&fin_solid);
        assert!(
            fin_inv.watertight && fin_inv.non_manifold_edges == 0,
            "non-manifold 3-way fin solid must be watertight: {fin_inv:?}"
        );
        // Horizontal sheet [-1,1]x[0,1]x[-0.1,0.1] (vol 0.4) + vertical fin [0,1]x[-0.1,0.1]x[0,1]
        // minus overlap [0,1]x[-0.1,0.1]x[0,0.1] (vol 0.02) = 0.4 + 0.2 - 0.02 = 0.58.
        assert!(
            (fin_inv.volume.abs() - 0.58).abs() < 1e-4,
            "3-way fin solid exact volume 0.58, got {}",
            fin_inv.volume
        );
    }

    #[test]
    fn solidify_rim_crease_tags_rim_faces() {
        let mut mesh = PolyMesh::new();
        for &(x, y) in &[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            mesh.add_vert(Vec3::new(x, y, 0.0));
        }
        mesh.faces.push(Face::new(smallvec![0, 1, 2, 3], 1, 1));
        let creased = solidify_mesh_ex(&mesh, 0.1, 0.0, false, true, true, 1).unwrap();
        let rims: Vec<&Face> = creased.faces.iter().filter(|f| f.has_tag("rim")).collect();
        assert!(!rims.is_empty());
        assert!(rims.iter().all(|f| f.has_tag("rim_crease")));
        let plain = solidify_mesh_ex(&mesh, 0.1, 0.0, false, false, false, 1).unwrap();
        assert!(!plain.faces.iter().any(|f| f.has_tag("rim_crease")));
    }
}
