//! Topology/surface modifiers (triangulate, edge split, shrinkwrap, multires, wireframe, decimate).
use crate::core::math::Vec3;
use crate::core::ops::{subsurf_catmull_clark_creased, triangulate_faces};
use crate::core::selector::FaceSelector;
use crate::core::PolyMesh;

use super::helpers::{closest_point_on_triangle, local_vertex_normals};
use super::types::{MultiresLayer, ShrinkwrapMethod, ShrinkwrapSnapMode};

/// Blender Triangulate modifier defaults: Beauty quad criterion + ngon
/// ear-clip via the shared `triangulate_faces` kernel (parity K9).
pub(crate) fn apply_triangulate(mesh: &PolyMesh, op_id: u32) -> PolyMesh {
    triangulate_faces(mesh, &FaceSelector::All, op_id).unwrap_or_else(|_| mesh.clone())
}

pub(crate) fn apply_edge_split(mesh: &PolyMesh, split_angle_deg: f64) -> PolyMesh {
    let normals = local_vertex_normals(mesh);
    let face_normal = |fi: usize| -> Vec3 {
        let face = &mesh.faces[fi];
        if face.verts.len() < 3 {
            return Vec3::Z;
        }
        let a = mesh.verts[face.verts[0]];
        let b = mesh.verts[face.verts[1]];
        let c = mesh.verts[face.verts[2]];
        let n = (b - a).cross(c - a);
        let len = n.len();
        if len > 1e-12 {
            n * (1.0 / len)
        } else {
            Vec3::Z
        }
    };
    // Corner ids in face-major order.
    let mut corner_offset = Vec::with_capacity(mesh.faces.len() + 1);
    let mut total = 0usize;
    for face in &mesh.faces {
        corner_offset.push(total);
        total += face.verts.len();
    }
    corner_offset.push(total);
    let mut parent: Vec<usize> = (0..total).collect();
    fn find(parent: &mut [usize], mut a: usize) -> usize {
        while parent[a] != a {
            let next = parent[a];
            parent[a] = parent[next];
            a = next;
        }
        a
    }
    fn union(parent: &mut [usize], a: usize, b: usize) {
        let (ra, rb) = (find(parent, a), find(parent, b));
        if ra != rb {
            parent[rb] = ra;
        }
    }
    // Map undirected edge `(min_v, max_v)` -> `(fi, corner_at_min_v, corner_at_max_v)`.
    let mut edge_corners: std::collections::BTreeMap<(usize, usize), Vec<(usize, usize, usize)>> =
        std::collections::BTreeMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let m = face.verts.len();
        for ci in 0..m {
            let a = face.verts[ci];
            let b = face.verts[(ci + 1) % m];
            let c_a = corner_offset[fi] + ci;
            let c_b = corner_offset[fi] + (ci + 1) % m;
            let (key, ca, cb) = if a < b {
                ((a, b), c_a, c_b)
            } else {
                ((b, a), c_b, c_a)
            };
            edge_corners.entry(key).or_default().push((fi, ca, cb));
        }
    }
    let threshold = split_angle_deg.to_radians().cos();
    for ((_a, _b), corners) in &edge_corners {
        if corners.len() != 2 {
            continue;
        }
        let (f1, c1a, c1b) = corners[0];
        let (f2, c2a, c2b) = corners[1];
        let dot = face_normal(f1).dot(face_normal(f2)).clamp(-1.0, 1.0);
        if dot >= threshold {
            // Smooth enough: weld matching endpoints (`_a` with `_a`, `_b` with `_b`).
            union(&mut parent, c1a, c2a);
            union(&mut parent, c1b, c2b);
        }
    }
    let mut remap: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    let mut out = mesh.clone();
    out.verts.clear();
    out.faces.clear();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let mut nf = face.clone();
        nf.verts = face
            .verts
            .iter()
            .enumerate()
            .map(|(ci, &vi)| {
                let corner = corner_offset[fi] + ci;
                let root = find(&mut parent, corner);
                *remap.entry(root).or_insert_with(|| {
                    verts.push(mesh.verts[vi]);
                    verts.len() - 1
                })
            })
            .collect();
        out.faces.push(nf);
    }
    out.verts = verts;
    let _ = normals;
    out
}

