//! Arrangement-lite self-union (IMesh-adjacent scoped): split every
//! triangle by the planes of its intersecting partners (partner plane
//! plus the three partner-edge extrusion planes), keep fragments
//! where the generalized winding number transitions 0 <-> nonzero
//! across the fragment (the union boundary), and stitch them. This
//! resolves some single-component
//! self-crossings that the two-operand pipeline cannot (its result is
//! validated before acceptance and rejected explicitly on failure);
//! it is NOT a full exact-arithmetic IMesh arrangement (f64 splitting
//! with the kernel's exact orientation predicates used only inside the
//! overlap test, no GMP rationals, capped triangle count).
use super::prelude::*;
use super::*;
use smallvec::smallvec;

struct Frag {
    poly: PolyVerts,
    normal: Vec3,
}

fn dedupe_consecutive(poly: &mut PolyVerts) {
    let mut i = 0;
    while i + 1 < poly.len() {
        if (poly[i] - poly[i + 1]).len_sq() <= 1e-24 {
            poly.remove(i + 1);
        } else {
            i += 1;
        }
    }
    if poly.len() > 1 && (poly[0] - poly[poly.len() - 1]).len_sq() <= 1e-24 {
        poly.pop();
    }
}

/// Splits `poly` by plane `(n, w)` under the kernel `PLANE_EPS` band;
/// returns one piece when the plane does not strictly cut it.
fn split_by_plane(poly: PolyVerts, n: Vec3, w: f64, out: &mut Vec<PolyVerts>) {
    let m = poly.len();
    let mut has_pos = false;
    let mut has_neg = false;
    for &v in &poly {
        let d = n.dot(v) - w;
        if d > PLANE_EPS {
            has_pos = true;
        } else if d < -PLANE_EPS {
            has_neg = true;
        }
    }
    if !(has_pos && has_neg) {
        out.push(poly);
        return;
    }
    let mut front: PolyVerts = PolyVerts::with_capacity(m + 1);
    let mut back: PolyVerts = PolyVerts::with_capacity(m + 1);
    for i in 0..m {
        let a = poly[i];
        let b = poly[(i + 1) % m];
        let da = n.dot(a) - w;
        let db = n.dot(b) - w;
        if da >= -PLANE_EPS {
            front.push(a);
        }
        if da <= PLANE_EPS {
            back.push(a);
        }
        if (da > PLANE_EPS && db < -PLANE_EPS) || (da < -PLANE_EPS && db > PLANE_EPS) {
            let s = (da / (da - db)).clamp(0.0, 1.0);
            let p = a.lerp(b, s);
            front.push(p);
            back.push(p);
        }
    }
    for piece in [front, back] {
        if piece.len() >= 3 {
            let mut piece = piece;
            dedupe_consecutive(&mut piece);
            if piece.len() >= 3 {
                out.push(piece);
            }
        }
    }
}

fn split_frags_by_plane(frags: Vec<Frag>, n: Vec3, w: f64) -> Vec<Frag> {
    let mut out: Vec<Frag> = Vec::with_capacity(frags.len() + 1);
    for frag in frags {
        let normal = frag.normal;
        let mut pieces: Vec<PolyVerts> = Vec::new();
        split_by_plane(frag.poly, n, w, &mut pieces);
        for poly in pieces {
            out.push(Frag { poly, normal });
        }
    }
    out
}

