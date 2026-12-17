//! Data-transfer modifiers (UV project/warp, shape keys, mesh cache).
use crate::core::math::Vec3;
use crate::core::PolyMesh;

pub(crate) fn apply_uv_project(mesh: &PolyMesh, scale: f64, offset: [f64; 2]) -> PolyMesh {
    let mut out = mesh.clone();
    for face in &mut out.faces {
        face.uvs = face
            .verts
            .iter()
            .map(|&vi| {
                let v = mesh.verts[vi];
                [
                    (v.x * scale + offset[0]) as f32,
                    (v.y * scale + offset[1]) as f32,
                ]
            })
            .collect();
    }
    out
}

pub(crate) fn apply_shape_key(
    mesh: &PolyMesh,
    target: &PolyMesh,
    factor: f64,
) -> Result<PolyMesh, String> {
    if target.verts.len() != mesh.verts.len() {
        return Err(format!(
            "[CHECK] ShapeKey target vertex count {} != base {}",
            target.verts.len(),
            mesh.verts.len()
        ));
    }
    let f = factor.clamp(0.0, 1.0);
    let mut out = mesh.clone();
    for (v, t) in out.verts.iter_mut().zip(target.verts.iter()) {
        *v = *v + (*t - *v) * f;
    }
    Ok(out)
}

