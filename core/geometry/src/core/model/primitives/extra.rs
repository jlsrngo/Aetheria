
use super::*;
use crate::core::model::ops::subsurf::subdivide_mesh_linear;

pub fn make_quadsphere(radius: f64, subdivisions: usize, op_id: u32) -> Result<PolyMesh, String> {
    if !radius.is_finite() || radius <= 1e-9 {
        return Err(format!(
            "[CHECK] make_quadsphere radius must be finite and > 0 (got {radius})"
        ));
    }
    let levels = subdivisions.clamp(1, 6);
    let mut mesh = make_box(2.0, 2.0, 2.0, op_id);
    mesh = subdivide_mesh_linear(&mesh, levels, op_id);
    for v in &mut mesh.verts {
        let len = v.len();
        if len > 1e-12 {
            *v = *v * (radius / len);
        }
    }
    mesh.clear_surfaces();
    let sid = mesh.add_surface(AnalyticSurface::sphere(Vec3::ZERO, radius));
    let sr = SurfaceRef::new(sid, true);
    for f in &mut mesh.faces {
        f.surface = Some(sr);
    }
    Ok(mesh)
}

pub fn make_monkey(size: f64, op_id: u32) -> Result<PolyMesh, String> {
    if !size.is_finite() || size <= 1e-9 {
        return Err(format!(
            "[CHECK] make_monkey size must be finite and > 0 (got {size})"
        ));
    }
    let r = size * 0.5;
    let mut head = make_quadsphere(r * 0.65, 2, op_id)?;
    for v in &mut head.verts {
        let nx = v.x / (r * 0.65);
        let ny = v.y / (r * 0.65);
        let nz = v.z / (r * 0.65);
        let snout = if ny < -0.15 && nz < 0.25 {
            (-ny - 0.15) * (0.45 - (nz - 0.05).abs().min(0.45)) * r * 0.75
        } else {
            0.0
        };
        let brow = if ny < -0.25 && nz > 0.12 && nz < 0.55 && nx.abs() > 0.15 && nx.abs() < 0.72 {
            0.12 * r
        } else {
            0.0
        };
        v.x *= 1.05;
        v.z *= 0.92;
        v.y -= snout + brow;
    }
    let mut left_ear = make_quadsphere(r * 0.34, 2, op_id)?;
    for v in &mut left_ear.verts {
        v.y *= 0.45;
        v.z *= 1.15;
    }
    left_ear.translate(Vec3::new(-r * 0.74, r * 0.05, r * 0.06));
    let mut right_ear = left_ear.clone();
    for v in &mut right_ear.verts {
        v.x = -v.x;
    }
    right_ear.flip_winding();

    let mut out = crate::core::boolean::boolean_op(&head, &left_ear, crate::core::boolean::BoolOp::Union, Some("monkey"), op_id)?;
    out = crate::core::boolean::boolean_op(&out, &right_ear, crate::core::boolean::BoolOp::Union, Some("monkey"), op_id)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quadsphere_and_monkey_are_manifold_watertight() {
        let qs = make_quadsphere(1.5, 2, 1).unwrap();
        assert!(qs.faces.iter().all(|f| f.verts.len() == 4), "all quads");
        let inv = crate::invariants::MeshInvariants::compute(&qs);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
        assert!(qs.verts.iter().all(|v| (v.len() - 1.5).abs() < 1e-9));

        let suzanne = make_monkey(2.0, 2).unwrap();
        let minv = crate::invariants::MeshInvariants::compute(&suzanne);
        assert!(minv.watertight && minv.non_manifold_edges == 0 && suzanne.faces.len() > 100, "{minv:?}");
    }
}
