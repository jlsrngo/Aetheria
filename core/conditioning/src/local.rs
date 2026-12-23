
use crate::bvh::TriBvh;
use crate::math::{Vec2, Vec3};
use crate::mesh::Mesh;
use crate::repair::fill_holes;
use std::collections::{HashMap, HashSet};

const CREASE_COS: f64 = 0.819152;
const SQRT3_4: f64 = 6.928203230275509;

#[derive(Debug, Clone)]
pub enum LocalSelection {
    AutoDefects,
    SelfIntersections,
    Slivers,
    Holes,
    Sphere { center: Vec3, radius: f64 },
    Box { min: Vec3, max: Vec3 },
    Part(String),
}

#[derive(Debug, Clone)]
pub struct LocalRemeshOptions {
    pub selection: LocalSelection,
    pub rings: usize,
    pub iters: usize,
    pub target_edge_len: Option<f64>,
    pub density: f64,
    pub sliver_thresh: f64,
    pub smooth: f64,
    pub project: bool,
    pub fill_open_holes: bool,
    pub max_hole_edges: usize,
}

impl Default for LocalRemeshOptions {
    fn default() -> Self {
        Self {
            selection: LocalSelection::AutoDefects,
            rings: 1,
            iters: 3,
            target_edge_len: None,
            density: 1.0,
            sliver_thresh: 0.30,
            smooth: 0.35,
            project: true,
            fill_open_holes: true,
            max_hole_edges: 128,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LocalRemeshReport {
    pub protected_faces: usize,
    pub protected_verts: usize,
    pub band_faces: usize,
    pub interior_faces_before: usize,
    pub edited_faces_after: usize,
    pub interface_edges: usize,
    pub interface_completeness_pct: f64,
    pub defects_before: usize,
    pub defects_after: usize,
    pub min_quality_before: f64,
    pub min_quality_after: f64,
    pub holes_filled: usize,
}

#[inline]
fn edge_key(a: usize, b: usize) -> (usize, usize) {
    if a < b {
        (a, b)
    } else {
        (b, a)
    }
}

#[inline]
fn uv_dist_sq(a: Vec2, b: Vec2) -> f64 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    dx * dx + dy * dy
}

#[inline]
pub fn tri_quality(verts: &[Vec3], t: [usize; 3]) -> f64 {
    let a = verts[t[0]];
    let b = verts[t[1]];
    let c = verts[t[2]];
    let area = 0.5 * (b - a).cross(c - a).len();
    let l2 = (b - a).len_sq() + (c - b).len_sq() + (a - c).len_sq();
    if l2 <= 1e-20 {
        0.0
    } else {
        (SQRT3_4 * area / l2).clamp(0.0, 1.0)
    }
}

pub fn local_remesh(mesh: &mut Mesh, opts: &LocalRemeshOptions) -> LocalRemeshReport {
    if mesh.tris.len() < 4 {
        return LocalRemeshReport {
            protected_faces: mesh.tris.len(),
            protected_verts: mesh.verts.len(),
            band_faces: 0,
            interior_faces_before: 0,
            edited_faces_after: 0,
            interface_edges: 0,
            interface_completeness_pct: 100.0,
            defects_before: 0,
            defects_after: 0,
            min_quality_before: 1.0,
            min_quality_after: 1.0,
            holes_filled: 0,
        };
    }

    let sliver_thresh = opts.sliver_thresh.clamp(0.02, 0.85);
    let mut holes_filled = 0usize;
    let pre_fill_tris = mesh.tris.len();

    if opts.fill_open_holes
        && matches!(
            opts.selection,
            LocalSelection::AutoDefects | LocalSelection::Holes
        )
    {
        let filled = fill_holes(mesh, opts.max_hole_edges.max(3));
        holes_filled = filled;
        if mesh.uvs.len() != mesh.tris.len() {
            mesh.uvs.clear();
        }
    }

    let f_cnt = mesh.tris.len();
    let v_cnt = mesh.verts.len();

    let full_bvh = TriBvh::build(mesh);
    let si_tris_vec = full_bvh.self_intersecting_tris(mesh);
    let mut is_si = vec![false; f_cnt];
    for &ti in &si_tris_vec {
        is_si[ti] = true;
    }

    let mut is_sliver = vec![false; f_cnt];
    let mut sliver_count = 0usize;
    for (ti, &t) in mesh.tris.iter().enumerate() {
        if tri_quality(&mesh.verts, t) < sliver_thresh {
            is_sliver[ti] = true;
            sliver_count += 1;
        }
    }
    let defects_before = (0..f_cnt).filter(|&ti| is_si[ti] || is_sliver[ti]).count();

    let mut seed_face = vec![false; f_cnt];
    match &opts.selection {
        LocalSelection::AutoDefects => {
            for ti in pre_fill_tris..f_cnt {
                seed_face[ti] = true;
            }
            for ti in 0..f_cnt {
                if is_si[ti] || is_sliver[ti] {
                    seed_face[ti] = true;
                }
            }
            mark_boundary_and_nm_faces(mesh, &mut seed_face);
        }
        LocalSelection::SelfIntersections => {
            for ti in 0..f_cnt {
                if is_si[ti] {
                    seed_face[ti] = true;
                }
            }
        }
        LocalSelection::Slivers => {
            for ti in 0..f_cnt {
                if is_sliver[ti] {
                    seed_face[ti] = true;
                }
            }
        }
        LocalSelection::Holes => {
            for ti in pre_fill_tris..f_cnt {
                seed_face[ti] = true;
            }
            mark_boundary_and_nm_faces(mesh, &mut seed_face);
        }
        LocalSelection::Sphere { center, radius } => {
            let r2 = radius.max(0.0) * radius.max(0.0);
            for (ti, &t) in mesh.tris.iter().enumerate() {
                let a = mesh.verts[t[0]];
                let b = mesh.verts[t[1]];
                let c = mesh.verts[t[2]];
                let cent = (a + b + c) * (1.0 / 3.0);
                if (cent - *center).len_sq() <= r2
                    || (a - *center).len_sq() <= r2
                    || (b - *center).len_sq() <= r2
                    || (c - *center).len_sq() <= r2
                {
                    seed_face[ti] = true;
                }
            }
        }
        LocalSelection::Box { min, max } => {
            let in_box = |p: Vec3| -> bool {
                p.x >= min.x
                    && p.x <= max.x
                    && p.y >= min.y
                    && p.y <= max.y
                    && p.z >= min.z
                    && p.z <= max.z
            };
            for (ti, &t) in mesh.tris.iter().enumerate() {
                let a = mesh.verts[t[0]];
                let b = mesh.verts[t[1]];
                let c = mesh.verts[t[2]];
                let cent = (a + b + c) * (1.0 / 3.0);
                if in_box(cent) || in_box(a) || in_box(b) || in_box(c) {
                    seed_face[ti] = true;
                }
            }
        }
        LocalSelection::Part(name) => {
            if mesh.has_parts() {
                let target_pid = mesh
                    .part_names
                    .iter()
                    .position(|n| n.eq_ignore_ascii_case(name))
                    .map(|i| i as u16);
                if let Some(pid) = target_pid {
                    for (ti, &p) in mesh.tri_part.iter().enumerate() {
                        if p == pid {
                            seed_face[ti] = true;
                        }
                    }
                }
            }
        }
    }

    let seed_cnt = seed_face.iter().filter(|&&b| b).count();
    if seed_cnt == 0 {
        let min_q = mesh
            .tris
            .iter()
            .map(|&t| tri_quality(&mesh.verts, t))
            .fold(1.0_f64, f64::min);
        return LocalRemeshReport {
            protected_faces: f_cnt,
            protected_verts: v_cnt,
            band_faces: 0,
            interior_faces_before: 0,
            edited_faces_after: 0,
            interface_edges: 0,
            interface_completeness_pct: 100.0,
            defects_before,
            defects_after: defects_before,
            min_quality_before: min_q,
            min_quality_after: min_q,
            holes_filled,
        };
    }

    let mut in_u = seed_face.clone();
    let rings = opts.rings.min(8);
    if rings > 0 {
        let mut v_tris: Vec<Vec<usize>> = vec![Vec::new(); v_cnt];
        for (ti, &t) in mesh.tris.iter().enumerate() {
            v_tris[t[0]].push(ti);
            v_tris[t[1]].push(ti);
            v_tris[t[2]].push(ti);
        }
        for _ in 0..rings {
            let mut next_u = in_u.clone();
            for (ti, &sel) in in_u.iter().enumerate() {
                if !sel {
                    continue;
                }
                for &vi in &mesh.tris[ti] {
                    for &nb_ti in &v_tris[vi] {
                        next_u[nb_ti] = true;
                    }
                }
            }
            in_u = next_u;
        }
    }

    let mut in_k_vert = vec![false; v_cnt];
    let mut in_u_vert = vec![false; v_cnt];
    let mut protected_faces = 0usize;
    for (ti, &t) in mesh.tris.iter().enumerate() {
        if in_u[ti] {
            in_u_vert[t[0]] = true;
            in_u_vert[t[1]] = true;
            in_u_vert[t[2]] = true;
        } else {
            protected_faces += 1;
            in_k_vert[t[0]] = true;
            in_k_vert[t[1]] = true;
            in_k_vert[t[2]] = true;
        }
    }

    let locked_vert: Vec<bool> = in_k_vert.clone();
    let protected_verts = locked_vert.iter().filter(|&&b| b).count();

    let seam_vert: Vec<bool> = (0..v_cnt).map(|v| in_k_vert[v] && in_u_vert[v]).collect();

    let mut seam_edges: HashMap<(usize, usize), (usize, bool)> = HashMap::new();
    let mut edge_inc: HashMap<(usize, usize), Vec<(usize, bool)>> =
        HashMap::with_capacity(f_cnt * 2);
    for (ti, &t) in mesh.tris.iter().enumerate() {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let k = edge_key(a, b);
            edge_inc.entry(k).or_default().push((ti, a < b));
        }
    }
    let mut seam_edge_lens: Vec<f64> = Vec::new();
    for (&ek, inc) in &edge_inc {
        if inc.len() == 2 {
            let (t0, fwd0) = inc[0];
            let (t1, fwd1) = inc[1];
            if in_u[t0] != in_u[t1] && fwd0 != fwd1 {
                let (k_tri, k_fwd) = if !in_u[t0] { (t0, fwd0) } else { (t1, fwd1) };
                seam_edges.insert(ek, (k_tri, k_fwd));
                seam_edge_lens.push((mesh.verts[ek.1] - mesh.verts[ek.0]).len());
            }
        }
    }

    let mut band_faces = 0usize;
    let mut interior_faces_before = 0usize;
    let mut min_quality_before = 1.0_f64;
    let mut u_edge_lens: Vec<f64> = Vec::new();
    let mut u_has_si = false;
    for (ti, &t) in mesh.tris.iter().enumerate() {
        if !in_u[ti] {
            continue;
        }
        if is_si[ti] {
            u_has_si = true;
        }
        let q = tri_quality(&mesh.verts, t);
        if q < min_quality_before {
            min_quality_before = q;
        }
        if seam_vert[t[0]] || seam_vert[t[1]] || seam_vert[t[2]] {
            band_faces += 1;
        } else {
            interior_faces_before += 1;
        }
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            u_edge_lens.push((mesh.verts[b] - mesh.verts[a]).len());
        }
    }

