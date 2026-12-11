//! Pure-Rust RFC-1951 Deflate compressor (32 KiB LZ77 + dynamic/fixed/stored blocks).
use std::cmp::Reverse;
use std::collections::BinaryHeap;

// ============================================================================
// Pure-Rust RFC-1951 Deflate Compressor (32 KiB LZ77 + Dynamic/Fixed/Stored)
// ============================================================================

const WINDOW: usize = 32_768;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
const HASH_BITS: usize = 15;
const HASH_SIZE: usize = 1 << HASH_BITS;
const MAX_CHAIN: usize = 64;
const BLOCK_MAX_BYTES: usize = 32_768;
const BLOCK_MAX_TOKENS: usize = 16_384;

pub(crate) const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
pub(crate) const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
pub(crate) const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
pub(crate) const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
pub(crate) const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

#[inline]
fn rev_bits(code: u16, bits: u8) -> u16 {
    if bits == 0 {
        0
    } else {
        code.reverse_bits() >> (16 - bits)
    }
}

struct LsbBitWriter {
    buf: Vec<u8>,
    bitbuf: u64,
    bitcnt: u8,
}

impl LsbBitWriter {
    fn new(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
            bitbuf: 0,
            bitcnt: 0,
        }
    }

    #[inline]
    fn write_bits_lsb(&mut self, val: u32, n: u8) {
        if n == 0 {
            return;
        }
        let mask = if n == 32 { u32::MAX } else { (1u32 << n) - 1 };
        self.bitbuf |= ((val & mask) as u64) << self.bitcnt;
        self.bitcnt += n;
        while self.bitcnt >= 8 {
            self.buf.push((self.bitbuf & 0xFF) as u8);
            self.bitbuf >>= 8;
            self.bitcnt -= 8;
        }
    }

    #[inline]
    fn align_byte(&mut self) {
        if self.bitcnt > 0 {
            self.buf.push((self.bitbuf & 0xFF) as u8);
            self.bitbuf = 0;
            self.bitcnt = 0;
        }
    }

    fn write_stored_block(&mut self, chunk: &[u8], is_final: bool) {
        self.write_bits_lsb(u32::from(is_final), 1);
        self.write_bits_lsb(0, 2);
        self.align_byte();
        let len = chunk.len() as u16;
        let nlen = !len;
        self.buf.extend_from_slice(&len.to_le_bytes());
        self.buf.extend_from_slice(&nlen.to_le_bytes());
        self.buf.extend_from_slice(chunk);
    }

    fn finish(mut self) -> Vec<u8> {
        self.align_byte();
        self.buf
    }
}

#[derive(Clone, Copy)]
enum LzToken {
    Literal(u8),
    Match { len: u16, dist: u16 },
}

#[inline]
fn len_to_code(len: u16) -> (usize, u8, u32) {
    let mut i = 0usize;
    while i + 1 < LEN_BASE.len() && LEN_BASE[i + 1] <= len {
        i += 1;
    }
    (257 + i, LEN_EXTRA[i], u32::from(len - LEN_BASE[i]))
}

#[inline]
fn dist_to_code(dist: u16) -> (usize, u8, u32) {
    let mut i = 0usize;
    while i + 1 < DIST_BASE.len() && DIST_BASE[i + 1] <= dist {
        i += 1;
    }
    (i, DIST_EXTRA[i], u32::from(dist - DIST_BASE[i]))
}

#[inline]
fn fixed_lit_code_and_bits(sym: usize) -> (u16, u8) {
    if sym <= 143 {
        (rev_bits((48 + sym) as u16, 8), 8)
    } else if sym <= 255 {
        (rev_bits((400 + (sym - 144)) as u16, 9), 9)
    } else if sym <= 279 {
        (rev_bits((sym - 256) as u16, 7), 7)
    } else {
        (rev_bits((192 + (sym - 280)) as u16, 8), 8)
    }
}

