//! Binary and ASCII (.stl) export (`F23`).
use crate::mesh::PolyMesh;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

fn collect_stl_tris(mesh: &PolyMesh) -> Vec<([f32; 3], [f32; 3], [f32; 3], [f32; 3])> {
    let mut tris = Vec::new();
    for fi in 0..mesh.faces.len() {
        let fallback_n = mesh.face_normal(fi);
        for [a, b, c] in mesh.triangulate_face(fi) {
            let va = mesh.verts[a];
            let vb = mesh.verts[b];
            let vc = mesh.verts[c];
            let cross = (vb - va).cross(vc - va);
            let n = if cross.len_sq() > 1e-24 {
                cross.normalized()
            } else {
                fallback_n
            };
            tris.push((
                n.to_f32_array(),
                va.to_f32_array(),
                vb.to_f32_array(),
                vc.to_f32_array(),
            ));
        }
    }
    tris
}

pub fn write_stl_binary_bytes(mesh: &PolyMesh) -> Result<Vec<u8>, String> {
    let tris = collect_stl_tris(mesh);
    let mut out = Vec::with_capacity(84 + tris.len() * 50);
    let mut header = [0u8; 80];
    let msg = b"sculta-core 0.4 binary STL";
    header[..msg.len()].copy_from_slice(msg);
    out.extend_from_slice(&header);
    out.extend_from_slice(&(tris.len() as u32).to_le_bytes());
    for (n, a, b, c) in tris {
        for v in [n, a, b, c] {
            for x in v {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    Ok(out)
}

pub fn write_stl_ascii_bytes(mesh: &PolyMesh) -> Result<Vec<u8>, String> {
    let tris = collect_stl_tris(mesh);
    let mut out = String::with_capacity(tris.len() * 192 + 64);
    out.push_str("solid aetheria_mesh\n");
    for (n, a, b, c) in tris {
        use std::fmt::Write as _;
        let _ = writeln!(out, "  facet normal {:.6} {:.6} {:.6}", n[0], n[1], n[2]);
        out.push_str("    outer loop\n");
        let _ = writeln!(out, "      vertex {:.6} {:.6} {:.6}", a[0], a[1], a[2]);
        let _ = writeln!(out, "      vertex {:.6} {:.6} {:.6}", b[0], b[1], b[2]);
        let _ = writeln!(out, "      vertex {:.6} {:.6} {:.6}", c[0], c[1], c[2]);
        out.push_str("    endloop\n  endfacet\n");
    }
    out.push_str("endsolid aetheria_mesh\n");
    Ok(out.into_bytes())
}

pub fn write_stl_binary(mesh: &PolyMesh, path: &Path) -> Result<(), String> {
    let bytes = write_stl_binary_bytes(mesh)?;
    let f = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut w = BufWriter::new(f);
    w.write_all(&bytes).map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())
}

pub fn write_stl_ascii(mesh: &PolyMesh, path: &Path) -> Result<(), String> {
    let bytes = write_stl_ascii_bytes(mesh)?;
    let f = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut w = BufWriter::new(f);
    w.write_all(&bytes).map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())
}