    let base_l = if let Some(el) = opts.target_edge_len.filter(|&x| x.is_finite() && x > 1e-6) {
        el
    } else if !seam_edge_lens.is_empty() {
        median(&mut seam_edge_lens).max(1e-5)
    } else if !u_edge_lens.is_empty() {
        median(&mut u_edge_lens).max(1e-5)
    } else {
        0.05
    };
    let density = opts.density.clamp(0.2, 5.0);
    let target_l = (base_l / density).max(1e-5);
    let hi_len = target_l * (4.0 / 3.0);
    let lo_len = target_l * (4.0 / 5.0);

    let clean_bvh_opt = if opts.project {
        if u_has_si {
            let mut clean_mesh = Mesh::new("clean_ref");
            clean_mesh.verts = mesh.verts.clone();
            for (ti, &t) in mesh.tris.iter().enumerate() {
                if !is_si[ti] {
                    clean_mesh.tris.push(t);
                }
            }
            if clean_mesh.tris.len() >= 4 {
                Some(TriBvh::build(&clean_mesh))
            } else {
                None
            }
        } else {
            Some(full_bvh)
        }
    } else {
        None
    };

    let mut v_locked = locked_vert;
    let mut v_is_seam = seam_vert;
    let mut f_in_u = in_u;
    let mut v_untangle = vec![false; v_cnt];
    for (ti, &t) in mesh.tris.iter().enumerate() {
        if is_si[ti] && f_in_u[ti] {
            for &vi in &t {
                if !v_locked[vi] {
                    v_untangle[vi] = true;
                }
            }
        }
    }

