//! Vertex-displacement modifiers (screw, cast, smooth, wave, hook, displace, warp, mask).
use crate::core::math::Vec3;
use crate::core::repair::repair_topology;
use crate::core::PolyMesh;
use smallvec::smallvec;

use std::collections::BTreeSet;

use super::helpers::{axis_unit, laplacian_positions, local_vertex_normals, rotate_about_axis};

pub(crate) fn apply_screw(
    mesh: &PolyMesh,
    axis: char,
    angle_deg: f64,
    steps: usize,
    screw_offset: f64,
    merge_vertices: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("[CHECK] screw modifier needs a non-empty mesh".into());
    }
    if !angle_deg.is_finite() || !screw_offset.is_finite() {
        return Err("[CHECK] screw angle/offset must be finite".into());
    }
    let axis = axis_unit(axis)?;
    let steps = steps.clamp(1, 256);
    let total_angle = angle_deg.to_radians();
    let total_advance = screw_offset * (angle_deg / 360.0);
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    for s in 0..=steps {
        let frac = s as f64 / steps as f64;
        let angle = total_angle * frac;
        let shift = axis * (total_advance * frac);
        for v in &mesh.verts {
            out.verts.push(rotate_about_axis(*v, axis, angle) + shift);
        }
    }
    let n = mesh.verts.len();
    let at = |step: usize, vi: usize| step * n + vi;
    for step in 0..steps {
        for face in &mesh.faces {
            let m = face.verts.len();
            if m < 2 {
                continue;
            }
            for i in 0..m {
                let a = face.verts[i];
                let b = face.verts[(i + 1) % m];
                let mut wall = face.clone();
                wall.verts = smallvec![at(step, a), at(step + 1, a), at(step + 1, b), at(step, b)];
                wall.op_id = op_id;
                out.faces.push(wall);
            }
        }
    }
    if merge_vertices {
        let (repaired, _rep) = repair_topology(&out, 1e-4, 0.02, true, op_id);
        Ok(repaired)
    } else {
        Ok(out)
    }
}

pub(crate) fn apply_cast(
    mesh: &PolyMesh,
    factor: f64,
    radius: f64,
    use_x: bool,
    use_y: bool,
    use_z: bool,
) -> PolyMesh {
    let mut out = mesh.clone();
    if mesh.verts.is_empty() {
        return out;
    }
    let centroid =
        mesh.verts.iter().fold(Vec3::ZERO, |acc, v| acc + *v) * (1.0 / mesh.verts.len() as f64);
    let sphere_r = if radius > 0.0 && radius.is_finite() {
        radius
    } else {
        mesh.verts
            .iter()
            .map(|v| (*v - centroid).len())
            .fold(0.0f64, f64::max)
    };
    let f = factor.clamp(-1.0, 1.0);
    for v in out.verts.iter_mut() {
        let rel = *v - centroid;
        let len = rel.len();
        if len <= 1e-12 {
            continue;
        }
        let target = centroid + rel * (sphere_r / len);
        if use_x {
            v.x += (target.x - v.x) * f;
        }
        if use_y {
            v.y += (target.y - v.y) * f;
        }
        if use_z {
            v.z += (target.z - v.z) * f;
        }
    }
    out
}

pub(crate) fn apply_smooth(mesh: &PolyMesh, factor: f64, iterations: usize) -> PolyMesh {
    let mut out = mesh.clone();
    out.verts = laplacian_positions(mesh, factor, iterations);
    out
}

/// Orthonormal tangent basis at one face corner (one `BMLoop`), following
/// Blender `calc_tangent_loop` in `MOD_correctivesmooth.cc`: columns are
/// `normalize(prev_dir + next_dir)`, `normalize(cross) x col0`, and
/// `normalize(prev_dir x next_dir)`. `weight` is the corner angle; invalid
/// (near-parallel or degenerate) corners get the identity basis, weight 0.
#[derive(Clone, Copy)]
struct TangentBasis {
    cols: [Vec3; 3],
    weight: f64,
}

