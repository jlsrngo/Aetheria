//! Sparse Copy-on-Write 64×64 tile image buffer (`u16` per channel) (`tile.rs`).
//!
//! Adapted from TextureCraft `crates/texel/src/{tile.rs, tile_identity.rs}`
//! (Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0).
//! Pure CPU, deterministic, `#![forbid(unsafe_code)]`, Edition 2021 / MSRV 1.82, WASM-safe.

use std::sync::{Arc, Weak};

/// Tile edge size in texels (`64 × 64 = 4096` texels per tile).
pub const TILE: u32 = 64;
/// Number of texels per full `64 × 64` tile.
pub const TILE_AREA: usize = (TILE as usize) * (TILE as usize);

/// Shared immutable `64 × 64` tile backing storage (`comps * TILE_AREA` `u16` values).
pub type TileData = Arc<Vec<u16>>;

const RESIZE_BITS: u32 = 16;
const RESIZE_ONE: u64 = 1u64 << RESIZE_BITS;

/// Weak identity handle tracking whether a [`TileImage`]'s tile table pointer has changed.
#[derive(Debug, Clone)]
pub struct TileIdentity(Weak<Vec<Option<TileData>>>);

/// Converts normalized `[0.0, 1.0]` float into quantized `u16`.
#[inline]
pub fn to_u16(v: f32) -> u16 {
    if !v.is_finite() {
        return 0;
    }
    (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16
}

/// Converts quantized `u16` back to normalized `[0.0, 1.0]` `f32`.
#[inline]
pub fn from_u16(v: u16) -> f32 {
    (v as f32) * (1.0 / 65535.0)
}

/// Encodes signed `[-1.0, 1.0]` float into quantized `u16` (`0.0 -> 32768`).
#[inline]
pub fn to_u16_signed(v: f32) -> u16 {
    if !v.is_finite() {
        return 32768;
    }
    to_u16(v * 0.5 + 0.5)
}

/// Decodes quantized `u16` back to signed `[-1.0, 1.0]` `f32`.
#[inline]
pub fn from_u16_signed(v: u16) -> f32 {
    from_u16(v) * 2.0 - 1.0
}

/// Sparse copy-on-write multi-channel `u16` texture stored in `64 × 64` tiles.
#[derive(Debug, Clone)]
pub struct TileImage {
    width: u32,
    height: u32,
    comps: usize,
    tiles_x: u32,
    tiles_y: u32,
    tiles: Arc<Vec<Option<TileData>>>,
}

impl TileImage {
    /// Creates an empty (all-zero) sparse tile image of `width × height` with `comps` (`1..=4`) channels.
    pub fn new(width: u32, height: u32, comps: usize) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let c = comps.clamp(1, 4);
        let tx = w.div_ceil(TILE);
        let ty = h.div_ceil(TILE);
        let total = (tx as usize) * (ty as usize);
        Self {
            width: w,
            height: h,
            comps: c,
            tiles_x: tx,
            tiles_y: ty,
            tiles: Arc::new(vec![None; total]),
        }
    }

    #[inline]
    pub fn width(&self) -> u32 {
        self.width
    }

    #[inline]
    pub fn height(&self) -> u32 {
        self.height
    }

    #[inline]
    pub fn comps(&self) -> usize {
        self.comps
    }

    #[inline]
    pub fn tiles_x(&self) -> u32 {
        self.tiles_x
    }

    #[inline]
    pub fn tiles_y(&self) -> u32 {
        self.tiles_y
    }

    /// Returns the number of currently allocated non-empty tiles.
    pub fn allocated_tile_count(&self) -> usize {
        self.tiles.iter().filter(|t| t.is_some()).count()
    }

    /// Returns an immutable reference to tile `(tx, ty)` if allocated.
    pub fn tile(&self, tx: u32, ty: u32) -> Option<&TileData> {
        if tx >= self.tiles_x || ty >= self.tiles_y {
            return None;
        }
        let idx = (ty as usize) * (self.tiles_x as usize) + (tx as usize);
        self.tiles[idx].as_ref()
    }

    /// Replaces tile `(tx, ty)` with copy-on-write table semantics and a no-op guard on `None -> None`.
    pub fn set_tile(&mut self, tx: u32, ty: u32, data: Option<TileData>) {
        if tx >= self.tiles_x || ty >= self.tiles_y {
            return;
        }
        let idx = (ty as usize) * (self.tiles_x as usize) + (tx as usize);
        match (&self.tiles[idx], &data) {
            (None, None) => return,
            (Some(a), Some(b)) if Arc::ptr_eq(a, b) => return,
            _ => {}
        }
        if let Some(ref d) = data {
            if d.len() != TILE_AREA * self.comps {
                return;
            }
        }
        let table = Arc::make_mut(&mut self.tiles);
        table[idx] = data;
    }

    /// Drops any allocated tile whose channel values are all zero, avoiding table unsharing if none qualify.
    pub fn prune_empty(&mut self) {
        let mut any_empty = false;
        for slot in self.tiles.iter() {
            if let Some(tile) = slot {
                if tile.iter().all(|&v| v == 0) {
                    any_empty = true;
                    break;
                }
            }
        }
        if !any_empty {
            return;
        }
        let table = Arc::make_mut(&mut self.tiles);
        for slot in table.iter_mut() {
            if let Some(tile) = slot {
                if tile.iter().all(|&v| v == 0) {
                    *slot = None;
                }
            }
        }
    }

    /// Reads normalized `[0.0, 1.0]` values for pixel `(x, y)` into up to 4 components (0 for out-of-bounds/unallocated).
    pub fn get_px(&self, x: u32, y: u32) -> [f32; 4] {
        let mut out = [0.0f32; 4];
        if x >= self.width || y >= self.height {
            return out;
        }
        let tx = x / TILE;
        let ty = y / TILE;
        let Some(tile) = self.tile(tx, ty) else {
            return out;
        };
        let lx = (x % TILE) as usize;
        let ly = (y % TILE) as usize;
        let base = (ly * (TILE as usize) + lx) * self.comps;
        for c in 0..self.comps {
            out[c] = from_u16(tile[base + c]);
        }
        out
    }

    /// Reads raw `u16` channel value at `(x, y, comp)`.
    pub fn get_u16(&self, x: u32, y: u32, comp: usize) -> u16 {
        if x >= self.width || y >= self.height || comp >= self.comps {
            return 0;
        }
        let Some(tile) = self.tile(x / TILE, y / TILE) else {
            return 0;
        };
        let lx = (x % TILE) as usize;
        let ly = (y % TILE) as usize;
        let idx = (ly * (TILE as usize) + lx) * self.comps + comp;
        tile[idx]
    }

    /// Writes normalized `[0.0, 1.0]` components for pixel `(x, y)` using copy-on-write allocation.
    pub fn set_px(&mut self, x: u32, y: u32, val: [f32; 4]) {
        if x >= self.width || y >= self.height {
            return;
        }
        let tx = x / TILE;
        let ty = y / TILE;
        let tidx = (ty as usize) * (self.tiles_x as usize) + (tx as usize);
        let q = [
            to_u16(val[0]),
            to_u16(val[1]),
            to_u16(val[2]),
            to_u16(val[3]),
        ];
        if self.tiles[tidx].is_none() && q[..self.comps].iter().all(|&v| v == 0) {
            return;
        }
        let comps = self.comps;
        let table = Arc::make_mut(&mut self.tiles);
        let tile_arc = table[tidx].get_or_insert_with(|| Arc::new(vec![0u16; TILE_AREA * comps]));
        let tile_vec = Arc::make_mut(tile_arc);
        let lx = (x % TILE) as usize;
        let ly = (y % TILE) as usize;
        let base = (ly * (TILE as usize) + lx) * comps;
        tile_vec[base..base + comps].copy_from_slice(&q[..comps]);
    }

    /// O(1) pointer check determining whether two [`TileImage`]s share the exact same tile table.
    #[inline]
    pub fn same_tiles(&self, other: &TileImage) -> bool {
        Arc::ptr_eq(&self.tiles, &other.tiles)
    }

    /// Returns a weak identity handle for comparing tile table mutations cleanly.
    #[inline]
    pub fn identity(&self) -> TileIdentity {
        TileIdentity(Arc::downgrade(&self.tiles))
    }

    /// Returns `true` if `self` still points to the exact same tile table tracked by `id`.
    #[inline]
    pub fn matches_identity(&self, id: &TileIdentity) -> bool {
        std::ptr::eq(Arc::as_ptr(&self.tiles), id.0.as_ptr())
    }

    /// Returns `(tx, ty)` coordinates of tiles differing between `self` and `other`.
    pub fn changed_tiles(&self, other: Option<&TileImage>) -> Vec<(u32, u32)> {
        let mut out = Vec::new();
        if let Some(o) = other {
            if self.same_tiles(o) && self.width == o.width && self.height == o.height {
                return out;
            }
            for ty in 0..self.tiles_y {
                for tx in 0..self.tiles_x {
                    let a = self.tile(tx, ty);
                    let b = o.tile(tx, ty);
                    let same = match (a, b) {
                        (None, None) => true,
                        (Some(la), Some(rb)) => Arc::ptr_eq(la, rb),
                        _ => false,
                    };
                    if !same {
                        out.push((tx, ty));
                    }
                }
            }
            return out;
        }
        for ty in 0..self.tiles_y {
            for tx in 0..self.tiles_x {
                if self.tile(tx, ty).is_some() {
                    out.push((tx, ty));
                }
            }
        }
        out
    }

    /// Checks whether any allocated texels exist inside pixel box `[x0..x1, y0..y1)`.
    fn has_allocated_texels(&self, x0: u32, x1: u32, y0: u32, y1: u32) -> bool {
        let tx0 = (x0 / TILE).min(self.tiles_x.saturating_sub(1));
        let tx1 = (x1.saturating_sub(1) / TILE).min(self.tiles_x.saturating_sub(1));
        let ty0 = (y0 / TILE).min(self.tiles_y.saturating_sub(1));
        let ty1 = (y1.saturating_sub(1) / TILE).min(self.tiles_y.saturating_sub(1));
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                if self.tile(tx, ty).is_some() {
                    return true;
                }
            }
        }
        false
    }

    /// Computes one sparse bilinearly resampled tile at `(dst_tx, dst_ty)` targeting `(dst_w, dst_h)`
    /// using exact 64-bit integer division + 16-bit fixed-point weights, returning `None` if source footprint is empty.
    pub fn resampled_tile(&self, dst_w: u32, dst_h: u32, dst_tx: u32, dst_ty: u32) -> Option<TileData> {
        let dw = dst_w.max(1);
        let dh = dst_h.max(1);
        let dx0 = dst_tx * TILE;
        let dy0 = dst_ty * TILE;
        if dx0 >= dw || dy0 >= dh {
            return None;
        }
        let dx1 = (dx0 + TILE).min(dw);
        let dy1 = (dy0 + TILE).min(dh);

        let map_coord = |d: u32, d_len: u32, s_len: u32| -> (u32, u32, u64) {
            if s_len <= 1 || d_len <= 1 {
                return (0, 0, 0);
            }
            // Fixed-point position `(d + 0.5) * s_len / d_len - 0.5`
            let num = ((2 * (d as u64) + 1) * (s_len as u64))
                .saturating_sub(d_len as u64)
                * RESIZE_ONE;
            let den = 2 * (d_len as u64);
            let fp = num / den;
            let i0 = (fp >> RESIZE_BITS).min((s_len - 1) as u64) as u32;
            let i1 = (i0 + 1).min(s_len - 1);
            let w = fp & (RESIZE_ONE - 1);
            (i0, i1, w)
        };

        let (sx0, _, _) = map_coord(dx0, dw, self.width);
        let (_, sx1, _) = map_coord(dx1 - 1, dw, self.width);
        let (sy0, _, _) = map_coord(dy0, dh, self.height);
        let (_, sy1, _) = map_coord(dy1 - 1, dh, self.height);
        if !self.has_allocated_texels(sx0, sx1 + 1, sy0, sy1 + 1) {
            return None;
        }

        let mut buf = vec![0u16; TILE_AREA * self.comps];
        let mut any_nonzero = false;
        let x_map: Vec<(u32, u32, u64)> = (dx0..dx1)
            .map(|x| map_coord(x, dw, self.width))
            .collect();

        for dy in dy0..dy1 {
            let ly = (dy - dy0) as usize;
            let (iy0, iy1, wy) = map_coord(dy, dh, self.height);
            let iwy = RESIZE_ONE - wy;
            for (lx, &(ix0, ix1, wx)) in x_map.iter().enumerate() {
                let iwx = RESIZE_ONE - wx;
                let base = (ly * (TILE as usize) + lx) * self.comps;
                for c in 0..self.comps {
                    let s00 = self.get_u16(ix0, iy0, c) as u64;
                    let s10 = self.get_u16(ix1, iy0, c) as u64;
                    let s01 = self.get_u16(ix0, iy1, c) as u64;
                    let s11 = self.get_u16(ix1, iy1, c) as u64;
                    let top = s00 * iwx + s10 * wx;
                    let bot = s01 * iwx + s11 * wx;
                    let val = ((top * iwy + bot * wy + (1u64 << 31)) >> 32) as u16;
                    if val != 0 {
                        any_nonzero = true;
                    }
                    buf[base + c] = val;
                }
            }
        }
        any_nonzero.then(|| Arc::new(buf))
    }

    /// Creates a normalized `TileImage` (`comps = 4`) from a dense RGBA8 byte slice (`w * h * 4`).
    pub fn from_rgba8(width: u32, height: u32, rgba: &[u8]) -> Result<Self, String> {
        let total = (width as usize) * (height as usize) * 4;
        if rgba.len() != total {
            return Err(format!(
                "[PERIKSA] TileImage::from_rgba8: expected {total} bytes, got {}",
                rgba.len()
            ));
        }
        let mut img = Self::new(width, height, 4);
        for y in 0..height {
            for x in 0..width {
                let i = ((y as usize) * (width as usize) + (x as usize)) * 4;
                let px = [
                    rgba[i] as f32 / 255.0,
                    rgba[i + 1] as f32 / 255.0,
                    rgba[i + 2] as f32 / 255.0,
                    rgba[i + 3] as f32 / 255.0,
                ];
                img.set_px(x, y, px);
            }
        }
        Ok(img)
    }

    /// Exports all `width × height` pixels into a dense RGBA8 byte buffer (`4 * width * height`).
    pub fn to_rgba8(&self) -> Vec<u8> {
        let mut out = vec![0u8; (self.width as usize) * (self.height as usize) * 4];
        for y in 0..self.height {
            for x in 0..self.width {
                let p = self.get_px(x, y);
                let i = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
                out[i] = (p[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                out[i + 1] = (p[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                out[i + 2] = (p[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                out[i + 3] = (p[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }
        out
    }
}
