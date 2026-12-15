//! Voxel remeshing (`voxel_remesh`) — GEO-04 delegation adapter.
//!
//! Owner decision (GEO-04): the canonical voxel-remesh algorithm lives in
//! `core/geometry` (`remesh_voxel_ext`: scanline non-zero-winding
//! voxelization + dual contouring / QEF refinement + Taubin smoothing).
//! This crate's former vendored SDF/Freudenthal implementation was
//! retired; `voxel_remesh` here is now a thin adapter that
//! 1. pre-seals a working copy (`weld_ex` + `fill_holes`, conditioning's
//!    own repair utilities) so open/broken soups voxelize cleanly,
//! 2. converts `Mesh` <-> `geometry::core::PolyMesh` and delegates to
//!    `geometry::core::remesh::remesh_voxel_ext`,
//! 3. prunes internal shells (components fully contained inside another
//!    component), preserving the former exterior-solid guarantee that
//!    trapped cavities are erased while disjoint solids survive, and
//! 4. transfers multi-material / named-part labels from the nearest
//!    source triangle via this crate's BVH (UVs/colors are cleared, as
//!    before — remeshed output carries no UVs).
//!
//! Deviations from the retired implementation, deliberately accepted by
//! the GEO-04 choice: `project` no longer toggles a separate projection
//! pass (the QEF refinement in `remesh_voxel_ext` always runs);
//! `smooth_iters` maps to the geometry Taubin smoothing; requested
//! resolutions above the geometry grid cap (128/axis) are clamped by
//! geometry internally; and if the delegated remesh fails, the input
//! mesh is left unchanged instead of being replaced.

use crate::bvh::TriBvh;
use crate::math::Vec3;
use crate::mesh::Mesh;
use crate::parallel::par_ranges;
use crate::repair::{fill_holes, weld_ex};
use std::collections::HashMap;

type GVec3 = geometry::core::math::Vec3;

/// Voxel-remesh `mesh` in place by delegating to the canonical geometry
/// remesher. `res` is voxels along the longest axis (clamped 16..=160,
/// geometry internally caps the grid at 128/axis); `smooth_iters` maps
/// to geometry's Taubin smoothing passes.
pub fn voxel_remesh(mesh: &mut Mesh, res: usize, smooth_iters: usize, project: bool) {
    let _ = project; // QEF refinement always runs in remesh_voxel_ext (see module docs).
    if mesh.tris.is_empty() || mesh.verts.is_empty() {
        return;
    }
    let bb = mesh.aabb();
    if !bb.is_valid() {
        return;
    }
    let sz = bb.size();
    let max_ext = sz.x.max(sz.y).max(sz.z);
    if max_ext < 1e-9 {
        return;
    }
    let res = res.clamp(16, 160);
    let h = max_ext / (res as f64);

    // Pre-seal a working copy so exterior voxelization never leaks
    // through open boundaries (same treatment as the retired path).
    let mut work = mesh.clone();
    weld_ex(&mut work, (h * 0.05).max(1e-6), false);
    fill_holes(&mut work, 1024);

    // Convert the sealed soup to a PolyMesh and delegate.
    let mut poly = geometry::core::mesh::PolyMesh::new();
    for v in &work.verts {
        poly.add_vert(GVec3::new(v.x, v.y, v.z));
    }
    for &t in &work.tris {
        if t.iter().any(|&i| i >= work.verts.len()) || t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
            continue;
        }
        poly.add_face(t.iter().copied().collect::<Vec<usize>>(), 0, Some("voxel_remesh_input"));
    }
    if poly.faces.is_empty() {
        return;
    }
    let out_poly = match geometry::core::remesh::remesh_voxel_ext(&poly, h, smooth_iters, 0) {
        Ok(out) => out,
        Err(_) => return, // leave input untouched (see module docs)
    };

    // Convert back, fan-triangulating output faces.
    let mut out_verts: Vec<Vec3> = out_poly
        .verts
        .iter()
        .map(|v| Vec3::new(v.x, v.y, v.z))
        .collect();
    let mut out_tris: Vec<[usize; 3]> = Vec::new();
    for f in &out_poly.faces {
        if f.verts.len() < 3 {
            continue;
        }
        for k in 1..f.verts.len() - 1 {
            let t = [f.verts[0], f.verts[k], f.verts[k + 1]];
            if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
                out_tris.push(t);
            }
        }
    }
    if out_tris.is_empty() {
        return;
    }
    prune_internal_shells(&mut out_verts, &mut out_tris);
    if out_tris.is_empty() {
        return;
    }

    // Transfer material/part labels from the nearest source triangle.
    let keep_mats = mesh.has_materials();
    let keep_parts = mesh.has_parts();
    let mut new_mats: Vec<u16> = Vec::new();
    let mut new_parts: Vec<u16> = Vec::new();
    if keep_mats || keep_parts {
        let src_bvh = TriBvh::build(mesh);
        if !src_bvh.is_empty() {
            let chunks = par_ranges(out_tris.len(), 256, |ts, te| {
                let mut lm = if keep_mats {
                    Vec::with_capacity(te - ts)
                } else {
                    Vec::new()
                };
                let mut lp = if keep_parts {
                    Vec::with_capacity(te - ts)
                } else {
                    Vec::new()
                };
                for &t in &out_tris[ts..te] {
                    let c = (out_verts[t[0]] + out_verts[t[1]] + out_verts[t[2]]) * (1.0 / 3.0);
                    let src_ti = src_bvh.closest_point(c).map(|(_, _, ti, _)| ti).unwrap_or(0);
                    if keep_mats {
                        lm.push(*mesh.tri_mat.get(src_ti).unwrap_or(&0));
                    }
                    if keep_parts {
                        lp.push(*mesh.tri_part.get(src_ti).unwrap_or(&0));
                    }
                }
                (lm, lp)
            });
            for (lm, lp) in chunks {
                new_mats.extend_from_slice(&lm);
                new_parts.extend_from_slice(&lp);
            }
        }
    }

    mesh.verts = out_verts;
    mesh.tris = out_tris;
    mesh.uvs.clear();
    mesh.colors.clear();
    mesh.tri_mat = new_mats;
    mesh.tri_part = new_parts;
}

