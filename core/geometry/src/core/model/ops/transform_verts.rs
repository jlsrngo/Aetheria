//! BMesh-style operators: transform_verts (`geometry::core::model::ops::transform_verts`, parity G39 split).

use super::*;

/// Moves vertices onto a circle of `radius` around `center` in the plane
/// perpendicular to `axis`, preserving their axial coordinate
/// (Blender BMesh `circularize`).
pub fn circularize_verts(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    center: Vec3,
    axis: Vec3,
    radius: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    circularize_verts_ex(mesh, vert_indices, center, axis, radius, 1.0, op_id)
}

/// Circularize with blend factor (audit A19 residual): factor 0 keeps
/// vertices in place, 1 projects fully onto the circle. Duplicate
/// indices move once. Invalid factors error instead of clamping.
pub fn circularize_verts_ex(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    center: Vec3,
    axis: Vec3,
    radius: f64,
    factor: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !factor.is_finite() || !(0.0..=1.0).contains(&factor) {
        return Err(format!(
            "[CHECK] circularize_verts factor must be finite and within 0..=1 (got {factor})"
        ));
    }
    if !(radius.is_finite() && radius >= 0.0) {
        return Err("[CHECK] circularize radius must be finite and >= 0".into());
    }
    let axis_u = if axis.len() > 1e-15 {
        axis.normalized()
    } else {
        return Err("[CHECK] circularize axis cannot be zero".into());
    };
    let mut out = mesh.clone();
    let unique: BTreeSet<usize> = vert_indices.iter().copied().collect();
    for &vi in &unique {
        if vi >= out.verts.len() {
            return Err(format!("[CHECK] circularize_verts index {vi} out of range"));
        }
        let rel = out.verts[vi] - center;
        let axial = rel.dot(axis_u);
        let radial = rel - axis_u * axial;
        if radial.len() > 1e-15 {
            let target = center + axis_u * axial + radial.normalized() * radius;
            out.verts[vi] = out.verts[vi] + (target - out.verts[vi]) * factor;
        }
    }
    let _ = op_id;
    Ok(out)
}
/// Projects vertices onto the plane `normal · x = offset`
/// (Blender BMesh `flatten` along an axis).
pub fn flatten_verts(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    normal: Vec3,
    offset: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    flatten_verts_ex(mesh, vert_indices, normal, offset, 1.0, op_id)
}

/// Flatten with blend factor (audit A19 residual): factor 0 keeps
/// vertices in place, 1 projects fully onto the plane. Duplicate
/// indices move once. Invalid factors error instead of clamping.
pub fn flatten_verts_ex(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    normal: Vec3,
    offset: f64,
    factor: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !factor.is_finite() || !(0.0..=1.0).contains(&factor) {
        return Err(format!(
            "[CHECK] flatten_verts factor must be finite and within 0..=1 (got {factor})"
        ));
    }
    if !normal.x.is_finite() || !normal.y.is_finite() || !normal.z.is_finite() || !offset.is_finite() {
        return Err("[CHECK] flatten_verts normal and offset must be finite".into());
    }
    if normal.len() <= 1e-15 {
        return Err("[CHECK] flatten_verts normal cannot be zero".into());
    }
    let n = normal.normalized();
    let mut out = mesh.clone();
    let unique: BTreeSet<usize> = vert_indices.iter().copied().collect();
    for &vi in &unique {
        if vi >= out.verts.len() {
            return Err(format!("[CHECK] flatten_verts index {vi} out of range"));
        }
        let signed = out.verts[vi].dot(n) - offset;
        out.verts[vi] = out.verts[vi] - n * (signed * factor);
    }
    let _ = op_id;
    Ok(out)
}
/// Makes selected faces planar by projecting their vertices onto the face's
/// best-fit (centroid + Newell normal) plane (Blender BMesh `planar_faces`).
pub fn planar_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    planar_faces_ex(mesh, sel, 1.0, 1, op_id)
}

