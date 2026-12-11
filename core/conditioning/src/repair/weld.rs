//! Spatial-hash vertex welding and unused-vertex compaction.
use crate::math::Vec3;
use crate::mesh::Mesh;
use std::collections::{HashMap, HashSet};

/// Spatial-hash vertex welding (27-neighbor exact-radius check) + duplicate & degenerate
/// triangle removal + compaction. Preserves per-triangle UVs, colors, materials, and named sub-parts.
/// Automatically isolates welding per sub-part when the mesh carries multiple named assembly parts.
pub fn weld(mesh: &mut Mesh, eps: f64) {
    let keep_parts = mesh.used_part_count() > 1;
    weld_ex(mesh, eps, keep_parts);
}

/// Spatial-hash vertex welding with explicit `preserve_parts` control:
/// when `preserve_parts` is `true` on a multi-part assembly, coincident vertices belonging to
/// different named parts are never fused together (preserving articulated sub-bodies).
pub fn weld_ex(mesh: &mut Mesh, eps: f64, preserve_parts: bool) {
    let eps = eps.max(1e-8);
    let eps2 = eps * eps;
    let inv = 1.0 / eps;
    let keep_colors = mesh.has_colors();
    let keep_uvs = mesh.has_uvs();
    let keep_mats = mesh.has_materials();
    let keep_parts = mesh.has_parts();
    let isolate_parts = preserve_parts && keep_parts;

    let mut cell_map: HashMap<(u16, i64, i64, i64), Vec<usize>> =
        HashMap::with_capacity(mesh.verts.len());
    let mut new_verts: Vec<Vec3> = Vec::with_capacity(mesh.verts.len());
    let mut new_colors: Vec<[f32; 4]> = if keep_colors {
        Vec::with_capacity(mesh.verts.len())
    } else {
        Vec::new()
    };

    let mut weld_vertex = |vi: usize, part_bucket: u16| -> usize {
        let v = mesh.verts[vi];
        let cx = (v.x * inv).floor() as i64;
        let cy = (v.y * inv).floor() as i64;
        let cz = (v.z * inv).floor() as i64;

        let mut found: Option<usize> = None;
        let mut best_d2 = eps2;
        'search: for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(bucket) = cell_map.get(&(part_bucket, cx + dx, cy + dy, cz + dz)) {
                        for &cand in bucket {
                            let d2 = (new_verts[cand] - v).len_sq();
                            if d2 <= best_d2 {
                                best_d2 = d2;
                                found = Some(cand);
                                if d2 == 0.0 {
                                    break 'search;
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(idx) = found {
            idx
        } else {
            let idx = new_verts.len();
            cell_map
                .entry((part_bucket, cx, cy, cz))
                .or_default()
                .push(idx);
            new_verts.push(v);
            if keep_colors {
                new_colors.push(mesh.colors[vi]);
            }
            idx
        }
    };

    let mut seen_tris: HashSet<[usize; 3]> = HashSet::with_capacity(mesh.tris.len());
    let mut new_tris: Vec<[usize; 3]> = Vec::with_capacity(mesh.tris.len());
    let mut new_uvs = Vec::new();
    let mut new_mats = Vec::new();
    let mut new_parts = Vec::new();

    if isolate_parts {
        // First pass: weld vertices strictly within their own part bucket (so touching parts never fuse!)
        let mut part_v_remap: HashMap<(u16, usize), usize> =
            HashMap::with_capacity(mesh.verts.len());
        let mut remapped_tris: Vec<([usize; 3], usize, u16)> = Vec::with_capacity(mesh.tris.len());
        for (ti, &t) in mesh.tris.iter().enumerate() {
            let pid = mesh.tri_part[ti];
            let a = *part_v_remap
                .entry((pid, t[0]))
                .or_insert_with(|| weld_vertex(t[0], pid));
            let b = *part_v_remap
                .entry((pid, t[1]))
                .or_insert_with(|| weld_vertex(t[1], pid));
            let c = *part_v_remap
                .entry((pid, t[2]))
                .or_insert_with(|| weld_vertex(t[2], pid));
            remapped_tris.push(([a, b, c], ti, pid));
        }
        drop(weld_vertex);
        for ([a, b, c], ti, pid) in remapped_tris {
            if a == b || b == c || c == a {
                continue;
            }
            let area = 0.5
                * (new_verts[b] - new_verts[a])
                    .cross(new_verts[c] - new_verts[a])
                    .len();
            if area < 1e-14 {
                continue;
            }
            let mut canonical = [a, b, c];
            canonical.sort_unstable();
            if !seen_tris.insert(canonical) {
                continue;
            }
            new_tris.push([a, b, c]);
            if keep_uvs {
                new_uvs.push(mesh.uvs[ti]);
            }
            if keep_mats {
                new_mats.push(mesh.tri_mat[ti]);
            }
            new_parts.push(pid);
        }
    } else {
        let mut remap = vec![0usize; mesh.verts.len()];
        for i in 0..mesh.verts.len() {
            remap[i] = weld_vertex(i, 0);
        }
        drop(weld_vertex);
        for (ti, &t) in mesh.tris.iter().enumerate() {
            let a = remap[t[0]];
            let b = remap[t[1]];
            let c = remap[t[2]];
            if a == b || b == c || c == a {
                continue;
            }
            let area = 0.5
                * (new_verts[b] - new_verts[a])
                    .cross(new_verts[c] - new_verts[a])
                    .len();
            if area < 1e-14 {
                continue;
            }
            let mut canonical = [a, b, c];
            canonical.sort_unstable();
            if !seen_tris.insert(canonical) {
                continue;
            }
            new_tris.push([a, b, c]);
            if keep_uvs {
                new_uvs.push(mesh.uvs[ti]);
            }
            if keep_mats {
                new_mats.push(mesh.tri_mat[ti]);
            }
            if keep_parts {
                new_parts.push(mesh.tri_part[ti]);
            }
        }
    }

    mesh.verts = new_verts;
    mesh.tris = new_tris;
    mesh.uvs = new_uvs;
    mesh.tri_mat = new_mats;
    if !preserve_parts && keep_parts {
        // Explicit `preserve_parts=false` intentionally merges the assembly into a single mesh
        mesh.part_names.clear();
        mesh.tri_part.clear();
    } else {
        mesh.tri_part = new_parts;
    }
    mesh.colors = new_colors;
    compact_unused_verts(mesh);
}

pub fn compact_unused_verts(mesh: &mut Mesh) {
    let keep_colors = mesh.has_colors();
    let mut remap = vec![usize::MAX; mesh.verts.len()];
    let mut new_verts = Vec::with_capacity(mesh.verts.len());
    let mut new_colors = if keep_colors {
        Vec::with_capacity(mesh.verts.len())
    } else {
        Vec::new()
    };
    for t in &mut mesh.tris {
        for idx in t.iter_mut() {
            if remap[*idx] == usize::MAX {
                remap[*idx] = new_verts.len();
                new_verts.push(mesh.verts[*idx]);
                if keep_colors {
                    new_colors.push(mesh.colors[*idx]);
                }
            }
            *idx = remap[*idx];
        }
    }
    mesh.verts = new_verts;
    mesh.colors = new_colors;
}