fn build_huffman_lengths(freqs: &[u32], max_bits: usize) -> Vec<u8> {
    let n = freqs.len();
    let mut active_indices: Vec<usize> = (0..n).filter(|&i| freqs[i] > 0).collect();
    if active_indices.is_empty() {
        return vec![0; n];
    }
    if active_indices.len() == 1 {
        let mut lens = vec![0u8; n];
        lens[active_indices[0]] = 1;
        return lens;
    }

    let mut scaled: Vec<u64> = active_indices
        .iter()
        .map(|&i| u64::from(freqs[i]))
        .collect();

    for _iter in 0..64 {
        struct Node {
            sym: Option<usize>,
            left: usize,
            right: usize,
        }
        let mut nodes: Vec<Node> = Vec::with_capacity(scaled.len() * 2);
        let mut heap: BinaryHeap<Reverse<(u64, usize)>> = BinaryHeap::with_capacity(scaled.len());
        for (k, &f) in scaled.iter().enumerate() {
            let idx = nodes.len();
            nodes.push(Node {
                sym: Some(active_indices[k]),
                left: usize::MAX,
                right: usize::MAX,
            });
            heap.push(Reverse((f.max(1), idx)));
        }

        while heap.len() > 1 {
            let Reverse((f1, i1)) = heap.pop().expect("heap has at least 2 nodes");
            let Reverse((f2, i2)) = heap.pop().expect("heap has at least 1 remaining node");
            let idx = nodes.len();
            nodes.push(Node {
                sym: None,
                left: i1,
                right: i2,
            });
            heap.push(Reverse((f1 + f2, idx)));
        }

        let root = heap.pop().expect("heap has root node").0 .1;
        let mut lens = vec![0u8; n];
        let mut stack = vec![(root, 0usize)];
        let mut max_depth = 0usize;
        while let Some((ni, depth)) = stack.pop() {
            let node = &nodes[ni];
            if let Some(sym) = node.sym {
                let d = depth.max(1);
                lens[sym] = d as u8;
                if d > max_depth {
                    max_depth = d;
                }
            } else {
                stack.push((node.left, depth + 1));
                stack.push((node.right, depth + 1));
            }
        }

        if max_depth <= max_bits {
            return lens;
        }
        for f in &mut scaled {
            *f = (*f >> 1).max(1);
        }
    }

    // Fallback flat balanced assignment (never reached for <=286 symbols with max_bits >= 9 or <=19 with max_bits >= 5)
    let mut lens = vec![0u8; n];
    let bits =
        (active_indices.len().next_power_of_two().trailing_zeros() as usize).clamp(1, max_bits);
    for sym in active_indices.drain(..) {
        lens[sym] = bits as u8;
    }
    lens
}

fn assign_canonical_codes(lens: &[u8]) -> Vec<u16> {
    let max_len = *lens.iter().max().unwrap_or(&0) as usize;
    let mut bl_count = vec![0u32; max_len + 1];
    for &l in lens {
        if l > 0 {
            bl_count[l as usize] += 1;
        }
    }
    let mut code = 0u32;
    let mut next_code = vec![0u32; max_len + 1];
    for bits in 1..=max_len {
        code = (code + bl_count[bits - 1]) << 1;
        next_code[bits] = code;
    }
    let mut codes = vec![0u16; lens.len()];
    for (i, &l) in lens.iter().enumerate() {
        if l > 0 {
            let lu = l as usize;
            codes[i] = rev_bits(next_code[lu] as u16, l);
            next_code[lu] += 1;
        }
    }
    codes
}

fn rle_encode_code_lengths(lens: &[u8]) -> Vec<(usize, u8, u32)> {
    let mut out = Vec::with_capacity(lens.len());
    let mut i = 0usize;
    while i < lens.len() {
        let v = lens[i];
        let mut run = 1usize;
        while i + run < lens.len() && lens[i + run] == v {
            run += 1;
        }
        if v == 0 {
            let mut rem = run;
            while rem >= 3 {
                if rem >= 11 {
                    let take = rem.min(138);
                    out.push((18, 7, (take - 11) as u32));
                    rem -= take;
                } else {
                    let take = rem.min(10);
                    out.push((17, 3, (take - 3) as u32));
                    rem -= take;
                }
            }
            for _ in 0..rem {
                out.push((0, 0, 0));
            }
        } else {
            out.push((v as usize, 0, 0));
            let mut rem = run - 1;
            while rem >= 3 {
                let take = rem.min(6);
                out.push((16, 2, (take - 3) as u32));
                rem -= take;
            }
            for _ in 0..rem {
                out.push((v as usize, 0, 0));
            }
        }
        i += run;
    }
    out
}

