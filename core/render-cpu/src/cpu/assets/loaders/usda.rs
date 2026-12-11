//! Minimal OpenUSD `.usda` ASCII loader and Blender equirect remap.
use crate::ir::{Mat4, Mesh, Scene, SceneObject, Texture2D, Vec3};

use super::names::{detect_lod_level, is_collision_hull_name};

// ─────────────────────────────────────────────────────────────────────────────
// Minimal OpenUSD (`.usda`) ASCII Loader (supports Hullyeah `.usda` exports!)
// ─────────────────────────────────────────────────────────────────────────────

pub fn load_usda(scene: &mut Scene, bytes: &[u8], alias: &str) -> Result<Vec<usize>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "usda: invalid utf8")?;
    let y_up = text.contains("upAxis = \"Y\"");
    let mut created = Vec::new();
    let mut search_from = 0usize;

    while let Some(rel) = text[search_from..].find("def Mesh \"") {
        let start = search_from + rel + 10;
        let Some(end_q) = text[start..].find('"') else {
            break;
        };
        let mesh_name = &text[start..start + end_q];
        let body_start = start + end_q;
        let Some(brace_open) = text[body_start..].find('{') else {
            break;
        };
        let block_start = body_start + brace_open + 1;
        // Find matching closing brace
        let mut depth = 1i32;
        let mut block_end = block_start;
        for (off, ch) in text[block_start..].char_indices() {
            if ch == '{' {
                depth += 1;
            } else if ch == '}' {
                depth -= 1;
                if depth == 0 {
                    block_end = block_start + off;
                    break;
                }
            }
        }
        let block = &text[block_start..block_end];
        search_from = block_end + 1;

        let points = parse_usda_vec3_array(block, "points = [");
        let counts = parse_usda_u32_array(block, "faceVertexCounts = [");
        let f_idx = parse_usda_u32_array(block, "faceVertexIndices = [");
        if points.is_empty() || f_idx.is_empty() {
            continue;
        }

        let mut mesh = Mesh {
            name: if mesh_name.is_empty() {
                alias.into()
            } else {
                mesh_name.into()
            },
            positions: points,
            ..Mesh::default()
        };
        let mut cursor = 0usize;
        for &c in &counts {
            let c = c as usize;
            if cursor + c > f_idx.len() {
                break;
            }
            for k in 1..c.saturating_sub(1) {
                mesh.indices
                    .push([f_idx[cursor], f_idx[cursor + k], f_idx[cursor + k + 1]]);
                mesh.tri_materials.push(0);
            }
            cursor += c;
        }
        let m_idx = scene.add_mesh(mesh);
        let mut obj = SceneObject::new(0, mesh_name, m_idx);
        if y_up {
            obj.set_transform(Mat4::yup_to_zup());
        }
        obj.is_collision_hull = is_collision_hull_name(mesh_name) || block.contains("CollisionAPI");
        obj.lod_level = detect_lod_level(mesh_name);
        obj.is_hero = !obj.is_collision_hull && obj.lod_level == 0;
        created.push(scene.add_object(obj));
    }

    if created.is_empty() {
        return Err("usda: no `def Mesh` prims found".into());
    }
    Ok(created)
}

fn parse_usda_vec3_array(block: &str, marker: &str) -> Vec<Vec3> {
    let Some(s) = block.find(marker) else {
        return Vec::new();
    };
    let rest = &block[s + marker.len()..];
    let Some(e) = rest.find(']') else {
        return Vec::new();
    };
    let inner = &rest[..e];
    let mut out = Vec::new();
    let mut cur = inner;
    while let Some(o) = cur.find('(') {
        let after = &cur[o + 1..];
        let Some(c) = after.find(')') else { break };
        let nums: Vec<f32> = after[..c]
            .split(',')
            .filter_map(|p| p.trim().parse().ok())
            .collect();
        if nums.len() >= 3 {
            out.push(Vec3::new(nums[0], nums[1], nums[2]));
        }
        cur = &after[c + 1..];
    }
    out
}

fn parse_usda_u32_array(block: &str, marker: &str) -> Vec<u32> {
    let Some(s) = block.find(marker) else {
        return Vec::new();
    };
    let rest = &block[s + marker.len()..];
    let Some(e) = rest.find(']') else {
        return Vec::new();
    };
    rest[..e]
        .split(',')
        .filter_map(|p| p.trim().parse().ok())
        .collect()
}

/// Remap an equirectangular environment image from Blender Cycles' horizontal convention
/// (`u_blender = (0.5 - atan2(y, x) / TAU) mod 1`) into Jolteon's (`u = atan2(y, x) / TAU`).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn remap_blender_equirect(mut tex: Texture2D) -> Texture2D {
    let w = tex.width as usize;
    let h = tex.height as usize;
    if w < 2 || h == 0 || tex.rgba32f.len() < w * h * 4 {
        return tex;
    }
    let mut remapped = vec![0.0f32; w * h * 4];
    let half = w / 2;
    for y in 0..h {
        let row_off = y * w * 4;
        for x in 0..w {
            let src_x = (half + w - 1 - x) % w;
            let s = row_off + src_x * 4;
            let d = row_off + x * 4;
            remapped[d..d + 4].copy_from_slice(&tex.rgba32f[s..s + 4]);
        }
    }
    tex.rgba32f = std::sync::Arc::new(remapped);
    tex
}
