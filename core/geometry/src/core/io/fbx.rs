//! Pure-Rust FBX (`.fbx` binary v7100–v7700 and ASCII) mesh importer.
//!
//! Parses `Geometry` `"Mesh"` nodes (`Vertices`, `PolygonVertexIndex`,
//! `LayerElementUV` `UV`/`UVIndex`), applies connected `Model` local
//! TRS transforms (`Lcl Translation`/`Lcl Rotation`/`Lcl Scaling`), and
//! constructs clean welded [`PolyMesh`] geometry with UVs and material slots.

use crate::math::{Aabb, Vec3};
use crate::mesh::{Face, PolyMesh};
use crate::nodes::io_formats::inflate_zlib;
use smallvec::SmallVec;
use std::collections::HashMap;

const FBX_BINARY_MAGIC: &[u8; 21] = b"Kaydara FBX Binary  \x00";

#[derive(Debug, Clone)]
#[allow(dead_code)]
enum FbxProp {
    I16(i16),
    Bool(bool),
    I32(i32),
    F32(f32),
    F64(f64),
    I64(i64),
    Str(String),
    F64Arr(Vec<f64>),
    I32Arr(Vec<i32>),
}

#[derive(Debug, Clone)]
struct FbxNode {
    name: String,
    props: Vec<FbxProp>,
    children: Vec<FbxNode>,
}

fn read_u16_le(b: &[u8], pos: &mut usize) -> Result<u16, String> {
    let s = b.get(*pos..*pos + 2).ok_or("FBX unexpected EOF (u16)")?;
    *pos += 2;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32_le(b: &[u8], pos: &mut usize) -> Result<u32, String> {
    let s = b.get(*pos..*pos + 4).ok_or("FBX unexpected EOF (u32)")?;
    *pos += 4;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64_le(b: &[u8], pos: &mut usize) -> Result<u64, String> {
    let s = b.get(*pos..*pos + 8).ok_or("FBX unexpected EOF (u64)")?;
    *pos += 8;
    Ok(u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}

fn read_array_raw(b: &[u8], pos: &mut usize, elem_size: usize) -> Result<(usize, Vec<u8>), String> {
    let count = read_u32_le(b, pos)? as usize;
    let encoding = read_u32_le(b, pos)?;
    let comp_len = read_u32_le(b, pos)? as usize;
    let slice = b.get(*pos..*pos + comp_len).ok_or("FBX array EOF")?;
    *pos += comp_len;
    let raw = if encoding == 0 {
        slice.to_vec()
    } else if encoding == 1 {
        inflate_zlib(slice).map_err(|e| format!("FBX zlib array: {e}"))?
    } else {
        return Err(format!("FBX unsupported array encoding {encoding}"));
    };
    let expected = count.checked_mul(elem_size).ok_or("FBX array overflow")?;
    if raw.len() < expected {
        return Err("FBX array payload smaller than expected element count".into());
    }
    Ok((count, raw))
}

fn read_fbx_prop(b: &[u8], pos: &mut usize) -> Result<FbxProp, String> {
    let ty = *b.get(*pos).ok_or("FBX EOF at prop type")? as char;
    *pos += 1;
    match ty {
        'Y' => Ok(FbxProp::I16(read_u16_le(b, pos)? as i16)),
        'C' => {
            let v = *b.get(*pos).ok_or("FBX EOF bool")? != 0;
            *pos += 1;
            Ok(FbxProp::Bool(v))
        }
        'I' => Ok(FbxProp::I32(read_u32_le(b, pos)? as i32)),
        'F' => Ok(FbxProp::F32(f32::from_bits(read_u32_le(b, pos)?))),
        'D' => Ok(FbxProp::F64(f64::from_bits(read_u64_le(b, pos)?))),
        'L' => Ok(FbxProp::I64(read_u64_le(b, pos)? as i64)),
        'S' | 'R' => {
            let len = read_u32_le(b, pos)? as usize;
            let s = b.get(*pos..*pos + len).ok_or("FBX string/raw EOF")?;
            *pos += len;
            Ok(FbxProp::Str(String::from_utf8_lossy(s).into_owned()))
        }
        'f' => {
            let (cnt, raw) = read_array_raw(b, pos, 4)?;
            let v = raw.chunks_exact(4).take(cnt)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f64)
                .collect();
            Ok(FbxProp::F64Arr(v))
        }
        'd' => {
            let (cnt, raw) = read_array_raw(b, pos, 8)?;
            let v = raw.chunks_exact(8).take(cnt)
                .map(|c| f64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]))
                .collect();
            Ok(FbxProp::F64Arr(v))
        }
        'i' => {
            let (cnt, raw) = read_array_raw(b, pos, 4)?;
            let v = raw.chunks_exact(4).take(cnt)
                .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            Ok(FbxProp::I32Arr(v))
        }
        'l' => {
            let (cnt, raw) = read_array_raw(b, pos, 8)?;
            let v = raw.chunks_exact(8).take(cnt)
                .map(|c| i64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]) as i32)
                .collect();
            Ok(FbxProp::I32Arr(v))
        }
        'b' => {
            let (cnt, raw) = read_array_raw(b, pos, 1)?;
            Ok(FbxProp::I32Arr(raw.into_iter().take(cnt).map(|v| v as i32).collect()))
        }
        other => Err(format!("FBX unknown property type '{other}'")),
    }
}

