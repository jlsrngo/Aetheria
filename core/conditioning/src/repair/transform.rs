//! Mesh transforms (Euler rotate, up-axis reorientation, normalize).
use crate::math::Vec3;
use crate::mesh::Mesh;

/// Rotate mesh vertices by Euler angles `(rx_deg, ry_deg, rz_deg)` (applied X -> Y -> Z).
pub fn rotate_euler(mesh: &mut Mesh, rx_deg: f64, ry_deg: f64, rz_deg: f64) {
    let (sx, cx) = rx_deg.to_radians().sin_cos();
    let (sy, cy) = ry_deg.to_radians().sin_cos();
    let (sz, cz) = rz_deg.to_radians().sin_cos();
    for v in &mut mesh.verts {
        let mut p = *v;
        // X
        if rx_deg.abs() > 1e-9 {
            p = Vec3::new(p.x, p.y * cx - p.z * sx, p.y * sx + p.z * cx);
        }
        // Y
        if ry_deg.abs() > 1e-9 {
            p = Vec3::new(p.x * cy + p.z * sy, p.y, -p.x * sy + p.z * cy);
        }
        // Z
        if rz_deg.abs() > 1e-9 {
            p = Vec3::new(p.x * cz - p.y * sz, p.x * sz + p.y * cz, p.z);
        }
        *v = p;
    }
}

/// Convert a mesh whose source up-axis is `up` (`"y"`, `"-y"`, `"x"`, `"-x"`, `"-z"`, `"z"`) into Z-up.
pub fn reorient_up(mesh: &mut Mesh, up: &str) -> Result<(), String> {
    match up.trim().to_ascii_lowercase().as_str() {
        "z" | "+z" => Ok(()),
        "-z" => {
            for v in &mut mesh.verts {
                *v = Vec3::new(v.x, -v.y, -v.z);
            }
            Ok(())
        }
        "y" | "+y" => {
            for v in &mut mesh.verts {
                *v = Vec3::new(v.x, -v.z, v.y);
            }
            Ok(())
        }
        "-y" => {
            for v in &mut mesh.verts {
                *v = Vec3::new(v.x, v.z, -v.y);
            }
            Ok(())
        }
        "x" | "+x" => {
            for v in &mut mesh.verts {
                *v = Vec3::new(-v.z, v.y, v.x);
            }
            Ok(())
        }
        "-x" => {
            for v in &mut mesh.verts {
                *v = Vec3::new(v.z, v.y, -v.x);
            }
            Ok(())
        }
        other => Err(format!(
            "unknown up axis '{other}' (use y, -y, x, -x, z, -z)"
        )),
    }
}

/// Normalize scale (optional `target_height` in meters), center XY at origin, and snap bottom to `z = 0`.
pub fn normalize(mesh: &mut Mesh, target_height: Option<f64>, center_xy: bool, ground_z: bool) {
    let bb = mesh.aabb();
    if !bb.is_valid() {
        return;
    }
    let sz = bb.size();
    let scale = match target_height {
        Some(h) if h > 1e-6 && sz.z > 1e-6 => h / sz.z,
        Some(h) if h > 1e-6 => {
            let m = sz.x.max(sz.y).max(1e-6);
            h / m
        }
        _ => 1.0,
    };

    let c = bb.center();
    for v in &mut mesh.verts {
        let mut p = *v;
        if center_xy {
            p.x -= c.x;
            p.y -= c.y;
        }
        if ground_z {
            p.z -= bb.min.z;
        }
        *v = p * scale;
    }
}
