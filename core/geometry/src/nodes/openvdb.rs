//! Read-only OpenVDB archive reader: parses real `.vdb` FloatGrids into
//! [`SparseVolumeGrid`]. Used by `ImportVdb` alongside the legacy Aetheria
//! custom container (see `super::io_formats::parse_vdb_bytes` dispatch).
//!
//! Format logic follows the OpenVDB file format as implemented by the
//! Traverse Research `vdb-rs` crate (MIT license); this implementation is
//! rewritten specialized to `f32` grids over byte slices, with every read
//! and allocation bounded by the input length. (The upstream crate can
//! abort on some well-formed files by allocating from an unchecked
//! compressed-size field; that failure class is structurally impossible
//! here.) Decompression is handled by [`super::blosc`] (LZ4/ZLIB/Zstd payloads,
//! byte/bitshuffle) and the in-house DEFLATE inflater for ZIP payloads.
//!
//! Supported subset, rejected explicitly outside it: file versions >= 213
//! (guid-carrying >= 218, transform-carrying >= 216), single-buffer trees,
//! `Tree_float_*` grids (half-float saved grids are upconverted),
//! uniform voxel scale, and no active root-level tiles. Vec3/point grids,
//! instanced grids, multi-buffer trees, and Blosc Snappy/BLOSCLZ payloads
//! produce errors rather than silent misdecodes.

use super::blosc::blosc_decompress;
use crate::core::math::Vec3;
use crate::core::model::geometry_set::SparseVolumeGrid;
use std::collections::HashMap;

/// On-disk magic of a real OpenVDB archive: bytes `20 42 44 56 00 00 00 00`
/// (" BDV\0\0\0\0", the big-endian spelling of `0x20424456_00000000`).
/// Note the Aetheria custom container uses the distinct byte order
/// `20 56 44 42` (" VDB"), so the two magics never collide.
pub const OPENVDB_MAGIC: [u8; 8] = *b" BDV\0\0\0\0";

const VERSION_MIN: u32 = 213;
const VERSION_SELECTIVE_COMPRESSION: u32 = 220;
const VERSION_NODE_MASK_COMPRESSION: u32 = 222;
const VERSION_BLOSC_COMPRESSION: u32 = 223;

const COMP_ZIP: u32 = 0x1;
const COMP_ACTIVE_MASK: u32 = 0x2;
const COMP_BLOSC: u32 = 0x4;

fn err(msg: &str) -> String {
    format!("[CHECK] OpenVDB: {msg}")
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }
    fn seek(&mut self, pos: u64) -> Result<(), String> {
        let pos = usize::try_from(pos).map_err(|_| err("seek position overflow"))?;
        if pos > self.data.len() {
            return Err(err("seek beyond end of input"));
        }
        self.pos = pos;
        Ok(())
    }
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        if n > self.remaining() {
            return Err(err("unexpected end of input"));
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.bytes(1)?[0])
    }
    fn u64le(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.bytes(8)?.try_into().unwrap()))
    }
    fn u32le(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }
    fn i32le(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }
    fn i64le(&mut self) -> Result<i64, String> {
        Ok(i64::from_le_bytes(self.bytes(8)?.try_into().unwrap()))
    }
    fn f32le(&mut self) -> Result<f32, String> {
        Ok(f32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }
    fn f64le(&mut self) -> Result<f64, String> {
        Ok(f64::from_le_bytes(self.bytes(8)?.try_into().unwrap()))
    }
    fn vec3i(&mut self) -> Result<[i32; 3], String> {
        Ok([self.i32le()?, self.i32le()?, self.i32le()?])
    }
    fn vec3f64(&mut self) -> Result<[f64; 3], String> {
        Ok([self.f64le()?, self.f64le()?, self.f64le()?])
    }
    fn read_name(&mut self) -> Result<String, String> {
        let len = self.u32le()? as usize;
        let raw = self.bytes(len)?;
        Ok(String::from_utf8_lossy(raw).into_owned())
    }
}

#[derive(Debug)]
enum MetaVal {
    Bool(bool),
    Other,
}

fn read_metadata(cur: &mut Cursor) -> Result<HashMap<String, MetaVal>, String> {
    let count = cur.u32le()?;
    if count as usize > cur.remaining() / 12 + 1 {
        return Err(err("metadata entry count exceeds input"));
    }
    let mut meta = HashMap::new();
    for _ in 0..count {
        let name = cur.read_name()?;
        let data_type = cur.read_name()?;
        let len = cur.u32le()? as usize;
        if len > cur.remaining() {
            return Err(err("metadata value exceeds input"));
        }
        match data_type.as_str() {
            "string" => {
                let _ = cur.bytes(len)?;
                meta.insert(name, MetaVal::Other);
            }
            "bool" => {
                let v = cur.u8()? != 0;
                meta.insert(name, MetaVal::Bool(v));
            }
            "int32" | "float" => {
                let _ = cur.bytes(4)?;
                meta.insert(name, MetaVal::Other);
            }
            "int64" => {
                let _ = cur.bytes(8)?;
                meta.insert(name, MetaVal::Other);
            }
            "vec3i" => {
                let _ = cur.bytes(12)?;
                meta.insert(name, MetaVal::Other);
            }
            _ => {
                let _ = cur.bytes(len)?;
                meta.insert(name, MetaVal::Other);
            }
        }
    }
    Ok(meta)
}

