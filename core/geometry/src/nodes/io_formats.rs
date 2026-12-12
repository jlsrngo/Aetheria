//! Pure-Rust decoders & encoders for binary `.vdb` (sparse voxel bricks)
//! and `.spz` (Gaussian splat cloud with RFC 1952 gzip + RFC 1951 DEFLATE decompression).

use super::value::PointSample;
use crate::core::math::Vec3;
use crate::core::model::geometry_set::SparseVolumeGrid;

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_buf: u64,
    bit_count: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bit_buf: 0,
            bit_count: 0,
        }
    }

    fn ensure(&mut self, n: u8) -> Result<(), String> {
        while self.bit_count < n {
            let Some(&b) = self.data.get(self.byte_pos) else {
                return Err("[CHECK] DEFLATE unexpected end of compressed stream".into());
            };
            self.byte_pos += 1;
            self.bit_buf |= (b as u64) << self.bit_count;
            self.bit_count += 8;
        }
        Ok(())
    }

    fn read_bits(&mut self, n: u8) -> Result<u32, String> {
        if n == 0 {
            return Ok(0);
        }
        self.ensure(n)?;
        let val = (self.bit_buf & ((1u64 << n) - 1)) as u32;
        self.bit_buf >>= n;
        self.bit_count -= n;
        Ok(val)
    }

    fn align_byte(&mut self) {
        let drop = self.bit_count & 7;
        self.bit_buf >>= drop;
        self.bit_count -= drop;
    }

    fn read_u16_aligned(&mut self) -> Result<u16, String> {
        self.align_byte();
        let lo = self.read_bits(8)?;
        let hi = self.read_bits(8)?;
        Ok((lo | (hi << 8)) as u16)
    }
}

struct HuffTable {
    max_bits: u8,
    // Sorted by (bit_length, code_reversed? No: store canonical table entries per length).
    counts: Vec<u16>,
    symbols: Vec<u16>,
}

impl HuffTable {
    fn from_lengths(lengths: &[u8]) -> Result<Self, String> {
        let max_bits = *lengths.iter().max().unwrap_or(&0);
        if max_bits > 15 {
            return Err("[CHECK] DEFLATE Huffman code length > 15".into());
        }
        let mut counts = vec![0u16; (max_bits as usize) + 1];
        for &l in lengths {
            if l > 0 {
                counts[l as usize] += 1;
            }
        }
        let mut offsets = vec![0u16; (max_bits as usize) + 1];
        let mut acc = 0u16;
        for b in 1..=(max_bits as usize) {
            offsets[b] = acc;
            acc = acc.saturating_add(counts[b]);
        }
        let mut symbols = vec![0u16; acc as usize];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let pos = offsets[len as usize] as usize;
                offsets[len as usize] += 1;
                symbols[pos] = sym as u16;
            }
        }
        Ok(Self {
            max_bits,
            counts,
            symbols,
        })
    }

    fn decode(&self, r: &mut BitReader<'_>) -> Result<u16, String> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0usize;
        for len in 1..=(self.max_bits as usize) {
            code |= r.read_bits(1)? as i32;
            let count = self.counts[len] as i32;
            if code - count < first {
                return self
                    .symbols
                    .get(index + (code - first) as usize)
                    .copied()
                    .ok_or_else(|| "[CHECK] DEFLATE invalid Huffman symbol".into());
            }
            index += count as usize;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("[CHECK] DEFLATE invalid Huffman code".into())
    }
}

