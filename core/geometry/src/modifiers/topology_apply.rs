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
    // Map undirected edge -> corners at its endpoints.
    let mut edge_corners: std::collections::BTreeMap<(usize, usize), Vec<(usize, usize)>> =
        std::collections::BTreeMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let m = face.verts.len();
        for ci in 0..m {
            let a = face.verts[ci];
            let b = face.verts[(ci + 1) % m];
            let key = if a < b { (a, b) } else { (b, a) };
            edge_corners
                .entry(key)
                .or_default()
                .push((fi, corner_offset[fi] + ci));
        }
    }
    let threshold = split_angle_deg.to_radians().cos();
    for ((a, b), corners) in &edge_corners {
        if corners.len() != 2 {
            continue;
        }
        let (f1, c1) = corners[0];
        let (f2, c2) = corners[1];
        let dot = face_normal(f1).dot(face_normal(f2)).clamp(-1.0, 1.0);
        if dot >= threshold {
            // Smooth enough: weld the corner pairs at both endpoints.
            let next1 =
                corner_offset[f1] + (c1 - corner_offset[f1] + 1) % mesh.faces[f1].verts.len();
            let next2 =
                corner_offset[f2] + (c2 - corner_offset[f2] + 1) % mesh.faces[f2].verts.len();
            let _ = (a, b);
            union(&mut parent, c1, c2);
            union(&mut parent, next1, next2);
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

fn shrinkwrap_nearest_surface_hit(
    target: &PolyMesh,
    point: Vec3,
    vnormals: &[Vec3],
    newton: bool,
) -> Option<ShrinkHit> {
    let mut best: Option<(f64, ShrinkHit, [usize; 3], Vec3, Vec3, Vec3)> = None;
    for face in &target.faces {
        let m = face.verts.len();
        if m < 3 {
            continue;
        }
        for i in 1..m - 1 {
            let tri = [face.verts[0], face.verts[i], face.verts[i + 1]];
            let (a, b, c) = (target.verts[tri[0]], target.verts[tri[1]], target.verts[tri[2]]);
            let cp = closest_point_on_triangle(point, a, b, c);
            let d2 = (point - cp).len_sq();
            if best.as_ref().is_some_and(|(bd, ..)| d2 >= *bd) {
                continue;
            }
            let fnrm = (b - a).cross(c - a).normalized();
            if fnrm.len_sq() < 1e-24 {
                continue;
            }
            let bary = shrinkwrap_barycentric(cp, a, b, c);
            let smooth = shrinkwrap_smooth_normal(tri, bary, vnormals, fnrm);
            best = Some((
                d2,
                ShrinkHit {
                    point: cp,
                    face_normal: fnrm,
                    smooth_normal: smooth,
                },
                tri,
                a,
                b,
                c,
            ));
        }
    }
    let (bd, mut hit, tri, a, b, c) = best?;
    if newton {
        // K14: refine the winning triangle by Newton iteration (Blender
        // target_project). The exact closest point remains the guard: the
        // Newton result is accepted only when it is not farther away, so
        // this path can never regress below the exact search.
        let (npt, nbary) = shrinkwrap_newton_closest(point, a, b, c);
        if (point - npt).len_sq() <= bd + 1e-9 * (1.0 + bd) {
            hit.point = npt;
            hit.smooth_normal = shrinkwrap_smooth_normal(tri, nbary, vnormals, hit.face_normal);
        }
    }
    Some(hit)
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
                match shrinkwrap_nearest_surface_hit(target, p, &vnormals, false) {
                    Some(hit) => shrinkwrap_snap(opts.snap_mode, p, &hit, offset),
                    None => p,
                }
            }
            ShrinkwrapMethod::TargetProject => {
                match shrinkwrap_nearest_surface_hit(target, p, &vnormals, true) {
                    Some(near_hit) => {
                        let axis = near_hit.smooth_normal;
                        let mut best: Option<(f64, ShrinkHit)> = None;
                        if axis.len_sq() >= 1e-24 {
                            if let Some(h) = shrinkwrap_ray_hit(target, p, axis, &vnormals) {
                                best = Some(h);
                            }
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
                            _ => shrinkwrap_snap(opts.snap_mode, p, &near_hit, offset),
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
    let lvl = levels.clamp(1, 3);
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

pub(crate) fn apply_decimate(mesh: &PolyMesh, ratio: f64, op_id: u32) -> PolyMesh {
    if mesh.verts.is_empty() || !(ratio > 0.0) {
        return mesh.clone();
    }
    let ratio = ratio.clamp(0.0, 1.0);
    if ratio >= 1.0 {
        return mesh.clone();
    }
    let (min, max) = {
        let mut mn = mesh.verts[0];
        let mut mx = mesh.verts[0];
        for v in &mesh.verts {
            mn.x = mn.x.min(v.x);
            mn.y = mn.y.min(v.y);
            mn.z = mn.z.min(v.z);
            mx.x = mx.x.max(v.x);
            mx.y = mx.y.max(v.y);
            mx.z = mx.z.max(v.z);
        }
        (mn, mx)
    };
    let span = (max - min).len().max(1e-9);
    let target = ((mesh.verts.len() as f64 * ratio).floor() as usize).max(4);
    let cell = span / (target as f64).cbrt();
    let mut cells: std::collections::BTreeMap<(i64, i64, i64), Vec<Vec3>> =
        std::collections::BTreeMap::new();
    let mut cluster_of: Vec<usize> = Vec::with_capacity(mesh.verts.len());
    let mut cluster_index: std::collections::BTreeMap<(i64, i64, i64), usize> =
        std::collections::BTreeMap::new();
    for v in &mesh.verts {
        let key = (
            ((v.x - min.x) / cell).floor() as i64,
            ((v.y - min.y) / cell).floor() as i64,
            ((v.z - min.z) / cell).floor() as i64,
        );
        let idx = *cluster_index.entry(key).or_insert_with(|| {
            cells.insert(key, Vec::new());
            // Compute index from map size would drift; use entry insertion order via len before insert.
            cells.len() - 1
        });
        // BTreeMap entry API gives no order index; cluster ids come from insertion sequence:
        // (recomputed below by storing per-key vector; ids assigned in first-seen order here)
        cluster_of.push(idx);
        cells.get_mut(&key).unwrap().push(*v);
    }
    // NOTE: cluster ids from BTreeMap entry order are not first-seen sequential in all cases;
    // rebuild deterministically: remap keys sorted (BTreeMap iteration order) to sequential ids.
    let sorted_keys: Vec<(i64, i64, i64)> = cells.keys().copied().collect();
    let mut remap_key: std::collections::BTreeMap<(i64, i64, i64), usize> =
        std::collections::BTreeMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    for (new_id, key) in sorted_keys.iter().enumerate() {
        remap_key.insert(*key, new_id);
        let members = &cells[key];
        let mut avg = Vec3::ZERO;
        for m in members {
            avg = avg + *m;
        }
        verts.push(avg * (1.0 / members.len() as f64));
    }
    // Recompute per-vertex cluster via the sorted remap.
    let cluster_of: Vec<usize> = mesh
        .verts
        .iter()
        .map(|v| {
            let key = (
                ((v.x - min.x) / cell).floor() as i64,
                ((v.y - min.y) / cell).floor() as i64,
                ((v.z - min.z) / cell).floor() as i64,
            );
            remap_key[&key]
        })
        .collect();
    let _ = cluster_of.len();

    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.verts = verts;
    let mut seen_faces: std::collections::BTreeSet<Vec<usize>> = std::collections::BTreeSet::new();
    for face in &mesh.faces {
        let mut mapped: Vec<usize> = Vec::new();
        for &vi in &face.verts {
            let ci = cluster_of[vi];
            if mapped.last() != Some(&ci) {
                mapped.push(ci);
            }
        }
        if mapped.len() >= 3 {
            // Drop degenerate wrap duplicates.
            if mapped.first() == mapped.last() {
                mapped.pop();
            }
        }
        if mapped.len() < 3 {
            continue;
        }
        let mut signature = mapped.clone();
        signature.sort_unstable();
        signature.dedup();
        if signature.len() < 3 || !seen_faces.insert(mapped.clone()) {
            continue;
        }
        let mut nf = face.clone();
        nf.verts = mapped.into_iter().collect();
        nf.op_id = op_id;
        out.faces.push(nf);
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
    use crate::core::model::primitives::make_sphere;
    let beams = apply_wireframe(mesh, radius * 2.0, 0.0, op_id)?;
    let mut out = beams;
    for v in &mesh.verts {
        let mut joint = make_sphere(radius, 12, 8, op_id);
        for vert in joint.verts.iter_mut() {
            *vert = *vert + *v;
        }
        out.append_mesh(&joint);
    }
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
}