#[derive(Debug, Clone)]
struct Descriptor {
    name: String,
    grid_type: String,
    instance_parent: String,
    grid_pos: u64,
    block_pos: u64,
    compression: u32,
    is_half_float: bool,
}

struct Archive {
    version: u32,
    descriptors: Vec<Descriptor>,
}

fn parse_archive(data: &[u8]) -> Result<Archive, String> {
    let mut cur = Cursor::new(data);
    if cur.bytes(8)? != &OPENVDB_MAGIC[..] {
        return Err(err(
            "invalid archive magic; not a supported OpenVDB file (unsupported OpenVDB variants are not supported by this parser)",
        ));
    }
    let version = cur.u32le()?;
    if version < VERSION_MIN {
        return Err(err(&format!(
            "unsupported file version {version} (minimum {VERSION_MIN}); older OpenVDB files are not supported"
        )));
    }
    let _library_major = cur.u32le()?;
    let _library_minor = cur.u32le()?;
    if cur.u8()? != 1 {
        return Err(err("archive without grid offsets is not supported"));
    }
    let mut default_compression = if version >= VERSION_BLOSC_COMPRESSION {
        COMP_BLOSC | COMP_ACTIVE_MASK
    } else {
        COMP_ZIP | COMP_ACTIVE_MASK
    };
    if (VERSION_SELECTIVE_COMPRESSION..VERSION_NODE_MASK_COMPRESSION).contains(&version) {
        default_compression = if cur.u8()? == 1 { COMP_ZIP } else { 0 };
    }
    if version >= 218 {
        let _guid = cur.bytes(36)?;
    } else {
        return Err(err(&format!(
            "unsupported file version {version} (< 218: no ASCII guid)"
        )));
    }
    let _ = read_metadata(&mut cur)?;
    let grid_count = cur.u32le()?;
    if grid_count > 4096 {
        return Err(err("grid count exceeds sane limit"));
    }
    let mut descriptors = Vec::new();
    for _ in 0..grid_count {
        let name = cur.read_name()?;
        let grid_type = cur.read_name()?;
        let instance_parent = if version >= 216 {
            cur.read_name()?
        } else {
            return Err(err(&format!(
                "unsupported file version {version} (< 216: no transform instancing)"
            )));
        };
        let grid_pos = cur.u64le()?;
        let block_pos = cur.u64le()?;
        let end_pos = cur.u64le()?;
        if end_pos > data.len() as u64 || grid_pos > end_pos || block_pos > end_pos {
            return Err(err("grid descriptor offsets out of range"));
        }
        let mut compression = default_compression;
        cur.seek(grid_pos)?;
        if version >= VERSION_NODE_MASK_COMPRESSION {
            compression = cur.u32le()?;
            if compression & !(COMP_ZIP | COMP_ACTIVE_MASK | COMP_BLOSC) != 0 {
                return Err(err(&format!("invalid compression flags {compression}")));
            }
        }
        let meta = read_metadata(&mut cur)?;
        let is_half_float = matches!(meta.get("is_saved_as_half_float"), Some(MetaVal::Bool(true)));
        if descriptors.iter().any(|d: &Descriptor| d.name == name) {
            return Err(err(&format!("duplicate grid name {name}")));
        }
        descriptors.push(Descriptor {
            name,
            grid_type,
            instance_parent,
            grid_pos,
            block_pos,
            compression,
            is_half_float,
        });
        cur.seek(end_pos)?;
    }
    Ok(Archive { version, descriptors })
}

// ---- node data -------------------------------------------------------

fn read_masks(cur: &mut Cursor, nbits: usize) -> Result<Vec<u64>, String> {
    let words = nbits / 64;
    let mut out = Vec::with_capacity(words);
    for _ in 0..words {
        out.push(cur.u64le()? as u64);
    }
    Ok(out)
}

fn mask_bit(words: &[u64], idx: usize) -> bool {
    words.get(idx / 64).is_some_and(|w| (w >> (idx % 64)) & 1 == 1)
}

fn mask_count_ones(words: &[u64], nbits: usize) -> usize {
    (0..nbits).filter(|&i| mask_bit(words, i)).count()
}

/// IEEE 754 half -> single conversion (exact, including subnormals).
fn half_to_f32(h: u16) -> f32 {
    let sign = ((h >> 15) & 1) as u32;
    let exp = ((h >> 10) & 0x1F) as i32;
    let frac = (h & 0x3FF) as u32;
    if exp == 31 {
        return f32::from_bits((sign << 31) | 0x7F80_0000 | (frac << 13));
    }
    if exp == 0 {
        if frac == 0 {
            return if sign == 1 { -0.0 } else { 0.0 };
        }
        let v = (frac as f32) * f32::powi(2.0, -24);
        return if sign == 1 { -v } else { v };
    }
    f32::from_bits((sign << 31) | (((exp + 112) as u32) << 23) | (frac << 13))
}

