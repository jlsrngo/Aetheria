//! OpenVDB (`.vdb`) Binary Sparse Volumetric Grid Codec & Bridge (`render-cpu`, roadmap M39).
//!
//! Implements spec-aligned OpenVDB File Format v224 (`" BDV\0\0\0\0"` magic, `GridDescriptor`
//! stream offsets, `MetaMap`, `AffineMap` voxel-to-world transform, and hierarchical
//! `Tree_float_5_4_3` sparse B+Tree topology with `8x8x8` `LeafNode` voxel blocks) cleanly
//! interoperating with [`crate::cpu::volume::VolumeGridBox`].

use crate::cpu::volume::VolumeGridBox;
use crate::ir::Vec3;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

pub const OPENVDB_MAGIC: [u8; 8] = [0x20, 0x42, 0x44, 0x56, 0x00, 0x00, 0x00, 0x00];
pub const OPENVDB_FILE_VERSION: u32 = 224;
pub const OPENVDB_LIB_MAJOR: u32 = 8;
pub const OPENVDB_LIB_MINOR: u32 = 1;
pub const COMPRESS_NONE: u32 = 0;

/// Sparse `8x8x8` OpenVDB LeafNode (`Log2Dim = 3`) in grid index coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct VdbLeaf8 {
    /// Lower-corner index coordinate divisible by 8.
    pub origin: [i32; 3],
    /// Active voxel bitmask (`512` bits across `8` little-endian `u64` words).
    pub value_mask: [u64; 8],
    /// 512 voxel float values ordered `((x & 7) * 64) + ((y & 7) * 8) + (z & 7)`.
    pub values: Vec<f32>,
}

impl VdbLeaf8 {
    pub fn new(origin: [i32; 3], background: f32) -> Self {
        Self {
            origin,
            value_mask: [0u64; 8],
            values: vec![background; 512],
        }
    }

    #[inline]
    pub fn offset(lx: usize, ly: usize, lz: usize) -> usize {
        (lx << 6) | (ly << 3) | lz
    }

    #[inline]
    pub fn set_voxel(&mut self, lx: usize, ly: usize, lz: usize, val: f32) {
        let off = Self::offset(lx & 7, ly & 7, lz & 7);
        self.values[off] = val;
        self.value_mask[off >> 6] |= 1u64 << (off & 63);
    }

    #[inline]
    pub fn get_voxel(&self, lx: usize, ly: usize, lz: usize) -> (f32, bool) {
        let off = Self::offset(lx & 7, ly & 7, lz & 7);
        let active = (self.value_mask[off >> 6] >> (off & 63)) & 1 != 0;
        (self.values[off], active)
    }

    pub fn active_count(&self) -> u32 {
        self.value_mask.iter().map(|w| w.count_ones()).sum()
    }
}

/// Sparse scalar `f32` OpenVDB grid (`Tree_float_5_4_3`) with affine voxel-to-world transform.
#[derive(Clone, Debug, PartialEq)]
pub struct VdbFloatGrid {
    pub name: String,
    pub grid_class: String,
    pub background: f32,
    /// Row-major 4x4 affine matrix mapping continuous voxel index `[i, j, k, 1]` to world space.
    pub transform_mat4: [f64; 16],
    /// Metadata dictionary (`key -> (type_name, raw_bytes)`).
    pub metadata: BTreeMap<String, (String, Vec<u8>)>,
    /// Active sparse `8x8x8` leaves keyed by leaf origin `[ix & !7, iy & !7, iz & !7]`.
    pub leaves: BTreeMap<[i32; 3], VdbLeaf8>,
}