pub(crate) fn apply_data_transfer(mesh: &PolyMesh, source: &PolyMesh) -> PolyMesh {
    let mut out = mesh.clone();
    let has_src_uvs = source.faces.iter().any(|f| f.uvs.len() == f.verts.len() && !f.uvs.is_empty());
    let has_src_colors = source
        .faces
        .iter()
        .any(|f| f.colors.len() == f.verts.len() && !f.colors.is_empty());
    let has_src_mats = !source.materials.is_empty() || source.faces.iter().any(|f| f.mat_id != 0);

    // Precompute source triangle boxes & vertices once for fast AABB-pruned lookup.
    struct SrcTri {
        sfi: usize,
        c: [usize; 3],
        p: [Vec3; 3],
        bmin: Vec3,
        bmax: Vec3,
    }
    let mut src_tris: Vec<SrcTri> = Vec::with_capacity(source.faces.len() * 2);
    for (sfi, sface) in source.faces.iter().enumerate() {
        let m = sface.verts.len();
        if m < 3 {
            continue;
        }
        let p0 = source.verts[sface.verts[0]];
        for k in 1..m - 1 {
            let p1 = source.verts[sface.verts[k]];
            let p2 = source.verts[sface.verts[k + 1]];
            let bmin = p0.min(p1).min(p2);
            let bmax = p0.max(p1).max(p2);
            src_tris.push(SrcTri {
                sfi,
                c: [0, k, k + 1],
                p: [p0, p1, p2],
                bmin,
                bmax,
            });
        }
    }
    if src_tris.is_empty() {
        return out;
    }

    let closest_on_source = |q: Vec3| -> (usize, [usize; 3], [f64; 3]) {
        let mut best_d2 = f64::INFINITY;
        let mut best = (src_tris[0].sfi, src_tris[0].c, [1.0, 0.0, 0.0]);
        for st in &src_tris {
            // Exact point-to-AABB lower bound pruning.
            let clamped = Vec3::new(
                q.x.clamp(st.bmin.x, st.bmax.x),
                q.y.clamp(st.bmin.y, st.bmax.y),
                q.z.clamp(st.bmin.z, st.bmax.z),
            );
            if (q - clamped).len_sq() >= best_d2 {
                continue;
            }
            let (pt, bary) = closest_point_on_tri(q, st.p[0], st.p[1], st.p[2]);
            let d2 = (q - pt).len_sq();
            if d2 < best_d2 {
                best_d2 = d2;
                best = (st.sfi, st.c, bary);
            }
        }
        best
    };

    // Prepare destination UV and color layers matching `source.uv_layers` / `source.color_layers`.
    fn transfer_named_layers<T: Copy>(
        out_mesh: &PolyMesh,
        source: &PolyMesh,
        src_layers: &std::collections::BTreeMap<String, Vec<Vec<T>>>,
        closest_on_source: &dyn Fn(Vec3) -> (usize, [usize; 3], [f64; 3]),
        interp: fn(T, T, T, [f64; 3]) -> T,
        fallback: T,
    ) -> std::collections::BTreeMap<String, Vec<Vec<T>>> {
        let mut dst = std::collections::BTreeMap::new();
        for (lname, src_layer) in src_layers {
            let mut layer_faces: Vec<Vec<T>> = Vec::with_capacity(out_mesh.faces.len());
            for face in &out_mesh.faces {
                let mut row = Vec::with_capacity(face.verts.len());
                for &vi in &face.verts {
                    let (sfi, c, bary) = closest_on_source(out_mesh.verts[vi]);
                    let val = if let Some(s_vals) = src_layer.get(sfi) {
                        if s_vals.len() == source.faces[sfi].verts.len() && !s_vals.is_empty() {
                            interp(s_vals[c[0]], s_vals[c[1]], s_vals[c[2]], bary)
                        } else {
                            fallback
                        }
                    } else {
                        fallback
                    };
                    row.push(val);
                }
                layer_faces.push(row);
            }
            dst.insert(lname.clone(), layer_faces);
        }
        dst
    }
    out.uv_layers = transfer_named_layers(
        &out,
        source,
        &source.uv_layers,
        &closest_on_source,
        interp_uv3,
        [0.0, 0.0],
    );
    if out.active_uv_layer.is_none() {
        out.active_uv_layer = source.active_uv_layer.clone();
    }
    out.color_layers = transfer_named_layers(
        &out,
        source,
        &source.color_layers,
        &closest_on_source,
        interp_color3,
        [1.0, 1.0, 1.0, 1.0],
    );
    if out.active_color_layer.is_none() {
        out.active_color_layer = source.active_color_layer.clone();
    }

    for (fi, face) in out.faces.iter_mut().enumerate() {
        let m = face.verts.len();
        if m == 0 {
            continue;
        }
        let mut colors = Vec::with_capacity(m);
        let mut uvs = Vec::with_capacity(m);
        for &vi in &face.verts {
            let (sfi, c, bary) = closest_on_source(mesh.verts[vi]);
            let sface = &source.faces[sfi];
            if has_src_colors && sface.colors.len() == sface.verts.len() && !sface.colors.is_empty() {
                colors.push(interp_color3(
                    sface.colors[c[0]],
                    sface.colors[c[1]],
                    sface.colors[c[2]],
                    bary,
                ));
            } else {
                colors.push(sface.colors.first().copied().unwrap_or([1.0, 1.0, 1.0, 1.0]));
            }
            if has_src_uvs && sface.uvs.len() == sface.verts.len() && !sface.uvs.is_empty() {
                uvs.push(interp_uv3(sface.uvs[c[0]], sface.uvs[c[1]], sface.uvs[c[2]], bary));
            }
        }
        face.colors = colors;
        if has_src_uvs && uvs.len() == m {
            face.uvs = uvs;
        }
        if has_src_mats {
            let centroid = mesh.faces[fi]
                .verts
                .iter()
                .fold(Vec3::ZERO, |acc, &vi| acc + mesh.verts[vi])
                * (1.0 / m as f64);
            let (sfi, _, _) = closest_on_source(centroid);
            face.mat_id = source.faces[sfi].mat_id;
        }
    }
    if has_src_mats && out.materials.is_empty() && !source.materials.is_empty() {
        out.materials = source.materials.clone();
    }
    out
}

