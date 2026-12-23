
use super::*;

pub fn mirror_mesh(mesh: &PolyMesh, axis: char, union_with_orig: bool, op_id: u32) -> Result<PolyMesh, String> {
    let mut m = mesh.clone();
    match axis.to_ascii_lowercase() {
        'x' => m.scale(Vec3::new(-1.0, 1.0, 1.0)),
        'y' => m.scale(Vec3::new(1.0, -1.0, 1.0)),
        'z' => m.scale(Vec3::new(1.0, 1.0, -1.0)),
        _ => return Err(format!("invalid mirror axis '{axis}' (use x, y, z)")),
    }
    if union_with_orig {
        boolean_op(mesh, &m, BoolOp::Union, Some("mirror"), op_id)
    } else {
        Ok(m)
    }
}

pub fn array_linear(
    mesh: &PolyMesh,
    count: usize,
    step: Vec3,
    union_all: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    array_linear_bounded(mesh, count, step, union_all, 0, op_id)
}

pub fn array_linear_bounded(
    mesh: &PolyMesh,
    count: usize,
    step: Vec3,
    union_all: bool,
    max_faces: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if count == 0 {
        return Err("array count must be >= 1".into());
    }
    const MAX_TOTAL: usize = 256;
    const MAX_CSG_UNIONS: usize = 64;
    if count > MAX_TOTAL {
        return Err(format!("array count {count} exceeds limit ({MAX_TOTAL})"));
    }
    let mut acc = mesh.clone();
    let mut inst_bbs: Vec<crate::math::Aabb> = Vec::with_capacity(count);
    inst_bbs.push(mesh.aabb());
    let mut csg_unions = 0usize;
    for i in 1..count {
        let mut inst = mesh.clone();
        inst.translate(step * (i as f64));
        let ibb = inst.aabb();
        if union_all && inst_bbs.iter().any(|b| b.overlaps(&ibb, 1e-5)) {
            csg_unions += 1;
            if csg_unions > MAX_CSG_UNIONS {
                return Err(format!(
                    "overlapping array CSG unions exceed limit ({MAX_CSG_UNIONS}); separate instances or reduce count"
                ));
            }
            acc = boolean_op(&acc, &inst, BoolOp::Union, None, op_id)?;
            if max_faces > 0 && acc.faces.len() > max_faces {
                return Err(format!(
                    "array union exceeded face limit ({} > {max_faces}); reduce count or simplify input",
                    acc.faces.len()
                ));
            }
        } else {
            acc.append_mesh(&inst);
            if max_faces > 0 && acc.faces.len() > max_faces {
                return Err(format!(
                    "array exceeded face limit ({} > {max_faces}); reduce count or simplify input",
                    acc.faces.len()
                ));
            }
        }
        inst_bbs.push(ibb);
    }
    Ok(acc)
}

pub fn curve_path_length(points: &[Vec3], closed: bool) -> f64 {
    if points.len() < 2 {
        return 0.0;
    }
    let mut total = 0.0;
    for i in 1..points.len() {
        total += (points[i] - points[i - 1]).len();
    }
    if closed {
        total += (points[0] - points[points.len() - 1]).len();
    }
    total
}

fn array_fit_count(length: f64, step: Vec3) -> Result<usize, String> {
    if !length.is_finite() || length < 0.0 {
        return Err(format!(
            "[CHECK] array fit length must be finite and >= 0 (got {length})"
        ));
    }
    if !step.is_finite() {
        return Err("[CHECK] array step must be finite".into());
    }
    let dist = step.len();
    if dist <= 1e-6 {
        return Err(
            "[CHECK] array offset is too small, cannot generate the amount of geometry it would require"
                .into(),
        );
    }
    let count = ((length + 1e-6) / dist + 1.0) as usize;
    Ok(count.max(1))
}

pub fn array_fit_length(
    mesh: &PolyMesh,
    fit_length: f64,
    step: Vec3,
    union_all: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let count = array_fit_count(fit_length, step)?;
    array_linear_bounded(mesh, count, step, union_all, 0, op_id)
}

pub fn array_fit_curve(
    mesh: &PolyMesh,
    curve_points: &[Vec3],
    closed: bool,
    step: Vec3,
    union_all: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if curve_points.len() < 2 {
        return Err("[CHECK] array fit curve needs at least 2 path points".into());
    }
    if curve_points.iter().any(|p| !p.is_finite()) {
        return Err("[CHECK] array fit curve points must be finite".into());
    }
    let length = curve_path_length(curve_points, closed);
    array_fit_length(mesh, length, step, union_all, op_id)
}

pub fn array_radial_ex(
    mesh: &PolyMesh,
    count: usize,
    radius: f64,
    axis: char,
    union_all: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    array_radial_ex_bounded(mesh, count, radius, axis, union_all, 0, op_id)
}