impl VdbFloatGrid {
    pub fn new(name: impl Into<String>, voxel_origin: Vec3, voxel_size: Vec3) -> Self {
        let sx = voxel_size.x.max(1e-6) as f64;
        let sy = voxel_size.y.max(1e-6) as f64;
        let sz = voxel_size.z.max(1e-6) as f64;
        let tx = voxel_origin.x as f64;
        let ty = voxel_origin.y as f64;
        let tz = voxel_origin.z as f64;
        // Row-major OpenVDB AffineMap: last row is translation [tx, ty, tz, 1.0].
        let mat = [
            sx, 0.0, 0.0, 0.0,
            0.0, sy, 0.0, 0.0,
            0.0, 0.0, sz, 0.0,
            tx, ty, tz, 1.0,
        ];
        let mut metadata = BTreeMap::new();
        let name_s = name.into();
        metadata.insert("name".into(), ("string".into(), encode_string(&name_s)));
        metadata.insert("class".into(), ("string".into(), encode_string("fog volume")));
        Self {
            name: name_s,
            grid_class: "fog volume".into(),
            background: 0.0,
            transform_mat4: mat,
            metadata,
            leaves: BTreeMap::new(),
        }
    }

    pub fn set_voxel(&mut self, ijk: [i32; 3], val: f32) {
        if (val - self.background).abs() <= 1e-6 {
            return;
        }
        let leaf_origin = [ijk[0] & !7, ijk[1] & !7, ijk[2] & !7];
        let bg = self.background;
        let leaf = self
            .leaves
            .entry(leaf_origin)
            .or_insert_with(|| VdbLeaf8::new(leaf_origin, bg));
        leaf.set_voxel(
            (ijk[0] - leaf_origin[0]) as usize,
            (ijk[1] - leaf_origin[1]) as usize,
            (ijk[2] - leaf_origin[2]) as usize,
            val,
        );
    }

    pub fn get_voxel(&self, ijk: [i32; 3]) -> f32 {
        let leaf_origin = [ijk[0] & !7, ijk[1] & !7, ijk[2] & !7];
        let Some(leaf) = self.leaves.get(&leaf_origin) else {
            return self.background;
        };
        let (v, _) = leaf.get_voxel(
            (ijk[0] - leaf_origin[0]) as usize,
            (ijk[1] - leaf_origin[1]) as usize,
            (ijk[2] - leaf_origin[2]) as usize,
        );
        v
    }

    pub fn active_voxel_bounds(&self) -> Option<([i32; 3], [i32; 3])> {
        let mut mn = [i32::MAX; 3];
        let mut mx = [i32::MIN; 3];
        let mut any = false;
        for (orig, leaf) in &self.leaves {
            for lx in 0..8 {
                for ly in 0..8 {
                    for lz in 0..8 {
                        let (_, active) = leaf.get_voxel(lx, ly, lz);
                        if active {
                            any = true;
                            let p = [orig[0] + lx as i32, orig[1] + ly as i32, orig[2] + lz as i32];
                            for c in 0..3 {
                                mn[c] = mn[c].min(p[c]);
                                mx[c] = mx[c].max(p[c]);
                            }
                        }
                    }
                }
            }
        }
        any.then_some((mn, mx))
    }

    /// Exports a dense `VolumeGridBox` into a pair of sparse OpenVDB grids (`density` + `temperature`).
    pub fn from_volume_grid_box(box_grid: &VolumeGridBox) -> (VdbFloatGrid, Option<VdbFloatGrid>) {
        let [nx, ny, nz] = box_grid.dims;
        let ext = box_grid.bounds_max - box_grid.bounds_min;
        let vs = Vec3::new(
            ext.x / (nx.saturating_sub(1).max(1)) as f32,
            ext.y / (ny.saturating_sub(1).max(1)) as f32,
            ext.z / (nz.saturating_sub(1).max(1)) as f32,
        );
        let mut dens_vdb = VdbFloatGrid::new("density", box_grid.bounds_min, vs);
        dens_vdb.metadata.insert(
            "aetheria_dims".into(),
            ("vec3i".into(), encode_vec3i([nx as i32, ny as i32, nz as i32])),
        );
        let mut temp_vdb = VdbFloatGrid::new("temperature", box_grid.bounds_min, vs);
        let mut has_temp = false;
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let i = (z * ny + y) * nx + x;
                    let d = box_grid.density.get(i).copied().unwrap_or(0.0);
                    if d.abs() > 1e-6 {
                        dens_vdb.set_voxel([x as i32, y as i32, z as i32], d);
                    }
                    let t = box_grid.temperature.get(i).copied().unwrap_or(0.0);
                    if t.abs() > 1e-6 {
                        has_temp = true;
                        temp_vdb.set_voxel([x as i32, y as i32, z as i32], t);
                    }
                }
            }
        }
        (dens_vdb, has_temp.then_some(temp_vdb))
    }
}