/// Transfers per-vertex scalar weights (`source_weights`, aligned with
/// `source.verts`) onto `target_verts` via barycentric closest-triangle
/// projection (Blender DataTransfer `VGROUP_WEIGHTS` semantics).
#[cfg(test)]
pub(crate) fn apply_data_transfer_weights(
    target_verts: &[Vec3],
    source: &PolyMesh,
    source_weights: &[f64],
) -> Vec<f64> {
    if target_verts.is_empty() || source.faces.is_empty() || source_weights.len() != source.verts.len() {
        return vec![0.0; target_verts.len()];
    }
    target_verts
        .iter()
        .map(|&q| {
            let mut best_d2 = f64::INFINITY;
            let mut best_w = 0.0f64;
            for sface in &source.faces {
                let m = sface.verts.len();
                if m < 3 {
                    continue;
                }
                let i0 = sface.verts[0];
                for k in 1..m - 1 {
                    let i1 = sface.verts[k];
                    let i2 = sface.verts[k + 1];
                    let (pt, bary) = closest_point_on_tri(
                        q,
                        source.verts[i0],
                        source.verts[i1],
                        source.verts[i2],
                    );
                    let d2 = (q - pt).len_sq();
                    if d2 < best_d2 {
                        best_d2 = d2;
                        best_w = bary[0] * source_weights[i0]
                            + bary[1] * source_weights[i1]
                            + bary[2] * source_weights[i2];
                    }
                }
            }
            best_w
        })
        .collect()
}

fn closest_point_on_tri(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f64; 3]) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3).max(1e-18);
        return (a + ab * v, [1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6).max(1e-18);
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1e-18);
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc).max(1e-18);
    let v = vb * denom;
    let w = vc * denom;
    let u = 1.0 - v - w;
    (a + ab * v + ac * w, [u, v, w])
}

#[inline]
fn interp_color3(c0: [f32; 4], c1: [f32; 4], c2: [f32; 4], b: [f64; 3]) -> [f32; 4] {
    let (u, v, w) = (b[0] as f32, b[1] as f32, b[2] as f32);
    [
        c0[0] * u + c1[0] * v + c2[0] * w,
        c0[1] * u + c1[1] * v + c2[1] * w,
        c0[2] * u + c1[2] * v + c2[2] * w,
        c0[3] * u + c1[3] * v + c2[3] * w,
    ]
}

#[inline]
fn interp_uv3(t0: [f32; 2], t1: [f32; 2], t2: [f32; 2], b: [f64; 3]) -> [f32; 2] {
    let (u, v, w) = (b[0] as f32, b[1] as f32, b[2] as f32);
    [t0[0] * u + t1[0] * v + t2[0] * w, t0[1] * u + t1[1] * v + t2[1] * w]
}