pub fn array_radial_ex_bounded(
    mesh: &PolyMesh,
    count: usize,
    radius: f64,
    axis: char,
    union_all: bool,
    max_faces: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if count == 0 {
        return Err("radial array count must be >= 1".into());
    }
    if !radius.is_finite() {
        return Err("radial array radius must be finite".into());
    }
    let ax = axis.to_ascii_lowercase();
    if !matches!(ax, 'x' | 'y' | 'z') {
        return Err(format!("invalid radial array axis '{axis}' (use x, y, or z)"));
    }
    const MAX_TOTAL: usize = 256;
    const MAX_CSG_UNIONS: usize = 64;
    if count > MAX_TOTAL {
        return Err(format!("radial array count {count} exceeds limit ({MAX_TOTAL})"));
    }
    let mut base = mesh.clone();
    if radius.abs() > 1e-12 {
        let offset = match ax {
            'x' => Vec3::new(0.0, radius, 0.0),
            'y' => Vec3::new(radius, 0.0, 0.0),
            _ => Vec3::new(radius, 0.0, 0.0),
        };
        base.translate(offset);
    }
    let mut acc = base.clone();
    let mut inst_bbs: Vec<crate::math::Aabb> = Vec::with_capacity(count);
    inst_bbs.push(base.aabb());
    let mut csg_unions = 0usize;
    for i in 1..count {
        let mut inst = base.clone();
        let ang = 360.0 * (i as f64) / (count as f64);
        match ax {
            'x' => inst.rotate_deg(ang, 0.0, 0.0),
            'y' => inst.rotate_deg(0.0, ang, 0.0),
            _ => inst.rotate_deg(0.0, 0.0, ang),
        }
        let ibb = inst.aabb();
        if union_all && inst_bbs.iter().any(|b| b.overlaps(&ibb, 1e-5)) {
            csg_unions += 1;
            if csg_unions > MAX_CSG_UNIONS {
                return Err(format!(
                    "overlapping radial array CSG unions exceed limit ({MAX_CSG_UNIONS}); increase r or reduce count"
                ));
            }
            acc = boolean_op(&acc, &inst, BoolOp::Union, None, op_id)?;
            if max_faces > 0 && acc.faces.len() > max_faces {
                return Err(format!(
                    "radial array union exceeded face limit ({} > {max_faces}); reduce count or simplify input",
                    acc.faces.len()
                ));
            }
        } else {
            acc.append_mesh(&inst);
            if max_faces > 0 && acc.faces.len() > max_faces {
                return Err(format!(
                    "radial array exceeded face limit ({} > {max_faces}); reduce count or simplify input",
                    acc.faces.len()
                ));
            }
        }
        inst_bbs.push(ibb);
    }
    Ok(acc)
}

pub fn array_radial_with_radius(
    mesh: &PolyMesh,
    count: usize,
    radius: f64,
    union_all: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    array_radial_ex(mesh, count, radius, 'z', union_all, op_id)
}

pub fn array_radial(
    mesh: &PolyMesh,
    count: usize,
    union_all: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    array_radial_ex(mesh, count, 0.0, 'z', union_all, op_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_box() -> PolyMesh {
        crate::core::primitives::make_box(2.0, 2.0, 2.0, 1)
    }

    #[test]
    fn array_fit_count_matches_blender_formula() {
        assert_eq!(array_fit_count(10.0, Vec3::new(3.0, 0.0, 0.0)).unwrap(), 4);
        assert_eq!(array_fit_count(9.0, Vec3::new(3.0, 0.0, 0.0)).unwrap(), 4);
        assert_eq!(array_fit_count(8.9, Vec3::new(3.0, 0.0, 0.0)).unwrap(), 3);
        assert_eq!(array_fit_count(0.0, Vec3::new(3.0, 0.0, 0.0)).unwrap(), 1);
        assert_eq!(array_fit_count(10.0, Vec3::new(3.0, 4.0, 0.0)).unwrap(), 3);
        assert!(array_fit_count(10.0, Vec3::ZERO).is_err());
        assert!(array_fit_count(-1.0, Vec3::X).is_err());
        assert!(array_fit_count(f64::NAN, Vec3::X).is_err());
    }

    #[test]
    fn array_fit_length_and_curve_place_expected_instances() {
        let mesh = unit_box();
        let out = array_fit_length(&mesh, 10.0, Vec3::new(3.0, 0.0, 0.0), false, 1).unwrap();
        assert_eq!(out.verts.len(), mesh.verts.len() * 4);
        let max_x = out.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
        assert!((max_x - 10.0).abs() < 1e-12, "last instance ends at 1+3*3=10, got {max_x}");

        let pts = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
            Vec3::new(3.0, 4.0, 0.0),
        ];
        assert!((curve_path_length(&pts, false) - 7.0).abs() < 1e-12);
        assert!((curve_path_length(&pts, true) - 12.0).abs() < 1e-12);
        let out = array_fit_curve(&mesh, &pts, false, Vec3::new(2.0, 0.0, 0.0), false, 1).unwrap();
        assert_eq!(out.verts.len(), mesh.verts.len() * 4);
        let max_x = out.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
        assert!((max_x - 7.0).abs() < 1e-12, "1+2*3=7, got {max_x}");
        assert!(array_fit_curve(&mesh, &[Vec3::ZERO], false, Vec3::X, false, 1).is_err());
        assert!(array_fit_length(&mesh, 10.0, Vec3::ZERO, false, 1).is_err());
    }
}

