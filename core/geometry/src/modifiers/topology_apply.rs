//! Topology/surface modifiers (triangulate, edge split, shrinkwrap, multires, wireframe, decimate).
use crate::core::math::Vec3;
use crate::core::ops::{subsurf_catmull_clark_creased, triangulate_faces};
use crate::core::selector::FaceSelector;
use crate::core::PolyMesh;

use super::helpers::{closest_point_on_triangle, local_vertex_normals};
use super::types::{MultiresLayer, ShrinkwrapCullFace, ShrinkwrapMethod, ShrinkwrapSnapMode};

/// Blender Triangulate modifier defaults: Beauty quad criterion + ngon
/// ear-clip via the shared `triangulate_faces` kernel (parity K9).
pub(crate) fn apply_triangulate(mesh: &PolyMesh, op_id: u32) -> PolyMesh {
    triangulate_faces(mesh, &FaceSelector::All, op_id).unwrap_or_else(|_| mesh.clone())
}

pub(crate) fn apply_edge_split(mesh: &PolyMesh, split_angle_deg: f64, op_id: u32) -> PolyMesh {
    // Audit A24: the EdgeSplit modifier delegates to the kernel
    // split_edges_by_angle (single owner for corner-space splitting,
    // including per-vertex layer remapping).
    crate::core::model::ops::split_edges_by_angle(mesh, split_angle_deg, op_id)
        .unwrap_or_else(|_| mesh.clone())
}

/// Resolved shrinkwrap parameters (kernel parity K14 + `C27` controls).
#[derive(Debug, Clone)]
pub(crate) struct ShrinkwrapOptions<'a> {
    pub method: ShrinkwrapMethod,
    pub snap_mode: ShrinkwrapSnapMode,
    pub project_axis: Option<Vec3>,
    pub project_limit: f64,
    pub allow_positive: bool,
    pub allow_negative: bool,
    pub aux_target: Option<&'a PolyMesh>,
    pub cull_face: ShrinkwrapCullFace,
    pub subsurf_levels: u8,
    pub vertex_weights: Option<&'a [f64]>,
}

impl Default for ShrinkwrapOptions<'_> {
    fn default() -> Self {
        Self {
            method: ShrinkwrapMethod::NearestSurface,
            snap_mode: ShrinkwrapSnapMode::OnSurface,
            project_axis: None,
            project_limit: 0.0,
            allow_positive: true,
            allow_negative: false,
            aux_target: None,
            cull_face: ShrinkwrapCullFace::Off,
            subsurf_levels: 0,
            vertex_weights: None,
        }
    }
}

fn shrinkwrap_vertex_normals(mesh: &PolyMesh) -> Vec<Vec3> {
    let mut acc = vec![Vec3::ZERO; mesh.verts.len()];
    for (fi, face) in mesh.faces.iter().enumerate() {
        let fnrm = mesh.face_normal(fi);
        if fnrm.len_sq() < 1e-24 {
            continue;
        }
        let k = face.verts.len();
        for ci in 0..k {
            let vi = face.verts[ci];
            if vi >= acc.len() {
                continue;
            }
            let p = mesh.verts[vi];
            let e1 = (mesh.verts[face.verts[(ci + k - 1) % k]] - p).normalized();
            let e2 = (mesh.verts[face.verts[(ci + 1) % k]] - p).normalized();
            if e1.len_sq() < 1e-24 || e2.len_sq() < 1e-24 {
                continue;
            }
            let ang = e1.dot(e2).clamp(-1.0, 1.0).acos().max(f32::EPSILON as f64);
            acc[vi] += fnrm * ang;
        }
    }
    acc.iter().map(|n| n.normalized()).collect()
}

struct ShrinkHit {
    point: Vec3,
    face_normal: Vec3,
    smooth_normal: Vec3,
}

fn shrinkwrap_barycentric(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> [f64; 3] {
    let (v0, v1, v2) = (b - a, c - a, p - a);
    let (d00, d01, d11) = (v0.dot(v0), v0.dot(v1), v1.dot(v1));
    let (d20, d21) = (v2.dot(v0), v2.dot(v1));
    let denom = d00 * d11 - d01 * d01;
    if denom.abs() < 1e-24 {
        return [1.0, 0.0, 0.0];
    }
    let v = (d11 * d20 - d01 * d21) / denom;
    let w = (d00 * d21 - d01 * d20) / denom;
    [1.0 - v - w, v, w]
}

/// Newton iteration for the closest point on a flat triangle (Blender
/// shrinkwrap `target_project` / `BLI_newton3d_solve` analogue, K14):
/// minimizes `|S(u,v) - p|^2` over barycentric `(u, v)` with the analytic
/// constant Hessian, clamping each iterate back into the triangle; once a
/// clamp activates, the solve finishes with 1D Newton steps along that
/// edge. Returns `(point, barycentric [wa, wb, wc])`.
fn shrinkwrap_newton_closest(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f64; 3]) {
    let e1 = b - a;
    let e2 = c - a;
    let d00 = e1.dot(e1);
    let d01 = e1.dot(e2);
    let d11 = e2.dot(e2);
    let det = d00 * d11 - d01 * d01;
    if det.abs() < 1e-24 || !det.is_finite() {
        return (a, [1.0, 0.0, 0.0]);
    }
    let edge_finish = |u: f64, v: f64| -> (Vec3, [f64; 3]) {
        // Active constraint from the violated region of (u, v).
        if u < 0.0 && v < 0.0 {
            return (a, [1.0, 0.0, 0.0]);
        }
        let (p0, p1, bary_of) = if u < 0.0 {
            (a, c, 0u8)
        } else if v < 0.0 {
            (a, b, 1u8)
        } else {
            (b, c, 2u8)
        };
        let d = p1 - p0;
        let dd = d.dot(d);
        let mut t = if dd > 1e-24 { (p - p0).dot(d) / dd } else { 0.0 };
        t = t.clamp(0.0, 1.0);
        let pt = p0 + d * t;
        let bary = match bary_of {
            0 => [1.0 - t, 0.0, t],
            1 => [1.0 - t, t, 0.0],
            _ => [0.0, 1.0 - t, t],
        };
        (pt, bary)
    };
    let mut uv = (1.0 / 3.0f64, 1.0 / 3.0f64);
    for _ in 0..32 {
        let s = a + e1 * uv.0 + e2 * uv.1;
        let r = s - p;
        let g = (2.0 * e1.dot(r), 2.0 * e2.dot(r));
        if g.0.abs() < 1e-13 && g.1.abs() < 1e-13 {
            break;
        }
        // H = 2*[[d00, d01], [d01, d11]]; step = H^-1 g.
        let step_u = (d11 * g.0 - d01 * g.1) / (2.0 * det);
        let step_v = (-d01 * g.0 + d00 * g.1) / (2.0 * det);
        uv.0 -= step_u;
        uv.1 -= step_v;
        if uv.0 < 0.0 || uv.1 < 0.0 || uv.0 + uv.1 > 1.0 {
            return edge_finish(uv.0, uv.1);
        }
        if step_u.abs() < 1e-13 && step_v.abs() < 1e-13 {
            break;
        }
    }
    let pt = a + e1 * uv.0 + e2 * uv.1;
    (pt, [1.0 - uv.0 - uv.1, uv.0, uv.1])
}