fn read_fbx_node(b: &[u8], pos: &mut usize, v7500: bool) -> Result<Option<FbxNode>, String> {
    let sentinel_len = if v7500 { 25usize } else { 13usize };
    if *pos + sentinel_len > b.len() {
        return Err("FBX truncated node header".into());
    }
    let (end_offset, num_props, _prop_list_len) = if v7500 {
        (
            read_u64_le(b, pos)? as usize,
            read_u64_le(b, pos)? as usize,
            read_u64_le(b, pos)? as usize,
        )
    } else {
        (
            read_u32_le(b, pos)? as usize,
            read_u32_le(b, pos)? as usize,
            read_u32_le(b, pos)? as usize,
        )
    };
    let name_len = *b.get(*pos).ok_or("FBX node name len EOF")? as usize;
    *pos += 1;
    if end_offset == 0 && name_len == 0 {
        return Ok(None);
    }
    let name_bytes = b.get(*pos..*pos + name_len).ok_or("FBX node name EOF")?;
    *pos += name_len;
    let name = String::from_utf8_lossy(name_bytes).into_owned();
    let mut props = Vec::with_capacity(num_props.min(64));
    for _ in 0..num_props {
        props.push(read_fbx_prop(b, pos)?);
    }
    let mut children = Vec::new();
    if *pos < end_offset {
        if end_offset > b.len() {
            return Err("FBX node end_offset exceeds input".into());
        }
        while *pos + sentinel_len <= end_offset {
            match read_fbx_node(b, pos, v7500)? {
                Some(child) => children.push(child),
                None => break,
            }
        }
        *pos = end_offset;
    }
    Ok(Some(FbxNode { name, props, children }))
}

struct ParsedFbxGeom {
    id: i64,
    verts: Vec<Vec3>,
    poly_idx: Vec<i32>,
    uvs: Vec<[f32; 2]>,
    uv_idx: Vec<i32>,
    uv_by_vert: bool,
    normals: Vec<Vec3>,
    norm_idx: Vec<i32>,
    norm_by_vert: bool,
    mat_indices: Vec<i32>,
}

fn prop_f64(p: &FbxProp) -> Option<f64> {
    match *p {
        FbxProp::F64(v) => Some(v),
        FbxProp::F32(v) => Some(v as f64),
        FbxProp::I32(v) => Some(v as f64),
        FbxProp::I64(v) => Some(v as f64),
        FbxProp::I16(v) => Some(v as f64),
        _ => None,
    }
}