/// Reads `count` stored f32 values honoring the per-grid compression mode.
/// `half` selects 16-bit stored elements (upconverted to f32).
fn read_compressed_values(
    cur: &mut Cursor,
    compression: u32,
    half: bool,
    count: usize,
) -> Result<Vec<f32>, String> {
    // Note: no early return for count == 0. OpenVDB always writes the
    // i64 size prefix (and a 16-byte empty Blosc frame) even for empty
    // node buffers; skipping it desyncs the stream (observed on
    // level-set grids whose upper nodes store zero values).
    let elem = if half { 2usize } else { 4usize };
    let expected_bytes = count
        .checked_mul(elem)
        .ok_or_else(|| err("value count overflow"))?;
    let raw: Vec<u8> = if compression & COMP_BLOSC != 0 {
        let n = cur.i64le()?;
        if n <= 0 {
            read_raw_stored(cur, n, elem, expected_bytes)?
        } else {
            let n = usize::try_from(n).map_err(|_| err("compressed size overflow"))?;
            if n < 16 || n > cur.remaining() {
                return Err(err("blosc chunk size out of range"));
            }
            let chunk = cur.bytes(n)?;
            let header_nbytes = i32::from_le_bytes(chunk[4..8].try_into().unwrap());
            if header_nbytes < 0 || header_nbytes as usize != expected_bytes {
                return Err(err("blosc decompressed size mismatch"));
            }
            blosc_decompress(chunk)?
        }
    } else if compression & COMP_ZIP != 0 {
        let n = cur.i64le()?;
        if n <= 0 {
            read_raw_stored(cur, n, elem, expected_bytes)?
        } else {
            let n = usize::try_from(n).map_err(|_| err("compressed size overflow"))?;
            if n < 2 || n > cur.remaining() {
                return Err(err("zlib chunk size out of range"));
            }
            let chunk = cur.bytes(n)?;
            // Audit REG-N6: cap expansion at the declared chunk size.
            let out = super::io_formats::inflate_deflate_limited(&chunk[2..], Some(expected_bytes))
                .map_err(|e| err(&format!("zlib chunk decode failed: {e}")))?;
            if out.len() != expected_bytes {
                return Err(err("zlib decompressed size mismatch"));
            }
            out
        }
    } else {
        cur.bytes(expected_bytes)?.to_vec()
    };
    if raw.len() != expected_bytes {
        return Err(err("stored value byte size mismatch"));
    }
    let mut out = Vec::with_capacity(count);
    if half {
        for c in raw.chunks_exact(2) {
            out.push(half_to_f32(u16::from_le_bytes([c[0], c[1]])));
        }
    } else {
        for c in raw.chunks_exact(4) {
            out.push(f32::from_le_bytes([c[0], c[1], c[2], c[3]]));
        }
    }
    Ok(out)
}

/// Negative size prefix: elements stored uncompressed.
fn read_raw_stored(
    cur: &mut Cursor,
    negative_nbytes: i64,
    elem: usize,
    expected_bytes: usize,
) -> Result<Vec<u8>, String> {
    let stored_bytes = negative_nbytes
        .checked_neg()
        .ok_or_else(|| err("stored size overflow"))?;
    if stored_bytes as usize != expected_bytes || stored_bytes % elem as i64 != 0 {
        return Err(err("stored element count mismatch"));
    }
    Ok(cur.bytes(expected_bytes)?.to_vec())
}

// Node metadata codes (OpenVDB file format, version >= 222).
const META_NO_MASK_ONE_INACTIVE: u8 = 2;
const META_MASK_NO_INACTIVE: u8 = 3;
const META_MASK_ONE_INACTIVE: u8 = 4;
const META_MASK_TWO_INACTIVE: u8 = 5;
const META_NO_MASK_ALL_VALS: u8 = 6;

/// Reads one node's value array, expanding inactive entries per the node
/// metadata selection mask exactly like the reference reader.
fn read_node_data(
    cur: &mut Cursor,
    version: u32,
    compression: u32,
    half: bool,
    num_values: usize,
    value_mask: &[u64],
) -> Result<Vec<f32>, String> {
    let meta = if version >= VERSION_NODE_MASK_COMPRESSION {
        cur.u8()?
    } else {
        META_NO_MASK_ALL_VALS
    };
    if meta > META_NO_MASK_ALL_VALS {
        return Err(err(&format!("invalid node metadata byte {meta}")));
    }
    let inactive0 = if matches!(meta, META_NO_MASK_ONE_INACTIVE | META_MASK_ONE_INACTIVE | META_MASK_TWO_INACTIVE) {
        cur.f32le()?
    } else {
        0.0
    };
    let inactive1 = if meta == META_MASK_TWO_INACTIVE {
        cur.f32le()?
    } else {
        0.0
    };
    let selection_mask: Vec<u64> = if matches!(meta, META_MASK_NO_INACTIVE | META_MASK_ONE_INACTIVE | META_MASK_TWO_INACTIVE) {
        read_masks(cur, num_values.div_ceil(64) * 64)?
    } else {
        Vec::new()
    };
    let count = if compression & COMP_ACTIVE_MASK != 0
        && meta != META_NO_MASK_ALL_VALS
        && version >= VERSION_NODE_MASK_COMPRESSION
    {
        mask_count_ones(value_mask, num_values)
    } else {
        num_values
    };
    let data = read_compressed_values(cur, compression, half, count)?;
    if compression & COMP_ACTIVE_MASK != 0 && data.len() != num_values {
        let mut expanded = vec![0.0f32; num_values];
        let mut read_idx = 0usize;
        for dest in 0..num_values {
            expanded[dest] = if mask_bit(value_mask, dest) {
                let v = *data
                    .get(read_idx)
                    .ok_or_else(|| err("active-mask expansion overran stored data"))?;
                read_idx += 1;
                v
            } else if mask_bit(&selection_mask, dest) {
                inactive1
            } else {
                inactive0
            };
        }
        if read_idx != data.len() {
            return Err(err("active-mask expansion did not consume stored data"));
        }
        Ok(expanded)
    } else {
        Ok(data)
    }
}

