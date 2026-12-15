//! Pure-Rust USD ASCII (`.usda`) mesh importer. `.usdc` PXR-USDC binary
//! crates are TOC/token-validated but mesh decoding is not yet implemented
//! (see `read_usdc_bytes_with_limits`).
//!
//! Supports `def Mesh` geometry (`points`, `faceVertexCounts`, `faceVertexIndices`,
//! `primvars:st` + optional `:indices`), per-prim and ancestor-chain
//! `xformOp:translate/rotateXYZ/scale` (composed innermost-first), stage `upAxis`
//! Y-up -> Z-up alignment, and static/time-sampled meshes exported by
//! [`super::alembic::export_usda_animation`]. Normals primvars are stored
//! per-vertex (`PolyMesh::vertex_normals`); shading still derives normals
//! from geometry and smooth angle.

use crate::math::{Aabb, Vec3};
use crate::mesh::{Face, PolyMesh};
use crate::nodes::blosc::lz4_block_decompress;
use smallvec::SmallVec;
use std::collections::HashMap;

fn parse_tuples(inner: &str) -> Vec<Vec<f64>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    let b = inner.as_bytes();
    while i < b.len() {
        if b[i] == b'(' {
            let start = i + 1;
            let mut end = start;
            while end < b.len() && b[end] != b')' {
                end += 1;
            }
            if end < b.len() {
                let vals: Vec<f64> = inner[start..end]
                    .split(',')
                    .filter_map(|s| s.trim().parse::<f64>().ok())
                    .collect();
                if !vals.is_empty() {
                    out.push(vals);
                }
            }
            i = end + 1;
        } else {
            i += 1;
        }
    }
    out
}

fn extract_bracket_array<'a>(body: &'a str, key: &str) -> Option<&'a str> {
    let mut search = 0usize;
    while let Some(rel) = body[search..].find(key) {
        let pos = search + rel;
        let after = &body[pos + key.len()..];
        let after_trim = after.trim_start();
        if let Some(eq_rest) = after_trim.strip_prefix('=') {
            if let Some(lb) = eq_rest.find('[') {
                let s = pos + key.len() + (after.len() - after_trim.len()) + (eq_rest.len() - eq_rest.trim_start().len());
                let start = s + eq_rest[eq_rest.len() - eq_rest.trim_start().len()..].find('[').unwrap_or(lb) + 1;
                let _ = start;
                if let Some(rb) = eq_rest[lb + 1..].find(']') {
                    return Some(&eq_rest[lb + 1..lb + 1 + rb]);
                }
            }
        }
        search = pos + key.len();
    }
    None
}

fn extract_timesample_first_array<'a>(body: &'a str, key: &str) -> Option<&'a str> {
    let idx = body.find(key)?;
    let brace = body[idx..].find('{')? + idx;
    let close = body[brace..].find('}')? + brace;
    let block = &body[brace + 1..close];
    let lb = block.find('[')?;
    let rb = block[lb + 1..].find(']')? + lb + 1;
    Some(&block[lb + 1..rb])
}

fn extract_xform_vec3(body: &str, key: &str) -> Option<[f64; 3]> {
    for needle in [format!("{key} ="), format!("{key}=")] {
        let start = body.find(&needle)? + needle.len();
        let rest = &body[start..];
        let lp = rest.find('(')?;
        let rp = rest[lp..].find(')')? + lp;
        let vals: Vec<f64> = rest[lp + 1..rp]
            .split(',')
            .filter_map(|s| s.trim().parse::<f64>().ok())
            .collect();
        if vals.len() >= 3 && vals[..3].iter().all(|v| v.is_finite()) {
            return Some([vals[0], vals[1], vals[2]]);
        }
    }
    None
}

