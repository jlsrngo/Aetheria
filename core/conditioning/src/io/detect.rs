//! Mesh format auto-detection.

/// Auto-detect input mesh format (`"glb"`, `"stl"`, or `"obj"`) from raw bytes / magic headers.
/// Enables zero-flag Unix stdin streaming (`forma ... | hullyeah eval --in - ...`).
pub fn detect_mesh_format(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 12 && &bytes[0..4] == b"glTF" {
        return Some("glb");
    }
    // Check ASCII STL or OBJ if prefix is UTF-8
    let prefix = &bytes[..bytes.len().min(2048)];
    if let Ok(s) = std::str::from_utf8(prefix) {
        let trimmed = s.trim_start();
        if trimmed.len() >= 5 && trimmed[..5].eq_ignore_ascii_case("solid") {
            let lower = trimmed.to_ascii_lowercase();
            if lower.contains("facet") || lower.contains("vertex") || lower.contains("endsolid") {
                return Some("stl");
            }
        }
        // Check for Wavefront OBJ lines (`v `, `vn `, `vt `, `f `, `o `, `g `, `mtllib `)
        for line in trimmed.lines().take(64) {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            if l.starts_with("v ")
                || l.starts_with("vn ")
                || l.starts_with("vt ")
                || l.starts_with("f ")
                || l.starts_with("o ")
                || l.starts_with("g ")
                || l.starts_with("mtllib ")
                || l.starts_with("usemtl ")
            {
                return Some("obj");
            }
        }
    }
    // Check binary STL: 80-byte header + u32 triangle count + count*50 bytes
    if bytes.len() >= 84 {
        let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        if let Some(expected) = n.checked_mul(50).and_then(|b| b.checked_add(84)) {
            if expected == bytes.len() {
                return Some("stl");
            }
        }
    }
    None
}
