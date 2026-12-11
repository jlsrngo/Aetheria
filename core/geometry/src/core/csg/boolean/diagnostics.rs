//! Actionable diagnostics for failed boolean operations.
use super::prelude::*;
use super::*;

/// Detect coplanar/grazing axis-aligned bounding planes between two boolean operands and return a concrete edit hint.
pub fn diagnose_boolean_pair(a: &PolyMesh, b: &PolyMesh, op: BoolOp) -> Option<String> {
    let (bb_a, bb_b) = (a.aabb(), b.aabb());
    if !bb_a.is_valid() || !bb_b.is_valid() {
        return None;
    }
    let ext = bb_a.max.max(bb_b.max) - bb_a.min.min(bb_b.min);
    let scale = ext.x.max(ext.y).max(ext.z).max(1e-9);
    let tol = 1e-4 * scale;
    let delta = (0.02 * scale).clamp(1e-3, 1.0);
    let axes = ['x', 'y', 'z'];
    let a_min = [bb_a.min.x, bb_a.min.y, bb_a.min.z];
    let a_max = [bb_a.max.x, bb_a.max.y, bb_a.max.z];
    let b_min = [bb_b.min.x, bb_b.min.y, bb_b.min.z];
    let b_max = [bb_b.max.x, bb_b.max.y, bb_b.max.z];
    let mut hits: Vec<String> = Vec::new();
    for k in 0..3 {
        let ax = axes[k];
        if (a_min[k] - b_min[k]).abs() <= tol {
            hits.push(format!("{ax}={:.3} (min)", a_min[k]));
        }
        if (a_max[k] - b_max[k]).abs() <= tol {
            hits.push(format!("{ax}={:.3} (max)", a_max[k]));
        }
        if (a_max[k] - b_min[k]).abs() <= tol {
            hits.push(format!("{ax}={:.3} (tangent)", a_max[k]));
        }
        if (a_min[k] - b_max[k]).abs() <= tol {
            hits.push(format!("{ax}={:.3} (tangent)", a_min[k]));
        }
    }
    if hits.is_empty() {
        return None;
    }
    let action = match op {
        BoolOp::Difference => format!("extend cutter past coplanar face by +{delta:.3}"),
        BoolOp::Union => format!("increase overlap past tangent/coplanar face by +{delta:.3}"),
        BoolOp::Intersect => format!("widen overlap past coplanar face by +{delta:.3}"),
    };
    Some(format!(
        "coplanar/grazing face at {}; {action}",
        hits.join(", ")
    ))
}

/// Pinpoint offending boundary, non-manifold, or flipped-winding edges on a failed mesh with a centroid and fix hint.
/// Only called on error paths (zero overhead on valid builds).
pub fn diagnose_bad_edges(mesh: &PolyMesh) -> Option<String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return None;
    }
    let mut half_edges: Vec<(u32, u32, i8)> = Vec::with_capacity(mesh.faces.len() * 3);
    for f in &mesh.faces {
        let n = f.verts.len();
        for i in 0..n {
            let u = f.verts[i];
            let v = f.verts[(i + 1) % n];
            if u == v || u >= mesh.verts.len() || v >= mesh.verts.len() {
                continue;
            }
            if u < v {
                half_edges.push((u as u32, v as u32, 1));
            } else {
                half_edges.push((v as u32, u as u32, -1));
            }
        }
    }
    if half_edges.is_empty() {
        return None;
    }
    half_edges.sort_unstable_by_key(|&(u, v, _)| (u, v));

    let mut sum = Vec3::ZERO;
    let mut bad_bb = Aabb::empty();
    let mut bad_count = 0usize;
    let mut i = 0;
    let m = half_edges.len();
    while i < m {
        let (u, v, _) = half_edges[i];
        let mut j = i + 1;
        let mut dir_sum: i32 = half_edges[i].2 as i32;
        while j < m && half_edges[j].0 == u && half_edges[j].1 == v {
            dir_sum += half_edges[j].2 as i32;
            j += 1;
        }
        let count = j - i;
        if count != 2 || dir_sum != 0 {
            let pu = mesh.verts[u as usize];
            let pv = mesh.verts[v as usize];
            if pu.is_finite() && pv.is_finite() {
                sum += (pu + pv) * 0.5;
                bad_bb.include(pu);
                bad_bb.include(pv);
                bad_count += 1;
            }
        }
        i = j;
    }
    if bad_count == 0 || !bad_bb.is_valid() {
        return None;
    }
    let centroid = sum * (1.0 / bad_count as f64);
    let span = bad_bb.size();
    let mesh_ext = mesh.aabb().size();
    let scale = mesh_ext.x.max(mesh_ext.y).max(mesh_ext.z).max(1e-9);
    let plane_tol = 1e-4 * scale;
    let delta = (0.02 * scale).clamp(1e-3, 1.0);

    let plane_hint = if span.z <= plane_tol && (span.x > plane_tol || span.y > plane_tol) {
        Some(format!(
            "coplanar at z={:.3}; extend cutter/overlap past z={:.3} by +{delta:.3}",
            centroid.z, centroid.z
        ))
    } else if span.x <= plane_tol && (span.y > plane_tol || span.z > plane_tol) {
        Some(format!(
            "coplanar at x={:.3}; extend cutter/overlap past x={:.3} by +{delta:.3}",
            centroid.x, centroid.x
        ))
    } else if span.y <= plane_tol && (span.x > plane_tol || span.z > plane_tol) {
        Some(format!(
            "coplanar at y={:.3}; extend cutter/overlap past y={:.3} by +{delta:.3}",
            centroid.y, centroid.y
        ))
    } else {
        None
    };

    match plane_hint {
        Some(ph) => Some(format!(
            "at ({:.3}, {:.3}, {:.3}) [{bad_count} bad edges, {ph}]",
            centroid.x, centroid.y, centroid.z
        )),
        None => Some(format!(
            "at ({:.3}, {:.3}, {:.3}) [{bad_count} bad edges, span=[{:.3},{:.3},{:.3}]]; extend cutter/overlap by +{delta:.3} or nudge seam slightly",
            centroid.x, centroid.y, centroid.z, span.x, span.y, span.z
        )),
    }
}