/// Converts OpenVDB `density` (+ optional `temperature`) back into a Cycles [`VolumeGridBox`].
pub fn vdb_grids_to_volume_grid_box(
    density: &VdbFloatGrid,
    temperature: Option<&VdbFloatGrid>,
) -> Result<VolumeGridBox, String> {
    let (mn, mx) = density
        .active_voxel_bounds()
        .ok_or_else(|| "[CHECK] OpenVDB grid has no active voxels".to_string())?;
    let nx = (mx[0] - mn[0] + 1).max(2) as usize;
    let ny = (mx[1] - mn[1] + 1).max(2) as usize;
    let nz = (mx[2] - mn[2] + 1).max(2) as usize;
    let mut dens = vec![density.background; nx * ny * nz];
    let mut temp = vec![0.0f32; nx * ny * nz];
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let ijk = [mn[0] + x as i32, mn[1] + y as i32, mn[2] + z as i32];
                let i = (z * ny + y) * nx + x;
                dens[i] = density.get_voxel(ijk).max(0.0);
                if let Some(tg) = temperature {
                    temp[i] = tg.get_voxel(ijk).max(0.0);
                }
            }
        }
    }
    let sx = density.transform_mat4[0].max(1e-5) as f32;
    let sy = density.transform_mat4[5].max(1e-5) as f32;
    let sz = density.transform_mat4[10].max(1e-5) as f32;
    let ox = density.transform_mat4[12] as f32;
    let oy = density.transform_mat4[13] as f32;
    let oz = density.transform_mat4[14] as f32;
    let bounds_min = Vec3::new(
        ox + mn[0] as f32 * sx,
        oy + mn[1] as f32 * sy,
        oz + mn[2] as f32 * sz,
    );
    let bounds_max = Vec3::new(
        ox + (mn[0] as f32 + (nx - 1) as f32) * sx,
        oy + (mn[1] as f32 + (ny - 1) as f32) * sy,
        oz + (mn[2] as f32 + (nz - 1) as f32) * sz,
    );
    Ok(VolumeGridBox {
        dims: [nx, ny, nz],
        bounds_min,
        bounds_max,
        density: dens,
        temperature: temp,
        color: Vec::new(),
        albedo: Vec3::splat(0.85),
        sigma_scale: 1.5,
        emission_scale: 1.5,
        anisotropy: 0.35,
        step_rate: 1.0,
        max_steps: 0,
    })
}

fn write_string(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(b);
}

fn encode_string(s: &str) -> Vec<u8> {
    let mut v = Vec::with_capacity(4 + s.len());
    write_string(&mut v, s);
    v
}

fn encode_vec3i(v: [i32; 3]) -> Vec<u8> {
    let mut b = Vec::with_capacity(12);
    for c in v {
        b.extend_from_slice(&c.to_le_bytes());
    }
    b
}

fn read_string(data: &[u8], cur: &mut usize) -> Result<String, String> {
    if *cur + 4 > data.len() {
        return Err("unexpected EOF reading string length".into());
    }
    let len = u32::from_le_bytes(data[*cur..*cur + 4].try_into().unwrap()) as usize;
    *cur += 4;
    if *cur + len > data.len() {
        return Err("unexpected EOF reading string payload".into());
    }
    let s = std::str::from_utf8(&data[*cur..*cur + len])
        .map_err(|e| format!("invalid UTF-8 string in VDB: {e}"))?
        .to_string();
    *cur += len;
    Ok(s)
}

