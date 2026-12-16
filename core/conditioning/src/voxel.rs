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
use crate::math::{Vec2, Vec3};
use crate::mesh::Mesh;
use crate::parallel::par_ranges;
use crate::repair::{fill_holes, weld_ex};
use std::collections::HashMap;

type GVec3 = geometry::core::math::Vec3;

/// Voxel-remesh `mesh` in place by delegating to the canonical geometry
/// remesher. `res` is voxels along the longest axis (clamped 16..=160,
/// geometry internally keeps up to 512/axis); `smooth_iters` maps to
/// geometry's Taubin smoothing passes. Internal trapped cavities are
/// pruned (preserving legacy exterior-solid guarantees).
pub fn voxel_remesh(mesh: &mut Mesh, res: usize, smooth_iters: usize, project: bool) {
    voxel_remesh_with_options(mesh, res, smooth_iters, project, false);
}

/// Voxel-remesh `mesh` in place with explicit `preserve_cavities` parity (`E3`,
/// Blender voxel remesh preserves enclosed cavity shells when `true`).
pub fn voxel_remesh_with_options(
    mesh: &mut Mesh,
    res: usize,
    smooth_iters: usize,
    project: bool,
    preserve_cavities: bool,
) {
    let _ = project; // QEF refinement always runs in remesh_with_mode (see module docs).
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
    let opts = geometry::core::remesh::VoxelRemeshOptions {
        voxel_size: h,
        smooth_iters,
        adaptivity: 0.0,
        mode: geometry::core::remesh::RemeshMode::Sharp,
        preserve_cavities,
        calibrate_volume: true,
    };
    let out_poly = match geometry::core::remesh::remesh_with_mode(&poly, &opts, 0) {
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
    if !preserve_cavities {
        prune_internal_shells(&mut out_verts, &mut out_tris);
        if out_tris.is_empty() {
            return;
        }
    }

    // Transfer material/part labels, UVs, and vertex colors via source BVH.
    let keep_mats = mesh.has_materials();
    let keep_parts = mesh.has_parts();
    let keep_uvs = mesh.uvs.len() == mesh.tris.len() && !mesh.tris.is_empty();
    let keep_colors = mesh.colors.len() == mesh.verts.len() && !mesh.verts.is_empty();
    let mut new_mats: Vec<u16> = Vec::new();
    let mut new_parts: Vec<u16> = Vec::new();
    let mut new_uvs: Vec<[Vec2; 3]> = Vec::new();
    let mut new_colors: Vec<[f32; 4]> = Vec::new();
    if keep_mats || keep_parts || keep_uvs || keep_colors {
        let src_bvh = TriBvh::build(mesh);
        if !src_bvh.is_empty() {
            if keep_mats || keep_parts {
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
            if keep_uvs {
                new_uvs.reserve(out_tris.len());
                for &t in &out_tris {
                    let mut corner_uvs = [Vec2::new(0.0, 0.0); 3];
                    for k in 0..3 {
                        if let Some((_, _, src_ti, b, _)) = src_bvh.closest_point_bary(out_verts[t[k]]) {
                            let tri_uv = mesh.uvs[src_ti];
                            corner_uvs[k] = Vec2::new(
                                tri_uv[0].x * b[0] + tri_uv[1].x * b[1] + tri_uv[2].x * b[2],
                                tri_uv[0].y * b[0] + tri_uv[1].y * b[1] + tri_uv[2].y * b[2],
                            );
                        }
                    }
                    new_uvs.push(corner_uvs);
                }
            }
            if keep_colors {
                new_colors.reserve(out_verts.len());
                for &v in &out_verts {
                    if let Some((_, _, src_ti, b, _)) = src_bvh.closest_point_bary(v) {
                        let st = mesh.tris[src_ti];
                        let (c0, c1, c2) = (mesh.colors[st[0]], mesh.colors[st[1]], mesh.colors[st[2]]);
                        let mut rgba = [0.0f32; 4];
                        for ch in 0..4 {
                            rgba[ch] = (c0[ch] as f64 * b[0] + c1[ch] as f64 * b[1] + c2[ch] as f64 * b[2]) as f32;
                        }
                        new_colors.push(rgba);
                    } else {
                        new_colors.push([1.0; 4]);
                    }
                }
            }
        }
    }

    mesh.verts = out_verts;
    mesh.tris = out_tris;
    mesh.uvs = new_uvs;
    mesh.colors = new_colors;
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
    // Audit E2: a component is an internal shell only if it is contained
    // in ONE other component's solid. Testing a single surface-centroid
    // against all other components combined misclassifies legit shells
    // (e.g. a torus around a ball in its hole: the torus centroid sits
    // inside the ball) and breaks parity on triple nesting. Instead,
    // sample several vertices of the component and require every sample
    // to be inside the same other component (ray parity per component).
    let point_in_comp = |p: Vec3, comp: &[usize]| -> bool {
        let mut crossings = 0u32;
        for &ti in comp.iter() {
            if ray_hits_tri(p, tris[ti], verts) {
                crossings += 1;
            }
        }
        crossings % 2 == 1
    };
    for (ci, comp) in comp_list.iter().enumerate() {
        // Up to 16 evenly spaced unique sample vertices of this component.
        let mut sample_verts: Vec<usize> = Vec::new();
        for &ti in comp.iter() {
            sample_verts.extend_from_slice(&tris[ti]);
        }
        sample_verts.sort_unstable();
        sample_verts.dedup();
        // 16 evenly spaced samples including the last index (audit
        // EF-N4: plain stride indexing never sampled the tail).
        let samples: Vec<Vec3> = if sample_verts.len() <= 16 {
            sample_verts.iter().map(|&vi| verts[vi]).collect()
        } else {
            let last = sample_verts.len() - 1;
            (0..16)
                .map(|k| verts[sample_verts[k * last / 15]])
                .collect()
        };
        let contained = comp_list.iter().enumerate().any(|(cj, other)| {
            cj != ci && samples.iter().all(|&p| point_in_comp(p, other))
        });
        if contained {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn add_torus(mesh: &mut Mesh, major_r: f64, minor_r: f64, seg_u: usize, seg_v: usize) {
        let base = mesh.verts.len();
        for iu in 0..seg_u {
            let u = iu as f64 / seg_u as f64 * std::f64::consts::TAU;
            for iv in 0..seg_v {
                let v = iv as f64 / seg_v as f64 * std::f64::consts::TAU;
                let r = major_r + minor_r * v.cos();
                mesh.verts.push(Vec3::new(r * u.cos(), r * u.sin(), minor_r * v.sin()));
            }
        }
        let at = |iu: usize, iv: usize| base + (iu % seg_u) * seg_v + (iv % seg_v);
        for iu in 0..seg_u {
            for iv in 0..seg_v {
                let (a, b, c, d) = (at(iu, iv), at(iu + 1, iv), at(iu + 1, iv + 1), at(iu, iv + 1));
                mesh.tris.push([a, b, c]);
                mesh.tris.push([a, c, d]);
            }
        }
    }

    fn add_sphere(mesh: &mut Mesh, r: f64, seg_u: usize, seg_v: usize) {
        let base = mesh.verts.len();
        for iv in 0..=seg_v {
            let phi = iv as f64 / seg_v as f64 * std::f64::consts::PI;
            for iu in 0..seg_u {
                let th = iu as f64 / seg_u as f64 * std::f64::consts::TAU;
                mesh.verts.push(Vec3::new(
                    r * phi.sin() * th.cos(),
                    r * phi.sin() * th.sin(),
                    r * phi.cos(),
                ));
            }
        }
        let at = |iu: usize, iv: usize| base + iv * seg_u + (iu % seg_u);
        for iv in 0..seg_v {
            for iu in 0..seg_u {
                let (a, b, c, d) = (at(iu, iv), at(iu + 1, iv), at(iu + 1, iv + 1), at(iu, iv + 1));
                mesh.tris.push([a, b, c]);
                mesh.tris.push([a, c, d]);
            }
        }
    }

    fn add_cube(mesh: &mut Mesh, half: f64, invert: bool) {
        let base = mesh.verts.len();
        for &(x, y, z) in &[
            (-1.0, -1.0, -1.0),
            (1.0, -1.0, -1.0),
            (1.0, 1.0, -1.0),
            (-1.0, 1.0, -1.0),
            (-1.0, -1.0, 1.0),
            (1.0, -1.0, 1.0),
            (1.0, 1.0, 1.0),
            (-1.0, 1.0, 1.0),
        ] {
            mesh.verts.push(Vec3::new(x * half, y * half, z * half));
        }
        let quads = [
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [1, 2, 6, 5],
            [2, 3, 7, 6],
            [3, 0, 4, 7],
        ];
        for q in quads {
            let (mut a, mut b, c, d) = (q[0], q[1], q[2], q[3]);
            if invert {
                std::mem::swap(&mut a, &mut b);
            }
            mesh.tris.push([base + a, base + b, base + c]);
            mesh.tris.push([base + a, base + c, base + d]);
        }
    }

    #[test]
    fn torus_with_ball_in_hole_both_survive_prune() {
        // Audit E2 regression: the torus must not be pruned as an
        // "internal shell" just because its surface centroid lies inside
        // the ball sitting in its hole.
        let mut mesh = Mesh::new("torus_ball");
        add_torus(&mut mesh, 2.0, 0.6, 24, 12);
        add_sphere(&mut mesh, 0.4, 16, 12);
        voxel_remesh(&mut mesh, 48, 1, true);
        assert_eq!(mesh.stats().components, 2, "torus and ball must both survive");
    }

    #[test]
    fn triple_nested_shells_collapse_to_outer_only() {
        // Audit E2 regression: outer solid + inverted cavity + inner solid
        // must collapse to the single exterior solid, not keep the inner.
        let mut mesh = Mesh::new("nested");
        add_cube(&mut mesh, 1.0, false);
        add_cube(&mut mesh, 0.6, true);
        add_cube(&mut mesh, 0.3, false);
        voxel_remesh(&mut mesh, 40, 1, true);
        assert_eq!(mesh.stats().components, 1, "internal cavity + inner solid must be erased");
        assert!(mesh.stats().watertight);
    }
}