fn tangent_basis(prev_dir: Vec3, next_dir: Vec3) -> TangentBasis {
    let invalid = TangentBasis {
        cols: [Vec3::X, Vec3::Y, Vec3::Z],
        weight: 0.0,
    };
    let prev_len = prev_dir.len();
    let next_len = next_dir.len();
    if prev_len <= 1e-12 || next_len <= 1e-12 {
        return invalid;
    }
    let prev = prev_dir * (1.0 / prev_len);
    let next = next_dir * (1.0 / next_len);
    // Blender rejects directions equal within `FLT_EPSILON * 10` per component.
    let eps = f32::EPSILON as f64 * 10.0;
    if (prev.x - next.x).abs() < eps
        && (prev.y - next.y).abs() < eps
        && (prev.z - next.z).abs() < eps
    {
        return invalid;
    }
    let b2_raw = prev.cross(next);
    let b2_len = b2_raw.len();
    if b2_len <= 1e-12 {
        // Straight-through corner (opposite dirs): Blender's basis degenerates
        // here; contribute nothing instead.
        return invalid;
    }
    let b2 = b2_raw * (1.0 / b2_len);
    let b0_raw = prev + next;
    let b0_len = b0_raw.len();
    if b0_len <= 1e-12 {
        return invalid;
    }
    let b0 = b0_raw * (1.0 / b0_len);
    let b1_raw = b2.cross(b0);
    let b1_len = b1_raw.len();
    if b1_len <= 1e-12 {
        return invalid;
    }
    let b1 = b1_raw * (1.0 / b1_len);
    TangentBasis {
        cols: [b0, b1, b2],
        weight: prev.dot(next).clamp(-1.0, 1.0).acos(),
    }
}

fn loop_tangent_bases(positions: &[Vec3], mesh: &PolyMesh) -> Vec<TangentBasis> {
    let mut bases = Vec::with_capacity(mesh.faces.iter().map(|f| f.verts.len()).sum());
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let curr = face.verts[i];
            let prev = face.verts[(i + m - 1) % m];
            let next = face.verts[(i + 1) % m];
            bases.push(tangent_basis(
                positions[prev] - positions[curr],
                positions[next] - positions[curr],
            ));
        }
    }
    bases
}

fn corrective_edges(mesh: &PolyMesh, vert_count: usize) -> Vec<(usize, usize)> {
    let mut edges = BTreeSet::new();
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a != b && a < vert_count && b < vert_count {
                edges.insert(if a < b { (a, b) } else { (b, a) });
            }
        }
    }
    edges.into_iter().collect()
}

/// Blender `smooth_iter` (`smooth_iter__simple` / `smooth_iter__length_weight`)
/// applied to an arbitrary position array over `mesh` topology. Iterations are
/// honored exactly (0 = no smoothing), unlike the plain Smooth modifier.
fn smooth_positions(
    positions: &[Vec3],
    edges: &[(usize, usize)],
    lambda: f64,
    iterations: usize,
    length_weighted: bool,
) -> Vec<Vec3> {
    let mut pos = positions.to_vec();
    if pos.is_empty() || iterations == 0 {
        return pos;
    }
    let lam = lambda.clamp(0.0, 1.0);
    if lam == 0.0 {
        return pos;
    }
    let mut neighbors: Vec<Vec<usize>> = vec![Vec::new(); pos.len()];
    for &(a, b) in edges {
        neighbors[a].push(b);
        neighbors[b].push(a);
    }
    if length_weighted {
        let eps = f32::EPSILON as f64 * 10.0;
        for _ in 0..iterations {
            let prev = pos.clone();
            let mut delta = vec![Vec3::ZERO; pos.len()];
            let mut len_sum = vec![0.0f64; pos.len()];
            for &(a, b) in edges {
                let d = prev[b] - prev[a];
                let len = d.len();
                let weighted = d * len;
                delta[a] += weighted;
                delta[b] = delta[b] - weighted;
                len_sum[a] += len;
                len_sum[b] += len;
            }
            for i in 0..pos.len() {
                let div = len_sum[i] * neighbors[i].len() as f64;
                if div > eps {
                    pos[i] = prev[i] + delta[i] * (2.0 * lam / div);
                }
            }
        }
    } else {
        for _ in 0..iterations {
            let prev = pos.clone();
            for i in 0..pos.len() {
                if neighbors[i].is_empty() {
                    continue;
                }
                let mut avg = Vec3::ZERO;
                for &ni in &neighbors[i] {
                    avg += prev[ni];
                }
                avg = avg * (1.0 / neighbors[i].len() as f64);
                pos[i] = prev[i] + (avg - prev[i]) * lam;
            }
        }
    }
    pos
}