fn extract_binary_fbx(
    bytes: &[u8],
) -> Result<Vec<(ParsedFbxGeom, ([f64; 3], [f64; 3], [f64; 3]))>, String> {
    if bytes.len() < 27 {
        return Err("FBX binary file too short".into());
    }
    let version = u32::from_le_bytes([bytes[23], bytes[24], bytes[25], bytes[26]]);
    let v7500 = version >= 7500;
    let mut pos = 27usize;
    let mut roots = Vec::new();
    while pos + if v7500 { 25 } else { 13 } <= bytes.len() {
        match read_fbx_node(bytes, &mut pos, v7500)? {
            Some(node) => roots.push(node),
            None => break,
        }
    }

    let mut geoms = Vec::new();
    let mut model_trs: HashMap<i64, ([f64; 3], [f64; 3], [f64; 3])> = HashMap::new();
    let mut geom_to_model: HashMap<i64, i64> = HashMap::new();

    for root in &roots {
        if root.name == "Objects" {
            for obj in &root.children {
                if obj.name == "Geometry" {
                    let is_mesh = obj.props.iter().any(|p| matches!(p, FbxProp::Str(s) if s == "Mesh"));
                    if !is_mesh {
                        continue;
                    }
                    let id = obj.props.first().and_then(|p| match p {
                        FbxProp::I64(id) => Some(*id),
                        FbxProp::I32(id) => Some(*id as i64),
                        _ => None,
                    }).unwrap_or(0);
                    let mut verts = Vec::new();
                    let mut poly_idx = Vec::new();
                    let mut uvs = Vec::new();
                    let mut uv_idx = Vec::new();
                    let mut uv_by_vert = false;
                    let mut normals: Vec<Vec3> = Vec::new();
                    let mut norm_idx: Vec<i32> = Vec::new();
                    let mut norm_by_vert = false;
                    let mut mat_indices = Vec::new();
                    for child in &obj.children {
                        if child.name == "Vertices" {
                            if let Some(FbxProp::F64Arr(arr)) = child.props.first() {
                                for c in arr.chunks_exact(3) {
                                    if !c[0].is_finite() || !c[1].is_finite() || !c[2].is_finite() {
                                        return Err("FBX contains non-finite vertex coordinate".into());
                                    }
                                    verts.push(Vec3::new(c[0], c[1], c[2]));
                                }
                            }
                        } else if child.name == "PolygonVertexIndex" {
                            if let Some(FbxProp::I32Arr(arr)) = child.props.first() {
                                poly_idx = arr.clone();
                            }
                        } else if child.name == "LayerElementUV" && uvs.is_empty() {
                            for sub in &child.children {
                                match sub.name.as_str() {
                                    "MappingInformationType" => {
                                        if let Some(FbxProp::Str(s)) = sub.props.first() {
                                            uv_by_vert = s == "ByVertice" || s == "ByVertex";
                                        }
                                    }
                                    "UV" => {
                                        if let Some(FbxProp::F64Arr(arr)) = sub.props.first() {
                                            uvs = arr.chunks_exact(2)
                                                .map(|c| [c[0] as f32, c[1] as f32])
                                                .collect();
                                        }
                                    }
                                    "UVIndex" => {
                                        if let Some(FbxProp::I32Arr(arr)) = sub.props.first() {
                                            uv_idx = arr.clone();
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        } else if child.name == "LayerElementNormal" && normals.is_empty() {
                            for sub in &child.children {
                                match sub.name.as_str() {
                                    "MappingInformationType" => {
                                        if let Some(FbxProp::Str(s)) = sub.props.first() {
                                            norm_by_vert = s == "ByVertice" || s == "ByVertex";
                                        }
                                    }
                                    "Normals" => {
                                        if let Some(FbxProp::F64Arr(arr)) = sub.props.first() {
                                            for c in arr.chunks_exact(3) {
                                                if c.iter().all(|v| v.is_finite()) {
                                                    normals.push(Vec3::new(c[0], c[1], c[2]));
                                                }
                                            }
                                        }
                                    }
                                    "NormalsIndex" => {
                                        if let Some(FbxProp::I32Arr(arr)) = sub.props.first() {
                                            norm_idx = arr.clone();
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        } else if child.name == "LayerElementMaterial" {
                            for sub in &child.children {
                                if sub.name == "Materials" {
                                    if let Some(FbxProp::I32Arr(arr)) = sub.props.first() {
                                        mat_indices = arr.clone();
                                    }
                                }
                            }
                        }
                    }
                    if !verts.is_empty() && !poly_idx.is_empty() {
                        geoms.push(ParsedFbxGeom { id, verts, poly_idx, uvs, uv_idx, uv_by_vert, normals, norm_idx, norm_by_vert, mat_indices });
                    }
                } else if obj.name == "Model" {
                    let id = obj.props.first().and_then(|p| match p {
                        FbxProp::I64(id) => Some(*id),
                        FbxProp::I32(id) => Some(*id as i64),
                        _ => None,
                    }).unwrap_or(0);
                    let mut trs = ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
                    for sub in &obj.children {
                        if sub.name == "Properties70" {
                            for p70 in &sub.children {
                                if p70.name != "P" || p70.props.len() < 7 {
                                    continue;
                                }
                                let (Some(x), Some(y), Some(z)) = (
                                    prop_f64(&p70.props[4]),
                                    prop_f64(&p70.props[5]),
                                    prop_f64(&p70.props[6]),
                                ) else {
                                    continue;
                                };
                                match p70.props.first() {
                                    Some(FbxProp::Str(s)) if s == "Lcl Translation" => trs.0 = [x, y, z],
                                    Some(FbxProp::Str(s)) if s == "Lcl Rotation" => trs.1 = [x, y, z],
                                    Some(FbxProp::Str(s)) if s == "Lcl Scaling" => trs.2 = [x, y, z],
                                    _ => {}
                                }
                            }
                        }
                    }
                    model_trs.insert(id, trs);
                }
            }
        } else if root.name == "Connections" {
            for c in &root.children {
                if c.name == "C" && c.props.len() >= 3 {
                    if let (Some(FbxProp::Str(kind)), Some(FbxProp::I64(child)), Some(FbxProp::I64(parent))) =
                        (c.props.first(), c.props.get(1), c.props.get(2))
                    {
                        if kind == "OO" {
                            geom_to_model.insert(*child, *parent);
                        }
                    }
                }
            }
        }
    }

    Ok(geoms
        .into_iter()
        .map(|g| {
            let trs = geom_to_model
                .get(&g.id)
                .and_then(|mid| model_trs.get(mid).copied())
                .unwrap_or(([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]));
            (g, trs)
        })
        .collect())
}

fn parse_ascii_numbers<T: std::str::FromStr>(text: &str) -> Vec<T> {
    text.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<T>().ok())
        .collect()
}

fn find_block_payload<'a>(block: &'a str, key: &str) -> Option<&'a str> {
    let idx = block.find(key)?;
    let brace = block[idx..].find('{')? + idx;
    let mut depth = 0usize;
    for (off, ch) in block[brace..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    let inner = &block[brace + 1..brace + off];
                    return Some(inner.find("a:").map(|ai| &inner[ai + 2..]).unwrap_or(inner));
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_ascii_lcl(body: &str, prop: &str) -> Option<[f64; 3]> {
    let needle = format!("\"{prop}\"");
    let mut search = 0usize;
    while let Some(rel) = body[search..].find(&needle) {
        let start = search + rel;
        let line_end = body[start..].find('\n').map(|i| start + i).unwrap_or(body.len());
        let line = &body[start..line_end];
        let nums: Vec<f64> = line
            .split(',')
            .filter_map(|t| t.trim().parse::<f64>().ok())
            .collect();
        if nums.len() >= 3 {
            let v = [nums[nums.len() - 3], nums[nums.len() - 2], nums[nums.len() - 1]];
            if v.iter().all(|n| n.is_finite()) {
                return Some(v);
            }
        }
        search = start + needle.len();
    }
    None
}

fn extract_ascii_fbx(
    text: &str,
) -> Result<Vec<(ParsedFbxGeom, ([f64; 3], [f64; 3], [f64; 3]))>, String> {
    let mut out = Vec::new();
    // ASCII FBX has no usable geometry->model ids in this scrape; match
    // Model->Geometry by the shared name suffix after "::".
    let mut model_trs_by_name: HashMap<String, ([f64; 3], [f64; 3], [f64; 3])> = HashMap::new();
    {
        let mut search = 0usize;
        while let Some(rel) = text[search..].find("Model:") {
            let start = search + rel;
            let Some(brace_rel) = text[start..].find('{') else { break };
            let brace = start + brace_rel;
            let header = &text[start..brace];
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
            search = end;
            let Some(name) = header.split("::").nth(1).and_then(|s| s.split('"').next()) else {
                continue;
            };
            let name = name.trim().to_string();
            if name.is_empty() {
                continue;
            }
            let body = &text[brace..end];
            let mut trs = ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
            if let Some(v) = parse_ascii_lcl(body, "Lcl Translation") {
                trs.0 = v;
            }
            if let Some(v) = parse_ascii_lcl(body, "Lcl Rotation") {
                trs.1 = v;
            }
            if let Some(v) = parse_ascii_lcl(body, "Lcl Scaling") {
                trs.2 = v;
            }
            model_trs_by_name.insert(name, trs);
        }
    }
    let mut search_from = 0usize;
    while let Some(rel) = text[search_from..].find("Geometry:") {
        let start = search_from + rel;
        let Some(brace_rel) = text[start..].find('{') else { break };
        let brace = start + brace_rel;
        let header = &text[start..brace];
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
        search_from = end;
        if !header.contains("\"Mesh\"") {
            continue;
        }
        let body = &text[brace..end];
        let mut verts = Vec::new();
        if let Some(vp) = find_block_payload(body, "Vertices:") {
            let nums: Vec<f64> = parse_ascii_numbers(vp);
            for c in nums.chunks_exact(3) {
                if !c[0].is_finite() || !c[1].is_finite() || !c[2].is_finite() {
                    return Err("FBX ASCII contains non-finite vertex".into());
                }
                verts.push(Vec3::new(c[0], c[1], c[2]));
            }
        }
        let poly_idx: Vec<i32> = find_block_payload(body, "PolygonVertexIndex:")
            .map(parse_ascii_numbers)
            .unwrap_or_default();
        let mut uvs = Vec::new();
        let mut uv_idx = Vec::new();
        let mut uv_by_vert = false;
        let mut normals: Vec<Vec3> = Vec::new();
        let mut norm_idx: Vec<i32> = Vec::new();
        let mut norm_by_vert = false;
        if let Some(uv_blk) = body.find("LayerElementUV:").and_then(|u| {
            let b0 = body[u..].find('{')? + u;
            Some(&body[b0..])
        }) {
            uv_by_vert = uv_blk.contains("\"ByVertice\"") || uv_blk.contains("\"ByVertex\"");
            if let Some(u_pay) = find_block_payload(uv_blk, "UV:") {
                let nums: Vec<f64> = parse_ascii_numbers(u_pay);
                uvs = nums.chunks_exact(2).map(|c| [c[0] as f32, c[1] as f32]).collect();
            }
            if let Some(ui_pay) = find_block_payload(uv_blk, "UVIndex:") {
                uv_idx = parse_ascii_numbers(ui_pay);
            }
        }
        if let Some(n_blk) = body.find("LayerElementNormal:").and_then(|u| {
            let b0 = body[u..].find('{')? + u;
            Some(&body[b0..])
        }) {
            norm_by_vert = n_blk.contains("\"ByVertice\"") || n_blk.contains("\"ByVertex\"");
            if let Some(n_pay) = find_block_payload(n_blk, "Normals:") {
                let nums: Vec<f64> = parse_ascii_numbers(n_pay);
                for c in nums.chunks_exact(3) {
                    if c.iter().all(|v| v.is_finite()) {
                        normals.push(Vec3::new(c[0], c[1], c[2]));
                    }
                }
            }
            if let Some(ni_pay) = find_block_payload(n_blk, "NormalsIndex:") {
                norm_idx = parse_ascii_numbers(ni_pay);
            }
        }
        if !verts.is_empty() && !poly_idx.is_empty() {
            let geom_name = header
                .split("::")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            let trs = model_trs_by_name
                .get(&geom_name)
                .copied()
                .unwrap_or(([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]));
            out.push((
                ParsedFbxGeom {
                    id: 0,
                    verts,
                    poly_idx,
                    uvs,
                    uv_idx,
                    uv_by_vert,
                    normals,
                    norm_idx,
                    norm_by_vert,
                    mat_indices: Vec::new(),
                },
                trs,
            ));
        }
    }
    Ok(out)
}

/// Writes an ASCII FBX 7.4 scene (single Mesh geometry + identity Model)
/// readable by this crate's ASCII importer and standard FBX parsers
/// (GEO-03 export side). Normals come from `vertex_normals` when aligned,
/// else accumulated face normals; a UV layer is emitted only when every
/// face carries per-corner UVs; material slots are emitted when used.
pub fn write_fbx_ascii_bytes(mesh: &PolyMesh) -> Result<Vec<u8>, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("[CHECK] FBX export: empty mesh".into());
    }
    let normals: Vec<Vec3> =
        if mesh.vertex_normals.len() == mesh.verts.len() && !mesh.vertex_normals.is_empty() {
            mesh.vertex_normals
                .iter()
                .map(|&n| if n.len_sq() > 1e-18 { n.normalized() } else { Vec3::Z })
                .collect()
        } else {
            let mut acc = vec![Vec3::ZERO; mesh.verts.len()];
            for fi in 0..mesh.faces.len() {
                let n = mesh.face_normal(fi);
                for &vi in &mesh.faces[fi].verts {
                    if vi < acc.len() {
                        acc[vi] = acc[vi] + n;
                    }
                }
            }
            acc.iter()
                .map(|&n| if n.len_sq() > 1e-18 { n.normalized() } else { Vec3::Z })
                .collect()
        };
    let all_uv = mesh.faces.iter().all(|f| f.uvs.len() == f.verts.len());
    let any_mat = mesh.materials.len() > 1 || mesh.faces.iter().any(|f| f.mat_id > 0);

    let fmt = |v: f64| -> String { format!("{v}") };
    let mut s = String::new();
    s.push_str("; FBX 7.4.0 project file\n");
    s.push_str("FBXHeaderExtension:  {\n    FBXHeaderVersion: 1003\n    FBXVersion: 7400\n}\n");
    s.push_str("GlobalSettings:  {\n    Version: 1000\n    Properties70:  {\n");
    s.push_str("        P: \"UpAxis\", \"int\", \"Integer\", \"\", 1\n");
    s.push_str("        P: \"UpAxisSign\", \"int\", \"Integer\", \"\", 1\n");
    s.push_str("        P: \"FrontAxis\", \"int\", \"Integer\", \"\", 2\n");
    s.push_str("        P: \"FrontAxisSign\", \"int\", \"Integer\", \"\", 1\n");
    s.push_str("        P: \"CoordAxis\", \"int\", \"Integer\", \"\", 0\n");
    s.push_str("        P: \"CoordAxisSign\", \"int\", \"Integer\", \"\", 1\n");
    s.push_str("        P: \"UnitScaleFactor\", \"double\", \"Number\", \"\", 1\n");
    s.push_str("    }\n}\n");
    s.push_str("Documents:  {\n    Count: 1\n    Document: 3900000, \"Unnamed\", \"Scene\" {\n        RootNode: 0\n    }\n}\n");
    s.push_str("References:  {\n}\n");
    s.push_str("Objects:  {\n");

    // Geometry
    s.push_str("    Geometry: 3900100, \"Geometry::Mesh\", \"Mesh\" {\n");
    let vert_nums: Vec<String> = mesh
        .verts
        .iter()
        .flat_map(|v| [fmt(v.x), fmt(v.y), fmt(v.z)])
        .collect();
    s.push_str(&format!(
        "        Vertices: *{} {{ a: {} }}\n",
        vert_nums.len(),
        vert_nums.join(",")
    ));
    let mut poly_vals: Vec<String> = Vec::new();
    for f in &mesh.faces {
        let n = f.verts.len();
        for (i, &vi) in f.verts.iter().enumerate() {
            poly_vals.push(if i + 1 == n {
                (-(vi as i64) - 1).to_string()
            } else {
                vi.to_string()
            });
        }
    }
    s.push_str(&format!(
        "        PolygonVertexIndex: *{} {{ a: {} }}\n",
        poly_vals.len(),
        poly_vals.join(",")
    ));
    s.push_str("        LayerElementNormal: 0 {\n");
    s.push_str("            Version: 101\n            Name: \"\"\n");
    s.push_str("            MappingInformationType: \"ByVertice\"\n");
    s.push_str("            ReferenceInformationType: \"Direct\"\n");
    let norm_nums: Vec<String> = normals
        .iter()
        .flat_map(|n| [fmt(n.x), fmt(n.y), fmt(n.z)])
        .collect();
    s.push_str(&format!(
        "            Normals: *{} {{ a: {} }}\n",
        norm_nums.len(),
        norm_nums.join(",")
    ));
    s.push_str("        }\n");
    if all_uv {
        s.push_str("        LayerElementUV: 0 {\n");
        s.push_str("            Version: 101\n            Name: \"\"\n");
        s.push_str("            MappingInformationType: \"ByPolygonVertex\"\n");
        s.push_str("            ReferenceInformationType: \"IndexToDirect\"\n");
        let mut uv_nums: Vec<String> = Vec::new();
        let mut uv_idx: Vec<String> = Vec::new();
        for f in &mesh.faces {
            for uv in &f.uvs {
                uv_idx.push(uv_nums.len().to_string());
                uv_nums.push(fmt(uv[0] as f64));
                uv_nums.push(fmt(uv[1] as f64));
            }
        }
        s.push_str(&format!(
            "            UV: *{} {{ a: {} }}\n",
            uv_nums.len(),
            uv_nums.join(",")
        ));
        s.push_str(&format!(
            "            UVIndex: *{} {{ a: {} }}\n",
            uv_idx.len(),
            uv_idx.join(",")
        ));
        s.push_str("        }\n");
    }
    if any_mat {
        let mat_vals: Vec<String> = mesh.faces.iter().map(|f| f.mat_id.to_string()).collect();
        s.push_str("        LayerElementMaterial: 0 {\n");
        s.push_str("            Version: 101\n            Name: \"\"\n");
        s.push_str("            MappingInformationType: \"ByPolygon\"\n");
        s.push_str("            ReferenceInformationType: \"IndexToDirect\"\n");
        s.push_str(&format!(
            "            Materials: *{} {{ a: {} }}\n",
            mat_vals.len(),
            mat_vals.join(",")
        ));
        s.push_str("        }\n");
    }
    s.push_str("    }\n");

    // Model (identity local TRS)
    s.push_str("    Model: 3900200, \"Model::Mesh\", \"Mesh\" {\n");
    s.push_str("        Version: 232\n");
    s.push_str("        Properties70:  {\n");
    s.push_str("            P: \"Lcl Translation\", \"Lcl Translation\", \"\", \"A\", 0, 0, 0\n");
    s.push_str("            P: \"Lcl Rotation\", \"Lcl Rotation\", \"\", \"A\", 0, 0, 0\n");
    s.push_str("            P: \"Lcl Scaling\", \"Lcl Scaling\", \"\", \"A\", 1, 1, 1\n");
    s.push_str("        }\n");
    s.push_str("        Shading: 1\n");
    s.push_str("        Culling: \"CullingOff\"\n");
    s.push_str("    }\n");

    // Material nodes (only when material slots are used)
    let mut used_mats: Vec<u16> = Vec::new();
    if any_mat {
        for f in &mesh.faces {
            if !used_mats.contains(&f.mat_id) {
                used_mats.push(f.mat_id);
            }
        }
        for &mid in &used_mats {
            let raw_name = mesh
                .materials
                .get(mid as usize)
                .map(|m| m.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("Material_{mid}"));
            let safe: String = raw_name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
                .collect();
            let node_id = 3900300i64 + mid as i64;
            s.push_str(&format!(
                "    Material: {node_id}, \"Material::{safe}\", \"\" {{\n        Version: 102\n    }}\n"
            ));
        }
    }
    s.push_str("}\n");

    // Connections
    s.push_str("Connections:  {\n");
    s.push_str("    C: \"OO\", 3900100, 3900200\n");
    s.push_str("    C: \"OO\", 3900200, 0\n");
    if any_mat {
        for &mid in &used_mats {
            s.push_str(&format!("    C: \"OO\", {}, 3900200\n", 3900300i64 + mid as i64));
        }
    }
    s.push_str("}\n");
    s.push_str("Takes:  {\n    Current: \"\"\n}\n");
    Ok(s.into_bytes())
}

/// Import a binary (v7100–v7700) or ASCII `.fbx` mesh with size and face budgets.
pub fn read_fbx_bytes_with_limits(
    bytes: &[u8],
    max_bytes: usize,
    max_faces: usize,
) -> Result<PolyMesh, String> {
    if bytes.len() > max_bytes {
        return Err(format!("FBX exceeds max size ({max_bytes} bytes)"));
    }
    let geoms = if bytes.starts_with(FBX_BINARY_MAGIC) {
        extract_binary_fbx(bytes)?
    } else {
        let text = std::str::from_utf8(bytes).map_err(|e| format!("FBX ASCII invalid UTF-8: {e}"))?;
        extract_ascii_fbx(text)?
    };
    if geoms.is_empty() {
        return Err("FBX contained no mesh geometry".into());
    }

    let mut mesh = PolyMesh::new();
    let mut normal_acc: Vec<Vec3> = Vec::new();
    let mut normal_cnt: Vec<u32> = Vec::new();
    for (geom, (t, r_deg, s)) in geoms {
        let mut bb = Aabb::empty();
        let shift = Vec3::new(t[0], t[1], t[2]);
        let scl = Vec3::new(s[0], s[1], s[2]);
        let (rx, ry, rz) = (
            r_deg[0].to_radians(),
            r_deg[1].to_radians(),
            r_deg[2].to_radians(),
        );
        let (sx, cx) = (rx.sin(), rx.cos());
        let (sy, cy) = (ry.sin(), ry.cos());
        let (sz, cz) = (rz.sin(), rz.cos());
        let shifted: Vec<Vec3> = geom.verts.iter().map(|&v| {
            // FBX local TRS: p' = T + Rz*Ry*Rx * (S ∘ p) (XYZ Euler order).
            let mut p = Vec3::new(v.x * scl.x, v.y * scl.y, v.z * scl.z);
            p = Vec3::new(p.x, p.y * cx - p.z * sx, p.y * sx + p.z * cx);
            p = Vec3::new(p.x * cy + p.z * sy, p.y, -p.x * sy + p.z * cy);
            p = Vec3::new(p.x * cz - p.y * sz, p.x * sz + p.y * cz, p.z);
            let p = p + shift;
            bb.include(p);
            p
        }).collect();
        let extent = bb.size().len();
        let quant = if bb.is_valid() && extent.is_finite() && extent > 0.0 {
            (1e5 / extent.clamp(1e-12, 1.0)).min(1e12)
        } else {
            1e5
        };
        let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(shifted.len());
        let mut cur_verts: SmallVec<[usize; 4]> = SmallVec::new();
        let mut cur_uvs: Vec<[f32; 2]> = Vec::new();
        let mut face_idx = 0usize;

        for (pvi, &raw_i) in geom.poly_idx.iter().enumerate() {
            let is_end = raw_i < 0;
            let vi = if is_end { (!raw_i) as usize } else { raw_i as usize };
            if vi >= shifted.len() {
                return Err(format!("FBX vertex index {vi} out of range"));
            }
            let p = shifted[vi];
            let key = (
                (p.x * quant).round() as i64,
                (p.y * quant).round() as i64,
                (p.z * quant).round() as i64,
            );
            let mapped = *weld.entry(key).or_insert_with(|| mesh.add_vert(p));
            let corner_uv = if !geom.uvs.is_empty() {
                let ui = if geom.uv_by_vert {
                    vi
                } else if !geom.uv_idx.is_empty() {
                    geom.uv_idx.get(pvi).copied().unwrap_or(-1).max(0) as usize
                } else {
                    pvi
                };
                geom.uvs.get(ui).copied()
            } else {
                None
            };
            let corner_normal = if !geom.normals.is_empty() {
                let ni = if geom.norm_by_vert {
                    vi
                } else if !geom.norm_idx.is_empty() {
                    geom.norm_idx.get(pvi).copied().unwrap_or(-1).max(0) as usize
                } else {
                    pvi
                };
                geom.normals.get(ni).copied().map(|n| {
                    // Normal matrix for TRS: R * (n / S), translation-free.
                    let mut q = Vec3::new(
                        n.x / if scl.x != 0.0 { scl.x } else { 1.0 },
                        n.y / if scl.y != 0.0 { scl.y } else { 1.0 },
                        n.z / if scl.z != 0.0 { scl.z } else { 1.0 },
                    );
                    q = Vec3::new(q.x, q.y * cx - q.z * sx, q.y * sx + q.z * cx);
                    q = Vec3::new(q.x * cy + q.z * sy, q.y, -q.x * sy + q.z * cy);
                    q = Vec3::new(q.x * cz - q.y * sz, q.x * sz + q.y * cz, q.z);
                    q
                })
            } else {
                None
            };
            if let Some(n) = corner_normal {
                if normal_acc.len() <= mapped {
                    normal_acc.resize(mapped + 1, Vec3::ZERO);
                    normal_cnt.resize(mapped + 1, 0);
                }
                normal_acc[mapped] = normal_acc[mapped] + n;
                normal_cnt[mapped] += 1;
            }
            if cur_verts.last().copied() != Some(mapped) {
                cur_verts.push(mapped);
                if let Some(uv) = corner_uv {
                    cur_uvs.push(uv);
                }
            }
            if is_end {
                if cur_verts.len() >= 3 && cur_verts.first() == cur_verts.last() {
                    cur_verts.pop();
                    cur_uvs.pop();
                }
                if cur_verts.len() >= 3 {
                    if mesh.faces.len() >= max_faces {
                        return Err(format!("FBX exceeds max face budget ({max_faces})"));
                    }
                    let mut f = Face::new(std::mem::take(&mut cur_verts), mesh.alloc_lineage(), 0)
                        .with_tag("imported");
                    if cur_uvs.len() == f.verts.len() {
                        f.uvs = std::mem::take(&mut cur_uvs);
                    }
                    if let Some(&mid) = geom.mat_indices.get(face_idx) {
                        f.mat_id = mid.max(0) as u16;
                    }
                    mesh.faces.push(f);
                }
                cur_verts.clear();
                cur_uvs.clear();
                face_idx += 1;
            }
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
        return Err("FBX contained no valid polygon faces".into());
    }
    let inv = crate::invariants::MeshInvariants::compute(&mesh);
    if inv.boundary_edges == 0 && inv.signed_volume < 0.0 {
        mesh.flip_winding();
    }
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_fbx_node<F: FnOnce(&mut Vec<u8>)>(
        buf: &mut Vec<u8>,
        name: &str,
        props: &[(&str, &[u8])],
        children: Option<F>,
    ) {
        let header_pos = buf.len();
        buf.extend_from_slice(&[0u8; 13]);
        buf[header_pos + 12] = name.len() as u8;
        buf.extend_from_slice(name.as_bytes());
        let prop_start = buf.len();
        for (ty, payload) in props {
            buf.push(ty.as_bytes()[0]);
            buf.extend_from_slice(payload);
        }
        let prop_len = (buf.len() - prop_start) as u32;
        if let Some(f) = children {
            f(buf);
            buf.extend_from_slice(&[0u8; 13]);
        }
        let end_off = buf.len() as u32;
        buf[header_pos..header_pos + 4].copy_from_slice(&end_off.to_le_bytes());
        buf[header_pos + 4..header_pos + 8].copy_from_slice(&(props.len() as u32).to_le_bytes());
        buf[header_pos + 8..header_pos + 12].copy_from_slice(&prop_len.to_le_bytes());
    }

    fn fbx_arr_header(cnt: usize, raw: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(cnt as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        out.extend_from_slice(raw);
        out
    }

    #[test]
    fn fbx_ascii_and_binary_importers_preserve_topology_and_uvs() {
        let ascii = br#"; FBX 7.4.0 project file
Objects:  {
    Geometry: 1001, "Geometry::Quad", "Mesh" {
        Vertices: *12 { a: 0,0,0, 2,0,0, 2,2,0, 0,2,0 }
        PolygonVertexIndex: *4 { a: 0,1,2,-4 }
        LayerElementUV: 0 {
            MappingInformationType: "ByPolygonVertex"
            UV: *8 { a: 0,0, 1,0, 1,1, 0,1 }
            UVIndex: *4 { a: 0,1,2,3 }
        }
    }
}
"#;
        let m_ascii = read_fbx_bytes_with_limits(ascii, 1024 * 1024, 1000).unwrap();
        assert_eq!(m_ascii.faces.len(), 1);
        assert_eq!(m_ascii.faces[0].uvs, vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);

        // Minimal v7400 binary FBX quad written with absolute file offsets
        let mut verts_raw = Vec::new();
        for f in [0.0f64, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0] {
            verts_raw.extend_from_slice(&f.to_le_bytes());
        }
        let mut idx_raw = Vec::new();
        for i in [0i32, 1, 2, -4] {
            idx_raw.extend_from_slice(&i.to_le_bytes());
        }
        let v_arr = fbx_arr_header(12, &verts_raw);
        let i_arr = fbx_arr_header(4, &idx_raw);
        let mut s_prop = Vec::new();
        s_prop.extend_from_slice(&4u32.to_le_bytes());
        s_prop.extend_from_slice(b"Mesh");

        let mut bin = Vec::new();
        bin.extend_from_slice(FBX_BINARY_MAGIC);
        bin.extend_from_slice(&[0x1A, 0x00]);
        bin.extend_from_slice(&7400u32.to_le_bytes());
        write_fbx_node(&mut bin, "Objects", &[], Some(|b: &mut Vec<u8>| {
            write_fbx_node(
                b,
                "Geometry",
                &[("L", &42i64.to_le_bytes()), ("S", &s_prop)],
                Some(|gb: &mut Vec<u8>| {
                    let none_f: Option<fn(&mut Vec<u8>)> = None;
                    write_fbx_node(gb, "Vertices", &[("d", &v_arr)], none_f);
                    write_fbx_node(gb, "PolygonVertexIndex", &[("i", &i_arr)], none_f);
                }),
            );
        }));
        bin.extend_from_slice(&[0u8; 13]);

        let m_bin = read_fbx_bytes_with_limits(&bin, 1024 * 1024, 1000).unwrap();
        assert_eq!(m_bin.verts.len(), 4);
        assert_eq!(m_bin.faces.len(), 1);
    }

    fn s_payload(s: &str) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
        out
    }

    fn assert_quad_at(m: &PolyMesh, expected: [[f64; 3]; 4]) {
        assert_eq!(m.faces.len(), 1);
        assert_eq!(m.verts.len(), 4);
        for e in expected {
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
    fn fbx_binary_model_trs_transforms_geometry() {
        // Quad (0,0,0)(1,0,0)(1,1,0)(0,1,0) with Model TRS
        // T=(10,20,30) R=(0,0,90) S=(2,1,1): p' = T + Rz90 * (S ∘ p).
        let expected = [
            [10.0, 20.0, 30.0],
            [10.0, 22.0, 30.0],
            [9.0, 22.0, 30.0],
            [9.0, 20.0, 30.0],
        ];
        let mut verts_raw = Vec::new();
        for f in [0.0f64, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0] {
            verts_raw.extend_from_slice(&f.to_le_bytes());
        }
        let mut idx_raw = Vec::new();
        for i in [0i32, 1, 2, -4] {
            idx_raw.extend_from_slice(&i.to_le_bytes());
        }
        let v_arr = fbx_arr_header(12, &verts_raw);
        let i_arr = fbx_arr_header(4, &idx_raw);
        let s_mesh = s_payload("Mesh");
        let d = |v: f64| v.to_le_bytes();
        let p_trans = s_payload("Lcl Translation");
        let p_rot = s_payload("Lcl Rotation");
        let p_scale = s_payload("Lcl Scaling");
        let s_a = s_payload("A");
        let s_empty = s_payload("");

        let mut bin = Vec::new();
        bin.extend_from_slice(FBX_BINARY_MAGIC);
        bin.extend_from_slice(&[0x1A, 0x00]);
        bin.extend_from_slice(&7400u32.to_le_bytes());
        write_fbx_node(&mut bin, "Objects", &[], Some(|b: &mut Vec<u8>| {
            write_fbx_node(
                b,
                "Geometry",
                &[("L", &42i64.to_le_bytes()), ("S", &s_mesh)],
                Some(|gb: &mut Vec<u8>| {
                    let none_f: Option<fn(&mut Vec<u8>)> = None;
                    write_fbx_node(gb, "Vertices", &[("d", &v_arr)], none_f);
                    write_fbx_node(gb, "PolygonVertexIndex", &[("i", &i_arr)], none_f);
                }),
            );
            write_fbx_node(
                b,
                "Model",
                &[("L", &7i64.to_le_bytes()), ("S", &s_mesh)],
                Some(|mb: &mut Vec<u8>| {
                    write_fbx_node(mb, "Properties70", &[], Some(|pb: &mut Vec<u8>| {
                        let none_f: Option<fn(&mut Vec<u8>)> = None;
                        write_fbx_node(
                            pb,
                            "P",
                            &[
                                ("S", &p_trans),
                                ("S", &p_trans),
                                ("S", &s_empty),
                                ("S", &s_a),
                                ("D", &d(10.0)),
                                ("D", &d(20.0)),
                                ("D", &d(30.0)),
                            ],
                            none_f,
                        );
                        write_fbx_node(
                            pb,
                            "P",
                            &[
                                ("S", &p_rot),
                                ("S", &p_rot),
                                ("S", &s_empty),
                                ("S", &s_a),
                                ("D", &d(0.0)),
                                ("D", &d(0.0)),
                                ("D", &d(90.0)),
                            ],
                            none_f,
                        );
                        write_fbx_node(
                            pb,
                            "P",
                            &[
                                ("S", &p_scale),
                                ("S", &p_scale),
                                ("S", &s_empty),
                                ("S", &s_a),
                                ("D", &d(2.0)),
                                ("D", &d(1.0)),
                                ("D", &d(1.0)),
                            ],
                            none_f,
                        );
                    }));
                }),
            );
        }));
        let s_oo = s_payload("OO");
        write_fbx_node(
            &mut bin,
            "Connections",
            &[],
            Some(|cb: &mut Vec<u8>| {
                let none_f: Option<fn(&mut Vec<u8>)> = None;
                write_fbx_node(
                    cb,
                    "C",
                    &[("S", &s_oo), ("L", &42i64.to_le_bytes()), ("L", &7i64.to_le_bytes())],
                    none_f,
                );
            }),
        );
        bin.extend_from_slice(&[0u8; 13]);

        let m = read_fbx_bytes_with_limits(&bin, 1024 * 1024, 1000).unwrap();
        assert_quad_at(&m, expected);
    }

    #[test]
    fn fbx_ascii_model_trs_transforms_geometry() {
        let ascii = br#"; FBX 7.4.0 project file
Objects:  {
    Geometry: 1001, "Geometry::Quad", "Mesh" {
        Vertices: *12 { a: 0,0,0, 1,0,0, 1,1,0, 0,1,0 }
        PolygonVertexIndex: *4 { a: 0,1,2,-4 }
    }
    Model: 2002, "Model::Quad", "Mesh" {
        Properties70:  {
            P: "Lcl Translation", "Lcl Translation", "", "A", 10, 20, 30
            P: "Lcl Rotation", "Lcl Rotation", "", "A", 0, 0, 90
            P: "Lcl Scaling", "Lcl Scaling", "", "A", 2, 1, 1
        }
    }
}
"#;
        let m = read_fbx_bytes_with_limits(ascii, 1024 * 1024, 1000).unwrap();
        assert_quad_at(
            &m,
            [
                [10.0, 20.0, 30.0],
                [10.0, 22.0, 30.0],
                [9.0, 22.0, 30.0],
                [9.0, 20.0, 30.0],
            ],
        );
    }

    #[test]
    fn fbx_binary_normals_are_stored_per_vertex() {
        let mut verts_raw = Vec::new();
        for f in [0.0f64, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0] {
            verts_raw.extend_from_slice(&f.to_le_bytes());
        }
        let mut idx_raw = Vec::new();
        for i in [0i32, 1, 2, -4] {
            idx_raw.extend_from_slice(&i.to_le_bytes());
        }
        let mut normals_raw = Vec::new();
        for _ in 0..4 {
            for f in [0.0f64, 0.0, 2.0] {
                normals_raw.extend_from_slice(&f.to_le_bytes());
            }
        }
        let v_arr = fbx_arr_header(12, &verts_raw);
        let i_arr = fbx_arr_header(4, &idx_raw);
        let n_arr = fbx_arr_header(12, &normals_raw);
        let s_mesh = s_payload("Mesh");
        let s_byvert = s_payload("ByVertice");

        let mut bin = Vec::new();
        bin.extend_from_slice(FBX_BINARY_MAGIC);
        bin.extend_from_slice(&[0x1A, 0x00]);
        bin.extend_from_slice(&7400u32.to_le_bytes());
        write_fbx_node(&mut bin, "Objects", &[], Some(|b: &mut Vec<u8>| {
            write_fbx_node(
                b,
                "Geometry",
                &[("L", &42i64.to_le_bytes()), ("S", &s_mesh)],
                Some(|gb: &mut Vec<u8>| {
                    let none_f: Option<fn(&mut Vec<u8>)> = None;
                    write_fbx_node(gb, "Vertices", &[("d", &v_arr)], none_f);
                    write_fbx_node(gb, "PolygonVertexIndex", &[("i", &i_arr)], none_f);
                    write_fbx_node(gb, "LayerElementNormal", &[], Some(|nb: &mut Vec<u8>| {
                        let none_f2: Option<fn(&mut Vec<u8>)> = None;
                        write_fbx_node(nb, "MappingInformationType", &[("S", &s_byvert)], none_f2);
                        write_fbx_node(nb, "Normals", &[("d", &n_arr)], none_f2);
                    }));
                }),
            );
        }));
        bin.extend_from_slice(&[0u8; 13]);

        let m = read_fbx_bytes_with_limits(&bin, 1024 * 1024, 1000).unwrap();
        assert_eq!(m.verts.len(), 4);
        assert_eq!(m.vertex_normals.len(), m.verts.len());
        assert!(
            m.vertex_normals.iter().all(|n| (n.len() - 1.0).abs() < 1e-12 && n.z > 0.999),
            "stored unit +z normals expected: {:?}",
            m.vertex_normals
        );
    }

    #[test]
    fn fbx_ascii_writer_roundtrips_through_own_reader() {
        let m = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let bytes = write_fbx_ascii_bytes(&m).unwrap();
        let back = read_fbx_bytes_with_limits(&bytes, 1024 * 1024, 10000).unwrap();
        assert_eq!(back.faces.len(), m.faces.len());
        assert!(
            (back.signed_volume() - m.signed_volume()).abs() < 1e-6,
            "roundtrip volume {} vs {}",
            back.signed_volume(),
            m.signed_volume()
        );
        assert_eq!(back.vertex_normals.len(), back.verts.len(), "writer normals must be stored on reimport");
    }
}