    let iters = opts.iters.clamp(1, 10);
    let smooth_lambda = opts.smooth.clamp(0.0, 0.85);
    let tri_cap = (mesh.tris.len() + (f_in_u.iter().filter(|&&b| b).count() * 6).max(64))
        .min(mesh.tris.len() * 4 + 256);

    for _ in 0..iters {
        local_split_long_edges(
            mesh,
            &mut f_in_u,
            &mut v_locked,
            &mut v_is_seam,
            &mut v_untangle,
            hi_len,
            tri_cap,
        );
        local_collapse_short_edges(mesh, &mut f_in_u, &v_locked, lo_len);
        local_flip_for_valence(mesh, &f_in_u);
        local_smooth_and_project(
            mesh,
            &f_in_u,
            &v_locked,
            &v_is_seam,
            &v_untangle,
            clean_bvh_opt.as_ref(),
            smooth_lambda,
        );
    }

    let interface_edges = seam_edges.len();
    let interface_completeness_pct = if interface_edges == 0 {
        100.0
    } else {
        let mut post_edge_inc: HashMap<(usize, usize), Vec<(usize, bool, bool)>> =
            HashMap::with_capacity(mesh.tris.len() * 2);
        for (ti, &t) in mesh.tris.iter().enumerate() {
            let in_u_flag = f_in_u[ti];
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let k = edge_key(a, b);
                if seam_edges.contains_key(&k) {
                    post_edge_inc
                        .entry(k)
                        .or_default()
                        .push((ti, a < b, in_u_flag));
                }
            }
        }
        let mut complete = 0usize;
        for (&ek, &(_orig_k_tri, orig_k_fwd)) in &seam_edges {
            if let Some(inc) = post_edge_inc.get(&ek) {
                if inc.len() == 2 {
                    let k_cnt = inc
                        .iter()
                        .filter(|&&(_, fwd, u)| !u && fwd == orig_k_fwd)
                        .count();
                    let u_cnt = inc
                        .iter()
                        .filter(|&&(_, fwd, u)| u && fwd != orig_k_fwd)
                        .count();
                    if k_cnt == 1 && u_cnt == 1 {
                        complete += 1;
                    }
                }
            }
        }
        100.0 * complete as f64 / interface_edges as f64
    };

    let edited_faces_after = f_in_u.iter().filter(|&&b| b).count();
    let min_quality_after = mesh
        .tris
        .iter()
        .enumerate()
        .filter(|&(ti, _)| f_in_u[ti])
        .map(|(_, &t)| tri_quality(&mesh.verts, t))
        .fold(1.0_f64, f64::min);

    let post_bvh = TriBvh::build(mesh);
    let post_si = post_bvh.self_intersecting_tris(mesh);
    let mut post_is_si = vec![false; mesh.tris.len()];
    for &ti in &post_si {
        post_is_si[ti] = true;
    }
    let defects_after = mesh
        .tris
        .iter()
        .enumerate()
        .filter(|&(ti, &t)| post_is_si[ti] || tri_quality(&mesh.verts, t) < sliver_thresh)
        .count();

    let _ = sliver_count;

    LocalRemeshReport {
        protected_faces,
        protected_verts,
        band_faces,
        interior_faces_before,
        edited_faces_after,
        interface_edges,
        interface_completeness_pct,
        defects_before,
        defects_after,
        min_quality_before,
        min_quality_after,
        holes_filled,
    }
}