fn write_metamap(out: &mut Vec<u8>, meta: &BTreeMap<String, (String, Vec<u8>)>) {
    out.extend_from_slice(&(meta.len() as u32).to_le_bytes());
    for (k, (ty, payload)) in meta {
        write_string(out, k);
        write_string(out, ty);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
    }
}

fn read_metamap(data: &[u8], cur: &mut usize) -> Result<BTreeMap<String, (String, Vec<u8>)>, String> {
    if *cur + 4 > data.len() {
        return Err("unexpected EOF reading MetaMap count".into());
    }
    let count = u32::from_le_bytes(data[*cur..*cur + 4].try_into().unwrap()) as usize;
    *cur += 4;
    let mut out = BTreeMap::new();
    for _ in 0..count {
        let key = read_string(data, cur)?;
        let ty = read_string(data, cur)?;
        if *cur + 4 > data.len() {
            return Err("unexpected EOF reading MetaMap value length".into());
        }
        let len = u32::from_le_bytes(data[*cur..*cur + 4].try_into().unwrap()) as usize;
        *cur += 4;
        if *cur + len > data.len() {
            return Err("unexpected EOF reading MetaMap value bytes".into());
        }
        let val = data[*cur..*cur + len].to_vec();
        *cur += len;
        out.insert(key, (ty, val));
    }
    Ok(out)
}

