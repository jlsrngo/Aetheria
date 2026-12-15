//! Pure-Rust USD mesh importer for ASCII (`.usda`) and binary crate
//! (`.usdc`, PXR-USDC) stages.
//!
//! `.usdc` support (GEO-03) decodes the structural sections (TOKENS,
//! FIELDS, FIELDSETS, PATHS, SPECS) of crate-version >= 0.4 files:
//! TfFastCompression (chunked LZ4) streams, Sdf_IntegerCompression delta
//! coding, `ValueRep` payloads (inline / array / compressed-int /
//! lookup-table float arrays), prim/attribute specs, and compound
//! property paths. Time-sampled attribute values are not decoded.
//!
//! Supports `def Mesh` geometry (`points`, `faceVertexCounts`, `faceVertexIndices`,
//! `primvars:st` + optional `:indices`, `normals`/`primvars:normals` with
//! vertex/faceVarying/uniform/constant interpolation), per-prim and
//! ancestor-chain `xformOp:translate/rotateXYZ/scale` (composed
//! innermost-first), stage `upAxis` Y-up -> Z-up alignment, and
//! static/time-sampled meshes exported by
//! [`super::alembic::export_usda_animation`] (ASCII path). Normals are stored
//! per-vertex (`PolyMesh::vertex_normals`); shading still derives normals
//! from geometry and smooth angle.

use crate::math::{Aabb, Vec3};
use crate::mesh::{Face, PolyMesh};
use smallvec::SmallVec;
use std::collections::HashMap;

fn parse_tuples(inner: &str) -> Result<Vec<Vec<f64>>, String> {
    // Audit REG-N3: unparseable tokens or empty tuples are errors, never
    // silently dropped (dropping shifts every following tuple's index).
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
                let mut vals: Vec<f64> = Vec::new();
                for tok in inner[start..end].split(',') {
                    let tok = tok.trim();
                    if tok.is_empty() {
                        // REG-N3 residual: dropping an empty token turns
                        // a 4-token tuple into an accepted 3-token tuple
                        // with shifted semantics (e.g. (1,,0,9) -> (1,0,9)).
                        return Err("USDA tuple contains an empty entry".into());
                    }
                    vals.push(
                        tok.parse::<f64>()
                            .map_err(|_| format!("USDA invalid numeric token '{tok}'"))?,
                    );
                }
                if vals.is_empty() {
                    return Err("USDA empty tuple in array".into());
                }
                out.push(vals);
            }
            i = end + 1;
        } else {
            i += 1;
        }
    }
    Ok(out)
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
        // Audit F30: invalid tuples must error instead of being dropped,
        // which would silently shift every subsequent point index.
        let mut orig_pts: Vec<Vec3> = Vec::new();
        for v in parse_tuples(pts_str)? {
            if v.len() < 3 || !v[0].is_finite() || !v[1].is_finite() || !v[2].is_finite() {
                return Err("USDA points contain an invalid or non-finite tuple".into());
            }
            orig_pts.push(Vec3::new(v[0], v[1], v[2]));
        }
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
        // Audit EF-N5: a Mesh prim with points but no topology attributes
        // is corrupt — error instead of silently skipping the prim.
        let Some(counts_str) = extract_bracket_array(body, "faceVertexCounts") else {
            return Err("USDA Mesh prim is missing faceVertexCounts".into());
        };
        let Some(indices_str) = extract_bracket_array(body, "faceVertexIndices") else {
            return Err("USDA Mesh prim is missing faceVertexIndices".into());
        };
        // Audit F30: unparseable count/index tokens must error instead of
        // being dropped (dropping shifts all subsequent face indices).
        let parse_usize_list = |s: &str, what: &str| -> Result<Vec<usize>, String> {
            let mut out = Vec::new();
            let toks: Vec<&str> = s.split(',').collect();
            for (idx, tok) in toks.iter().enumerate() {
                let tok = tok.trim();
                if tok.is_empty() {
                    // Only a trailing comma is tolerated (audit EF-N5);
                    // a mid-list empty entry would shift every index.
                    if idx + 1 == toks.len() {
                        continue;
                    }
                    return Err(format!("USDA {what} contains an empty entry"));
                }
                out.push(
                    tok.parse::<usize>()
                        .map_err(|_| format!("USDA {what} contains invalid integer '{tok}'"))?,
                );
            }
            Ok(out)
        };
        let counts = parse_usize_list(counts_str, "faceVertexCounts")?;
        let indices = parse_usize_list(indices_str, "faceVertexIndices")?;
        // EF-N5 residual: present-but-empty arrays are corrupt, same
        // class as the missing-attribute errors above — never silently
        // skip the prim (that would import the stage without it).
        if raw_pts.is_empty() {
            return Err("USDA Mesh prim has empty points".into());
        }
        if counts.is_empty() {
            return Err("USDA Mesh prim has empty faceVertexCounts".into());
        }
        if indices.is_empty() {
            return Err("USDA Mesh prim has empty faceVertexIndices".into());
        }
        // Re-audit residual of F30: st/normals tuples and their indices
        // are parsed strictly too — dropping an invalid entry would
        // shift every following corner's UV/normal assignment.
        let uvs: Vec<[f32; 2]> = match extract_bracket_array(body, "primvars:st") {
            Some(s) => {
                let mut out = Vec::new();
                for v in parse_tuples(s)? {
                    if v.len() < 2 || !v[0].is_finite() || !v[1].is_finite() {
                        return Err("USDA primvars:st contains an invalid tuple".into());
                    }
                    out.push([v[0] as f32, v[1] as f32]);
                }
                out
            }
            None => Vec::new(),
        };
        let uv_indices: Vec<usize> = match extract_bracket_array(body, "primvars:st:indices") {
            Some(s) => parse_usize_list(s, "primvars:st:indices")?,
            None => Vec::new(),
        };
        let normals_raw: Vec<Vec3> = match extract_bracket_array(body, "primvars:normals") {
            Some(s) => {
                let mut out = Vec::new();
                for v in parse_tuples(s)? {
                    if v.len() < 3 || !v[..3].iter().all(|n| n.is_finite()) {
                        return Err("USDA primvars:normals contains an invalid tuple".into());
                    }
                    out.push(Vec3::new(v[0], v[1], v[2]));
                }
                out
            }
            None => Vec::new(),
        };
        let normal_indices: Vec<usize> =
            match extract_bracket_array(body, "primvars:normals:indices") {
                Some(s) => parse_usize_list(s, "primvars:normals:indices")?,
                None => Vec::new(),
            };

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
            let mut ring_cns: Vec<Vec3> = Vec::new();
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
                let mut corner_q: Option<Vec3> = None;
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
                        corner_q = Some(q);
                    }
                }
                if ring.last().copied() != Some(mapped) {
                    ring.push(mapped);
                    if let Some(q) = corner_q {
                        ring_cns.push(if q.len_sq() > 1e-18 { q.normalized() } else { q });
                    }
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
                ring_cns.pop();
            }
            if ring.len() >= 3 {
                if mesh.faces.len() >= max_faces {
                    return Err(format!("USD exceeds max face budget ({max_faces})"));
                }
                let mut f = Face::new(ring, mesh.alloc_lineage(), 0).with_tag("imported");
                if ring_uvs.len() == f.verts.len() {
                    f.uvs = ring_uvs;
                }
                // Audit F6: per-corner split normals verbatim.
                if ring_cns.len() == f.verts.len() {
                    f.corner_normals = ring_cns;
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
    // Audit REG-N5: checked arithmetic so corrupt offsets near
    // usize::MAX wrap (release) or overflow-panic (debug) instead of
    // bypassing the bounds check and panicking on slicing.
    let toc_end = toc_offset
        .checked_add(8)
        .ok_or_else(|| "USDC TOC offset overflow".to_string())?;
    if toc_end > bytes.len() {
        return Err("USDC TOC offset out of bounds".into());
    }
    let count = u64::from_le_bytes(bytes[toc_offset..toc_end].try_into().unwrap()) as usize;
    let toc_table_end = count
        .checked_mul(32)
        .and_then(|n| toc_end.checked_add(n))
        .ok_or_else(|| "USDC TOC section count overflow".to_string())?;
    if count > 64 || toc_table_end > bytes.len() {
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

// ---- PXR-USDC binary crate decoding (GEO-03) ----
//
// Framing follows OpenUSD `pxr/usd/sdf/crateFile.cpp`,
// `pxr/usd/sdf/integerCoding.cpp`, and `pxr/base/tf/fastCompression.cpp`:
// every compressed-integer array is `[compSize u64][TfFastCompression data]`,
// where the TfFastCompression stream starts with a chunk-count byte
// (0 = one LZ4 block follows; otherwise that many `[i32 size][LZ4 block]`
// chunks). Integer coding stores the most-common delta, then 2-bit codes
// (00 common, 01 small, 10 medium, 11 large), then the variable-length
// deltas; deeper details are in `usdc_read_compressed_ints`.

const USDC_MAX_DECOMPRESSED: usize = 512 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
struct UsdcRep {
    payload: u64,
    ty: u8,
    flags: u8,
}

impl UsdcRep {
    fn is_array(self) -> bool {
        self.flags & 0x80 != 0
    }
    fn is_inlined(self) -> bool {
        self.flags & 0x40 != 0
    }
    fn is_compressed(self) -> bool {
        self.flags & 0x20 != 0
    }
}

fn usdc_decode_rep(raw: u64) -> UsdcRep {
    UsdcRep {
        payload: raw & ((1u64 << 48) - 1),
        ty: ((raw >> 48) & 0xFF) as u8,
        flags: (raw >> 56) as u8,
    }
}

fn usdc_u64(buf: &[u8], pos: &mut usize) -> Result<u64, String> {
    let s = buf
        .get(*pos..*pos + 8)
        .ok_or_else(|| "USDC truncated u64".to_string())?;
    *pos += 8;
    Ok(u64::from_le_bytes(s.try_into().unwrap()))
}

fn usdc_u32(buf: &[u8], pos: &mut usize) -> Result<u32, String> {
    let s = buf
        .get(*pos..*pos + 4)
        .ok_or_else(|| "USDC truncated u32".to_string())?;
    *pos += 4;
    Ok(u32::from_le_bytes(s.try_into().unwrap()))
}

fn usdc_slice<'a>(buf: &'a [u8], pos: &mut usize, n: usize) -> Result<&'a [u8], String> {
    let end = pos
        .checked_add(n)
        .ok_or_else(|| "USDC slice length overflow".to_string())?;
    let s = buf
        .get(*pos..end)
        .ok_or_else(|| "USDC truncated payload".to_string())?;
    *pos = end;
    Ok(s)
}

fn usdc_lz4_block(src: &[u8], max_out: usize) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::new();
    let mut p = 0usize;
    while p < src.len() {
        let token = src[p];
        p += 1;
        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            loop {
                let b = *src
                    .get(p)
                    .ok_or_else(|| "USDC LZ4 truncated literal length".to_string())?;
                p += 1;
                lit_len = lit_len
                    .checked_add(b as usize)
                    .ok_or_else(|| "USDC LZ4 literal length overflow".to_string())?;
                if b != 255 {
                    break;
                }
            }
        }
        if out.len() + lit_len > max_out || p + lit_len > src.len() {
            return Err("USDC LZ4 literal run out of bounds".into());
        }
        out.extend_from_slice(&src[p..p + lit_len]);
        p += lit_len;
        if p == src.len() {
            break;
        }
        if p + 2 > src.len() {
            return Err("USDC LZ4 truncated match offset".into());
        }
        let offset = u16::from_le_bytes([src[p], src[p + 1]]) as usize;
        p += 2;
        if offset == 0 || offset > out.len() {
            return Err("USDC LZ4 match offset out of range".into());
        }
        let mut match_len = (token & 0x0F) as usize;
        if match_len == 15 {
            loop {
                let b = *src
                    .get(p)
                    .ok_or_else(|| "USDC LZ4 truncated match length".to_string())?;
                p += 1;
                match_len = match_len
                    .checked_add(b as usize)
                    .ok_or_else(|| "USDC LZ4 match length overflow".to_string())?;
                if b != 255 {
                    break;
                }
            }
        }
        match_len += 4;
        if out.len() + match_len > max_out {
            return Err("USDC LZ4 match run out of bounds".into());
        }
        let start = out.len() - offset;
        for k in 0..match_len {
            let b = out[start + k];
            out.push(b);
        }
    }
    Ok(out)
}

