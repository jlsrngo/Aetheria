//! Wavefront `.obj` loader.
use crate::ir::{Mesh, Scene, SceneObject, Vec2, Vec3};

// ─────────────────────────────────────────────────────────────────────────────
// Wavefront `.obj` Loader
// ─────────────────────────────────────────────────────────────────────────────

pub fn load_obj(scene: &mut Scene, bytes: &[u8], alias: &str) -> Result<Vec<usize>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "obj: invalid utf8")?;
    let mut raw_v = Vec::<Vec3>::new();
    let mut raw_vn = Vec::<Vec3>::new();
    let mut raw_vt = Vec::<Vec2>::new();
    let mut mesh = Mesh {
        name: alias.into(),
        ..Mesh::default()
    };

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut it = line.split_whitespace();
        let Some(cmd) = it.next() else { continue };
        match cmd {
            "v" => {
                let x: f32 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                let y: f32 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                let z: f32 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                raw_v.push(Vec3::new(x, y, z));
            }
            "vn" => {
                let x: f32 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                let y: f32 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                let z: f32 = it.next().and_then(|s| s.parse().ok()).unwrap_or(1.0);
                raw_vn.push(Vec3::new(x, y, z).normalize());
            }
            "vt" => {
                let u: f32 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                let v: f32 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                raw_vt.push(Vec2::new(u, v));
            }
            "f" => {
                let mut face_verts = Vec::new();
                for tok in it {
                    let parts: Vec<&str> = tok.split('/').collect();
                    let vi = parse_obj_idx(parts[0], raw_v.len());
                    let Some(vi) = vi else { continue };
                    let ti = parts.get(1).and_then(|s| parse_obj_idx(s, raw_vt.len()));
                    let ni = parts.get(2).and_then(|s| parse_obj_idx(s, raw_vn.len()));
                    let out_i = mesh.positions.len() as u32;
                    mesh.positions.push(raw_v[vi]);
                    if let Some(ni) = ni {
                        mesh.normals.push(raw_vn[ni]);
                    }
                    if let Some(ti) = ti {
                        mesh.uvs.push(raw_vt[ti]);
                    }
                    face_verts.push(out_i);
                }
                for k in 1..face_verts.len().saturating_sub(1) {
                    mesh.indices
                        .push([face_verts[0], face_verts[k], face_verts[k + 1]]);
                    mesh.tri_materials.push(0);
                }
            }
            _ => {}
        }
    }
    if mesh.positions.is_empty() {
        return Err("obj: no vertices found".into());
    }
    if mesh.normals.len() != mesh.positions.len() {
        mesh.normals.clear();
    }
    if mesh.uvs.len() != mesh.positions.len() {
        mesh.uvs.clear();
    }
    let m_idx = scene.add_mesh(mesh);
    let obj = SceneObject::new(0, alias, m_idx);
    Ok(vec![scene.add_object(obj)])
}

fn parse_obj_idx(s: &str, len: usize) -> Option<usize> {
    if s.is_empty() {
        return None;
    }
    let i: isize = s.parse().ok()?;
    let idx = if i < 0 {
        (len as isize + i) as usize
    } else {
        (i - 1) as usize
    };
    if idx < len {
        Some(idx)
    } else {
        None
    }
}