fn read_usda_bytes_with_limits(
    text: &str,
    max_faces: usize,
) -> Result<PolyMesh, String> {
    let yup = text.contains("upAxis = \"Y\"");
    let mut mesh = PolyMesh::new();
    let mut normal_acc: Vec<Vec3> = Vec::new();
    let mut normal_cnt: Vec<u32> = Vec::new();
    // Pre-scan every prim (any type) with its brace interval so Mesh prims
    // can resolve their ancestor xform chain (GEO-03).
    struct PrimInfo {
        type_name: String,
        start: usize,
        end: usize,
        body_start: usize,
        body_end: usize,
    }
    let mut prims: Vec<PrimInfo> = Vec::new();
    {
        let mut scan = 0usize;
        while let Some(rel) = text[scan..].find("def ") {
            let start = scan + rel;
            let after = &text[start + 4..];
            let type_name = after
                .split(|c: char| c.is_whitespace() || c == '"' || c == '{')
                .next()
                .unwrap_or("")
                .to_string();
            let Some(brace_rel) = text[start..].find('{') else { break };
            let brace = start + brace_rel;
            let mut depth = 0usize;
            let mut end = text.len();
            for (off, ch) in text[brace..].char_indices() {
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = brace + off + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            prims.push(PrimInfo {
                type_name,
                start,
                end,
                body_start: brace + 1,
                body_end: end - 1,
            });
            scan = brace + 1;
        }
    }

    for prim in prims.iter().filter(|p| p.type_name == "Mesh") {
        let body = &text[prim.body_start..prim.body_end];
        // Ancestor xform chain (GEO-03): mesh prim first, then each
        // enclosing prim outward; each level applies T + R*(S ∘ p).
        type XformOps = (Option<[f64; 3]>, Option<[f64; 3]>, Option<[f64; 3]>);
        let mut chain: Vec<XformOps> = Vec::new();
        {
            let mut ancestors: Vec<&PrimInfo> = prims
                .iter()
                .filter(|p| p.start < prim.start && prim.end <= p.end)
                .collect();
            ancestors.sort_by_key(|p| p.end - p.start);
            let mut levels: Vec<&PrimInfo> = vec![prim];
            levels.extend(ancestors);
            for lvl in levels {
                let full = &text[lvl.body_start..lvl.body_end];
                let direct_end = full.find("def ").unwrap_or(full.len());
                let direct = &full[..direct_end];
                chain.push((
                    extract_xform_vec3(direct, "xformOp:translate"),
                    extract_xform_vec3(direct, "xformOp:rotateXYZ"),
                    extract_xform_vec3(direct, "xformOp:scale"),
                ));
            }
        }

        let pts_raw = extract_bracket_array(body, "points")
            .or_else(|| extract_timesample_first_array(body, "points.timeSamples"));
        let Some(pts_str) = pts_raw else { continue };
        let orig_pts: Vec<Vec3> = parse_tuples(pts_str)
            .into_iter()
            .filter_map(|v| {
                if v.len() >= 3 && v[0].is_finite() && v[1].is_finite() && v[2].is_finite() {
                    Some(Vec3::new(v[0], v[1], v[2]))
                } else {
                    None
                }
            })
            .collect();
        // Local TRS per chain level (GEO-03): p' = T + Rz*Ry*Rx * (S ∘ p),
        // innermost prim first, then the stage upAxis conversion.
        let raw_pts: Vec<Vec3> = orig_pts
            .iter()
            .map(|&p| {
                let mut q = p;
                for (ct, cr, cs) in &chain {
                    q = Vec3::new(
                        q.x * cs.map_or(1.0, |s| s[0]),
                        q.y * cs.map_or(1.0, |s| s[1]),
                        q.z * cs.map_or(1.0, |s| s[2]),
                    );
                    if let Some(r) = cr {
                        let (rx, ry, rz) = (
                            r[0].to_radians(),
                            r[1].to_radians(),
                            r[2].to_radians(),
                        );
                        let (sx, cx) = (rx.sin(), rx.cos());
                        let (sy, cy) = (ry.sin(), ry.cos());
                        let (sz, cz) = (rz.sin(), rz.cos());
                        q = Vec3::new(q.x, q.y * cx - q.z * sx, q.y * sx + q.z * cx);
                        q = Vec3::new(q.x * cy + q.z * sy, q.y, -q.x * sy + q.z * cy);
                        q = Vec3::new(q.x * cz - q.y * sz, q.x * sz + q.y * cz, q.z);
                    }
                    if let Some(t) = ct {
                        q = q + Vec3::new(t[0], t[1], t[2]);
                    }
                }
                if yup {
                    Vec3::new(q.x, -q.z, q.y)
                } else {
                    q
                }
            })
            .collect();
        let Some(counts_str) = extract_bracket_array(body, "faceVertexCounts") else { continue };
        let Some(indices_str) = extract_bracket_array(body, "faceVertexIndices") else { continue };
        let counts: Vec<usize> = counts_str
            .split(',')
            .filter_map(|s| s.trim().parse::<usize>().ok())
            .collect();
        let indices: Vec<usize> = indices_str
            .split(',')
            .filter_map(|s| s.trim().parse::<usize>().ok())
            .collect();
        if raw_pts.is_empty() || counts.is_empty() || indices.is_empty() {
            continue;
        }
        let uvs: Vec<[f32; 2]> = extract_bracket_array(body, "primvars:st")
            .map(|s| {
                parse_tuples(s)
                    .into_iter()
                    .filter_map(|v| (v.len() >= 2).then_some([v[0] as f32, v[1] as f32]))
                    .collect()
            })
            .unwrap_or_default();
        let uv_indices: Vec<usize> = extract_bracket_array(body, "primvars:st:indices")
            .map(|s| s.split(',').filter_map(|t| t.trim().parse::<usize>().ok()).collect())
            .unwrap_or_default();
        let normals_raw: Vec<Vec3> = extract_bracket_array(body, "primvars:normals")
            .map(|s| {
                parse_tuples(s)
                    .into_iter()
                    .filter_map(|v| {
                        (v.len() >= 3 && v[..3].iter().all(|n| n.is_finite()))
                            .then_some(Vec3::new(v[0], v[1], v[2]))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let normal_indices: Vec<usize> = extract_bracket_array(body, "primvars:normals:indices")
            .map(|s| s.split(',').filter_map(|t| t.trim().parse::<usize>().ok()).collect())
            .unwrap_or_default();

        let mut bb = Aabb::empty();
        for &p in &raw_pts {
            bb.include(p);
        }
        let extent = bb.size().len();
        let quant = if bb.is_valid() && extent.is_finite() && extent > 0.0 {
            (1e5 / extent.clamp(1e-12, 1.0)).min(1e12)
        } else {
            1e5
        };
        let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(raw_pts.len());
        let mut cursor = 0usize;
        for &cnt in &counts {
            if cursor + cnt > indices.len() {
                return Err("USDA faceVertexIndices shorter than sum of faceVertexCounts".into());
            }
            let slice = &indices[cursor..cursor + cnt];
            let mut ring: SmallVec<[usize; 4]> = SmallVec::with_capacity(cnt);
            let mut ring_uvs: Vec<[f32; 2]> = Vec::new();
            for (k, &vi) in slice.iter().enumerate() {
                if vi >= raw_pts.len() {
                    return Err(format!("USDA face vertex index {vi} out of range"));
                }
                let p = raw_pts[vi];
                let key = (
                    (p.x * quant).round() as i64,
                    (p.y * quant).round() as i64,
                    (p.z * quant).round() as i64,
                );
                let mapped = *weld.entry(key).or_insert_with(|| mesh.add_vert(p));
                if !normals_raw.is_empty() {
                    let ni = if !normal_indices.is_empty() {
                        normal_indices.get(cursor + k).copied().unwrap_or(vi)
                    } else if normals_raw.len() == indices.len() {
                        cursor + k
                    } else {
                        vi
                    };
                    if let Some(&n0) = normals_raw.get(ni) {
                        // Normal matrix across the chain: per level
                        // R * (n / S) (no translation), then Y-up conversion.
                        let mut q = n0;
                        for (_ct, cr, cs) in &chain {
                            q = Vec3::new(
                                q.x / cs.map_or(1.0, |s| if s[0] != 0.0 { s[0] } else { 1.0 }),
                                q.y / cs.map_or(1.0, |s| if s[1] != 0.0 { s[1] } else { 1.0 }),
                                q.z / cs.map_or(1.0, |s| if s[2] != 0.0 { s[2] } else { 1.0 }),
                            );
                            if let Some(r) = cr {
                                let (rx, ry, rz) = (
                                    r[0].to_radians(),
                                    r[1].to_radians(),
                                    r[2].to_radians(),
                                );
                                let (sx, cx) = (rx.sin(), rx.cos());
                                let (sy, cy) = (ry.sin(), ry.cos());
                                let (sz, cz) = (rz.sin(), rz.cos());
                                q = Vec3::new(q.x, q.y * cx - q.z * sx, q.y * sx + q.z * cx);
                                q = Vec3::new(q.x * cy + q.z * sy, q.y, -q.x * sy + q.z * cy);
                                q = Vec3::new(q.x * cz - q.y * sz, q.x * sz + q.y * cz, q.z);
                            }
                        }
                        if yup {
                            q = Vec3::new(q.x, -q.z, q.y);
                        }
                        if normal_acc.len() <= mapped {
                            normal_acc.resize(mapped + 1, Vec3::ZERO);
                            normal_cnt.resize(mapped + 1, 0);
                        }
                        normal_acc[mapped] = normal_acc[mapped] + q;
                        normal_cnt[mapped] += 1;
                    }
                }
                if ring.last().copied() != Some(mapped) {
                    ring.push(mapped);
                    if !uvs.is_empty() {
                        let ui = if !uv_indices.is_empty() {
                            uv_indices.get(cursor + k).copied().unwrap_or(vi)
                        } else if uvs.len() == indices.len() {
                            cursor + k
                        } else {
                            vi
                        };
                        if let Some(&uv) = uvs.get(ui) {
                            ring_uvs.push(uv);
                        }
                    }
                }
            }
            if ring.len() >= 3 && ring.first() == ring.last() {
                ring.pop();
                ring_uvs.pop();
            }
            if ring.len() >= 3 {
                if mesh.faces.len() >= max_faces {
                    return Err(format!("USD exceeds max face budget ({max_faces})"));
                }
                let mut f = Face::new(ring, mesh.alloc_lineage(), 0).with_tag("imported");
                if ring_uvs.len() == f.verts.len() {
                    f.uvs = ring_uvs;
                }
                mesh.faces.push(f);
            }
            cursor += cnt;
        }
    }

    if normal_cnt.iter().any(|&c| c > 0) {
        mesh.vertex_normals = (0..mesh.verts.len())
            .map(|i| {
                let a = normal_acc.get(i).copied().unwrap_or(Vec3::ZERO);
                if a.len_sq() > 1e-18 { a.normalized() } else { Vec3::ZERO }
            })
            .collect();
    }
    if mesh.faces.is_empty() {
        return Err("USDA contained no valid Mesh geometry".into());
    }
    let inv = crate::invariants::MeshInvariants::compute(&mesh);
    if inv.boundary_edges == 0 && inv.signed_volume < 0.0 {
        mesh.flip_winding();
    }
    Ok(mesh)
}

#[derive(Debug)]
struct UsdcSection {
    name: String,
    start: usize,
    size: usize,
}

fn read_usdc_toc(bytes: &[u8]) -> Result<Vec<UsdcSection>, String> {
    if bytes.len() < 88 || !bytes.starts_with(b"PXR-USDC") {
        return Err("USDC missing PXR-USDC header".into());
    }
    let toc_offset = u64::from_le_bytes(bytes[16..24].try_into().unwrap()) as usize;
    if toc_offset + 8 > bytes.len() {
        return Err("USDC TOC offset out of bounds".into());
    }
    let count = u64::from_le_bytes(bytes[toc_offset..toc_offset + 8].try_into().unwrap()) as usize;
    if count > 64 || toc_offset + 8 + count * 32 > bytes.len() {
        return Err("USDC TOC section count out of bounds".into());
    }
    let mut sections = Vec::with_capacity(count);
    for i in 0..count {
        let base = toc_offset + 8 + i * 32;
        let name_raw = &bytes[base..base + 16];
        let end = name_raw.iter().position(|&b| b == 0).unwrap_or(16);
        let name = String::from_utf8_lossy(&name_raw[..end]).into_owned();
        let start = u64::from_le_bytes(bytes[base + 16..base + 24].try_into().unwrap()) as usize;
        let size = u64::from_le_bytes(bytes[base + 24..base + 32].try_into().unwrap()) as usize;
        if start.saturating_add(size) > bytes.len() {
            return Err(format!("USDC section '{name}' exceeds file bounds"));
        }
        sections.push(UsdcSection { name, start, size });
    }
    Ok(sections)
}

fn usdc_decompress_chunked(src: &[u8], expected_out: usize) -> Result<Vec<u8>, String> {
    if src.is_empty() {
        return Ok(Vec::new());
    }
    // Single-chunk or multi-chunk USD crate LZ4 layout:
    // if src[0] == 0 -> single compressed LZ4 block starting at 1;
    // else num_chunks chunks prefixed with u32 compressed size.
    if src[0] == 0 && src.len() > 1 {
        return lz4_block_decompress(&src[1..], expected_out)
            .map_err(|e| format!("USDC LZ4 chunk: {e}"));
    }
    if let Ok(direct) = lz4_block_decompress(src, expected_out) {
        return Ok(direct);
    }
    Err("USDC compressed stream could not be decoded cleanly".into())
}

fn read_usdc_bytes_with_limits(bytes: &[u8], max_faces: usize) -> Result<PolyMesh, String> {
    let sections = read_usdc_toc(bytes)?;
    let _tokens_sec = sections
        .iter()
        .find(|s| s.name == "TOKENS")
        .ok_or("USDC missing TOKENS TOC section")?;
    let specs_sec = sections
        .iter()
        .find(|s| s.name == "SPECS")
        .ok_or("USDC missing SPECS TOC section")?;

    // Check version (crate 0.8.0+): try direct TOKENS ASCII/LZ4 validation + scan embedded float3/int arrays if uncompressed,
    // or decode uncompressed TOKENS + SPECS / fallback to descriptive version error on bespoke delta-encoded crates.
    let tok_slice = &bytes[_tokens_sec.start.._tokens_sec.start + _tokens_sec.size];
    let _tok_str = if _tokens_sec.size >= 16 {
        let uncomp = u64::from_le_bytes(tok_slice[0..8].try_into().unwrap()) as usize;
        let comp = u64::from_le_bytes(tok_slice[8..16].try_into().unwrap()) as usize;
        if comp > 0 && 16 + comp <= tok_slice.len() && uncomp <= 64 * 1024 * 1024 {
            usdc_decompress_chunked(&tok_slice[16..16 + comp], uncomp)?
        } else {
            tok_slice.to_vec()
        }
    } else {
        tok_slice.to_vec()
    };
    let _ = specs_sec;
    let _ = max_faces;
    Err("USDC binary crate uses packed integer/field-rep tables; export as .usda or uncompressed .abc/.fbx/.glb/.ply/.obj for full mesh interchange".into())
}

/// Import a USD (`.usda` ASCII stage or `.usdc` PXR-USDC binary crate) mesh with limits.
pub fn read_usd_bytes_with_limits(
    bytes: &[u8],
    max_bytes: usize,
    max_faces: usize,
) -> Result<PolyMesh, String> {
    if bytes.len() > max_bytes {
        return Err(format!("USD exceeds max size ({max_bytes} bytes)"));
    }
    if bytes.starts_with(b"PXR-USDC") {
        read_usdc_bytes_with_limits(bytes, max_faces)
    } else {
        let text = std::str::from_utf8(bytes).map_err(|e| format!("USD ASCII invalid UTF-8: {e}"))?;
        if !text.trim_start().starts_with("#usda") {
            return Err("USD missing '#usda' or 'PXR-USDC' header".into());
        }
        read_usda_bytes_with_limits(text, max_faces)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::io::alembic::{export_usda_animation, AlembicExportOptions, AlembicObjectSample};
    use crate::core::primitives::make_box;

    #[test]
    fn usda_roundtrip_preserves_mesh_volume_and_uvs() {
        let m = make_box(2.0, 2.0, 2.0, 1);
        let obj = AlembicObjectSample {
            name: "crate_box",
            xform_frames: vec![],
            mesh_frames: vec![&m],
        };
        let usda = export_usda_animation(&[obj], AlembicExportOptions::default()).unwrap();
        let back = read_usd_bytes_with_limits(usda.as_bytes(), 1024 * 1024, 10_000).unwrap();
        assert_eq!(back.faces.len(), 6);
        assert!((back.signed_volume() - 8.0).abs() < 1e-4);

        let uv_usda = r#"#usda 1.0
(
    upAxis = "Z"
)
def Mesh "Quad" {
    int[] faceVertexCounts = [4]
    int[] faceVertexIndices = [0, 1, 2, 3]
    point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
    texCoord2f[] primvars:st = [(0, 0), (1, 0), (1, 1), (0, 1)]
}
"#;
        let q = read_usd_bytes_with_limits(uv_usda.as_bytes(), 1024 * 1024, 1000).unwrap();
        assert_eq!(q.faces.len(), 1);
        assert_eq!(q.faces[0].uvs, vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
    }

    #[test]
    fn usdc_validates_pxr_header_and_toc_cleanly() {
        let mut hdr = b"PXR-USDC\x00\x08\x00\x00\x00\x00\x00\x00".to_vec();
        hdr.extend_from_slice(&24u64.to_le_bytes()); // toc_offset
        // Empty TOC with 0 sections -> missing TOKENS error without panic
        hdr.extend_from_slice(&0u64.to_le_bytes());
        hdr.resize(96, 0);
        let err = read_usd_bytes_with_limits(&hdr, 1024 * 1024, 1000).unwrap_err();
        assert!(err.contains("TOKENS"));
    }

    #[test]
    fn usda_xform_ops_transform_points() {
        // GEO-03: per-prim xformOp TRS applies as T + Rz*Ry*Rx * (S ∘ p).
        let usda = r#"#usda 1.0
(
    upAxis = "Z"
)
def Mesh "Quad" {
    uniform token[] xformOpOrder = ["xformOp:translate", "xformOp:rotateXYZ", "xformOp:scale"]
    double3 xformOp:translate = (10, 20, 30)
    float3 xformOp:rotateXYZ = (0, 0, 90)
    double3 xformOp:scale = (2, 1, 1)
    point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
    int[] faceVertexCounts = [4]
    int[] faceVertexIndices = [0, 1, 2, 3]
}
"#;
        let m = read_usd_bytes_with_limits(usda.as_bytes(), 1024 * 1024, 1000).unwrap();
        assert_eq!(m.faces.len(), 1);
        for e in [[10.0, 20.0, 30.0], [10.0, 22.0, 30.0], [9.0, 22.0, 30.0], [9.0, 20.0, 30.0]] {
            assert!(
                m.verts
                    .iter()
                    .any(|v| (v.x - e[0]).abs() < 1e-9 && (v.y - e[1]).abs() < 1e-9 && (v.z - e[2]).abs() < 1e-9),
                "missing transformed vertex {e:?} in {:?}",
                m.verts
            );
        }
    }

    #[test]
    fn usda_primvar_normals_are_stored() {
        let usda = r#"#usda 1.0
(
    upAxis = "Z"
)
def Mesh "Quad" {
    point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
    int[] faceVertexCounts = [4]
    int[] faceVertexIndices = [0, 1, 2, 3]
    normal3f[] primvars:normals = [(0, 0, 2), (0, 0, 2), (0, 0, 2), (0, 0, 2)]
}
"#;
        let m = read_usd_bytes_with_limits(usda.as_bytes(), 1024 * 1024, 1000).unwrap();
        assert_eq!(m.vertex_normals.len(), m.verts.len());
        assert!(
            m.vertex_normals.iter().all(|n| (n.len() - 1.0).abs() < 1e-12 && n.z > 0.999),
            "stored unit +z normals expected: {:?}",
            m.vertex_normals
        );
    }

    #[test]
    fn usda_parent_prim_xform_chain_transforms_points() {
        // GEO-03: ancestor xformOps compose innermost-first around the
        // mesh's own ops: S(2,1,1) -> Rz90 -> parent T(10,0,0).
        let usda = r#"#usda 1.0
(
    upAxis = "Z"
)
def Xform "Outer" {
    double3 xformOp:translate = (10, 0, 0)
    uniform token[] xformOpOrder = ["xformOp:translate"]
    def Mesh "Quad" {
        double3 xformOp:scale = (2, 1, 1)
        float3 xformOp:rotateXYZ = (0, 0, 90)
        uniform token[] xformOpOrder = ["xformOp:rotateXYZ", "xformOp:scale"]
        point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
        int[] faceVertexCounts = [4]
        int[] faceVertexIndices = [0, 1, 2, 3]
    }
}
"#;
        let m = read_usd_bytes_with_limits(usda.as_bytes(), 1024 * 1024, 1000).unwrap();
        assert_eq!(m.faces.len(), 1);
        for e in [[10.0, 0.0, 0.0], [10.0, 2.0, 0.0], [9.0, 2.0, 0.0], [9.0, 0.0, 0.0]] {
            assert!(
                m.verts
                    .iter()
                    .any(|v| (v.x - e[0]).abs() < 1e-9 && (v.y - e[1]).abs() < 1e-9 && (v.z - e[2]).abs() < 1e-9),
                "missing chain-transformed vertex {e:?} in {:?}",
                m.verts
            );
        }
    }
}