/// Planar faces with blend factor and iterations (audit A19 residual;
/// Blender bmo_planar_faces factor + iterations): each iteration
/// accumulates the per-face plane projections of every selected
/// vertex and applies their average, so a vertex shared by several
/// selected faces is not overwritten sequentially by the last face.
/// Factor 0 is a no-op; invalid factor/iterations error explicitly.
pub fn planar_faces_ex(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    factor: f64,
    iterations: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !factor.is_finite() || !(0.0..=1.0).contains(&factor) {
        return Err(format!(
            "[CHECK] planar_faces factor must be finite and within 0..=1 (got {factor})"
        ));
    }
    if iterations == 0 {
        return Err("[CHECK] planar_faces iterations must be at least 1".into());
    }
    if iterations > 64 {
        return Err(format!(
            "[CHECK] planar_faces iterations {iterations} exceeds maximum 64"
        ));
    }
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    if factor == 0.0 || selected.is_empty() {
        let _ = op_id;
        return Ok(mesh.clone());
    }
    let mut out = mesh.clone();
    for _ in 0..iterations {
        let mut sum: BTreeMap<usize, Vec3> = BTreeMap::new();
        let mut cnt: BTreeMap<usize, usize> = BTreeMap::new();
        for &fi in &selected {
            let face = &out.faces[fi];
            if face.verts.len() < 3 {
                continue;
            }
            let centroid = face
                .verts
                .iter()
                .fold(Vec3::ZERO, |acc, &vi| acc + out.verts[vi])
                * (1.0 / face.verts.len() as f64);
            let n = op_face_normal(&out, face);
            for &vi in &face.verts {
                let p = out.verts[vi];
                let target = p - n * ((p - centroid).dot(n));
                *sum.entry(vi).or_insert(Vec3::ZERO) += target;
                *cnt.entry(vi).or_insert(0) += 1;
            }
        }
        for (vi, s) in sum {
            let avg = s * (1.0 / cnt[&vi] as f64);
            let cur = out.verts[vi];
            out.verts[vi] = cur + (avg - cur) * factor;
        }
    }
    let _ = op_id;
    Ok(out)
}
/// Offsets edge loops outward in their face planes by `dist` from the loop
/// centroid (Blender BMesh `offset_edgeloops`; delegates to [`offset_edgeloops_ex`]).
pub fn offset_edgeloops(
    mesh: &PolyMesh,
    loops: &[Vec<usize>],
    dist: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    offset_edgeloops_ex(mesh, loops, dist, 1.0, op_id)
}

/// Checked `offset_edgeloops` with blend factor (`0..=1`, audit A19).
pub fn offset_edgeloops_ex(
    mesh: &PolyMesh,
    loops: &[Vec<usize>],
    dist: f64,
    factor: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !dist.is_finite() || !factor.is_finite() || !(0.0..=1.0).contains(&factor) {
        return Err(format!(
            "[CHECK] offset_edgeloops dist ({dist}) must be finite and factor ({factor}) in 0..=1"
        ));
    }
    let normals = mesh.compute_corner_normals();
    let mut out = mesh.clone();
    out.clear_surfaces();
    for loop_verts in loops {
        if loop_verts.len() < 3 {
            return Err("[CHECK] offset_edgeloops loop needs at least 3 verts".into());
        }
        let centroid = loop_verts
            .iter()
            .fold(Vec3::ZERO, |acc, &vi| acc + out.verts[vi])
            * (1.0 / loop_verts.len() as f64);
        for &vi in loop_verts {
            if vi >= out.verts.len() {
                return Err(format!("[CHECK] offset_edgeloops index {vi} out of range"));
            }
            let mut sum = Vec3::ZERO;
            for (fi, face) in out.faces.iter().enumerate() {
                if face.verts.contains(&vi) {
                    for (ci, &v) in face.verts.iter().enumerate() {
                        if v == vi {
                            sum = sum + normals[fi][ci];
                        }
                    }
                }
            }
            let n = if sum.len() > 1e-15 {
                sum.normalized()
            } else {
                Vec3::Z
            };
            let radial = out.verts[vi] - centroid;
            let in_plane = radial - n * radial.dot(n);
            if in_plane.len() > 1e-15 {
                out.verts[vi] = out.verts[vi] + in_plane.normalized() * (dist * factor);
            }
        }
    }
    let _ = op_id;
    Ok(out)
}
/// Laplacian-relaxes loop vertices toward their loop-edge midpoints
/// (Blender BMesh `relax_edge_loops`; delegates to [`relax_edge_loops_ex`]).
pub fn relax_edge_loops(
    mesh: &PolyMesh,
    loops: &[Vec<usize>],
    iterations: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    relax_edge_loops_ex(mesh, loops, iterations, 1.0, true, op_id)
}