/// TfFastCompression decompression: byte 0 is the chunk count
/// (0 = single LZ4 block, otherwise `[i32 size][block]` per chunk).
fn usdc_tf_decompress(src: &[u8], max_out: usize) -> Result<Vec<u8>, String> {
    if max_out > USDC_MAX_DECOMPRESSED {
        return Err("USDC decompressed size exceeds 512MB safety cap".into());
    }
    let (&n_chunks, rest) = src
        .split_first()
        .ok_or_else(|| "USDC empty compressed stream".to_string())?;
    if n_chunks == 0 {
        return usdc_lz4_block(rest, max_out);
    }
    let mut out: Vec<u8> = Vec::new();
    let mut pos = 0usize;
    for _ in 0..n_chunks {
        let sz_raw = usdc_slice(rest, &mut pos, 4)?;
        let chunk_size = i32::from_le_bytes(sz_raw.try_into().unwrap());
        if chunk_size < 0 {
            return Err("USDC negative LZ4 chunk size".into());
        }
        let chunk = usdc_slice(rest, &mut pos, chunk_size as usize)?;
        let remaining = max_out
            .checked_sub(out.len())
            .ok_or_else(|| "USDC decompressed size overflow".to_string())?;
        out.extend_from_slice(&usdc_lz4_block(chunk, remaining)?);
    }
    if pos != rest.len() {
        // Tolerate trailing padding bytes in the declared compressed size.
    }
    Ok(out)
}