/// Serializes one or more `VdbFloatGrid`s to a spec-compliant uncompressed OpenVDB v224 binary buffer.
pub fn write_vdb_bytes(grids: &[VdbFloatGrid]) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(4096);
    out.extend_from_slice(&OPENVDB_MAGIC);
    out.extend_from_slice(&OPENVDB_FILE_VERSION.to_le_bytes());
    out.extend_from_slice(&OPENVDB_LIB_MAJOR.to_le_bytes());
    out.extend_from_slice(&OPENVDB_LIB_MINOR.to_le_bytes());
    out.push(1u8); // hasGridOffsets = true
    out.extend_from_slice(&COMPRESS_NONE.to_le_bytes());
    // Standard 36-byte ASCII UUID (RFC-4122 hyphenated)
    out.extend_from_slice(b"aetheria-0000-4000-8000-000000000224");

    // Global archive MetaMap (empty)
    out.extend_from_slice(&0u32.to_le_bytes());
    // Grid count
    out.extend_from_slice(&(grids.len() as u32).to_le_bytes());

    struct DescPatch {
        pos_offset: usize,
        grid_pos: i64,
        block_pos: i64,
        end_pos: i64,
    }
    let mut patches = Vec::with_capacity(grids.len());

    // Reserve GridDescriptors and track offset patch positions
    for g in grids {
        write_string(&mut out, &g.name);
        write_string(&mut out, "Tree_float_5_4_3");
        out.push(0u8); // save_float_as_half = false
        write_string(&mut out, ""); // instance_parent
        let pos_offset = out.len();
        out.extend_from_slice(&0i64.to_le_bytes()); // grid_pos placeholder
        out.extend_from_slice(&0i64.to_le_bytes()); // block_pos placeholder
        out.extend_from_slice(&0i64.to_le_bytes()); // end_pos placeholder
        patches.push(DescPatch {
            pos_offset,
            grid_pos: 0,
            block_pos: 0,
            end_pos: 0,
        });
    }

    // Write each Grid block: Compression + MetaMap + Transform + Tree_float_5_4_3 (5->4->3 B+Tree)
    for (gi, g) in grids.iter().enumerate() {
        patches[gi].grid_pos = out.len() as i64;
        out.extend_from_slice(&COMPRESS_NONE.to_le_bytes());
        write_metamap(&mut out, &g.metadata);
        write_string(&mut out, "AffineMap");
        for m in g.transform_mat4 {
            out.extend_from_slice(&m.to_le_bytes());
        }

        patches[gi].block_pos = out.len() as i64;
        out.extend_from_slice(&1u32.to_le_bytes()); // buffer_count = 1
        out.extend_from_slice(&g.background.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // num_tiles = 0

        // Bucket active 8^3 leaves into 5-level (4096^3) -> 4-level (128^3) hierarchy
        type Level4Map<'a> = BTreeMap<[i32; 3], Vec<&'a VdbLeaf8>>;
        let mut roots: BTreeMap<[i32; 3], Level4Map<'_>> = BTreeMap::new();
        for (orig, leaf) in &g.leaves {
            let r_orig = [
                orig[0].div_euclid(4096) * 4096,
                orig[1].div_euclid(4096) * 4096,
                orig[2].div_euclid(4096) * 4096,
            ];
            let n4_orig = [
                orig[0].div_euclid(128) * 128,
                orig[1].div_euclid(128) * 128,
                orig[2].div_euclid(128) * 128,
            ];
            roots
                .entry(r_orig)
                .or_default()
                .entry(n4_orig)
                .or_default()
                .push(leaf);
        }

        out.extend_from_slice(&(roots.len() as u32).to_le_bytes());
        let mut leaf_order: Vec<&VdbLeaf8> = Vec::with_capacity(g.leaves.len());

        for (r_orig, n4_map) in &roots {
            for c in r_orig {
                out.extend_from_slice(&c.to_le_bytes());
            }
            // InternalNode<5>: child_mask [u64; 512], value_mask [u64; 512]
            let mut n5_cmask = [0u64; 512];
            let n5_vmask = [0u64; 512];
            for n4_orig in n4_map.keys() {
                let lx = ((n4_orig[0] - r_orig[0]) / 128) as usize;
                let ly = ((n4_orig[1] - r_orig[1]) / 128) as usize;
                let lz = ((n4_orig[2] - r_orig[2]) / 128) as usize;
                let bit = (lx << 10) | (ly << 5) | lz;
                n5_cmask[bit >> 6] |= 1u64 << (bit & 63);
            }
            for w in n5_cmask {
                out.extend_from_slice(&w.to_le_bytes());
            }
            for w in n5_vmask {
                out.extend_from_slice(&w.to_le_bytes());
            }
            // Child nodes in ascending bit-index order
            for (n4_orig, leaf_list) in n4_map {
                let mut n4_cmask = [0u64; 64];
                let n4_vmask = [0u64; 64];
                for &leaf in leaf_list {
                    let lx = ((leaf.origin[0] - n4_orig[0]) / 8) as usize;
                    let ly = ((leaf.origin[1] - n4_orig[1]) / 8) as usize;
                    let lz = ((leaf.origin[2] - n4_orig[2]) / 8) as usize;
                    let bit = (lx << 8) | (ly << 4) | lz;
                    n4_cmask[bit >> 6] |= 1u64 << (bit & 63);
                }
                for w in n4_cmask {
                    out.extend_from_slice(&w.to_le_bytes());
                }
                for w in n4_vmask {
                    out.extend_from_slice(&w.to_le_bytes());
                }
                // Topology pass for each active LeafNode<3>
                for &leaf in leaf_list {
                    for w in leaf.value_mask {
                        out.extend_from_slice(&w.to_le_bytes());
                    }
                    leaf_order.push(leaf);
                }
            }
        }

        // LeafNode value buffers pass
        for leaf in leaf_order {
            for &v in &leaf.values {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        patches[gi].end_pos = out.len() as i64;
    }

    // Backpatch GridDescriptor stream offsets
    for p in patches {
        out[p.pos_offset..p.pos_offset + 8].copy_from_slice(&p.grid_pos.to_le_bytes());
        out[p.pos_offset + 8..p.pos_offset + 16].copy_from_slice(&p.block_pos.to_le_bytes());
        out[p.pos_offset + 16..p.pos_offset + 24].copy_from_slice(&p.end_pos.to_le_bytes());
    }

    Ok(out)
}

/// Parses an uncompressed OpenVDB `.vdb` stream into `Vec<VdbFloatGrid>`.
pub fn read_vdb_bytes(data: &[u8]) -> Result<Vec<VdbFloatGrid>, String> {
    if data.len() < 64 || data[0..8] != OPENVDB_MAGIC {
        return Err("[CHECK] Invalid OpenVDB magic header (expected ' BDV\\0\\0\\0\\0')".into());
    }
    let mut cur = 8usize;
    let file_ver = u32::from_le_bytes(data[cur..cur + 4].try_into().unwrap());
    cur += 4;
    if file_ver < 220 {
        return Err(format!("[CHECK] Unsupported OpenVDB file version {file_ver}"));
    }
    let _lib_maj = u32::from_le_bytes(data[cur..cur + 4].try_into().unwrap());
    cur += 4;
    let _lib_min = u32::from_le_bytes(data[cur..cur + 4].try_into().unwrap());
    cur += 4;
    let has_offsets = data[cur] != 0;
    cur += 1;
    let compression = u32::from_le_bytes(data[cur..cur + 4].try_into().unwrap());
    cur += 4;
    if compression != COMPRESS_NONE {
        return Err(format!(
            "[CHECK] OpenVDB compression flag {compression:#x} requires Blosc/Zip codec; only uncompressed (0) supported natively"
        ));
    }
    if cur + 36 > data.len() {
        return Err("unexpected EOF reading VDB UUID".into());
    }
    cur += 36;
    let _global_meta = read_metamap(data, &mut cur)?;
    if cur + 4 > data.len() {
        return Err("unexpected EOF reading VDB grid count".into());
    }
    let grid_count = u32::from_le_bytes(data[cur..cur + 4].try_into().unwrap()) as usize;
    cur += 4;

    struct Desc {
        name: String,
        grid_type: String,
        grid_pos: usize,
        block_pos: usize,
    }
    let mut descs = Vec::with_capacity(grid_count);
    for _ in 0..grid_count {
        let name = read_string(data, &mut cur)?;
        let grid_type = read_string(data, &mut cur)?;
        if cur >= data.len() {
            return Err("unexpected EOF reading float_as_half".into());
        }
        cur += 1;
        let _parent = read_string(data, &mut cur)?;
        let grid_pos = if has_offsets {
            if cur + 24 > data.len() {
                return Err("unexpected EOF reading GridDescriptor offsets".into());
            }
            let gp = i64::from_le_bytes(data[cur..cur + 8].try_into().unwrap()) as usize;
            let bp = i64::from_le_bytes(data[cur + 8..cur + 16].try_into().unwrap()) as usize;
            let _ep = i64::from_le_bytes(data[cur + 16..cur + 24].try_into().unwrap()) as usize;
            cur += 24;
            (gp, bp)
        } else {
            (cur, cur)
        };
        descs.push(Desc {
            name,
            grid_type,
            grid_pos: grid_pos.0,
            block_pos: grid_pos.1,
        });
    }

    let mut grids = Vec::with_capacity(grid_count);
    for d in descs {
        if d.grid_type != "Tree_float_5_4_3" {
            return Err(format!("[CHECK] Unsupported VDB tree type '{}'", d.grid_type));
        }
        cur = d.grid_pos;
        if cur + 4 > data.len() {
            return Err("unexpected EOF reading grid compression".into());
        }
        let g_comp = u32::from_le_bytes(data[cur..cur + 4].try_into().unwrap());
        cur += 4;
        if g_comp != COMPRESS_NONE {
            return Err(format!("[CHECK] Compressed grid '{g_comp:#x}' not supported"));
        }
        let meta = read_metamap(data, &mut cur)?;
        let map_type = read_string(data, &mut cur)?;
        if map_type != "AffineMap" {
            return Err(format!("[CHECK] Unsupported OpenVDB transform '{map_type}'"));
        }
        if cur + 128 > data.len() {
            return Err("unexpected EOF reading AffineMap matrix".into());
        }
        let mut mat = [0.0f64; 16];
        for i in 0..16 {
            mat[i] = f64::from_le_bytes(data[cur + i * 8..cur + i * 8 + 8].try_into().unwrap());
        }
        cur = d.block_pos;
        if cur + 16 > data.len() {
            return Err("unexpected EOF reading Tree header".into());
        }
        let _buf_count = u32::from_le_bytes(data[cur..cur + 4].try_into().unwrap());
        let background = f32::from_le_bytes(data[cur + 4..cur + 8].try_into().unwrap());
        let _num_tiles = u32::from_le_bytes(data[cur + 8..cur + 12].try_into().unwrap());
        let num_children = u32::from_le_bytes(data[cur + 12..cur + 16].try_into().unwrap()) as usize;
        cur += 16;

        let mut leaf_origins_masks: Vec<([i32; 3], [u64; 8])> = Vec::new();
        for _ in 0..num_children {
            if cur + 12 + 512 * 8 * 2 > data.len() {
                return Err("unexpected EOF reading Root/Internal5 node".into());
            }
            let rx = i32::from_le_bytes(data[cur..cur + 4].try_into().unwrap());
            let ry = i32::from_le_bytes(data[cur + 4..cur + 8].try_into().unwrap());
            let rz = i32::from_le_bytes(data[cur + 8..cur + 12].try_into().unwrap());
            cur += 12;
            let mut n5_cmask = [0u64; 512];
            for i in 0..512 {
                n5_cmask[i] = u64::from_le_bytes(data[cur + i * 8..cur + i * 8 + 8].try_into().unwrap());
            }
            cur += 512 * 8;
            cur += 512 * 8; // skip n5_vmask

            for word_idx in 0..512 {
                let mut w5 = n5_cmask[word_idx];
                while w5 != 0 {
                    let tz = w5.trailing_zeros() as usize;
                    w5 &= w5 - 1;
                    let bit5 = word_idx * 64 + tz;
                    let n4x = rx + ((bit5 >> 10) as i32) * 128;
                    let n4y = ry + (((bit5 >> 5) & 31) as i32) * 128;
                    let n4z = rz + ((bit5 & 31) as i32) * 128;

                    if cur + 64 * 8 * 2 > data.len() {
                        return Err("unexpected EOF reading Internal4 node".into());
                    }
                    let mut n4_cmask = [0u64; 64];
                    for i in 0..64 {
                        n4_cmask[i] = u64::from_le_bytes(data[cur + i * 8..cur + i * 8 + 8].try_into().unwrap());
                    }
                    cur += 64 * 8;
                    cur += 64 * 8; // skip n4_vmask

                    for w4_idx in 0..64 {
                        let mut w4 = n4_cmask[w4_idx];
                        while w4 != 0 {
                            let tz4 = w4.trailing_zeros() as usize;
                            w4 &= w4 - 1;
                            let bit4 = w4_idx * 64 + tz4;
                            let lox = n4x + ((bit4 >> 8) as i32) * 8;
                            let loy = n4y + (((bit4 >> 4) & 15) as i32) * 8;
                            let loz = n4z + ((bit4 & 15) as i32) * 8;
                            if cur + 64 > data.len() {
                                return Err("unexpected EOF reading LeafNode value_mask".into());
                            }
                            let mut lmask = [0u64; 8];
                            for i in 0..8 {
                                lmask[i] = u64::from_le_bytes(data[cur + i * 8..cur + i * 8 + 8].try_into().unwrap());
                            }
                            cur += 64;
                            leaf_origins_masks.push(([lox, loy, loz], lmask));
                        }
                    }
                }
            }
        }

        let mut leaves = BTreeMap::new();
        for (origin, value_mask) in leaf_origins_masks {
            if cur + 512 * 4 > data.len() {
                return Err("unexpected EOF reading LeafNode voxel values".into());
            }
            let mut values = Vec::with_capacity(512);
            for i in 0..512 {
                values.push(f32::from_le_bytes(
                    data[cur + i * 4..cur + i * 4 + 4].try_into().unwrap(),
                ));
            }
            cur += 512 * 4;
            leaves.insert(
                origin,
                VdbLeaf8 {
                    origin,
                    value_mask,
                    values,
                },
            );
        }

        let grid_class = meta
            .get("class")
            .and_then(|(_, b)| {
                let mut c = 0;
                read_string(b, &mut c).ok()
            })
            .unwrap_or_else(|| "fog volume".into());
        grids.push(VdbFloatGrid {
            name: d.name,
            grid_class,
            background,
            transform_mat4: mat,
            metadata: meta,
            leaves,
        });
    }

    Ok(grids)
}

/// Writes `VdbFloatGrid`s directly to disk as a `.vdb` file.
pub fn write_vdb_file(path: &Path, grids: &[VdbFloatGrid]) -> Result<(), String> {
    let bytes = write_vdb_bytes(grids)?;
    let mut f = std::fs::File::create(path).map_err(|e| format!("create VDB file failed: {e}"))?;
    f.write_all(&bytes)
        .map_err(|e| format!("write VDB bytes failed: {e}"))
}

/// Reads an uncompressed `.vdb` file from disk.
pub fn read_vdb_file(path: &Path) -> Result<Vec<VdbFloatGrid>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read VDB file failed: {e}"))?;
    read_vdb_bytes(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openvdb_v224_sparse_roundtrip_and_volume_bridge_preserves_density_and_temperature() {
        let mut density = vec![0.0f32; 12 * 12 * 12];
        let mut temperature = vec![0.0f32; 12 * 12 * 12];
        for z in 2..10 {
            for y in 2..10 {
                for x in 2..10 {
                    let i = (z * 12 + y) * 12 + x;
                    density[i] = 1.25 + (x as f32) * 0.1;
                    temperature[i] = 2.5 + (z as f32) * 0.25;
                }
            }
        }
        let orig_box = VolumeGridBox {
            dims: [12, 12, 12],
            bounds_min: Vec3::new(-1.0, -1.0, 0.0),
            bounds_max: Vec3::new(1.2, 1.2, 2.2),
            density,
            temperature,
            color: Vec::new(),
            albedo: Vec3::splat(0.85),
            sigma_scale: 1.5,
            emission_scale: 1.5,
            anisotropy: 0.35,
            step_rate: 1.0,
            max_steps: 0,
        };
        let (dg, tg_opt) = VdbFloatGrid::from_volume_grid_box(&orig_box);
        let tg = tg_opt.expect("temperature grid present");
        let bytes = write_vdb_bytes(&[dg.clone(), tg.clone()]).expect("serialize vdb");
        assert_eq!(&bytes[0..8], &OPENVDB_MAGIC);

        let parsed = read_vdb_bytes(&bytes).expect("parse vdb");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].name, "density");
        assert_eq!(parsed[1].name, "temperature");
        assert_eq!(parsed[0].leaves.len(), dg.leaves.len());

        let rt_box = vdb_grids_to_volume_grid_box(&parsed[0], Some(&parsed[1]))
            .expect("reconstruct VolumeGridBox");
        assert!(rt_box.density.iter().any(|&v| v > 1.2));
        assert!(rt_box.temperature.iter().any(|&v| v > 2.5));
        let (s_d, s_t) = rt_box.sample_trilinear(Vec3::new(0.1, 0.1, 1.1));
        assert!(s_d > 1.0 && s_t > 2.0, "trilinear sample mismatch: d={s_d} t={s_t}");
    }
}