struct NodeHeader {
    child_mask: Vec<u64>,
    value_mask: Vec<u64>,
    data: Vec<f32>,
}

fn read_node_header(
    cur: &mut Cursor,
    log2_dim: u32,
    version: u32,
    compression: u32,
    half: bool,
) -> Result<NodeHeader, String> {
    let linear_dim = 1usize << (3 * log2_dim);
    let child_mask = read_masks(cur, linear_dim)?;
    let value_mask = read_masks(cur, linear_dim)?;
    let num_values = if version < VERSION_NODE_MASK_COMPRESSION {
        linear_dim - mask_count_ones(&child_mask, linear_dim)
    } else {
        linear_dim
    };
    let data = read_node_data(cur, version, compression, half, num_values, &value_mask)?;
    Ok(NodeHeader { child_mask, value_mask, data })
}

// ---- parsed tree -----------------------------------------------------

struct Leaf {
    origin: [i32; 3],
    buffer: Vec<f32>,
}

struct Node4Parsed {
    origin: [i32; 3],
    child_mask: Vec<u64>,
    value_mask: Vec<u64>,
    data: Vec<f32>,
    leaves: Vec<Leaf>,
}

struct RootParsed {
    origin: [i32; 3],
    child_mask: Vec<u64>,
    value_mask: Vec<u64>,
    data: Vec<f32>,
    children: Vec<Node4Parsed>,
}

struct GridParsed {
    translation: [f64; 3],
    voxel_size: [f64; 3],
    background: f32,
    root_tiles: Vec<([i32; 3], f32, bool)>,
    roots: Vec<RootParsed>,
}

fn local5(idx: usize) -> [i32; 3] {
    [
        ((idx >> 10) & 31) as i32,
        ((idx >> 5) & 31) as i32,
        (idx & 31) as i32,
    ]
}

fn local4(idx: usize) -> [i32; 3] {
    [
        ((idx >> 8) & 15) as i32,
        ((idx >> 4) & 15) as i32,
        (idx & 15) as i32,
    ]
}

fn add_scaled(origin: [i32; 3], local: [i32; 3], stride: i32) -> [i32; 3] {
    [
        origin[0] + local[0] * stride,
        origin[1] + local[1] * stride,
        origin[2] + local[2] * stride,
    ]
}

/// Value of an internal tile slot. For file versions before node-mask
/// compression the stored array omits child slots, so the value is at the
/// ordinal of this slot among non-child slots.
fn tile_value(data: &[f32], offset: usize, child_mask: &[u64], version: u32) -> Option<f32> {
    if version >= VERSION_NODE_MASK_COMPRESSION {
        data.get(offset).copied()
    } else {
        let ordinal = (0..offset).filter(|&i| !mask_bit(child_mask, i)).count();
        data.get(ordinal).copied()
    }
}

fn read_transform(cur: &mut Cursor) -> Result<([f64; 3], [f64; 3]), String> {
    let name = cur.read_name()?;
    match name.as_str() {
        "UniformScaleMap" | "ScaleMap" => {
            let _scale = cur.vec3f64()?;
            let voxel_size = cur.vec3f64()?;
            let _ = cur.vec3f64()?;
            let _ = cur.vec3f64()?;
            let _ = cur.vec3f64()?;
            Ok(([0.0, 0.0, 0.0], voxel_size))
        }
        "UniformScaleTranslateMap" | "ScaleTranslateMap" => {
            let translation = cur.vec3f64()?;
            let _scale = cur.vec3f64()?;
            let voxel_size = cur.vec3f64()?;
            let _ = cur.vec3f64()?;
            let _ = cur.vec3f64()?;
            let _ = cur.vec3f64()?;
            Ok((translation, voxel_size))
        }
        other => Err(err(&format!("unsupported transform '{other}'"))),
    }
}