fn fixed_tables() -> Result<(HuffTable, HuffTable), String> {
    let mut ll = vec![0u8; 288];
    for (i, v) in ll.iter_mut().enumerate() {
        *v = match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    let dist = vec![5u8; 32];
    Ok((HuffTable::from_lengths(&ll)?, HuffTable::from_lengths(&dist)?))
}

fn dynamic_tables(r: &mut BitReader<'_>) -> Result<(HuffTable, HuffTable), String> {
    const CL_ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let hlit = r.read_bits(5)? as usize + 257;
    let hdist = r.read_bits(5)? as usize + 1;
    let hclen = r.read_bits(4)? as usize + 4;
    let mut cl_lens = [0u8; 19];
    for i in 0..hclen {
        cl_lens[CL_ORDER[i]] = r.read_bits(3)? as u8;
    }
    let cl_table = HuffTable::from_lengths(&cl_lens)?;
    let total = hlit + hdist;
    let mut lengths = Vec::with_capacity(total);
    while lengths.len() < total {
        let sym = cl_table.decode(r)?;
        match sym {
            0..=15 => lengths.push(sym as u8),
            16 => {
                let prev = *lengths
                    .last()
                    .ok_or_else(|| "[CHECK] DEFLATE repeat with empty history".to_string())?;
                let rep = r.read_bits(2)? as usize + 3;
                lengths.extend(std::iter::repeat_n(prev, rep));
            }
            17 => {
                let rep = r.read_bits(3)? as usize + 3;
                lengths.extend(std::iter::repeat_n(0u8, rep));
            }
            18 => {
                let rep = r.read_bits(7)? as usize + 11;
                lengths.extend(std::iter::repeat_n(0u8, rep));
            }
            _ => return Err("[CHECK] DEFLATE invalid code length symbol".into()),
        }
    }
    if lengths.len() != total {
        return Err("[CHECK] DEFLATE length table overflow".into());
    }
    Ok((
        HuffTable::from_lengths(&lengths[..hlit])?,
        HuffTable::from_lengths(&lengths[hlit..])?,
    ))
}

fn inflate_deflate(data: &[u8]) -> Result<Vec<u8>, String> {
    const LEN_BASE: [usize; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [usize; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];
    let mut r = BitReader::new(data);
    let mut out = Vec::new();
    loop {
        let bfinal = r.read_bits(1)?;
        let btype = r.read_bits(2)?;
        match btype {
            0 => {
                let len = r.read_u16_aligned()?;
                let nlen = r.read_u16_aligned()?;
                if len ^ 0xFFFF != nlen {
                    return Err("[CHECK] DEFLATE stored block length mismatch".into());
                }
                for _ in 0..len {
                    out.push(r.read_bits(8)? as u8);
                }
            }
            1 | 2 => {
                let (ll_tab, d_tab) = if btype == 1 {
                    fixed_tables()?
                } else {
                    dynamic_tables(&mut r)?
                };
                loop {
                    let sym = ll_tab.decode(&mut r)?;
                    match sym {
                        0..=255 => out.push(sym as u8),
                        256 => break,
                        257..=285 => {
                            let idx = (sym - 257) as usize;
                            let length = LEN_BASE[idx] + r.read_bits(LEN_EXTRA[idx])? as usize;
                            let d_sym = d_tab.decode(&mut r)? as usize;
                            if d_sym >= 30 {
                                return Err("[CHECK] DEFLATE invalid distance code".into());
                            }
                            let dist = DIST_BASE[d_sym] + r.read_bits(DIST_EXTRA[d_sym])? as usize;
                            if dist > out.len() {
                                return Err("[CHECK] DEFLATE back-reference out of range".into());
                            }
                            for _ in 0..length {
                                let b = out[out.len() - dist];
                                out.push(b);
                            }
                        }
                        _ => return Err("[CHECK] DEFLATE invalid literal/length symbol".into()),
                    }
                }
            }
            _ => return Err("[CHECK] DEFLATE reserved block type".into()),
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok(out)
}

/// Decompresses RFC 1952 gzip payload if magic `0x1F 0x8B` is present, otherwise clones raw bytes.
pub fn decode_gzip_if_needed(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() < 2 || bytes[0] != 0x1F || bytes[1] != 0x8B {
        return Ok(bytes.to_vec());
    }
    if bytes.len() < 18 || bytes[2] != 8 {
        return Err("[CHECK] invalid gzip header for .spz".into());
    }
    let flg = bytes[3];
    let mut pos = 10usize;
    if flg & 0x04 != 0 {
        if pos + 2 > bytes.len() {
            return Err("[CHECK] truncated gzip FEXTRA".into());
        }
        let xlen = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        pos += 2 + xlen;
    }
    for flag_bit in [0x08u8, 0x10u8] {
        if flg & flag_bit != 0 {
            while pos < bytes.len() && bytes[pos] != 0 {
                pos += 1;
            }
            pos += 1;
        }
    }
    if flg & 0x02 != 0 {
        pos += 2;
    }
    if pos + 8 > bytes.len() {
        return Err("[CHECK] truncated gzip stream".into());
    }
    inflate_deflate(&bytes[pos..bytes.len() - 8])
}

/// Decodes a Niantic `.spz` Gaussian splat stream (raw or gzipped `NGSP` v2/v3) into `PointSample`s.
pub fn parse_spz_bytes(bytes: &[u8]) -> Result<Vec<PointSample>, String> {
    let raw = decode_gzip_if_needed(bytes)?;
    if raw.len() < 16 {
        return Err("[CHECK] .spz payload shorter than 16-byte header".into());
    }
    let magic = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    if magic != 0x5053_474E {
        return Err(format!("[CHECK] invalid .spz magic 0x{magic:08x} (expected NGSP)"));
    }
    let version = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
    if version < 2 || version > 3 {
        return Err(format!("[CHECK] unsupported .spz version {version} (expected 2..=3)"));
    }
    let num_points = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
    let fractional_bits = raw[13];
    let scale = 1.0f64 / ((1u64 << fractional_bits.min(24)) as f64);
    let pos_bytes = num_points.saturating_mul(9);
    if raw.len() < 16 + pos_bytes {
        return Err(format!(
            "[CHECK] truncated .spz positions: expected {} bytes for {num_points} points, got {}",
            16 + pos_bytes,
            raw.len()
        ));
    }
    let decode_i24 = |s: &[u8]| -> f64 {
        let mut v = (s[0] as i32) | ((s[1] as i32) << 8) | ((s[2] as i32) << 16);
        if (v & 0x80_0000) != 0 {
            v |= !0xFF_FFFF;
        }
        v as f64 * scale
    };
    let mut out = Vec::with_capacity(num_points);
    for i in 0..num_points {
        let off = 16 + i * 9;
        let p = Vec3::new(
            decode_i24(&raw[off..off + 3]),
            decode_i24(&raw[off + 3..off + 6]),
            decode_i24(&raw[off + 6..off + 9]),
        );
        if !p.is_finite() {
            return Err(format!("[CHECK] non-finite .spz position at index {i}"));
        }
        out.push(PointSample {
            pos: p,
            normal: Vec3::Z,
            yaw_rad: 0.0,
        });
    }
    Ok(out)
}

/// Encodes a [`SparseVolumeGrid`] in Aetheria's **custom** sparse-volume
/// container (`" VDB\0\0\0\0"`). This is NOT the OpenVDB file format despite
/// the magic resemblance: no OpenVDB header/tree/compression layout is used,
/// and files written by OpenVDB/Blender cannot be read back (audit B1).
pub fn encode_vdb_sparse(grid: &SparseVolumeGrid) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 + grid.bricks.len() * (12 + SparseVolumeGrid::BRICK_CELLS * 4));
    out.extend_from_slice(b" VDB\0\0\0\0");
    out.extend_from_slice(&224u32.to_le_bytes()); // file format version
    out.extend_from_slice(&grid.origin.x.to_le_bytes());
    out.extend_from_slice(&grid.origin.y.to_le_bytes());
    out.extend_from_slice(&grid.origin.z.to_le_bytes());
    out.extend_from_slice(&grid.voxel_size.to_le_bytes());
    out.extend_from_slice(&grid.background.to_le_bytes());
    out.extend_from_slice(&(grid.bricks.len() as u32).to_le_bytes());
    for (&(bx, by, bz), cells) in &grid.bricks {
        out.extend_from_slice(&bx.to_le_bytes());
        out.extend_from_slice(&by.to_le_bytes());
        out.extend_from_slice(&bz.to_le_bytes());
        for &c in cells.iter().take(SparseVolumeGrid::BRICK_CELLS) {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    out
}

/// Decodes an Aetheria-custom sparse volume stream (`" VDB\0\0\0\0"`).
/// Real OpenVDB `.vdb` files (header version + GridDescriptor + tree nodes +
/// Blosc/Zlib payloads) are **not** supported and are rejected here (audit B1):
/// a genuine OpenVDB reader is a separate, large work item.
pub fn parse_vdb_bytes(bytes: &[u8]) -> Result<SparseVolumeGrid, String> {
    if bytes.len() < 48 || &bytes[0..8] != b" VDB\0\0\0\0" {
        return Err(
            "[CHECK] invalid sparse-volume magic: expected the Aetheria custom \
             container (' VDB\\0\\0\\0\\0'); real OpenVDB .vdb files are not supported \
             by this parser (see audit B1)"
                .into(),
        );
    }
    let read_f64 = |off: usize| -> f64 {
        f64::from_le_bytes(bytes[off..off + 8].try_into().unwrap())
    };
    let read_f32 = |off: usize| -> f32 {
        f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
    };
    let read_i32 = |off: usize| -> i32 {
        i32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
    };
    let read_u32 = |off: usize| -> u32 {
        u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
    };
    let origin = Vec3::new(read_f64(12), read_f64(20), read_f64(28));
    let voxel_size = read_f64(36);
    let background = read_f32(44);
    let brick_count = read_u32(48) as usize;
    let mut grid = SparseVolumeGrid::new(origin, voxel_size, background)?;
    let brick_stride = 12 + SparseVolumeGrid::BRICK_CELLS * 4;
    if bytes.len() < 52 + brick_count.saturating_mul(brick_stride) {
        return Err(format!(
            "[CHECK] truncated .vdb brick payload (need {} bytes, got {})",
            52 + brick_count * brick_stride,
            bytes.len()
        ));
    }
    let mut off = 52usize;
    for _ in 0..brick_count {
        let key = (read_i32(off), read_i32(off + 4), read_i32(off + 8));
        off += 12;
        let mut cells = Vec::with_capacity(SparseVolumeGrid::BRICK_CELLS);
        for _ in 0..SparseVolumeGrid::BRICK_CELLS {
            let v = read_f32(off);
            if !v.is_finite() {
                return Err("[CHECK] non-finite voxel value in .vdb brick".into());
            }
            cells.push(v);
            off += 4;
        }
        grid.bricks.insert(key, cells);
    }
    Ok(grid)
}
