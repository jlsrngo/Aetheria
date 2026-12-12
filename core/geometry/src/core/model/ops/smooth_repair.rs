//! Mesh operator: smooth_repair (`geometry::core::model::ops::smooth_repair`, parity G41 split).

use super::*;

/// Volume-preserving Taubin (lambda/mu) surface smoothing in place.
/// Pins boundary vertices on open shells so rims and holes never shrink.
pub fn taubin_smooth_in_place(mesh: &mut PolyMesh, iters: usize, lambda: f64, mu: f64) {
    if iters == 0 || mesh.verts.is_empty() || mesh.faces.is_empty() {
        return;
    }
    let nv = mesh.verts.len();
    let mut edge_counts: HashMap<(usize, usize), usize> = HashMap::new();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for f in &mesh.faces {
        let m = f.verts.len();
        if m < 3 {
            continue;
        }
        for i in 0..m {
            let a = f.verts[i];
            let b = f.verts[(i + 1) % m];
            if a >= nv || b >= nv || a == b {
                continue;
            }
            *edge_counts.entry(edge_key(a, b)).or_insert(0) += 1;
            adj[a].push(b);
            adj[b].push(a);
        }
    }
    for nbrs in &mut adj {
        nbrs.sort_unstable();
        nbrs.dedup();
    }
    let mut is_boundary = vec![false; nv];
    for (&(a, b), &cnt) in &edge_counts {
        if cnt < 2 {
            is_boundary[a] = true;
            is_boundary[b] = true;
        }
    }
    let mut buf = vec![Vec3::ZERO; nv];
    for _ in 0..iters {
        for &factor in &[lambda, mu] {
            for i in 0..nv {
                if is_boundary[i] || adj[i].is_empty() {
                    buf[i] = mesh.verts[i];
                    continue;
                }
                let mut avg = Vec3::ZERO;
                for &nb in &adj[i] {
                    avg = avg + mesh.verts[nb];
                }
                avg = avg * (1.0 / adj[i].len() as f64);
                buf[i] = mesh.verts[i] + (avg - mesh.verts[i]) * factor;
            }
            mesh.verts.copy_from_slice(&buf);
        }
    }
}

/// Repairs mesh topology via [`crate::repair::repair_topology`] (welding, duplicate/degenerate
/// removal, non-manifold fin pruning, pinch-vertex splitting, BFS winding harmonization, open-hole
/// capping, and outward winding) plus optional cotangent-Laplacian fairing (`smooth_iters`).
pub fn repair_mesh(
    mesh: &PolyMesh,
    weld_tol: f64,
    smooth_iters: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("repair: empty mesh".into());
    }
    if !weld_tol.is_finite() || weld_tol < 0.0 {
        return Err(format!("repair: weld tolerance must be finite and >= 0 (got {weld_tol})"));
    }
    let diag = mesh.aabb().size().len().max(1e-6);
    let tol = if weld_tol > 0.0 { weld_tol } else { diag * 1e-6 };
    let (mut repaired, _stats) = crate::repair::repair_topology(mesh, tol, 0.0, true, op_id);
    if repaired.faces.is_empty() {
        return Err("repair: all faces were degenerate".into());
    }
    if smooth_iters > 0 {
        let tau = (smooth_iters as f64 * 0.0025).clamp(0.001, 0.05);
        repaired = crate::repair::fair_mesh_cotangent(&repaired, tau, 40.0, true);
    }
    Ok(repaired)
}

/// Options controlling bridge loop alignment, segments, and direct merge mode
/// (Blender `bmo_bridge.cc`, §1A sub-kernel).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeOptions {
    pub segs: usize,
    pub profile: f64,
    pub use_merge: bool,
    pub merge_factor: f64,
    pub twist_offset: isize,
}

impl Default for BridgeOptions {
    fn default() -> Self {
        Self {
            segs: 1,
            profile: 0.0,
            use_merge: false,
            merge_factor: 0.5,
            twist_offset: 0,
        }
    }
}

