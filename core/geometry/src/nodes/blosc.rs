//! Pure-Rust decompressor for the Blosc frame format (subset), written for
//! the OpenVDB reader in [`super::openvdb`].
//!
//! OpenVDB writes Blosc frames with the LZ4 block codec and byte shuffle
//! (`openvdb/io/Compression.cc` in the OpenVDB source tree). This decoder
//! supports BLOSCLZ, LZ4, ZLIB, and Zstd block payloads, byte/bitshuffle filters,
//! and memcpy frames. Snappy block payloads are rejected with
//! an explicit error instead of being silently misdecoded.
//!
//! Every size read from the frame header or block table is validated
//! against the input slice length before any allocation based on it, so a
//! malformed frame cannot trigger an unbounded allocation.

/// Maximum split count applied by the C Blosc forward-compatible split mode.
const MAX_SPLITS: usize = 16;
/// Minimum `blocksize / typesize` ratio required for block splitting.
const MIN_BUFFERSIZE: usize = 128;

/// Blake2-style error prefix used by the node IO parsers.
fn err(msg: &str) -> String {
    format!("[CHECK] Blosc: {msg}")
}

/// Decompresses one complete Blosc frame (`src` is exactly one frame, as
/// stored by OpenVDB node buffers) and returns the uncompressed bytes.
pub fn blosc_decompress(src: &[u8]) -> Result<Vec<u8>, String> {
    if src.len() < 16 {
        return Err(err("truncated frame header"));
    }
    let version_format = src[0];
    if version_format != 2 {
        return Err(err(&format!("unsupported frame version {version_format}")));
    }
    let compversion = src[1];
    let flags = src[2];
    let typesize = src[3] as usize;
    let nbytes = i32::from_le_bytes(src[4..8].try_into().unwrap());
    let blocksize = i32::from_le_bytes(src[8..12].try_into().unwrap());
    let cbytes = i32::from_le_bytes(src[12..16].try_into().unwrap());
    if flags & 0x08 != 0 {
        return Err(err("reserved flag bit set"));
    }
    if typesize == 0 || typesize > 255 {
        return Err(err(&format!("invalid typesize {typesize}")));
    }
    if nbytes < 0 || blocksize <= 0 || cbytes < 16 {
        return Err(err("invalid header sizes"));
    }
    let nbytes = nbytes as usize;
    let blocksize = blocksize as usize;
    let cbytes = cbytes as usize;
    if cbytes > src.len() {
        return Err(err("frame larger than input"));
    }
    let frame = &src[..cbytes];
    if nbytes == 0 {
        return Ok(Vec::new());
    }
    if nbytes > src.len().saturating_mul(4096).max(64 * 1024 * 1024) {
        return Err(err("uncompressed size exceeds safe expansion bound"));
    }
    // Copied (uncompressed) frame: payload follows the 16-byte header.
    if flags & 0x02 != 0 {
        if cbytes != 16 + nbytes {
            return Err(err("memcpy frame size mismatch"));
        }
        return Ok(frame[16..].to_vec());
    }
    let compformat = (flags >> 5) & 0x07;
    match compformat {
        0 | 1 | 3 | 4 => {
            if compversion != 1 {
                return Err(err(&format!("unsupported codec format version {compversion}")));
            }
        }
        2 => return Err(err("Snappy block payloads are not supported")),
        other => return Err(err(&format!("unknown codec format {other}"))),
    }
    if blocksize > nbytes {
        return Err(err("blocksize exceeds uncompressed size"));
    }
    let nblocks = nbytes.div_ceil(blocksize);
    let bstarts_end = 16 + 4 * nblocks;
    if bstarts_end > cbytes {
        return Err(err("block table exceeds frame"));
    }
    let dont_split = flags & 0x10 != 0;
    let mut out = Vec::with_capacity(nbytes);
    for j in 0..nblocks {
        let bstart = i32::from_le_bytes(
            frame[16 + 4 * j..20 + 4 * j].try_into().unwrap(),
        );
        if bstart < 0 || (bstart as usize) < bstarts_end || (bstart as usize) >= cbytes {
            return Err(err("block start offset out of range"));
        }
        let leftover = j + 1 == nblocks && nbytes % blocksize != 0;
        let bsize = if leftover { nbytes - j * blocksize } else { blocksize };
        let block = decompress_block(frame, bstart as usize, bsize, typesize, dont_split, compformat, flags)?;
        out.extend_from_slice(&block);
    }
    if out.len() != nbytes {
        return Err(err("decompressed size mismatch"));
    }
    Ok(out)
}