/// Checked `relax_edge_loops` with blend factor and `closed` flag (audit A19):
/// open chains pin endpoints so boundary ends stay anchored like Blender LoopTools.
pub fn relax_edge_loops_ex(
    mesh: &PolyMesh,
    loops: &[Vec<usize>],
    iterations: usize,
    factor: f64,
    closed: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !factor.is_finite() || !(0.0..=1.0).contains(&factor) {
        return Err(format!(
            "[CHECK] relax_edge_loops factor must be finite and within 0..=1 (got {factor})"
        ));
    }
    if iterations == 0 || iterations > 64 {
        return Err(format!(
            "[CHECK] relax_edge_loops iterations {iterations} must be in 1..=64"
        ));
    }
    let mut out = mesh.clone();
    out.clear_surfaces();
    for loop_verts in loops {
        if loop_verts.len() < 3 {
            return Err("[CHECK] relax_edge_loops loop needs at least 3 verts".into());
        }
        for &vi in loop_verts {
            if vi >= out.verts.len() {
                return Err(format!("[CHECK] relax_edge_loops index {vi} out of range"));
            }
        }
        for _ in 0..iterations {
            let orig: Vec<Vec3> = loop_verts.iter().map(|&vi| out.verts[vi]).collect();
            let n = orig.len();
            for (i, &vi) in loop_verts.iter().enumerate() {
                if !closed && (i == 0 || i == n - 1) {
                    continue;
                }
                let prev = orig[(i + n - 1) % n];
                let next = orig[(i + 1) % n];
                let mid = (prev + next) * 0.5;
                out.verts[vi] = orig[i] + (mid - orig[i]) * factor;
            }
        }
    }
    let _ = op_id;
    Ok(out)
}
/// Redistributes loop vertices evenly along a loop polyline by arc length
/// (Blender BMesh `space_edge_loops_evenly`; delegates to [`space_edge_loops_evenly_ex`]).
pub fn space_edge_loops_evenly(
    mesh: &PolyMesh,
    loops: &[Vec<usize>],
    op_id: u32,
) -> Result<PolyMesh, String> {
    space_edge_loops_evenly_ex(mesh, loops, 1.0, true, op_id)
}

