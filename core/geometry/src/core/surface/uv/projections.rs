//! Blender UV projection operators (kernel K-MAT2): Smart UV Project,
//! Cube/Cylinder/Sphere Projection, Project from View, Follow Active Quads,
//! Lightmap Pack and Reset.
//!
//! Formulas follow Blender @ `065ab41f…`:
//! - cube: `axis_dominant_v3` per face, `uv = 0.5 + (co[axis]-loc)/cube_size`
//!   (`uvedit_unwrap_cube_project`), then island packing;
//! - cylinder/sphere: `map_to_tube` / `map_to_sphere` (`blenlib/math_geom.cc`)
//!   with per-face branch continuity across the u seam, then bounds fit
//!   (Blender's `uv_map_clip_correct` role);
//! - smart: `smart_uv_project_calculate_project_normals` grouping
//!   (half-angle cos threshold, area-weighted blends), faces assigned to the
//!   best-dot group normal and projected via the axis-dominant basis, then
//!   island packing with `island_margin`;
//! - project-from-view: perspective/orthographic camera projection;
//! - follow-active-quads: strip propagation from the active quad's UVs.
//!   Deviation: the upstream operator file was not locatable at the pin via
//!   raw paths, so propagation implements the documented Blender behavior
//!   (LengthAverage / Length / Even spacing along quad strips).

use crate::math::Vec3;
use crate::mesh::PolyMesh;
use std::collections::{BTreeSet, HashMap, VecDeque};

use super::types::{count_non_manifold_edges, UnwrapOptions, UvStats};

fn face_area3(mesh: &PolyMesh, fi: usize) -> f64 {
    mesh.face_area(fi).max(0.0)
}

fn signed_uv_tri_area(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]))
}

/// Wraps a coordinate into `[0, 1)` (Blender `snap_coordinate` role for the
/// `atan2/(2π)` range `[-0.5, 0.5]`).
fn wrap01(x: f64) -> f64 {
    let w = x - x.floor();
    if w >= 1.0 { 0.0 } else { w }
}

/// Blender `map_to_tube` (`math_geom.cc`): returns `(u, v, regular)`.
pub(crate) fn map_to_tube(x: f64, y: f64, z: f64) -> (f64, f64, bool) {
    if x * x + y * y < 1e-12 {
        (0.5, (z + 1.0) * 0.5, false)
    } else {
        (wrap01(x.atan2(-y) / (2.0 * std::f64::consts::PI)), (z + 1.0) * 0.5, true)
    }
}

/// Blender `map_to_sphere` (`math_geom.cc`): returns `(u, v, regular)`.
/// Pole verts (`len_xy <= |z| * eps`, eps = quarter texel on 65536²) get u=0.5.
pub(crate) fn map_to_sphere(x: f64, y: f64, z: f64) -> (f64, f64, bool) {
    let len_xy = (x * x + y * y).sqrt();
    let epsilon = 0.25 / 65536.0;
    let u = if len_xy <= z.abs() * epsilon {
        0.5
    } else {
        wrap01(x.atan2(-y) / (2.0 * std::f64::consts::PI))
    };
    // v = atan2(len_xy, -z)/π ∈ [0, 1] already (len_xy >= 0).
    let v = len_xy.atan2(-z) / std::f64::consts::PI;
    (u, v, len_xy > z.abs() * epsilon)
}

/// Face adjacency with shared vertex pairs: `adj[fi] = [(neighbor, (va, vb))]`.
fn face_adjacency(mesh: &PolyMesh) -> Vec<Vec<(usize, (usize, usize))>> {
    let mut edge_faces: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        for (a, b) in f.verts.iter().zip(f.verts.iter().skip(1).chain(f.verts.iter().take(1))) {
            let key = UnwrapOptions::seam(*a, *b);
            edge_faces.entry(key).or_default().push(fi);
        }
    }
    let mut adj: Vec<Vec<(usize, (usize, usize))>> = vec![Vec::new(); mesh.faces.len()];
    for (key, faces) in &edge_faces {
        if faces.len() == 2 {
            adj[faces[0]].push((faces[1], *key));
            adj[faces[1]].push((faces[0], *key));
        }
    }
    for nbrs in &mut adj {
        nbrs.sort_unstable();
    }
    adj
}

