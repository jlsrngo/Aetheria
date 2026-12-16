//! Point-in-solid classification, keep decisions, and fragment emission.
use super::prelude::*;
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Loc {
    Outside,
    Inside,
    CoplanarSame,
    CoplanarOpp,
}

pub(crate) fn classify_point_vs_mesh(
    p: Vec3,
    n_p: Vec3,
    other_tris: &[Tri],
    other_bvh: &TriBvh,
    local_cands: &[u32],
    coplanar_eps: f64,
) -> Loc {
    // Check if `p` lies on a coplanar triangle of `other`, by the normal test `subdivide_tri_local`
    // splits with: a nearly parallel pair it cut along their crossing line is classified by winding
    // on both sides of it, never as coplanar on the fragments that happen to lie within `coplanar_eps` of it.
    for &ci in local_cands {
        let tb = &other_tris[ci as usize];
        let dn = n_p.dot(tb.normal);
        if dn.abs() > 1.0 - 1e-6
            && (tb.normal.dot(p) - tb.w).abs() < coplanar_eps
            && point_in_tri_3d(p, tb)
        {
            return if dn > 0.0 {
                Loc::CoplanarSame
            } else {
                Loc::CoplanarOpp
            };
        }
    }
    if other_bvh.point_inside(other_tris, p) {
        Loc::Inside
    } else {
        Loc::Outside
    }
}

/// Decide whether a fragment from side A (is_a=true) or side B (is_a=false) is kept,
/// and whether its winding should be flipped.
#[inline]
pub(crate) fn keep_decision(op: BoolOp, is_a: bool, loc: Loc) -> Option<bool> {
    match (op, is_a, loc) {
        // Union: keep A outside B (plus coplanar-same on A); keep B strictly outside A
        (BoolOp::Union, true, Loc::Outside | Loc::CoplanarSame) => Some(false),
        (BoolOp::Union, false, Loc::Outside) => Some(false),

        // Difference (A - B): keep A outside B (plus coplanar-opp on A); keep B inside A (flipped!)
        (BoolOp::Difference, true, Loc::Outside | Loc::CoplanarOpp) => Some(false),
        (BoolOp::Difference, false, Loc::Inside) => Some(true),

        // Intersect (A âˆ© B): keep A inside B (plus coplanar-same on A); keep B strictly inside A
        (BoolOp::Intersect, true, Loc::Inside | Loc::CoplanarSame) => Some(false),
        (BoolOp::Intersect, false, Loc::Inside) => Some(false),

        _ => None,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "boolean polygon fan emission threads face provenance, material, and analytic surface"
)]
pub(crate) fn emit_poly_tris(
    poly: &PolyVerts,
    normal: Vec3,
    flip: bool,
    tag_idx: u32,
    lineage: LineageId,
    mat_id: u16,
    surface: Option<SurfaceRef>,
    out: &mut Vec<OutTri>,
) {
    let surface = if flip {
        surface.map(SurfaceRef::flipped)
    } else {
        surface
    };
    // Deduplicate & drop strictly collinear boundary points
    let mut pts: PolyVerts = SmallVec::with_capacity(poly.len());
    for &v in poly {
        if pts.last().is_none_or(|&prev| (v - prev).len_sq() > 1e-14) {
            pts.push(v);
        }
    }
    while pts.len() > 1
        && pts
            .first()
            .zip(pts.last())
            .is_some_and(|(&first, &last)| (first - last).len_sq() <= 1e-14)
    {
        pts.pop();
    }
    let mut changed = true;
    while changed && pts.len() >= 3 {
        changed = false;
        let n = pts.len();
        for i in 0..n {
            let prev = pts[(i + n - 1) % n];
            let curr = pts[i];
            let next = pts[(i + 1) % n];
            let seg = next - prev;
            let sl = seg.len();
            let h = if sl > 1e-12 {
                (curr - prev).cross(seg).len() / sl
            } else {
                0.0
            };
            if h < 1e-7 {
                pts.remove(i);
                changed = true;
                break;
            }
        }
    }
    if pts.len() < 3 {
        return;
    }
    if pts.len() == 3 {
        let (a, b, c) = if flip {
            (pts[0], pts[2], pts[1])
        } else {
            (pts[0], pts[1], pts[2])
        };
        let area2 = (b - a).cross(c - a).len();
        let max_e = (b - a)
            .len()
            .max((c - b).len())
            .max((a - c).len())
            .max(1e-12);
        if area2 / max_e > 1e-8 {
            out.push(OutTri {
                v: [a, b, c],
                tag_idx,
                lineage,
                mat_id,
                surface,
            });
        }
        return;
    }
    // Max-min-height ear triangulation of convex polygon
    while pts.len() > 3 {
        let k = pts.len();
        let mut best_i = 0;
        let mut best_h = -1.0f64;
        for i in 0..k {
            let a = pts[(i + k - 1) % k];
            let b = pts[i];
            let c = pts[(i + 1) % k];
            let cross = (b - a).cross(c - a);
            if cross.dot(normal) <= 0.0 {
                continue;
            }
            let area2 = cross.len();
            let max_e = (b - a)
                .len()
                .max((c - b).len())
                .max((a - c).len())
                .max(1e-12);
            let h = area2 / max_e;
            if h > best_h {
                best_h = h;
                best_i = i;
            }
        }
        let a = pts[(best_i + k - 1) % k];
        let b = pts[best_i];
        let c = pts[(best_i + 1) % k];
        if best_h > 1e-8 {
            let v = if flip { [a, c, b] } else { [a, b, c] };
            out.push(OutTri {
                v,
                tag_idx,
                lineage,
                mat_id,
                surface,
            });
        }
        pts.remove(best_i);
    }
    let (a, b, c) = if flip {
        (pts[0], pts[2], pts[1])
    } else {
        (pts[0], pts[1], pts[2])
    };
    let area2 = (b - a).cross(c - a).len();
    let max_e = (b - a)
        .len()
        .max((c - b).len())
        .max((a - c).len())
        .max(1e-12);
    if area2 / max_e > 1e-8 {
        out.push(OutTri {
            v: [a, b, c],
            tag_idx,
            lineage,
            mat_id,
            surface,
        });
    }
}

