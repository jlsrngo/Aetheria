//! Pure-Rust Polygon File Format (`.ply`) importer and binary/ASCII exporter.
//!
//! Supports `ascii`, `binary_little_endian`, and `binary_big_endian` PLY v1.0
//! headers with vertex properties (`x/y/z`, `nx/ny/nz`, `s/t` or `u/v` or
//! `texture_u/texture_v`, `red/green/blue/alpha`, and custom scalar attributes
//! stored on [`PolyMesh::named_attributes`]) and polygon/triangle face lists
//! (`vertex_indices` / `vertex_index` + per-face `texcoord`).

use crate::attributes::{AttributeDomain, AttributeStorage, NamedAttribute};
use crate::math::{Aabb, Vec3};
use crate::mesh::{Face, PolyMesh};
use smallvec::SmallVec;
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlyFormat {
    Ascii,
    BinaryLe,
    BinaryBe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlyType {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl PlyType {
    fn parse(tok: &str) -> Result<Self, String> {
        match tok {
            "char" | "int8" => Ok(Self::I8),
            "uchar" | "uint8" => Ok(Self::U8),
            "short" | "int16" => Ok(Self::I16),
            "ushort" | "uint16" => Ok(Self::U16),
            "int" | "int32" => Ok(Self::I32),
            "uint" | "uint32" => Ok(Self::U32),
            "float" | "float32" => Ok(Self::F32),
            "double" | "float64" => Ok(Self::F64),
            other => Err(format!("PLY unsupported property type '{other}'")),
        }
    }

    fn byte_size(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    fn is_normalized_color(self) -> bool {
        matches!(self, Self::U8 | Self::I8 | Self::U16 | Self::I16)
    }

    fn max_color_val(self) -> f64 {
        match self {
            Self::U8 => 255.0,
            Self::I8 => 127.0,
            Self::U16 => 65535.0,
            Self::I16 => 32767.0,
            _ => 1.0,
        }
    }

    fn parse_ascii(self, tok: &str) -> Result<f64, String> {
        let v: f64 = match self {
            Self::I8 | Self::I16 | Self::I32 => tok
                .parse::<i64>()
                .map(|x| x as f64)
                .map_err(|e| format!("PLY int '{tok}': {e}"))?,
            Self::U8 | Self::U16 | Self::U32 => tok
                .parse::<u64>()
                .map(|x| x as f64)
                .map_err(|e| format!("PLY uint '{tok}': {e}"))?,
            Self::F32 | Self::F64 => tok
                .parse::<f64>()
                .map_err(|e| format!("PLY float '{tok}': {e}"))?,
        };
        if !v.is_finite() {
            return Err("PLY contains non-finite scalar".into());
        }
        Ok(v)
    }

    fn read_bin(self, data: &[u8], pos: &mut usize, be: bool) -> Result<f64, String> {
        let sz = self.byte_size();
        let end = pos.checked_add(sz).ok_or("PLY offset overflow")?;
        let slice = data.get(*pos..end).ok_or("PLY unexpected EOF in binary payload")?;
        *pos = end;
        let v = match self {
            Self::I8 => (slice[0] as i8) as f64,
            Self::U8 => slice[0] as f64,
            Self::I16 => {
                let a = [slice[0], slice[1]];
                (if be { i16::from_be_bytes(a) } else { i16::from_le_bytes(a) }) as f64
            }
            Self::U16 => {
                let a = [slice[0], slice[1]];
                (if be { u16::from_be_bytes(a) } else { u16::from_le_bytes(a) }) as f64
            }
            Self::I32 => {
                let a = [slice[0], slice[1], slice[2], slice[3]];
                (if be { i32::from_be_bytes(a) } else { i32::from_le_bytes(a) }) as f64
            }
            Self::U32 => {
                let a = [slice[0], slice[1], slice[2], slice[3]];
                (if be { u32::from_be_bytes(a) } else { u32::from_le_bytes(a) }) as f64
            }
            Self::F32 => {
                let a = [slice[0], slice[1], slice[2], slice[3]];
                (if be { f32::from_be_bytes(a) } else { f32::from_le_bytes(a) }) as f64
            }
            Self::F64 => {
                let a = [
                    slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
                ];
                if be { f64::from_be_bytes(a) } else { f64::from_le_bytes(a) }
            }
        };
        if !v.is_finite() {
            return Err("PLY contains non-finite binary value".into());
        }
        Ok(v)
    }
}

#[derive(Debug, Clone)]
enum PlyPropKind {
    Scalar(PlyType),
    List(PlyType, PlyType),
}

#[derive(Debug, Clone)]
struct PlyProp {
    name: String,
    kind: PlyPropKind,
}

#[derive(Debug, Clone)]
struct PlyElement {
    name: String,
    count: usize,
    props: Vec<PlyProp>,
}

fn find_header_end(bytes: &[u8]) -> Result<(usize, String), String> {
    let scan_limit = bytes.len().min(128 * 1024);
    let mut i = 0usize;
    while i < scan_limit {
        let line_start = i;
        while i < scan_limit && bytes[i] != b'\n' {
            i += 1;
        }
        let line_end = if i > line_start && bytes[i - 1] == b'\r' {
            i - 1
        } else {
            i
        };
        if i < scan_limit && bytes[i] == b'\n' {
            i += 1;
        }
        if &bytes[line_start..line_end] == b"end_header" {
            let hdr = std::str::from_utf8(&bytes[..line_start])
                .map_err(|e| format!("PLY header invalid UTF-8: {e}"))?
                .to_owned();
            return Ok((i, hdr));
        }
    }
    Err("PLY missing 'end_header' within header".into())
}

/// Import a `.ply` mesh (`ascii`, `binary_little_endian`, or `binary_big_endian`)
/// with vertex/corner UV and RGBA vertex color support.
pub fn read_ply_bytes_with_limits(
    bytes: &[u8],
    max_bytes: usize,
    max_faces: usize,
) -> Result<PolyMesh, String> {
    if bytes.len() > max_bytes {
        return Err(format!("PLY exceeds max size ({max_bytes} bytes)"));
    }
    if !bytes.starts_with(b"ply") {
        return Err("PLY missing 'ply' magic header".into());
    }
    let (body_offset, hdr) = find_header_end(bytes)?;
    let mut format: Option<PlyFormat> = None;
    let mut elements: Vec<PlyElement> = Vec::new();
    for raw_line in hdr.lines().skip(1) {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("comment") || line.starts_with("obj_info") {
            continue;
        }
        let toks: Vec<&str> = line.split_whitespace().collect();
        match toks.as_slice() {
            ["format", fmt, _ver] => {
                format = Some(match *fmt {
                    "ascii" => PlyFormat::Ascii,
                    "binary_little_endian" => PlyFormat::BinaryLe,
                    "binary_big_endian" => PlyFormat::BinaryBe,
                    other => return Err(format!("PLY unsupported format '{other}'")),
                });
            }
            ["element", name, cnt_str] => {
                let count: usize = cnt_str
                    .parse()
                    .map_err(|e| format!("PLY element '{name}' count: {e}"))?;
                elements.push(PlyElement {
                    name: (*name).to_owned(),
                    count,
                    props: Vec::new(),
                });
            }
            ["property", "list", cnt_t, item_t, name] => {
                let elem = elements.last_mut().ok_or("PLY property before element")?;
                elem.props.push(PlyProp {
                    name: (*name).to_owned(),
                    kind: PlyPropKind::List(PlyType::parse(cnt_t)?, PlyType::parse(item_t)?),
                });
            }
            ["property", t, name] => {
                let elem = elements.last_mut().ok_or("PLY property before element")?;
                elem.props.push(PlyProp {
                    name: (*name).to_owned(),
                    kind: PlyPropKind::Scalar(PlyType::parse(t)?),
                });
            }
            _ => {}
        }
    }
    let fmt = format.ok_or("PLY header missing format declaration")?;
    let max_verts = max_faces.saturating_mul(3).max(64);
    for e in &elements {
        if e.name == "vertex" && e.count > max_verts {
            return Err(format!("PLY vertex count {} exceeds budget ({max_verts})", e.count));
        }
        if e.name == "face" && e.count > max_faces {
            return Err(format!("PLY exceeds max face budget ({max_faces})"));
        }
    }

    let mut raw_verts: Vec<Vec3> = Vec::new();
    let mut raw_norms: Vec<Option<Vec3>> = Vec::new();
    let mut raw_uvs: Vec<Option<[f32; 2]>> = Vec::new();
    let mut raw_cols: Vec<Option<[f32; 4]>> = Vec::new();
    let mut raw_custom: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut raw_bb = Aabb::empty();
    let mut raw_faces: Vec<(SmallVec<[usize; 4]>, Vec<[f32; 2]>)> = Vec::new();

    if fmt == PlyFormat::Ascii {
        let body = std::str::from_utf8(&bytes[body_offset..])
            .map_err(|e| format!("PLY ASCII body UTF-8 error: {e}"))?;
        let mut lines = body
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("comment"));
        for elem in &elements {
            for row_idx in 0..elem.count {
                let line = lines
                    .next()
                    .ok_or_else(|| format!("PLY truncated at element '{}' row {row_idx}", elem.name))?;
                let mut toks = line.split_whitespace();
                if elem.name == "vertex" {
                    let (mut vx, mut vy, mut vz) = (0.0, 0.0, 0.0);
                    let (mut nx, mut ny, mut nz, mut has_nx, mut has_ny, mut has_nz) =
                        (0.0, 0.0, 0.0, false, false, false);
                    let (mut vu, mut vv, mut has_u, mut has_v) = (0.0f32, 0.0f32, false, false);
                    let (mut r, mut g, mut b, mut a, mut has_col) = (1.0f32, 1.0f32, 1.0f32, 1.0f32, false);
                    for p in &elem.props {
                        match p.kind {
                            PlyPropKind::Scalar(t) => {
                                let tok = toks.next().ok_or("PLY vertex row truncated")?;
                                let val = t.parse_ascii(tok)?;
                                match p.name.as_str() {
                                    "x" => vx = val,
                                    "y" => vy = val,
                                    "z" => vz = val,
                                    "nx" => { nx = val; has_nx = true; }
                                    "ny" => { ny = val; has_ny = true; }
                                    "nz" => { nz = val; has_nz = true; }
                                    "s" | "u" | "texture_u" => { vu = val as f32; has_u = true; }
                                    "t" | "v" | "texture_v" => { vv = val as f32; has_v = true; }
                                    "red" | "r" => { r = if t.is_normalized_color() { (val / t.max_color_val()) as f32 } else { val as f32 }; has_col = true; }
                                    "green" | "g" => { g = if t.is_normalized_color() { (val / t.max_color_val()) as f32 } else { val as f32 }; has_col = true; }
                                    "blue" | "b" => { b = if t.is_normalized_color() { (val / t.max_color_val()) as f32 } else { val as f32 }; has_col = true; }
                                    "alpha" | "a" => { a = if t.is_normalized_color() { (val / t.max_color_val()) as f32 } else { val as f32 }; }
                                    other => {
                                        raw_custom.entry(other.to_string()).or_default().push(val);
                                    }
                                }
                            }
                            PlyPropKind::List(ct, _) => {
                                let n = ct.parse_ascii(toks.next().ok_or("PLY list count missing")?)? as usize;
                                for _ in 0..n {
                                    let _ = toks.next().ok_or("PLY list item missing")?;
                                }
                            }
                        }
                    }
                    let pt = Vec3::new(vx, vy, vz);
                    raw_bb.include(pt);
                    raw_verts.push(pt);
                    raw_norms.push((has_nx && has_ny && has_nz).then(|| {
                        let n = Vec3::new(nx, ny, nz);
                        if n.len_sq() > 1e-18 { n.normalized() } else { Vec3::ZERO }
                    }));
                    raw_uvs.push((has_u && has_v).then_some([vu, vv]));
                    raw_cols.push(has_col.then_some([r, g, b, a]));
                } else if elem.name == "face" {
                    let mut fverts: SmallVec<[usize; 4]> = SmallVec::new();
                    let mut fuvs: Vec<[f32; 2]> = Vec::new();
                    for p in &elem.props {
                        match p.kind {
                            PlyPropKind::List(ct, it) => {
                                let n = ct.parse_ascii(toks.next().ok_or("PLY face count missing")?)? as usize;
                                if n > 4096 {
                                    return Err("PLY list exceeds 4096 entries".into());
                                }
                                if p.name == "vertex_indices" || p.name == "vertex_index" {
                                    for _ in 0..n {
                                        let v = it.parse_ascii(toks.next().ok_or("PLY face index missing")?)?;
                                        if v < 0.0 {
                                            return Err("PLY negative vertex index".into());
                                        }
                                        let vi = v as usize;
                                        if vi >= raw_verts.len() {
                                            return Err(format!("PLY face index {vi} out of range"));
                                        }
                                        fverts.push(vi);
                                    }
                                } else if p.name == "texcoord" && n % 2 == 0 {
                                    let mut raw_tc = Vec::with_capacity(n);
                                    for _ in 0..n {
                                        raw_tc.push(it.parse_ascii(toks.next().ok_or("PLY texcoord missing")?)? as f32);
                                    }
                                    for pair in raw_tc.chunks_exact(2) {
                                        fuvs.push([pair[0], pair[1]]);
                                    }
                                } else {
                                    for _ in 0..n {
                                        let _ = toks.next().ok_or("PLY list item missing")?;
                                    }
                                }
                            }
                            PlyPropKind::Scalar(_) => {
                                let _ = toks.next().ok_or("PLY face scalar missing")?;
                            }
                        }
                    }
                    if fverts.len() >= 3 {
                        raw_faces.push((fverts, fuvs));
                    }
                } else {
                    for p in &elem.props {
                        match p.kind {
                            PlyPropKind::Scalar(_) => {
                                let _ = toks.next().ok_or("PLY element scalar missing")?;
                            }
                            PlyPropKind::List(ct, _) => {
                                let n = ct.parse_ascii(toks.next().ok_or("PLY element list missing")?)? as usize;
                                for _ in 0..n {
                                    let _ = toks.next().ok_or("PLY element list item missing")?;
                                }
                            }
                        }
                    }
                }
            }
        }
    } else {
        let be = fmt == PlyFormat::BinaryBe;
        let payload = &bytes[body_offset..];
        let mut pos = 0usize;
        for elem in &elements {
            for _ in 0..elem.count {
                if elem.name == "vertex" {
                    let (mut vx, mut vy, mut vz) = (0.0, 0.0, 0.0);
                    let (mut nx, mut ny, mut nz, mut has_nx, mut has_ny, mut has_nz) =
                        (0.0, 0.0, 0.0, false, false, false);
                    let (mut vu, mut vv, mut has_u, mut has_v) = (0.0f32, 0.0f32, false, false);
                    let (mut r, mut g, mut b, mut a, mut has_col) = (1.0f32, 1.0f32, 1.0f32, 1.0f32, false);
                    for p in &elem.props {
                        match p.kind {
                            PlyPropKind::Scalar(t) => {
                                let val = t.read_bin(payload, &mut pos, be)?;
                                match p.name.as_str() {
                                    "x" => vx = val,
                                    "y" => vy = val,
                                    "z" => vz = val,
                                    "nx" => { nx = val; has_nx = true; }
                                    "ny" => { ny = val; has_ny = true; }
                                    "nz" => { nz = val; has_nz = true; }
                                    "s" | "u" | "texture_u" => { vu = val as f32; has_u = true; }
                                    "t" | "v" | "texture_v" => { vv = val as f32; has_v = true; }
                                    "red" | "r" => { r = if t.is_normalized_color() { (val / t.max_color_val()) as f32 } else { val as f32 }; has_col = true; }
                                    "green" | "g" => { g = if t.is_normalized_color() { (val / t.max_color_val()) as f32 } else { val as f32 }; has_col = true; }
                                    "blue" | "b" => { b = if t.is_normalized_color() { (val / t.max_color_val()) as f32 } else { val as f32 }; has_col = true; }
                                    "alpha" | "a" => { a = if t.is_normalized_color() { (val / t.max_color_val()) as f32 } else { val as f32 }; }
                                    other => {
                                        raw_custom.entry(other.to_string()).or_default().push(val);
                                    }
                                }
                            }
                            PlyPropKind::List(ct, it) => {
                                let n = ct.read_bin(payload, &mut pos, be)? as usize;
                                let skip = n.checked_mul(it.byte_size()).ok_or("PLY list overflow")?;
                                pos = pos.checked_add(skip).ok_or("PLY binary EOF")?;
                                if pos > payload.len() {
                                    return Err("PLY unexpected EOF in vertex list".into());
                                }
                            }
                        }
                    }
                    let pt = Vec3::new(vx, vy, vz);
                    raw_bb.include(pt);
                    raw_verts.push(pt);
                    raw_norms.push((has_nx && has_ny && has_nz).then(|| {
                        let n = Vec3::new(nx, ny, nz);
                        if n.len_sq() > 1e-18 { n.normalized() } else { Vec3::ZERO }
                    }));
                    raw_uvs.push((has_u && has_v).then_some([vu, vv]));
                    raw_cols.push(has_col.then_some([r, g, b, a]));
                } else if elem.name == "face" {
                    let mut fverts: SmallVec<[usize; 4]> = SmallVec::new();
                    let mut fuvs: Vec<[f32; 2]> = Vec::new();
                    for p in &elem.props {
                        match p.kind {
                            PlyPropKind::List(ct, it) => {
                                let n = ct.read_bin(payload, &mut pos, be)? as usize;
                                if n > 4096 {
                                    return Err("PLY face list exceeds 4096 items".into());
                                }
                                if p.name == "vertex_indices" || p.name == "vertex_index" {
                                    for _ in 0..n {
                                        let v = it.read_bin(payload, &mut pos, be)?;
                                        if v < 0.0 {
                                            return Err("PLY negative vertex index".into());
                                        }
                                        let vi = v as usize;
                                        if vi >= raw_verts.len() {
                                            return Err(format!("PLY face index {vi} out of range"));
                                        }
                                        fverts.push(vi);
                                    }
                                } else if p.name == "texcoord" && n % 2 == 0 {
                                    let mut raw_tc = Vec::with_capacity(n);
                                    for _ in 0..n {
                                        raw_tc.push(it.read_bin(payload, &mut pos, be)? as f32);
                                    }
                                    for pair in raw_tc.chunks_exact(2) {
                                        fuvs.push([pair[0], pair[1]]);
                                    }
                                } else {
                                    let skip = n.checked_mul(it.byte_size()).ok_or("PLY list overflow")?;
                                    pos = pos.checked_add(skip).ok_or("PLY binary EOF")?;
                                    if pos > payload.len() {
                                        return Err("PLY unexpected EOF in face list".into());
                                    }
                                }
                            }
                            PlyPropKind::Scalar(t) => {
                                let _ = t.read_bin(payload, &mut pos, be)?;
                            }
                        }
                    }
                    if fverts.len() >= 3 {
                        raw_faces.push((fverts, fuvs));
                    }
                } else {
                    for p in &elem.props {
                        match p.kind {
                            PlyPropKind::Scalar(t) => {
                                let _ = t.read_bin(payload, &mut pos, be)?;
                            }
                            PlyPropKind::List(ct, it) => {
                                let n = ct.read_bin(payload, &mut pos, be)? as usize;
                                let skip = n.checked_mul(it.byte_size()).ok_or("PLY list overflow")?;
                                pos = pos.checked_add(skip).ok_or("PLY binary EOF")?;
                                if pos > payload.len() {
                                    return Err("PLY unexpected EOF in extra element".into());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if raw_faces.is_empty() {
        return Err("PLY contained no valid faces".into());
    }
    let extent = raw_bb.size().len();
    let quant = if raw_bb.is_valid() && extent.is_finite() && extent > 0.0 {
        (1e5 / extent.clamp(1e-12, 1.0)).min(1e12)
    } else {
        1e5
    };
    let mut mesh = PolyMesh::new();
    let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(raw_verts.len());
    let mut norm_acc: Vec<Vec3> = Vec::new();
    let mut norm_cnt: Vec<u32> = Vec::new();
    let mut custom_acc: BTreeMap<String, Vec<f64>> = raw_custom
        .keys()
        .map(|k| (k.clone(), Vec::new()))
        .collect();
    for (fverts, fuvs) in raw_faces {
        let mut ring: SmallVec<[usize; 4]> = SmallVec::with_capacity(fverts.len());
        let mut ring_uvs: Vec<[f32; 2]> = Vec::new();
        let mut ring_cols: Vec<[f32; 4]> = Vec::new();
        let mut ring_norms: Vec<Vec3> = Vec::new();
        let has_corner_uv = fuvs.len() == fverts.len();
        let has_vert_uv = fverts.iter().all(|&vi| raw_uvs[vi].is_some());
        let has_vert_col = fverts.iter().all(|&vi| raw_cols[vi].is_some());
        let has_vert_norm = fverts.iter().all(|&vi| raw_norms[vi].is_some());

        for (k, &vi) in fverts.iter().enumerate() {
            let p = raw_verts[vi];
            let key = (
                (p.x * quant).round() as i64,
                (p.y * quant).round() as i64,
                (p.z * quant).round() as i64,
            );
            let mapped = *weld.entry(key).or_insert_with(|| {
                let id = mesh.add_vert(p);
                for (cname, src) in &raw_custom {
                    let v = src.get(vi).copied().unwrap_or(0.0);
                    if let Some(dst) = custom_acc.get_mut(cname) {
                        if dst.len() <= id {
                            dst.resize(id + 1, 0.0);
                        }
                        dst[id] = v;
                    }
                }
                id
            });
            if let Some(n) = raw_norms[vi] {
                if norm_acc.len() <= mapped {
                    norm_acc.resize(mapped + 1, Vec3::ZERO);
                    norm_cnt.resize(mapped + 1, 0);
                }
                norm_acc[mapped] += n;
                norm_cnt[mapped] += 1;
            }
            if ring.last().copied() != Some(mapped) {
                ring.push(mapped);
                if has_corner_uv {
                    ring_uvs.push(fuvs[k]);
                } else if has_vert_uv {
                    ring_uvs.push(raw_uvs[vi].unwrap());
                }
                if has_vert_col {
                    ring_cols.push(raw_cols[vi].unwrap());
                }
                if has_vert_norm {
                    ring_norms.push(raw_norms[vi].unwrap());
                }
            }
        }
        if ring.len() >= 3 && ring.first() == ring.last() {
            ring.pop();
            ring_uvs.pop();
            ring_cols.pop();
            ring_norms.pop();
        }
        if ring.len() >= 3 {
            let mut face = Face::new(ring, mesh.alloc_lineage(), 0).with_tag("imported");
            if ring_uvs.len() == face.verts.len() {
                face.uvs = ring_uvs;
            }
            if ring_cols.len() == face.verts.len() {
                face.colors = ring_cols;
            }
            if ring_norms.len() == face.verts.len() {
                face.corner_normals = ring_norms;
            }
            mesh.faces.push(face);
        }
    }
    if mesh.faces.is_empty() {
        return Err("PLY contained no valid non-degenerate faces".into());
    }
    if norm_cnt.iter().any(|&c| c > 0) {
        mesh.vertex_normals = (0..mesh.verts.len())
            .map(|i| {
                let a = norm_acc.get(i).copied().unwrap_or(Vec3::ZERO);
                if a.len_sq() > 1e-18 { a.normalized() } else { Vec3::ZERO }
            })
            .collect();
    }
    if !mesh.faces.is_empty() && mesh.faces.iter().all(|f| !f.uvs.is_empty()) {
        let uvs: Vec<Vec<[f32; 2]>> = mesh.faces.iter().map(|f| f.uvs.clone()).collect();
        mesh.uv_layers.insert("UVMap".into(), uvs);
        mesh.active_uv_layer = Some("UVMap".into());
    }
    if !mesh.faces.is_empty() && mesh.faces.iter().all(|f| !f.colors.is_empty()) {
        let cols: Vec<Vec<[f32; 4]>> = mesh.faces.iter().map(|f| f.colors.clone()).collect();
        mesh.color_layers.insert("Col".into(), cols);
        mesh.active_color_layer = Some("Col".into());
    }
    for (cname, mut vals) in custom_acc {
        if vals.len() == mesh.verts.len() && !cname.is_empty() {
            vals.resize(mesh.verts.len(), 0.0);
            mesh.named_attributes.attributes.insert(
                cname.clone(),
                NamedAttribute::new(cname, AttributeDomain::Point, AttributeStorage::Float(vals)),
            );
        }
    }
    let inv = crate::invariants::MeshInvariants::compute(&mesh);
    if inv.boundary_edges == 0 && inv.signed_volume < 0.0 {
        mesh.flip_winding();
    }
    Ok(mesh)
}

/// Export a [`PolyMesh`] to compact binary little-endian `.ply` bytes (positions, normals, optional UVs).
pub fn write_ply_bytes(mesh: &PolyMesh) -> Result<Vec<u8>, String> {
    if mesh.faces.is_empty() {
        return Err("cannot export empty mesh to PLY".into());
    }
    let has_uv = mesh
        .faces
        .iter()
        .all(|f| !f.uvs.is_empty() && f.uvs.len() == f.verts.len());
    let has_col = mesh
        .faces
        .iter()
        .all(|f| !f.colors.is_empty() && f.colors.len() == f.verts.len());

    // Audit F16 residual: the header declares uchar list counts.
    // Faces past 255 verts were silently truncated to 255 indices,
    // and texcoord counts (2 floats per vert) saturated at 255
    // while write_ply_bytes emitted up to 510 floats. Error instead.
    for f in &mesh.faces {
        if f.verts.len() > 255 {
            return Err(format!(
                "[CHECK] ply export: face with {} verts exceeds uchar vertex_indices count max 255 (binary PLY); triangulate or split the face first",
                f.verts.len()
            ));
        }
    }

    let has_vnorm = mesh.vertex_normals.len() == mesh.verts.len() && !mesh.vertex_normals.is_empty();
    let mut smooth_vnorm = vec![Vec3::ZERO; mesh.verts.len()];
    if has_vnorm {
        for (i, n) in mesh.vertex_normals.iter().enumerate() {
            smooth_vnorm[i] = if n.len_sq() > 1e-18 { n.normalized() } else { Vec3::Z };
        }
    } else {
        for (fi, f) in mesh.faces.iter().enumerate() {
            let fn_ = mesh.face_normal(fi);
            for &vi in &f.verts {
                smooth_vnorm[vi] += fn_;
            }
        }
        for n in &mut smooth_vnorm {
            let len = n.len();
            *n = if len > 1e-12 { *n * (1.0 / len) } else { Vec3::Z };
        }
    }

    let custom_float_attrs: Vec<(String, &[f64])> = mesh
        .named_attributes
        .iter()
        .filter_map(|(nm, attr)| {
            if attr.domain != AttributeDomain::Point {
                return None;
            }
            if let AttributeStorage::Float(vals) = &attr.storage {
                if vals.len() == mesh.verts.len() {
                    let safe: String = nm
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
                        .collect();
                    if !safe.is_empty() {
                        return Some((safe, vals.as_slice()));
                    }
                }
            }
            None
        })
        .collect();

    // Blender 5.3.1 PLY importer reads UVs strictly from per-vertex `property float s`/`t`
    // and deduplicates vertices by (pos, normal, color, uv) across UV/color/normal seams.
    #[derive(Clone, Copy)]
    struct PlyVert {
        src_vi: usize,
        p: Vec3,
        n: Vec3,
        col: [u8; 4],
        uv: [f32; 2],
    }
    let mut ply_verts: Vec<PlyVert> = Vec::with_capacity(mesh.verts.len());
    let mut vert_map: HashMap<(usize, [i32; 3], [u8; 4], [u32; 2]), u32> =
        HashMap::with_capacity(mesh.verts.len());
    let mut ply_faces: Vec<Vec<u32>> = Vec::with_capacity(mesh.faces.len());
    for (fi, f) in mesh.faces.iter().enumerate() {
        let fn_ = mesh.face_normal(fi);
        let has_cn = f.corner_normals.len() == f.verts.len();
        let mut f_ring = Vec::with_capacity(f.verts.len());
        for (ci, &vi) in f.verts.iter().enumerate() {
            let n = if has_cn {
                let cn = f.corner_normals[ci];
                if cn.len_sq() > 1e-18 { cn.normalized() } else { smooth_vnorm[vi] }
            } else if has_vnorm {
                smooth_vnorm[vi]
            } else if mesh.smooth_angle_deg.is_some() && !mesh.sharp_faces.contains(&fi) {
                smooth_vnorm[vi]
            } else if fn_.len_sq() > 1e-18 {
                fn_
            } else {
                smooth_vnorm[vi]
            };
            let col = if has_col {
                let c = f.colors[ci];
                [
                    (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (c[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (c[3].clamp(0.0, 1.0) * 255.0).round() as u8,
                ]
            } else {
                [255u8; 4]
            };
            let uv = if has_uv { f.uvs[ci] } else { [0.0f32; 2] };
            let nq = [
                (n.x * 1e5).round() as i32,
                (n.y * 1e5).round() as i32,
                (n.z * 1e5).round() as i32,
            ];
            let uvq = [uv[0].to_bits(), uv[1].to_bits()];
            let pvi = *vert_map.entry((vi, nq, col, uvq)).or_insert_with(|| {
                let idx = ply_verts.len() as u32;
                ply_verts.push(PlyVert {
                    src_vi: vi,
                    p: mesh.verts[vi],
                    n,
                    col,
                    uv,
                });
                idx
            });
            f_ring.push(pvi);
        }
        ply_faces.push(f_ring);
    }

    let mut out = Vec::with_capacity(512 + ply_verts.len() * 40 + mesh.faces.len() * 32);
    writeln!(out, "ply").map_err(|e| e.to_string())?;
    writeln!(out, "format binary_little_endian 1.0").map_err(|e| e.to_string())?;
    writeln!(out, "comment Exported by Aetheria geometry").map_err(|e| e.to_string())?;
    writeln!(out, "element vertex {}", ply_verts.len()).map_err(|e| e.to_string())?;
    writeln!(out, "property float x").map_err(|e| e.to_string())?;
    writeln!(out, "property float y").map_err(|e| e.to_string())?;
    writeln!(out, "property float z").map_err(|e| e.to_string())?;
    writeln!(out, "property float nx").map_err(|e| e.to_string())?;
    writeln!(out, "property float ny").map_err(|e| e.to_string())?;
    writeln!(out, "property float nz").map_err(|e| e.to_string())?;
    if has_col {
        writeln!(out, "property uchar red").map_err(|e| e.to_string())?;
        writeln!(out, "property uchar green").map_err(|e| e.to_string())?;
        writeln!(out, "property uchar blue").map_err(|e| e.to_string())?;
        writeln!(out, "property uchar alpha").map_err(|e| e.to_string())?;
    }
    if has_uv {
        writeln!(out, "property float s").map_err(|e| e.to_string())?;
        writeln!(out, "property float t").map_err(|e| e.to_string())?;
    }
    for (cname, _) in &custom_float_attrs {
        writeln!(out, "property float {cname}").map_err(|e| e.to_string())?;
    }
    writeln!(out, "element face {}", ply_faces.len()).map_err(|e| e.to_string())?;
    writeln!(out, "property list uchar uint vertex_indices").map_err(|e| e.to_string())?;
    writeln!(out, "end_header").map_err(|e| e.to_string())?;

    for pv in &ply_verts {
        for c in [
            pv.p.x as f32,
            pv.p.y as f32,
            pv.p.z as f32,
            pv.n.x as f32,
            pv.n.y as f32,
            pv.n.z as f32,
        ] {
            out.extend_from_slice(&c.to_le_bytes());
        }
        if has_col {
            out.extend_from_slice(&pv.col);
        }
        if has_uv {
            out.extend_from_slice(&pv.uv[0].to_le_bytes());
            out.extend_from_slice(&pv.uv[1].to_le_bytes());
        }
        for (_, vals) in &custom_float_attrs {
            out.extend_from_slice(&(vals[pv.src_vi] as f32).to_le_bytes());
        }
    }
    for f_ring in &ply_faces {
        let cnt = f_ring.len().min(255) as u8;
        out.push(cnt);
        for &pvi in f_ring.iter().take(cnt as usize) {
            out.extend_from_slice(&pvi.to_le_bytes());
        }
    }
    Ok(out)
}

pub fn write_ply(mesh: &PolyMesh, path: &Path) -> Result<(), String> {
    let bytes = write_ply_bytes(mesh)?;
    std::fs::write(path, bytes).map_err(|e| format!("write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_box;
    use crate::core::uv::cube_project_ex;

    #[test]
    fn ply_ascii_and_binary_roundtrip_preserves_uvs_colors_and_volume() {
        let mut cube = make_box(2.0, 2.0, 2.0, 1);
        cube_project_ex(&mut cube, 1.0, None, 0.0, false).unwrap();
        for f in &mut cube.faces {
            f.colors = vec![[0.5, 0.25, 0.75, 1.0]; f.verts.len()];
        }
        let bin = write_ply_bytes(&cube).unwrap();
        let back = read_ply_bytes_with_limits(&bin, 64 * 1024 * 1024, 1_000_000).unwrap();
        assert_eq!(back.faces.len(), 6);
        assert!((back.signed_volume() - 8.0).abs() < 1e-4);
        assert!(back.faces.iter().all(|f| f.uvs.len() == 4 && f.colors.len() == 4));

        // ASCII PLY with polygon faces + vertex UVs
        let ascii = b"ply\nformat ascii 1.0\nelement vertex 4\nproperty float x\nproperty float y\nproperty float z\nproperty float s\nproperty float t\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0 0.0 0.0\n2 0 0 1.0 0.0\n2 2 0 1.0 1.0\n0 2 0 0.0 1.0\n4 0 1 2 3\n";
        let m2 = read_ply_bytes_with_limits(ascii, 1024 * 1024, 1000).unwrap();
        assert_eq!(m2.faces.len(), 1);
        assert_eq!(m2.faces[0].uvs, vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
    }

    #[test]
    fn ply_export_rejects_faces_beyond_uchar_list_counts() {
        // Audit F16 residual: binary PLY declares uchar list counts;
        // faces over 255 verts were silently truncated, and texcoord
        // counts (2 per vert) saturated at 255 while writing more
        // floats. Both must error explicitly.
        fn ngon(n: usize, with_uv: bool) -> PolyMesh {
            let mut mesh = PolyMesh::new();
            for i in 0..n {
                let a = 2.0 * std::f64::consts::PI * i as f64 / n as f64;
                mesh.add_vert(Vec3::new(a.cos(), a.sin(), 0.0));
            }
            let verts: smallvec::SmallVec<[usize; 4]> = (0..n).collect();
            let mut face = Face::new(verts, 1, 1);
            if with_uv {
                face.uvs = vec![[0.0, 0.0]; n];
            }
            mesh.faces.push(face);
            mesh
        }
        let err = write_ply_bytes(&ngon(300, false)).unwrap_err();
        assert!(err.contains("255"), "got: {err}");
        let err_uv = write_ply_bytes(&ngon(300, true)).unwrap_err();
        assert!(err_uv.contains("255"), "got: {err_uv}");
        // In-range exports still work up to 255 verts even with UVs (per-vertex s/t).
        assert!(write_ply_bytes(&ngon(255, false)).is_ok());
        assert!(write_ply_bytes(&ngon(255, true)).is_ok());
    }

    #[test]
    fn f15_f21_ply_roundtrips_stored_normals_and_custom_attributes() {
        let mut quad = PolyMesh::new();
        for p in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ] {
            quad.add_vert(p);
        }
        quad.add_face(vec![0, 1, 2, 3], 0, None);
        // Stored custom normals intentionally tilted away from geometric +Z
        let tilted = Vec3::new(0.6, 0.0, 0.8).normalized();
        quad.vertex_normals = vec![tilted; 4];
        quad.named_attributes.attributes.insert(
            "temperature".into(),
            NamedAttribute::new(
                "temperature",
                AttributeDomain::Point,
                AttributeStorage::Float(vec![1.5, 2.5, 3.5, 4.5]),
            ),
        );

        let bin = write_ply_bytes(&quad).unwrap();
        let back = read_ply_bytes_with_limits(&bin, 1024 * 1024, 1000).unwrap();
        assert_eq!(back.vertex_normals.len(), 4);
        assert!(
            back.vertex_normals.iter().all(|n| (n.x - 0.6).abs() < 1e-5 && (n.z - 0.8).abs() < 1e-5),
            "expected preserved stored vertex normals, got {:?}",
            back.vertex_normals
        );
        let temp = back
            .named_attributes
            .get("temperature")
            .expect("missing custom PLY float attribute");
        assert_eq!(temp.domain, AttributeDomain::Point);
        if let AttributeStorage::Float(v) = &temp.storage {
            assert_eq!(v, &vec![1.5, 2.5, 3.5, 4.5]);
        } else {
            panic!("expected Float storage");
        }
    }
}