/// Evaluates both forward and reversed orientations across all cyclic shifts of `loop_b`
/// to find the minimum squared chord-distance pairing to `loop_a`, then applies `twist_offset`.
fn best_loop_alignment(mesh: &PolyMesh, loop_a: &[usize], loop_b: &[usize], twist_offset: isize) -> Vec<usize> {
    let n = loop_a.len();
    let mut best_cost = f64::INFINITY;
    let mut best_seq = loop_b.to_vec();
    for rev in [false, true] {
        let mut cand: Vec<usize> = loop_b.to_vec();
        if rev {
            cand.reverse();
        }
        for shift in 0..n {
            let cost: f64 = (0..n)
                .map(|i| (mesh.verts[cand[(i + shift) % n]] - mesh.verts[loop_a[i]]).len_sq())
                .sum();
            if cost < best_cost {
                best_cost = cost;
                let mut rotated = cand.clone();
                rotated.rotate_left(shift);
                best_seq = rotated;
            }
        }
    }
    if n > 0 && twist_offset != 0 {
        let tw = twist_offset.rem_euclid(n as isize) as usize;
        best_seq.rotate_left(tw);
    }
    best_seq
}

fn emit_bridge_rings(
    out: &mut PolyMesh,
    loop_a: &[usize],
    loop_b: &[usize],
    norm_a: Vec3,
    norm_b: Vec3,
    cen_a: Vec3,
    cen_b: Vec3,
    opts: BridgeOptions,
    op_id: u32,
) {
    let n = loop_a.len();
    let segs = opts.segs.clamp(1, 32);
    let dist = (cen_b - cen_a).len().max(1e-6);
    let tang_scale = dist * 0.45;
    let ta = norm_a * tang_scale;
    let tb = (norm_b * -1.0) * tang_scale;

    let mut rings: Vec<Vec<usize>> = Vec::with_capacity(segs + 1);
    rings.push(loop_a.to_vec());
    for s in 1..segs {
        let t = s as f64 / segs as f64;
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        let bulge = (std::f64::consts::PI * t).sin() * opts.profile;
        let ring_center = cen_a * h00 + ta * h10 + cen_b * h01 + tb * h11;
        let mut ring = Vec::with_capacity(n);
        for i in 0..n {
            let pa = out.verts[loop_a[i]];
            let pb = out.verts[loop_b[i]];
            let base = pa * h00 + ta * h10 + pb * h01 + tb * h11;
            let radial = base - ring_center;
            let p = base + radial * bulge;
            ring.push(out.add_vert(p));
        }
        rings.push(ring);
    }
    rings.push(loop_b.to_vec());

    for s in 0..segs {
        let r0 = &rings[s];
        let r1 = &rings[s + 1];
        for i in 0..n {
            let j = (i + 1) % n;
            out.add_face(smallvec![r0[i], r0[j], r1[j], r1[i]], op_id, Some("bridge"));
        }
    }
    out.ensure_outward_winding();
}

fn merge_loop_pair(
    mesh: &PolyMesh,
    loop_a: &[usize],
    aligned_b: &[usize],
    merge_factor: f64,
    op_id: u32,
) -> PolyMesh {
    let f = merge_factor.clamp(0.0, 1.0);
    let mut out = mesh.clone();
    let mut remap: HashMap<usize, usize> = HashMap::with_capacity(loop_a.len());
    for (&a, &b) in loop_a.iter().zip(aligned_b.iter()) {
        let pa = mesh.verts[a];
        let pb = mesh.verts[b];
        out.verts[a] = pa + (pb - pa) * f;
        remap.insert(b, a);
    }
    let mut kept = Vec::with_capacity(out.faces.len());
    for mut face in out.faces.into_iter() {
        let mut dedup: SmallVec<[usize; 4]> = SmallVec::new();
        let mut changed = false;
        for &vi in &face.verts {
            let mvi = remap.get(&vi).copied().unwrap_or(vi);
            if mvi != vi {
                changed = true;
            }
            if dedup.last().copied() != Some(mvi) {
                dedup.push(mvi);
            }
        }
        if dedup.len() > 1 && dedup.first() == dedup.last() {
            dedup.pop();
        }
        if dedup.len() >= 3 {
            if changed {
                face.op_id = op_id;
            }
            face.verts = dedup;
            kept.push(face);
        }
    }
    out.faces = kept;
    out.compact_unused_verts();
    out.ensure_outward_winding();
    out
}