fn mark_boundary_and_nm_faces(mesh: &Mesh, mark: &mut [bool]) {
    let mut edge_tris: HashMap<(usize, usize), Vec<usize>> =
        HashMap::with_capacity(mesh.tris.len() * 2);
    for (ti, &t) in mesh.tris.iter().enumerate() {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            edge_tris.entry(edge_key(a, b)).or_default().push(ti);
        }
    }
    for ts in edge_tris.values() {
        if ts.len() != 2 {
            for &ti in ts {
                mark[ti] = true;
            }
        }
    }
}

fn median(vals: &mut [f64]) -> f64 {
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    vals[vals.len() / 2]
}

fn local_split_long_edges(
    mesh: &mut Mesh,
    f_in_u: &mut Vec<bool>,
    v_locked: &mut Vec<bool>,
    v_is_seam: &mut Vec<bool>,
    v_untangle: &mut Vec<bool>,
    max_len: f64,
    tri_cap: usize,
) {
    let max_len_sq = max_len * max_len;
    let mut edge_faces: HashMap<(usize, usize), Vec<usize>> =
        HashMap::with_capacity(mesh.tris.len() * 2);
    for (fi, &t) in mesh.tris.iter().enumerate() {
        if !f_in_u[fi] {
            continue;
        }
        for (u, v) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            edge_faces.entry(edge_key(u, v)).or_default().push(fi);
        }
    }
    for (fi, &t) in mesh.tris.iter().enumerate() {
        if f_in_u[fi] {
            continue;
        }
        for (u, v) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            if let Some(fs) = edge_faces.get_mut(&edge_key(u, v)) {
                fs.push(fi);
            }
        }
    }

    let mut long_edges: Vec<((usize, usize), f64)> = edge_faces
        .iter()
        .filter_map(|(&(u, v), fs)| {
            if fs.len() != 2 || !f_in_u[fs[0]] || !f_in_u[fs[1]] {
                return None;
            }
            let d2 = (mesh.verts[v] - mesh.verts[u]).len_sq();
            if d2 > max_len_sq {
                Some(((u, v), d2))
            } else {
                None
            }
        })
        .collect();
    long_edges.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    let keep_uvs = mesh.has_uvs();
    let keep_colors = mesh.has_colors();
    let keep_mats = mesh.has_materials();
    let keep_parts = mesh.has_parts();
    let mut touched = vec![false; mesh.tris.len()];
    let mut additions: Vec<[usize; 3]> = Vec::new();
    let mut add_uvs: Vec<[Vec2; 3]> = Vec::new();
    let mut add_mats: Vec<u16> = Vec::new();
    let mut add_parts: Vec<u16> = Vec::new();

    for ((u, v), _) in long_edges {
        if mesh.tris.len() + additions.len() >= tri_cap {
            break;
        }
        let Some(fs) = edge_faces.get(&(u, v)) else {
            continue;
        };
        if fs.len() != 2 || !f_in_u[fs[0]] || !f_in_u[fs[1]] {
            continue;
        }
        let f0 = fs[0];
        let f1 = fs[1];
        if touched[f0] || touched[f1] {
            continue;
        }

        let mid_idx = mesh.verts.len();
        let split_tri =
            |t: [usize; 3],
             uv_opt: Option<[Vec2; 3]>|
             -> Option<([usize; 3], [usize; 3], Option<([Vec2; 3], [Vec2; 3])>)> {
                for k in 0..3 {
                    let k1 = (k + 1) % 3;
                    let k2 = (k + 2) % 3;
                    let a = t[k];
                    let b = t[k1];
                    let c = t[k2];
                    if edge_key(a, b) == (u, v) {
                        let uv_split = uv_opt.map(|uv| {
                            let um =
                                Vec2::new(0.5 * (uv[k].x + uv[k1].x), 0.5 * (uv[k].y + uv[k1].y));
                            ([uv[k], um, uv[k2]], [um, uv[k1], uv[k2]])
                        });
                        return Some(([a, mid_idx, c], [mid_idx, b, c], uv_split));
                    }
                }
                None
            };

        let uv0 = if keep_uvs { Some(mesh.uvs[f0]) } else { None };
        let uv1 = if keep_uvs { Some(mesh.uvs[f1]) } else { None };
        let Some((t0a, t0b, uvs0)) = split_tri(mesh.tris[f0], uv0) else {
            continue;
        };
        let Some((t1a, t1b, uvs1)) = split_tri(mesh.tris[f1], uv1) else {
            continue;
        };

        let mid_pos = (mesh.verts[u] + mesh.verts[v]) * 0.5;
        mesh.verts.push(mid_pos);
        v_locked.push(false);
        v_is_seam.push(false);
        v_untangle.push(v_untangle[u] && v_untangle[v]);
        if keep_colors {
            let ca = mesh.colors[u];
            let cb = mesh.colors[v];
            mesh.colors.push([
                0.5 * (ca[0] + cb[0]),
                0.5 * (ca[1] + cb[1]),
                0.5 * (ca[2] + cb[2]),
                0.5 * (ca[3] + cb[3]),
            ]);
        }

        mesh.tris[f0] = t0a;
        mesh.tris[f1] = t1a;
        additions.push(t0b);
        additions.push(t1b);
        if keep_uvs {
            if let (Some((u0a, u0b)), Some((u1a, u1b))) = (uvs0, uvs1) {
                mesh.uvs[f0] = u0a;
                mesh.uvs[f1] = u1a;
                add_uvs.push(u0b);
                add_uvs.push(u1b);
            }
        }
        if keep_mats {
            add_mats.push(mesh.tri_mat[f0]);
            add_mats.push(mesh.tri_mat[f1]);
        }
        if keep_parts {
            add_parts.push(mesh.tri_part[f0]);
            add_parts.push(mesh.tri_part[f1]);
        }
        touched[f0] = true;
        touched[f1] = true;
    }

    let add_n = additions.len();
    mesh.tris.extend(additions);
    f_in_u.resize(f_in_u.len() + add_n, true);
    if keep_uvs {
        mesh.uvs.extend(add_uvs);
    }
    if keep_mats {
        mesh.tri_mat.extend(add_mats);
    }
    if keep_parts {
        mesh.tri_part.extend(add_parts);
    }
}