/// Decode one Sdf_IntegerCompression stream. `is64` selects the 64-bit
/// variant (small = i16, medium = i32, large = i64) over the 32-bit one
/// (small = i8, medium = i16, large = i32). Results are sign-extended to
/// i64; 32-bit accumulation wraps in i32 exactly like the C++ decoder, so
/// the field-set sentinel reads back as -1.
fn usdc_read_compressed_ints(
    buf: &[u8],
    pos: &mut usize,
    count: usize,
    is64: bool,
) -> Result<Vec<i64>, String> {
    let comp_size = usdc_u64(buf, pos)? as usize;
    let comp = usdc_slice(buf, pos, comp_size)?;
    if count == 0 {
        return Ok(Vec::new());
    }
    let elem: usize = if is64 { 8 } else { 4 };
    // Audit F28: checked arithmetic so corrupt counts cannot overflow.
    let codes_len = count
        .checked_mul(2)
        .and_then(|n| n.checked_add(7))
        .map(|n| n / 8)
        .ok_or_else(|| "USDC compressed-int count overflow".to_string())?;
    let max_encoded = elem
        .checked_add(codes_len)
        .and_then(|n| n.checked_add(count.checked_mul(elem)?))
        .ok_or_else(|| "USDC compressed-int count overflow".to_string())?;
    let raw = usdc_tf_decompress(comp, max_encoded)?;
    if raw.len() < elem + codes_len {
        return Err("USDC compressed-int payload too short".into());
    }
    // Each encoded int occupies at least 2 bits, so a count far beyond the
    // decompressed payload size is corrupt; reject before allocating the
    // output vector from the untrusted count.
    if count > raw.len().saturating_sub(elem).saturating_mul(4).saturating_add(7) {
        return Err("USDC compressed-int count exceeds payload size".into());
    }
    let common: i64 = if is64 {
        i64::from_le_bytes(raw[0..8].try_into().unwrap())
    } else {
        i32::from_le_bytes(raw[0..4].try_into().unwrap()) as i64
    };
    let codes = &raw[elem..elem + codes_len];
    let mut vpos = elem + codes_len;
    let read_le = |raw: &[u8], vpos: &mut usize, n: usize| -> Result<i64, String> {
        let s = raw
            .get(*vpos..*vpos + n)
            .ok_or_else(|| "USDC compressed-int delta out of bounds".to_string())?;
        *vpos += n;
        Ok(match n {
            1 => s[0] as i8 as i64,
            2 => i16::from_le_bytes(s.try_into().unwrap()) as i64,
            4 => i32::from_le_bytes(s.try_into().unwrap()) as i64,
            _ => i64::from_le_bytes(s.try_into().unwrap()),
        })
    };
    let mut out: Vec<i64> = Vec::with_capacity(count);
    let mut prev: i64 = 0;
    for i in 0..count {
        let code = (codes[i / 4] >> (2 * (i % 4))) & 3;
        let delta: i64 = match code {
            0 => common,
            1 => read_le(&raw, &mut vpos, if is64 { 2 } else { 1 })?,
            2 => read_le(&raw, &mut vpos, if is64 { 4 } else { 2 })?,
            _ => read_le(&raw, &mut vpos, elem)?,
        };
        prev = if is64 {
            prev.wrapping_add(delta)
        } else {
            (prev as i32).wrapping_add(delta as i32) as i64
        };
        out.push(prev);
    }
    Ok(out)
}

fn usdc_section<'a>(
    bytes: &'a [u8],
    sections: &[UsdcSection],
    name: &str,
) -> Result<&'a [u8], String> {
    let sec = sections
        .iter()
        .find(|s| s.name == name)
        .ok_or_else(|| format!("USDC missing {name} TOC section"))?;
    bytes
        .get(sec.start..sec.start + sec.size)
        .ok_or_else(|| format!("USDC section '{name}' exceeds file bounds"))
}

type UsdcVersion = (u8, u8, u8); // (major, minor, patch)

fn usdc_array_count(buf: &[u8], pos: &mut usize, ver: UsdcVersion) -> Result<usize, String> {
    // Crate >= 0.7.0 stores array sizes as u64; earlier crates use u32.
    let n = if ver.0 > 0 || ver.1 >= 7 {
        usdc_u64(buf, pos)?
    } else {
        usdc_u32(buf, pos)? as u64
    };
    usize::try_from(n).map_err(|_| "USDC array count overflow".to_string())
}

fn usdc_payload_pos(rep: UsdcRep) -> Result<usize, String> {
    usize::try_from(rep.payload).map_err(|_| "USDC value payload overflow".to_string())
}

fn usdc_token(tokens: &[String], rep: UsdcRep) -> Result<String, String> {
    if rep.ty != 11 || rep.is_array() {
        return Err(format!("USDC expected token scalar, got type {}", rep.ty));
    }
    let idx = (rep.payload & 0xFFFF_FFFF) as usize;
    tokens
        .get(idx)
        .cloned()
        .ok_or_else(|| format!("USDC token index {idx} out of range"))
}

fn usdc_vec3_scalar(bytes: &[u8], rep: UsdcRep) -> Result<[f64; 3], String> {
    if rep.is_array() {
        return Err("USDC expected scalar vec3, got array".into());
    }
    if rep.is_inlined() {
        // Inline vec encoding: each component as a packed int8.
        let le = (rep.payload as u32).to_le_bytes();
        return Ok([le[0] as i8 as f64, le[1] as i8 as f64, le[2] as i8 as f64]);
    }
    let mut pos = usdc_payload_pos(rep)?;
    match rep.ty {
        23 => {
            let mut v = [0.0f64; 3];
            for c in &mut v {
                let s = usdc_slice(bytes, &mut pos, 8)?;
                *c = f64::from_le_bytes(s.try_into().unwrap());
            }
            Ok(v)
        }
        24 => {
            let mut v = [0.0f64; 3];
            for c in &mut v {
                let s = usdc_slice(bytes, &mut pos, 4)?;
                *c = f32::from_le_bytes(s.try_into().unwrap()) as f64;
            }
            Ok(v)
        }
        _ => Err(format!("USDC unsupported scalar vec3 type {}", rep.ty)),
    }
}

fn usdc_vec3_array(bytes: &[u8], rep: UsdcRep, ver: UsdcVersion) -> Result<Vec<Vec3>, String> {
    if !rep.is_array() {
        return Err("USDC expected vec3 array".into());
    }
    if rep.payload == 0 {
        return Ok(Vec::new());
    }
    let elem_size: usize = match rep.ty {
        23 => 24,
        24 => 12,
        _ => return Err(format!("USDC unsupported vec3 array type {}", rep.ty)),
    };
    let mut pos = usdc_payload_pos(rep)?;
    let count = usdc_array_count(bytes, &mut pos, ver)?;
    let total = count
        .checked_mul(elem_size)
        .ok_or_else(|| "USDC vec3 array size overflow".to_string())?;
    let data = usdc_slice(bytes, &mut pos, total)?;
    let mut out = Vec::with_capacity(count);
    for k in 0..count {
        let chunk = &data[k * elem_size..(k + 1) * elem_size];
        let v = if rep.ty == 23 {
            Vec3::new(
                f64::from_le_bytes(chunk[0..8].try_into().unwrap()),
                f64::from_le_bytes(chunk[8..16].try_into().unwrap()),
                f64::from_le_bytes(chunk[16..24].try_into().unwrap()),
            )
        } else {
            Vec3::new(
                f32::from_le_bytes(chunk[0..4].try_into().unwrap()) as f64,
                f32::from_le_bytes(chunk[4..8].try_into().unwrap()) as f64,
                f32::from_le_bytes(chunk[8..12].try_into().unwrap()) as f64,
            )
        };
        if !(v.x.is_finite() && v.y.is_finite() && v.z.is_finite()) {
            return Err("USDC vec3 array contains a non-finite value".into());
        }
        out.push(v);
    }
    Ok(out)
}