/// True 3x3 smooth-normal Newton solver for Blender `TargetProject`
/// (`shrinkwrap.cc:649-818` `BLI_newton3d_solve(target_project_tri_deviation)`, K14):
/// solves `F(u, v, d) = P(u, v) + d * n_interp(u, v) - p = 0`, where
/// `P(u, v) = (1-u-v)*a + u*b + v*c` and
/// `n_interp(u, v) = (1-u-v)*na + u*nb + v*nc` (unnormalized inside the Newton
/// loop, with `target_project_tri_correct` step-clamping & boundary-sliding).
/// Returns `Some((surface_point, bary, smooth_normal))` when the iterate converges
/// inside the triangle.
fn shrinkwrap_target_project_smooth_newton(
    p: Vec3,
    a: Vec3,
    b: Vec3,
    c: Vec3,
    na: Vec3,
    nb: Vec3,
    nc: Vec3,
) -> Option<(Vec3, [f64; 3], Vec3)> {
    let e1 = b - a;
    let e2 = c - a;
    let dn1 = nb - na;
    let dn2 = nc - na;
    // Start from planar closest point barycentrics.
    let (cp0, b0) = shrinkwrap_newton_closest(p, a, b, c);
    let mut x = [
        b0[1].max(0.0),
        b0[2].max(0.0),
        0.0f64,
    ];
    let clamp_tri = |x: &mut [f64; 3]| {
        x[0] = x[0].max(0.0);
        x[1] = x[1].max(0.0);
        if x[0] + x[1] > 1.0 {
            let s = x[0] + x[1];
            x[0] /= s;
            x[1] = 1.0 - x[0];
        }
    };
    clamp_tri(&mut x);

    let n0_interp = na * (1.0 - x[0] - x[1]) + nb * x[0] + nc * x[1];
    if n0_interp.len_sq() < 1e-24 {
        return None;
    }
    let dist = (p - cp0).len();
    x[2] = if (p - cp0).dot(n0_interp) < 0.0 { -dist } else { dist };

    let manhattan = |v: Vec3| v.x.abs() + v.y.abs() + v.z.abs();
    let eps = (dist + manhattan(a) + manhattan(b) + manhattan(c)) * 1.0e-6;
    let eps_sq = eps * eps;

    // Step-correction mirroring Blender `target_project_tri_correct` (shrinkwrap.cc:686-757).
    let correct_step = |x: &[f64; 3], step: &mut [f64; 3], x_next: &mut [f64; 3]| -> bool {
        const BOUND_EPS: f64 = 1e-5;
        const DIR_EPS: f64 = 0.5;
        let mut fixed = false;
        let mut locked = false;

        let sum = x[0] + x[1];
        let sstep = -(step[0] + step[1]);
        if sum + sstep > 1.0 {
            let ldist = 1.0 - sum;
            if ldist < BOUND_EPS * std::f64::consts::SQRT_2 {
                let step_len = (step[0] * step[0] + step[1] * step[1]).sqrt();
                if step_len > BOUND_EPS && sstep > step_len * DIR_EPS * std::f64::consts::SQRT_2 {
                    return false;
                }
                let corr = (sum + sstep - 1.0) * 0.5;
                step[0] += corr;
                step[1] += corr;
                fixed = true;
                locked = true;
            } else {
                let scale = ldist / sstep;
                step[0] *= scale;
                step[1] *= scale;
                step[2] *= scale;
                fixed = true;
            }
        }

        for i in 0..2 {
            if step[i] > x[i] {
                if x[i] < BOUND_EPS {
                    let step_len = (step[0] * step[0] + step[1] * step[1]).sqrt();
                    if step_len > BOUND_EPS && (locked || step[i] > step_len * DIR_EPS) {
                        return false;
                    }
                    step[i] = x[i];
                    fixed = true;
                } else {
                    let scale = x[i] / step[i];
                    step[0] *= scale;
                    step[1] *= scale;
                    step[2] *= scale;
                    fixed = true;
                }
            }
        }

        if fixed {
            x_next[0] = x[0] - step[0];
            x_next[1] = x[1] - step[1];
            x_next[2] = x[2] - step[2];
            clamp_tri(x_next);
        }
        true
    };

    for _ in 0..20 {
        let s = a + e1 * x[0] + e2 * x[1];
        let nr = na + dn1 * x[0] + dn2 * x[1];
        let f = s + nr * x[2] - p;
        if f.len_sq() <= eps_sq {
            break;
        }
        let c0 = e1 + dn1 * x[2];
        let c1 = e2 + dn2 * x[2];
        let c2 = nr;
        let det = c0.dot(c1.cross(c2));
        if det.abs() < 1e-18 || !det.is_finite() {
            return None;
        }
        // Solve J * step = f (so x_next = x - step).
        let mut step = [
            f.dot(c1.cross(c2)) / det,
            c0.dot(f.cross(c2)) / det,
            c0.dot(c1.cross(f)) / det,
        ];
        if !(step[0].is_finite() && step[1].is_finite() && step[2].is_finite()) {
            return None;
        }
        let mut x_next = [x[0] - step[0], x[1] - step[1], x[2] - step[2]];
        if !correct_step(&x, &mut step, &mut x_next) {
            return None;
        }
        let dx_sq = (x_next[0] - x[0]).powi(2) + (x_next[1] - x[1]).powi(2) + (x_next[2] - x[2]).powi(2);
        x = x_next;
        if dx_sq <= eps_sq * 1e-6 {
            break;
        }
    }

    if !(x[0].is_finite() && x[1].is_finite() && x[2].is_finite()) {
        return None;
    }
    clamp_tri(&mut x);
    let s = a + e1 * x[0] + e2 * x[1];
    let nr = na + dn1 * x[0] + dn2 * x[1];
    let nl = nr.len();
    if nl < 1e-12 {
        return None;
    }
    let residual = (s + nr * x[2] - p).len();
    if residual > 1e-5 * (1.0 + (p - s).len()) {
        return None;
    }
    Some((s, [1.0 - x[0] - x[1], x[0], x[1]], nr / nl))
}

struct SwTri {
    tri: [usize; 3],
    a: Vec3,
    b: Vec3,
    c: Vec3,
    fnrm: Vec3,
    bmin: Vec3,
    bmax: Vec3,
    center: Vec3,
}

struct SwBvhNode {
    bmin: Vec3,
    bmax: Vec3,
    left: usize,
    right: usize,
    start: usize,
    count: usize,
}

struct SwBoundaryEdge {
    v0_idx: usize,
    v1_idx: usize,
    v0: Vec3,
    v1: Vec3,
    fnrm: Vec3,
}

/// Lightweight flat binary AABB BVH over target triangles for O(log F)
/// shrinkwrap nearest-surface and ray-projection queries (K14).
struct ShrinkwrapBvh {
    tris: Vec<SwTri>,
    nodes: Vec<SwBvhNode>,
    boundary_edges: Vec<SwBoundaryEdge>,
    boundary_edge_map: std::collections::HashMap<(usize, usize), usize>,
    boundary_vert_dirs: std::collections::HashMap<usize, Vec3>,
}