fn read_grid(data: &[u8], archive: &Archive, desc: &Descriptor) -> Result<GridParsed, String> {
    let version = archive.version;
    let mut cur = Cursor::new(data);
    cur.seek(desc.grid_pos)?;
    let compression = if version >= VERSION_NODE_MASK_COMPRESSION {
        let c = cur.u32le()?;
        if c & !(COMP_ZIP | COMP_ACTIVE_MASK | COMP_BLOSC) != 0 {
            return Err(err(&format!("invalid compression flags {c}")));
        }
        let _ = read_metadata(&mut cur)?;
        c
    } else {
        let _ = read_metadata(&mut cur)?;
        desc.compression
    };
    if version < 216 {
        return Err(err(&format!(
            "unsupported file version {version} (< 216: no transform)"
        )));
    }
    let (translation, voxel_size) = read_transform(&mut cur)?;
    // Tree topology.
    let buffer_count = cur.u32le()?;
    if buffer_count != 1 {
        return Err(err("multi-buffer trees are not supported"));
    }
    let background = cur.f32le()?;
    let tile_count = cur.u32le()? as usize;
    if tile_count > cur.remaining() / 17 {
        return Err(err("root tile count exceeds input"));
    }
    let mut root_tiles = Vec::with_capacity(tile_count);
    for _ in 0..tile_count {
        let coord = cur.vec3i()?;
        let value = cur.f32le()?;
        let active = cur.u8()? != 0;
        root_tiles.push((coord, value, active));
    }
    let root_count = cur.u32le()? as usize;
    if root_count > 1_000_000 {
        return Err(err("root node count exceeds sane limit"));
    }
    let mut roots: Vec<RootParsed> = Vec::with_capacity(root_count);
    for _ in 0..root_count {
        let origin = cur.vec3i()?;
        let h5 = read_node_header(&mut cur, 5, version, compression, desc.is_half_float)?;
        let mut children = Vec::new();
        for idx in (0..32768).filter(|&i| mask_bit(&h5.child_mask, i)) {
            let node4_origin = add_scaled(origin, local5(idx), 128);
            let h4 = read_node_header(&mut cur, 4, version, compression, desc.is_half_float)?;
            let mut leaves = Vec::new();
            for lidx in (0..4096).filter(|&i| mask_bit(&h4.child_mask, i)) {
                // Leaf topology stores only the value mask here; leaf
                // buffers live in the blocks section.
                let _topology_mask = read_masks(&mut cur, 512)?;
                leaves.push(Leaf {
                    origin: add_scaled(node4_origin, local4(lidx), 8),
                    buffer: Vec::new(),
                });
            }
            children.push(Node4Parsed {
                origin: node4_origin,
                child_mask: h4.child_mask,
                value_mask: h4.value_mask,
                data: h4.data,
                leaves,
            });
        }
        roots.push(RootParsed {
            origin,
            child_mask: h5.child_mask,
            value_mask: h5.value_mask,
            data: h5.data,
            children,
        });
    }
    // Leaf buffers from the blocks section (same traversal order).
    cur.seek(desc.block_pos)?;
    for root in roots.iter_mut() {
        for node4 in root.children.iter_mut() {
            for leaf in node4.leaves.iter_mut() {
                let value_mask = read_masks(&mut cur, 512)?;
                if version < VERSION_NODE_MASK_COMPRESSION {
                    leaf.origin = cur.vec3i()?;
                    if cur.u8()? != 1 {
                        return Err(err("multi-buffer leaves are not supported"));
                    }
                }
                leaf.buffer = read_node_data(
                    &mut cur,
                    version,
                    compression,
                    desc.is_half_float,
                    512,
                    &value_mask,
                )?;
            }
        }
    }
    Ok(GridParsed {
        translation,
        voxel_size,
        background,
        root_tiles,
        roots,
    })
}

// ---- conversion ------------------------------------------------------