pub(crate) fn intern_tags(
    tags: &SmallVec<[String; 2]>,
    extra_tag: Option<&str>,
    tag_table: &mut Vec<SmallVec<[String; 2]>>,
) -> u32 {
    // Fast-path lookup against existing unique tag sets (typically only 4-10 per mesh!)
    let Some(et) = extra_tag else {
        if let Some(pos) = tag_table
            .iter()
            .position(|existing| existing.as_slice() == tags.as_slice())
        {
            return pos as u32;
        }
        let id = tag_table.len() as u32;
        tag_table.push(tags.clone());
        return id;
    };
    let has_et = tags.iter().any(|x| x == et);
    if has_et {
        if let Some(pos) = tag_table
            .iter()
            .position(|existing| existing.as_slice() == tags.as_slice())
        {
            return pos as u32;
        }
        let id = tag_table.len() as u32;
        tag_table.push(tags.clone());
        return id;
    }
    let mut full = tags.clone();
    full.push(et.to_string());
    if let Some(pos) = tag_table
        .iter()
        .position(|existing| existing.as_slice() == full.as_slice())
    {
        return pos as u32;
    }
    let id = tag_table.len() as u32;
    tag_table.push(full);
    id
}

pub(crate) fn extract_tris(
    mesh: &PolyMesh,
    extra_tag: Option<&str>,
    mat_remap: &[u16],
    surf_offset: u32,
    tag_table: &mut Vec<SmallVec<[String; 2]>>,
) -> Vec<Tri> {
    let mut out = Vec::with_capacity(mesh.faces.len() * 2);
    for (fi, f) in mesh.faces.iter().enumerate() {
        let tid = intern_tags(&f.tags, extra_tag, tag_table);
        let mid = if mat_remap.is_empty() {
            f.mat_id
        } else {
            mat_remap.get(f.mat_id as usize).copied().unwrap_or(0)
        };
        let surf = f
            .surface
            .map(|sr| SurfaceRef::new(sr.id + surf_offset, sr.same_sense));
        for [a, b, c] in mesh.triangulate_face(fi) {
            if let Some(tri) = Tri::from_verts(
                mesh.verts[a],
                mesh.verts[b],
                mesh.verts[c],
                tid,
                f.lineage,
                mid,
                surf,
            ) {
                out.push(tri);
            }
        }
    }
    out
}

