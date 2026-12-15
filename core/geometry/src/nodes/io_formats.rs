//! Pure-Rust decoders & encoders for binary `.vdb` (sparse voxel bricks)
//! and `.spz` (Gaussian splat cloud with RFC 1952 gzip + RFC 1951 DEFLATE,
//! and NGSP v4 Zstd TOC streams via the `zstd` crate).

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

pub(crate) fn inflate_deflate(data: &[u8]) -> Result<Vec<u8>, String> {
    inflate_deflate_limited(data, None)
}

/// DEFLATE decompression with an optional output-size cap (audit F29):
/// exceeding `max_out` errors instead of expanding unboundedly.
pub(crate) fn inflate_deflate_limited(data: &[u8], max_out: Option<usize>) -> Result<Vec<u8>, String> {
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
                if let Some(max) = max_out {
                    if out.len() + len as usize > max {
                        return Err("[CHECK] DEFLATE output exceeds size limit".into());
                    }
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
                        0..=255 => {
                            if let Some(max) = max_out {
                                if out.len() >= max {
                                    return Err("[CHECK] DEFLATE output exceeds size limit".into());
                                }
                            }
                            out.push(sym as u8)
                        }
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
                            if let Some(max) = max_out {
                                if out.len() + length > max {
                                    return Err("[CHECK] DEFLATE output exceeds size limit".into());
                                }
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

/// Decompresses a ZLIB stream (RFC 1950 2-byte header + RFC 1951 DEFLATE
/// payload) with an output-size cap (audit F29).
pub(crate) fn inflate_zlib_limited(bytes: &[u8], max_out: usize) -> Result<Vec<u8>, String> {
    if bytes.len() < 6 {
        return Err("[CHECK] truncated zlib stream".into());
    }
    let cmf = bytes[0];
    let flg = bytes[1];
    if (cmf & 0x0F) != 8 || (((cmf as u16) << 8) | (flg as u16)) % 31 != 0 {
        return Err("[CHECK] invalid zlib header".into());
    }
    let start = if (flg & 0x20) != 0 { 6 } else { 2 };
    if start >= bytes.len() {
        return Err("[CHECK] zlib preset dict out of bounds".into());
    }
    inflate_deflate_limited(&bytes[start..], Some(max_out))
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

/// Fully decoded Niantic SPZ (§B2: previously only positions were read and
/// every other Gaussian attribute was silently dropped).
///
/// Stream layout after the 16-byte header (Niantic `load-spz.cc`
/// `deserializePackedGaussians`, same order Blender's `spz_read` uses):
/// positions (9 B/pt, i24 fixed point) → alphas (1 B/pt) → colors (3 B/pt,
/// SH-DC) → scales (3 B/pt, log) → rotations (v2: 3 B/pt first-three;
/// v3: 4 B/pt smallest-three) → SH coefficients (`((deg+1)²−1) × 3` B/pt;
/// DC color is already decoded from the colors section, and the stored
/// bytes are exposed both verbatim (`sh_raw`) and dequantized (`sh`,
/// `(byte − 128)/128` per Niantic `unquantizeSH`).
/// Coefficients are kept verbatim in `sh_raw`, while decoded `points`,
/// `rotations`, and `sh` are converted from SPZ's native RUB (Right, Up, Back)
/// frame to Blender's RFU/XYZ (Right, Forward, Up) frame per Blender's
/// `spz_read_common.cc` (`convert_axis_to_blender`).
#[derive(Debug, Clone, PartialEq)]
pub struct SpzGaussians {
    pub points: Vec<PointSample>,
    /// Opacity after sigmoid: `byte / 255` (PLY-style logit is *not* applied).
    pub opacity: Vec<f32>,
    /// Display RGB decoded from the SH-DC color bytes:
    /// `0.5 + SH_C0 · (byte/255 − 0.5) / 0.15`, `SH_C0 = 0.28209479`.
    pub color_dc: Vec<[f32; 3]>,
    /// Linear scales: `exp(byte/16 − 10)` per axis.
    pub scales: Vec<[f32; 3]>,
    /// Unit quaternions (x, y, z, w), decoded per version rotation packing.
    pub rotations: Vec<[f64; 4]>,
    /// Raw SH coefficient bytes (`num_points × ((deg+1)²−1) × 3`, interleaved
    /// R,G,B per coefficient, DC term excluded) — preserved verbatim.
    pub sh_raw: Vec<u8>,
    /// Dequantized SH coefficients, same layout as `sh_raw`:
    /// `(byte − 128) / 128` per Niantic `unquantizeSH` (splat-utils.h).
    pub sh: Vec<f32>,
    pub sh_degree: u8,
    pub antialiased: bool,
}

/// Decodes a Niantic `.spz` Gaussian splat stream (raw or gzipped `NGSP` v2/v3,
/// or an NGSP v4 file with Zstd TOC streams, `spz_read_ngsp.cc`).
/// Header validation mirrors Blender's `spz_header.cc` (`fractional_bits < 24`,
/// `sh_degree ≤ 4`); v1 (half-float positions) is rejected with an explicit
/// error (audit B2).
pub fn parse_spz_gaussians(bytes: &[u8]) -> Result<SpzGaussians, String> {
    let raw = decode_gzip_if_needed(bytes)?;
    if raw.len() < 16 {
        return Err("[CHECK] .spz payload shorter than 16-byte header".into());
    }
    let magic = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    if magic != 0x5053_474E {
        return Err(format!("[CHECK] invalid .spz magic 0x{magic:08x} (expected NGSP)"));
    }
    let version = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
    if version == 1 {
        return Err("[CHECK] unsupported .spz version 1 (half-float positions are not supported; expected NGSP v2/v3)".into());
    }
    if version == 4 {
        // NGSP v4: parse the v4 file (32-byte header + TOC + zstd streams),
        // rebuild the v2/v3-shaped payload (16-byte header + attribute
        // sections), and decode through the v2/v3 path.
        let raw = parse_spz_ngsp_v4_payload(&raw)?;
        return decode_spz_v23_sections(&raw, 4);
    }
    if version < 2 || version > 3 {
        return Err(format!("[CHECK] unsupported .spz version {version} (expected 2..=3)"));
    }
    decode_spz_v23_sections(&raw, version)
}

/// Validates the NGSP v2/v3 header fields and decodes the attribute sections
/// (positions, alphas, colors, scales, rotations, SH) from a payload that
/// starts with the 16-byte header.
fn decode_spz_v23_sections(raw: &[u8], version: u32) -> Result<SpzGaussians, String> {
    if raw.len() < 16 {
        return Err("[CHECK] .spz payload shorter than 16-byte header".into());
    }
    let num_points = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
    let sh_degree = raw[12];
    let fractional_bits = raw[13];
    let flags = raw[14];
    if sh_degree > 4 {
        return Err(format!("[CHECK] unsupported .spz SH degree {sh_degree} (max 4, Blender spz_header.cc)"));
    }
    if fractional_bits >= 24 {
        return Err(format!("[CHECK] unsupported .spz fractional_bits {fractional_bits} (must be < 24, Blender spz_header.cc)"));
    }
    let rot_bytes: usize = if version >= 3 { 4 } else { 3 };
    // SH section excludes the DC term (carried by the colors section):
    // ((deg+1)^2 - 1) coefficients x 3 channels; degree 0 -> no SH bytes.
    let sh_dim: usize = ((sh_degree as usize) + 1).pow(2) - 1;
    let need = 16usize
        .saturating_add(num_points.saturating_mul(9))
        .saturating_add(num_points)
        .saturating_add(num_points.saturating_mul(3))
        .saturating_add(num_points.saturating_mul(3))
        .saturating_add(num_points.saturating_mul(rot_bytes))
        .saturating_add(num_points.saturating_mul(sh_dim).saturating_mul(3));
    if raw.len() < need {
        return Err(format!(
            "[CHECK] truncated .spz payload: expected {need} bytes for {num_points} points \
             (positions+alphas+colors+scales+rotations+SH), got {}",
            raw.len()
        ));
    }
    let scale = 1.0f64 / ((1u64 << fractional_bits) as f64);
    let decode_i24 = |s: &[u8]| -> f64 {
        let mut v = (s[0] as i32) | ((s[1] as i32) << 8) | ((s[2] as i32) << 16);
        if (v & 0x80_0000) != 0 {
            v |= !0xFF_FFFF;
        }
        v as f64 * scale
    };
    let mut cur = 16usize;
    let mut points = Vec::with_capacity(num_points);
    for i in 0..num_points {
        let p = Vec3::new(
            decode_i24(&raw[cur..cur + 3]),
            decode_i24(&raw[cur + 3..cur + 6]),
            decode_i24(&raw[cur + 6..cur + 9]),
        );
        cur += 9;
        if !p.is_finite() {
            return Err(format!("[CHECK] non-finite .spz position at index {i}"));
        }
        points.push(PointSample {
            pos: p,
            normal: Vec3::Z,
            yaw_rad: 0.0,
        });
    }
    let mut opacity = Vec::with_capacity(num_points);
    for _ in 0..num_points {
        opacity.push(raw[cur] as f32 / 255.0);
        cur += 1;
    }
    const SH_C0: f32 = 0.282_094_79;
    let mut color_dc = Vec::with_capacity(num_points);
    for _ in 0..num_points {
        let mut rgb = [0.0f32; 3];
        for c in rgb.iter_mut() {
            let f_dc = (raw[cur] as f32 / 255.0 - 0.5) / 0.15;
            *c = 0.5 + SH_C0 * f_dc;
            cur += 1;
        }
        color_dc.push(rgb);
    }
    let mut scales = Vec::with_capacity(num_points);
    for _ in 0..num_points {
        let mut s = [0.0f32; 3];
        for c in s.iter_mut() {
            *c = (raw[cur] as f32 / 16.0 - 10.0).exp();
            cur += 1;
        }
        scales.push(s);
    }
    let mut rotations = Vec::with_capacity(num_points);
    for _ in 0..num_points {
        let q = if rot_bytes == 3 {
            // v2 first-three: xyz encoded, w recovered non-negative.
            let x = raw[cur] as f64 / 127.5 - 1.0;
            let y = raw[cur + 1] as f64 / 127.5 - 1.0;
            let z = raw[cur + 2] as f64 / 127.5 - 1.0;
            let w = (1.0 - x * x - y * y - z * z).max(0.0).sqrt();
            [x, y, z, w]
        } else {
            // v3 smallest-three: u32 word, largest component omitted.
            let word = u32::from_le_bytes([raw[cur], raw[cur + 1], raw[cur + 2], raw[cur + 3]]);
            let largest = (word >> 30) as usize;
            let kept: Vec<f64> = (0..3)
                .map(|k| {
                    let field = (word >> (10 * (2 - k))) & 0x3FF;
                    let mag = (field & 0x1FF) as f64 / 511.0 * std::f64::consts::FRAC_1_SQRT_2;
                    if field & 0x200 != 0 { -mag } else { mag }
                })
                .collect();
            let mut q = [0.0f64; 4];
            let mut sum_sq = 0.0f64;
            let mut kept_iter = kept.iter();
            for (idx, c) in q.iter_mut().enumerate() {
                if idx == largest {
                    *c = 0.0;
                } else {
                    *c = *kept_iter.next().unwrap();
                    sum_sq += *c * *c;
                }
            }
            q[largest] = (1.0 - sum_sq).max(0.0).sqrt();
            q
        };
        cur += rot_bytes;
        rotations.push(q);
    }
    let sh_len = num_points.saturating_mul(sh_dim).saturating_mul(3);
    let sh_raw = raw[cur..cur + sh_len].to_vec();
    let mut sh: Vec<f32> = sh_raw.iter().map(|&b| (b as f32 - 128.0) / 128.0).collect();
    convert_spz_axis_to_blender(&mut points, &mut rotations, &mut sh, sh_degree, sh_dim);
    Ok(SpzGaussians {
        points,
        opacity,
        color_dc,
        scales,
        rotations,
        sh_raw,
        sh,
        sh_degree,
        antialiased: flags & 0x01 != 0,
    })
}

/// Converts SPZ RUB (Right, Up, Back) positions, rotations, and SH bands 1..=4
/// to Blender's RFU/XYZ (Right, Forward, Up) frame (`spz_read_common.cc`).
fn convert_spz_axis_to_blender(
    points: &mut [PointSample],
    rotations: &mut [[f64; 4]],
    sh: &mut [f32],
    sh_degree: u8,
    sh_dim: usize,
) {
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let deg = (sh_degree as usize).min(4);
    for (i, (pt, rot)) in points.iter_mut().zip(rotations.iter_mut()).enumerate() {
        pt.pos = Vec3::new(pt.pos.x, -pt.pos.z, pt.pos.y);
        // Quaternion [x, y, z, w] multiplied by R_x(+pi/2) = (w=s, x=s, y=0, z=0).
        let [x, y, z, w] = *rot;
        *rot = [s * (x + w), s * (y - z), s * (z + y), s * (w - x)];

        if deg == 0 || sh_dim == 0 {
            continue;
        }
        let base = i * sh_dim * 3;
        for band in 0..deg {
            let offset = band * (band + 2);
            let count = 2 * (band + 1) + 1;
            let slice = &mut sh[base + offset * 3..base + (offset + count) * 3];
            rotate_sh_band_rx_half_pi(band, slice);
        }
    }
}

fn rotate_sh_band_rx_half_pi(band: usize, flat: &mut [f32]) {
    let get = |s: &[f32], idx: usize| -> [f32; 3] { [s[idx * 3], s[idx * 3 + 1], s[idx * 3 + 2]] };
    let set = |s: &mut [f32], idx: usize, v: [f32; 3]| {
        s[idx * 3] = v[0];
        s[idx * 3 + 1] = v[1];
        s[idx * 3 + 2] = v[2];
    };
    let lin = |a: f32, va: [f32; 3], b: f32, vb: [f32; 3]| -> [f32; 3] {
        [a * va[0] + b * vb[0], a * va[1] + b * vb[1], a * va[2] + b * vb[2]]
    };
    let lin3 = |a: f32, va: [f32; 3], b: f32, vb: [f32; 3], c: f32, vc: [f32; 3]| -> [f32; 3] {
        [
            a * va[0] + b * vb[0] + c * vc[0],
            a * va[1] + b * vb[1] + c * vc[1],
            a * va[2] + b * vb[2] + c * vc[2],
        ]
    };
    match band {
        0 => {
            let (s0, s1, s2) = (get(flat, 0), get(flat, 1), get(flat, 2));
            set(flat, 0, s1);
            set(flat, 1, [-s0[0], -s0[1], -s0[2]]);
            set(flat, 2, s2);
        }
        1 => {
            let s: Vec<[f32; 3]> = (0..5).map(|k| get(flat, k)).collect();
            let s3_2 = 3.0f32.sqrt() * 0.5;
            set(flat, 0, s[3]);
            set(flat, 1, [-s[1][0], -s[1][1], -s[1][2]]);
            set(flat, 2, lin(-0.5, s[2], -s3_2, s[4]));
            set(flat, 3, [-s[0][0], -s[0][1], -s[0][2]]);
            set(flat, 4, lin(-s3_2, s[2], 0.5, s[4]));
        }
        2 => {
            let s: Vec<[f32; 3]> = (0..7).map(|k| get(flat, k)).collect();
            let a = (5.0f32 / 8.0).sqrt();
            let b = (3.0f32 / 8.0).sqrt();
            let c = 15.0f32.sqrt() * 0.25;
            set(flat, 0, lin(-a, s[3], b, s[5]));
            set(flat, 1, [-s[1][0], -s[1][1], -s[1][2]]);
            set(flat, 2, lin(-b, s[3], -a, s[5]));
            set(flat, 3, lin(a, s[0], b, s[2]));
            set(flat, 4, lin(-0.25, s[4], -c, s[6]));
            set(flat, 5, lin(-b, s[0], a, s[2]));
            set(flat, 6, lin(-c, s[4], 0.25, s[6]));
        }
        3 => {
            let s: Vec<[f32; 3]> = (0..9).map(|k| get(flat, k)).collect();
            let s2_4 = 2.0f32.sqrt() * 0.25;
            let s5_4 = 5.0f32.sqrt() * 0.25;
            let s7_4 = 7.0f32.sqrt() * 0.25;
            let s14_4 = 14.0f32.sqrt() * 0.25;
            let s35_8 = 35.0f32.sqrt() * 0.125;
            set(flat, 0, lin(-s14_4, s[5], s2_4, s[7]));
            set(flat, 1, lin(-0.75, s[1], s7_4, s[3]));
            set(flat, 2, lin(-s2_4, s[5], -s14_4, s[7]));
            set(flat, 3, lin(s7_4, s[1], 0.75, s[3]));
            set(flat, 4, lin3(3.0 / 8.0, s[4], s5_4, s[6], s35_8, s[8]));
            set(flat, 5, lin(s14_4, s[0], s2_4, s[2]));
            set(flat, 6, lin3(s5_4, s[4], 0.5, s[6], -s7_4, s[8]));
            set(flat, 7, lin(-s2_4, s[0], s14_4, s[2]));
            set(flat, 8, lin3(s35_8, s[4], -s7_4, s[6], 0.125, s[8]));
        }
        _ => {}
    }
}

/// Decompresses a single Zstd frame (RFC 8878) from a byte slice.
fn zstd_decompress_frame(data: &[u8]) -> Result<Vec<u8>, String> {
    zstd::decode_all(data)
        .map_err(|e| format!("[CHECK] zstd decompress failed: {e}"))
}

/// Parses an NGSP v4 file (32-byte header + TOC + zstd-compressed streams,
/// `spz_read_ngsp.cc`) and rebuilds the v2/v3-shaped payload (16-byte
/// header + concatenated attribute sections: positions, alphas, colors,
/// scales, rotations, SH).
fn parse_spz_ngsp_v4_payload(raw: &[u8]) -> Result<Vec<u8>, String> {
    if raw.len() < 32 {
        return Err("[CHECK] truncated .spz NGSP header (need 32 bytes)".into());
    }
    let magic = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    if magic != 0x5053_474E {
        return Err(format!("[CHECK] invalid .spz magic 0x{magic:08x} (expected NGSP)"));
    }
    let version = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
    if version != 4 {
        return Err(format!("[CHECK] unsupported .spz version {version} (expected NGSP v4)"));
    }
    let num_points = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
    let sh_degree = raw[12];
    if sh_degree > 4 {
        return Err(format!("[CHECK] unsupported .spz SH degree {sh_degree} (max 4, Blender spz_header.cc)"));
    }
    let fractional_bits = raw[13];
    if fractional_bits >= 24 {
        return Err(format!("[CHECK] unsupported .spz fractional_bits {fractional_bits} (must be < 24, Blender spz_header.cc)"));
    }
    let num_streams = raw[15];
    if num_streams < 6 {
        return Err("[CHECK] Unexpected number of Zstd streams".into());
    }
    let toc_byte_offset = u32::from_le_bytes([raw[16], raw[17], raw[18], raw[19]]) as usize;
    if toc_byte_offset < 32 {
        return Err("[CHECK] TOC byte offset is less than the size of the header".into());
    }
    let toc_len = num_streams as usize * 16;
    if raw.len() < toc_byte_offset + toc_len {
        return Err("[CHECK] truncated .spz NGSP TOC".into());
    }
    // SH section excludes the DC term (carried by the colors section):
    // ((deg+1)^2 - 1) coefficients x 3 channels.
    let sh_dim: usize = ((sh_degree as usize) + 1).pow(2) - 1;
    // Expected decompressed sizes for the 6 attribute streams
    // (positions, alphas, colors, scales, rotations, SH).
    let expected: [usize; 6] = [
        num_points.saturating_mul(9),
        num_points,
        num_points.saturating_mul(3),
        num_points.saturating_mul(3),
        num_points.saturating_mul(4),
        num_points.saturating_mul(sh_dim).saturating_mul(3),
    ];
    let mut sections: Vec<u8> = Vec::new();
    let mut offset = toc_byte_offset + toc_len;
    for i in 0..6usize {
        let base = toc_byte_offset + i * 16;
        let comp_size = u64::from_le_bytes([
            raw[base], raw[base + 1], raw[base + 2], raw[base + 3], raw[base + 4], raw[base + 5],
            raw[base + 6], raw[base + 7],
        ]) as usize;
        let unc_size = u64::from_le_bytes([
            raw[base + 8], raw[base + 9], raw[base + 10], raw[base + 11], raw[base + 12],
            raw[base + 13], raw[base + 14], raw[base + 15],
        ]) as usize;
        if unc_size != expected[i] {
            return Err(format!(
                "[CHECK] .spz NGSP stream {i} TOC uncompressed size {unc_size} != expected {}",
                expected[i]
            ));
        }
        if offset.checked_add(comp_size).map_or(true, |end| end > raw.len()) {
            return Err(format!("[CHECK] .spz NGSP stream {i} extends past end of file"));
        }
        let data = &raw[offset..offset + comp_size];
        let out = zstd_decompress_frame(data)?;
        if out.len() != expected[i] {
            return Err(format!(
                "[CHECK] .spz NGSP stream {i} decompressed to {} bytes, expected {}",
                out.len(),
                expected[i]
            ));
        }
        sections.extend_from_slice(&out);
        offset += comp_size;
    }
    // Rebuild the v2/v3-shaped payload: 16-byte header (first 16 bytes of
    // the NGSP header) + concatenated attribute sections.
    let mut payload = Vec::with_capacity(16 + sections.len());
    payload.extend_from_slice(&raw[0..16]);
    payload.extend_from_slice(&sections);
    Ok(payload)
}

/// Position-only view kept for existing callers (`GeoValue::Points`).
/// Prefer [`parse_spz_gaussians`] when opacity/color/scale/rotation are needed.
pub fn parse_spz_bytes(bytes: &[u8]) -> Result<Vec<PointSample>, String> {
    Ok(parse_spz_gaussians(bytes)?.points)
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

/// Decodes a sparse-volume stream: the Aetheria custom container
/// (`" VDB\0\0\0\0"` + exact-length brick payload) or a real OpenVDB
/// archive (FloatGrid subset, see `super::openvdb`). The custom container
/// is recognized by magic plus exact total length
/// (`52 + brick_count * brick_stride`); the real OpenVDB magic is the
/// distinct byte order `" BDV\0\0\0\0"` (audit B1 follow-up).
pub fn parse_vdb_bytes(bytes: &[u8]) -> Result<SparseVolumeGrid, String> {
    if is_custom_vdb_container(bytes) {
        return parse_vdb_custom(bytes);
    }
    if bytes.len() >= 12 && &bytes[0..8] == b" BDV\0\0\0\0" {
        return super::openvdb::parse_openvdb_bytes(bytes);
    }
    Err("[CHECK] invalid sparse-volume magic: expected the Aetheria custom \
         container (' VDB\\0\\0\\0\\0') or a supported OpenVDB archive; \
         unsupported or invalid OpenVDB data is not supported by this parser (see audit B1)"
        .into())
}

fn is_custom_vdb_container(bytes: &[u8]) -> bool {
    if bytes.len() < 52 || &bytes[0..8] != b" VDB\0\0\0\0" {
        return false;
    }
    let brick_count = u32::from_le_bytes(bytes[48..52].try_into().unwrap()) as usize;
    let brick_stride = 12 + SparseVolumeGrid::BRICK_CELLS * 4;
    brick_count
        .checked_mul(brick_stride)
        .and_then(|n| n.checked_add(52))
        .is_some_and(|total| total == bytes.len())
}

/// Decodes an Aetheria-custom sparse volume stream (`" VDB\0\0\0\0"`).
fn parse_vdb_custom(bytes: &[u8]) -> Result<SparseVolumeGrid, String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn enc_i24(v: i32) -> [u8; 3] {
        [(v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, ((v >> 16) & 0xFF) as u8]
    }

    fn spz_header(version: u32, n: u32, sh_degree: u8, fractional_bits: u8) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&0x5053_474Eu32.to_le_bytes());
        b.extend_from_slice(&version.to_le_bytes());
        b.extend_from_slice(&n.to_le_bytes());
        b.extend_from_slice(&[sh_degree, fractional_bits, 0, 0]);
        b
    }

    /// RFC 1951 fixed-Huffman literal-only encoder (audit B2: the DEFLATE
    /// decoder previously had tests only for stored blocks).
    fn deflate_fixed_literals(data: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        let mut acc: u32 = 0;
        let mut nbits: u32 = 0;
        let mut push_bits = |acc: &mut u32, nbits: &mut u32, value: u32, count: u32| {
            *acc |= value << *nbits;
            *nbits += count;
            while *nbits >= 8 {
                out.push((*acc & 0xFF) as u8);
                *acc >>= 8;
                *nbits -= 8;
            }
        };
        // BFINAL=1, BTYPE=01 (fixed Huffman), written LSB-first.
        push_bits(&mut acc, &mut nbits, 0b1, 1);
        push_bits(&mut acc, &mut nbits, 0b01, 2);
        let code_for = |sym: u32| -> (u32, u32) {
            match sym {
                0..=143 => (0x30 + sym, 8),
                144..=255 => (0x190 + (sym - 144), 9), // 110010000 + (sym-144)
                256..=279 => (sym - 256, 7),
                _ => (0xC0 + (sym - 280), 8),
            }
        };
        let mut write_code = |acc: &mut u32, nbits: &mut u32, sym: u32| {
            let (code, len) = code_for(sym);
            // Huffman codes are packed MSB-first into the LSB-first stream:
            // bit i of the pushed value must be bit (len-1-i) of the code.
            let mut rev: u32 = 0;
            for i in 0..len {
                rev |= ((code >> (len - 1 - i)) & 1) << i;
            }
            push_bits(acc, nbits, rev, len);
        };
        for &b in data {
            write_code(&mut acc, &mut nbits, b as u32);
        }
        write_code(&mut acc, &mut nbits, 256); // end of block
        if nbits > 0 {
            out.push((acc & 0xFF) as u8);
        }
        out
    }

    fn gzip_wrap(deflate: &[u8]) -> Vec<u8> {
        let mut b = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 3];
        b.extend_from_slice(deflate);
        b.extend_from_slice(&[0u8; 8]); // trailer (decoder ignores CRC/ISIZE)
        b
    }

    /// Builds a synthetic NGSP v4 file (32-byte header + TOC + zstd streams).
    fn build_spz_v4(sections: &[&[u8]], num_points: u32, sh_degree: u8, fractional_bits: u8) -> Vec<u8> {
        let mut streams = Vec::new();
        for s in sections {
            streams.push(zstd::encode_all(*s, 3).unwrap());
        }
        let mut b = Vec::new();
        b.extend_from_slice(&0x5053_474Eu32.to_le_bytes());
        b.extend_from_slice(&4u32.to_le_bytes());
        b.extend_from_slice(&num_points.to_le_bytes());
        b.extend_from_slice(&[sh_degree, fractional_bits, 0, 6]); // num_streams = 6
        b.extend_from_slice(&32u32.to_le_bytes());
        b.extend_from_slice(&[0u8; 12]); // reserved
        for (i, s) in sections.iter().enumerate() {
            b.extend_from_slice(&(streams[i].len() as u64).to_le_bytes());
            b.extend_from_slice(&(s.len() as u64).to_le_bytes());
        }
        for s in streams {
            b.extend_from_slice(&s);
        }
        b
    }

    #[test]
    fn spz_v3_smallest_three_and_full_sections() {
        // v3: quaternion (0,0,0,1) -> largest=w (idx 3), kept xyz = 0.
        let mut raw = spz_header(3, 1, 0, 12);
        raw.extend_from_slice(&enc_i24(4096));
        raw.extend_from_slice(&enc_i24(0));
        raw.extend_from_slice(&enc_i24(0));
        raw.push(128); // alpha -> 128/255
        raw.extend_from_slice(&[0, 128, 255]); // DC colors
        raw.extend_from_slice(&[160, 176, 144]); // log scales 0, +1, -1
        raw.extend_from_slice(&(3u32 << 30).to_le_bytes()); // smallest-three word
        let g = parse_spz_gaussians(&raw).unwrap();
        let s = std::f64::consts::FRAC_1_SQRT_2;
        assert!((g.rotations[0][0] - s).abs() < 1e-12);
        assert!(g.rotations[0][1].abs() < 1e-12);
        assert!(g.rotations[0][2].abs() < 1e-12);
        assert!((g.rotations[0][3] - s).abs() < 1e-12);
        assert!((g.opacity[0] - 128.0 / 255.0).abs() < 1e-6);
        assert!((g.scales[0][1] - std::f32::consts::E).abs() < 1e-5, "scale exp(1): {:?}", g.scales[0]);
        assert!((g.color_dc[0][0] - (0.5 + 0.282_094_79 * (-0.5 / 0.15))).abs() < 1e-5);
        // Positions survive the full-section stride.
        assert!((g.points[0].pos.x - 1.0).abs() < 1e-9);
    }

    #[test]
    fn spz_sh_dequantized_matches_niantic_unquantize() {
        // Degree 1: ((1+1)^2 - 1) * 3 = 9 stored SH bytes for one point.
        let mut raw = spz_header(3, 1, 1, 12);
        raw.extend_from_slice(&enc_i24(0));
        raw.extend_from_slice(&enc_i24(0));
        raw.extend_from_slice(&enc_i24(0));
        raw.push(255); // alpha
        raw.extend_from_slice(&[128, 128, 128]); // DC colors
        raw.extend_from_slice(&[160, 160, 160]); // log scales
        raw.extend_from_slice(&(3u32 << 30).to_le_bytes()); // rotations
        let sh_bytes: [u8; 9] = [0, 128, 255, 64, 192, 127, 129, 1, 254];
        raw.extend_from_slice(&sh_bytes);
        let g = parse_spz_gaussians(&raw).unwrap();
        assert_eq!(g.sh_degree, 1);
        assert_eq!(g.sh_raw, sh_bytes.to_vec());
        // Niantic unquantizeSH: (byte - 128) / 128, then R_x(+pi/2) band-1 rotation:
        // p'[0] = p[1], p'[1] = -p[0], p'[2] = p[2].
        let expected: [f32; 9] = [-0.5, 0.5, -0.0078125, 1.0, -0.0, -0.9921875, 0.0078125, -0.9921875, 0.984375];
        assert_eq!(g.sh.len(), 9);
        for (got, want) in g.sh.iter().zip(expected.iter()) {
            assert!((got - want).abs() < 1e-9, "sh {got} != {want}");
        }
        // Degree 0 carries no SH section at all.
        let mut raw0 = spz_header(3, 1, 0, 12);
        raw0.extend_from_slice(&enc_i24(0));
        raw0.extend_from_slice(&enc_i24(0));
        raw0.extend_from_slice(&enc_i24(0));
        raw0.push(255);
        raw0.extend_from_slice(&[128, 128, 128]);
        raw0.extend_from_slice(&[160, 160, 160]);
        raw0.extend_from_slice(&(3u32 << 30).to_le_bytes());
        let g0 = parse_spz_gaussians(&raw0).unwrap();
        assert!(g0.sh_raw.is_empty() && g0.sh.is_empty());
    }

    #[test]
    fn spz_rejects_bad_v4_headers_and_bad_v2_fields() {
        // Positions-only payload (the old test fixture shape) is now truncated.
        let mut raw = spz_header(2, 1, 0, 12);
        raw.extend_from_slice(&enc_i24(0));
        raw.extend_from_slice(&enc_i24(0));
        raw.extend_from_slice(&enc_i24(0));
        let err = parse_spz_gaussians(&raw).unwrap_err();
        assert!(err.contains("truncated"), "positions-only must be truncated: {err}");
        // v4 NGSP/Zstd: a 16-byte v4 header is truncated (NGSP v4 needs 32).
        let err = parse_spz_gaussians(&spz_header(4, 0, 0, 12)).unwrap_err();
        assert!(err.contains("truncated"), "v4 truncated header error: {err}");
        // Blender header validation: fractional_bits >= 24.
        let err = parse_spz_gaussians(&spz_header(2, 0, 0, 24)).unwrap_err();
        assert!(err.contains("fractional_bits"), "frac bits error: {err}");
        // sh_degree > 4.
        let err = parse_spz_gaussians(&spz_header(2, 0, 5, 12)).unwrap_err();
        assert!(err.contains("SH degree"), "sh degree error: {err}");
    }

    #[test]
    fn spz_v4_ngsp_zstd_streams_parse() {
        // 1 point, degree 0, fractional_bits 12 (same payload as the v3 fixture).
        let mut pos: Vec<u8> = Vec::new();
        pos.extend_from_slice(&enc_i24(4096));
        pos.extend_from_slice(&enc_i24(0));
        pos.extend_from_slice(&enc_i24(0));
        let alpha: [u8; 1] = [128];
        let colors: [u8; 3] = [0, 128, 255];
        let scales: [u8; 3] = [160, 176, 144];
        let rot: [u8; 4] = (3u32 << 30).to_le_bytes();
        let sh: [u8; 0] = [];
        let sections: [&[u8]; 6] = [&pos[..], &alpha[..], &colors[..], &scales[..], &rot[..], &sh[..]];
        let file = build_spz_v4(&sections, 1, 0, 12);
        let g = parse_spz_gaussians(&file).unwrap();
        assert_eq!(g.points.len(), 1);
        assert!((g.points[0].pos.x - 1.0).abs() < 1e-9);
        assert!((g.opacity[0] - 128.0 / 255.0).abs() < 1e-6);
        assert_eq!(g.sh_degree, 0);
        assert!(g.sh_raw.is_empty() && g.sh.is_empty());
    }

    #[test]
    fn spz_v4_rejects_bad_toc_and_truncated_stream() {
        // num_streams < 6 -> explicit error.
        let mut pos: Vec<u8> = Vec::new();
        pos.extend_from_slice(&enc_i24(4096));
        pos.extend_from_slice(&enc_i24(0));
        pos.extend_from_slice(&enc_i24(0));
        let alpha: [u8; 1] = [128];
        let colors: [u8; 3] = [0, 128, 255];
        let scales: [u8; 3] = [160, 176, 144];
        let rot: [u8; 4] = (3u32 << 30).to_le_bytes();
        let sh: [u8; 0] = [];
        let sections: [&[u8]; 6] = [&pos[..], &alpha[..], &colors[..], &scales[..], &rot[..], &sh[..]];
        let mut file = build_spz_v4(&sections, 1, 0, 12);
        file[15] = 5; // num_streams = 5
        let err = parse_spz_gaussians(&file).unwrap_err();
        assert!(err.contains("Unexpected number of Zstd streams"), "num_streams error: {err}");
        // Truncated stream region -> explicit error.
        let file = build_spz_v4(&sections, 1, 0, 12);
        let truncated = &file[..file.len() - 5];
        let err = parse_spz_gaussians(truncated).unwrap_err();
        assert!(err.contains("extends past end of file") || err.contains("truncated"), "trunc err: {err}");
    }

    #[test]
    fn spz_gzip_fixed_huffman_deflate_roundtrip() {
        // Full v2 payload compressed with a real fixed-Huffman DEFLATE block
        // (not a stored block), proving the Huffman decoder path (audit B2).
        let mut raw = spz_header(2, 1, 0, 12);
        raw.extend_from_slice(&enc_i24(4096));
        raw.extend_from_slice(&enc_i24(-2048));
        raw.extend_from_slice(&enc_i24(8192));
        raw.push(255);
        raw.extend_from_slice(&[128, 128, 128]);
        raw.extend_from_slice(&[160, 160, 160]);
        raw.extend_from_slice(&[128, 128, 128]);
        let gz = gzip_wrap(&deflate_fixed_literals(&raw));
        let g = parse_spz_gaussians(&gz).unwrap();
        assert_eq!(g.points.len(), 1);
        // RUB (1.0, -0.5, 2.0) -> Blender RFU (1.0, -2.0, -0.5)
        assert!((g.points[0].pos - Vec3::new(1.0, -2.0, -0.5)).len() < 1e-6);
        assert_eq!(g.opacity, vec![1.0]);
    }
}