/// Bridges two vertex loops directly with optimal rotation/direction matching
/// (`bm_bridge_best_rotation`) and optional direct loop merge (`use_merge`).
pub fn bridge_edge_loops(
    mesh: &PolyMesh,
    loop_a: &[usize],
    loop_b: &[usize],
    opts: BridgeOptions,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !opts.profile.is_finite() || !opts.merge_factor.is_finite() {
        return Err("[CHECK] bridge_edge_loops: profile and merge_factor must be finite".into());
    }
    if loop_a.len() < 3 || loop_a.len() != loop_b.len() {
        return Err(format!(
            "[CHECK] bridge_edge_loops: loops must be >= 3 and equal length (got {} vs {})",
            loop_a.len(),
            loop_b.len()
        ));
    }
    let nv = mesh.verts.len();
    if loop_a.iter().chain(loop_b.iter()).any(|&v| v >= nv) {
        return Err("[CHECK] bridge_edge_loops: loop vertex index out of range".into());
    }
    if loop_a.iter().any(|v| loop_b.contains(v)) {
        return Err("[CHECK] bridge_edge_loops: loops must be disjoint".into());
    }

    let aligned_b = best_loop_alignment(mesh, loop_a, loop_b, opts.twist_offset);
    if opts.use_merge {
        return Ok(merge_loop_pair(mesh, loop_a, &aligned_b, opts.merge_factor, op_id));
    }

    let centroid = |lp: &[usize]| -> Vec3 {
        lp.iter().fold(Vec3::ZERO, |acc, &vi| acc + mesh.verts[vi]) * (1.0 / lp.len() as f64)
    };
    let cen_a = centroid(loop_a);
    let cen_b = centroid(&aligned_b);
    let span = (cen_b - cen_a).normalized();
    let mut out = mesh.clone();
    emit_bridge_rings(&mut out, loop_a, &aligned_b, span, -span, cen_a, cen_b, opts, op_id);
    Ok(out)
}

/// Bridges two disjoint selected faces/regions with full [`BridgeOptions`].
pub fn bridge_face_loops_ex(
    mesh: &PolyMesh,
    sel_a: &FaceSelector,
    sel_b: &FaceSelector,
    opts: BridgeOptions,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !opts.profile.is_finite() || !opts.merge_factor.is_finite() {
        return Err("[CHECK] bridge: profile and merge_factor must be finite".into());
    }
    let faces_a = sel_a.select(mesh);
    let faces_b = sel_b.select(mesh);
    if faces_a.is_empty() || faces_b.is_empty() {
        return Err("bridge: both face selectors must match at least one face".into());
    }
    let set_a: HashSet<usize> = faces_a.iter().copied().collect();
    let set_b: HashSet<usize> = faces_b.iter().copied().collect();
    if set_a.iter().any(|f| set_b.contains(f)) {
        return Err("bridge: selected face sets A and B must be disjoint".into());
    }

    let extract_boundary_loop = |face_ids: &[usize]| -> Result<(Vec<usize>, Vec3, Vec3), String> {
        let mut dir_edges: HashMap<(usize, usize), usize> = HashMap::new();
        let mut n_sum = Vec3::ZERO;
        let mut c_sum = Vec3::ZERO;
        let mut area_sum = 0.0;
        for &fi in face_ids {
            let area = mesh.face_area(fi).max(1e-12);
            n_sum = n_sum + mesh.face_normal(fi) * area;
            c_sum = c_sum + mesh.face_centroid(fi) * area;
            area_sum += area;
            let vs = &mesh.faces[fi].verts;
            for i in 0..vs.len() {
                let u = vs[i];
                let v = vs[(i + 1) % vs.len()];
                if let Some(rev) = dir_edges.get_mut(&(v, u)) {
                    if *rev > 0 {
                        *rev -= 1;
                        if *rev == 0 {
                            dir_edges.remove(&(v, u));
                        }
                        continue;
                    }
                }
                *dir_edges.entry((u, v)).or_insert(0) += 1;
            }
        }
        let mut next_map: HashMap<usize, usize> = HashMap::new();
        for (&(u, v), &cnt) in &dir_edges {
            if cnt > 0 {
                next_map.insert(u, v);
            }
        }
        if next_map.len() < 3 {
            return Err("bridge: selected region has no valid boundary loop".into());
        }
        let start = *next_map.keys().min().ok_or("bridge: empty boundary")?;
        let mut lp = Vec::with_capacity(next_map.len());
        let mut cur = start;
        for _ in 0..next_map.len() {
            lp.push(cur);
            cur = *next_map.get(&cur).ok_or("bridge: disconnected boundary loop")?;
        }
        if cur != start {
            return Err("bridge: selected region must have a single closed boundary loop".into());
        }
        let normal = n_sum.normalized();
        let centroid = c_sum * (1.0 / area_sum.max(1e-12));
        Ok((lp, normal, centroid))
    };

    let (loop_a, norm_a, cen_a) = extract_boundary_loop(&faces_a)?;
    let (loop_b, norm_b, cen_b) = extract_boundary_loop(&faces_b)?;
    if loop_a.len() != loop_b.len() {
        return Err(format!(
            "bridge: boundary loops must have equal vertex counts (got {} vs {})",
            loop_a.len(),
            loop_b.len()
        ));
    }

    let aligned_b = best_loop_alignment(mesh, &loop_a, &loop_b, opts.twist_offset);
    let mut out = mesh.clone();
    out.faces = out
        .faces
        .into_iter()
        .enumerate()
        .filter(|(fi, _)| !set_a.contains(fi) && !set_b.contains(fi))
        .map(|(_, f)| f)
        .collect();

    if opts.use_merge {
        return Ok(merge_loop_pair(&out, &loop_a, &aligned_b, opts.merge_factor, op_id));
    }

    emit_bridge_rings(&mut out, &loop_a, &aligned_b, norm_a, norm_b, cen_a, cen_b, opts, op_id);
    Ok(out)
}