/// Blender CorrectiveSmooth (delta-mush, kernel parity K13) on the Aetheria
/// substrate: smooth the rest shape, store `rest - smoothed(rest)` per loop in
/// rest tangent frames (delta cache), smooth the deformed mesh, then add the
/// delta back through the deformed tangent frames, weighted by corner angle
/// per loop and scaled by `scale`. Rigid deformations are preserved exactly;
/// high-frequency artifacts are smoothed away. `rest` must align 1:1 with the
/// deformed mesh vertices, otherwise this is a `[CHECK]` error.
pub(crate) fn apply_corrective_smooth(
    mesh: &PolyMesh,
    rest: &[Vec3],
    factor: f64,
    iterations: usize,
    scale: f64,
    length_weighted: bool,
) -> Result<PolyMesh, String> {
    if !factor.is_finite() || !scale.is_finite() {
        return Err("[CHECK] CorrectiveSmooth factor/scale must be finite".into());
    }
    if rest.len() != mesh.verts.len() {
        return Err(format!(
            "[CHECK] CorrectiveSmooth rest vertex count mismatch: {} rest vs {} deformed",
            rest.len(),
            mesh.verts.len()
        ));
    }
    let mut out = mesh.clone();
    if mesh.verts.is_empty() {
        return Ok(out);
    }
    let lambda = factor.clamp(0.0, 1.0);
    let edges = corrective_edges(mesh, mesh.verts.len());
    let loop_verts: Vec<usize> = mesh
        .faces
        .iter()
        .flat_map(|f| f.verts.iter().copied())
        .collect();

    let smooth_rest = smooth_positions(rest, &edges, lambda, iterations, length_weighted);
    let rest_bases = loop_tangent_bases(&smooth_rest, mesh);
    let mut delta_cache: Vec<Vec3> = Vec::with_capacity(loop_verts.len());
    for (li, &v) in loop_verts.iter().enumerate() {
        let delta = rest[v] - smooth_rest[v];
        let b = rest_bases[li];
        delta_cache.push(Vec3::new(
            delta.dot(b.cols[0]),
            delta.dot(b.cols[1]),
            delta.dot(b.cols[2]),
        ));
    }

    let smoothed = smooth_positions(&mesh.verts, &edges, lambda, iterations, length_weighted);
    let def_bases = loop_tangent_bases(&smoothed, mesh);
    let mut weight_sum = vec![0.0f64; mesh.verts.len()];
    for (li, &v) in loop_verts.iter().enumerate() {
        weight_sum[v] += def_bases[li].weight;
    }
    let mut verts = smoothed;
    for (li, &v) in loop_verts.iter().enumerate() {
        let b = def_bases[li];
        if b.weight <= 0.0 || weight_sum[v] <= 0.0 {
            continue;
        }
        let d = delta_cache[li];
        let world = b.cols[0] * d.x + b.cols[1] * d.y + b.cols[2] * d.z;
        verts[v] += world * (b.weight / weight_sum[v] * scale);
    }
    out.verts = verts;
    Ok(out)
}

pub(crate) fn apply_wave(
    mesh: &PolyMesh,
    height: f64,
    width: f64,
    speed: f64,
    time_offset: f64,
    center: [f64; 2],
) -> Result<PolyMesh, String> {
    if !(width > 0.0 && width.is_finite())
        || !height.is_finite()
        || !speed.is_finite()
        || !time_offset.is_finite()
    {
        return Err("[CHECK] wave modifier needs finite height/speed/time and width > 0".into());
    }
    let mut out = mesh.clone();
    for v in out.verts.iter_mut() {
        let dx = v.x - center[0];
        let dy = v.y - center[1];
        let dist = (dx * dx + dy * dy).sqrt();
        v.z += height * (dist / width * std::f64::consts::TAU - time_offset * speed).sin();
    }
    Ok(out)
}