pub(crate) fn process_csg_side(
    src_tris: &[Tri],
    other_tris: &[Tri],
    other_bvh: &TriBvh,
    op: BoolOp,
    is_a: bool,
    tol: &BoolTolerances,
) -> Vec<OutTri> {
    let mut out_tris: Vec<OutTri> = Vec::with_capacity(src_tris.len());
    let mut cands: Vec<u32> = Vec::with_capacity(32);
    let mut scratch_a: Vec<(PolyVerts, Aabb)> = Vec::with_capacity(16);
    let mut scratch_b: Vec<(PolyVerts, Aabb)> = Vec::with_capacity(16);
    let mut cuts: Vec<CutPlane> = Vec::with_capacity(16);
    let mut coplanar_cands: Vec<u32> = Vec::with_capacity(8);
    let root_bb = other_bvh.root_aabb;

    for t in src_tris {
        // Ultra-fast root-AABB rejection: guaranteed strictly outside opposing solid -> zero BVH/ray work!
        if !t.aabb.overlaps(&root_bb, tol.coplanar_eps) {
            if let Some(flip) = keep_decision(op, is_a, Loc::Outside) {
                let v = if flip { [t.v[0], t.v[2], t.v[1]] } else { t.v };
                let surface = if flip {
                    t.surface.map(SurfaceRef::flipped)
                } else {
                    t.surface
                };
                out_tris.push(OutTri {
                    v,
                    tag_idx: t.tag_idx,
                    lineage: t.lineage,
                    mat_id: t.mat_id,
                    surface,
                });
            }
            continue;
        }
        other_bvh.query_aabb(&t.aabb, tol.coplanar_eps, &mut cands);
        if cands.is_empty() {
            let loc = if other_bvh.point_inside(other_tris, t.centroid) {
                Loc::Inside
            } else {
                Loc::Outside
            };
            if let Some(flip) = keep_decision(op, is_a, loc) {
                let v = if flip { [t.v[0], t.v[2], t.v[1]] } else { t.v };
                let surface = if flip {
                    t.surface.map(SurfaceRef::flipped)
                } else {
                    t.surface
                };
                out_tris.push(OutTri {
                    v,
                    tag_idx: t.tag_idx,
                    lineage: t.lineage,
                    mat_id: t.mat_id,
                    surface,
                });
            }
            continue;
        }
        subdivide_tri_local(
            t,
            &cands,
            other_tris,
            &mut scratch_a,
            &mut scratch_b,
            &mut cuts,
            &mut coplanar_cands,
            tol,
        );
        if scratch_a.is_empty() {
            // No cutting plane intersected `t` — classify `t.centroid` directly without polygon emission
            let loc = classify_point_vs_mesh(
                t.centroid,
                t.normal,
                other_tris,
                other_bvh,
                &coplanar_cands,
                tol.coplanar_eps,
            );
            if let Some(flip) = keep_decision(op, is_a, loc) {
                let v = if flip { [t.v[0], t.v[2], t.v[1]] } else { t.v };
                let surface = if flip {
                    t.surface.map(SurfaceRef::flipped)
                } else {
                    t.surface
                };
                out_tris.push(OutTri {
                    v,
                    tag_idx: t.tag_idx,
                    lineage: t.lineage,
                    mat_id: t.mat_id,
                    surface,
                });
            }
            continue;
        }
        for (poly, _) in &scratch_a {
            let mut c = Vec3::ZERO;
            for &v in poly {
                c += v;
            }
            c = c / (poly.len() as f64);
            let loc = classify_point_vs_mesh(
                c,
                t.normal,
                other_tris,
                other_bvh,
                &coplanar_cands,
                tol.coplanar_eps,
            );
            if let Some(flip) = keep_decision(op, is_a, loc) {
                emit_poly_tris(
                    poly,
                    t.normal,
                    flip,
                    t.tag_idx,
                    t.lineage,
                    t.mat_id,
                    t.surface,
                    &mut out_tris,
                );
            }
        }
    }
    // Audit B12 residual: drop interior-interface fragments whose
    // both sides lie inside this operand's own winding solid
    // (same-winding nested shells). Per-tri keep decisions vs the
    // other operand cannot see these; the exact solver drops them
    // via cell winding. Coincident boundary surfaces survive (one
    // side is outside the own solid).
    if src_tris.len() > 1 {
        let own_bvh = TriBvh::build(src_tris);
        let mut lo = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut hi = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for t in src_tris {
            lo = lo.min(t.aabb.min);
            hi = hi.max(t.aabb.max);
        }
        let eps = (hi - lo).len().max(1e-12) * 1e-6;
        out_tris.retain(|ot| {
            let (a, b, c) = (ot.v[0], ot.v[1], ot.v[2]);
            let n = (b - a).cross(c - a);
            let nl = n.len();
            if nl < 1e-18 {
                return true;
            }
            let nu = n / nl;
            let cen = (a + b + c) / 3.0;
            let inside_in = own_bvh.point_inside(src_tris, cen - nu * eps);
            let inside_out = own_bvh.point_inside(src_tris, cen + nu * eps);
            !(inside_in && inside_out)
        });
    }
    out_tris
}