fn local_collapse_short_edges(
    mesh: &mut Mesh,
    f_in_u: &mut Vec<bool>,
    v_locked: &[bool],
    min_len: f64,
) {
    let min_len_sq = min_len * min_len;
    let n_v = mesh.verts.len();
    let mut v_faces: Vec<Vec<usize>> = vec![Vec::new(); n_v];
    let mut f_alive = vec![true; mesh.tris.len()];
    let mut v_alive = vec![true; n_v];

    for (fi, &t) in mesh.tris.iter().enumerate() {
        v_faces[t[0]].push(fi);
        v_faces[t[1]].push(fi);
        v_faces[t[2]].push(fi);
    }

    let keep_uvs = mesh.has_uvs();
    let keep_colors = mesh.has_colors();
    let keep_mats = mesh.has_materials();
    let keep_parts = mesh.has_parts();

    let mut candidates: Vec<(f64, usize, usize)> = Vec::new();
    let mut seen: HashSet<(usize, usize)> = HashSet::with_capacity(mesh.tris.len());
    for (fi, &t) in mesh.tris.iter().enumerate() {
        if !f_in_u[fi] {
            continue;
        }
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let k = edge_key(a, b);
            if v_locked[k.0] && v_locked[k.1] {
                continue;
            }
            if seen.insert(k) {
                let d2 = (mesh.verts[k.1] - mesh.verts[k.0]).len_sq();
                if d2 < min_len_sq {
                    candidates.push((d2, k.0, k.1));
                }
            }
        }
    }
    candidates.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    for (_, raw_u, raw_v) in candidates {
        let (u, v, pin_u) = if v_locked[raw_u] {
            (raw_u, raw_v, true)
        } else if v_locked[raw_v] {
            (raw_v, raw_u, true)
        } else {
            (raw_u, raw_v, false)
        };
        if v_locked[v] || !v_alive[u] || !v_alive[v] {
            continue;
        }
        if (mesh.verts[v] - mesh.verts[u]).len_sq() >= min_len_sq {
            continue;
        }

        let fu: Vec<usize> = v_faces[u].iter().copied().filter(|&f| f_alive[f]).collect();
        let fv: Vec<usize> = v_faces[v].iter().copied().filter(|&f| f_alive[f]).collect();
        if !fv.iter().all(|&f| f_in_u[f]) {
            continue;
        }
        let shared: Vec<usize> = fu.iter().copied().filter(|f| fv.contains(f)).collect();
        if shared.len() != 2 || !f_in_u[shared[0]] || !f_in_u[shared[1]] {
            continue;
        }
        if (keep_mats && mesh.tri_mat[shared[0]] != mesh.tri_mat[shared[1]])
            || (keep_parts && mesh.tri_part[shared[0]] != mesh.tri_part[shared[1]])
        {
            continue;
        }
        if keep_uvs && (is_uv_seam_vertex(mesh, u, &fu) || is_uv_seam_vertex(mesh, v, &fv)) {
            continue;
        }

        let mut nu: HashSet<usize> = HashSet::new();
        for &fi in &fu {
            for &x in &mesh.tris[fi] {
                if x != u {
                    nu.insert(x);
                }
            }
        }
        let mut nv: HashSet<usize> = HashSet::new();
        for &fi in &fv {
            for &x in &mesh.tris[fi] {
                if x != v {
                    nv.insert(x);
                }
            }
        }
        let common: Vec<usize> = nu.intersection(&nv).copied().collect();
        if common.len() != 2 {
            continue;
        }
        let deg_ok = common.iter().all(|&w| {
            let mut nbrs: HashSet<usize> = HashSet::new();
            for &fi in &v_faces[w] {
                if f_alive[fi] {
                    for &x in &mesh.tris[fi] {
                        if x != w {
                            nbrs.insert(x);
                        }
                    }
                }
            }
            nbrs.len() >= 4
        });
        if !deg_ok {
            continue;
        }

        let target_pos = if pin_u {
            mesh.verts[u]
        } else {
            (mesh.verts[u] + mesh.verts[v]) * 0.5
        };

        let mut fold = false;
        for &fi in fu.iter().chain(fv.iter()) {
            if shared.contains(&fi) {
                continue;
            }
            let t = mesh.tris[fi];
            let old_n =
                (mesh.verts[t[1]] - mesh.verts[t[0]]).cross(mesh.verts[t[2]] - mesh.verts[t[0]]);
            let p0 = if t[0] == u || t[0] == v {
                target_pos
            } else {
                mesh.verts[t[0]]
            };
            let p1 = if t[1] == u || t[1] == v {
                target_pos
            } else {
                mesh.verts[t[1]]
            };
            let p2 = if t[2] == u || t[2] == v {
                target_pos
            } else {
                mesh.verts[t[2]]
            };
            let new_n = (p1 - p0).cross(p2 - p0);
            let o2 = old_n.len_sq();
            let n2 = new_n.len_sq();
            if n2 < 1e-20 || (o2 > 1e-20 && old_n.dot(new_n) <= 0.25 * (o2 * n2).sqrt()) {
                fold = true;
                break;
            }
        }
        if fold {
            continue;
        }

        let new_uv = if keep_uvs {
            let uv_u = first_vert_uv(mesh, u, &fu);
            let uv_v = first_vert_uv(mesh, v, &fv);
            if pin_u {
                uv_u
            } else {
                Vec2::new(0.5 * (uv_u.x + uv_v.x), 0.5 * (uv_u.y + uv_v.y))
            }
        } else {
            Vec2::ZERO
        };

        mesh.verts[u] = target_pos;
        if keep_colors && !pin_u {
            let cu = mesh.colors[u];
            let cv = mesh.colors[v];
            mesh.colors[u] = [
                0.5 * (cu[0] + cv[0]),
                0.5 * (cu[1] + cv[1]),
                0.5 * (cu[2] + cv[2]),
                0.5 * (cu[3] + cv[3]),
            ];
        }
        v_alive[v] = false;
        for &sf in &shared {
            f_alive[sf] = false;
        }
        if keep_uvs && !pin_u {
            for &fi in &fu {
                if !f_alive[fi] {
                    continue;
                }
                for k in 0..3 {
                    if mesh.tris[fi][k] == u {
                        mesh.uvs[fi][k] = new_uv;
                    }
                }
            }
        }
        for &fi in &fv {
            if !f_alive[fi] {
                continue;
            }
            for k in 0..3 {
                if mesh.tris[fi][k] == v {
                    mesh.tris[fi][k] = u;
                    if keep_uvs {
                        mesh.uvs[fi][k] = new_uv;
                    }
                }
            }
            v_faces[u].push(fi);
        }
        v_faces[v].clear();
    }

    let mut new_tris = Vec::with_capacity(mesh.tris.len());
    let mut new_in_u = Vec::with_capacity(mesh.tris.len());
    let mut new_uvs = if keep_uvs {
        Vec::with_capacity(mesh.uvs.len())
    } else {
        Vec::new()
    };
    let mut new_mats = if keep_mats {
        Vec::with_capacity(mesh.tri_mat.len())
    } else {
        Vec::new()
    };
    let mut new_parts = if keep_parts {
        Vec::with_capacity(mesh.tri_part.len())
    } else {
        Vec::new()
    };

    for i in 0..mesh.tris.len() {
        if f_alive[i] {
            new_tris.push(mesh.tris[i]);
            new_in_u.push(f_in_u[i]);
            if keep_uvs {
                new_uvs.push(mesh.uvs[i]);
            }
            if keep_mats {
                new_mats.push(mesh.tri_mat[i]);
            }
            if keep_parts {
                new_parts.push(mesh.tri_part[i]);
            }
        }
    }
    mesh.tris = new_tris;
    *f_in_u = new_in_u;
    if keep_uvs {
        mesh.uvs = new_uvs;
    }
    if keep_mats {
        mesh.tri_mat = new_mats;
    }
    if keep_parts {
        mesh.tri_part = new_parts;
    }
}

