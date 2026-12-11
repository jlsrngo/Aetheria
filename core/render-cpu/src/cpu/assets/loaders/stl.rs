//! Binary & ASCII `.stl` loader.
use crate::ir::{Mesh, Scene, SceneObject, Vec3};

// ─────────────────────────────────────────────────────────────────────────────
// Binary & ASCII `.stl` Loader
// ─────────────────────────────────────────────────────────────────────────────

pub fn load_stl(scene: &mut Scene, bytes: &[u8], alias: &str) -> Result<Vec<usize>, String> {
    let mut mesh = Mesh {
        name: alias.into(),
        ..Mesh::default()
    };
    let is_binary = bytes.len() >= 84 && {
        let count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        84 + count * 50 == bytes.len()
    };

    if is_binary {
        let count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        mesh.positions.reserve(count * 3);
        mesh.normals.reserve(count * 3);
        mesh.indices.reserve(count);
        for t in 0..count {
            let o = 84 + t * 50;
            let rd = |off: usize| {
                f32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
            };
            let v0 = Vec3::new(rd(o + 12), rd(o + 16), rd(o + 20));
            let v1 = Vec3::new(rd(o + 24), rd(o + 28), rd(o + 32));
            let v2 = Vec3::new(rd(o + 36), rd(o + 40), rd(o + 44));
            let fn_ = (v1 - v0).cross(v2 - v0).normalize();
            let base = mesh.positions.len() as u32;
            mesh.positions.extend_from_slice(&[v0, v1, v2]);
            mesh.normals.extend_from_slice(&[fn_, fn_, fn_]);
            mesh.indices.push([base, base + 1, base + 2]);
            mesh.tri_materials.push(0);
        }
    } else {
        let text = std::str::from_utf8(bytes).map_err(|_| "stl: invalid ascii utf8")?;
        let mut tri_v = Vec::with_capacity(3);
        for line in text.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("vertex ") {
                let mut it = rest.split_whitespace();
                let x: f32 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                let y: f32 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                let z: f32 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                tri_v.push(Vec3::new(x, y, z));
                if tri_v.len() == 3 {
                    let fn_ = (tri_v[1] - tri_v[0]).cross(tri_v[2] - tri_v[0]).normalize();
                    let base = mesh.positions.len() as u32;
                    mesh.positions.extend_from_slice(&tri_v);
                    mesh.normals.extend_from_slice(&[fn_, fn_, fn_]);
                    mesh.indices.push([base, base + 1, base + 2]);
                    mesh.tri_materials.push(0);
                    tri_v.clear();
                }
            }
        }
    }
    if mesh.indices.is_empty() {
        return Err("stl: no triangles found".into());
    }
    let m_idx = scene.add_mesh(mesh);
    Ok(vec![scene.add_object(SceneObject::new(0, alias, m_idx))])
}