fn encode_block(w: &mut LsbBitWriter, raw: &[u8], tokens: &[LzToken], is_final: bool) {
    // 1. Stored block bit cost
    let pad_bits = (8 - ((usize::from(w.bitcnt) + 3) % 8)) % 8;
    let stored_bits = 3 + pad_bits + 32 + raw.len() * 8;

    // 2. Fixed Huffman block bit cost
    let mut fixed_bits = 3usize;
    for &tok in tokens {
        match tok {
            LzToken::Literal(b) => {
                fixed_bits += usize::from(fixed_lit_code_and_bits(usize::from(b)).1);
            }
            LzToken::Match { len, dist } => {
                let (lsym, lextra, _) = len_to_code(len);
                let (_, dextra, _) = dist_to_code(dist);
                fixed_bits += usize::from(fixed_lit_code_and_bits(lsym).1)
                    + usize::from(lextra)
                    + 5
                    + usize::from(dextra);
            }
        }
    }
    fixed_bits += usize::from(fixed_lit_code_and_bits(256).1); // EOB

    // 3. Dynamic Huffman block preparation + bit cost
    let mut lit_freq = [0u32; 286];
    let mut dist_freq = [0u32; 30];
    lit_freq[256] = 1; // EOB
    for &tok in tokens {
        match tok {
            LzToken::Literal(b) => lit_freq[usize::from(b)] += 1,
            LzToken::Match { len, dist } => {
                let (lsym, _, _) = len_to_code(len);
                let (dsym, _, _) = dist_to_code(dist);
                lit_freq[lsym] += 1;
                dist_freq[dsym] += 1;
            }
        }
    }

    let lit_lens = build_huffman_lengths(&lit_freq, 15);
    let dist_lens = build_huffman_lengths(&dist_freq, 15);

    let hlit_count = (257..=286)
        .rev()
        .find(|&i| lit_lens[i - 1] > 0)
        .unwrap_or(257);
    let hdist_count = (1..=30).rev().find(|&i| dist_lens[i - 1] > 0).unwrap_or(1);

    let mut combined_lens = Vec::with_capacity(hlit_count + hdist_count);
    combined_lens.extend_from_slice(&lit_lens[..hlit_count]);
    combined_lens.extend_from_slice(&dist_lens[..hdist_count]);
    let rle = rle_encode_code_lengths(&combined_lens);

    let mut cl_freq = [0u32; 19];
    for &(sym, _, _) in &rle {
        cl_freq[sym] += 1;
    }
    let cl_lens = build_huffman_lengths(&cl_freq, 7);
    let mut hclen_count = 19usize;
    while hclen_count > 4 && cl_lens[CL_ORDER[hclen_count - 1]] == 0 {
        hclen_count -= 1;
    }

    let mut dyn_bits = 3 + 5 + 5 + 4 + 3 * hclen_count;
    for &(sym, extra_bits, _) in &rle {
        dyn_bits += usize::from(cl_lens[sym]) + usize::from(extra_bits);
    }
    for (sym, &f) in lit_freq.iter().enumerate() {
        if f > 0 {
            dyn_bits += (f as usize) * usize::from(lit_lens[sym]);
        }
    }
    for (sym, &f) in dist_freq.iter().enumerate() {
        if f > 0 {
            dyn_bits += (f as usize) * usize::from(dist_lens[sym]);
        }
    }
    for &tok in tokens {
        if let LzToken::Match { len, dist } = tok {
            let (_, lextra, _) = len_to_code(len);
            let (_, dextra, _) = dist_to_code(dist);
            dyn_bits += usize::from(lextra) + usize::from(dextra);
        }
    }

    if stored_bits <= fixed_bits && stored_bits <= dyn_bits {
        w.write_stored_block(raw, is_final);
    } else if fixed_bits <= dyn_bits {
        w.write_bits_lsb(u32::from(is_final), 1);
        w.write_bits_lsb(1, 2); // BTYPE = 01 (Fixed)
        for &tok in tokens {
            match tok {
                LzToken::Literal(b) => {
                    let (code, bits) = fixed_lit_code_and_bits(usize::from(b));
                    w.write_bits_lsb(u32::from(code), bits);
                }
                LzToken::Match { len, dist } => {
                    let (lsym, lextra, lval) = len_to_code(len);
                    let (lcode, lbits) = fixed_lit_code_and_bits(lsym);
                    w.write_bits_lsb(u32::from(lcode), lbits);
                    w.write_bits_lsb(lval, lextra);

                    let (dsym, dextra, dval) = dist_to_code(dist);
                    w.write_bits_lsb(u32::from(rev_bits(dsym as u16, 5)), 5);
                    w.write_bits_lsb(dval, dextra);
                }
            }
        }
        let (eob_code, eob_bits) = fixed_lit_code_and_bits(256);
        w.write_bits_lsb(u32::from(eob_code), eob_bits);
    } else {
        let lit_codes = assign_canonical_codes(&lit_lens);
        let dist_codes = assign_canonical_codes(&dist_lens);
        let cl_codes = assign_canonical_codes(&cl_lens);

        w.write_bits_lsb(u32::from(is_final), 1);
        w.write_bits_lsb(2, 2); // BTYPE = 10 (Dynamic)
        w.write_bits_lsb((hlit_count - 257) as u32, 5);
        w.write_bits_lsb((hdist_count - 1) as u32, 5);
        w.write_bits_lsb((hclen_count - 4) as u32, 4);

        for &sym in &CL_ORDER[..hclen_count] {
            w.write_bits_lsb(u32::from(cl_lens[sym]), 3);
        }
        for &(sym, extra_bits, extra_val) in &rle {
            w.write_bits_lsb(u32::from(cl_codes[sym]), cl_lens[sym]);
            w.write_bits_lsb(extra_val, extra_bits);
        }
        for &tok in tokens {
            match tok {
                LzToken::Literal(b) => {
                    let sym = usize::from(b);
                    w.write_bits_lsb(u32::from(lit_codes[sym]), lit_lens[sym]);
                }
                LzToken::Match { len, dist } => {
                    let (lsym, lextra, lval) = len_to_code(len);
                    w.write_bits_lsb(u32::from(lit_codes[lsym]), lit_lens[lsym]);
                    w.write_bits_lsb(lval, lextra);

                    let (dsym, dextra, dval) = dist_to_code(dist);
                    w.write_bits_lsb(u32::from(dist_codes[dsym]), dist_lens[dsym]);
                    w.write_bits_lsb(dval, dextra);
                }
            }
        }
        w.write_bits_lsb(u32::from(lit_codes[256]), lit_lens[256]);
    }
}