/// Inserts vertices lying on face edges into those faces' loops
/// (T-junction elimination after arrangement stitching): neighboring
/// fragments split an edge at different points, which weld alone
/// cannot reconcile. Iterated until no T-junction remains.
fn split_t_junctions(mesh: &mut PolyMesh, tol: f64) {
    for _ in 0..4 {
        let nv = mesh.verts.len();
        let mut splits: std::collections::BTreeMap<(usize, usize), Vec<(f64, usize)>> =
            std::collections::BTreeMap::new();
        let mut edge_set: std::collections::BTreeSet<(usize, usize)> = std::collections::BTreeSet::new();
        for f in &mesh.faces {
            for k in 0..f.verts.len() {
                let a = f.verts[k];
                let b = f.verts[(k + 1) % f.verts.len()];
                if a != b && a < nv && b < nv {
                    edge_set.insert(if a < b { (a, b) } else { (b, a) });
                }
            }
        }
        for &(a, b) in &edge_set {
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
                if (av - ab * t).len() < tol {
                    splits.entry((a, b)).or_default().push((t, v));
                }
            }
        }
        if splits.is_empty() {
            return;
        }
        for list in splits.values_mut() {
            list.sort_by(|x, y| x.0.total_cmp(&y.0));
            list.dedup_by_key(|e| e.1);
        }
        for face in &mut mesh.faces {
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
                if let Some(list) = splits.get(&key) {
                    let ordered: Vec<(f64, usize)> = if a == key.0 {
                        list.clone()
                    } else {
                        list.iter().rev().map(|&(t, v)| (1.0 - t, v)).collect()
                    };
                    for (tab, v) in ordered {
                        if new_verts.last() == Some(&v) {
                            continue;
                        }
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
            if new_verts.len() > 1 && new_verts.first() == new_verts.last() {
                new_verts.pop();
                if has_uvs && !new_uvs.is_empty() {
                    new_uvs.pop();
                }
                if has_colors && !new_colors.is_empty() {
                    new_colors.pop();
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
    }
}

/// Fills planar boundary loops left by classification drops (fan from
/// the loop centroid, winding opposed to the directed boundary edges).
/// Non-planar or non-simple loops are left untouched (validation then
/// rejects the result explicitly).
fn fill_planar_boundary_loops(out: &mut PolyMesh, op_id: u32) {
    let extent = out.aabb().size().len().max(1e-12);
    let tol = 1e-6 * extent;
    for _ in 0..32 {
        // Directed boundary edges (as traversed by their sole face).
        let mut counts: std::collections::BTreeMap<(usize, usize), usize> =
            std::collections::BTreeMap::new();
        for f in &out.faces {
            for k in 0..f.verts.len() {
                let a = f.verts[k];
                let b = f.verts[(k + 1) % f.verts.len()];
                if a != b {
                    *counts.entry(if a < b { (a, b) } else { (b, a) }).or_insert(0) += 1;
                }
            }
        }
        let mut boundary: Vec<(usize, usize)> = Vec::new();
        for f in &out.faces {
            for k in 0..f.verts.len() {
                let a = f.verts[k];
                let b = f.verts[(k + 1) % f.verts.len()];
                let key = if a < b { (a, b) } else { (b, a) };
                if counts[&key] == 1 {
                    boundary.push((a, b));
                }
            }
        }
        if boundary.is_empty() {
            return;
        }
        let mut used = vec![false; boundary.len()];
        let mut filled_any = false;
        for si in 0..boundary.len() {
            if used[si] {
                continue;
            }
            // Walk a directed loop starting at boundary[si].
            let start = boundary[si].0;
            let mut lp: Vec<usize> = vec![boundary[si].0, boundary[si].1];
            used[si] = true;
            let mut closed = boundary[si].1 == start;
            while !closed {
                let cur = *lp.last().unwrap();
                let nxt = boundary
                    .iter()
                    .enumerate()
                    .find(|(bi, &(a, _))| a == cur && !used[*bi])
                    .map(|(bi, &(_, b))| (bi, b));
                match nxt {
                    Some((bi, nb)) => {
                        used[bi] = true;
                        if nb == start {
                            closed = true;
                        } else if lp.contains(&nb) {
                            break;
                        } else {
                            lp.push(nb);
                        }
                    }
                    None => break,
                }
            }
            if !closed || lp.len() < 3 {
                continue;
            }
            // Planarity via Newell normal of the loop.
            let mut n = Vec3::ZERO;
            for i in 0..lp.len() {
                n += out.verts[lp[i]].cross(out.verts[lp[(i + 1) % lp.len()]]);
            }
            if n.len_sq() <= 1e-24 {
                continue;
            }
            let n = n.normalized();
            let p0 = out.verts[lp[0]];
            if lp.iter().any(|&vi| (out.verts[vi] - p0).dot(n).abs() > tol) {
                continue;
            }
            let centroid = lp
                .iter()
                .map(|&vi| out.verts[vi])
                .fold(Vec3::ZERO, |acc, p| acc + p)
                * (1.0 / lp.len() as f64);
            let ci = out.add_vert(centroid);
            for i in 0..lp.len() {
                let a = lp[i];
                let b = lp[(i + 1) % lp.len()];
                out.add_face(smallvec![b, a, ci], op_id, None);
            }
            filled_any = true;
        }
        if !filled_any {
            return;
        }
    }
}

/// Arrangement-lite self-union: see module docs. Returns an explicit
/// error when the stitched result does not validate as a clean solid
/// without self-intersections (never a silently broken mesh).
pub(crate) fn arrange_self_union(mesh: &PolyMesh, op_id: u32) -> Result<PolyMesh, String> {
    let mut tris: Vec<Tri> = Vec::new();
    let mut tri_v: Vec<[usize; 3]> = Vec::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        for [a, b, c] in mesh.triangulate_face(fi) {
            if a == b || b == c || c == a {
                continue;
            }
            if let Some(t) = Tri::from_verts(mesh.verts[a], mesh.verts[b], mesh.verts[c], 0, f.lineage, f.mat_id, f.surface) {
                tris.push(t);
                tri_v.push([a, b, c]);
            }
        }
    }
    if tris.len() > 4000 {
        return Err(format!("[CHECK] arrangement self-union: {} triangles exceed the scoped cap (4000); use shell splitting instead", tris.len()));
    }
    if tris.len() < 4 {
        return Err("[CHECK] arrangement self-union: mesh too small".into());
    }
    let extent = mesh.aabb().size().len().max(1e-12);
    let bvh = TriBvh::build(&tris);
    let mut kept: Vec<Frag> = Vec::new();
    let mut hits: Vec<u32> = Vec::new();
    for i in 0..tris.len() {
        let ti = &tris[i];
        let mut frags: Vec<Frag> = vec![Frag {
            poly: ti.v.iter().copied().collect(),
            normal: ti.normal,
        }];
        hits.clear();
        bvh.query_aabb(&ti.aabb, 1e-6, &mut hits);
        for &j_u32 in &hits {
            let j = j_u32 as usize;
            if j == i {
                continue;
            }
            let vj = tri_v[j];
            let vi = tri_v[i];
            if vi.iter().any(|x| vj.contains(x)) {
                continue;
            }
            let tj = &tris[j];
            if !tris_overlap_3d(ti, tj, extent) {
                continue;
            }
            // Partner plane, then partner edge-extrusion planes.
            frags = split_frags_by_plane(frags, tj.normal, tj.w);
            for k in 0..3 {
                let ea = tj.v[k];
                let eb = tj.v[(k + 1) % 3];
                let dir = eb - ea;
                let ne = dir.cross(tj.normal);
                if ne.len_sq() <= 1e-18 {
                    continue;
                }
                let ne = ne.normalized();
                frags = split_frags_by_plane(frags, ne, ne.dot(ea));
            }
        }
        for frag in frags {
            let c = frag
                .poly
                .iter()
                .fold(Vec3::ZERO, |acc, p| acc + *p)
                * (1.0 / frag.poly.len().max(1) as f64);
            // Union boundary = fragments where winding transitions
            // between 0 and nonzero (sample both sides; internal walls
            // between winding-1 and winding-2 regions are dropped).
            let eps = 1e-5 * extent;
            let w_in = winding_number(&tris, c - frag.normal * eps);
            let w_out = winding_number(&tris, c + frag.normal * eps);
            if (w_in.abs() > 0.5) != (w_out.abs() > 0.5) {
                kept.push(frag);
            }
        }
    }
    if kept.is_empty() {
        return Err("[CHECK] arrangement self-union: no fragments survived winding classification".into());
    }
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.surfaces = mesh.surfaces.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    for frag in &kept {
        let idx: Vec<usize> = frag.poly.iter().map(|&p| out.add_vert(p)).collect();
        for w2 in 1..idx.len().saturating_sub(1) {
            out.add_face(smallvec![idx[0], idx[w2], idx[w2 + 1]], op_id, None);
        }
    }
    let weld_eps = (extent * 1e-6).clamp(1e-9, 1e-4);
    out.weld_and_clean(weld_eps);
    split_t_junctions(&mut out, weld_eps);
    fill_planar_boundary_loops(&mut out, op_id);
    out.ensure_outward_winding();
    let inv = crate::invariants::MeshInvariants::compute(&out);
    if !(inv.watertight && inv.non_manifold_edges == 0 && !has_self_intersections(&out)) {
        for tol in [weld_eps, weld_eps * 10.0, weld_eps * 100.0] {
            let (repaired, _) = crate::repair::repair_topology(&out, tol, 0.0, true, op_id);
            let rinv = crate::invariants::MeshInvariants::compute(&repaired);
            if rinv.watertight && rinv.non_manifold_edges == 0 && !has_self_intersections(&repaired) {
                return Ok(repaired);
            }
        }
        return Err(format!("[CHECK] arrangement self-union: stitched result is not a clean solid ({} boundary, {} non-manifold edges); exact IMesh arrangement is needed for this input", inv.boundary_edges, inv.non_manifold_edges));
    }
    Ok(out)
}