fn fill_box(
    grid: &mut SparseVolumeGrid,
    origin: [i32; 3],
    size: [i32; 3],
    value: f32,
) -> Result<(), String> {
    if !value.is_finite() {
        return Err(err("non-finite tile value in OpenVDB grid"));
    }
    let bg = grid.background;
    if value == bg {
        return Ok(());
    }
    let bmin = [
        origin[0].div_euclid(8),
        origin[1].div_euclid(8),
        origin[2].div_euclid(8),
    ];
    let bmax = [
        (origin[0] + size[0] - 1).div_euclid(8),
        (origin[1] + size[1] - 1).div_euclid(8),
        (origin[2] + size[2] - 1).div_euclid(8),
    ];
    for bx in bmin[0]..=bmax[0] {
        for by in bmin[1]..=bmax[1] {
            for bz in bmin[2]..=bmax[2] {
                let bo = [bx * 8, by * 8, bz * 8];
                let fully = (0..3).all(|a| origin[a] <= bo[a] && bo[a] + 8 <= origin[a] + size[a]);
                if fully {
                    grid.bricks.insert((bx, by, bz), vec![value; SparseVolumeGrid::BRICK_CELLS]);
                } else {
                    for ix in origin[0].max(bo[0])..=(origin[0] + size[0] - 1).min(bo[0] + 7) {
                        for iy in origin[1].max(bo[1])..=(origin[1] + size[1] - 1).min(bo[1] + 7) {
                            for iz in origin[2].max(bo[2])..=(origin[2] + size[2] - 1).min(bo[2] + 7) {
                                grid.set_voxel(ix, iy, iz, value)?;
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn insert_leaf(grid: &mut SparseVolumeGrid, leaf: &Leaf) -> Result<(), String> {
    if leaf.buffer.len() != SparseVolumeGrid::BRICK_CELLS {
        return Err(err("leaf buffer size mismatch"));
    }
    let aligned = leaf.origin.iter().all(|o| o.rem_euclid(8) == 0);
    if !aligned {
        for lz in 0..8i32 {
            for ly in 0..8i32 {
                for lx in 0..8i32 {
                    let v = leaf.buffer[(lx * 64 + ly * 8 + lz) as usize];
                    if !v.is_finite() {
                        return Err(err("non-finite voxel value in OpenVDB grid"));
                    }
                    grid.set_voxel(
                        leaf.origin[0] + lx,
                        leaf.origin[1] + ly,
                        leaf.origin[2] + lz,
                        v,
                    )?;
                }
            }
        }
        return Ok(());
    }
    // OpenVDB leaf order is x-major (index = lx*64 + ly*8 + lz); our brick
    // order is z-major (index = lx + 8*(ly + 8*lz)). Transpose while copying.
    let bg = grid.background;
    let mut brick = vec![bg; SparseVolumeGrid::BRICK_CELLS];
    for lz in 0..8usize {
        for ly in 0..8usize {
            for lx in 0..8usize {
                let v = leaf.buffer[lx * 64 + ly * 8 + lz];
                if !v.is_finite() {
                    return Err(err("non-finite voxel value in OpenVDB grid"));
                }
                brick[lx + 8 * (ly + 8 * lz)] = v;
            }
        }
    }
    if brick.iter().all(|&v| v == bg) {
        return Ok(());
    }
    let key = (
        leaf.origin[0].div_euclid(8),
        leaf.origin[1].div_euclid(8),
        leaf.origin[2].div_euclid(8),
    );
    grid.bricks.insert(key, brick);
    Ok(())
}

fn convert(parsed: GridParsed, version: u32) -> Result<SparseVolumeGrid, String> {
    let vs = parsed.voxel_size;
    if vs.iter().any(|v| !(v.is_finite() && *v > 0.0)) {
        return Err(err("invalid voxel size in OpenVDB transform"));
    }
    let vmax = vs.iter().copied().fold(f64::MIN_POSITIVE, f64::max);
    let vmin = vs.iter().copied().fold(f64::INFINITY, f64::min);
    if vmax - vmin > 1e-9 * vmax.max(1.0) {
        return Err(err(&format!(
            "non-uniform voxel scale {vs:?} is not supported (uniform grids only)"
        )));
    }
    let active_root_tiles = parsed
        .root_tiles
        .iter()
        .filter(|(_, v, active)| *active && *v != parsed.background)
        .count();
    if active_root_tiles > 0 {
        return Err(err(&format!(
            "{active_root_tiles} active root-level tiles are not supported"
        )));
    }
    let mut grid = SparseVolumeGrid::new(
        Vec3::new(parsed.translation[0], parsed.translation[1], parsed.translation[2]),
        vs[0],
        parsed.background,
    )?;
    for root in &parsed.roots {
        // Node5-level tiles cover 128^3 voxels each.
        for offset in 0..32768usize {
            if mask_bit(&root.value_mask, offset) && !mask_bit(&root.child_mask, offset) {
                if let Some(v) = tile_value(&root.data, offset, &root.child_mask, version) {
                    fill_box(&mut grid, add_scaled(root.origin, local5(offset), 128), [128, 128, 128], v)?;
                }
            }
        }
        for node4 in &root.children {
            // Node3-level tiles cover 8^3 voxels (exactly one brick).
            for offset in 0..4096usize {
                if mask_bit(&node4.value_mask, offset) && !mask_bit(&node4.child_mask, offset) {
                    if let Some(v) = tile_value(&node4.data, offset, &node4.child_mask, version) {
                        fill_box(&mut grid, add_scaled(node4.origin, local4(offset), 8), [8, 8, 8], v)?;
                    }
                }
            }
            for leaf in &node4.leaves {
                insert_leaf(&mut grid, leaf)?;
            }
        }
    }
    Ok(grid)
}

/// Parses a real OpenVDB archive (FloatGrid subset, see module docs) into
/// a [`SparseVolumeGrid`]. The density grid is preferred when present.
pub fn parse_openvdb_bytes(bytes: &[u8]) -> Result<SparseVolumeGrid, String> {
    let archive = parse_archive(bytes)?;
    let is_float = |d: &Descriptor| d.grid_type.contains("float");
    let desc = archive
        .descriptors
        .iter()
        .find(|d| is_float(d) && d.name == "density")
        .or_else(|| archive.descriptors.iter().find(|d| is_float(d)))
        .ok_or_else(|| {
            err(&format!(
                "no float grid in OpenVDB archive (grids: {:?}); Vec3/point grids are not supported",
                archive.descriptors.iter().map(|d| d.name.as_str()).collect::<Vec<_>>()
            ))
        })?;
    if !desc.instance_parent.is_empty() {
        return Err(err(&format!(
            "instanced grid '{}' (parent '{}') is not supported",
            desc.name, desc.instance_parent
        )));
    }
    let parsed = read_grid(bytes, &archive, desc)?;
    convert(parsed, archive.version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_float_conversion_known_values() {
        assert_eq!(half_to_f32(0x3C00), 1.0);
        assert_eq!(half_to_f32(0xC000), -2.0);
        assert_eq!(half_to_f32(0x0000), 0.0);
        assert_eq!(half_to_f32(0x8000).to_bits(), (-0.0f32).to_bits());
        assert_eq!(half_to_f32(0x0001), f32::powi(2.0, -24));
        assert!(half_to_f32(0x7C00).is_infinite());
        assert!(half_to_f32(0x7E00).is_nan());
        assert!((half_to_f32(0x3555) - 0.333251953125).abs() < 1e-9);
    }

    fn mask_bytes(nbits: usize, bits: &[usize]) -> Vec<u8> {
        let mut v = vec![0u8; nbits / 8];
        for &i in bits {
            v[i / 8] |= 1 << (i % 8);
        }
        v
    }

    struct SyntheticParams {
        translation: [f64; 3],
        voxel_size: [f64; 3],
        root_tile: Option<(f32, bool)>,
    }

    /// Builds a minimal version-224 OpenVDB archive: one "density" float
    /// grid, one root -> one internal node -> one leaf at the origin.
    /// Per-grid compression is ACTIVE_MASK only (raw stored values), leaf
    /// pattern bits {0, 83, 209, 511} with values [1.5, 42.0, 7.0, 9.0]
    /// in OpenVDB leaf order (index = lx*64 + ly*8 + lz).
    fn build_synthetic(p: &SyntheticParams) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        out.extend_from_slice(&OPENVDB_MAGIC);
        out.extend_from_slice(&224u32.to_le_bytes());
        out.extend_from_slice(&12u32.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.push(1);
        out.extend_from_slice(&[b'0'; 36]);
        out.extend_from_slice(&0u32.to_le_bytes()); // archive metadata
        out.extend_from_slice(&1u32.to_le_bytes()); // grid count
        let write_name = |out: &mut Vec<u8>, s: &str| {
            out.extend_from_slice(&(s.len() as u32).to_le_bytes());
            out.extend_from_slice(s.as_bytes());
        };
        write_name(&mut out, "density");
        write_name(&mut out, "Tree_float_5_4_3");
        write_name(&mut out, "");
        let grid_pos_at = out.len();
        out.extend_from_slice(&0u64.to_le_bytes());
        let block_pos_at = out.len();
        out.extend_from_slice(&0u64.to_le_bytes());
        let end_pos_at = out.len();
        out.extend_from_slice(&0u64.to_le_bytes());
        let grid_pos = out.len() as u64;
        out.extend_from_slice(&COMP_ACTIVE_MASK.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // grid metadata
        write_name(&mut out, "UniformScaleTranslateMap");
        for v in p.translation {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in p.voxel_size {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in p.voxel_size {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in p.voxel_size {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in p.voxel_size {
            out.extend_from_slice(&(v * v).to_le_bytes());
        }
        for v in p.voxel_size {
            out.extend_from_slice(&v.to_le_bytes());
        }
        // Tree topology.
        out.extend_from_slice(&1u32.to_le_bytes()); // buffer count
        out.extend_from_slice(&0f32.to_le_bytes()); // background
        match p.root_tile {
            Some((value, active)) => {
                out.extend_from_slice(&1u32.to_le_bytes());
                for _ in 0..3 {
                    out.extend_from_slice(&0i32.to_le_bytes());
                }
                out.extend_from_slice(&value.to_le_bytes());
                out.push(if active { 1 } else { 0 });
            }
            None => out.extend_from_slice(&0u32.to_le_bytes()),
        }
        out.extend_from_slice(&1u32.to_le_bytes()); // root count
        for _ in 0..3 {
            out.extend_from_slice(&0i32.to_le_bytes()); // root origin
        }
        // Node5 header: child bit 0, empty value mask, meta=3, no data.
        out.extend_from_slice(&mask_bytes(32768, &[0]));
        out.extend_from_slice(&mask_bytes(32768, &[]));
        out.push(3);
        out.extend_from_slice(&mask_bytes(32768, &[]));
        // Node4 header: child bit 0.
        out.extend_from_slice(&mask_bytes(4096, &[0]));
        out.extend_from_slice(&mask_bytes(4096, &[]));
        out.push(3);
        out.extend_from_slice(&mask_bytes(4096, &[]));
        // Leaf topology mask (mirrors the blocks mask below).
        let pattern = [0usize, 83, 209, 511];
        out.extend_from_slice(&mask_bytes(512, &pattern));
        let block_pos = out.len() as u64;
        // Leaf blocks: mask, meta=3, selection mask, raw stored values.
        out.extend_from_slice(&mask_bytes(512, &pattern));
        out.push(3);
        out.extend_from_slice(&mask_bytes(512, &[]));
        for v in [1.5f32, 42.0, 7.0, 9.0] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        let end_pos = out.len() as u64;
        out[grid_pos_at..grid_pos_at + 8].copy_from_slice(&grid_pos.to_le_bytes());
        out[block_pos_at..block_pos_at + 8].copy_from_slice(&block_pos.to_le_bytes());
        out[end_pos_at..end_pos_at + 8].copy_from_slice(&end_pos.to_le_bytes());
        out
    }

    fn default_params() -> SyntheticParams {
        SyntheticParams {
            translation: [10.0, 20.0, 30.0],
            voxel_size: [0.25, 0.25, 0.25],
            root_tile: None,
        }
    }

    #[test]
    fn synthetic_openvdb_float_grid_converts() {
        let bytes = build_synthetic(&default_params());
        let grid = parse_openvdb_bytes(&bytes).unwrap();
        assert_eq!(grid.origin, Vec3::new(10.0, 20.0, 30.0));
        assert_eq!(grid.voxel_size, 0.25);
        // OpenVDB leaf index 83 = (lx,ly,lz) (1,2,3); index 209 = (3,2,1).
        // The transpose-sensitive pair proves axis order handling.
        assert_eq!(grid.get_voxel(1, 2, 3), 42.0);
        assert_eq!(grid.get_voxel(3, 2, 1), 7.0);
        assert_eq!(grid.get_voxel(0, 0, 0), 1.5);
        assert_eq!(grid.get_voxel(7, 7, 7), 9.0);
        assert_eq!(grid.get_voxel(2, 2, 2), 0.0);
        assert_eq!(grid.brick_count(), 1);
    }

    #[test]
    fn synthetic_openvdb_nonuniform_scale_rejected() {
        let p = SyntheticParams {
            voxel_size: [0.5, 0.25, 0.5],
            ..default_params()
        };
        let err = parse_openvdb_bytes(&build_synthetic(&p)).unwrap_err();
        assert!(err.contains("non-uniform"), "{err}");
    }

    #[test]
    fn synthetic_openvdb_active_root_tile_rejected() {
        let p = SyntheticParams {
            root_tile: Some((1.0, true)),
            ..default_params()
        };
        let err = parse_openvdb_bytes(&build_synthetic(&p)).unwrap_err();
        assert!(err.contains("root-level tiles"), "{err}");
    }

    #[test]
    fn openvdb_garbage_rejected() {
        let err = parse_openvdb_bytes(&[1, 2, 3, 4]).unwrap_err();
        assert!(err.contains("OpenVDB"), "{err}");
    }

    /// Real-file verification against the official OpenVDB sample models.
    /// Run with: AETHERIA_OPENVDB_FIXTURE_DIR=<dir with .vdb files>
    /// (smoke.vdb, torus.vdb, explosion.vdb, fire.vdb, sphere.vdb, cube.vdb)
    #[test]
    #[ignore = "requires real .vdb fixtures via AETHERIA_OPENVDB_FIXTURE_DIR"]
    fn openvdb_real_fixtures_parse() {
        let dir = std::env::var("AETHERIA_OPENVDB_FIXTURE_DIR")
            .expect("AETHERIA_OPENVDB_FIXTURE_DIR must point at .vdb fixtures");
        let load = |name: &str| -> Vec<u8> {
            std::fs::read(format!("{dir}/{name}")).unwrap_or_else(|e| panic!("{name}: {e}"))
        };
        let smoke = parse_openvdb_bytes(&load("smoke.vdb")).expect("smoke.vdb density grid");
        assert!((smoke.voxel_size - 0.4761904761904765).abs() < 1e-12);
        let n = smoke.active_voxel_count();
        assert!((1_000_000..=1_100_000).contains(&n), "smoke active voxels {n}");
        let mut mn = f32::INFINITY;
        let mut mx = f32::NEG_INFINITY;
        for b in smoke.bricks.values() {
            for &v in b {
                assert!(v.is_finite());
                mn = mn.min(v);
                mx = mx.max(v);
            }
        }
        assert!(mn >= 0.0 && (mx - 5.7148438).abs() < 0.01, "smoke range [{mn},{mx}]");

        let torus = parse_openvdb_bytes(&load("torus.vdb")).expect("torus.vdb level set");
        let mut tmin = f32::INFINITY;
        let mut tmax = f32::NEG_INFINITY;
        for b in torus.bricks.values() {
            for &v in b {
                assert!(v.is_finite());
                tmin = tmin.min(v);
                tmax = tmax.max(v);
            }
        }
        assert!(tmin < 0.0 && tmax > 0.0, "torus signed range [{tmin},{tmax}]");

        // These must return (Ok or Err) without panicking or aborting;
        // fire.vdb's density grid aborts the upstream vdb-rs crate.
        for name in ["explosion.vdb", "fire.vdb", "sphere.vdb", "cube.vdb"] {
            match parse_openvdb_bytes(&load(name)) {
                Ok(g) => {
                    for b in g.bricks.values() {
                        assert!(b.iter().all(|v| v.is_finite()), "{name} finite cells");
                    }
                }
                Err(e) => eprintln!("{name}: Err {e}"),
            }
        }
    }
}
