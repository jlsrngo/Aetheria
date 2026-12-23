
pub fn detect_mesh_format(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 12 && &bytes[0..4] == b"glTF" {
        return Some("glb");
    }
    let prefix = &bytes[..bytes.len().min(2048)];
    if let Ok(s) = std::str::from_utf8(prefix) {
        let trimmed = s.trim_start();
        if trimmed.len() >= 5 && trimmed[..5].eq_ignore_ascii_case("solid") {
            let lower = trimmed.to_ascii_lowercase();
            if lower.contains("facet") || lower.contains("vertex") || lower.contains("endsolid") {
                return Some("stl");
            }
        }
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