/// Decompresses and unshuffles one block starting at `src_offset`.
fn decompress_block(
    frame: &[u8],
    src_offset: usize,
    bsize: usize,
    typesize: usize,
    dont_split: bool,
    compformat: u8,
    flags: u8,
) -> Result<Vec<u8>, String> {
    let nsplits = if !dont_split
        && typesize <= MAX_SPLITS
        && bsize / typesize >= MIN_BUFFERSIZE
    {
        typesize
    } else {
        1
    };
    if bsize % nsplits != 0 {
        return Err(err("split size does not divide block"));
    }
    let neblock = bsize / nsplits;
    let mut tmp: Vec<u8> = Vec::with_capacity(bsize);
    let mut off = src_offset;
    for _ in 0..nsplits {
        if off + 4 > frame.len() {
            return Err(err("truncated split header"));
        }
        let cbytes = i32::from_le_bytes(frame[off..off + 4].try_into().unwrap());
        off += 4;
        if cbytes < 0 || off + cbytes as usize > frame.len() {
            return Err(err("split size out of range"));
        }
        let data = &frame[off..off + cbytes as usize];
        if cbytes as usize == neblock {
            tmp.extend_from_slice(data);
        } else {
            let decoded = decode_split(compformat, data, neblock)?;
            tmp.extend_from_slice(&decoded);
        }
        off += cbytes as usize;
    }
    if tmp.len() != bsize {
        return Err(err("block size mismatch"));
    }
    if flags & 0x01 != 0 && typesize > 1 {
        unshuffle_bytes(&mut tmp, typesize, bsize);
        Ok(tmp)
    } else if flags & 0x04 != 0 && bsize >= typesize {
        Ok(bitunshuffle(&tmp, typesize, bsize))
    } else {
        Ok(tmp)
    }
}

fn decode_split(compformat: u8, data: &[u8], expected: usize) -> Result<Vec<u8>, String> {
    match compformat {
        0 => blosclz_block_decompress(data, expected),
        1 => lz4_block_decompress(data, expected),
        3 => {
            // ZLIB block payload: 2-byte zlib header + DEFLATE + Adler-32.
            // The in-house inflate stops at the final DEFLATE block, so the
            // trailing checksum bytes are ignored.
            if data.len() < 2 {
                return Err(err("truncated zlib block"));
            }
            // Audit REG-N6: cap expansion at the declared block size.
            let out = super::io_formats::inflate_deflate_limited(&data[2..], Some(expected))
                .map_err(|e| err(&format!("zlib block decode failed: {e}")))?;
            if out.len() != expected {
                return Err(err("zlib block size mismatch"));
            }
            Ok(out)
        }
        4 => {
            let out = zstd::decode_all(data)
                .map_err(|e| err(&format!("zstd block decode failed: {e}")))?;
            if out.len() != expected {
                return Err(err("zstd block size mismatch"));
            }
            Ok(out)
        }
        _ => Err(err(&format!("unsupported codec format {compformat}"))),
    }
}

/// Strict BloscLZ (FastLZ-derived) block decoder: output length must match `expected` exactly.
fn blosclz_block_decompress(src: &[u8], expected: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(expected);
    let mut ip = 0usize;
    while ip < src.len() {
        let ctrl = src[ip];
        ip += 1;
        if ctrl < 32 {
            let run = (ctrl as usize) + 1;
            if ip + run > src.len() || out.len() + run > expected {
                return Err(err("blosclz literal overrun"));
            }
            out.extend_from_slice(&src[ip..ip + run]);
            ip += run;
        } else {
            let code = (ctrl >> 5) as usize;
            let mut len = code + 2;
            if code == 7 {
                if ip >= src.len() {
                    return Err(err("blosclz truncated match length"));
                }
                len += src[ip] as usize;
                ip += 1;
            }
            if ip >= src.len() {
                return Err(err("blosclz truncated match offset"));
            }
            let ofs = (((ctrl & 0x1f) as usize) << 8) + 1 + (src[ip] as usize);
            ip += 1;
            if ofs > out.len() || out.len() + len > expected {
                return Err(err("blosclz match out of bounds"));
            }
            for _ in 0..len {
                let b = out[out.len() - ofs];
                out.push(b);
            }
        }
    }
    if out.len() != expected {
        return Err(err("blosclz decoded length mismatch"));
    }
    Ok(out)
}