/// Checked `space_edge_loops_evenly` with blend factor and `closed` flag (audit A19).
pub fn space_edge_loops_evenly_ex(
    mesh: &PolyMesh,
    loops: &[Vec<usize>],
    factor: f64,
    closed: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !factor.is_finite() || !(0.0..=1.0).contains(&factor) {
        return Err(format!(
            "[CHECK] space_edge_loops_evenly factor must be finite and within 0..=1 (got {factor})"
        ));
    }
    let mut out = mesh.clone();
    out.clear_surfaces();
    for loop_verts in loops {
        if loop_verts.len() < 3 {
            return Err("[CHECK] space_edge_loops_evenly loop needs at least 3 verts".into());
        }
        for &vi in loop_verts {
            if vi >= out.verts.len() {
                return Err(format!("[CHECK] space_edge_loops_evenly index {vi} out of range"));
            }
        }
        let pts: Vec<Vec3> = loop_verts.iter().map(|&vi| out.verts[vi]).collect();
        let n = pts.len();
        let seg_count = if closed { n } else { n - 1 };
        let seg_lens: Vec<f64> = (0..seg_count)
            .map(|i| (pts[(i + 1) % n] - pts[i]).len())
            .collect();
        let total: f64 = seg_lens.iter().sum();
        if total <= 1e-15 {
            continue;
        }
        let step = total / seg_count as f64;
        let mut targets: Vec<Vec3> = Vec::with_capacity(n);
        let mut seg = 0usize;
        let mut seg_start = 0.0f64;
        for k in 0..n {
            if !closed && k == n - 1 {
                targets.push(pts[n - 1]);
                continue;
            }
            let target = k as f64 * step;
            while seg + 1 < seg_count && seg_start + seg_lens[seg] < target {
                seg_start += seg_lens[seg];
                seg += 1;
            }
            let seg_len = seg_lens[seg].max(1e-15);
            let t = ((target - seg_start) / seg_len).clamp(0.0, 1.0);
            targets.push(pts[seg] + (pts[(seg + 1) % n] - pts[seg]) * t);
        }
        for (i, &vi) in loop_verts.iter().enumerate() {
            out.verts[vi] = pts[i] + (targets[i] - pts[i]) * factor;
        }
    }
    let _ = op_id;
    Ok(out)
}
/// Snaps ordered vertices onto the nearest points of an annotation polyline
/// (Blender BMesh `fit_edge_loops_to_annotation`; annotation strokes are
/// passed as plain points in this headless model — there is no annotation
/// datablock).
pub fn fit_edge_loops_to_annotation(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    annotation: &[Vec3],
    op_id: u32,
) -> Result<PolyMesh, String> {
    if annotation.len() < 2 {
        return Err("[CHECK] fit_edge_loops_to_annotation needs at least 2 annotation points".into());
    }
    let mut out = mesh.clone();
    for &vi in vert_indices {
        if vi >= out.verts.len() {
            return Err(format!("[CHECK] fit_edge_loops_to_annotation index {vi} out of range"));
        }
        let p = out.verts[vi];
        let mut best: Option<(f64, Vec3)> = None;
        for seg in annotation.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            let ab = b - a;
            let len2 = ab.len_sq();
            let t = if len2 > 1e-24 {
                ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let cp = a + ab * t;
            let d = (p - cp).len();
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, cp));
            }
        }
        if let Some((_, cp)) = best {
            out.verts[vi] = cp;
        }
    }
    let _ = op_id;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nonplanar_quad() -> PolyMesh {
        let mut mesh = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(2.0, 2.0, 0.0),
            Vec3::new(0.0, 2.0, 1.0),
        ] {
            mesh.add_vert(v);
        }
        mesh.faces
            .push(Face::new(smallvec::smallvec![0, 1, 2, 3], 1, 1));
        mesh
    }

    fn plane_distances(mesh: &PolyMesh) -> Vec<f64> {
        // Best-fit plane of the ORIGINAL quad (centroid + Newell normal).
        let orig = nonplanar_quad();
        let face = &orig.faces[0];
        let centroid = face
            .verts
            .iter()
            .fold(Vec3::ZERO, |acc, &vi| acc + orig.verts[vi])
            * 0.25;
        let n = op_face_normal(&orig, face);
        mesh.verts.iter().map(|v| (*v - centroid).dot(n)).collect()
    }

    #[test]
    fn planar_faces_ex_factor_and_iterations() {
        // Audit A19 residual: planar_faces had no factor/iterations and
        // overwrote shared verts sequentially per face.
        let mesh = nonplanar_quad();
        let before = plane_distances(&mesh);
        assert!(before.iter().any(|d| d.abs() > 0.1), "fixture is non-planar: {before:?}");

        let half = planar_faces_ex(&mesh, &FaceSelector::All, 0.5, 1, 7).unwrap();
        let half_d = plane_distances(&half);
        for (b, h) in before.iter().zip(&half_d) {
            assert!((h - 0.5 * b).abs() < 1e-9, "factor 0.5 halves distance: {b} -> {h}");
        }

        let none = planar_faces_ex(&mesh, &FaceSelector::All, 0.0, 4, 7).unwrap();
        assert!(
            none.verts.iter().zip(&mesh.verts).all(|(a, b)| a.x == b.x && a.y == b.y && a.z == b.z),
            "factor 0 is a no-op"
        );

        let flat = planar_faces_ex(&mesh, &FaceSelector::All, 1.0, 2, 7).unwrap();
        for d in plane_distances(&flat) {
            assert!(d.abs() < 1e-9, "factor 1 iterations>=1 reaches the plane: {d}");
        }

        assert!(planar_faces_ex(&mesh, &FaceSelector::All, -0.1, 1, 7).is_err());
        assert!(planar_faces_ex(&mesh, &FaceSelector::All, 1.1, 1, 7).is_err());
        assert!(planar_faces_ex(&mesh, &FaceSelector::All, f64::NAN, 1, 7).is_err());
        assert!(planar_faces_ex(&mesh, &FaceSelector::All, 1.0, 0, 7).is_err());
        assert!(planar_faces_ex(&mesh, &FaceSelector::All, 1.0, 65, 7).is_err());
    }

    #[test]
    fn flatten_and_circularize_ex_factor() {
        // Audit A19 residual: flatten/circularize projected fully in
        // one shot with no blend factor.
        let mesh = nonplanar_quad();
        let half_flat = flatten_verts_ex(&mesh, &[3], Vec3::Z, 0.0, 0.5, 7).unwrap();
        assert!((half_flat.verts[3].z - 0.5).abs() < 1e-12, "flatten factor 0.5 halves z: {}", half_flat.verts[3].z);
        let no_flat = flatten_verts_ex(&mesh, &[3], Vec3::Z, 0.0, 0.0, 7).unwrap();
        assert_eq!(no_flat.verts[3].z, 1.0);
        assert!(flatten_verts_ex(&mesh, &[3], Vec3::Z, 0.0, 1.5, 7).is_err());
        assert!(flatten_verts_ex(&mesh, &[3], Vec3::Z, 0.0, f64::NAN, 7).is_err());

        let half_circ = circularize_verts_ex(&mesh, &[1], Vec3::ZERO, Vec3::Z, 1.0, 0.5, 7).unwrap();
        assert!((half_circ.verts[1].x - 1.5).abs() < 1e-12 && half_circ.verts[1].y.abs() < 1e-12, "circularize factor 0.5: {:?}", half_circ.verts[1]);
        let no_circ = circularize_verts_ex(&mesh, &[1], Vec3::ZERO, Vec3::Z, 1.0, 0.0, 7).unwrap();
        assert!(no_circ.verts[1].x == mesh.verts[1].x && no_circ.verts[1].y == mesh.verts[1].y && no_circ.verts[1].z == mesh.verts[1].z);
        assert!(circularize_verts_ex(&mesh, &[1], Vec3::ZERO, Vec3::Z, 1.0, -0.5, 7).is_err());
    }
}