fn compute_stats(mesh: &PolyMesh, charts: usize) -> UvStats {
    let mut inverted = 0usize;
    let mut total_uv_area = 0.0f64;
    let mut stretch_sum = 0.0f64;
    let mut max_stretch = 1.0f64;
    let mut tri_cnt = 0usize;
    for fi in 0..mesh.faces.len() {
        let f = &mesh.faces[fi];
        if f.uvs.len() != f.verts.len() || f.uvs.is_empty() {
            continue;
        }
        for [ca, cb, cc] in mesh.triangulate_face_corners(fi) {
            let (ua, ub, uc) = (
                f.uvs[ca].map(|x| x as f64),
                f.uvs[cb].map(|x| x as f64),
                f.uvs[cc].map(|x| x as f64),
            );
            let sa = signed_uv_tri_area(ua, ub, uc);
            if sa < -1e-12 {
                inverted += 1;
            }
            total_uv_area += sa.abs();
            let a3 = face_area3(mesh, fi);
            let uv_a = sa.abs();
            if a3 > 1e-12 && uv_a > 1e-12 {
                let (va, vb, vc) = (
                    mesh.verts[f.verts[ca]],
                    mesh.verts[f.verts[cb]],
                    mesh.verts[f.verts[cc]],
                );
                let e1_3 = (vb - va).len_sq();
                let e2_3 = (vc - va).len_sq();
                let e3_3 = (vc - vb).len_sq();
                let e1_2 = (ub[0] - ua[0]).powi(2) + (ub[1] - ua[1]).powi(2);
                let e2_2 = (uc[0] - ua[0]).powi(2) + (uc[1] - ua[1]).powi(2);
                let e3_2 = (uc[0] - ub[0]).powi(2) + (uc[1] - ub[1]).powi(2);
                let q3 = (e1_3 + e2_3 + e3_3) / (4.0 * 3.0f64.sqrt() * a3);
                let q2 = (e1_2 + e2_2 + e3_2) / (4.0 * 3.0f64.sqrt() * uv_a);
                let ratio = (q2 / q3.max(1e-9)).max(q3 / q2.max(1e-9)).clamp(1.0, 20.0);
                stretch_sum += ratio;
                max_stretch = max_stretch.max(ratio);
                tri_cnt += 1;
            }
        }
    }
    UvStats {
        charts,
        utilization: total_uv_area.clamp(0.0, 1.0),
        mean_stretch: if tri_cnt > 0 { stretch_sum / tri_cnt as f64 } else { 1.0 },
        max_stretch,
        inverted_tris: inverted,
        texel_cv: 0.0,
        non_manifold_edges: count_non_manifold_edges(mesh),
    }
}

/// Blender `uv_map_mirror` essence: if a face's UV winding ended up flipped
/// relative to its 3D winding (dominant-axis choice on back-facing sides,
/// pole fans), mirror its u about its own mean u so signed area >= 0.
fn fix_face_winding(mesh: &mut PolyMesh) {
    for fi in 0..mesh.faces.len() {
        let f = &mesh.faces[fi];
        if f.uvs.len() != f.verts.len() || f.verts.len() < 3 {
            continue;
        }
        let mut area2 = 0.0f64;
        for [ca, cb, cc] in mesh.triangulate_face_corners(fi) {
            let (a, b, c) = (
                f.uvs[ca].map(|x| x as f64),
                f.uvs[cb].map(|x| x as f64),
                f.uvs[cc].map(|x| x as f64),
            );
            area2 += (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        }
        if area2 < -1e-14 {
            let mean_u = f.uvs.iter().map(|uv| uv[0] as f64).sum::<f64>() / f.uvs.len() as f64;
            for uv in mesh.faces[fi].uvs.iter_mut() {
                uv[0] = (2.0 * mean_u - uv[0] as f64) as f32;
            }
        }
    }
}

fn validate_mesh(mesh: &PolyMesh) -> Result<(), String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("[CHECK] uv projection: empty mesh".into());
    }
    for v in &mesh.verts {
        if !v.to_array().iter().all(|c| c.is_finite()) {
            return Err("[CHECK] uv projection: non-finite vertex".into());
        }
    }
    Ok(())
}

fn set_face_uvs(mesh: &mut PolyMesh, fi: usize, uvs: &[[f64; 2]]) {
    mesh.faces[fi].uvs = uvs.iter().map(|&[u, v]| [u as f32, v as f32]).collect();
}

/// Islands of faces connected across edges whose endpoint UVs agree
/// (Blender `use_seams` island notion for packing).
fn uv_islands(mesh: &PolyMesh) -> Vec<Vec<usize>> {
    let adj = face_adjacency(mesh);
    let uv_of = |mesh: &PolyMesh, fi: usize, gv: usize| -> Option<[f64; 2]> {
        let f = &mesh.faces[fi];
        f.verts.iter().position(|&v| v == gv).map(|ci| f.uvs[ci].map(|x| x as f64))
    };
    let mut seen = vec![false; mesh.faces.len()];
    let mut islands = Vec::new();
    let mut q: VecDeque<usize> = VecDeque::new();
    for start in 0..mesh.faces.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        q.push_back(start);
        let mut island = Vec::new();
        while let Some(fi) = q.pop_front() {
            island.push(fi);
            for &(nb, (a, b)) in &adj[fi] {
                if seen[nb] {
                    continue;
                }
                let continuous = [(a, 0), (b, 1)].iter().all(|&(gv, _)| {
                    match (uv_of(mesh, fi, gv), uv_of(mesh, nb, gv)) {
                        (Some(p), Some(r)) => (p[0] - r[0]).abs() < 1e-6 && (p[1] - r[1]).abs() < 1e-6,
                        _ => false,
                    }
                });
                if continuous {
                    seen[nb] = true;
                    q.push_back(nb);
                }
            }
        }
        islands.push(island);
    }
    islands
}

