
use crate::math::{Vec2, Vec3};
use crate::mesh::Mesh;
use std::collections::HashMap;
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy)]
pub struct SubdivOptions {
    pub levels: usize,
    pub compensate: bool,
    pub crease_angle_deg: Option<f64>,
    pub wpi_iters: usize,
}

impl Default for SubdivOptions {
    fn default() -> Self {
        Self {
            levels: 1,
            compensate: true,
            crease_angle_deg: None,
            wpi_iters: 12,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SubdivReport {
    pub levels: usize,
    pub compensated: bool,
    pub source_tris: usize,
    pub output_tris: usize,
    pub volume_before: f64,
    pub volume_after: f64,
    pub limit_residual: f64,
    pub mean_orig_disp: f64,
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
fn loop_beta(n: usize) -> f64 {
    if n <= 3 {
        3.0 / 16.0
    } else {
        let nf = n as f64;
        let t = 0.375 + 0.25 * (2.0 * PI / nf).cos();
        (0.625 - t * t) / nf
    }
}

#[inline]
fn loop_limit_chi(n: usize) -> f64 {
    if n < 2 {
        return 0.0;
    }
    let b = loop_beta(n);
    1.0 / (3.0 / (8.0 * b) + n as f64)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VertKind {
    SmoothInterior,
    SmoothCrease(usize, usize),
    Corner,
}

struct SubdivTopo {
    nbrs: Vec<Vec<usize>>,
    vert_kind: Vec<VertKind>,
    edges: HashMap<(usize, usize), (bool, Vec<usize>)>,
}

fn analyze_topology(mesh: &Mesh, crease_cos: Option<f64>) -> SubdivTopo {
    let n_v = mesh.verts.len();
    let mut edge_faces: HashMap<(usize, usize), Vec<(usize, Vec3, usize)>> =
        HashMap::with_capacity(mesh.tris.len() * 2);

    for (fi, &t) in mesh.tris.iter().enumerate() {
        let n = (mesh.verts[t[1]] - mesh.verts[t[0]])
            .cross(mesh.verts[t[2]] - mesh.verts[t[0]])
            .norm();
        for (a, b, opp) in [(t[0], t[1], t[2]), (t[1], t[2], t[0]), (t[2], t[0], t[1])] {
            if a == b {
                continue;
            }
            edge_faces
                .entry(edge_key(a, b))
                .or_default()
                .push((fi, n, opp));
        }
    }

    let mut nbrs: Vec<Vec<usize>> = vec![Vec::new(); n_v];
    let mut crease_nbrs: Vec<Vec<usize>> = vec![Vec::new(); n_v];
    let mut non_manifold_v = vec![false; n_v];
    let mut edges: HashMap<(usize, usize), (bool, Vec<usize>)> =
        HashMap::with_capacity(edge_faces.len());

    for (&(u, v), inc) in &edge_faces {
        nbrs[u].push(v);
        nbrs[v].push(u);
        let is_nm = inc.len() > 2;
        if is_nm {
            non_manifold_v[u] = true;
            non_manifold_v[v] = true;
        }
        let is_boundary = inc.len() == 1;
        let is_sharp = if let Some(ccos) = crease_cos {
            inc.len() == 2 && inc[0].1.dot(inc[1].1) < ccos
        } else {
            false
        };
        let is_crease = is_boundary || is_sharp || is_nm;
        if is_crease {
            crease_nbrs[u].push(v);
            crease_nbrs[v].push(u);
        }
        let opps: Vec<usize> = inc.iter().map(|&(_, _, opp)| opp).collect();
        edges.insert((u, v), (is_crease, opps));
    }

    let mut vert_kind = vec![VertKind::SmoothInterior; n_v];
    for vi in 0..n_v {
        if non_manifold_v[vi] || nbrs[vi].len() < 2 {
            vert_kind[vi] = VertKind::Corner;
        } else {
            match crease_nbrs[vi].len() {
                0 => vert_kind[vi] = VertKind::SmoothInterior,
                2 => vert_kind[vi] = VertKind::SmoothCrease(crease_nbrs[vi][0], crease_nbrs[vi][1]),
                _ => vert_kind[vi] = VertKind::Corner,
            }
        }
    }

    SubdivTopo {
        nbrs,
        vert_kind,
        edges,
    }
}

#[inline]
fn eval_limit_pos(p: &[Vec3], topo: &SubdivTopo, vi: usize) -> Vec3 {
    match topo.vert_kind[vi] {
        VertKind::Corner => p[vi],
        VertKind::SmoothCrease(a, b) => p[vi] * (2.0 / 3.0) + (p[a] + p[b]) * (1.0 / 6.0),
        VertKind::SmoothInterior => {
            let ns = &topo.nbrs[vi];
            let n = ns.len();
            if n < 3 {
                return p[vi];
            }
            let chi = loop_limit_chi(n);
            let mut sum = Vec3::ZERO;
            for &nb in ns {
                sum = sum + p[nb];
            }
            p[vi] * (1.0 - n as f64 * chi) + sum * chi
        }
    }
}

fn solve_compensated_control_points(
    orig: &[Vec3],
    topo: &SubdivTopo,
    iters: usize,
) -> (Vec<Vec3>, f64) {
    let n_v = orig.len();
    let mut ctrl = orig.to_vec();

    let mut max_disp = vec![0.0_f64; n_v];
    for vi in 0..n_v {
        let ns = &topo.nbrs[vi];
        if ns.is_empty() {
            continue;
        }
        let avg_l: f64 = ns
            .iter()
            .map(|&nb| (orig[nb] - orig[vi]).len())
            .sum::<f64>()
            / ns.len() as f64;
        max_disp[vi] = (avg_l * 2.5).max(1e-6);
    }

    let omega = 1.15;
    let iters = iters.clamp(1, 32);
    for _ in 0..iters {
        for vi in 0..n_v {
            if matches!(topo.vert_kind[vi], VertKind::Corner) {
                continue;
            }
            let lim = eval_limit_pos(&ctrl, topo, vi);
            let delta = orig[vi] - lim;
            let cand = ctrl[vi] + delta * omega;
            let disp = cand - orig[vi];
            let d_len = disp.len();
            let cap = max_disp[vi];
            ctrl[vi] = if d_len > cap {
                orig[vi] + disp * (cap / d_len)
            } else {
                cand
            };
        }
    }

    let mut max_res = 0.0_f64;
    for vi in 0..n_v {
        let res = (orig[vi] - eval_limit_pos(&ctrl, topo, vi)).len();
        if res > max_res {
            max_res = res;
        }
    }
    (ctrl, max_res)
}

fn loop_subdivide_once(mesh: &mut Mesh, crease_cos: Option<f64>) {
    let topo = analyze_topology(mesh, crease_cos);
    let old_v_cnt = mesh.verts.len();
    let keep_uvs = mesh.has_uvs();
    let keep_colors = mesh.has_colors();
    let keep_mats = mesh.has_materials();
    let keep_parts = mesh.has_parts();

    let mut new_verts: Vec<Vec3> = Vec::with_capacity(old_v_cnt + topo.edges.len());
    for vi in 0..old_v_cnt {
        let p = match topo.vert_kind[vi] {
            VertKind::Corner => mesh.verts[vi],
            VertKind::SmoothCrease(a, b) => {
                mesh.verts[vi] * 0.75 + (mesh.verts[a] + mesh.verts[b]) * 0.125
            }
            VertKind::SmoothInterior => {
                let ns = &topo.nbrs[vi];
                let n = ns.len();
                if n < 3 {
                    mesh.verts[vi]
                } else {
                    let beta = loop_beta(n);
                    let mut sum = Vec3::ZERO;
                    for &nb in ns {
                        sum = sum + mesh.verts[nb];
                    }
                    mesh.verts[vi] * (1.0 - n as f64 * beta) + sum * beta
                }
            }
        };
        new_verts.push(p);
    }

    let mut new_colors = if keep_colors {
        let mut c = Vec::with_capacity(old_v_cnt + topo.edges.len());
        c.extend_from_slice(&mesh.colors);
        c
    } else {
        Vec::new()
    };

    let mut edge_mid: HashMap<(usize, usize), usize> = HashMap::with_capacity(topo.edges.len());
    for &t in &mesh.tris {
        if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
            continue;
        }
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let ek = edge_key(a, b);
            if edge_mid.contains_key(&ek) {
                continue;
            }
            let (u, v) = ek;
            let (is_crease, opps) = &topo.edges[&ek];
            let mid_idx = new_verts.len();
            let pos = if !is_crease && opps.len() == 2 {
                (mesh.verts[u] + mesh.verts[v]) * 0.375
                    + (mesh.verts[opps[0]] + mesh.verts[opps[1]]) * 0.125
            } else {
                (mesh.verts[u] + mesh.verts[v]) * 0.5
            };
            new_verts.push(pos);
            if keep_colors {
                let cu = mesh.colors[u];
                let cv = mesh.colors[v];
                new_colors.push([
                    0.5 * (cu[0] + cv[0]),
                    0.5 * (cu[1] + cv[1]),
                    0.5 * (cu[2] + cv[2]),
                    0.5 * (cu[3] + cv[3]),
                ]);
            }
            edge_mid.insert(ek, mid_idx);
        }
    }

    let old_f_cnt = mesh.tris.len();
    let mut new_tris: Vec<[usize; 3]> = Vec::with_capacity(old_f_cnt * 4);
    let mut new_uvs: Vec<[Vec2; 3]> = if keep_uvs {
        Vec::with_capacity(old_f_cnt * 4)
    } else {
        Vec::new()
    };
    let mut new_mats: Vec<u16> = if keep_mats {
        Vec::with_capacity(old_f_cnt * 4)
    } else {
        Vec::new()
    };
    let mut new_parts: Vec<u16> = if keep_parts {
        Vec::with_capacity(old_f_cnt * 4)
    } else {
        Vec::new()
    };

    for (fi, &t) in mesh.tris.iter().enumerate() {
        let [a, b, c] = t;
        if a == b || b == c || c == a {
            continue;
        }
        let mab = edge_mid[&edge_key(a, b)];
        let mbc = edge_mid[&edge_key(b, c)];
        let mca = edge_mid[&edge_key(c, a)];

        new_tris.push([a, mab, mca]);
        new_tris.push([mab, b, mbc]);
        new_tris.push([mca, mbc, c]);
        new_tris.push([mab, mbc, mca]);

        if keep_uvs {
            let [ua, ub, uc] = mesh.uvs[fi];
            let uab = Vec2::new(0.5 * (ua.x + ub.x), 0.5 * (ua.y + ub.y));
            let ubc = Vec2::new(0.5 * (ub.x + uc.x), 0.5 * (ub.y + uc.y));
            let uca = Vec2::new(0.5 * (uc.x + ua.x), 0.5 * (uc.y + ua.y));
            new_uvs.push([ua, uab, uca]);
            new_uvs.push([uab, ub, ubc]);
            new_uvs.push([uca, ubc, uc]);
            new_uvs.push([uab, ubc, uca]);
        }
        if keep_mats {
            let mi = mesh.tri_mat[fi];
            new_mats.extend_from_slice(&[mi, mi, mi, mi]);
        }
        if keep_parts {
            let pi = mesh.tri_part[fi];
            new_parts.extend_from_slice(&[pi, pi, pi, pi]);
        }
    }

    mesh.verts = new_verts;
    mesh.tris = new_tris;
    if keep_uvs {
        mesh.uvs = new_uvs;
    }
    if keep_colors {
        mesh.colors = new_colors;
    }
    if keep_mats {
        mesh.tri_mat = new_mats;
    }
    if keep_parts {
        mesh.tri_part = new_parts;
    }
}

pub fn subdivide_loop(mesh: &mut Mesh, opts: SubdivOptions) -> SubdivReport {
    let source_tris = mesh.tris.len();
    let volume_before = mesh.signed_volume().abs();
    if source_tris < 2 || opts.levels == 0 {
        return SubdivReport {
            levels: 0,
            compensated: opts.compensate,
            source_tris,
            output_tris: source_tris,
            volume_before,
            volume_after: volume_before,
            limit_residual: 0.0,
            mean_orig_disp: 0.0,
        };
    }

    let orig_verts = mesh.verts.clone();
    let orig_v_cnt = orig_verts.len();
    let crease_cos = opts
        .crease_angle_deg
        .map(|deg| deg.clamp(1.0, 179.0).to_radians().cos());

    let limit_residual = if opts.compensate {
        let topo = analyze_topology(mesh, crease_cos);
        let (ctrl, res) = solve_compensated_control_points(&orig_verts, &topo, opts.wpi_iters);
        mesh.verts = ctrl;
        res
    } else {
        0.0
    };

    let mut done_levels = 0usize;
    let max_levels = opts.levels.clamp(1, 4);
    for _ in 0..max_levels {
        if mesh.tris.len().saturating_mul(4) > 2_000_000 {
            break;
        }
        loop_subdivide_once(mesh, crease_cos);
        done_levels += 1;
    }

    let volume_after = mesh.signed_volume().abs();
    let mean_orig_disp = if orig_v_cnt > 0 && mesh.verts.len() >= orig_v_cnt {
        (0..orig_v_cnt)
            .map(|i| (mesh.verts[i] - orig_verts[i]).len())
            .sum::<f64>()
            / orig_v_cnt as f64
    } else {
        0.0
    };

    SubdivReport {
        levels: done_levels,
        compensated: opts.compensate,
        source_tris,
        output_tris: mesh.tris.len(),
        volume_before,
        volume_after,
        limit_residual,
        mean_orig_disp,
    }
}