pub(crate) fn apply_hook(
    mesh: &PolyMesh,
    center: [f64; 3],
    falloff_radius: f64,
    translation: [f64; 3],
) -> Result<PolyMesh, String> {
    if !(falloff_radius > 0.0 && falloff_radius.is_finite())
        || translation.iter().any(|v| !v.is_finite())
        || center.iter().any(|v| !v.is_finite())
    {
        return Err(
            "[CHECK] hook modifier needs finite center/translation and falloff_radius > 0".into(),
        );
    }
    let c = Vec3::new(center[0], center[1], center[2]);
    let t = Vec3::new(translation[0], translation[1], translation[2]);
    let mut out = mesh.clone();
    for v in out.verts.iter_mut() {
        let d = (*v - c).len();
        if d >= falloff_radius {
            continue;
        }
        let w = 0.5 * (1.0 + (std::f64::consts::PI * d / falloff_radius).cos());
        *v = *v + t * w;
    }
    Ok(out)
}

pub(crate) fn apply_displace(
    mesh: &PolyMesh,
    strength: f64,
    mid_level: f64,
    direction: &str,
) -> Result<PolyMesh, String> {
    if !strength.is_finite() || !mid_level.is_finite() {
        return Err("[CHECK] displace strength/mid_level must be finite".into());
    }
    let dir_kind = direction.trim().to_ascii_lowercase();
    if !matches!(dir_kind.as_str(), "normal" | "x" | "y" | "z") {
        return Err(format!(
            "[CHECK] displace direction '{direction}' must be normal/x/y/z"
        ));
    }
    let normals = local_vertex_normals(mesh);
    let mut out = mesh.clone();
    for (i, v) in out.verts.iter_mut().enumerate() {
        let tex = (v.x * 2.1).sin() * (v.y * 1.7).sin() * (v.z * 1.3).sin() * 0.5 + 0.5;
        let amount = (tex - mid_level) * strength;
        let dir = match dir_kind.as_str() {
            "x" => Vec3::X,
            "y" => Vec3::Y,
            "z" => Vec3::Z,
            _ => normals[i],
        };
        *v = *v + dir * amount;
    }
    Ok(out)
}

pub(crate) fn apply_warp(
    mesh: &PolyMesh,
    center: [f64; 3],
    axis: [f64; 3],
    angle_deg: f64,
    falloff_radius: f64,
) -> PolyMesh {
    let mut out = mesh.clone();
    let c = Vec3::new(center[0], center[1], center[2]);
    let a = Vec3::new(axis[0], axis[1], axis[2]);
    let a_len = a.len();
    if a_len <= 1e-12 || !(falloff_radius > 0.0) {
        return out;
    }
    let axis_u = a * (1.0 / a_len);
    for v in out.verts.iter_mut() {
        let rel = *v - c;
        let d = rel.len();
        let w = if d >= falloff_radius {
            0.0
        } else {
            0.5 * (1.0 + (std::f64::consts::PI * d / falloff_radius).cos())
        };
        *v = c + rotate_about_axis(rel, axis_u, angle_deg.to_radians() * w);
    }
    out
}

pub(crate) fn apply_weight_proximity(
    mesh: &PolyMesh,
    center: [f64; 3],
    falloff_radius: f64,
) -> PolyMesh {
    let mut out = mesh.clone();
    if !(falloff_radius > 0.0) {
        return out;
    }
    let c = Vec3::new(center[0], center[1], center[2]);
    let weights: Vec<f32> = mesh
        .verts
        .iter()
        .map(|v| {
            let d = (*v - c).len();
            if d >= falloff_radius {
                0.0
            } else {
                (0.5 * (1.0 + (std::f64::consts::PI * d / falloff_radius).cos())) as f32
            }
        })
        .collect();
    for face in &mut out.faces {
        face.colors = face
            .verts
            .iter()
            .map(|&vi| {
                let w = weights[vi];
                [w, w, w, 1.0]
            })
            .collect();
    }
    out
}

pub(crate) fn apply_mask(
    mesh: &PolyMesh,
    center: [f64; 3],
    falloff_radius: f64,
    invert: bool,
) -> PolyMesh {
    let mut out = mesh.clone();
    if !(falloff_radius > 0.0) {
        return out;
    }
    let c = Vec3::new(center[0], center[1], center[2]);
    out.faces.retain(|face| {
        let centroid = face
            .verts
            .iter()
            .fold(Vec3::ZERO, |acc, &vi| acc + mesh.verts[vi])
            * (1.0 / face.verts.len().max(1) as f64);
        let inside = (centroid - c).len() < falloff_radius;
        inside == invert
    });
    out
}
