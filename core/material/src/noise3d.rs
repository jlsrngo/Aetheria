//! Deterministic pure-CPU 3D procedural noise primitives (`noise3d.rs`).
//!
//! Coordinates operate in 3D object space by default so surfaces evaluated across
//! UV chart boundaries remain continuous with zero chart seam discontinuities.

#[inline]
pub fn hash3_u32(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    let mut h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add((z as u32).wrapping_mul(2_147_483_647))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^ (h >> 16)
}

#[inline]
fn hash3_f32(x: i32, y: i32, z: i32, seed: u32) -> f32 {
    (hash3_u32(x, y, z, seed) & 0xFFFF) as f32 / 65535.0
}

#[inline]
fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Smooth trilinear 3D value noise in `[0.0, 1.0]`.
pub fn value_noise_3d(x: f32, y: f32, z: f32, seed: u32) -> f32 {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let iz = z.floor() as i32;
    let fx = x - ix as f32;
    let fy = y - iy as f32;
    let fz = z - iz as f32;
    let ux = fade(fx);
    let uy = fade(fy);
    let uz = fade(fz);

    let c000 = hash3_f32(ix, iy, iz, seed);
    let c100 = hash3_f32(ix + 1, iy, iz, seed);
    let c010 = hash3_f32(ix, iy + 1, iz, seed);
    let c110 = hash3_f32(ix + 1, iy + 1, iz, seed);
    let c001 = hash3_f32(ix, iy, iz + 1, seed);
    let c101 = hash3_f32(ix + 1, iy, iz + 1, seed);
    let c011 = hash3_f32(ix, iy + 1, iz + 1, seed);
    let c111 = hash3_f32(ix + 1, iy + 1, iz + 1, seed);

    let x00 = lerp(c000, c100, ux);
    let x10 = lerp(c010, c110, ux);
    let x01 = lerp(c001, c101, ux);
    let x11 = lerp(c011, c111, ux);
    let y0 = lerp(x00, x10, uy);
    let y1 = lerp(x01, x11, uy);
    lerp(y0, y1, uz)
}

#[inline]
fn grad3(hash: u32, dx: f32, dy: f32, dz: f32) -> f32 {
    match hash & 15 {
        0 | 12 => dx + dy,
        1 | 13 => -dx + dy,
        2 => dx - dy,
        3 => -dx - dy,
        4 => dx + dz,
        5 => -dx + dz,
        6 => dx - dz,
        7 => -dx - dz,
        8 => dy + dz,
        9 | 14 => -dy + dz,
        10 => dy - dz,
        11 | 15 => -dy - dz,
        _ => 0.0,
    }
}

/// Smooth 3D gradient (Perlin) noise normalized to `[0.0, 1.0]`.
pub fn perlin_noise_3d(x: f32, y: f32, z: f32, seed: u32) -> f32 {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let iz = z.floor() as i32;
    let fx = x - ix as f32;
    let fy = y - iy as f32;
    let fz = z - iz as f32;
    let ux = fade(fx);
    let uy = fade(fy);
    let uz = fade(fz);

    let g000 = grad3(hash3_u32(ix, iy, iz, seed), fx, fy, fz);
    let g100 = grad3(hash3_u32(ix + 1, iy, iz, seed), fx - 1.0, fy, fz);
    let g010 = grad3(hash3_u32(ix, iy + 1, iz, seed), fx, fy - 1.0, fz);
    let g110 = grad3(hash3_u32(ix + 1, iy + 1, iz, seed), fx - 1.0, fy - 1.0, fz);
    let g001 = grad3(hash3_u32(ix, iy, iz + 1, seed), fx, fy, fz - 1.0);
    let g101 = grad3(hash3_u32(ix + 1, iy, iz + 1, seed), fx - 1.0, fy, fz - 1.0);
    let g011 = grad3(hash3_u32(ix, iy + 1, iz + 1, seed), fx, fy - 1.0, fz - 1.0);
    let g111 = grad3(
        hash3_u32(ix + 1, iy + 1, iz + 1, seed),
        fx - 1.0,
        fy - 1.0,
        fz - 1.0,
    );

    let x00 = lerp(g000, g100, ux);
    let x10 = lerp(g010, g110, ux);
    let x01 = lerp(g001, g101, ux);
    let x11 = lerp(g011, g111, ux);
    let y0 = lerp(x00, x10, uy);
    let y1 = lerp(x01, x11, uy);
    (lerp(y0, y1, uz) * 0.5 + 0.5).clamp(0.0, 1.0)
}

/// 3D Fractal Brownian Motion over `Value` (`kind = 0`), `Perlin` (`kind = 1`), or `Ridged` (`kind = 2`).
pub fn fbm_3d(kind: u8, x: f32, y: f32, z: f32, octaves: u32, seed: u32) -> f32 {
    let mut freq = 1.0f32;
    let mut amp = 0.5f32;
    let mut acc = 0.0f32;
    let mut norm = 0.0f32;
    for o in 0..octaves.clamp(1, 8) {
        let s = seed.wrapping_add(o * 131);
        let sample = match kind {
            0 => value_noise_3d(x * freq, y * freq, z * freq, s),
            2 => {
                let p = perlin_noise_3d(x * freq, y * freq, z * freq, s) * 2.0 - 1.0;
                1.0 - p.abs()
            }
            _ => perlin_noise_3d(x * freq, y * freq, z * freq, s),
        };
        acc += sample * amp;
        norm += amp;
        freq *= 2.03;
        amp *= 0.5;
    }
    if norm > 1e-6 {
        (acc / norm).clamp(0.0, 1.0)
    } else {
        0.5
    }
}

/// Deterministic 3D Worley/Voronoi cellular field returning `(f1, f2_minus_f1, cell_id)` in `[0, ~1]`.
pub fn worley_3d(x: f32, y: f32, z: f32, jitter: f32, seed: u32) -> (f32, f32, f32) {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let iz = z.floor() as i32;
    let jit = jitter.clamp(0.0, 1.0);
    let mut f1 = f32::INFINITY;
    let mut f2 = f32::INFINITY;
    let mut best_id = 0.0f32;

    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let cx = ix + dx;
                let cy = iy + dy;
                let cz = iz + dz;
                let jx = 0.5 + (hash3_f32(cx, cy, cz, seed) - 0.5) * jit;
                let jy = 0.5 + (hash3_f32(cx, cy, cz, seed.wrapping_add(3571)) - 0.5) * jit;
                let jz = 0.5 + (hash3_f32(cx, cy, cz, seed.wrapping_add(7919)) - 0.5) * jit;
                let px = cx as f32 + jx - x;
                let py = cy as f32 + jy - y;
                let pz = cz as f32 + jz - z;
                let d2 = px * px + py * py + pz * pz;
                if d2 < f1 {
                    f2 = f1;
                    f1 = d2;
                    best_id = hash3_f32(cx, cy, cz, seed.wrapping_add(104_729));
                } else if d2 < f2 {
                    f2 = d2;
                }
            }
        }
    }
    let d1 = f1.sqrt();
    let d2 = f2.sqrt();
    (d1, (d2 - d1).max(0.0), best_id)
}