pub(crate) fn apply_mesh_cache(
    mesh: &PolyMesh,
    path: &str,
    frame: usize,
) -> Result<PolyMesh, String> {
    let bytes = std::fs::read(path)
        .map_err(|e| format!("[CHECK] MeshCache read '{path}' failed: {e}"))?;
    let positions: Vec<[f64; 3]> = if bytes.starts_with(b"POINTCACHE2\0") {
        parse_pc2_frame(&bytes, path, frame)?
    } else if is_mdd_cache(&bytes, path) {
        parse_mdd_frame(&bytes, path, frame)?
    } else {
        let text = std::str::from_utf8(&bytes)
            .map_err(|e| format!("[CHECK] MeshCache read '{path}' UTF-8 decode failed: {e}"))?;
        let value: serde_json::Value = serde_json::from_str(text)
            .map_err(|e| format!("[CHECK] MeshCache parse '{path}' failed: {e}"))?;
        // Accept either {"frames": [[[x,y,z],...], ...]} or a bare [[x,y,z],...] single frame.
        let frames: Vec<Vec<[f64; 3]>> =
            if let Some(arr) = value.get("frames").and_then(|f| f.as_array()) {
                let mut out = Vec::with_capacity(arr.len());
                for (fi, frame_val) in arr.iter().enumerate() {
                    let Some(points) = frame_val.as_array() else {
                        return Err(format!("[CHECK] MeshCache frame {fi} is not an array"));
                    };
                    let mut pts = Vec::with_capacity(points.len());
                    for p in points {
                        let Some(xyz) = p.as_array() else {
                            return Err(format!("[CHECK] MeshCache frame {fi} point is not [x,y,z]"));
                        };
                        if xyz.len() != 3 {
                            return Err(format!(
                                "[CHECK] MeshCache frame {fi} point must have 3 components"
                            ));
                        }
                        pts.push([
                            xyz[0]
                                .as_f64()
                                .ok_or("[CHECK] MeshCache coordinate is not a number")?,
                            xyz[1]
                                .as_f64()
                                .ok_or("[CHECK] MeshCache coordinate is not a number")?,
                            xyz[2]
                                .as_f64()
                                .ok_or("[CHECK] MeshCache coordinate is not a number")?,
                        ]);
                    }
                    out.push(pts);
                }
                out
            } else if let Some(points) = value.as_array() {
                let mut pts = Vec::with_capacity(points.len());
                for p in points {
                    let Some(xyz) = p.as_array() else {
                        return Err("[CHECK] MeshCache point is not [x,y,z]".into());
                    };
                    if xyz.len() != 3 {
                        return Err("[CHECK] MeshCache point must have 3 components".into());
                    }
                    pts.push([
                        xyz[0]
                            .as_f64()
                            .ok_or("[CHECK] MeshCache coordinate is not a number")?,
                        xyz[1]
                            .as_f64()
                            .ok_or("[CHECK] MeshCache coordinate is not a number")?,
                        xyz[2]
                            .as_f64()
                            .ok_or("[CHECK] MeshCache coordinate is not a number")?,
                    ]);
                }
                vec![pts]
            } else {
                return Err("[CHECK] MeshCache file must contain a frames array or point array".into());
            };
        let Some(pos) = frames.get(frame) else {
            return Err(format!(
                "[CHECK] MeshCache frame {frame} out of range ({} frames)",
                frames.len()
            ));
        };
        pos.clone()
    };
    if positions.len() != mesh.verts.len() {
        return Err(format!(
            "[CHECK] MeshCache frame {frame} has {} vertices, mesh has {}",
            positions.len(),
            mesh.verts.len()
        ));
    }
    let mut out = mesh.clone();
    for (v, p) in out.verts.iter_mut().zip(positions.iter()) {
        *v = Vec3::new(p[0], p[1], p[2]);
    }
    Ok(out)
}

fn is_mdd_cache(bytes: &[u8], path: &str) -> bool {
    if path.to_ascii_lowercase().ends_with(".mdd") {
        return true;
    }
    if bytes.len() < 8 {
        return false;
    }
    let nf = i32::from_be_bytes(bytes[0..4].try_into().unwrap_or([0; 4]));
    let np = i32::from_be_bytes(bytes[4..8].try_into().unwrap_or([0; 4]));
    if nf <= 0 || np <= 0 {
        return false;
    }
    let expected = 8usize
        .saturating_add((nf as usize).saturating_mul(4))
        .saturating_add((nf as usize).saturating_mul(np as usize).saturating_mul(12));
    expected == bytes.len()
}

fn parse_mdd_frame(bytes: &[u8], path: &str, frame: usize) -> Result<Vec<[f64; 3]>, String> {
    if bytes.len() < 8 {
        return Err(format!("[CHECK] MeshCache .mdd '{path}' header truncated"));
    }
    let total_frames = i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let total_points = i32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if total_frames <= 0 || total_points < 0 {
        return Err(format!(
            "[CHECK] MeshCache .mdd '{path}' invalid header ({total_frames} frames, {total_points} points)"
        ));
    }
    let nf = total_frames as usize;
    let np = total_points as usize;
    if frame >= nf {
        return Err(format!(
            "[CHECK] MeshCache frame {frame} out of range ({nf} frames)"
        ));
    }
    let data_start = 8usize
        .checked_add(nf.checked_mul(4).ok_or("[CHECK] MeshCache .mdd size overflow")?)
        .ok_or("[CHECK] MeshCache .mdd size overflow")?;
    let frame_stride = np.checked_mul(12).ok_or("[CHECK] MeshCache .mdd frame overflow")?;
    let start = data_start
        .checked_add(frame.checked_mul(frame_stride).ok_or("[CHECK] MeshCache .mdd offset overflow")?)
        .ok_or("[CHECK] MeshCache .mdd offset overflow")?;
    let end = start.checked_add(frame_stride).ok_or("[CHECK] MeshCache .mdd offset overflow")?;
    if end > bytes.len() {
        return Err(format!(
            "[CHECK] MeshCache .mdd '{path}' truncated at frame {frame} (need {end} bytes, got {})",
            bytes.len()
        ));
    }
    let mut out = Vec::with_capacity(np);
    for chunk in bytes[start..end].chunks_exact(12) {
        let x = f32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as f64;
        let y = f32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as f64;
        let z = f32::from_be_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]) as f64;
        out.push([x, y, z]);
    }
    Ok(out)
}