/// Resolved shrinkwrap parameters (kernel parity K14).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShrinkwrapOptions {
    pub method: ShrinkwrapMethod,
    pub snap_mode: ShrinkwrapSnapMode,
    pub project_axis: Option<Vec3>,
    pub project_limit: f64,
    pub allow_positive: bool,
    pub allow_negative: bool,
}

impl Default for ShrinkwrapOptions {
    fn default() -> Self {
        Self {
            method: ShrinkwrapMethod::NearestSurface,
            snap_mode: ShrinkwrapSnapMode::OnSurface,
            project_axis: None,
            project_limit: 0.0,
            allow_positive: true,
            allow_negative: false,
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

fn shrinkwrap_ray_hit(
    target: &PolyMesh,
    origin: Vec3,
    dir: Vec3,
    vnormals: &[Vec3],
) -> Option<(f64, ShrinkHit)> {
    // Möller–Trumbore over fan triangles; `dir` must be unit length.
    let mut best: Option<(f64, ShrinkHit)> = None;
    for face in &target.faces {
        let m = face.verts.len();
        if m < 3 {
            continue;
        }
        for i in 1..m - 1 {
            let tri = [face.verts[0], face.verts[i], face.verts[i + 1]];
            let (a, b, c) = (target.verts[tri[0]], target.verts[tri[1]], target.verts[tri[2]]);
            let e1 = b - a;
            let e2 = c - a;
            let pvec = dir.cross(e2);
            let det = e1.dot(pvec);
            if det.abs() < 1e-15 {
                continue;
            }
            let inv = 1.0 / det;
            let tvec = origin - a;
            let u = tvec.dot(pvec) * inv;
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let qvec = tvec.cross(e1);
            let v = dir.dot(qvec) * inv;
            if v < 0.0 || u + v > 1.0 {
                continue;
            }
            let t = e2.dot(qvec) * inv;
            if t < 0.0 || !t.is_finite() {
                continue;
            }
            if best.as_ref().is_some_and(|(bd, _)| t >= *bd) {
                continue;
            }
            let fnrm = e1.cross(e2).normalized();
            if fnrm.len_sq() < 1e-24 {
                continue;
            }
            let bary = [1.0 - u - v, u, v];
            let smooth = shrinkwrap_smooth_normal(tri, bary, vnormals, fnrm);
            best = Some((
                t,
                ShrinkHit {
                    point: origin + dir * t,
                    face_normal: fnrm,
                    smooth_normal: smooth,
                },
            ));
        }
    }
    best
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
/// along +/- that normal with `project_limit` clamping, falling back to the
/// nearest-surface hit if neither ray hits.
pub(crate) fn apply_shrinkwrap_ex(
    mesh: &PolyMesh,
    target: &PolyMesh,
    offset: f64,
    opts: ShrinkwrapOptions,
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
    let vnormals = shrinkwrap_vertex_normals(target);
    let bvh = ShrinkwrapBvh::build(target);
    let mesh_vnormals = if opts.method == ShrinkwrapMethod::Project && project_axis.is_none() {
        shrinkwrap_vertex_normals(mesh)
    } else {
        Vec::new()
    };
    for (i, v) in out.verts.iter_mut().enumerate() {
        let p = *v;
        let new = match opts.method {
            ShrinkwrapMethod::NearestVertex => {
                let mut best: Option<(f64, Vec3)> = None;
                for &tp in &target.verts {
                    let d2 = (p - tp).len_sq();
                    if best.as_ref().is_none_or(|(bd, _)| d2 < *bd) {
                        best = Some((d2, tp));
                    }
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
                    let mut best: Option<(f64, ShrinkHit)> = None;
                    if opts.allow_positive {
                        best = shrinkwrap_ray_hit(target, p, axis, &vnormals);
                    }
                    if opts.allow_negative {
                        if let Some(h) = shrinkwrap_ray_hit(target, p, axis * -1.0, &vnormals) {
                            if best.as_ref().is_none_or(|(bd, _)| h.0 < *bd) {
                                best = Some(h);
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
                match bvh.target_project_hit(p, &vnormals) {
                    Some(hit) => {
                        let d = (p - hit.point).len();
                        if opts.project_limit == 0.0 || d <= opts.project_limit {
                            shrinkwrap_snap(opts.snap_mode, p, &hit, offset)
                        } else {
                            p
                        }
                    }
                    None => p,
                }
            }
        };
        *v = new;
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
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Ok(PolyMesh::new());
    }
    use std::collections::{BTreeMap, HashMap};
    let mut edge_halfs: BTreeMap<(usize, usize), Vec<(usize, usize, usize, usize, usize)>> =
        BTreeMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let m = face.verts.len();
        if m < 3 {
            continue;
        }
        for k in 0..m {
            let a = face.verts[k];
            let b = face.verts[(k + 1) % m];
            if a == b || a >= mesh.verts.len() || b >= mesh.verts.len() {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            edge_halfs
                .entry(key)
                .or_default()
                .push((fi, a, b, k, (k + 1) % m));
        }
    }
    let is_closed_manifold = !edge_halfs.is_empty()
        && edge_halfs.values().all(|h| h.len() == 2)
        && mesh.faces.iter().all(|f| f.verts.len() >= 3);

    if is_closed_manifold {
        let mut out = PolyMesh::new();
        out.materials = mesh.materials.clone();
        let normals = local_vertex_normals(mesh);
        let d_out = (1.0 + offset) * thickness * 0.5;
        let d_in = (1.0 - offset) * thickness * 0.5;
        let d_face = thickness * 0.5;
        let mut v_out = Vec::with_capacity(mesh.verts.len());
        let mut v_in = Vec::with_capacity(mesh.verts.len());
        for (vi, &p) in mesh.verts.iter().enumerate() {
            v_out.push(out.add_vert(p + normals[vi] * d_out));
        }
        for (vi, &p) in mesh.verts.iter().enumerate() {
            v_in.push(out.add_vert(p - normals[vi] * d_in));
        }
        let mut face_corner_verts: Vec<Vec<usize>> = Vec::with_capacity(mesh.faces.len());
        let mut face_centers: Vec<Vec3> = Vec::with_capacity(mesh.faces.len());
        for face in &mesh.faces {
            let m = face.verts.len();
            let fn_raw = (0..m).fold(Vec3::ZERO, |acc, k| {
                let p0 = mesh.verts[face.verts[k]];
                let p1 = mesh.verts[face.verts[(k + 1) % m]];
                acc + p0.cross(p1)
            });
            let fn_i = if fn_raw.len_sq() > 1e-18 {
                fn_raw.normalized()
            } else {
                Vec3::Z
            };
            let f_cen = face.verts.iter().fold(Vec3::ZERO, |acc, &v| acc + mesh.verts[v])
                * (1.0 / m as f64);
            face_centers.push(f_cen);
            let mut f_corners = Vec::with_capacity(m);
            for k in 0..m {
                let vp = mesh.verts[face.verts[(k + m - 1) % m]];
                let vc = mesh.verts[face.verts[k]];
                let vn = mesh.verts[face.verts[(k + 1) % m]];
                let e1 = (vn - vc).normalized();
                let e2 = (vp - vc).normalized();
                let n1 = fn_i.cross(e1).normalized();
                let n2 = e2.cross(fn_i).normalized();
                let denom = (1.0 + n1.dot(n2)).max(0.25);
                let inset = (n1 + n2) * (d_face / denom);
                let pt = vc + inset + fn_i * (offset * thickness * 0.5);
                f_corners.push(out.add_vert(pt));
            }
            face_corner_verts.push(f_corners);
        }

        let mut push_oriented_quad = |quad: [usize; 4], ref_in: Vec3, mat_id: u16| {
            let p0 = out.verts[quad[0]];
            let p1 = out.verts[quad[1]];
            let p2 = out.verts[quad[2]];
            let n = (p1 - p0).cross(p2 - p0);
            let qcen = (p0 + p1 + p2 + out.verts[quad[3]]) * 0.25;
            let verts = if n.dot(qcen - ref_in) >= 0.0 {
                smallvec::smallvec![quad[0], quad[1], quad[2], quad[3]]
            } else {
                smallvec::smallvec![quad[0], quad[3], quad[2], quad[1]]
            };
            let fi = out.add_face(verts, op_id, Some("wireframe"));
            out.faces[fi].mat_id = mat_id;
        };

        for (&(u, v), halfs) in &edge_halfs {
            // Find half-edge (u -> v) in face L and (v -> u) in face R.
            let (l, r) = if halfs[0].1 == u && halfs[0].2 == v {
                (halfs[0], halfs[1])
            } else {
                (halfs[1], halfs[0])
            };
            let (fl, _, _, cla, clb) = l;
            let (fr, _, _, cr0, cr1) = r;
            let (cra, crb) = if r.1 == u { (cr0, cr1) } else { (cr1, cr0) };
            let fla = face_corner_verts[fl][cla];
            let flb = face_corner_verts[fl][clb];
            let fra = face_corner_verts[fr][cra];
            let frb = face_corner_verts[fr][crb];
            let emid = (mesh.verts[u] + mesh.verts[v]) * 0.5;
            let mat = mesh.faces[fl].mat_id;
            // 4 diamond cross-section tube walls meeting flush at corner vertices & face insets.
            push_oriented_quad([v_out[u], v_out[v], flb, fla], emid, mat);
            push_oriented_quad([fla, flb, v_in[v], v_in[u]], emid, mat);
            push_oriented_quad([v_in[u], v_in[v], frb, fra], emid, mat);
            push_oriented_quad([fra, frb, v_out[v], v_out[u]], emid, mat);
        }
        let _ = HashMap::<usize, usize>::new();
        out.ensure_outward_winding();
        return Ok(out);
    }

    // Fallback beam struts for open boundary / non-manifold wire meshes.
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

#[derive(Clone, Copy, Default)]
struct QemMat([f64; 10]);

impl QemMat {
    fn from_plane(a: f64, b: f64, c: f64, d: f64, weight: f64) -> Self {
        Self([
            a * a * weight,
            a * b * weight,
            a * c * weight,
            a * d * weight,
            b * b * weight,
            b * c * weight,
            b * d * weight,
            c * c * weight,
            c * d * weight,
            d * d * weight,
        ])
    }
    fn add(&self, o: &Self) -> Self {
        let mut r = [0.0; 10];
        for i in 0..10 {
            r[i] = self.0[i] + o.0[i];
        }
        Self(r)
    }
    fn eval(&self, p: Vec3) -> f64 {
        let q = &self.0;
        (q[0] * p.x * p.x
            + 2.0 * q[1] * p.x * p.y
            + 2.0 * q[2] * p.x * p.z
            + 2.0 * q[3] * p.x
            + q[4] * p.y * p.y
            + 2.0 * q[5] * p.y * p.z
            + 2.0 * q[6] * p.y
            + q[7] * p.z * p.z
            + 2.0 * q[8] * p.z
            + q[9])
            .max(0.0)
    }
    fn best_target(&self, p1: Vec3, p2: Vec3) -> (Vec3, f64) {
        let q = &self.0;
        // Try solving symmetric 3x3 system [q0 q1 q2; q1 q4 q5; q2 q5 q7] x = -[q3; q6; q8].
        let a00 = q[0];
        let a01 = q[1];
        let a02 = q[2];
        let a11 = q[4];
        let a12 = q[5];
        let a22 = q[7];
        let det = a00 * (a11 * a22 - a12 * a12)
            - a01 * (a01 * a22 - a12 * a02)
            + a02 * (a01 * a12 - a11 * a02);
        if det.abs() > 1e-12 {
            let b0 = -q[3];
            let b1 = -q[6];
            let b2 = -q[8];
            let inv = 1.0 / det;
            let c00 = a11 * a22 - a12 * a12;
            let c01 = a02 * a12 - a01 * a22;
            let c02 = a01 * a12 - a02 * a11;
            let c11 = a00 * a22 - a02 * a02;
            let c12 = a01 * a02 - a00 * a12;
            let c22 = a00 * a11 - a01 * a01;
            let cand = Vec3::new(
                (c00 * b0 + c01 * b1 + c02 * b2) * inv,
                (c01 * b0 + c11 * b1 + c12 * b2) * inv,
                (c02 * b0 + c12 * b1 + c22 * b2) * inv,
            );
            let span2 = (p2 - p1).len_sq().max(1e-12);
            if cand.is_finite() && (cand - (p1 + p2) * 0.5).len_sq() <= span2 * 4.0 {
                return (cand, self.eval(cand));
            }
        }
        let mid = (p1 + p2) * 0.5;
        let mut best = (mid, self.eval(mid));
        for p in [p1, p2] {
            let e = self.eval(p);
            if e < best.1 {
                best = (p, e);
            }
        }
        best
    }
}

pub(crate) fn apply_decimate(mesh: &PolyMesh, ratio: f64, op_id: u32) -> PolyMesh {
    if mesh.verts.is_empty() || mesh.faces.is_empty() || !(ratio > 0.0) {
        return mesh.clone();
    }
    let ratio = ratio.clamp(0.0, 1.0);
    if ratio >= 1.0 {
        return mesh.clone();
    }
    use std::cmp::Ordering;
    use std::collections::{BTreeMap, BinaryHeap, HashSet};

    // Triangulate polygons into flat indexed triangle list for exact QEM collapse.
    let mut verts = mesh.verts.clone();
    let nv = verts.len();
    let mut tris: Vec<[usize; 3]> = Vec::new();
    let mut tri_mat: Vec<u16> = Vec::new();
    for fi in 0..mesh.faces.len() {
        let m_id = mesh.faces[fi].mat_id;
        for t in mesh.triangulate_face(fi) {
            if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
                tris.push(t);
                tri_mat.push(m_id);
            }
        }
    }
    if tris.len() <= 4 {
        return mesh.clone();
    }
    let target_tris = ((tris.len() as f64 * ratio).round() as usize).clamp(4, tris.len());
    if target_tris >= tris.len() {
        return mesh.clone();
    }

    let mut quadrics = vec![QemMat::default(); nv];
    let mut edge_tri_cnt: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for t in &tris {
        let (p0, p1, p2) = (verts[t[0]], verts[t[1]], verts[t[2]]);
        let cr = (p1 - p0).cross(p2 - p0);
        let len = cr.len();
        if len > 1e-14 {
            let n = cr * (1.0 / len);
            let d = -n.dot(p0);
            let q = QemMat::from_plane(n.x, n.y, n.z, d, 0.5 * len);
            for &vi in t {
                quadrics[vi] = quadrics[vi].add(&q);
            }
        }
        for &(a, b) in &[(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_tri_cnt.entry(key).or_default() += 1;
        }
    }
    // Weight boundary edges strongly to prevent open-rim tearing.
    for (&(a, b), &cnt) in &edge_tri_cnt {
        if cnt == 1 {
            let d = (verts[b] - verts[a]).normalized();
            let q = QemMat::from_plane(d.x, d.y, d.z, -d.dot(verts[a]), 0.1);
            quadrics[a] = quadrics[a].add(&q);
            quadrics[b] = quadrics[b].add(&q);
        }
    }

    #[derive(Clone, Copy)]
    struct HeapEdge {
        cost: f64,
        u: usize,
        v: usize,
        gen_u: u32,
        gen_v: u32,
        target: Vec3,
    }
    impl PartialEq for HeapEdge {
        fn eq(&self, other: &Self) -> bool {
            self.cost == other.cost && self.u == other.u && self.v == other.v
        }
    }
    impl Eq for HeapEdge {}
    impl PartialOrd for HeapEdge {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
            Some(self.cmp(other))
        }
    }
    impl Ord for HeapEdge {
        fn cmp(&self, other: &Self) -> Ordering {
            other
                .cost
                .total_cmp(&self.cost)
                .then_with(|| self.u.cmp(&other.u))
                .then_with(|| self.v.cmp(&other.v))
        }
    }

    let mut vert_alive = vec![true; nv];
    let mut vert_gen = vec![0u32; nv];
    let mut vert_tris: Vec<HashSet<usize>> = vec![HashSet::new(); nv];
    let mut tri_alive = vec![true; tris.len()];
    for (ti, t) in tris.iter().enumerate() {
        for &vi in t {
            vert_tris[vi].insert(ti);
        }
    }
    let mut active_tris = tris.len();

    let mut heap = BinaryHeap::with_capacity(edge_tri_cnt.len() * 2);
    let push_edge = |heap: &mut BinaryHeap<HeapEdge>,
                     u0: usize,
                     v0: usize,
                     quadrics: &[QemMat],
                     verts: &[Vec3],
                     vert_gen: &[u32]| {
        if u0 == v0 {
            return;
        }
        let (u, v) = if u0 < v0 { (u0, v0) } else { (v0, u0) };
        let q = quadrics[u].add(&quadrics[v]);
        let (target, cost) = q.best_target(verts[u], verts[v]);
        heap.push(HeapEdge {
            cost,
            u,
            v,
            gen_u: vert_gen[u],
            gen_v: vert_gen[v],
            target,
        });
    };
    for &(a, b) in edge_tri_cnt.keys() {
        push_edge(&mut heap, a, b, &quadrics, &verts, &vert_gen);
    }

    while active_tris > target_tris {
        let Some(cand) = heap.pop() else {
            break;
        };
        if !vert_alive[cand.u]
            || !vert_alive[cand.v]
            || cand.gen_u != vert_gen[cand.u]
            || cand.gen_v != vert_gen[cand.v]
        {
            continue;
        }
        let (u, v) = (cand.u, cand.v);
        // Link condition: avoid non-manifold pinches when shared 1-ring neighbors exceed 2.
        let mut nbs_u: HashSet<usize> = HashSet::new();
        for &ti in &vert_tris[u] {
            for &w in &tris[ti] {
                if w != u {
                    nbs_u.insert(w);
                }
            }
        }
        let mut nbs_v: HashSet<usize> = HashSet::new();
        for &ti in &vert_tris[v] {
            for &w in &tris[ti] {
                if w != v {
                    nbs_v.insert(w);
                }
            }
        }
        let shared = nbs_u.intersection(&nbs_v).count();
        if shared > 2 {
            continue;
        }

        // Flip guard: reject collapse if any kept incident triangle normal flips sharply.
        let mut flipped = false;
        for &ti in vert_tris[u].iter().chain(vert_tris[v].iter()) {
            let t = tris[ti];
            if t.contains(&u) && t.contains(&v) {
                continue;
            }
            let p_old = [verts[t[0]], verts[t[1]], verts[t[2]]];
            let p_new = [
                if t[0] == u || t[0] == v { cand.target } else { verts[t[0]] },
                if t[1] == u || t[1] == v { cand.target } else { verts[t[1]] },
                if t[2] == u || t[2] == v { cand.target } else { verts[t[2]] },
            ];
            let n_old = (p_old[1] - p_old[0]).cross(p_old[2] - p_old[0]);
            let n_new = (p_new[1] - p_new[0]).cross(p_new[2] - p_new[0]);
            if n_old.len_sq() > 1e-18 && n_new.len_sq() > 1e-18 {
                if n_old.normalized().dot(n_new.normalized()) < 0.05 {
                    flipped = true;
                    break;
                }
            }
        }
        if flipped {
            continue;
        }

        // Collapse v -> u cleanly.
        verts[u] = cand.target;
        quadrics[u] = quadrics[u].add(&quadrics[v]);
        vert_gen[u] += 1;
        vert_alive[v] = false;
        let v_list: Vec<usize> = vert_tris[v].drain().collect();
        for ti in v_list {
            if !tri_alive[ti] {
                continue;
            }
            let mut t = tris[ti];
            for vi in &mut t {
                if *vi == v {
                    *vi = u;
                }
            }
            if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
                tri_alive[ti] = false;
                active_tris -= 1;
                for &w in &tris[ti] {
                    if w != v {
                        vert_tris[w].remove(&ti);
                    }
                }
            } else {
                tris[ti] = t;
                vert_tris[u].insert(ti);
            }
        }
        // Check any tris already referencing both u and v (removed in above loop, just guard).
        let u_check: Vec<usize> = vert_tris[u].iter().copied().collect();
        for ti in u_check {
            if tri_alive[ti] {
                let t = tris[ti];
                if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
                    tri_alive[ti] = false;
                    active_tris -= 1;
                    vert_tris[u].remove(&ti);
                }
            }
        }
        // Push updated incident edges around `u`.
        let mut ring = HashSet::new();
        for &ti in &vert_tris[u] {
            if tri_alive[ti] {
                for &w in &tris[ti] {
                    if w != u && vert_alive[w] {
                        ring.insert(w);
                    }
                }
            }
        }
        for w in ring {
            push_edge(&mut heap, u, w, &quadrics, &verts, &vert_gen);
        }
    }

    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    let mut v_remap = vec![usize::MAX; nv];
    for (ti, t) in tris.iter().enumerate() {
        if !tri_alive[ti] {
            continue;
        }
        let mut nt = smallvec::SmallVec::<[usize; 4]>::with_capacity(3);
        for &vi in t {
            if v_remap[vi] == usize::MAX {
                v_remap[vi] = out.add_vert(verts[vi]);
            }
            nt.push(v_remap[vi]);
        }
        let fi = out.add_face(nt, op_id, Some("decimate"));
        out.faces[fi].mat_id = tri_mat[ti];
    }
    out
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
    // Per (vertex, edge_index) store its 4-vertex collar ring in `out` in CCW order around outgoing dir.
    let mut rings: Vec<Vec<([usize; 4], [Vec3; 4], Vec3)>> = vec![Vec::new(); mesh.verts.len()];

    let ortho_frame = |dir: Vec3| -> (Vec3, Vec3) {
        let up = if dir.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
        let u = up.cross(dir).normalized();
        let w = dir.cross(u).normalized();
        (u, w)
    };

    // Pre-build 4-gon collar rings per directed edge stub in consistent hole-boundary
    // order (opposing the emitted limb quad half-edges so caps/elbows stitch manifoldly).
    for &(a, b) in &edges {
        let pa = mesh.verts[a];
        let pb = mesh.verts[b];
        let dir = (pb - pa).normalized();
        let (u, w) = ortho_frame(dir);
        let ra = vert_radius(a).min(0.45 * min_len[a]);
        let rb = vert_radius(b).min(0.45 * min_len[b]);
        let off_a = if inc[a].len() <= 1 {
            0.0
        } else {
            (ra * 1.15).min(0.42 * min_len[a])
        };
        let off_b = if inc[b].len() <= 1 {
            0.0
        } else {
            (rb * 1.15).min(0.42 * min_len[b])
        };
        let corners = [u + w, -u + w, -u - w, u - w];
        let mut idx_a = [0usize; 4];
        let mut pos_a = [Vec3::ZERO; 4];
        let mut idx_b = [0usize; 4];
        let mut pos_b = [Vec3::ZERO; 4];
        for k in 0..4 {
            let va = pa + dir * off_a + corners[k] * ra;
            let vb = pb - dir * off_b + corners[k] * rb;
            pos_a[k] = va;
            pos_b[k] = vb;
            idx_a[k] = out.add_vert(va);
            idx_b[k] = out.add_vert(vb);
        }
        // `u.cross(w) == dir`, so `[idx_a[k], idx_a[kn], idx_b[kn], idx_b[k]]` is guaranteed outward.
        for k in 0..4 {
            let kn = (k + 1) % 4;
            out.add_face(
                smallvec::smallvec![idx_a[k], idx_a[kn], idx_b[kn], idx_b[k]],
                op_id,
                Some("skin_limb"),
            );
        }
        // Hole-boundary winding opposing the limb's half-edges:
        // at `a` limb used `a[k] -> a[kn]`, so hole walks reverse `[0, 3, 2, 1]`;
        // at `b` limb used `b[kn] -> b[k]`, so hole walks forward `[0, 1, 2, 3]`.
        rings[a].push((
            [idx_a[0], idx_a[3], idx_a[2], idx_a[1]],
            [pos_a[0], pos_a[3], pos_a[2], pos_a[1]],
            dir,
        ));
        rings[b].push((idx_b, pos_b, -dir));
    }

    // Stitch joint hubs at every vertex so branches meet as closed stitched manifold geometry.
    for (vi, stubs) in rings.iter().enumerate() {
        let vp = mesh.verts[vi];
        match stubs.len() {
            0 => {
                let mut s = crate::core::model::primitives::make_sphere(radius, 8, 6, op_id);
                for p in &mut s.verts {
                    *p = *p + vp;
                }
                out.append_mesh(&s);
            }
            1 => {
                // Flush manifold quad end-cap closing the leaf stub ring at `vp`.
                let (idx, _, _) = &stubs[0];
                out.add_face(
                    smallvec::smallvec![idx[0], idx[1], idx[2], idx[3]],
                    op_id,
                    Some("skin_cap"),
                );
            }
            2 => {
                // Minimal-twist manifold elbow bridge between two opposing hole-boundary rings.
                let (ia, pa, _) = &stubs[0];
                let (ib, pb, _) = &stubs[1];
                let mut best_rot = 0usize;
                let mut best_d2 = f64::INFINITY;
                for rot in 0..4 {
                    let d2: f64 = (0..4)
                        .map(|k| (pa[k] - pb[(rot + 4 - k) % 4]).len_sq())
                        .sum();
                    if d2 < best_d2 {
                        best_d2 = d2;
                        best_rot = rot;
                    }
                }
                for k in 0..4 {
                    let kn = (k + 1) % 4;
                    let jb = (best_rot + 4 - k) % 4;
                    let jbn = (best_rot + 4 - kn) % 4;
                    out.add_face(
                        smallvec::smallvec![ia[k], ia[kn], ib[jbn], ib[jb]],
                        op_id,
                        Some("skin_elbow"),
                    );
                }
            }
            _ => {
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