impl ShrinkwrapBvh {
    fn build(target: &PolyMesh) -> Self {
        let mut tris = Vec::with_capacity(target.faces.len() * 2);
        let mut edge_counts: std::collections::HashMap<(usize, usize), (usize, usize, usize, Vec3)> =
            std::collections::HashMap::new();
        for face in &target.faces {
            let m = face.verts.len();
            if m < 3 {
                continue;
            }
            for i in 1..m - 1 {
                let tri = [face.verts[0], face.verts[i], face.verts[i + 1]];
                let (a, b, c) = (target.verts[tri[0]], target.verts[tri[1]], target.verts[tri[2]]);
                let fnrm = (b - a).cross(c - a).normalized();
                if fnrm.len_sq() < 1e-24 {
                    continue;
                }
                for e in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                    let ek = if e.0 < e.1 { (e.0, e.1) } else { (e.1, e.0) };
                    edge_counts
                        .entry(ek)
                        .and_modify(|entry| entry.0 += 1)
                        .or_insert((1, e.0, e.1, fnrm));
                }
                let bmin = a.min(b).min(c);
                let bmax = a.max(b).max(c);
                let center = (bmin + bmax) * 0.5;
                tris.push(SwTri { tri, a, b, c, fnrm, bmin, bmax, center });
            }
        }
        let boundary_edges: Vec<SwBoundaryEdge> = edge_counts
            .into_values()
            .filter(|(cnt, _, _, _)| *cnt == 1)
            .map(|(_, v0_idx, v1_idx, fnrm)| SwBoundaryEdge {
                v0_idx,
                v1_idx,
                v0: target.verts[v0_idx],
                v1: target.verts[v1_idx],
                fnrm,
            })
            .collect();
        // Coherent average boundary edge tangent per boundary vertex (`shrinkwrap.cc:149-170, 240-267`).
        let mut boundary_vert_dirs: std::collections::HashMap<usize, Vec3> =
            std::collections::HashMap::new();
        let mut boundary_vert_status: std::collections::HashMap<usize, i8> =
            std::collections::HashMap::new();
        for be in &boundary_edges {
            let d = (be.v1 - be.v0).normalized();
            if d.len_sq() < 1e-24 {
                continue;
            }
            for (vi, side) in [(be.v0_idx, 1i8), (be.v1_idx, 2i8)] {
                let st = boundary_vert_status.get(&vi).copied().unwrap_or(0);
                let acc = boundary_vert_dirs.entry(vi).or_insert(Vec3::ZERO);
                let flip = if st >= 0 { st == side } else { acc.dot(d) < 0.0 };
                *acc = if flip { *acc - d } else { *acc + d };
                boundary_vert_status.insert(vi, if st == 0 { side } else { -1 });
            }
        }
        for acc in boundary_vert_dirs.values_mut() {
            *acc = acc.normalized();
        }
        let boundary_edge_map: std::collections::HashMap<(usize, usize), usize> = boundary_edges
            .iter()
            .enumerate()
            .map(|(idx, be)| {
                let ek = if be.v0_idx < be.v1_idx { (be.v0_idx, be.v1_idx) } else { (be.v1_idx, be.v0_idx) };
                (ek, idx)
            })
            .collect();
        let mut nodes = Vec::new();
        if !tris.is_empty() {
            let len = tris.len();
            Self::build_node(&mut tris, &mut nodes, 0, len);
        }
        Self { tris, nodes, boundary_edges, boundary_edge_map, boundary_vert_dirs }
    }

    fn build_node(tris: &mut [SwTri], nodes: &mut Vec<SwBvhNode>, start: usize, count: usize) -> usize {
        let mut bmin = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut bmax = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for t in &tris[start..start + count] {
            bmin = bmin.min(t.bmin);
            bmax = bmax.max(t.bmax);
        }
        let node_idx = nodes.len();
        nodes.push(SwBvhNode { bmin, bmax, left: 0, right: 0, start, count });
        if count <= 8 {
            return node_idx;
        }
        let ext = bmax - bmin;
        let axis = if ext.x >= ext.y && ext.x >= ext.z {
            0
        } else if ext.y >= ext.z {
            1
        } else {
            2
        };
        let slice = &mut tris[start..start + count];
        slice.sort_by(|u, v| match axis {
            0 => u.center.x.total_cmp(&v.center.x),
            1 => u.center.y.total_cmp(&v.center.y),
            _ => u.center.z.total_cmp(&v.center.z),
        });
        let mid = count / 2;
        let left = Self::build_node(tris, nodes, start, mid);
        let right = Self::build_node(tris, nodes, start + mid, count - mid);
        nodes[node_idx].left = left;
        nodes[node_idx].right = right;
        nodes[node_idx].count = 0;
        node_idx
    }

    #[inline]
    fn ray_aabb_hit(origin: Vec3, inv_dir: Vec3, bmin: Vec3, bmax: Vec3, max_t: f64) -> bool {
        let mut tmin = 0.0f64;
        let mut tmax = max_t;
        for (o, id, mn, mx) in [
            (origin.x, inv_dir.x, bmin.x, bmax.x),
            (origin.y, inv_dir.y, bmin.y, bmax.y),
            (origin.z, inv_dir.z, bmin.z, bmax.z),
        ] {
            if !id.is_finite() {
                if o < mn - 1e-12 || o > mx + 1e-12 {
                    return false;
                }
            } else {
                let mut t0 = (mn - 1e-12 - o) * id;
                let mut t1 = (mx + 1e-12 - o) * id;
                if t0 > t1 {
                    std::mem::swap(&mut t0, &mut t1);
                }
                tmin = tmin.max(t0);
                tmax = tmax.min(t1);
                if tmax < tmin {
                    return false;
                }
            }
        }
        tmax >= 0.0
    }

    fn ray_hit(
        &self,
        origin: Vec3,
        dir: Vec3,
        vnormals: &[Vec3],
        cull_face: ShrinkwrapCullFace,
    ) -> Option<(f64, ShrinkHit)> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv_dir = Vec3::new(
            if dir.x.abs() > 1e-18 { 1.0 / dir.x } else { f64::INFINITY },
            if dir.y.abs() > 1e-18 { 1.0 / dir.y } else { f64::INFINITY },
            if dir.z.abs() > 1e-18 { 1.0 / dir.z } else { f64::INFINITY },
        );
        let mut best_t = f64::INFINITY;
        let mut best_hit: Option<ShrinkHit> = None;
        let mut stack = [0usize; 64];
        let mut sp = 1usize;
        stack[0] = 0;
        while sp > 0 {
            sp -= 1;
            let n = &self.nodes[stack[sp]];
            if !Self::ray_aabb_hit(origin, inv_dir, n.bmin, n.bmax, best_t) {
                continue;
            }
            if n.count > 0 {
                for t in &self.tris[n.start..n.start + n.count] {
                    if !Self::ray_aabb_hit(origin, inv_dir, t.bmin, t.bmax, best_t) {
                        continue;
                    }
                    let e1 = t.b - t.a;
                    let e2 = t.c - t.a;
                    let pvec = dir.cross(e2);
                    let det = e1.dot(pvec);
                    if det.abs() < 1e-15 {
                        continue;
                    }
                    let inv = 1.0 / det;
                    let tvec = origin - t.a;
                    let u = tvec.dot(pvec) * inv;
                    if !(0.0..=1.0).contains(&u) {
                        continue;
                    }
                    let qvec = tvec.cross(e1);
                    let v = dir.dot(qvec) * inv;
                    if v < 0.0 || u + v > 1.0 {
                        continue;
                    }
                    let hit_t = e2.dot(qvec) * inv;
                    if hit_t < 0.0 || !hit_t.is_finite() || hit_t >= best_t {
                        continue;
                    }
                    match cull_face {
                        ShrinkwrapCullFace::Off => {}
                        ShrinkwrapCullFace::Front => {
                            if dir.dot(t.fnrm) < 0.0 {
                                continue;
                            }
                        }
                        ShrinkwrapCullFace::Back => {
                            if dir.dot(t.fnrm) > 0.0 {
                                continue;
                            }
                        }
                    }
                    let bary = [1.0 - u - v, u, v];
                    best_t = hit_t;
                    best_hit = Some(ShrinkHit {
                        point: origin + dir * hit_t,
                        face_normal: t.fnrm,
                        smooth_normal: shrinkwrap_smooth_normal(t.tri, bary, vnormals, t.fnrm),
                    });
                }
            } else if sp + 1 < 64 {
                stack[sp] = n.left;
                sp += 1;
                stack[sp] = n.right;
                sp += 1;
            }
        }
        best_hit.map(|h| (best_t, h))
    }

    fn nearest_vert(&self, point: Vec3) -> Option<(f64, Vec3)> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut best_d2 = f64::INFINITY;
        let mut best_p = Vec3::ZERO;
        let mut found = false;
        let mut stack = [0usize; 64];
        let mut sp = 1usize;
        stack[0] = 0;
        while sp > 0 {
            sp -= 1;
            let n = &self.nodes[stack[sp]];
            if Self::aabb_dist_sq(point, n.bmin, n.bmax) > best_d2 {
                continue;
            }
            if n.count > 0 {
                for t in &self.tris[n.start..n.start + n.count] {
                    if Self::aabb_dist_sq(point, t.bmin, t.bmax) > best_d2 {
                        continue;
                    }
                    for vp in [t.a, t.b, t.c] {
                        let d2 = (point - vp).len_sq();
                        if d2 < best_d2 {
                            best_d2 = d2;
                            best_p = vp;
                            found = true;
                        }
                    }
                }
            } else if sp + 1 < 64 {
                let dl = Self::aabb_dist_sq(point, self.nodes[n.left].bmin, self.nodes[n.left].bmax);
                let dr = Self::aabb_dist_sq(point, self.nodes[n.right].bmin, self.nodes[n.right].bmax);
                if dl < dr {
                    stack[sp] = n.right;
                    sp += 1;
                    stack[sp] = n.left;
                    sp += 1;
                } else {
                    stack[sp] = n.left;
                    sp += 1;
                    stack[sp] = n.right;
                    sp += 1;
                }
            }
        }
        found.then_some((best_d2, best_p))
    }

    #[inline]
    fn aabb_dist_sq(p: Vec3, bmin: Vec3, bmax: Vec3) -> f64 {
        let dx = if p.x < bmin.x { bmin.x - p.x } else if p.x > bmax.x { p.x - bmax.x } else { 0.0 };
        let dy = if p.y < bmin.y { bmin.y - p.y } else if p.y > bmax.y { p.y - bmax.y } else { 0.0 };
        let dz = if p.z < bmin.z { bmin.z - p.z } else if p.z > bmax.z { p.z - bmax.z } else { 0.0 };
        dx * dx + dy * dy + dz * dz
    }

    fn nearest_hit(&self, point: Vec3, vnormals: &[Vec3], target_project: bool) -> Option<ShrinkHit> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut best_d2 = f64::INFINITY;
        let mut best_idx: Option<(usize, Vec3)> = None;
        let mut stack = [0usize; 64];
        let mut sp = 1usize;
        stack[0] = 0;
        while sp > 0 {
            sp -= 1;
            let n = &self.nodes[stack[sp]];
            if Self::aabb_dist_sq(point, n.bmin, n.bmax) >= best_d2 {
                continue;
            }
            if n.count > 0 {
                for ti in n.start..n.start + n.count {
                    let t = &self.tris[ti];
                    if Self::aabb_dist_sq(point, t.bmin, t.bmax) >= best_d2 {
                        continue;
                    }
                    let cp = closest_point_on_triangle(point, t.a, t.b, t.c);
                    let d2 = (point - cp).len_sq();
                    if d2 < best_d2 {
                        best_d2 = d2;
                        best_idx = Some((ti, cp));
                    }
                }
            } else {
                let dl = Self::aabb_dist_sq(point, self.nodes[n.left].bmin, self.nodes[n.left].bmax);
                let dr = Self::aabb_dist_sq(point, self.nodes[n.right].bmin, self.nodes[n.right].bmax);
                if dl < dr {
                    if dr < best_d2 && sp < 64 { stack[sp] = n.right; sp += 1; }
                    if dl < best_d2 && sp < 64 { stack[sp] = n.left; sp += 1; }
                } else {
                    if dl < best_d2 && sp < 64 { stack[sp] = n.left; sp += 1; }
                    if dr < best_d2 && sp < 64 { stack[sp] = n.right; sp += 1; }
                }
            }
        }
        let (ti, cp) = best_idx?;
        let t = &self.tris[ti];
        let bary = shrinkwrap_barycentric(cp, t.a, t.b, t.c);
        let mut hit = ShrinkHit {
            point: cp,
            face_normal: t.fnrm,
            smooth_normal: shrinkwrap_smooth_normal(t.tri, bary, vnormals, t.fnrm),
        };
        if target_project {
            let na = vnormals.get(t.tri[0]).copied().unwrap_or(t.fnrm);
            let nb = vnormals.get(t.tri[1]).copied().unwrap_or(t.fnrm);
            let nc = vnormals.get(t.tri[2]).copied().unwrap_or(t.fnrm);
            if let Some((spt, _sbary, snrm)) =
                shrinkwrap_target_project_smooth_newton(point, t.a, t.b, t.c, na, nb, nc)
            {
                hit.point = spt;
                hit.smooth_normal = snrm;
            } else {
                let (npt, nbary) = shrinkwrap_newton_closest(point, t.a, t.b, t.c);
                if (point - npt).len_sq() <= best_d2 + 1e-9 * (1.0 + best_d2) {
                    hit.point = npt;
                    hit.smooth_normal = shrinkwrap_smooth_normal(t.tri, nbary, vnormals, hit.face_normal);
                }
            }
        }
        Some(hit)
    }

    /// Blender `shrinkwrap_calc_target_project_cb_ex`: solves the 3x3 smooth-normal
    /// Newton equation `P(u,v) + d * n_smooth(u,v) = p` across all candidate triangles
    /// in the neighborhood of the closest surface point, picking the minimum-distance
    /// valid interior hit instead of giving up if a single triangle's diagonal edge fails.
    fn target_project_hit(&self, point: Vec3, vnormals: &[Vec3]) -> Option<ShrinkHit> {
        let fallback = self.nearest_hit(point, vnormals, false)?;
        let near_d2 = (point - fallback.point).len_sq();
        // Smooth-normal projection radius can slightly exceed orthogonal nearest-point
        // distance, so search triangles within a generous neighborhood bound.
        let search_r2 = (near_d2.sqrt() * 2.0 + 1e-4).powi(2);
        let mut best_d2 = search_r2;
        let mut best_hit: Option<ShrinkHit> = None;

        let mut stack = [0usize; 64];
        let mut sp = 1usize;
        stack[0] = 0;
        while sp > 0 {
            sp -= 1;
            let n = &self.nodes[stack[sp]];
            if Self::aabb_dist_sq(point, n.bmin, n.bmax) > best_d2 {
                continue;
            }
            if n.count > 0 {
                for ti in n.start..n.start + n.count {
                    let t = &self.tris[ti];
                    if Self::aabb_dist_sq(point, t.bmin, t.bmax) > best_d2 {
                        continue;
                    }
                    let na = vnormals.get(t.tri[0]).copied().unwrap_or(t.fnrm);
                    let nb = vnormals.get(t.tri[1]).copied().unwrap_or(t.fnrm);
                    let nc = vnormals.get(t.tri[2]).copied().unwrap_or(t.fnrm);
                    if let Some((spt, _sbary, snrm)) =
                        shrinkwrap_target_project_smooth_newton(point, t.a, t.b, t.c, na, nb, nc)
                    {
                        let d2 = (point - spt).len_sq();
                        if d2 < best_d2 {
                            best_d2 = d2;
                            best_hit = Some(ShrinkHit {
                                point: spt,
                                face_normal: t.fnrm,
                                smooth_normal: snrm,
                            });
                        }
                    } else if !self.boundary_edge_map.is_empty() {
                        // Blender `shrinkwrap.cc:973-986`: check only this triangle's boundary edges.
                        for &(u, v) in &[(t.tri[0], t.tri[1]), (t.tri[1], t.tri[2]), (t.tri[2], t.tri[0])] {
                            let ek = if u < v { (u, v) } else { (v, u) };
                            if let Some(&be_idx) = self.boundary_edge_map.get(&ek) {
                                if let Some(ehit) =
                                    self.target_project_single_edge(&self.boundary_edges[be_idx], point, vnormals, best_d2)
                                {
                                    let d2 = (point - ehit.point).len_sq();
                                    if d2 < best_d2 {
                                        best_d2 = d2;
                                        best_hit = Some(ehit);
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                let dl = Self::aabb_dist_sq(point, self.nodes[n.left].bmin, self.nodes[n.left].bmax);
                let dr = Self::aabb_dist_sq(point, self.nodes[n.right].bmin, self.nodes[n.right].bmax);
                if dl < dr {
                    if dr <= best_d2 && sp < 64 { stack[sp] = n.right; sp += 1; }
                    if dl <= best_d2 && sp < 64 { stack[sp] = n.left; sp += 1; }
                } else {
                    if dl <= best_d2 && sp < 64 { stack[sp] = n.left; sp += 1; }
                    if dr <= best_d2 && sp < 64 { stack[sp] = n.right; sp += 1; }
                }
            }
        }
        Some(best_hit.unwrap_or(fallback))
    }

    fn target_project_single_edge(
        &self,
        be: &SwBoundaryEdge,
        point: Vec3,
        vnormals: &[Vec3],
        best_d2: f64,
    ) -> Option<ShrinkHit> {
        let dir = be.v1 - be.v0;
        let len = dir.len();
        if len < 1e-12 {
            return None;
        }
        let ed = dir / len;
        let n0 = vnormals.get(be.v0_idx).copied().unwrap_or(be.fnrm);
        let n1 = vnormals.get(be.v1_idx).copied().unwrap_or(be.fnrm);
        let dir0 = self.boundary_vert_dirs.get(&be.v0_idx).copied().unwrap_or(ed);
        let dir1 = self.boundary_vert_dirs.get(&be.v1_idx).copied().unwrap_or(ed);
        let mut d0 = n0.cross(dir0).cross(n0).normalized();
        let mut d1 = n1.cross(dir1).cross(n1).normalized();
        if dir0.dot(dir) < 0.0 {
            d0 = -d0;
        }
        if dir1.dot(dir) < 0.0 {
            d1 = -d1;
        }
        if d0.len_sq() < 1e-12 || d1.len_sq() < 1e-12 {
            return None;
        }
        let d0v0 = d0.dot(be.v0);
        let d0v1 = d0.dot(be.v1);
        let d1v0 = d1.dot(be.v0);
        let d1v1 = d1.dot(be.v1);
        let d0co = d0.dot(point);
        let d1co = d1.dot(point);
        let a = d0v1 - d0v0 + d1v0 - d1v1;
        if a.abs() < 1e-18 {
            return None;
        }
        let b = 2.0 * d0v0 - d0v1 - d0co - d1v0 + d1co;
        let c = d0co - d0v0;
        let det = b * b - 4.0 * a * c;
        if det < 0.0 {
            return None;
        }
        let sdet = det.sqrt();
        let signs = if det > 0.0 { [-1.0, 1.0] } else { [0.0, 0.0] };
        let mut best_d2 = best_d2;
        let mut best_hit: Option<ShrinkHit> = None;
        for s in signs {
            let x = (-b + s * sdet) / (2.0 * a);
            if (-1e-6..=1.0 + 1e-6).contains(&x) {
                let t = x.clamp(0.0, 1.0);
                let hit_co = be.v0 + dir * t;
                let d2 = (point - hit_co).len_sq();
                if d2 < best_d2 {
                    best_d2 = d2;
                    let hit_no = (n0 * (1.0 - t) + n1 * t).normalized();
                    best_hit = Some(ShrinkHit {
                        point: hit_co,
                        face_normal: be.fnrm,
                        smooth_normal: if hit_no.len_sq() > 1e-12 { hit_no } else { be.fnrm },
                    });
                }
            }
        }
        best_hit
    }

    /// Blender `target_project_edge` (`shrinkwrap.cc:845-923`): projects onto
    /// boundary edges as thin cylinders when triangle Newton solves fail.
    #[cfg_attr(not(test), allow(dead_code))]
    fn target_project_edge(
        &self,
        point: Vec3,
        vnormals: &[Vec3],
        mut best_d2: f64,
    ) -> Option<ShrinkHit> {
        let mut best_hit: Option<ShrinkHit> = None;
        for be in &self.boundary_edges {
            if let Some(hit) = self.target_project_single_edge(be, point, vnormals, best_d2) {
                let d2 = (point - hit.point).len_sq();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_hit = Some(hit);
                }
            }
        }
        best_hit
    }
}

fn shrinkwrap_smooth_normal(
    tri: [usize; 3],
    bary: [f64; 3],
    vnormals: &[Vec3],
    face_normal: Vec3,
) -> Vec3 {
    let mut n = Vec3::ZERO;
    for i in 0..3 {
        if let Some(vn) = vnormals.get(tri[i]) {
            n += *vn * bary[i];
        }
    }
    let l = n.len();
    if l > 1e-12 {
        n / l
    } else {
        face_normal
    }
}

/// Blender `shrinkwrap_snap_with_side` (kernel parity K14).
fn shrinkwrap_snap_with_side(
    point: Vec3,
    hit: Vec3,
    hit_no: Vec3,
    goal: f64,
    forcesign_in: f64,
    forcesnap: bool,
) -> Vec3 {
    let delta = point - hit;
    let dist = delta.len();
    if dist < f32::EPSILON as f64 {
        if forcesnap || goal > 0.0 {
            hit + hit_no * (goal * forcesign_in)
        } else {
            hit
        }
    } else {
        let dsign = delta.dot(hit_no).signum();
        let forcesign = if forcesign_in == 0.0 {
            dsign
        } else {
            forcesign_in
        };
        if forcesnap || dsign * dist * forcesign < goal {
            let mut dir = delta * (dsign / dist);
            let dist_epsilon = (goal.abs() + (hit.x.abs() + hit.y.abs() + hit.z.abs())) * 1e-4;
            if dist < dist_epsilon {
                let f = dist / dist_epsilon;
                dir = hit_no * (1.0 - f) + dir * f;
            }
            hit + dir * (goal * forcesign)
        } else {
            point
        }
    }
}

fn shrinkwrap_snap(
    mode: ShrinkwrapSnapMode,
    point: Vec3,
    hit: &ShrinkHit,
    goal: f64,
) -> Vec3 {
    match mode {
        ShrinkwrapSnapMode::OnSurface => {
            if goal != 0.0 {
                shrinkwrap_snap_with_side(point, hit.point, hit.face_normal, goal, 0.0, true)
            } else {
                hit.point
            }
        }
        ShrinkwrapSnapMode::Inside => {
            shrinkwrap_snap_with_side(point, hit.point, hit.face_normal, goal, -1.0, false)
        }
        ShrinkwrapSnapMode::Outside => {
            shrinkwrap_snap_with_side(point, hit.point, hit.face_normal, goal, 1.0, false)
        }
        ShrinkwrapSnapMode::OutsideSurface => {
            if goal != 0.0 {
                shrinkwrap_snap_with_side(point, hit.point, hit.face_normal, goal, 1.0, true)
            } else {
                hit.point
            }
        }
        ShrinkwrapSnapMode::AboveSurface => {
            if goal != 0.0 {
                hit.point + hit.smooth_normal * goal
            } else {
                hit.point
            }
        }
    }
}

/// Shrinkwrap with explicit method/snap-mode options (kernel parity K14).
/// `TargetProject` resolves the nearest target surface normal at each source
/// vertex (closest triangle refined by Newton iteration, K14) and raycasts
/// along +/- that normal (no project_limit: audit C28, the limit is
/// Project-only), falling back to the
/// nearest-surface hit if neither ray hits.
pub(crate) fn apply_shrinkwrap_ex(
    mesh: &PolyMesh,
    target: &PolyMesh,
    offset: f64,
    opts: ShrinkwrapOptions<'_>,
) -> Result<PolyMesh, String> {
    if !offset.is_finite() {
        return Err("[CHECK] Shrinkwrap offset must be finite".into());
    }
    if !opts.project_limit.is_finite() || opts.project_limit < 0.0 {
        return Err("[CHECK] Shrinkwrap project_limit must be finite and >= 0".into());
    }
    let project_axis = match opts.project_axis {
        Some(a) => {
            if !a.is_finite() || a.len_sq() < 1e-24 {
                return Err("[CHECK] Shrinkwrap project_axis must be finite and non-zero".into());
            }
            Some(a.normalized())
        }
        None => None,
    };
    let mut out = mesh.clone();
    if target.faces.is_empty() || mesh.verts.is_empty() {
        return Ok(out);
    }
    // Optional target pre-subdivision (`C27`: Blender Shrinkwrap subsurfLevels).
    let subdiv_target_buf;
    let eff_target = if opts.subsurf_levels > 0 && !target.faces.is_empty() {
        subdiv_target_buf = subsurf_catmull_clark_creased(
            target,
            opts.subsurf_levels.min(4) as usize,
            None,
            0,
        );
        &subdiv_target_buf
    } else {
        target
    };
    let aux_subdiv_buf: Option<PolyMesh> = opts
        .aux_target
        .filter(|t| !t.faces.is_empty() && opts.subsurf_levels > 0)
        .map(|t| subsurf_catmull_clark_creased(t, opts.subsurf_levels.min(4) as usize, None, 0));
    let eff_aux = aux_subdiv_buf
        .as_ref()
        .or_else(|| opts.aux_target.filter(|t| !t.faces.is_empty()));
    let aux_vnormals = eff_aux.map(shrinkwrap_vertex_normals);
    let vnormals = shrinkwrap_vertex_normals(eff_target);
    let bvh = ShrinkwrapBvh::build(eff_target);
    let aux_bvh = eff_aux.map(ShrinkwrapBvh::build);
    let mesh_vnormals = if opts.method == ShrinkwrapMethod::Project && project_axis.is_none() {
        shrinkwrap_vertex_normals(mesh)
    } else {
        Vec::new()
    };
    for (i, v) in out.verts.iter_mut().enumerate() {
        let vg = opts
            .vertex_weights
            .and_then(|vw| vw.get(i).copied())
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        if vg <= 0.0 {
            continue;
        }
        let p = *v;
        let new = match opts.method {
            ShrinkwrapMethod::NearestVertex => {
                let mut best = bvh.nearest_vert(p);
                if let Some(ref abvh) = aux_bvh {
                    if let Some(ah) = abvh.nearest_vert(p) {
                        if best.is_none_or(|(bd, _)| ah.0 < bd) {
                            best = Some(ah);
                        }
                    }
                }
                if best.is_none() {
                    best = eff_target
                        .verts
                        .iter()
                        .map(|&tp| ((p - tp).len_sq(), tp))
                        .min_by(|a, b| a.0.total_cmp(&b.0));
                }
                match best {
                    Some((d2, hitp)) => {
                        if d2 > f32::EPSILON as f64 {
                            let dist = d2.sqrt();
                            let w = (dist - offset) / dist;
                            p + (hitp - p) * w
                        } else {
                            hitp
                        }
                    }
                    None => p,
                }
            }
            ShrinkwrapMethod::Project => {
                let axis = match project_axis {
                    Some(a) => a,
                    None => mesh_vnormals.get(i).copied().unwrap_or(Vec3::Z),
                };
                if axis.len_sq() < 1e-24 {
                    p
                } else {
                    let axis_u = axis.normalized();
                    let mut best: Option<(f64, ShrinkHit)> = None;
                    if opts.allow_positive {
                        best = bvh.ray_hit(p, axis_u, &vnormals, opts.cull_face);
                        if let (Some(abvh), Some(ref avn)) = (&aux_bvh, &aux_vnormals) {
                            if let Some(h) = abvh.ray_hit(p, axis_u, avn, opts.cull_face) {
                                if best.as_ref().is_none_or(|(bd, _)| h.0 < *bd) {
                                    best = Some(h);
                                }
                            }
                        }
                    }
                    if opts.allow_negative {
                        if let Some(h) = bvh.ray_hit(p, axis_u * -1.0, &vnormals, opts.cull_face) {
                            if best.as_ref().is_none_or(|(bd, _)| h.0 < *bd) {
                                best = Some(h);
                            }
                        }
                        if let (Some(abvh), Some(ref avn)) = (&aux_bvh, &aux_vnormals) {
                            if let Some(h) = abvh.ray_hit(p, axis_u * -1.0, avn, opts.cull_face) {
                                if best.as_ref().is_none_or(|(bd, _)| h.0 < *bd) {
                                    best = Some(h);
                                }
                            }
                        }
                    }
                    match best {
                        Some((d, hit))
                            if opts.project_limit == 0.0 || d <= opts.project_limit =>
                        {
                            shrinkwrap_snap(opts.snap_mode, p, &hit, offset)
                        }
                        _ => p,
                    }
                }
            }
            ShrinkwrapMethod::NearestSurface => {
                match bvh.nearest_hit(p, &vnormals, false) {
                    Some(hit) => shrinkwrap_snap(opts.snap_mode, p, &hit, offset),
                    None => p,
                }
            }
            ShrinkwrapMethod::TargetProject => {
                // Audit C28: project_limit applies to Project only
                // (Blender shrinkwrap.cc); TargetProject always snaps.
                match bvh.target_project_hit(p, &vnormals) {
                    Some(hit) => shrinkwrap_snap(opts.snap_mode, p, &hit, offset),
                    None => p,
                }
            }
        };
        *v = p + (new - p) * vg;
    }
    Ok(out)
}

/// Multires with stored displacement layers (parity G35): Catmull-Clark to
/// `levels`, then add the matching layer's displacements × `strength`.
/// A layer whose length mismatches the subdivided vertex count is a
/// `[CHECK]` error (explicit failure for headless/LLM consumers, never silent).
pub(crate) fn apply_multires(
    mesh: &PolyMesh,
    layers: &[MultiresLayer],
    levels: usize,
    strength: f64,
    apply_displacements: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    // Audit REG-N14: level 0 shows the base mesh (Blender level-0
    // semantics, same as the Subsurf stack fix C1).
    let lvl = levels.clamp(0, 3);
    let mut out = subsurf_catmull_clark_creased(mesh, lvl, None, op_id);
    if apply_displacements {
        if let Some(layer) = layers.iter().rev().find(|l| l.level == lvl) {
            if layer.displacements.len() != out.verts.len() {
                return Err(format!(
                    "[CHECK] Multires displacement layer level {lvl} has {} displacements but subdivided mesh has {} verts",
                    layer.displacements.len(),
                    out.verts.len()
                ));
            }
            let s = if strength.is_finite() { strength } else { 0.0 };
            for (v, d) in out.verts.iter_mut().zip(layer.displacements.iter()) {
                *v = *v + *d * s;
            }
        }
    }
    Ok(out)
}

/// Surface follow with a per-evaluation target snapshot (parity G35):
/// each vertex moves toward the closest point on the target surface plus
/// `offset` along that face's normal, blended by `factor` in [0, 1].
pub(crate) fn apply_surface(
    mesh: &PolyMesh,
    target: &PolyMesh,
    offset: f64,
    factor: f64,
) -> PolyMesh {
    let f = if factor.is_finite() {
        factor.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut out = mesh.clone();
    if f <= 0.0 {
        return out;
    }
    let off = if offset.is_finite() { offset } else { 0.0 };
    for v in out.verts.iter_mut() {
        let mut best: Option<(f64, Vec3, Vec3)> = None;
        for face in &target.faces {
            let m = face.verts.len();
            if m < 3 {
                continue;
            }
            let a0 = target.verts[face.verts[0]];
            let n_raw = (target.verts[face.verts[1]] - a0).cross(target.verts[face.verts[2]] - a0);
            let n = if n_raw.len() > 1e-15 {
                n_raw.normalized()
            } else {
                Vec3::Z
            };
            for i in 1..m - 1 {
                let a = target.verts[face.verts[0]];
                let b = target.verts[face.verts[i]];
                let c = target.verts[face.verts[i + 1]];
                let cp = closest_point_on_triangle(*v, a, b, c);
                let d = (*v - cp).len();
                if best.is_none_or(|(bd, _, _)| d < bd) {
                    best = Some((d, cp, n));
                }
            }
        }
        if let Some((_, cp, n)) = best {
            let desired = cp + n * off;
            *v = *v + (desired - *v) * f;
        }
    }
    out
}

/// Per-corner edited normals for NormalEdit modes (parity G35). Unknown
/// modes are a `[CHECK]` error; degenerate directions fall back to the
/// face normal (radial) or +Z (flatten axis).
pub(crate) fn normal_edit_corner_normals(
    mesh: &PolyMesh,
    mode: &str,
    center: [f64; 3],
    axis: [f64; 3],
) -> Result<Vec<Vec3>, String> {
    let mode_lc = mode.trim().to_ascii_lowercase();
    if !matches!(mode_lc.as_str(), "radial" | "flatten" | "face") {
        return Err(format!(
            "[CHECK] NormalEdit unknown mode '{mode}' (expected radial, flatten, or face)"
        ));
    }
    let axis_v = Vec3::new(axis[0], axis[1], axis[2]);
    let flat_dir = if axis_v.len() > 1e-15 {
        axis_v.normalized()
    } else {
        Vec3::Z
    };
    let center_v = Vec3::new(center[0], center[1], center[2]);
    let mut out = Vec::with_capacity(mesh.faces.iter().map(|f| f.verts.len()).sum());
    for face in &mesh.faces {
        let face_normal = if face.verts.len() >= 3 {
            let a = mesh.verts[face.verts[0]];
            let n = (mesh.verts[face.verts[1]] - a).cross(mesh.verts[face.verts[2]] - a);
            if n.len() > 1e-15 {
                n.normalized()
            } else {
                Vec3::Z
            }
        } else {
            Vec3::Z
        };
        for &vi in &face.verts {
            let n = match mode_lc.as_str() {
                "flatten" => flat_dir,
                "face" => face_normal,
                _ => {
                    let d = mesh.verts[vi] - center_v;
                    if d.len() > 1e-15 {
                        d.normalized()
                    } else {
                        face_normal
                    }
                }
            };
            out.push(n);
        }
    }
    Ok(out)
}

pub(crate) fn apply_wireframe(
    mesh: &PolyMesh,
    thickness: f64,
    offset: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !(thickness > 0.0 && thickness.is_finite()) || !offset.is_finite() {
        return Err("[CHECK] wireframe thickness must be positive/finite and offset finite".into());
    }
    if mesh.verts.is_empty() || (mesh.faces.is_empty() && mesh.loose_edges.is_empty()) {
        return Ok(PolyMesh::new());
    }
    // Delegate face-backed wireframe construction to the canonical kernel owner (`edge_ops::wireframe_faces`, audit A25 / G-A-05).
    if !mesh.faces.is_empty() {
        let mut out = crate::core::model::ops::wireframe_faces(
            mesh,
            &crate::FaceSelector::All,
            thickness,
            offset,
            op_id,
        )?;
        out.ensure_outward_winding();
        return Ok(out);
    }

    // Fallback beam struts for pure loose-edge wireframes with zero faces.
    use crate::core::model::primitives::make_box;
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    let normals = local_vertex_normals(mesh);
    for (a, b) in crate::core::attributes::mesh_edge_list(mesh) {
        let pa = mesh.verts[a];
        let pb = mesh.verts[b];
        let dir = pb - pa;
        let len = dir.len();
        if len <= 1e-12 {
            continue;
        }
        let diru = dir * (1.0 / len);
        let reference = if diru.z.abs() > 0.9 { Vec3::X } else { Vec3::Z };
        let u = diru.cross(reference).normalized();
        let v = diru.cross(u);
        let center = (pa + pb) * 0.5 + (normals[a] + normals[b]) * (offset * thickness * 0.5);
        let mut beam = make_box(len, thickness, thickness, op_id);
        for vert in beam.verts.iter_mut() {
            *vert = center + diru * vert.x + u * vert.y + v * vert.z;
        }
        out.append_mesh(&beam);
    }
    Ok(out)
}

/// Stack decimate (Collapse mode) delegating to the single kernel QEM
/// owner (audit A15 residual): the stack previously carried a second
/// divergent QEM implementation (different plane weights, weaker link
/// guard, no UV/color/layer carry). Identity requests (empty mesh or
/// ratio >= 1) keep the stack's lenient clone; everything else goes
/// through `ops::decimate_mesh` and surfaces its explicit errors
/// (invalid ratio, <4 triangles, zero-progress).
pub(crate) fn apply_decimate(
    mesh: &PolyMesh,
    ratio: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() || ratio >= 1.0 {
        return Ok(mesh.clone());
    }
    crate::ops::decimate_mesh(mesh, ratio, None, op_id)
}

pub(crate) fn apply_explode(mesh: &PolyMesh, factor: f64) -> PolyMesh {
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let (_, normal) = {
            let a = mesh.verts[face.verts[0]];
            let b = mesh.verts[face.verts[1.min(face.verts.len() - 1)]];
            let c = mesh.verts[face.verts[2.min(face.verts.len() - 1)]];
            let n = (b - a).cross(c - a);
            let len = n.len();
            (
                a,
                if len > 1e-12 {
                    n * (1.0 / len)
                } else {
                    Vec3::Z
                },
            )
        };
        let hash = ((fi as u32).wrapping_mul(2654435761) % 1000) as f64 / 1000.0;
        let amount = factor * (0.25 + 0.75 * hash);
        let base = out.verts.len();
        let mut nf = face.clone();
        nf.verts = face
            .verts
            .iter()
            .map(|&vi| {
                out.verts.push(mesh.verts[vi] + normal * amount);
                base + out.verts.len() - base - 1
            })
            .collect();
        // Fix indices: pushed sequentially from base.
        let start = base;
        nf.verts = (0..face.verts.len()).map(|k| start + k).collect();
        out.faces.push(nf);
    }
    out
}

pub(crate) fn apply_skin(mesh: &PolyMesh, radius: f64, op_id: u32) -> Result<PolyMesh, String> {
    if !(radius > 0.0 && radius.is_finite()) {
        return Err("[CHECK] skin radius must be positive and finite".into());
    }
    if mesh.verts.is_empty() {
        return Ok(PolyMesh::new());
    }
    use std::collections::BTreeSet;
    let mut edge_set: BTreeSet<(usize, usize)> = BTreeSet::new();
    for face in &mesh.faces {
        let m = face.verts.len();
        for k in 0..m {
            let a = face.verts[k];
            let b = face.verts[(k + 1) % m];
            if a != b && a < mesh.verts.len() && b < mesh.verts.len() {
                if (mesh.verts[b] - mesh.verts[a]).len() > 1e-9 {
                    edge_set.insert(if a < b { (a, b) } else { (b, a) });
                }
            }
        }
    }
    // GEO-07: when the mesh carries an aligned skin layer, the skeleton is
    // only edges whose endpoints both have skin data (radius > 0), and limb
    // radii come from the layer (root/tip average per vertex) instead of the
    // uniform modifier radius. Without a layer, legacy behavior is kept.
    let skin_layer: Option<&[crate::mesh::SkinVertex]> =
        if !mesh.skin_vertices.is_empty() && mesh.skin_vertices.len() == mesh.verts.len() {
            Some(&mesh.skin_vertices)
        } else {
            None
        };
    let vert_radius = |vi: usize| -> f64 {
        match skin_layer {
            Some(layer) => ((layer[vi].radius[0] + layer[vi].radius[1]) * 0.5) as f64,
            None => radius,
        }
    };
    let edges: Vec<(usize, usize)> = edge_set
        .into_iter()
        .filter(|&(a, b)| skin_layer.is_none() || (vert_radius(a) > 0.0 && vert_radius(b) > 0.0))
        .collect();
    if edges.is_empty() {
        let mut out = PolyMesh::new();
        for (vi, &v) in mesh.verts.iter().enumerate() {
            if skin_layer.is_some() && vert_radius(vi) <= 0.0 {
                continue;
            }
            let mut s = crate::core::model::primitives::make_sphere(vert_radius(vi), 8, 6, op_id);
            for p in &mut s.verts {
                *p = *p + v;
            }
            out.append_mesh(&s);
        }
        return Ok(out);
    }

    let mut inc: Vec<Vec<(usize, usize)>> = vec![Vec::new(); mesh.verts.len()];
    let mut min_len = vec![f64::INFINITY; mesh.verts.len()];
    for (ei, &(a, b)) in edges.iter().enumerate() {
        let elen = (mesh.verts[b] - mesh.verts[a]).len();
        inc[a].push((ei, b));
        inc[b].push((ei, a));
        min_len[a] = min_len[a].min(elen);
        min_len[b] = min_len[b].min(elen);
    }

    let mut out = PolyMesh::new();
    // Per (vertex, edge_index) store its 4-vertex collar ring in `out` for valence >= 3 hubs.
    let mut rings: Vec<Vec<([usize; 4], [Vec3; 4], Vec3)>> = vec![Vec::new(); mesh.verts.len()];

    let ortho_frame = |dir: Vec3| -> (Vec3, Vec3) {
        let up = if dir.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
        let u = up.cross(dir).normalized();
        let w = dir.cross(u).normalized();
        (u, w)
    };

    // Pre-build shared 4-gon rings for valence-1 (leaf) and valence-2 (mitered elbow) vertices,
    // matching Blender's Skin modifier topology without separate collar stubs at elbows.
    let mut shared_ring: Vec<Option<([usize; 4], [Vec3; 4])>> = vec![None; mesh.verts.len()];
    for vi in 0..mesh.verts.len() {
        let deg = inc[vi].len();
        if deg == 1 {
            let n0 = inc[vi][0].1;
            let dir = (mesh.verts[n0] - mesh.verts[vi]).normalized();
            let (u, w) = ortho_frame(dir);
            let r = vert_radius(vi).min(0.45 * min_len[vi]);
            let corners = [u + w, -u + w, -u - w, u - w];
            let mut idx = [0usize; 4];
            let mut pos = [Vec3::ZERO; 4];
            for k in 0..4 {
                pos[k] = mesh.verts[vi] + corners[k] * r;
                idx[k] = out.add_vert(pos[k]);
            }
            // Outward normal at leaf end is `-dir`, so reverse `[0, 3, 2, 1]`.
            out.add_face(
                smallvec::smallvec![idx[0], idx[3], idx[2], idx[1]],
                op_id,
                Some("skin_cap"),
            );
            shared_ring[vi] = Some((idx, pos));
        } else if deg == 2 {
            let n0 = inc[vi][0].1;
            let n1 = inc[vi][1].1;
            let d0 = (mesh.verts[vi] - mesh.verts[n0]).normalized();
            let d1 = (mesh.verts[n1] - mesh.verts[vi]).normalized();
            let sum = d0 + d1;
            let t = if sum.len() > 1e-6 { sum.normalized() } else { d0 };
            let (u, w) = ortho_frame(t);
            let r = vert_radius(vi).min(0.45 * min_len[vi]);
            let corners = [u + w, -u + w, -u - w, u - w];
            let mut idx = [0usize; 4];
            let mut pos = [Vec3::ZERO; 4];
            for k in 0..4 {
                pos[k] = mesh.verts[vi] + corners[k] * r;
                idx[k] = out.add_vert(pos[k]);
            }
            shared_ring[vi] = Some((idx, pos));
        }
    }

    let orient_ring_ccw = |idx: [usize; 4], pos: [Vec3; 4], dir: Vec3| -> ([usize; 4], [Vec3; 4]) {
        let n = (pos[1] - pos[0]).cross(pos[2] - pos[0]);
        if n.dot(dir) >= 0.0 {
            (idx, pos)
        } else {
            (
                [idx[0], idx[3], idx[2], idx[1]],
                [pos[0], pos[3], pos[2], pos[1]],
            )
        }
    };

    for &(a, b) in &edges {
        let pa = mesh.verts[a];
        let pb = mesh.verts[b];
        let diff = pb - pa;
        let elen = diff.len();
        let dir = diff * (1.0 / elen);
        let (u, w) = ortho_frame(dir);
        let ra = vert_radius(a).min(0.45 * min_len[a]);
        let rb = vert_radius(b).min(0.45 * min_len[b]);
        let corners = [u + w, -u + w, -u - w, u - w];

        let off_a = if inc[a].len() <= 2 {
            0.0
        } else {
            (ra * 1.15).min(0.42 * min_len[a])
        };
        let off_b = if inc[b].len() <= 2 {
            0.0
        } else {
            (rb * 1.15).min(0.42 * min_len[b])
        };

        let (idx_a, pos_a) = if let Some((idx, pos)) = shared_ring[a] {
            orient_ring_ccw(idx, pos, dir)
        } else {
            let mut idx = [0usize; 4];
            let mut pos = [Vec3::ZERO; 4];
            for k in 0..4 {
                pos[k] = pa + dir * off_a + corners[k] * ra;
                idx[k] = out.add_vert(pos[k]);
            }
            rings[a].push((
                [idx[0], idx[3], idx[2], idx[1]],
                [pos[0], pos[3], pos[2], pos[1]],
                dir,
            ));
            (idx, pos)
        };

        let (idx_b, pos_b) = if let Some((idx, pos)) = shared_ring[b] {
            orient_ring_ccw(idx, pos, dir)
        } else {
            let mut idx = [0usize; 4];
            let mut pos = [Vec3::ZERO; 4];
            for k in 0..4 {
                pos[k] = pb - dir * off_b + corners[k] * rb;
                idx[k] = out.add_vert(pos[k]);
            }
            rings[b].push((idx, pos, -dir));
            (idx, pos)
        };

        // Subdivide long edges into `~2 * radius` segments (matching Blender Skin).
        let span = (elen - off_a - off_b).max(0.0);
        let r_avg = 0.5 * (ra + rb);
        let n_segs = if r_avg > 1e-6 {
            ((span / (2.0 * r_avg)).round() as usize).clamp(1, 32)
        } else {
            1
        };
        let mut loop_rings: Vec<([usize; 4], [Vec3; 4])> = Vec::with_capacity(n_segs + 1);
        loop_rings.push((idx_a, pos_a));
        for seg in 1..n_segs {
            let frac = (seg as f64) / (n_segs as f64);
            let c_pos = pa + dir * (off_a + span * frac);
            let r_seg = ra + (rb - ra) * frac;
            let mut idx = [0usize; 4];
            let mut pos = [Vec3::ZERO; 4];
            for k in 0..4 {
                pos[k] = c_pos + corners[k] * r_seg;
                idx[k] = out.add_vert(pos[k]);
            }
            loop_rings.push((idx, pos));
        }
        loop_rings.push((idx_b, pos_b));

        for seg in 0..n_segs {
            let (ia, pa_r) = &loop_rings[seg];
            let (ib, pb_r) = &loop_rings[seg + 1];
            let mut best_rot = 0usize;
            let mut best_d2 = f64::INFINITY;
            for rot in 0..4 {
                let d2: f64 = (0..4)
                    .map(|k| (pa_r[k] - pb_r[(k + rot) % 4]).len_sq())
                    .sum();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_rot = rot;
                }
            }
            for k in 0..4 {
                let kn = (k + 1) % 4;
                let jb = (k + best_rot) % 4;
                let jbn = (kn + best_rot) % 4;
                out.add_face(
                    smallvec::smallvec![ia[k], ia[kn], ib[jbn], ib[jb]],
                    op_id,
                    Some("skin_limb"),
                );
            }
        }
    }

    // Stitch joint hubs at valence >= 3 vertices (and isolated 0-valence verts)
    // so branches meet as closed stitched manifold geometry.
    for (vi, stubs) in rings.iter().enumerate() {
        let vp = mesh.verts[vi];
        if inc[vi].is_empty() {
            let mut s = crate::core::model::primitives::make_sphere(radius, 8, 6, op_id);
            for p in &mut s.verts {
                *p = *p + vp;
            }
            out.append_mesh(&s);
        } else if stubs.len() >= 3 {
                // Valence >= 3 branching junction: convex hull of all 4*k collar corners
                // minus the k planar port squares stitches every port ring into one closed hub.
                let mut hub_pts: Vec<Vec3> = Vec::with_capacity(stubs.len() * 4);
                let mut hub_glob: Vec<usize> = Vec::with_capacity(stubs.len() * 4);
                for (idx, pos, _) in stubs {
                    for k in 0..4 {
                        hub_glob.push(idx[k]);
                        hub_pts.push(pos[k]);
                    }
                }
                let tol = (radius * 1e-4).max(1e-8);
                let tol2 = tol * tol;
                if let Ok(hull) = crate::nodes::spatial::convex_hull_mesh(&hub_pts) {
                    let mut hull_to_out: Vec<usize> = Vec::with_capacity(hull.verts.len());
                    for &hv in &hull.verts {
                        let mapped = hub_pts
                            .iter()
                            .enumerate()
                            .find(|(_, &p)| (p - hv).len_sq() <= tol2)
                            .map(|(idx, _)| hub_glob[idx])
                            .unwrap_or_else(|| out.add_vert(hv));
                        hull_to_out.push(mapped);
                    }
                    for hface in &hull.faces {
                        let tri: Vec<usize> = hface.verts.iter().map(|&v| hull_to_out[v]).collect();
                        // Drop triangles completely inside one of the k port squares.
                        let is_port_cap = stubs.iter().any(|(p_idx, _, _)| {
                            tri.iter().all(|gv| p_idx.contains(gv))
                        });
                        if !is_port_cap && tri.len() >= 3 {
                            out.add_face(tri.into_iter().collect::<smallvec::SmallVec<[usize; 4]>>(), op_id, Some("skin_joint"));
                        }
                    }
                } else {
                    // Fallback spherical joint only when hub corners are completely degenerate.
                    let mut s = crate::core::model::primitives::make_sphere(radius, 8, 6, op_id);
                    for p in &mut s.verts {
                        *p = *p + vp;
                    }
                    out.append_mesh(&s);
                }
            }
    }
    out.ensure_outward_winding();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newton_closest_interior_is_plane_projection() {
        let (a, b, c) = (
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        let (pt, bary) = shrinkwrap_newton_closest(Vec3::new(0.25, 0.25, 2.0), a, b, c);
        assert!((pt - Vec3::new(0.25, 0.25, 0.0)).len() < 1e-12, "pt={pt:?}");
        assert!(
            (bary[0] - 0.5).abs() < 1e-12 && (bary[1] - 0.25).abs() < 1e-12 && (bary[2] - 0.25).abs() < 1e-12,
            "bary={bary:?}"
        );
    }

    #[test]
    fn newton_closest_clamps_to_hypotenuse_and_vertex() {
        let (a, b, c) = (
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        // Beyond the hypotenuse: constrained optimum is its midpoint.
        let (pt, bary) = shrinkwrap_newton_closest(Vec3::new(0.8, 0.8, 1.0), a, b, c);
        assert!((pt - Vec3::new(0.5, 0.5, 0.0)).len() < 1e-12, "pt={pt:?}");
        assert!((bary[1] - 0.5).abs() < 1e-12 && (bary[2] - 0.5).abs() < 1e-12, "bary={bary:?}");
        // Beyond vertex b: optimum is the vertex itself.
        let (pt, bary) = shrinkwrap_newton_closest(Vec3::new(2.0, -1.0, 3.0), a, b, c);
        assert!((pt - b).len() < 1e-12, "pt={pt:?}");
        assert!((bary[1] - 1.0).abs() < 1e-12, "bary={bary:?}");
        // Below the a-c edge (u < 0): optimum on that edge segment.
        let (pt, _) = shrinkwrap_newton_closest(Vec3::new(-0.5, 0.4, 1.0), a, b, c);
        assert!((pt - Vec3::new(0.0, 0.4, 0.0)).len() < 1e-12, "pt={pt:?}");
    }

    #[test]
    fn target_project_smooth_normal_newton_converges_on_curved_normals() {
        // Flat XY triangle with tilted vertex normals simulating a curved surface:
        // na = (-0.3, 0, 1), nb = (0.3, 0, 1), nc = (0, 0.3, 1) (normalized).
        let (a, b, c) = (
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        );
        let na = Vec3::new(-0.3, 0.0, 1.0).normalized();
        let nb = Vec3::new(0.3, 0.0, 1.0).normalized();
        let nc = Vec3::new(0.0, 0.3, 1.0).normalized();
        // Construct a point p = S(0.4, 0.2) + 1.5 * n_smooth(0.4, 0.2):
        // planar projection would land at (p.x, p.y, 0), NOT at S(0.4, 0.2)!
        let u_true = 0.4;
        let v_true = 0.2;
        let s_true = a + (b - a) * u_true + (c - a) * v_true;
        let n_true = (na * (1.0 - u_true - v_true) + nb * u_true + nc * v_true).normalized();
        let p = s_true + n_true * 1.5;
        let (spt, sbary, snrm) = shrinkwrap_target_project_smooth_newton(p, a, b, c, na, nb, nc)
            .expect("smooth-normal Newton must converge");
        assert!((spt - s_true).len() < 1e-9, "must recover smooth-normal surface point: got {spt:?} vs {s_true:?}");
        assert!((sbary[1] - u_true).abs() < 1e-9 && (sbary[2] - v_true).abs() < 1e-9, "bary={sbary:?}");
        assert!((snrm - n_true).len() < 1e-9, "normal={snrm:?} vs {n_true:?}");
        // Verify this genuinely differs from planar projection!
        assert!((spt - Vec3::new(p.x, p.y, 0.0)).len() > 0.05, "fixture must discriminate smooth vs planar");
    }

    #[test]
    fn target_project_edge_hits_curved_boundary() {
        // Two-triangle curved boundary arc in XY: (0,0)->(1,0.2)->(2,0) with top apex (1,1,0).
        // `d0` and `d1` at boundary vertices (0,1) have different tangents, so `a != 0`.
        let mut target = PolyMesh::new();
        let v0 = target.add_vert(Vec3::new(0.0, 0.0, 0.0));
        let v1 = target.add_vert(Vec3::new(1.0, 0.2, 0.0));
        let v2 = target.add_vert(Vec3::new(2.0, 0.0, 0.0));
        let v3 = target.add_vert(Vec3::new(1.0, 1.0, 0.0));
        target.add_face(vec![v0, v1, v3], 1, None);
        target.add_face(vec![v1, v2, v3], 1, None);
        let bvh = ShrinkwrapBvh::build(&target);
        let vnormals = vec![Vec3::Z; 4];
        let q = Vec3::new(0.5, -0.3, 0.4);
        let hit = bvh
            .target_project_edge(q, &vnormals, 100.0)
            .expect("curved boundary edge must produce a target_project_edge hit");
        assert!(hit.point.y >= -1e-6 && hit.point.y <= 0.2 + 1e-6, "hit={:?}", hit.point);
        assert!(hit.point.x >= 0.0 && hit.point.x <= 2.0, "hit={:?}", hit.point);
    }
}