fn parse_pc2_frame(bytes: &[u8], path: &str, frame: usize) -> Result<Vec<[f64; 3]>, String> {
    if bytes.len() < 32 {
        return Err(format!("[CHECK] MeshCache .pc2 '{path}' header truncated"));
    }
    let _version = i32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    let num_points = i32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let num_samples = i32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]);
    if num_points < 0 || num_samples <= 0 {
        return Err(format!(
            "[CHECK] MeshCache .pc2 '{path}' invalid header ({num_samples} samples, {num_points} points)"
        ));
    }
    let np = num_points as usize;
    let nf = num_samples as usize;
    if frame >= nf {
        return Err(format!(
            "[CHECK] MeshCache frame {frame} out of range ({nf} frames)"
        ));
    }
    let frame_stride = np.checked_mul(12).ok_or("[CHECK] MeshCache .pc2 frame overflow")?;
    let start = 32usize
        .checked_add(frame.checked_mul(frame_stride).ok_or("[CHECK] MeshCache .pc2 offset overflow")?)
        .ok_or("[CHECK] MeshCache .pc2 offset overflow")?;
    let end = start.checked_add(frame_stride).ok_or("[CHECK] MeshCache .pc2 offset overflow")?;
    if end > bytes.len() {
        return Err(format!(
            "[CHECK] MeshCache .pc2 '{path}' truncated at frame {frame} (need {end} bytes, got {})",
            bytes.len()
        ));
    }
    let mut out = Vec::with_capacity(np);
    for chunk in bytes[start..end].chunks_exact(12) {
        let x = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as f64;
        let y = f32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as f64;
        let z = f32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]) as f64;
        out.push([x, y, z]);
    }
    Ok(out)
}

pub(crate) fn apply_uv_warp(mesh: &PolyMesh, source: &PolyMesh) -> PolyMesh {
    // Average UV per source vertex (from face corners), fallback [0,0].
    let mut src_uv: Vec<[f32; 2]> = vec![[0.0, 0.0]; source.verts.len()];
    let mut counts = vec![0usize; source.verts.len()];
    for face in &source.faces {
        for (ci, &vi) in face.verts.iter().enumerate() {
            if let Some(uv) = face.uvs.get(ci) {
                src_uv[vi][0] += uv[0];
                src_uv[vi][1] += uv[1];
                counts[vi] += 1;
            }
        }
    }
    for (i, c) in counts.iter().enumerate() {
        if *c > 0 {
            src_uv[i][0] /= *c as f32;
            src_uv[i][1] /= *c as f32;
        }
    }
    let mut out = mesh.clone();
    for face in &mut out.faces {
        face.uvs = face
            .verts
            .iter()
            .map(|&vi| {
                let p = mesh.verts[vi];
                let mut best: Option<(f64, [f32; 2])> = None;
                for (si, sp) in source.verts.iter().enumerate() {
                    let d = (*sp - p).len();
                    if best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, src_uv[si]));
                    }
                }
                best.map(|(_, uv)| uv).unwrap_or([0.0, 0.0])
            })
            .collect();
    }
    out
}