/// Packs UV islands into `[0, 1]^2` via multi-heuristic MaxRects with 90°
/// rotation and binary-searched tightest square bin (UV Addendum §2.3).
fn shelf_pack(mesh: &mut PolyMesh, margin: f32) -> UvStats {
    let islands = uv_islands(mesh);
    let n = islands.len();
    if n == 0 {
        return compute_stats(mesh, 0);
    }
    let mut boxes: Vec<([f64; 2], [f64; 2])> = Vec::with_capacity(n);
    for island in &islands {
        let mut mn = [f64::INFINITY; 2];
        let mut mx = [f64::NEG_INFINITY; 2];
        for &fi in island {
            for uv in &mesh.faces[fi].uvs {
                mn[0] = mn[0].min(uv[0] as f64);
                mn[1] = mn[1].min(uv[1] as f64);
                mx[0] = mx[0].max(uv[0] as f64);
                mx[1] = mx[1].max(uv[1] as f64);
            }
        }
        if !mn[0].is_finite() {
            mn = [0.0, 0.0];
            mx = [0.0, 0.0];
        }
        boxes.push((mn, mx));
    }
    let sizes: Vec<(f64, f64)> = boxes
        .iter()
        .map(|(mn, mx)| ((mx[0] - mn[0]).max(1e-6), (mx[1] - mn[1]).max(1e-6)))
        .collect();
    let margin = margin.clamp(0.0, 0.25) as f64;
    let total_area: f64 = sizes.iter().map(|(w, h)| w * h).sum();
    let max_dim = sizes.iter().map(|(w, h)| w.max(*h)).fold(1e-6f64, f64::max);
    let policy = crate::uv_policy::UvPolicy::baseline();
    let try_bin = |side: f64| -> Option<Vec<(f64, f64, bool)>> {
        // Match Blender `PACK_MARGIN_SCALED` (smart_project / pack_islands): margin scales by 0.4 of bin width.
        let pad = margin * 0.4 * side;
        super::pack::try_pack_maxrects(&sizes, side, pad, &policy)
    };
    let mut lo = total_area.sqrt().max(max_dim).max(1e-6);
    let mut hi = (lo * 2.0 + margin * lo * (n as f64)).max(max_dim * 1.5);
    let mut guard = 0usize;
    while try_bin(hi).is_none() && guard < 32 {
        hi *= 1.5;
        guard += 1;
    }
    let mut best_side = hi;
    let mut best_pack = try_bin(hi).unwrap_or_else(|| vec![(0.0, 0.0, false); n]);
    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        if let Some(p) = try_bin(mid) {
            best_side = mid;
            best_pack = p;
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let inv = 1.0 / best_side.max(1e-9);
    for (ii, island) in islands.iter().enumerate() {
        let (mn, mx) = boxes[ii];
        let isl_w = mx[0] - mn[0];
        let (px, py, rot) = best_pack[ii];
        for &fi in island {
            let uvs: Vec<[f64; 2]> = mesh.faces[fi]
                .uvs
                .iter()
                .map(|&[u, v]| {
                    let lx = u as f64 - mn[0];
                    let ly = v as f64 - mn[1];
                    let (rx, ry) = if rot { (ly, isl_w - lx) } else { (lx, ly) };
                    [((px + rx) * inv).clamp(0.0, 1.0), ((py + ry) * inv).clamp(0.0, 1.0)]
                })
                .collect();
            set_face_uvs(mesh, fi, &uvs);
        }
    }
    compute_stats(mesh, n)
}

/// Uniform-fit translate/scale of all UVs into `[0,1]^2` (Blender
/// `uv_map_clip_correct` with scale-to-bounds, preserving aspect).
fn fit_bounds(mesh: &mut PolyMesh) {
    let mut mn = [f64::INFINITY; 2];
    let mut mx = [f64::NEG_INFINITY; 2];
    for f in &mesh.faces {
        for uv in &f.uvs {
            mn[0] = mn[0].min(uv[0] as f64);
            mn[1] = mn[1].min(uv[1] as f64);
            mx[0] = mx[0].max(uv[0] as f64);
            mx[1] = mx[1].max(uv[1] as f64);
        }
    }
    if !mn[0].is_finite() {
        return;
    }
    let size = [(mx[0] - mn[0]).max(1e-12), (mx[1] - mn[1]).max(1e-12)];
    let s = (1.0 / size[0]).min(1.0 / size[1]);
    let off = [0.5 - 0.5 * size[0] * s, 0.5 - 0.5 * size[1] * s];
    for f in mesh.faces.iter_mut() {
        for uv in f.uvs.iter_mut() {
            *uv = [
                (off[0] + (uv[0] as f64 - mn[0]) * s) as f32,
                (off[1] + (uv[1] as f64 - mn[1]) * s) as f32,
            ];
        }
    }
}

/// Signed right-handed tangent basis matching Blender's `axis_dominant_v3_to_m3`:
/// selects the strongest cardinal normal direction and produces orthonormal `(tu, tv)`
/// with `(tu x tv) . n > 0` so UVs are never mirrored or inside-out (`E14`).
fn signed_projection_basis(n: Vec3) -> (Vec3, Vec3) {
    let a = n.to_array().map(|c| c.abs());
    if a[2] >= a[0] && a[2] >= a[1] {
        if n.z >= 0.0 {
            (Vec3::X, Vec3::Y)
        } else {
            (-Vec3::X, Vec3::Y)
        }
    } else if a[1] >= a[0] {
        if n.y >= 0.0 {
            (-Vec3::X, Vec3::Z)
        } else {
            (Vec3::X, Vec3::Z)
        }
    } else if n.x >= 0.0 {
        (Vec3::Y, Vec3::Z)
    } else {
        (-Vec3::Y, Vec3::Z)
    }
}

fn mesh_center(mesh: &PolyMesh) -> Vec3 {
    let mut mn = Vec3::splat(f64::INFINITY);
    let mut mx = Vec3::splat(f64::NEG_INFINITY);
    for v in &mesh.verts {
        mn = mn.min(*v);
        mx = mx.max(*v);
    }
    (mn + mx) * 0.5
}

/// K-MAT2 Cube Projection (Blender `UV_OT_cube_project`): per-face
/// axis-dominant planar projection `0.5 + (co-center)/cube_size`, matching
/// Blender's unpacked default (`pack_islands = false`).
pub fn cube_project(
    mesh: &mut PolyMesh,
    cube_size: f64,
    center: Option<Vec3>,
    margin: f32,
) -> Result<UvStats, String> {
    cube_project_ex(mesh, cube_size, center, margin, false)
}

/// [`cube_project`] with explicit island-packing toggle: `pack_islands = false`
/// leaves each face in its canonical `[0, 1]^2` cube projection matching
/// Blender `UV_OT_cube_project`'s default overlapping output (`uv_area = 6.0` on unit cube).
pub fn cube_project_ex(
    mesh: &mut PolyMesh,
    cube_size: f64,
    center: Option<Vec3>,
    margin: f32,
    pack_islands: bool,
) -> Result<UvStats, String> {
    validate_mesh(mesh)?;
    let cube_size = if cube_size == 0.0 { 1.0 } else { cube_size };
    if !cube_size.is_finite() || cube_size < 0.0 {
        return Err(format!("[CHECK] cube_project cube_size {cube_size} invalid"));
    }
    let loc = center.unwrap_or(Vec3::ZERO);
    for fi in 0..mesh.faces.len() {
        let n = mesh.face_normal(fi);
        let (tu, tv) = signed_projection_basis(n);
        let uvs: Vec<[f64; 2]> = mesh.faces[fi]
            .verts
            .iter()
            .map(|&gv| {
                let d = mesh.verts[gv] - loc;
                [0.5 + d.dot(tu) / cube_size, 0.5 + d.dot(tv) / cube_size]
            })
            .collect();
        set_face_uvs(mesh, fi, &uvs);
    }
    fix_face_winding(mesh);
    if pack_islands {
        Ok(shelf_pack(mesh, margin))
    } else {
        Ok(compute_stats(mesh, mesh.faces.len()))
    }
}

/// Orthonormal basis with `axis` normalized as the third vector.
fn basis_from_axis(axis: Vec3) -> Result<(Vec3, Vec3, Vec3), String> {
    let len = axis.len();
    if !len.is_finite() || len < 1e-12 {
        return Err("[CHECK] uv projection axis is near-zero".into());
    }
    let a3 = axis * (1.0 / len);
    let helper = if a3.to_array()[2].abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let t1 = helper.cross(a3).normalized();
    let t2 = a3.cross(t1).normalized();
    Ok((t1, t2, a3))
}

/// Shared cylinder/sphere core: per-vertex `map_to_*` in the axis basis,
/// per-face u-branch continuity (Blender `ceil(branch - 0.5 - u)`), never
/// crossing `seams`, then uniform bounds fit.
#[allow(clippy::too_many_arguments)]
fn tube_or_sphere_project(
    mesh: &mut PolyMesh,
    axis: Vec3,
    center: Option<Vec3>,
    seams: &BTreeSet<(usize, usize)>,
    sphere: bool,
) -> Result<UvStats, String> {
    validate_mesh(mesh)?;
    let (t1, t2, a3) = basis_from_axis(axis)?;
    let center = center.unwrap_or_else(|| mesh_center(mesh));
    // Tube v: `map_to_tube` assumes z in [-1, 1]; normalize by axis extent.
    let (z_min, z_span) = {
        let mut mn = f64::INFINITY;
        let mut mx = f64::NEG_INFINITY;
        for &p in &mesh.verts {
            let z = (p - center).dot(a3);
            mn = mn.min(z);
            mx = mx.max(z);
        }
        (mn, (mx - mn).max(1e-12))
    };
    let mut raw_uv: Vec<[f64; 2]> = Vec::with_capacity(mesh.verts.len());
    let mut regular: Vec<bool> = Vec::with_capacity(mesh.verts.len());
    for &p in &mesh.verts {
        let d = p - center;
        let (x, y, z) = (d.dot(t1), d.dot(t2), d.dot(a3));
        if sphere {
            let (u, v, reg) = map_to_sphere(x, y, z);
            raw_uv.push([u, v]);
            regular.push(reg);
        } else {
            let (u, _, reg) = map_to_tube(x, y, z);
            raw_uv.push([u, (z - z_min) / z_span]);
            regular.push(reg);
        }
    }
    finish_branch_project(mesh, &raw_uv, &regular, seams)
}

fn finish_branch_project(
    mesh: &mut PolyMesh,
    raw_uv: &[[f64; 2]],
    regular: &[bool],
    seams: &BTreeSet<(usize, usize)>,
) -> Result<UvStats, String> {
    let nf = mesh.faces.len();
    let mut assigned: Vec<Option<Vec<[f64; 2]>>> = vec![None; nf];
    if seams.is_empty() {
        // Blender `uv_sphere_project` / `uv_cylinder_project` with `seam=false`
        // + `uv_map_mirror`: unwrap periodic U per face across the 0/1 wrap
        // while holding pole vertices (`!regular`) at their canonical u = 0.5 column.
        for fi in 0..nf {
            let verts = &mesh.faces[fi].verts;
            let mut uvs: Vec<[f64; 2]> = verts.iter().map(|&gv| raw_uv[gv]).collect();
            let mut right_u = f64::NEG_INFINITY;
            for (ci, &gv) in verts.iter().enumerate() {
                if regular[gv] {
                    right_u = right_u.max(uvs[ci][0]);
                }
            }
            if !right_u.is_finite() {
                for uv in &uvs {
                    right_u = right_u.max(uv[0]);
                }
            }
            let mut left_u = f64::INFINITY;
            for (ci, &gv) in verts.iter().enumerate() {
                if regular[gv] && right_u <= uvs[ci][0] + 0.5 {
                    left_u = left_u.min(uvs[ci][0]);
                }
            }
            if left_u.is_finite() {
                for (ci, &gv) in verts.iter().enumerate() {
                    if regular[gv]
                        && uvs[ci][0] + 0.5 < right_u
                        && 2.0 * uvs[ci][0] + 1.0 < left_u + right_u
                    {
                        uvs[ci][0] += 1.0;
                    }
                }
            }
            assigned[fi] = Some(uvs);
        }
    } else {
        let adj = face_adjacency(mesh);
        for start in 0..nf {
            if assigned[start].is_some() {
                continue;
            }
            // BFS one seam-bounded component. Prefer a regular vertex to seed/carry
            // `branch` so pole vertices (`u = 0.5`) never pull faces across turns.
            let mut queue: VecDeque<(usize, f64)> = VecDeque::new();
            let first_gv = mesh.faces[start]
                .verts
                .iter()
                .copied()
                .find(|&gv| regular[gv])
                .unwrap_or(mesh.faces[start].verts[0]);
            queue.push_back((start, raw_uv[first_gv][0] + 0.5));
            while let Some((fi, branch)) = queue.pop_front() {
                if assigned[fi].is_some() {
                    continue;
                }
                let uvs: Vec<[f64; 2]> = mesh.faces[fi]
                    .verts
                    .iter()
                    .map(|&gv| {
                        let raw = raw_uv[gv][0];
                        let u = if regular[gv] {
                            raw + (branch - 0.5 - raw).ceil()
                        } else {
                            raw
                        };
                        [u, raw_uv[gv][1]]
                    })
                    .collect();
                assigned[fi] = Some(uvs);
                for &(nb, key) in &adj[fi] {
                    if assigned[nb].is_some() || seams.contains(&key) {
                        continue;
                    }
                    let shared_gv = if regular[key.0] {
                        key.0
                    } else if regular[key.1] {
                        key.1
                    } else {
                        continue;
                    };
                    let ci = mesh.faces[fi].verts.iter().position(|&v| v == shared_gv).unwrap();
                    queue.push_back((nb, assigned[fi].as_ref().unwrap()[ci][0]));
                }
            }
        }
    }
    for fi in 0..nf {
        if let Some(uvs) = &assigned[fi] {
            set_face_uvs(mesh, fi, uvs);
        }
    }
    fix_face_winding(mesh);
    fit_bounds(mesh);
    Ok(compute_stats(mesh, nf))
}

/// K-MAT2 Cylinder Projection (Blender `UV_OT_cylinder_project`) along `axis`.
pub fn cylinder_project(
    mesh: &mut PolyMesh,
    axis: Vec3,
    center: Option<Vec3>,
    seams: &BTreeSet<(usize, usize)>,
) -> Result<UvStats, String> {
    tube_or_sphere_project(mesh, axis, center, seams, false)
}

/// K-MAT2 Sphere Projection (Blender `UV_OT_sphere_project`) along polar `axis`.
pub fn sphere_project(
    mesh: &mut PolyMesh,
    axis: Vec3,
    center: Option<Vec3>,
    seams: &BTreeSet<(usize, usize)>,
) -> Result<UvStats, String> {
    tube_or_sphere_project(mesh, axis, center, seams, true)
}

/// K-MAT2 Smart UV Project (Blender `UV_OT_smart_project`): group faces by
/// projection normals (half-angle threshold, area-weight blend), project each
/// group onto its axis-dominant plane, pack with the island margin.
pub fn smart_uv_project(
    mesh: &mut PolyMesh,
    angle_limit_deg: f64,
    island_margin: f32,
    area_weight: f32,
) -> Result<UvStats, String> {
    validate_mesh(mesh)?;
    if !angle_limit_deg.is_finite() || !(0.0..=180.0).contains(&angle_limit_deg) {
        return Err(format!("[CHECK] smart_uv_project angle_limit {angle_limit_deg} outside 0..=180"));
    }
    let area_weight = area_weight.clamp(0.0, 1.0) as f64;
    let nf = mesh.faces.len();
    let norms: Vec<Vec3> = (0..nf).map(|fi| mesh.face_normal(fi)).collect();
    let areas: Vec<f64> = (0..nf).map(|fi| face_area3(mesh, fi)).collect();
    // Thick-face order: area descending (Blender qsort, zero areas ignored).
    let mut order: Vec<usize> = (0..nf).filter(|&fi| areas[fi] > 1e-12).collect();
    order.sort_by(|&a, &b| areas[b].total_cmp(&areas[a]).then_with(|| a.cmp(&b)));
    for &fi in &(0..nf).filter(|&fi| areas[fi] <= 1e-12).collect::<Vec<_>>() {
        set_face_uvs(mesh, fi, &vec![[0.0, 0.0]; mesh.faces[fi].verts.len()]);
    }
    if order.is_empty() {
        return Err("[CHECK] smart_uv_project: no non-degenerate faces".into());
    }
    let limit = angle_limit_deg.to_radians();
    let half_cos = (limit * 0.5).cos();
    let limit_cos = limit.cos();
    let mut tagged = vec![false; nf];
    let mut project_normals: Vec<Vec3> = Vec::new();
    let mut seed_fi = order[0];
    let mut current = norms[seed_fi];
    loop {
        let mut group: Vec<usize> = vec![seed_fi];
        tagged[seed_fi] = true;
        for &fi in order.iter().rev() {
            if !tagged[fi] && norms[fi].dot(current) > half_cos {
                group.push(fi);
                tagged[fi] = true;
            }
        }
        let mut avg = Vec3::ZERO;
        for &fi in &group {
            let w = if area_weight <= 0.0 {
                1.0
            } else if area_weight >= 1.0 {
                areas[fi]
            } else {
                areas[fi] * area_weight + (1.0 - area_weight)
            };
            avg += norms[fi] * w;
        }
        if avg.len_sq() > 1e-18 {
            project_normals.push(avg.normalized());
        }
        // Most-unique remaining face (Blender: min over groups of max dot).
        let mut best: Option<(f64, usize)> = None;
        for &fi in order.iter().rev() {
            if tagged[fi] {
                continue;
            }
            let mut angle_test = -1.0f64;
            for pn in &project_normals {
                angle_test = angle_test.max(pn.dot(norms[fi]));
            }
            if best.is_none() || angle_test < best.unwrap().0 {
                best = Some((angle_test, fi));
            }
        }
        match best {
            Some((angle_best, fi_best)) if angle_best < limit_cos => {
                seed_fi = fi_best;
                current = norms[fi_best];
            }
            _ => break,
        }
    }
    // Assign faces to best-dot group and project (axis-dominant basis).
    let mut group_of = vec![0usize; nf];
    for fi in 0..nf {
        if areas[fi] <= 1e-12 {
            continue;
        }
        let mut best_i = 0usize;
        let mut best_d = f64::NEG_INFINITY;
        for (i, pn) in project_normals.iter().enumerate() {
            let d = norms[fi].dot(*pn);
            if d > best_d {
                best_d = d;
                best_i = i;
            }
        }
        group_of[fi] = best_i;
    }
    for (gi, pn) in project_normals.iter().enumerate() {
        let max_axis = pn.x.abs().max(pn.y.abs()).max(pn.z.abs());
        let (tu, tv) = if max_axis >= 1.0 - 1e-6 {
            signed_projection_basis(*pn)
        } else if let Ok((t1, t2, _)) = basis_from_axis(*pn) {
            (t1, t2)
        } else {
            signed_projection_basis(*pn)
        };
        for fi in 0..nf {
            if group_of[fi] != gi || areas[fi] <= 1e-12 {
                continue;
            }
            let uvs: Vec<[f64; 2]> = mesh.faces[fi]
                .verts
                .iter()
                .map(|&gv| {
                    let c = mesh.verts[gv];
                    [c.dot(tu), c.dot(tv)]
                })
                .collect();
            set_face_uvs(mesh, fi, &uvs);
        }
    }
    fix_face_winding(mesh);
    Ok(shelf_pack(mesh, island_margin))
}

/// Camera basis for `project_from_view` (K-MAT2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewBasis {
    pub eye: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub forward: Vec3,
    /// tan(half vertical fov); ignored for orthographic projection.
    pub tan_half_fov_y: f64,
    pub aspect: f64,
}

