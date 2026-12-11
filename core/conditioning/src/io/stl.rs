//! STL import and export.
use crate::io::prelude::*;

/// Parse binary OR ASCII `.stl` into a `Mesh`.
pub fn parse_stl(bytes: &[u8], name: impl Into<String>) -> Result<Mesh, String> {
    let name = name.into();
    // Detect binary STL: 80-byte header + u32 tri count + 50 bytes/tri matches length
    if bytes.len() >= 84 {
        let count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        if 84 + count * 50 == bytes.len() && count > 0 {
            let mut mesh = Mesh::new(name);
            mesh.verts.reserve(count * 3);
            mesh.tris.reserve(count);
            for i in 0..count {
                let base = 84 + i * 50 + 12; // skip 12-byte facet normal
                let v_base = mesh.verts.len();
                for k in 0..3 {
                    let o = base + k * 12;
                    let x = f32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]])
                        as f64;
                    let y = f32::from_le_bytes([
                        bytes[o + 4],
                        bytes[o + 5],
                        bytes[o + 6],
                        bytes[o + 7],
                    ]) as f64;
                    let z = f32::from_le_bytes([
                        bytes[o + 8],
                        bytes[o + 9],
                        bytes[o + 10],
                        bytes[o + 11],
                    ]) as f64;
                    mesh.verts.push(Vec3::new(x, y, z));
                }
                mesh.tris.push([v_base, v_base + 1, v_base + 2]);
            }
            return Ok(mesh);
        }
    }

    // Fallback: ASCII STL
    let txt = std::str::from_utf8(bytes).map_err(|_| "invalid STL binary/UTF-8")?;
    let mut mesh = Mesh::new(name);
    let mut tri_verts = Vec::with_capacity(3);
    for line in txt.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("vertex ") {
            let nums: Vec<f64> = rest
                .split_whitespace()
                .filter_map(|s| s.parse().ok())
                .collect();
            if nums.len() >= 3 {
                let idx = mesh.verts.len();
                mesh.verts.push(Vec3::new(nums[0], nums[1], nums[2]));
                tri_verts.push(idx);
                if tri_verts.len() == 3 {
                    mesh.tris.push([tri_verts[0], tri_verts[1], tri_verts[2]]);
                    tri_verts.clear();
                }
            }
        }
    }
    if mesh.tris.is_empty() {
        return Err("STL contained no triangles".into());
    }
    Ok(mesh)
}

/// Export binary `.stl` for `mesh`.
pub fn export_stl_binary(mesh: &Mesh) -> Vec<u8> {
    let mut out = Vec::with_capacity(84 + mesh.tris.len() * 50);
    let mut header = [0u8; 80];
    let tag = b"hullyeah pure-Rust binary STL";
    header[..tag.len()].copy_from_slice(tag);
    out.extend_from_slice(&header);
    out.extend_from_slice(&(mesh.tris.len() as u32).to_le_bytes());
    for &t in &mesh.tris {
        let n = mesh.tri_normal(t);
        for c in [n.x, n.y, n.z] {
            out.extend_from_slice(&(c as f32).to_le_bytes());
        }
        for &vi in &t {
            let v = mesh.verts[vi];
            for c in [v.x, v.y, v.z] {
                out.extend_from_slice(&(c as f32).to_le_bytes());
            }
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    out
}