#[inline]
fn hash3(data: &[u8], pos: usize) -> usize {
    (((data[pos] as usize) << 10) ^ ((data[pos + 1] as usize) << 5) ^ (data[pos + 2] as usize))
        & (HASH_SIZE - 1)
}

fn find_best_match(
    data: &[u8],
    pos: usize,
    head: &[i32],
    prev: &[i32],
    min_len: usize,
) -> (usize, usize) {
    if pos + MIN_MATCH > data.len() {
        return (0, 0);
    }
    let h = hash3(data, pos);
    let mut cand = head[h];
    let mut best_len = min_len.max(MIN_MATCH - 1);
    let mut best_dist = 0usize;
    let max_possible = (data.len() - pos).min(MAX_MATCH);
    let mut steps = 0usize;

    while cand >= 0 && steps < MAX_CHAIN {
        let cpos = cand as usize;
        let dist = pos - cpos;
        if dist == 0 || dist > WINDOW {
            break;
        }
        if best_len < max_possible
            && data[cpos + best_len] == data[pos + best_len]
            && data[cpos] == data[pos]
            && data[cpos + 1] == data[pos + 1]
            && data[cpos + 2] == data[pos + 2]
        {
            let mut l = 3usize;
            while l < max_possible && data[cpos + l] == data[pos + l] {
                l += 1;
            }
            if l > best_len {
                best_len = l;
                best_dist = dist;
                if best_len == max_possible {
                    break;
                }
            }
        }
        cand = prev[cpos & (WINDOW - 1)];
        steps += 1;
    }

    if best_dist > 0 && best_len >= MIN_MATCH {
        (best_len, best_dist)
    } else {
        (0, 0)
    }
}