fn first_vert_uv(mesh: &Mesh, v: usize, faces: &[usize]) -> Vec2 {
    for &fi in faces {
        let t = mesh.tris[fi];
        for k in 0..3 {
            if t[k] == v {
                return mesh.uvs[fi][k];
            }
        }
    }
    Vec2::ZERO
}

fn is_uv_seam_vertex(mesh: &Mesh, v: usize, faces: &[usize]) -> bool {
    let mut ref_uv: Option<Vec2> = None;
    for &fi in faces {
        let t = mesh.tris[fi];
        for k in 0..3 {
            if t[k] == v {
                let u = mesh.uvs[fi][k];
                if let Some(r) = ref_uv {
                    if uv_dist_sq(r, u) > 1e-8 {
                        return true;
                    }
                } else {
                    ref_uv = Some(u);
                }
            }
        }
    }
    false
}

fn local_flip_for_valence(mesh: &mut Mesh, f_in_u: &[bool]) {
    let keep_uvs = mesh.has_uvs();
    let keep_mats = mesh.has_materials();
    let keep_parts = mesh.has_parts();
    let n_v = mesh.verts.len();
    let mut deg: Vec<isize> = vec![0; n_v];
    let mut edge_faces: HashMap<(usize, usize), Vec<usize>> =
        HashMap::with_capacity(mesh.tris.len() * 2);

    for (fi, &t) in mesh.tris.iter().enumerate() {
        for (u, v) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let k = edge_key(u, v);
            let entry = edge_faces.entry(k).or_default();
            if entry.is_empty() {
                deg[k.0] += 1;
                deg[k.1] += 1;
            }
            entry.push(fi);
        }
    }

    let keys: Vec<(usize, usize)> = edge_faces
        .iter()
        .filter_map(|(&ek, fs)| {
            if fs.len() == 2 && f_in_u[fs[0]] && f_in_u[fs[1]] {
                Some(ek)
            } else {
                None
            }
        })
        .collect();
    let mut touched = vec![false; mesh.tris.len()];
    let mut added_edges: HashSet<(usize, usize)> = HashSet::new();

    for (u, v) in keys {
        let Some(fs) = edge_faces.get(&(u, v)) else {
            continue;
        };
        if fs.len() != 2 {
            continue;
        }
        let f0 = fs[0];
        let f1 = fs[1];
        if !f_in_u[f0] || !f_in_u[f1] || touched[f0] || touched[f1] {
            continue;
        }
        if (keep_mats && mesh.tri_mat[f0] != mesh.tri_mat[f1])
            || (keep_parts && mesh.tri_part[f0] != mesh.tri_part[f1])
        {
            continue;
        }

        let t0 = mesh.tris[f0];
        let t1 = mesh.tris[f1];
        let find_opp = |t: [usize; 3]| -> Option<(usize, usize, usize, usize, usize, usize)> {
            for k in 0..3 {
                let k1 = (k + 1) % 3;
                let k2 = (k + 2) % 3;
                if edge_key(t[k], t[k1]) == (u, v) {
                    return Some((t[k], t[k1], t[k2], k, k1, k2));
                }
            }
            None
        };
        let Some((a0, b0, c0, ka0, kb0, kc0)) = find_opp(t0) else {
            continue;
        };
        let Some((a1, b1, c1, ka1, kb1, kc1)) = find_opp(t1) else {
            continue;
        };
        if !(a0 == b1 && b0 == a1) || c0 == c1 {
            continue;
        }
        let diag = edge_key(c0, c1);
        if edge_faces.contains_key(&diag) || added_edges.contains(&diag) {
            continue;
        }
        if keep_uvs {
            if uv_dist_sq(mesh.uvs[f0][ka0], mesh.uvs[f1][kb1]) > 1e-8
                || uv_dist_sq(mesh.uvs[f0][kb0], mesh.uvs[f1][ka1]) > 1e-8
            {
                continue;
            }
        }

        let dev_before =
            (deg[a0] - 6).abs() + (deg[b0] - 6).abs() + (deg[c0] - 6).abs() + (deg[c1] - 6).abs();
        let dev_after =
            (deg[a0] - 7).abs() + (deg[b0] - 7).abs() + (deg[c0] - 5).abs() + (deg[c1] - 5).abs();
        if dev_after >= dev_before {
            continue;
        }

        let old_n0 = (mesh.verts[b0] - mesh.verts[a0]).cross(mesh.verts[c0] - mesh.verts[a0]);
        let old_n1 = (mesh.verts[a0] - mesh.verts[b0]).cross(mesh.verts[c1] - mesh.verts[b0]);
        if old_n0.norm().dot(old_n1.norm()) < CREASE_COS {
            continue;
        }
        let new_n0 = (mesh.verts[c1] - mesh.verts[a0]).cross(mesh.verts[c0] - mesh.verts[a0]);
        let new_n1 = (mesh.verts[c0] - mesh.verts[b0]).cross(mesh.verts[c1] - mesh.verts[b0]);
        if new_n0.len_sq() < 1e-16 || new_n1.len_sq() < 1e-16 {
            continue;
        }
        let avg_old = (old_n0.norm() + old_n1.norm()).norm();
        if new_n0.norm().dot(avg_old) < 0.35 || new_n1.norm().dot(avg_old) < 0.35 {
            continue;
        }

        mesh.tris[f0] = [a0, c1, c0];
        mesh.tris[f1] = [b0, c0, c1];
        added_edges.insert(diag);
        if keep_uvs {
            let u_a = mesh.uvs[f0][ka0];
            let u_b = mesh.uvs[f0][kb0];
            let u_c0 = mesh.uvs[f0][kc0];
            let u_c1 = mesh.uvs[f1][kc1];
            mesh.uvs[f0] = [u_a, u_c1, u_c0];
            mesh.uvs[f1] = [u_b, u_c0, u_c1];
        }
        deg[a0] -= 1;
        deg[b0] -= 1;
        deg[c0] += 1;
        deg[c1] += 1;
        touched[f0] = true;
        touched[f1] = true;
    }
}