fn usdc_vec2_array(bytes: &[u8], rep: UsdcRep, ver: UsdcVersion) -> Result<Vec<[f32; 2]>, String> {
    if !rep.is_array() {
        return Err("USDC expected vec2 array".into());
    }
    if rep.payload == 0 {
        return Ok(Vec::new());
    }
    let elem_size: usize = match rep.ty {
        19 => 16,
        20 => 8,
        _ => return Err(format!("USDC unsupported vec2 array type {}", rep.ty)),
    };
    let mut pos = usdc_payload_pos(rep)?;
    let count = usdc_array_count(bytes, &mut pos, ver)?;
    let total = count
        .checked_mul(elem_size)
        .ok_or_else(|| "USDC vec2 array size overflow".to_string())?;
    let data = usdc_slice(bytes, &mut pos, total)?;
    let mut out = Vec::with_capacity(count);
    for k in 0..count {
        let chunk = &data[k * elem_size..(k + 1) * elem_size];
        let uv = if rep.ty == 19 {
            [
                f64::from_le_bytes(chunk[0..8].try_into().unwrap()) as f32,
                f64::from_le_bytes(chunk[8..16].try_into().unwrap()) as f32,
            ]
        } else {
            [
                f32::from_le_bytes(chunk[0..4].try_into().unwrap()),
                f32::from_le_bytes(chunk[4..8].try_into().unwrap()),
            ]
        };
        if !(uv[0].is_finite() && uv[1].is_finite()) {
            return Err("USDC vec2 array contains a non-finite value".into());
        }
        out.push(uv);
    }
    Ok(out)
}

fn usdc_int_array(bytes: &[u8], rep: UsdcRep, ver: UsdcVersion) -> Result<Vec<i64>, String> {
    if !rep.is_array() {
        return Err("USDC expected int array".into());
    }
    if rep.payload == 0 {
        return Ok(Vec::new());
    }
    let (elem_size, is64) = match rep.ty {
        3 | 4 => (4usize, false),
        5 | 6 => (8usize, true),
        _ => return Err(format!("USDC unsupported int array type {}", rep.ty)),
    };
    let mut pos = usdc_payload_pos(rep)?;
    let count = usdc_array_count(bytes, &mut pos, ver)?;
    if rep.is_compressed() && count >= 16 {
        return usdc_read_compressed_ints(bytes, &mut pos, count, is64);
    }
    if rep.is_compressed() && count < 16 {
        // Follows upstream: small arrays flagged compressed are stored
        // contiguously anyway.
    }
    let total = count
        .checked_mul(elem_size)
        .ok_or_else(|| "USDC int array size overflow".to_string())?;
    let data = usdc_slice(bytes, &mut pos, total)?;
    let mut out = Vec::with_capacity(count);
    for k in 0..count {
        let chunk = &data[k * elem_size..(k + 1) * elem_size];
        out.push(if is64 {
            i64::from_le_bytes(chunk.try_into().unwrap())
        } else {
            i32::from_le_bytes(chunk.try_into().unwrap()) as i64
        });
    }
    Ok(out)
}

#[allow(dead_code)]
fn usdc_float_array(bytes: &[u8], rep: UsdcRep, ver: UsdcVersion) -> Result<Vec<f64>, String> {
    if !rep.is_array() {
        return Err("USDC expected float array".into());
    }
    if rep.payload == 0 {
        return Ok(Vec::new());
    }
    let elem_size: usize = match rep.ty {
        8 => 4,
        9 => 8,
        _ => return Err(format!("USDC unsupported float array type {}", rep.ty)),
    };
    let mut pos = usdc_payload_pos(rep)?;
    let count = usdc_array_count(bytes, &mut pos, ver)?;
    if rep.is_compressed() && count >= 16 {
        let code = *bytes
            .get(pos)
            .ok_or_else(|| "USDC truncated float array code".to_string())?;
        pos += 1;
        match code {
            b'i' => {
                let ints = usdc_read_compressed_ints(bytes, &mut pos, count, false)?;
                return Ok(ints.into_iter().map(|v| v as f64).collect());
            }
            b't' => {
                let lut_size = usdc_u32(bytes, &mut pos)? as usize;
                let lut_total = lut_size
                    .checked_mul(elem_size)
                    .ok_or_else(|| "USDC float LUT overflow".to_string())?;
                let lut_data = usdc_slice(bytes, &mut pos, lut_total)?.to_vec();
                let decode_one = |chunk: &[u8]| -> f64 {
                    if elem_size == 8 {
                        f64::from_le_bytes(chunk.try_into().unwrap())
                    } else {
                        f32::from_le_bytes(chunk.try_into().unwrap()) as f64
                    }
                };
                let mut lut = Vec::with_capacity(lut_size);
                for k in 0..lut_size {
                    lut.push(decode_one(&lut_data[k * elem_size..(k + 1) * elem_size]));
                }
                let indexes = usdc_read_compressed_ints(bytes, &mut pos, count, false)?;
                let mut out = Vec::with_capacity(count);
                for &ix in &indexes {
                    let ix = usize::try_from(ix)
                        .map_err(|_| "USDC float LUT index negative".to_string())?;
                    out.push(
                        *lut.get(ix)
                            .ok_or_else(|| "USDC float LUT index out of range".to_string())?,
                    );
                }
                return Ok(out);
            }
            _ => {
                return Err(format!(
                    "USDC.bad compressed float array code {}",
                    code as char
                ))
            }
        }
    }
    let total = count
        .checked_mul(elem_size)
        .ok_or_else(|| "USDC float array size overflow".to_string())?;
    let data = usdc_slice(bytes, &mut pos, total)?;
    let mut out = Vec::with_capacity(count);
    for k in 0..count {
        let chunk = &data[k * elem_size..(k + 1) * elem_size];
        out.push(if elem_size == 8 {
            f64::from_le_bytes(chunk.try_into().unwrap())
        } else {
            f32::from_le_bytes(chunk.try_into().unwrap()) as f64
        });
    }
    Ok(out)
}

fn usdc_checked_usize(values: &[i64], what: &str) -> Result<Vec<usize>, String> {
    let mut out = Vec::with_capacity(values.len());
    for &v in values {
        out.push(usize::try_from(v).map_err(|_| format!("USDC {what} contains a negative value"))?);
    }
    Ok(out)
}

struct UsdcPrimInfo {
    path: String,
    type_name: Option<String>,
    attrs: HashMap<String, UsdcRep>,
    interpolations: HashMap<String, String>,
}

