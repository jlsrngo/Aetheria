//! Collision-hull and LOD-level name classification.

/// Auto-classify Hullyeah / Unreal collision hull names (`UCX_*`, `UBX_*`, `USP_*`, `UCP_*`).
pub fn is_collision_hull_name(name: &str) -> bool {
    let u = name.to_ascii_uppercase();
    u.starts_with("UCX_") || u.starts_with("UBX_") || u.starts_with("USP_") || u.starts_with("UCP_")
}

/// Auto-detect LOD level from node/mesh name (`*_LOD1`, `*_LOD2`, or bare `LOD1`/`LOD2` in Hullyeah `.usda`).
pub fn detect_lod_level(name: &str) -> u8 {
    let u = name.to_ascii_uppercase();
    if let Some(pos) = u.rfind("_LOD") {
        if let Ok(n) = u[pos + 4..]
            .trim_matches(|c: char| !c.is_ascii_digit())
            .parse::<u8>()
        {
            return n;
        }
    }
    if let Some(rest) = u.strip_prefix("LOD") {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(n) = rest.parse::<u8>() {
                return n;
            }
        }
    }
    0
}