fn local_smooth_and_project(
    mesh: &mut Mesh,
    f_in_u: &[bool],
    v_locked: &[bool],
    v_is_seam: &[bool],
    v_untangle: &[bool],
    ref_bvh: Option<&TriBvh>,
    lambda: f64,
) {
    if lambda <= 1e-6 {
        return;
    }
    let n_v = mesh.verts.len();
    let mut nbrs: Vec<Vec<usize>> = vec![Vec::new(); n_v];
    let mut v_tris: Vec<Vec<usize>> = vec![Vec::new(); n_v];
    let mut v_norms = vec![Vec3::ZERO; n_v];
    let mut v_in_band = vec![false; n_v];
    let mut edge_faces: HashMap<(usize, usize), Vec<Vec3>> =
        HashMap::with_capacity(mesh.tris.len());

    for (fi, &t) in mesh.tris.iter().enumerate() {
        if !f_in_u[fi] {
            continue;
        }
        let n = (mesh.verts[t[1]] - mesh.verts[t[0]]).cross(mesh.verts[t[2]] - mesh.verts[t[0]]);
        let n_unit = n.norm();
        let touches_seam = v_is_seam[t[0]] || v_is_seam[t[1]] || v_is_seam[t[2]];
        for &vi in &t {
            v_norms[vi] = v_norms[vi] + n;
            v_tris[vi].push(fi);
            if touches_seam && !v_locked[vi] {
                v_in_band[vi] = true;
            }
        }
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            nbrs[a].push(b);
            nbrs[b].push(a);
            edge_faces.entry(edge_key(a, b)).or_default().push(n_unit);
        }
    }

    let mut is_boundary = vec![false; n_v];
    let mut crease_nbrs: Vec<Vec<usize>> = vec![Vec::new(); n_v];
    for (&(a, b), ns) in &edge_faces {
        if ns.len() == 1 {
            is_boundary[a] = true;
            is_boundary[b] = true;
        } else if ns.len() == 2 && ns[0].dot(ns[1]) < CREASE_COS {
            crease_nbrs[a].push(b);
            crease_nbrs[b].push(a);
        }
    }

    let mut next_verts = mesh.verts.clone();
    for vi in 0..n_v {
        if v_locked[vi] || nbrs[vi].is_empty() || is_boundary[vi] {
            continue;
        }
        let eff_lambda = if v_in_band[vi] { lambda * 0.5 } else { lambda };

        let c_cnt = crease_nbrs[vi].len();
        if !v_untangle[vi] && (c_cnt >= 3 || c_cnt == 1) {
            continue;
        }

        let cand = if !v_untangle[vi] && c_cnt == 2 {
            let p0 = mesh.verts[crease_nbrs[vi][0]];
            let p1 = mesh.verts[crease_nbrs[vi][1]];
            let mid = (p0 + p1) * 0.5;
            let tangent = (p1 - p0).norm();
            if tangent.len_sq() > 1e-12 {
                let disp = mid - mesh.verts[vi];
                let slide = tangent * disp.dot(tangent);
                let raw = mesh.verts[vi] + slide * (eff_lambda * 0.5);
                if let Some(bvh) = ref_bvh {
                    bvh.closest_point(raw).map(|(p, _, _, _)| p).unwrap_or(raw)
                } else {
                    raw
                }
            } else {
                continue;
            }
        } else {
            nbrs[vi].sort_unstable();
            nbrs[vi].dedup();
            let mut avg = Vec3::ZERO;
            for &nb in &nbrs[vi] {
                avg = avg + mesh.verts[nb];
            }
            avg = avg * (1.0 / nbrs[vi].len() as f64);
            let disp = avg - mesh.verts[vi];

            if v_untangle[vi] {
                mesh.verts[vi] + disp * eff_lambda
            } else {
                let n = if v_norms[vi].len_sq() > 1e-18 {
                    v_norms[vi].norm()
                } else {
                    Vec3::ZERO
                };
                let tang = disp - n * disp.dot(n);
                let raw = mesh.verts[vi] + tang * eff_lambda;
                if let Some(bvh) = ref_bvh {
                    bvh.closest_point(raw).map(|(p, _, _, _)| p).unwrap_or(raw)
                } else {
                    raw
                }
            }
        };

        let mut reject = false;
        for &fi in &v_tris[vi] {
            let t = mesh.tris[fi];
            let old_n =
                (mesh.verts[t[1]] - mesh.verts[t[0]]).cross(mesh.verts[t[2]] - mesh.verts[t[0]]);
            let p0 = if t[0] == vi { cand } else { mesh.verts[t[0]] };
            let p1 = if t[1] == vi { cand } else { mesh.verts[t[1]] };
            let p2 = if t[2] == vi { cand } else { mesh.verts[t[2]] };
            let new_n = (p1 - p0).cross(p2 - p0);
            let n2 = new_n.len_sq();
            if n2 < 1e-20 {
                reject = true;
                break;
            }
            if !v_untangle[vi] {
                let o2 = old_n.len_sq();
                if o2 > 1e-20 && old_n.dot(new_n) <= 0.1 * (o2 * n2).sqrt() {
                    reject = true;
                    break;
                }
            }
        }
        if reject {
            continue;
        }
        next_verts[vi] = cand;
    }
    mesh.verts = next_verts;
}