/// Drop every connected component whose centroid lies strictly inside
/// another component (trapped internal cavity shells), keeping disjoint
/// exterior solids. Vertices are compacted afterwards.
fn prune_internal_shells(verts: &mut Vec<Vec3>, tris: &mut Vec<[usize; 3]>) {
    if tris.is_empty() {
        return;
    }
    // Union-find over triangles sharing a vertex.
    let mut parent: Vec<usize> = (0..tris.len()).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    let mut first_tri_of_vert: HashMap<usize, usize> = HashMap::new();
    for (ti, t) in tris.iter().enumerate() {
        for &v in t {
            if let Some(&prev) = first_tri_of_vert.get(&v) {
                let (a, b) = (find(&mut parent, ti), find(&mut parent, prev));
                if a != b {
                    parent[a] = b;
                }
            } else {
                first_tri_of_vert.insert(v, ti);
            }
        }
    }
    let mut comps: HashMap<usize, Vec<usize>> = HashMap::new();
    for ti in 0..tris.len() {
        let root = find(&mut parent, ti);
        comps.entry(root).or_default().push(ti);
    }
    if comps.len() <= 1 {
        return;
    }
    let comp_list: Vec<Vec<usize>> = comps.into_values().collect();
    let mut keep_tri = vec![true; tris.len()];
    let mut pruned_any = false;
    for (ci, comp) in comp_list.iter().enumerate() {
        // Component centroid (average of its triangle centroids).
        let mut c = Vec3::ZERO;
        for &ti in comp.iter() {
            let t = tris[ti];
            c = c + (verts[t[0]] + verts[t[1]] + verts[t[2]]) * (1.0 / 3.0);
        }
        c = c * (1.0 / comp.len() as f64);
        // Inside any *other* component? Ray-cast parity against all
        // triangles not belonging to this component.
        let inside_other = {
            let mut crossings = 0u32;
            for (cj, other) in comp_list.iter().enumerate() {
                if cj == ci {
                    continue;
                }
                for &ti in other.iter() {
                    if ray_hits_tri(c, tris[ti], verts) {
                        crossings += 1;
                    }
                }
            }
            crossings % 2 == 1
        };
        if inside_other {
            pruned_any = true;
            for &ti in comp.iter() {
                keep_tri[ti] = false;
            }
        }
    }
    if !pruned_any {
        return;
    }
    let mut remap: HashMap<usize, usize> = HashMap::new();
    let mut new_verts: Vec<Vec3> = Vec::new();
    let mut new_tris: Vec<[usize; 3]> = Vec::new();
    for (ti, keep) in keep_tri.iter().enumerate() {
        if !keep {
            continue;
        }
        let t = tris[ti];
        let mut nt = [0usize; 3];
        for (k, &v) in t.iter().enumerate() {
            nt[k] = *remap.entry(v).or_insert_with(|| {
                new_verts.push(verts[v]);
                new_verts.len() - 1
            });
        }
        new_tris.push(nt);
    }
    *verts = new_verts;
    *tris = new_tris;
}

/// Möller–Trumbore ray/triangle test for a fixed oblique ray direction;
/// used only for parity counting in `prune_internal_shells`.
fn ray_hits_tri(p: Vec3, t: [usize; 3], verts: &[Vec3]) -> bool {
    // Direction chosen non-axis-aligned to avoid degenerate edge grazes.
    let dir = Vec3::new(1.0, 0.371, 0.529);
    let (a, b, c) = (verts[t[0]], verts[t[1]], verts[t[2]]);
    let e1 = b - a;
    let e2 = c - a;
    let pv = dir.cross(e2);
    let det = e1.dot(pv);
    if det.abs() < 1e-14 {
        return false;
    }
    let inv_det = 1.0 / det;
    let tv = p - a;
    let u = tv.dot(pv) * inv_det;
    if u < 1e-9 || u > 1.0 - 1e-9 {
        return false;
    }
    let qv = tv.cross(e1);
    let v = dir.dot(qv) * inv_det;
    if v < 1e-9 || u + v > 1.0 - 1e-9 {
        return false;
    }
    let t_hit = e2.dot(qv) * inv_det;
    t_hit > 1e-9
}
