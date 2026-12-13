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
    /// Reverse the polygon at emission so its normal points out of
    /// the winding solid (set by two-sided winding classification).
    flip: bool,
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
            out.push(Frag { poly, normal, flip: false });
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
/// Fills planar boundary loops left by classification drops.
/// Loop extraction pairs incoming/outgoing boundary edges at each
/// vertex by turning angle around the vertex normal (handles
/// figure-eight junctions at crossing points), then ear-clips the
/// loop in its Newell plane. Non-planar loops are left untouched
/// (validation then rejects the result explicitly).
fn fill_planar_boundary_loops(out: &mut PolyMesh, op_id: u32) {
    let extent = out.aabb().size().len().max(1e-12);
    let tol = 1e-6 * extent;
    // Vertex normals from incident faces (for loop pairing angles).
    let mut vnorm = vec![Vec3::ZERO; out.verts.len()];
    for fi in 0..out.faces.len() {
        let n = out.face_normal(fi);
        for &vi in &out.faces[fi].verts {
            if vi < vnorm.len() {
                vnorm[vi] += n;
            }
        }
    }
    for _ in 0..32 {
        let mut counts: std::collections::BTreeMap<(usize, usize), usize> = std::collections::BTreeMap::new();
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
                if a != b && counts[&key] == 1 {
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
            let start = boundary[si].0;
            let mut lp: Vec<usize> = vec![boundary[si].0, boundary[si].1];
            used[si] = true;
            let mut closed = boundary[si].1 == start;
            while !closed {
                let head = *lp.last().unwrap();
                let prev = lp[lp.len() - 2];
                let din = out.verts[head] - out.verts[prev];
                let mut best: Option<(usize, f64, usize)> = None;
                for (bi, &(a, b)) in boundary.iter().enumerate() {
                    if a != head || used[bi] {
                        continue;
                    }
                    let n = if head < vnorm.len() && vnorm[head].len_sq() > 1e-24 {
                        vnorm[head].normalized()
                    } else {
                        Vec3::Z
                    };
                    let df = out.verts[b] - out.verts[head];
                    let ref_dir = -din.normalized();
                    let w_axis = n.cross(ref_dir);
                    let mut ang = df.dot(w_axis).atan2(df.dot(ref_dir));
                    if ang <= 1e-9 {
                        ang += std::f64::consts::TAU;
                    }
                    if best.as_ref().map_or(true, |&(_, ba, _)| ang < ba) {
                        best = Some((bi, ang, b));
                    }
                }
                match best {
                    Some((bi, _, nb)) => {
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
            let u_axis = (out.verts[lp[1]] - p0).cross(n);
            if u_axis.len_sq() <= 1e-24 {
                continue;
            }
            let u_axis = u_axis.normalized();
            let v_axis = n.cross(u_axis).normalized();
            let pts2d: Vec<Vec3> = lp
                .iter()
                .map(|&vi| {
                    let d = out.verts[vi] - p0;
                    Vec3::new(d.dot(u_axis), d.dot(v_axis), 0.0)
                })
                .collect();
            let tris = crate::grease_pencil::triangulate_fill(&pts2d);
            if tris.is_empty() {
                continue;
            }
            for t in tris {
                // Fill tris wind opposite the directed boundary loop.
                out.add_face(smallvec![lp[t[0]], lp[t[2]], lp[t[1]]], op_id, None);
            }
            filled_any = true;
        }
        if !filled_any {
            return;
        }
    }
}

/// Acceptance for arrangement results: closed (no boundary),
/// non-degenerate volume, no self-intersections. Non-manifold edges
/// are allowed only with exactly 4 incident faces (two shells
/// touching at that edge, as in a bowtie prism's center seam).
pub(crate) fn arrangement_acceptable(m: &PolyMesh) -> bool {
    let inv = crate::invariants::MeshInvariants::compute(m);
    if inv.boundary_edges > 0 || inv.volume.abs() <= 1e-12 || has_self_intersections(m) {
        return false;
    }
    let mut counts: std::collections::BTreeMap<(usize, usize), usize> = std::collections::BTreeMap::new();
    for f in &m.faces {
        for k in 0..f.verts.len() {
            let a = f.verts[k];
            let b = f.verts[(k + 1) % f.verts.len()];
            if a != b {
                *counts.entry(if a < b { (a, b) } else { (b, a) }).or_insert(0) += 1;
            }
        }
    }
    counts.values().all(|&c| c == 2 || c == 4)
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
            flip: false,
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
            let eps = 1e-9 * extent;
            let w_in = winding_number(&tris, c - frag.normal * eps);
            let w_out = winding_number(&tris, c + frag.normal * eps);
            if (w_in.abs() > 0.5) != (w_out.abs() > 0.5) {
                let mut frag = frag;
                frag.flip = w_in.abs() <= 0.5;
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
    #[cfg(test)]
    {
        let (mut vf, mut vn) = (0.0f64, 0.0f64);
        for frag in &kept {
            let mut s = 0.0f64;
            let p = &frag.poly;
            for w in 1..p.len().saturating_sub(1) {
                s += p[0].dot(p[w].cross(p[w + 1])) / 6.0;
            }
            if frag.flip { vf += s; } else { vn += s; }
        }
        eprintln!("FLIPDBG vol_if_flipped={vf} vol_if_not={vn} kept={}", kept.len());
    }
    for frag in &kept {
        let mut poly = frag.poly.clone();
        if frag.flip {
            poly.reverse();
        }
        let idx: Vec<usize> = poly.iter().map(|&p| out.add_vert(p)).collect();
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
    #[cfg(test)]
    {
        eprintln!("INITDBG wt={} nm={} bnd={} vol={} selfx={} acceptable={}", inv.watertight, inv.non_manifold_edges, inv.boundary_edges, inv.volume, has_self_intersections(&out), arrangement_acceptable(&out));
        let mut ec: std::collections::BTreeMap<(usize, usize), usize> = std::collections::BTreeMap::new();
        for f in &out.faces { for k in 0..f.verts.len() { let a = f.verts[k]; let b = f.verts[(k + 1) % f.verts.len()]; if a != b { *ec.entry(if a < b { (a, b) } else { (b, a) }).or_insert(0) += 1; } } }
        for (&(a, b), &c) in ec.iter().filter(|(_, &c)| c == 1) { eprintln!("BNDDBG {:?} -> {:?}", out.verts[a], out.verts[b]); }
    }
    if !arrangement_acceptable(&out) {
        // Repair candidates must preserve the stitched volume closely;
        // hole-filling across lobes can close the mesh with wrong
        // surface (measured: bowtie volume 2 -> 1/6 through repair).
        let ref_vol = inv.volume.abs();
        for tol in [weld_eps, weld_eps * 10.0, weld_eps * 100.0] {
            let (repaired, _) = crate::repair::repair_topology(&out, tol, 0.0, true, op_id);
            let rinv = crate::invariants::MeshInvariants::compute(&repaired);
            let vol_ok = ref_vol <= 1e-12 || (rinv.volume.abs() - ref_vol).abs() <= 0.01 * ref_vol;
            if vol_ok && arrangement_acceptable(&repaired) {
                return Ok(repaired);
            }
        }
        return Err(format!("[CHECK] arrangement self-union: stitched result is not a clean solid ({} boundary, {} non-manifold edges); exact IMesh arrangement is needed for this input", inv.boundary_edges, inv.non_manifold_edges));
    }
    Ok(out)
}
