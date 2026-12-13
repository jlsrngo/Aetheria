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
    out.ensure_outward_winding();
    let inv = crate::invariants::MeshInvariants::compute(&out);
    if !(inv.watertight && inv.non_manifold_edges == 0 && !has_self_intersections(&out)) {
        let (repaired, _) = crate::repair::repair_topology(&out, weld_eps, 0.0, true, op_id);
        let rinv = crate::invariants::MeshInvariants::compute(&repaired);
        if rinv.watertight && rinv.non_manifold_edges == 0 && !has_self_intersections(&repaired) {
            return Ok(repaired);
        }
        return Err(format!("[CHECK] arrangement self-union: stitched result is not a clean solid ({} boundary, {} non-manifold edges); exact IMesh arrangement is needed for this input", inv.boundary_edges, inv.non_manifold_edges));
    }
    Ok(out)
}