/// K-MAT2 Project from View (Blender `UV_OT_project_from_view`):
/// perspective divide through the camera basis (orthographic when
/// `tan_half_fov_y <= 0`, using `aspect` as the ortho half-width scale via
/// `ortho_half_height` encoded in `tan_half_fov_y`'s companion — here the
/// caller passes view-space units directly for ortho by setting
/// `tan_half_fov_y = -ortho_half_height`).
pub fn project_from_view(
    mesh: &mut PolyMesh,
    view: &ViewBasis,
    clip_to_bounds: bool,
    scale_to_bounds: bool,
) -> Result<UvStats, String> {
    validate_mesh(mesh)?;
    if !view.aspect.is_finite() || view.aspect <= 0.0 {
        return Err("[CHECK] project_from_view aspect must be finite > 0".into());
    }
    let ortho = view.tan_half_fov_y <= 0.0;
    let ortho_half_h = (-view.tan_half_fov_y).max(1e-9);
    for fi in 0..mesh.faces.len() {
        let uvs: Vec<[f64; 2]> = mesh.faces[fi]
            .verts
            .iter()
            .map(|&gv| {
                let d = mesh.verts[gv] - view.eye;
                let (x, y, z) = (d.dot(view.right), d.dot(view.up), d.dot(view.forward));
                let (u, v) = if ortho {
                    (0.5 + 0.5 * x / (ortho_half_h * view.aspect), 0.5 + 0.5 * y / ortho_half_h)
                } else {
                    let zc = z.max(1e-9);
                    let t = view.tan_half_fov_y.max(1e-9);
                    (0.5 + 0.5 * x / (zc * t * view.aspect), 0.5 + 0.5 * y / (zc * t))
                };
                if clip_to_bounds {
                    [u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)]
                } else {
                    [u, v]
                }
            })
            .collect();
        set_face_uvs(mesh, fi, &uvs);
    }
    if scale_to_bounds {
        fit_bounds(mesh);
    }
    let nf = mesh.faces.len();
    Ok(compute_stats(mesh, nf))
}