fn read_usdc_bytes_with_limits(bytes: &[u8], max_faces: usize) -> Result<PolyMesh, String> {
    let sections = read_usdc_toc(bytes)?;
    if bytes.len() < 11 {
        return Err("USDC missing bootstrap version".into());
    }
    let ver: UsdcVersion = (bytes[8], bytes[9], bytes[10]);
    if ver.0 != 0 || ver.1 < 4 {
        return Err(format!(
            "USDC crate version {}.{}.{} predates the compressed structural \
             format (0.4.0) and is not supported",
            ver.0, ver.1, ver.2
        ));
    }

    // TOKENS: [numTokens u64][uncompSize u64][compSize u64][TfFastCompression]
    let tok_sec = usdc_section(bytes, &sections, "TOKENS")?;
    let mut pos = 0usize;
    let num_tokens = usdc_u64(tok_sec, &mut pos)? as usize;
    let uncomp_size = usdc_u64(tok_sec, &mut pos)? as usize;
    let comp_size = usdc_u64(tok_sec, &mut pos)? as usize;
    let comp = usdc_slice(tok_sec, &mut pos, comp_size)?;
    let raw_tokens = usdc_tf_decompress(comp, uncomp_size)?;
    if raw_tokens.len() != uncomp_size {
        return Err("USDC TOKENS decompressed size mismatch".into());
    }
    // Audit F28: each token needs at least its NUL terminator byte; reject
    // header counts that cannot fit before allocating from the count.
    if num_tokens > raw_tokens.len() + 1 {
        return Err(format!(
            "USDC TOKENS claims {num_tokens} tokens but payload holds at most {}",
            raw_tokens.len() + 1
        ));
    }
    let mut tokens: Vec<String> = Vec::with_capacity(num_tokens);
    for chunk in raw_tokens.split(|&b| b == 0) {
        if tokens.len() >= num_tokens {
            break;
        }
        tokens.push(String::from_utf8_lossy(chunk).into_owned());
    }
    if tokens.len() != num_tokens {
        return Err(format!(
            "USDC TOKENS claims {num_tokens} tokens, found {}",
            tokens.len()
        ));
    }

    // FIELDS: [numFields u64][compressed token indexes][repsSize u64][TfFastCompression of u64 reps]
    let fields_sec = usdc_section(bytes, &sections, "FIELDS")?;
    let mut pos = 0usize;
    let num_fields = usdc_u64(fields_sec, &mut pos)? as usize;
    let field_token_idx = usdc_read_compressed_ints(fields_sec, &mut pos, num_fields, false)?;
    let reps_size = usdc_u64(fields_sec, &mut pos)? as usize;
    let reps_comp = usdc_slice(fields_sec, &mut pos, reps_size)?;
    let reps_raw = usdc_tf_decompress(reps_comp, num_fields.saturating_mul(8))?;
    if reps_raw.len() != num_fields.saturating_mul(8) {
        return Err("USDC FIELDS value-rep decompressed size mismatch".into());
    }
    let mut fields: Vec<(usize, UsdcRep)> = Vec::with_capacity(num_fields);
    for i in 0..num_fields {
        let tok_idx = usize::try_from(field_token_idx[i])
            .map_err(|_| "USDC FIELDS token index negative".to_string())?;
        if tok_idx >= tokens.len() {
            return Err(format!("USDC FIELDS token index {tok_idx} out of range"));
        }
        let raw = u64::from_le_bytes(reps_raw[i * 8..i * 8 + 8].try_into().unwrap());
        fields.push((tok_idx, usdc_decode_rep(raw)));
    }

    // FIELDSETS: [numFieldSetVals u64][compressed ints], flat groups of
    // field indexes terminated by the sentinel FieldIndex (~0u32 == -1).
    let fs_sec = usdc_section(bytes, &sections, "FIELDSETS")?;
    let mut pos = 0usize;
    let num_fs_vals = usdc_u64(fs_sec, &mut pos)? as usize;
    let fieldsets = usdc_read_compressed_ints(fs_sec, &mut pos, num_fs_vals, false)?;

    // PATHS: [totalPaths u64][encodedPaths u64][pathIndexes][elementTokenIndexes][jumps]
    let paths_sec = usdc_section(bytes, &sections, "PATHS")?;
    let mut pos = 0usize;
    let total_paths = usdc_u64(paths_sec, &mut pos)? as usize;
    let encoded_paths = usdc_u64(paths_sec, &mut pos)? as usize;
    let path_indexes = usdc_read_compressed_ints(paths_sec, &mut pos, encoded_paths, false)?;
    let elem_tokens = usdc_read_compressed_ints(paths_sec, &mut pos, encoded_paths, false)?;
    let jumps = usdc_read_compressed_ints(paths_sec, &mut pos, encoded_paths, false)?;
    // Audit F28: total paths can only modestly exceed the encoded count
    // (unencoded entries are empty paths); bound the allocation by it too.
    if total_paths > encoded_paths.saturating_mul(2).saturating_add(16) {
        return Err("USDC PATHS total path count implausible for encoded count".into());
    }
    let mut paths: Vec<Option<String>> = vec![None; total_paths];
    {
        // Iterative form of _BuildDecompressedPathsImpl: sibling subtrees
        // are pushed on a stack and processed after the child subtree.
        let mut stack: Vec<(usize, Option<String>)> = vec![(0, None)];
        while let Some((start, start_parent)) = stack.pop() {
            let mut cur = start;
            let mut parent = start_parent;
            while cur < encoded_paths {
                let this = cur;
                cur += 1;
                let pidx = usize::try_from(path_indexes[this] as i32 as u32)
                    .map_err(|_| "USDC PATHS path index overflow".to_string())?;
                if pidx >= total_paths {
                    return Err(format!("USDC PATHS path index {pidx} out of range"));
                }
                let cur_path = match &parent {
                    None => "/".to_string(),
                    Some(parent) => {
                        let tok_signed = elem_tokens[this];
                        let tok_idx = usize::try_from(tok_signed.unsigned_abs())
                            .map_err(|_| "USDC PATHS token index overflow".to_string())?;
                        let tok = tokens.get(tok_idx).ok_or_else(|| {
                            format!("USDC PATHS token index {tok_idx} out of range")
                        })?;
                        if tok_signed < 0 {
                            format!("{parent}.{tok}")
                        } else if parent == "/" {
                            format!("/{tok}")
                        } else {
                            format!("{parent}/{tok}")
                        }
                    }
                };
                paths[pidx] = Some(cur_path.clone());
                let jump = jumps[this];
                let has_child = jump > 0 || jump == -1;
                let has_sibling = jump >= 0;
                if has_child && has_sibling {
                    let sibling = this
                        .checked_add(usize::try_from(jump).unwrap_or(usize::MAX))
                        .ok_or_else(|| "USDC PATHS jump overflow".to_string())?;
                    if sibling >= encoded_paths {
                        return Err("USDC PATHS sibling jump out of range".into());
                    }
                    stack.push((sibling, parent.clone()));
                }
                if has_child {
                    parent = Some(cur_path);
                }
                if !has_child && !has_sibling {
                    break;
                }
            }
        }
    }
    let paths: Vec<String> = paths
        .into_iter()
        .enumerate()
        .map(|(i, p)| p.ok_or_else(|| format!("USDC PATHS path {i} was never encoded")))
        .collect::<Result<_, _>>()?;

    // SPECS: [numSpecs u64][pathIndexes][fieldSetIndexes][specTypes]
    let specs_sec = usdc_section(bytes, &sections, "SPECS")?;
    let mut pos = 0usize;
    let num_specs = usdc_u64(specs_sec, &mut pos)? as usize;
    let spec_paths = usdc_read_compressed_ints(specs_sec, &mut pos, num_specs, false)?;
    let spec_fieldsets = usdc_read_compressed_ints(specs_sec, &mut pos, num_specs, false)?;
    let spec_types = usdc_read_compressed_ints(specs_sec, &mut pos, num_specs, false)?;

    // Assemble prims from specs. Spec types: 1 attribute, 6 prim, 7 pseudo-root.
    let mut root_fields: HashMap<String, UsdcRep> = HashMap::new();
    let mut prims: Vec<UsdcPrimInfo> = Vec::new();
    let mut prim_by_path: HashMap<String, usize> = HashMap::new();
    let prim_index = |path: &str,
                      prims: &mut Vec<UsdcPrimInfo>,
                      by_path: &mut HashMap<String, usize>|
     -> usize {
        if let Some(&i) = by_path.get(path) {
            return i;
        }
        let i = prims.len();
        prims.push(UsdcPrimInfo {
            path: path.to_string(),
            type_name: None,
            attrs: HashMap::new(),
            interpolations: HashMap::new(),
        });
        by_path.insert(path.to_string(), i);
        i
    };
    for s in 0..num_specs {
        let pidx = usize::try_from(spec_paths[s] as i32 as u32)
            .map_err(|_| "USDC SPECS path index overflow".to_string())?;
        let path = paths
            .get(pidx)
            .ok_or_else(|| format!("USDC SPECS path index {pidx} out of range"))?
            .clone();
        let fs_start = usize::try_from(spec_fieldsets[s] as i32 as u32)
            .map_err(|_| "USDC SPECS field-set index overflow".to_string())?;
        // Field-set entries from fs_start until the -1 sentinel.
        let mut spec_fields: Vec<(String, UsdcRep)> = Vec::new();
        let mut f = fs_start;
        while f < fieldsets.len() {
            let v = fieldsets[f];
            if v == -1 {
                break;
            }
            let fidx = usize::try_from(v as i32 as u32)
                .map_err(|_| "USDC FIELDSETS field index overflow".to_string())?;
            let (tok_idx, rep) = *fields
                .get(fidx)
                .ok_or_else(|| format!("USDC FIELDSETS field index {fidx} out of range"))?;
            spec_fields.push((tokens[tok_idx].clone(), rep));
            f += 1;
        }
        match spec_types[s] {
            7 => {
                for (name, rep) in spec_fields {
                    root_fields.entry(name).or_insert(rep);
                }
            }
            6 => {
                let idx = prim_index(&path, &mut prims, &mut prim_by_path);
                for (name, rep) in &spec_fields {
                    if name == "typeName" {
                        prims[idx].type_name = Some(usdc_token(&tokens, *rep)?);
                    }
                }
            }
            1 => {
                let Some(dot) = path.rfind('.') else { continue };
                let (parent, attr) = (&path[..dot], &path[dot + 1..]);
                let idx = prim_index(parent, &mut prims, &mut prim_by_path);
                for (name, rep) in &spec_fields {
                    match name.as_str() {
                        "default" => {
                            prims[idx].attrs.entry(attr.to_string()).or_insert(*rep);
                        }
                        "interpolation" => {
                            if let Ok(v) = usdc_token(&tokens, *rep) {
                                prims[idx]
                                    .interpolations
                                    .entry(attr.to_string())
                                    .or_insert(v);
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    let yup = match root_fields.get("upAxis") {
        Some(rep) => usdc_token(&tokens, *rep)? == "Y",
        None => false,
    };

    let mut mesh = PolyMesh::new();
    let mut normal_acc: Vec<Vec3> = Vec::new();
    let mut normal_cnt: Vec<u32> = Vec::new();
    let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::new();

    for prim in prims
        .iter()
        .filter(|p| p.type_name.as_deref() == Some("Mesh"))
    {
        let Some(&points_rep) = prim.attrs.get("points") else {
            continue;
        };
        let Some(&counts_rep) = prim.attrs.get("faceVertexCounts") else {
            continue;
        };
        let Some(&indices_rep) = prim.attrs.get("faceVertexIndices") else {
            continue;
        };
        let orig_pts = usdc_vec3_array(bytes, points_rep, ver)?;
        let counts_i = usdc_int_array(bytes, counts_rep, ver)?;
        let counts = usdc_checked_usize(&counts_i, "faceVertexCounts")?;
        let indices_i = usdc_int_array(bytes, indices_rep, ver)?;
        let indices = usdc_checked_usize(&indices_i, "faceVertexIndices")?;
        // EF-N5 residual (USDC analog of the USDA check above).
        if orig_pts.is_empty() {
            return Err("USDC Mesh prim has empty points".into());
        }
        if counts.is_empty() {
            return Err("USDC Mesh prim has empty faceVertexCounts".into());
        }
        if indices.is_empty() {
            return Err("USDC Mesh prim has empty faceVertexIndices".into());
        }
        // Ancestor xform chain, innermost prim first (GEO-03).
        let mut chain: Vec<(Option<[f64; 3]>, Option<[f64; 3]>, Option<[f64; 3]>)> = Vec::new();
        {
            let mut levels: Vec<String> = vec![prim.path.clone()];
            let mut cur = prim.path.clone();
            while let Some(idx) = cur.rfind('/') {
                if idx == 0 {
                    levels.push("/".to_string());
                    break;
                }
                cur.truncate(idx);
                levels.push(cur.clone());
            }
            for lvl in &levels {
                let mut t = None;
                let mut r = None;
                let mut s = None;
                if let Some(&pi) = prim_by_path.get(lvl) {
                    let anc = &prims[pi];
                    if let Some(&rep) = anc.attrs.get("xformOp:translate") {
                        t = Some(usdc_vec3_scalar(bytes, rep)?);
                    }
                    if let Some(&rep) = anc.attrs.get("xformOp:rotateXYZ") {
                        r = Some(usdc_vec3_scalar(bytes, rep)?);
                    }
                    if let Some(&rep) = anc.attrs.get("xformOp:scale") {
                        s = Some(usdc_vec3_scalar(bytes, rep)?);
                    }
                }
                chain.push((t, r, s));
            }
        }
        let apply_chain = |p: Vec3, with_translation: bool| -> Vec3 {
            let mut q = p;
            for (ct, cr, cs) in &chain {
                if with_translation {
                    q = Vec3::new(
                        q.x * cs.map_or(1.0, |s| s[0]),
                        q.y * cs.map_or(1.0, |s| s[1]),
                        q.z * cs.map_or(1.0, |s| s[2]),
                    );
                } else {
                    q = Vec3::new(
                        q.x / cs.map_or(1.0, |s| if s[0] != 0.0 { s[0] } else { 1.0 }),
                        q.y / cs.map_or(1.0, |s| if s[1] != 0.0 { s[1] } else { 1.0 }),
                        q.z / cs.map_or(1.0, |s| if s[2] != 0.0 { s[2] } else { 1.0 }),
                    );
                }
                if let Some(r) = cr {
                    let (rx, ry, rz) = (r[0].to_radians(), r[1].to_radians(), r[2].to_radians());
                    let (sx, cx) = (rx.sin(), rx.cos());
                    let (sy, cy) = (ry.sin(), ry.cos());
                    let (sz, cz) = (rz.sin(), rz.cos());
                    q = Vec3::new(q.x, q.y * cx - q.z * sx, q.y * sx + q.z * cx);
                    q = Vec3::new(q.x * cy + q.z * sy, q.y, -q.x * sy + q.z * cy);
                    q = Vec3::new(q.x * cz - q.y * sz, q.x * sz + q.y * cz, q.z);
                }
                if with_translation {
                    if let Some(t) = ct {
                        q = q + Vec3::new(t[0], t[1], t[2]);
                    }
                }
            }
            if yup {
                Vec3::new(q.x, -q.z, q.y)
            } else {
                q
            }
        };
        let raw_pts: Vec<Vec3> = orig_pts.iter().map(|&p| apply_chain(p, true)).collect();

        let uvs: Vec<[f32; 2]> = match prim.attrs.get("primvars:st") {
            Some(&rep) => usdc_vec2_array(bytes, rep, ver)?,
            None => Vec::new(),
        };
        let uv_indices: Vec<usize> = match prim.attrs.get("primvars:st:indices") {
            Some(&rep) => {
                usdc_checked_usize(&usdc_int_array(bytes, rep, ver)?, "primvars:st:indices")?
            }
            None => Vec::new(),
        };
        let (normals_name, normals_raw, normal_interp): (Option<&str>, Vec<Vec3>, Option<String>) =
            if let Some(&rep) = prim.attrs.get("primvars:normals") {
                (
                    Some("primvars:normals"),
                    usdc_vec3_array(bytes, rep, ver)?,
                    prim.interpolations.get("primvars:normals").cloned(),
                )
            } else if let Some(&rep) = prim.attrs.get("normals") {
                (
                    Some("normals"),
                    usdc_vec3_array(bytes, rep, ver)?,
                    prim.interpolations.get("normals").cloned(),
                )
            } else {
                (None, Vec::new(), None)
            };
        let normal_indices: Vec<usize> = match normals_name {
            Some("primvars:normals") => match prim.attrs.get("primvars:normals:indices") {
                Some(&rep) => usdc_checked_usize(
                    &usdc_int_array(bytes, rep, ver)?,
                    "primvars:normals:indices",
                )?,
                None => Vec::new(),
            },
            Some("normals") => match prim.attrs.get("normals:indices") {
                Some(&rep) => {
                    usdc_checked_usize(&usdc_int_array(bytes, rep, ver)?, "normals:indices")?
                }
                None => Vec::new(),
            },
            _ => Vec::new(),
        };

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
        let mut cursor = 0usize;
        for (face_idx, &cnt) in counts.iter().enumerate() {
            if cursor + cnt > indices.len() {
                return Err("USDC faceVertexIndices shorter than sum of faceVertexCounts".into());
            }
            let slice = &indices[cursor..cursor + cnt];
            let mut ring: SmallVec<[usize; 4]> = SmallVec::with_capacity(cnt);
            let mut ring_uvs: Vec<[f32; 2]> = Vec::new();
            let mut ring_cns: Vec<Vec3> = Vec::new();
            for (k, &vi) in slice.iter().enumerate() {
                if vi >= raw_pts.len() {
                    return Err(format!("USDC face vertex index {vi} out of range"));
                }
                let p = raw_pts[vi];
                let key = (
                    (p.x * quant).round() as i64,
                    (p.y * quant).round() as i64,
                    (p.z * quant).round() as i64,
                );
                let mapped = *weld.entry(key).or_insert_with(|| mesh.add_vert(p));
                let mut corner_q: Option<Vec3> = None;
                if !normals_raw.is_empty() {
                    let ni = if !normal_indices.is_empty() {
                        normal_indices.get(cursor + k).copied().unwrap_or(vi)
                    } else {
                        match normal_interp.as_deref() {
                            Some("uniform") => face_idx.min(normals_raw.len() - 1),
                            Some("constant") => 0,
                            Some("faceVarying") => cursor + k,
                            Some("vertex") => vi,
                            _ if normals_raw.len() == indices.len() => cursor + k,
                            _ => vi,
                        }
                    };
                    if let Some(&n0) = normals_raw.get(ni) {
                        let q = apply_chain(n0, false);
                        if normal_acc.len() <= mapped {
                            normal_acc.resize(mapped + 1, Vec3::ZERO);
                            normal_cnt.resize(mapped + 1, 0);
                        }
                        normal_acc[mapped] = normal_acc[mapped] + q;
                        normal_cnt[mapped] += 1;
                        corner_q = Some(q);
                    }
                }
                if ring.last().copied() != Some(mapped) {
                    ring.push(mapped);
                    if let Some(q) = corner_q {
                        ring_cns.push(if q.len_sq() > 1e-18 { q.normalized() } else { q });
                    }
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
                ring_cns.pop();
            }
            if ring.len() >= 3 {
                if mesh.faces.len() >= max_faces {
                    return Err(format!("USDC exceeds max face budget ({max_faces})"));
                }
                let mut f = Face::new(ring, mesh.alloc_lineage(), 0).with_tag("imported");
                if ring_uvs.len() == f.verts.len() {
                    f.uvs = ring_uvs;
                }
                // Audit F6: per-corner split normals verbatim.
                if ring_cns.len() == f.verts.len() {
                    f.corner_normals = ring_cns;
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
                if a.len_sq() > 1e-18 {
                    a.normalized()
                } else {
                    Vec3::ZERO
                }
            })
            .collect();
    }
    if mesh.faces.is_empty() {
        return Err("USDC contained no valid Mesh geometry".into());
    }
    let inv = crate::invariants::MeshInvariants::compute(&mesh);
    if inv.boundary_edges == 0 && inv.signed_volume < 0.0 {
        mesh.flip_winding();
    }
    Ok(mesh)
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
    fn usda_invalid_tokens_error_instead_of_shifting_indices() {
        // Audit F30 regression: a non-finite point tuple or an unparseable
        // count/index token must error, never silently drop + shift.
        let bad_point = r#"#usda 1.0
(
    upAxis = "Z"
)
def Mesh "Quad" {
    point3f[] points = [(0, 0, 0), (nan, 0, 0), (1, 1, 0), (0, 1, 0)]
    int[] faceVertexCounts = [4]
    int[] faceVertexIndices = [0, 1, 2, 3]
}
"#;
        assert!(read_usd_bytes_with_limits(bad_point.as_bytes(), 1024 * 1024, 1000).is_err());
        // Audit REG-N3: a tuple whose tokens are all unparseable must also
        // error (previously dropped, shifting subsequent point indices).
        let bad_token = bad_point.replace("(nan, 0, 0)", "(x, y, z)");
        assert!(read_usd_bytes_with_limits(bad_token.as_bytes(), 1024 * 1024, 1000).is_err());
        // Audit EF-N5: a Mesh prim with points but no faceVertexCounts
        // must error instead of being silently skipped.
        let no_counts = r#"#usda 1.0
(
    upAxis = "Z"
)
def Mesh "Quad" {
    point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
    int[] faceVertexIndices = [0, 1, 2, 3]
}
"#;
        assert!(read_usd_bytes_with_limits(no_counts.as_bytes(), 1024 * 1024, 1000).is_err());
        let bad_count = r#"#usda 1.0
(
    upAxis = "Z"
)
def Mesh "Quad" {
    point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
    int[] faceVertexCounts = [x]
    int[] faceVertexIndices = [0, 1, 2, 3]
}
"#;
        assert!(read_usd_bytes_with_limits(bad_count.as_bytes(), 1024 * 1024, 1000).is_err());
        // Audit REG-N3 residual: an empty token inside a tuple must
        // error, not be dropped into a shorter tuple with shifted arity.
        let valid_quad = r#"#usda 1.0
(
    upAxis = "Z"
)
def Mesh "Quad" {
    point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
    int[] faceVertexCounts = [4]
    int[] faceVertexIndices = [0, 1, 2, 3]
}
"#;
        assert!(read_usd_bytes_with_limits(valid_quad.as_bytes(), 1024 * 1024, 1000).is_ok());
        // Audit REG-N3 residual (direct): an empty token inside a tuple
        // must error. Dropping it turns a 4-token tuple into an accepted
        // 3-token tuple with shifted semantics.
        assert!(parse_tuples("(1,,2)").is_err());
        assert!(parse_tuples("(1,2,)").is_err());
        assert!(parse_tuples("(1, 2, 3)").is_ok());
        // Same hole through the public importer: (1,, 0, 9) must not be
        // accepted as the point (1, 0, 9).
        let hole = valid_quad.replace("(1, 0, 0)", "(1,, 0, 9)");
        assert!(read_usd_bytes_with_limits(hole.as_bytes(), 1024 * 1024, 1000).is_err());
        // Audit EF-N5 residual: present-but-empty topology/point arrays
        // must error, not silently skip the prim. A second prim after a
        // valid one discriminates: skipping it would import Ok.
        const EXTRA_EMPTY_COUNTS: &str = r#"
def Mesh "EmptyCounts" {
    point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
    int[] faceVertexCounts = []
    int[] faceVertexIndices = [0, 1, 2, 3]
}
"#;
        const EXTRA_EMPTY_POINTS: &str = r#"
def Mesh "EmptyPoints" {
    point3f[] points = []
    int[] faceVertexCounts = [4]
    int[] faceVertexIndices = [0, 1, 2, 3]
}
"#;
        const EXTRA_EMPTY_INDICES: &str = r#"
def Mesh "EmptyIndices" {
    point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
    int[] faceVertexCounts = [4]
    int[] faceVertexIndices = []
}
"#;
        for extra in [EXTRA_EMPTY_COUNTS, EXTRA_EMPTY_POINTS, EXTRA_EMPTY_INDICES] {
            let combined = format!("{valid_quad}{extra}");
            assert!(read_usd_bytes_with_limits(combined.as_bytes(), 1024 * 1024, 1000).is_err());
        }
        // The valid quad on its own still imports after the extras fail.
        assert!(read_usd_bytes_with_limits(valid_quad.as_bytes(), 1024 * 1024, 1000).is_ok());
    }

    #[test]
    fn usdc_toc_huge_offset_errors_without_panic() {
        // Audit REG-N5 regression: toc_offset near usize::MAX must Err via
        // checked arithmetic, never wrap the bounds check and panic.
        let mut hdr = b"PXR-USDC\x00\x08\x00\x00\x00\x00\x00\x00".to_vec();
        hdr.extend_from_slice(&(u64::MAX - 1).to_le_bytes());
        hdr.resize(96, 0);
        assert!(read_usd_bytes_with_limits(&hdr, 1024 * 1024, 1000).is_err());
    }

    #[test]
    fn usdc_compressed_ints_reject_huge_count_without_panic() {
        // Audit F28 regression: count near usize::MAX must Err via checked
        // arithmetic, never overflow-panic or attempt a giant allocation.
        let buf = [1u8, 0, 0, 0, 0, 0, 0, 0, 0];
        let mut pos = 0usize;
        assert!(usdc_read_compressed_ints(&buf, &mut pos, usize::MAX / 2 + 1, false).is_err());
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
    fn usdc_blender_cube_fixture_decodes_meshes_uvs_and_uniform_normals() {
        // GEO-03: real PXR-USDC crate exported by Blender 5.3.1 from its
        // default scene (two overlapping unit cubes under Xform prims).
        // Exercises TOKENS/FIELDS/FIELDSETS/PATHS/SPECS, compressed-int
        // arrays (faceVertexIndices, primvars:st:indices), Vec3f points,
        // faceVarying UV indices, and uniform-interpolation normals
        // (one normal per face).
        let bytes = include_bytes!("test_fixtures/blender_cube.usdc");
        let m = read_usd_bytes_with_limits(bytes, 1024 * 1024, 10_000).unwrap();
        assert_eq!(m.faces.len(), 12);
        assert_eq!(m.verts.len(), 8);
        // Two coincident closed cubes: signed volume double-counts.
        assert!(
            (m.signed_volume().abs() - 16.0).abs() < 1e-6,
            "signed volume {}",
            m.signed_volume()
        );
        assert_eq!(m.faces[0].uvs.len(), 4);
        assert_eq!(m.vertex_normals.len(), m.verts.len());
        for n in &m.vertex_normals {
            assert!(
                (n.len() - 1.0).abs() < 1e-9
                    && (n.x.abs() - 1.0 / 3f64.sqrt()).abs() < 1e-9
                    && (n.y.abs() - 1.0 / 3f64.sqrt()).abs() < 1e-9
                    && (n.z.abs() - 1.0 / 3f64.sqrt()).abs() < 1e-9,
                "corner normal should be the normalized face-normal average: {n:?}"
            );
        }
        assert!(
            matches!(m.verts.first(), Some(v) if v.x.abs() == 1.0 && v.y.abs() == 1.0 && v.z.abs() == 1.0)
        );
        // Audit F6: uniform normals persist per corner on every face.
        assert!(
            m.faces
                .iter()
                .all(|f| f.corner_normals.len() == f.verts.len()
                    && f.corner_normals.iter().all(|n| (n.len() - 1.0).abs() < 1e-6)),
            "F6: USDC uniform normals must be stored per corner"
        );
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
        // Audit F6: per-corner split normals on the face too.
        assert_eq!(m.faces.len(), 1);
        assert!(
            m.faces[0]
                .corner_normals
                .iter()
                .all(|n| (n.len() - 1.0).abs() < 1e-12 && n.z > 0.999),
            "per-corner +z normals expected: {:?}",
            m.faces[0].corner_normals
        );
        assert_eq!(m.faces[0].corner_normals.len(), m.faces[0].verts.len());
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