/// Pure-Rust raw RFC-1951 Deflate stream compressor (no zlib header/trailer).
pub(crate) fn deflate_rfc1951(data: &[u8]) -> Vec<u8> {
    let mut w = LsbBitWriter::new(data.len() / 2 + 64);
    if data.is_empty() {
        w.write_stored_block(&[], true);
        return w.finish();
    }

    let mut head = vec![-1i32; HASH_SIZE];
    let mut prev = vec![-1i32; WINDOW];
    let insert = |pos: usize, head: &mut [i32], prev: &mut [i32]| {
        if pos + MIN_MATCH <= data.len() {
            let h = hash3(data, pos);
            prev[pos & (WINDOW - 1)] = head[h];
            head[h] = pos as i32;
        }
    };

    let mut block_start = 0usize;
    let mut tokens: Vec<LzToken> = Vec::with_capacity(BLOCK_MAX_TOKENS);
    let mut pos = 0usize;

    while pos < data.len() {
        let (mut mlen, mut mdist) = find_best_match(data, pos, &head, &prev, 0);
        if (MIN_MATCH..64).contains(&mlen) && pos + 1 + MIN_MATCH <= data.len() {
            insert(pos, &mut head, &mut prev);
            let (next_len, next_dist) = find_best_match(data, pos + 1, &head, &prev, mlen + 1);
            if next_len > mlen + 1 {
                tokens.push(LzToken::Literal(data[pos]));
                pos += 1;
                mlen = next_len;
                mdist = next_dist;
            } else {
                // Keep original match at `pos`; `pos` is already inserted.
                tokens.push(LzToken::Match {
                    len: mlen as u16,
                    dist: mdist as u16,
                });
                let ins_end = (pos + mlen).min(pos + 16);
                for ip in (pos + 1)..ins_end {
                    insert(ip, &mut head, &mut prev);
                }
                pos += mlen;
                if pos < data.len()
                    && (pos - block_start >= BLOCK_MAX_BYTES || tokens.len() >= BLOCK_MAX_TOKENS)
                {
                    encode_block(&mut w, &data[block_start..pos], &tokens, false);
                    block_start = pos;
                    tokens.clear();
                }
                continue;
            }
        } else {
            insert(pos, &mut head, &mut prev);
        }

        if mlen >= MIN_MATCH && mdist > 0 {
            tokens.push(LzToken::Match {
                len: mlen as u16,
                dist: mdist as u16,
            });
            let ins_end = (pos + mlen).min(pos + 16);
            for ip in (pos + 1)..ins_end {
                insert(ip, &mut head, &mut prev);
            }
            pos += mlen;
        } else {
            tokens.push(LzToken::Literal(data[pos]));
            pos += 1;
        }

        if pos < data.len()
            && (pos - block_start >= BLOCK_MAX_BYTES || tokens.len() >= BLOCK_MAX_TOKENS)
        {
            encode_block(&mut w, &data[block_start..pos], &tokens, false);
            block_start = pos;
            tokens.clear();
        }
    }

    encode_block(&mut w, &data[block_start..], &tokens, true);
    w.finish()
}
