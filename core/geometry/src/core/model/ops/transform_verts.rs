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
    if !(radius.is_finite() && radius >= 0.0) {
        return Err("[CHECK] circularize radius must be finite and >= 0".into());
    }
    let axis_u = if axis.len() > 1e-15 {
        axis.normalized()
    } else {
        return Err("[CHECK] circularize axis cannot be zero".into());
    };
    let mut out = mesh.clone();
    for &vi in vert_indices {
        if vi >= out.verts.len() {
            return Err(format!("[CHECK] circularize_verts index {vi} out of range"));
        }
        let rel = out.verts[vi] - center;
        let axial = rel.dot(axis_u);
        let radial = rel - axis_u * axial;
        if radial.len() > 1e-15 {
            out.verts[vi] = center + axis_u * axial + radial.normalized() * radius;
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
    if !normal.x.is_finite() || !normal.y.is_finite() || !normal.z.is_finite() || !offset.is_finite() {
        return Err("[CHECK] flatten_verts normal and offset must be finite".into());
    }
    if normal.len() <= 1e-15 {
        return Err("[CHECK] flatten_verts normal cannot be zero".into());
    }
    let n = normal.normalized();
    let mut out = mesh.clone();
    for &vi in vert_indices {
        if vi >= out.verts.len() {
            return Err(format!("[CHECK] flatten_verts index {vi} out of range"));
        }
        let signed = out.verts[vi].dot(n) - offset;
        out.verts[vi] = out.verts[vi] - n * signed;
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
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    for &fi in &selected {
        let face = mesh.faces[fi].clone();
        if face.verts.len() < 3 {
            continue;
        }
        let centroid = face
            .verts
            .iter()
            .fold(Vec3::ZERO, |acc, &vi| acc + mesh.verts[vi])
            * (1.0 / face.verts.len() as f64);
        let n = op_face_normal(mesh, &face);
        for &vi in &face.verts {
            let signed = (out.verts[vi] - centroid).dot(n);
            out.verts[vi] = out.verts[vi] - n * signed;
        }
    }
    let _ = op_id;
    Ok(out)
}
/// Offsets edge loops outward in their face planes by `dist` from the loop
/// centroid (Blender BMesh `offset_edgeloops`; approximation: radial offset
/// in the average face plane of each vertex).
pub fn offset_edgeloops(
    mesh: &PolyMesh,
    loops: &[Vec<usize>],
    dist: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let normals = mesh.compute_corner_normals();
    let mut out = mesh.clone();
    for loop_verts in loops {
        if loop_verts.len() < 3 {
            return Err("[CHECK] offset_edgeloops loop needs at least 3 verts".into());
        }
        let centroid = loop_verts
            .iter()
            .fold(Vec3::ZERO, |acc, &vi| acc + out.verts[vi])
            * (1.0 / loop_verts.len() as f64);
        // Average vertex normal over faces touching each loop vertex.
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
                out.verts[vi] = out.verts[vi] + in_plane.normalized() * dist;
            }
        }
    }
    let _ = op_id;
    Ok(out)
}
/// Laplacian-relaxes loop vertices toward their loop-edge midpoints
/// (Blender BMesh `relax_edge_loops`).
pub fn relax_edge_loops(
    mesh: &PolyMesh,
    loops: &[Vec<usize>],
    iterations: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut out = mesh.clone();
    let iters = iterations.clamp(1, 64);
    for loop_verts in loops {
        if loop_verts.len() < 3 {
            return Err("[CHECK] relax_edge_loops loop needs at least 3 verts".into());
        }
        for &vi in loop_verts {
            if vi >= out.verts.len() {
                return Err(format!("[CHECK] relax_edge_loops index {vi} out of range"));
            }
        }
        for _ in 0..iters {
            let orig: Vec<Vec3> = loop_verts.iter().map(|&vi| out.verts[vi]).collect();
            let n = orig.len();
            for (i, &vi) in loop_verts.iter().enumerate() {
                let prev = orig[(i + n - 1) % n];
                let next = orig[(i + 1) % n];
                let mid = (prev + next) * 0.5;
                out.verts[vi] = mid;
            }
        }
    }
    let _ = op_id;
    Ok(out)
}
/// Redistributes loop vertices evenly along the closed loop polyline by
/// arc length, preserving order (Blender BMesh `space_edge_loops_evenly`).
pub fn space_edge_loops_evenly(
    mesh: &PolyMesh,
    loops: &[Vec<usize>],
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut out = mesh.clone();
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
        let seg_lens: Vec<f64> = (0..n).map(|i| (pts[(i + 1) % n] - pts[i]).len()).collect();
        let total: f64 = seg_lens.iter().sum();
        if total <= 1e-15 {
            continue;
        }
        let step = total / n as f64;
        let mut targets: Vec<Vec3> = Vec::with_capacity(n);
        let mut seg = 0usize;
        let mut seg_start = 0.0f64;
        for k in 0..n {
            let target = k as f64 * step;
            while seg < n - 1 && seg_start + seg_lens[seg] < target {
                seg_start += seg_lens[seg];
                seg += 1;
            }
            let seg_len = seg_lens[seg].max(1e-15);
            let t = ((target - seg_start) / seg_len).clamp(0.0, 1.0);
            targets.push(pts[seg] + (pts[(seg + 1) % n] - pts[seg]) * t);
        }
        for (i, &vi) in loop_verts.iter().enumerate() {
            out.verts[vi] = targets[i];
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
