//! Vertex-displacement modifiers (screw, cast, smooth, wave, hook, displace, warp, mask).
use crate::core::math::Vec3;
use crate::core::repair::repair_topology;
use crate::core::PolyMesh;
use smallvec::smallvec;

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

pub(crate) fn apply_smooth(
    mesh: &PolyMesh,
    factor: f64,
    iterations: usize,
    original: Option<&PolyMesh>,
) -> PolyMesh {
    let mut out = mesh.clone();
    let smoothed = laplacian_positions(mesh, factor, iterations);
    if let Some(orig) = original {
        // Corrective: blend smoothed positions back toward the original shape.
        let keep = factor.clamp(0.0, 1.0);
        for (i, v) in out.verts.iter_mut().enumerate() {
            if let Some(o) = orig.verts.get(i) {
                *v = *o + (smoothed[i] - *o) * keep;
            }
        }
    } else {
        out.verts = smoothed;
    }
    out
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