/// K-MAT2 Lightmap Pack: LSCM unwrap + atlas pack (delegates to the full
/// pipeline; Blender's lightmap pack is unwrap-then-pack with margin).
pub fn lightmap_pack(
    mesh: &mut PolyMesh,
    angle_deg: f64,
    margin: f32,
    quality_iterations: u32,
) -> Result<UvStats, String> {
    let mut opts = UnwrapOptions {
        angle_deg,
        margin,
        minimize_stretch_iterations: quality_iterations.min(64),
        ..Default::default()
    };
    opts.fill_holes = true;
    super::api::unwrap_with_options(mesh, &opts)
}

/// K-MAT2 Reset (Blender `UV_OT_reset` / `ED_mesh_uv_loop_reset`): zero UVs.
pub fn reset_uvs(mesh: &mut PolyMesh) -> Result<(), String> {
    for f in mesh.faces.iter_mut() {
        for uv in f.uvs.iter_mut() {
            *uv = [0.0, 0.0];
        }
    }
    Ok(())
}

/// Spacing mode for Follow Active Quads (Blender `length_average` enum).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowMode {
    LengthAverage,
    Length,
    Even,
}

/// K-MAT2 Follow Active Quads: propagate the active face's UV rectangle
/// across the quad strip graph. Neighbor quads get their opposite edge at
/// the mode spacing (Even: active quad spacing; Length: true 3D side scaled
/// by the active UV/3D ratio; LengthAverage: average of the neighbor's two
/// side lengths, same scale), producing straight strips like Blender.
pub fn follow_active_quads(
    mesh: &mut PolyMesh,
    active_face: usize,
    mode: FollowMode,
) -> Result<UvStats, String> {
    validate_mesh(mesh)?;
    if active_face >= mesh.faces.len() {
        return Err(format!("[CHECK] follow_active_quads face {active_face} out of range"));
    }
    let af = &mesh.faces[active_face];
    if af.uvs.len() != af.verts.len() || af.verts.len() < 3 {
        return Err("[CHECK] follow_active_quads active face has no UVs".into());
    }
    // Active scale: uv side length / 3d side length averaged over its edges.
    let mut uv_sum = 0.0f64;
    let mut d3_sum = 0.0f64;
    for (i, &gv) in af.verts.iter().enumerate() {
        let j = (i + 1) % af.verts.len();
        let u0 = af.uvs[i].map(|x| x as f64);
        let u1 = af.uvs[j].map(|x| x as f64);
        uv_sum += (u1[0] - u0[0]).hypot(u1[1] - u0[1]);
        d3_sum += (mesh.verts[af.verts[j]] - mesh.verts[gv]).len();
    }
    if d3_sum <= 1e-12 {
        return Err("[CHECK] follow_active_quads active face is degenerate".into());
    }
    let active_scale = uv_sum / d3_sum;
    // Active opposite-edge spacing (for Even): uv distance across the quad.
    let active_even = uv_sum / af.verts.len().max(1) as f64;

    let adj = face_adjacency(mesh);
    let nf = mesh.faces.len();
    let mut out: Vec<Option<Vec<[f64; 2]>>> = vec![None; nf];
    out[active_face] = Some(
        af.uvs.iter().map(|&[u, v]| [u as f64, v as f64]).collect(),
    );
    let mut queue: VecDeque<usize> = VecDeque::new();
    queue.push_back(active_face);
    let uv_at = |mesh: &PolyMesh, store: &Vec<Option<Vec<[f64; 2]>>>, fi: usize, gv: usize| -> [f64; 2] {
        let _ = mesh;
        let ci = mesh.faces[fi].verts.iter().position(|&v| v == gv).unwrap();
        store[fi].as_ref().unwrap()[ci]
    };
    while let Some(fi) = queue.pop_front() {
        for &(nb, (ea, eb)) in &adj[fi] {
            if out[nb].is_some() {
                continue;
            }
            let nverts: Vec<usize> = mesh.faces[nb].verts.iter().copied().collect();
            if nverts.len() < 3 {
                continue;
            }
            let (ua, ub) = (uv_at(mesh, &out, fi, ea), uv_at(mesh, &out, fi, eb));
            let edge = [ub[0] - ua[0], ub[1] - ua[1]];
            let elen = edge[0].hypot(edge[1]).max(1e-12);
            let perp = [edge[1] / elen, -edge[0] / elen];
            // Sign: away from the parent face's other corners.
            let mut cen = [0.0f64; 2];
            let mut cnt = 0.0f64;
            for (ci, &gv) in mesh.faces[fi].verts.iter().enumerate() {
                if gv != ea && gv != eb {
                    let p = out[fi].as_ref().unwrap()[ci];
                    cen = [cen[0] + p[0], cen[1] + p[1]];
                    cnt += 1.0;
                }
            }
            let mid = [(ua[0] + ub[0]) * 0.5, (ua[1] + ub[1]) * 0.5];
            let side_sign = if cnt > 0.0 {
                let d = [(cen[0] / cnt - mid[0]) * perp[0] + (cen[1] / cnt - mid[1]) * perp[1], 0.0];
                if d[0] > 0.0 { -1.0 } else { 1.0 }
            } else {
                1.0
            };
            // Spacing length in UV units.
            let spacing = match mode {
                FollowMode::Even => active_even,
                FollowMode::Length | FollowMode::LengthAverage => {
                    // Neighbor true adjacent edge lengths from ea/eb to opposite corners.
                    let others: Vec<usize> = nverts.iter().copied().filter(|&v| v != ea && v != eb).collect();
                    let sides: Vec<f64> = others
                        .iter()
                        .map(|&o| {
                            let pos = nverts.iter().position(|&v| v == o).unwrap();
                            let prev = nverts[(pos + nverts.len() - 1) % nverts.len()];
                            let next = nverts[(pos + 1) % nverts.len()];
                            if prev == ea || next == ea {
                                (mesh.verts[o] - mesh.verts[ea]).len()
                            } else if prev == eb || next == eb {
                                (mesh.verts[o] - mesh.verts[eb]).len()
                            } else {
                                (mesh.verts[o] - mesh.verts[ea]).len().min((mesh.verts[o] - mesh.verts[eb]).len())
                            }
                        })
                        .collect();
                    let s3 = if sides.is_empty() {
                        1.0
                    } else {
                        sides.iter().sum::<f64>() / sides.len() as f64
                    };
                    s3 * active_scale
                }
            };
            let spacing = spacing.max(1e-9);
            let mut uvs = vec![[0.0f64; 2]; nverts.len()];
            for (ci, &gv) in nverts.iter().enumerate() {
                uvs[ci] = if gv == ea {
                    ua
                } else if gv == eb {
                    ub
                } else {
                    // Corner adjacent to ea sits above ua, adjacent to eb above ub;
                    // apex corners equidistant use the midpoint projection.
                    let prev = nverts[(ci + nverts.len() - 1) % nverts.len()];
                    let next = nverts[(ci + 1) % nverts.len()];
                    let base = if prev == ea || next == ea {
                        if prev == eb || next == eb { mid } else { ua }
                    } else if prev == eb || next == eb {
                        ub
                    } else {
                        mid
                    };
                    [
                        base[0] + perp[0] * spacing * side_sign,
                        base[1] + perp[1] * spacing * side_sign,
                    ]
                };
            }
            out[nb] = Some(uvs);
            queue.push_back(nb);
        }
    }
    for fi in 0..nf {
        if let Some(uvs) = &out[fi] {
            set_face_uvs(mesh, fi, uvs);
        }
    }
    Ok(compute_stats(mesh, nf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kmot_mat2_map_oracles_match_blender() {
        // map_to_sphere: +x axis -> u = atan2(1,0)/2π = 0.25, v = atan2(1,0)/π = 0.5.
        let (u, v, reg) = map_to_sphere(1.0, 0.0, 0.0);
        assert!(reg && (u - 0.25).abs() < 1e-12 && (v - 0.5).abs() < 1e-12, "({u},{v},{reg})");
        // North pole: len_xy = 0 -> u = 0.5 (pole rule), v = atan2(0,-1)/π = 1.
        let (u, v, reg) = map_to_sphere(0.0, 0.0, 1.0);
        assert!(!reg && (u - 0.5).abs() < 1e-12 && (v - 1.0).abs() < 1e-12, "({u},{v},{reg})");
        // South pole: v = atan2(0, 1)/π = 0.
        let (u, v, reg) = map_to_sphere(0.0, 0.0, -1.0);
        assert!(!reg && (u - 0.5).abs() < 1e-12 && v.abs() < 1e-12, "({u},{v},{reg})");
        // map_to_tube: -y direction -> u = atan2(0,1)/2π = 0; z=0.5 -> v=0.75.
        let (u, v, reg) = map_to_tube(0.0, -1.0, 0.5);
        assert!(reg && u.abs() < 1e-12 && (v - 0.75).abs() < 1e-12, "({u},{v},{reg})");
        // On-axis: u = 0.5 pole rule.
        let (u, _, reg) = map_to_tube(0.0, 0.0, 0.25);
        assert!(!reg && (u - 0.5).abs() < 1e-12);
    }

    #[test]
    fn cube_project_signed_right_handed_basis_avoids_mirrored_faces() {
        // E14: signed basis yields right-handed non-mirrored UVs for opposite faces too.
        let mut cube = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let st = cube_project_ex(&mut cube, 2.0, None, 0.0, false).expect("cube project");
        assert_eq!(st.inverted_tris, 0);
        for (fi, f) in cube.faces.iter().enumerate() {
            let n = cube.face_normal(fi);
            let (tu, tv) = signed_projection_basis(n);
            assert!(tu.cross(tv).dot(n) > 0.5, "E14: right-handed basis for {n:?}");
            assert!(f.uvs.len() == f.verts.len());
        }
    }
}
