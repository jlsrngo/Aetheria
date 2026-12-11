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
    let src_colors: Vec<[f32; 4]> = source
        .faces
        .iter()
        .map(|f| f.colors.first().copied().unwrap_or([1.0, 1.0, 1.0, 1.0]))
        .collect();
    for (fi, face) in out.faces.iter_mut().enumerate() {
        let centroid = {
            let src_face = &mesh.faces[fi];
            src_face
                .verts
                .iter()
                .fold(Vec3::ZERO, |acc, &vi| acc + mesh.verts[vi])
                * (1.0 / src_face.verts.len().max(1) as f64)
        };
        let mut best: Option<(f64, usize)> = None;
        for (si, sface) in source.faces.iter().enumerate() {
            if sface.verts.len() < 3 {
                continue;
            }
            let sc = sface
                .verts
                .iter()
                .fold(Vec3::ZERO, |acc, &vi| acc + source.verts[vi])
                * (1.0 / sface.verts.len() as f64);
            let d = (sc - centroid).len();
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, si));
            }
        }
        let color = best
            .map(|(_, si)| src_colors[si])
            .unwrap_or([1.0, 1.0, 1.0, 1.0]);
        face.colors = vec![color; face.verts.len()];
    }
    out
}

pub(crate) fn apply_mesh_cache(
    mesh: &PolyMesh,
    path: &str,
    frame: usize,
) -> Result<PolyMesh, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("[CHECK] MeshCache read '{path}' failed: {e}"))?;
    let value: serde_json::Value = serde_json::from_str(&text)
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
                    let Somexyz = p.as_array();
                    let Some(xyz) = Somexyz else {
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
    let Some(positions) = frames.get(frame) else {
        return Err(format!(
            "[CHECK] MeshCache frame {frame} out of range ({} frames)",
            frames.len()
        ));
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