/// Strict LZ4 block decoder: output length must match `expected` exactly.
pub(crate) fn lz4_block_decompress(src: &[u8], expected: usize) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::with_capacity(expected);
    let mut pos = 0usize;
    while pos < src.len() {
        let token = src[pos];
        pos += 1;
        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            loop {
                let b = *src
                    .get(pos)
                    .ok_or_else(|| err("lz4 truncated literal length"))?;
                pos += 1;
                lit_len = lit_len
                    .checked_add(b as usize)
                    .ok_or_else(|| err("lz4 literal length overflow"))?;
                if b != 255 {
                    break;
                }
            }
        }
        if lit_len > expected - out.len() || pos + lit_len > src.len() {
            return Err(err("lz4 literal run out of bounds"));
        }
        out.extend_from_slice(&src[pos..pos + lit_len]);
        pos += lit_len;
        if pos == src.len() {
            break;
        }
        if pos + 2 > src.len() {
            return Err(err("lz4 truncated match offset"));
        }
        let offset = u16::from_le_bytes([src[pos], src[pos + 1]]) as usize;
        pos += 2;
        if offset == 0 || offset > out.len() {
            return Err(err("lz4 match offset out of range"));
        }
        let mut match_len = (token & 0x0F) as usize;
        if match_len == 15 {
            loop {
                let b = *src
                    .get(pos)
                    .ok_or_else(|| err("lz4 truncated match length"))?;
                pos += 1;
                match_len = match_len
                    .checked_add(b as usize)
                    .ok_or_else(|| err("lz4 match length overflow"))?;
                if b != 255 {
                    break;
                }
            }
        }
        match_len += 4;
        if match_len > expected - out.len() {
            return Err(err("lz4 match run out of bounds"));
        }
        let start = out.len() - offset;
        for k in 0..match_len {
            let b = out[start + k];
            out.push(b);
        }
    }
    if out.len() != expected {
        return Err(err("lz4 output size mismatch"));
    }
    Ok(out)
}

/// Inverse of Blosc byte shuffle: `dest[i*typesize+j] = src[j*nelem+i]`
/// for the `floor(blocksize/typesize)` whole elements; any trailing
/// partial-element bytes are copied unchanged (C reference semantics —
/// OpenVDB writes half-float payloads with typesize 4, so an odd element
/// count leaves a 2-byte remainder).
fn unshuffle_bytes(tmp: &mut [u8], typesize: usize, blocksize: usize) {
    if typesize == 0 || tmp.len() != blocksize {
        return;
    }
    let nelem = blocksize / typesize;
    if nelem == 0 {
        return;
    }
    let orig = tmp.to_vec();
    for i in 0..nelem {
        for j in 0..typesize {
            tmp[i * typesize + j] = orig[j * nelem + i];
        }
    }
}

/// 8x8 bit-matrix transpose (Hacker's Delight step sequence, as used by
/// the C Blosc bitshuffle implementation for little-endian data).
fn trans_bit_8x8(mut x: u64) -> u64 {
    let mut t = (x ^ (x >> 7)) & 0x00AA_00AA_00AA_00AA;
    x = x ^ t ^ (t << 7);
    t = (x ^ (x >> 14)) & 0x0000_CCCC_0000_CCCC;
    x = x ^ t ^ (t << 14);
    t = (x ^ (x >> 28)) & 0x0000_0000_F0F0_F0F0;
    x = x ^ t ^ (t << 28);
    x
}