/// Bridges two disjoint selected faces/regions with a smooth multi-segment watertight tube,
/// removing the interior cap faces and stitching intermediate rings with optional radial bulge (`profile`).
pub fn bridge_face_loops(
    mesh: &PolyMesh,
    sel_a: &FaceSelector,
    sel_b: &FaceSelector,
    segs: usize,
    profile: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    bridge_face_loops_ex(
        mesh,
        sel_a,
        sel_b,
        BridgeOptions {
            segs,
            profile,
            ..Default::default()
        },
        op_id,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_edge_loops_aligns_best_rotation_and_supports_merge() {
        // Two separated cubes: extract bottom-facing +Z loops? Better: two open square tubes
        // or two boxes bridged face-to-face and direct-loop merged.
        let mut m = PolyMesh::new();
        // Tube A: bottom z=0, top z=1 (4 verts at z=0, 4 at z=1)
        let sq = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        for &(x, y) in &sq {
            m.add_vert(Vec3::new(x, y, 0.0));
        }
        for &(x, y) in &sq {
            m.add_vert(Vec3::new(x, y, 1.0));
        }
        for i in 0..4 {
            let j = (i + 1) % 4;
            m.add_face(smallvec![i, j, 4 + j, 4 + i], 1, None);
        }
        // Bottom cap on A, top cap on B (tube B at z=3..4)
        m.add_face(smallvec![0, 3, 2, 1], 1, None);
        for &(x, y) in &sq {
            m.add_vert(Vec3::new(x, y, 3.0));
        }
        for &(x, y) in &sq {
            m.add_vert(Vec3::new(x, y, 4.0));
        }
        for i in 0..4 {
            let j = (i + 1) % 4;
            m.add_face(smallvec![8 + i, 8 + j, 12 + j, 12 + i], 1, None);
        }
        m.add_face(smallvec![12, 13, 14, 15], 1, None);

        // Pass loop_b intentionally rotated by 2 and reversed to test bm_bridge_best_rotation!
        let loop_a = [4, 5, 6, 7];
        let loop_b_scrambled = [9, 8, 11, 10];
        let bridged = bridge_edge_loops(
            &m,
            &loop_a,
            &loop_b_scrambled,
            BridgeOptions {
                segs: 3,
                profile: 0.0,
                use_merge: false,
                ..Default::default()
            },
            5,
        )
        .unwrap();
        let inv = crate::invariants::MeshInvariants::compute(&bridged);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
        // Untwisted bridge matches X/Y coordinates straight along Z -> total XY chord span = 0.
        let bridge_area: f64 = (0..bridged.faces.len())
            .filter(|&fi| bridged.faces[fi].has_tag("bridge"))
            .map(|fi| bridged.face_area(fi))
            .sum();
        // Each of the 4 sides is width=2, height=2 => total area = 16.0 (twisted would be > 18).
        assert!((bridge_area - 16.0).abs() < 1e-6, "untwisted bridge area {bridge_area}");

        // Direct merge mode collapses loop_b into loop_a cleanly.
        let merged = bridge_edge_loops(
            &m,
            &loop_a,
            &loop_b_scrambled,
            BridgeOptions {
                use_merge: true,
                merge_factor: 0.5,
                ..Default::default()
            },
            6,
        )
        .unwrap();
        assert_eq!(merged.verts.len(), m.verts.len() - 4);
        let inv_m = crate::invariants::MeshInvariants::compute(&merged);
        assert!(inv_m.watertight && inv_m.non_manifold_edges == 0, "{inv_m:?}");
    }
}