/// Looks for a surface sample of `probe` (vertices and face centroids) that is decisively inside
/// (`want_inside`) or outside `container`: on the wanted side and at least 0.1% of the probe's
/// thinnest dimension away from the container's surface, so touching or coincident surfaces
/// never count. Returns the container/probe size ratio when such a sample exists.
pub(crate) fn surface_sample_decisive(
    container: &PolyMesh,
    probe: &PolyMesh,
    want_inside: bool,
) -> Option<f64> {
    let (bb_c, bb_p) = (container.aabb(), probe.aabb());
    if !bb_c.is_valid()
        || !bb_p.is_valid()
        || probe.signed_volume().abs() <= 0.0
        || container.signed_volume().abs() <= 0.0
    {
        return None;
    }
    let sp = bb_p.size();
    let p_max = sp.x.max(sp.y).max(sp.z);
    if !p_max.is_finite() || p_max <= 0.0 {
        return None;
    }
    let mut p_min = p_max;
    for d in [sp.x, sp.y, sp.z] {
        if d > p_max * 1e-12 && d < p_min {
            p_min = d;
        }
    }
    // Work in probe-sized coordinates so the ray tolerances are small against the probe.
    let c = bb_p.center();
    let inv = 1.0 / p_min;
    let to_local = |p: Vec3| (p - c) * inv;
    let mut tris: Vec<Tri> = Vec::with_capacity(container.faces.len() * 2);
    for fi in 0..container.faces.len() {
        for [i, j, k] in container.triangulate_face(fi) {
            if let Some(t) = Tri::from_verts(
                to_local(container.verts[i]),
                to_local(container.verts[j]),
                to_local(container.verts[k]),
                0,
                0,
                0,
                None,
            ) {
                tris.push(t);
            }
        }
    }
    let bvh = TriBvh::build(&tris);
    let delta = 1e-3;
    let mut near: Vec<u32> = Vec::new();
    let v_stride = (probe.verts.len() / 48).max(1);
    let f_stride = (probe.faces.len() / 48).max(1);
    let samples = probe.verts.iter().step_by(v_stride).copied().chain(
        (0..probe.faces.len())
            .step_by(f_stride)
            .map(|fi| probe.face_centroid(fi)),
    );
    for p in samples {
        if !p.is_finite() {
            continue;
        }
        let q = to_local(p);
        if bvh.point_inside(&tris, q) != want_inside {
            continue;
        }
        bvh.query_aabb(&Aabb { min: q, max: q }, delta, &mut near);
        let clear = near.iter().all(|&ti| {
            let t = &tris[ti as usize];
            (crate::spatial::closest_pt_on_tri(q, t.v[0], t.v[1], t.v[2]) - q).len_sq()
                > delta * delta
        });
        if clear {
            let sc = bb_c.size();
            return Some(sc.x.max(sc.y).max(sc.z) / p_min);
        }
    }
    None
}