/// Inverse of Blosc bitshuffle. Mirrors the scalar steps of the C
/// reference (`bshuf_trans_byte_bitrow_scal` followed by
/// `bshuf_shuffle_bit_eightelem_scal`): when the element count is not a
/// multiple of 8 the C implementation copies the block unchanged.
fn bitunshuffle(src: &[u8], typesize: usize, blocksize: usize) -> Vec<u8> {
    let nelem = blocksize / typesize;
    if nelem % 8 != 0 {
        return src.to_vec();
    }
    let elem = typesize;
    let nbyte_row = nelem / 8;
    // Step 1: transpose shuffled byte rows back into element groups.
    let mut tmp = vec![0u8; blocksize];
    for jj in 0..elem {
        for ii in 0..nbyte_row {
            for kk in 0..8 {
                tmp[ii * 8 * elem + jj * 8 + kk] = src[(jj * 8 + kk) * nbyte_row + ii];
            }
        }
    }
    // Step 2: transpose bits inside each group of eight elements.
    let mut out = vec![0u8; blocksize];
    let mut jj = 0usize;
    while jj < 8 * elem {
        let mut base = 0usize;
        while base + 8 * elem <= blocksize {
            let mut x = u64::from_le_bytes(tmp[base + jj..base + jj + 8].try_into().unwrap());
            x = trans_bit_8x8(x);
            for kk in 0..8 {
                out[base + jj / 8 + kk * elem] = (x >> (8 * kk)) as u8;
            }
            base += 8 * elem;
        }
        jj += 8;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(flags: u8, typesize: u8, nbytes: usize, blocksize: usize, cbytes: usize) -> Vec<u8> {
        let mut v = vec![2u8, 1u8, flags, typesize];
        v.extend_from_slice(&(nbytes as i32).to_le_bytes());
        v.extend_from_slice(&(blocksize as i32).to_le_bytes());
        v.extend_from_slice(&(cbytes as i32).to_le_bytes());
        v
    }

    /// Single-block frame: header + one bstart + i32 split size + payload.
    fn single_block_frame(payload: &[u8], typesize: u8, flags: u8, nbytes: usize) -> Vec<u8> {
        let cbytes = 16 + 4 + 4 + payload.len();
        let mut v = header(flags, typesize, nbytes, nbytes.max(1), cbytes);
        v.extend_from_slice(&20i32.to_le_bytes()); // bstart[0]
        v.extend_from_slice(&(payload.len() as i32).to_le_bytes());
        v.extend_from_slice(payload);
        v
    }

    const LZ4: u8 = 1 << 5;
    const DONT_SPLIT: u8 = 1 << 4;

    fn lz4_literals_only(data: &[u8]) -> Vec<u8> {
        // Single sequence: every non-final LZ4 sequence must carry a match,
        // so a literals-only payload is one sequence with extended length.
        let mut out = Vec::new();
        if data.len() < 15 {
            out.push((data.len() as u8) << 4);
        } else {
            out.push(0xF0);
            let mut rest = data.len() - 15;
            while rest >= 255 {
                out.push(255);
                rest -= 255;
            }
            out.push(rest as u8);
        }
        out.extend_from_slice(data);
        out
    }

    #[test]
    fn blosc_memcpy_frame_roundtrip() {
        let data: Vec<u8> = (0..300u32).map(|i| (i * 37 % 251) as u8).collect();
        let frame = single_block_frame(&data, 1, 0x02, data.len());
        // MEMCPYED frames have no bstarts table: rebuild manually.
        let mut f = header(0x02, 1, data.len(), data.len(), 16 + data.len());
        f.extend_from_slice(&data);
        assert_eq!(blosc_decompress(&f).unwrap(), data);
        let _ = frame;
    }

    #[test]
    fn blosc_lz4_literal_frame_roundtrip() {
        let data: Vec<u8> = (0..300u32).map(|i| (i * 37 % 251) as u8).collect();
        let payload = lz4_literals_only(&data);
        let frame = single_block_frame(&payload, 1, LZ4 | DONT_SPLIT, data.len());
        assert_eq!(blosc_decompress(&frame).unwrap(), data);
    }

    #[test]
    fn blosc_lz4_match_frame_roundtrip() {
        // token 0x44: 4 literals "abcd", match len 4+4=8 at offset 4,
        // then a final 3-literal sequence "XYZ".
        let payload: Vec<u8> = vec![0x44, b'a', b'b', b'c', b'd', 4, 0, 0x30, b'X', b'Y', b'Z'];
        let frame = single_block_frame(&payload, 1, LZ4 | DONT_SPLIT, 15);
        assert_eq!(blosc_decompress(&frame).unwrap(), b"abcdabcdabcdXYZ".to_vec());
    }

    #[test]
    fn blosc_byte_shuffle_roundtrip() {
        // 8 elements of 4 bytes, all bytes distinct.
        let orig: Vec<u8> = (0..32u8).collect();
        let mut shuffled = vec![0u8; 32];
        for i in 0..8 {
            for j in 0..4 {
                shuffled[j * 8 + i] = orig[i * 4 + j];
            }
        }
        let frame = single_block_frame(&shuffled, 4, LZ4 | DONT_SPLIT | 0x01, orig.len());
        assert_eq!(blosc_decompress(&frame).unwrap(), orig);
    }

    /// Bitshuffle encoder mirroring the C reference steps
    /// (`trans_byte_elem` + `trans_bit_byte` + `trans_bitrow_eight`).
    fn bitshuffle_encode(src: &[u8], elem: usize) -> Vec<u8> {
        let n = src.len() / elem;
        assert_eq!(n % 8, 0);
        let mut tmp = vec![0u8; src.len()];
        for ii in (0..n).step_by(8) {
            for jj in 0..elem {
                for kk in 0..8 {
                    tmp[jj * n + ii + kk] = src[(ii + kk) * elem + jj];
                }
            }
        }
        let nbyte_row = src.len() / 8;
        let mut tmp2 = vec![0u8; src.len()];
        for idx in 0..nbyte_row {
            let mut x = u64::from_le_bytes(tmp[idx * 8..idx * 8 + 8].try_into().unwrap());
            x = trans_bit_8x8(x);
            for kk in 0..8 {
                tmp2[kk * nbyte_row + idx] = (x >> (8 * kk)) as u8;
            }
        }
        let esize = n / 8;
        let mut out = vec![0u8; src.len()];
        for ii in 0..8 {
            for jj in 0..elem {
                let dst = (jj * 8 + ii) * esize;
                let s = (ii * elem + jj) * esize;
                out[dst..dst + esize].copy_from_slice(&tmp2[s..s + esize]);
            }
        }
        out
    }

    #[test]
    fn blosc_bitshuffle_roundtrip() {
        let orig: Vec<u8> = (0..64u32).map(|i| (i * 91 % 256) as u8).collect();
        let shuffled = bitshuffle_encode(&orig, 4);
        assert_ne!(shuffled, orig);
        let frame = single_block_frame(&shuffled, 4, LZ4 | DONT_SPLIT | 0x04, orig.len());
        assert_eq!(blosc_decompress(&frame).unwrap(), orig);
    }

    #[test]
    fn blosc_zstd_roundtrip() {
        let orig: Vec<u8> = (0..256u32).map(|i| ((i / 4) % 16) as u8).collect();
        let compressed = zstd::encode_all(orig.as_slice(), 1).expect("zstd encode");
        assert!(compressed.len() < orig.len());
        let frame = single_block_frame(&compressed, 4, (4 << 5) | DONT_SPLIT, orig.len());
        assert_eq!(blosc_decompress(&frame).unwrap(), orig);
    }

    #[test]
    fn blosc_rejects_unsupported_and_corrupt() {
        // Snappy payload (compformat 2) must be rejected explicitly.
        let frame = single_block_frame(&[1, 2, 3, 4], 1, (2 << 5) | DONT_SPLIT, 4);
        let err = blosc_decompress(&frame).unwrap_err();
        assert!(err.contains("not supported"), "{err}");
        // Truncated header.
        assert!(blosc_decompress(&[2, 1, 0]).is_err());
        // LZ4 match offset beyond produced output.
        let payload: Vec<u8> = vec![0x10, b'a', 5, 0];
        let frame = single_block_frame(&payload, 1, LZ4 | DONT_SPLIT, 8);
        assert!(blosc_decompress(&frame).is_err());
        // Header claiming a large uncompressed size over a tiny frame.
        let frame = single_block_frame(&[0x40, b'a', b'b', b'c', b'd'], 1, LZ4 | DONT_SPLIT, 1 << 20);
        assert!(blosc_decompress(&frame).is_err());
    }
}
