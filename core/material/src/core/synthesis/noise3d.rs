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
pub fn hash3_f32(x: i32, y: i32, z: i32, seed: u32) -> f32 {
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

/// 3D Fractal Brownian Motion over:
/// - `0`: Value
/// - `1`: Perlin
/// - `2`: Ridged
/// - `3`: Multifractal (multiplicative Perlin cascade)
/// - `4`: HeteroTerrain (slope-modulated fractal height)
pub fn fbm_3d(kind: u8, x: f32, y: f32, z: f32, octaves: u32, seed: u32) -> f32 {
    if kind == 3 {
        let mut freq = 1.0f32;
        let mut amp = 0.75f32;
        let mut acc = 1.0f32;
        for o in 0..octaves.clamp(1, 8) {
            let s = seed.wrapping_add(o * 131);
            let n = perlin_noise_3d(x * freq, y * freq, z * freq, s) * 2.0 - 1.0;
            acc *= (1.0 + n * amp).clamp(0.15, 2.0);
            freq *= 2.1;
            amp *= 0.5;
        }
        return (acc * 0.5).clamp(0.0, 1.0);
    }
    if kind == 4 {
        let mut freq = 1.0f32;
        let mut amp = 0.5f32;
        let mut acc = (perlin_noise_3d(x, y, z, seed) + 0.15).clamp(0.0, 1.2);
        let mut norm = 1.0f32;
        for o in 1..octaves.clamp(1, 8) {
            let s = seed.wrapping_add(o * 131);
            freq *= 2.05;
            let n = perlin_noise_3d(x * freq, y * freq, z * freq, s);
            let inc = n * amp * acc.clamp(0.0, 1.0);
            acc += inc;
            norm += amp;
            amp *= 0.5;
        }
        return (acc / norm.max(1e-5)).clamp(0.0, 1.0);
    }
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

/// Blender Cycles `lookup3` `hash_uint3` finalizer used by `ShaderNodeTexNoise`.
fn hash_uint3_lookup3(kx: i32, ky: i32, kz: i32) -> u32 {
    let mut a = 0xdead_beefu32.wrapping_add(12 + 13).wrapping_add(kx as u32);
    let mut b = 0xdead_beefu32.wrapping_add(12 + 13).wrapping_add(ky as u32);
    let mut c = 0xdead_beefu32.wrapping_add(12 + 13).wrapping_add(kz as u32);
    c ^= b;
    c = c.wrapping_sub(b.rotate_left(14));
    a ^= c;
    a = a.wrapping_sub(c.rotate_left(11));
    b ^= a;
    b = b.wrapping_sub(a.rotate_left(25));
    c ^= b;
    c = c.wrapping_sub(b.rotate_left(16));
    a ^= c;
    a = a.wrapping_sub(c.rotate_left(4));
    b ^= a;
    b = b.wrapping_sub(a.rotate_left(14));
    c ^= b;
    c = c.wrapping_sub(b.rotate_left(24));
    c
}

#[inline]
fn blender_grad3(hash: u32, x: f32, y: f32, z: f32) -> f32 {
    let h = hash & 15;
    let u = if h < 8 { x } else { y };
    let vt = if h == 12 || h == 14 { x } else { z };
    let v = if h < 4 { y } else { vt };
    (if (h & 1) != 0 { -u } else { u }) + (if (h & 2) != 0 { -v } else { v })
}

#[inline]
fn blender_fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn blender_snoise_3d(x: f32, y: f32, z: f32) -> f32 {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let iz = z.floor() as i32;
    let fx = x - ix as f32;
    let fy = y - iy as f32;
    let fz = z - iz as f32;
    let u = blender_fade(fx);
    let v = blender_fade(fy);
    let w = blender_fade(fz);
    let lerp = |a: f32, b: f32, t: f32| a + t * (b - a);
    let n000 = blender_grad3(hash_uint3_lookup3(ix, iy, iz), fx, fy, fz);
    let n100 = blender_grad3(hash_uint3_lookup3(ix + 1, iy, iz), fx - 1.0, fy, fz);
    let n010 = blender_grad3(hash_uint3_lookup3(ix, iy + 1, iz), fx, fy - 1.0, fz);
    let n110 = blender_grad3(hash_uint3_lookup3(ix + 1, iy + 1, iz), fx - 1.0, fy - 1.0, fz);
    let n001 = blender_grad3(hash_uint3_lookup3(ix, iy, iz + 1), fx, fy, fz - 1.0);
    let n101 = blender_grad3(hash_uint3_lookup3(ix + 1, iy, iz + 1), fx - 1.0, fy, fz - 1.0);
    let n011 = blender_grad3(hash_uint3_lookup3(ix, iy + 1, iz + 1), fx, fy - 1.0, fz - 1.0);
    let n111 = blender_grad3(hash_uint3_lookup3(ix + 1, iy + 1, iz + 1), fx - 1.0, fy - 1.0, fz - 1.0);
    let nx00 = lerp(n000, n100, u);
    let nx10 = lerp(n010, n110, u);
    let nx01 = lerp(n001, n101, u);
    let nx11 = lerp(n011, n111, u);
    let nxy0 = lerp(nx00, nx10, v);
    let nxy1 = lerp(nx01, nx11, v);
    0.5 * (0.9820 * lerp(nxy0, nxy1, w)) + 0.5
}

/// Blender 5.3.1 Cycles `ShaderNodeTexNoise` 3D fBM (`normalize = true`).
pub fn blender_noise_fbm_3d(x: f32, y: f32, z: f32, detail: f32, roughness: f32, lacunarity: f32) -> f32 {
    let mut fscale = 1.0f32;
    let mut amp = 1.0f32;
    let mut maxamp = 0.0f32;
    let mut total = 0.0f32;
    let octaves = detail.max(0.0) as u32;
    for _ in 0..=octaves {
        total += blender_snoise_3d(x * fscale, y * fscale, z * fscale) * amp;
        maxamp += amp;
        amp *= roughness;
        fscale *= lacunarity;
    }
    if maxamp > 0.0 { total / maxamp } else { 0.5 }
}

/// Blender 5.0+ Cycles/OSL Voronoi cell hash (`hash_pcg3d_i`).
fn hash_int3_to_float3(ix: i32, iy: i32, iz: i32) -> [f32; 3] {
    let mut vx = ix.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    let mut vy = iy.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    let mut vz = iz.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    vx = vx.wrapping_add(vy.wrapping_mul(vz));
    vy = vy.wrapping_add(vz.wrapping_mul(vx));
    vz = vz.wrapping_add(vx.wrapping_mul(vy));
    vx ^= vx >> 16;
    vy ^= vy >> 16;
    vz ^= vz >> 16;
    vx = vx.wrapping_add(vy.wrapping_mul(vz));
    vy = vy.wrapping_add(vz.wrapping_mul(vx));
    vz = vz.wrapping_add(vx.wrapping_mul(vy));
    let inv = 1.0f32 / (0x7fff_ffffu32 as f32);
    [
        (vx & 0x7fff_ffff) as f32 * inv,
        (vy & 0x7fff_ffff) as f32 * inv,
        (vz & 0x7fff_ffff) as f32 * inv,
    ]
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
                let h = hash_int3_to_float3(cx, cy, cz);
                let jx = 0.5 + (h[0] - 0.5) * jit;
                let jy = 0.5 + (h[1] - 0.5) * jit;
                let jz = 0.5 + (h[2] - 0.5) * jit;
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

/// Voronoi feature point for a cell, identical distribution to `worley_3d`.
fn voronoi_point(cx: i32, cy: i32, cz: i32, jitter: f32, _seed: u32) -> [f32; 3] {
    let jit = jitter.clamp(0.0, 1.0);
    let h = hash_int3_to_float3(cx, cy, cz);
    [
        cx as f32 + 0.5 + (h[0] - 0.5) * jit,
        cy as f32 + 0.5 + (h[1] - 0.5) * jit,
        cz as f32 + 0.5 + (h[2] - 0.5) * jit,
    ]
}

fn smoothstep01(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// K-MAT13 Blender Voronoi Smooth F1 (Cycles `voronoi_smooth_f1` polynomial
/// smooth-min iteration over the -2..2 neighborhood; `smoothness` is the
/// already-scaled kernel parameter `clamp(user/2, 0, 0.5)`).
pub fn voronoi_smooth_f1_3d(x: f32, y: f32, z: f32, jitter: f32, smoothness: f32, seed: u32) -> f32 {
    let k = smoothness.clamp(0.0, 0.5);
    let (ix, iy, iz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
    if k <= 1e-6 {
        return worley_3d(x, y, z, jitter, seed).0;
    }
    let mut smooth_distance = 0.0f32;
    let mut first = true;
    for dz in -2..=2 {
        for dy in -2..=2 {
            for dx in -2..=2 {
                let p = voronoi_point(ix + dx, iy + dy, iz + dz, jitter, seed);
                let d = ((p[0] - x).powi(2) + (p[1] - y).powi(2) + (p[2] - z).powi(2)).sqrt();
                let h = if first {
                    first = false;
                    1.0
                } else {
                    smoothstep01(0.5 + 0.5 * (smooth_distance - d) / k)
                };
                let correction = k * h * (1.0 - h);
                smooth_distance = smooth_distance + (d - smooth_distance) * h - correction;
            }
        }
    }
    smooth_distance.max(0.0)
}

/// K-MAT13 Blender Voronoi Distance to Edge (exact Cycles algorithm:
/// closest point, then min over neighbors of the edge-bisector distance).
pub fn voronoi_distance_to_edge_3d(x: f32, y: f32, z: f32, jitter: f32, seed: u32) -> f32 {
    let (ix, iy, iz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
    let mut closest: Option<[f32; 3]> = None;
    let mut min_sq = f32::INFINITY;
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let p = voronoi_point(ix + dx, iy + dy, iz + dz, jitter, seed);
                let d2 = (p[0] - x).powi(2) + (p[1] - y).powi(2) + (p[2] - z).powi(2);
                if d2 < min_sq {
                    min_sq = d2;
                    closest = Some(p);
                }
            }
        }
    }
    let Some(cp) = closest else { return 0.0 };
    let mut min_edge = f32::INFINITY;
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let p = voronoi_point(ix + dx, iy + dy, iz + dz, jitter, seed);
                let perp = [p[0] - cp[0], p[1] - cp[1], p[2] - cp[2]];
                let plen2 = perp[0] * perp[0] + perp[1] * perp[1] + perp[2] * perp[2];
                if plen2 <= 0.0001 {
                    continue;
                }
                let plen = plen2.sqrt();
                let mid = [
                    (cp[0] + p[0]) * 0.5 - x,
                    (cp[1] + p[1]) * 0.5 - y,
                    (cp[2] + p[2]) * 0.5 - z,
                ];
                let d_edge = (mid[0] * perp[0] + mid[1] * perp[1] + mid[2] * perp[2]) / plen;
                min_edge = min_edge.min(d_edge);
            }
        }
    }
    if min_edge.is_finite() { min_edge.max(0.0) } else { 0.0 }
}

/// K-MAT13 Blender Voronoi N-Sphere Radius (half distance from the closest
/// feature point to its nearest neighbor feature point, Cycles formula).
pub fn voronoi_n_sphere_radius_3d(x: f32, y: f32, z: f32, jitter: f32, seed: u32) -> f32 {
    let (ix, iy, iz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
    let mut closest: Option<([f32; 3], [i32; 3])> = None;
    let mut min_sq = f32::INFINITY;
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let p = voronoi_point(ix + dx, iy + dy, iz + dz, jitter, seed);
                let d2 = (p[0] - x).powi(2) + (p[1] - y).powi(2) + (p[2] - z).powi(2);
                if d2 < min_sq {
                    min_sq = d2;
                    closest = Some((p, [dx, dy, dz]));
                }
            }
        }
    }
    let Some((cp, coff)) = closest else { return 0.0 };
    let mut best = f32::INFINITY;
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                if dx == 0 && dy == 0 && dz == 0 {
                    continue;
                }
                let cell = [ix + coff[0] + dx, iy + coff[1] + dy, iz + coff[2] + dz];
                let p = voronoi_point(cell[0], cell[1], cell[2], jitter, seed);
                let d = ((p[0] - cp[0]).powi(2) + (p[1] - cp[1]).powi(2) + (p[2] - cp[2]).powi(2)).sqrt();
                best = best.min(d);
            }
        }
    }
    if best.is_finite() { best * 0.5 } else { 0.0 }
}

#[inline]
fn hash4_f32(x: i32, y: i32, z: i32, w: i32, seed: u32) -> f32 {
    let (a, b) = (hash3_u32(x, y, z, seed), hash3_u32(w, x ^ y, z, seed.wrapping_add(2654435761)));
    ((a ^ b) & 0xFFFF) as f32 / 65535.0
}

/// K-MAT13 4D value noise in `[0,1]` (quintic fade, 16 corners).
pub fn value_noise_4d(x: f32, y: f32, z: f32, w: f32, seed: u32) -> f32 {
    let (ix, iy, iz, iw) = (x.floor() as i32, y.floor() as i32, z.floor() as i32, w.floor() as i32);
    let (ux, uy, uz, uw) = (fade(x - ix as f32), fade(y - iy as f32), fade(z - iz as f32), fade(w - iw as f32));
    let corner = |dx: i32, dy: i32, dz: i32, dw: i32| hash4_f32(ix + dx, iy + dy, iz + dz, iw + dw, seed);
    let mut acc = 0.0f32;
    for dw in 0..=1 {
        let wz = if dw == 0 { 1.0 - uw } else { uw };
        for dz in 0..=1 {
            let wy = if dz == 0 { 1.0 - uz } else { uz };
            for dy in 0..=1 {
                let wx = if dy == 0 { 1.0 - uy } else { uy };
                for dx in 0..=1 {
                    let ww = if dx == 0 { 1.0 - ux } else { ux };
                    acc += corner(dx, dy, dz, dw) * ww * wx * wy * wz;
                }
            }
        }
    }
    acc
}

#[inline]
fn grad4(hash: u32, dx: f32, dy: f32, dz: f32, dw: f32) -> f32 {
    // Ken Perlin's 4D gradient set (16 gradients).
    match hash & 15 {
        0 => dx + dy + dz + dw,
        1 => dy - dx + dz + dw,
        2 => dy + dx - dz + dw,
        3 => dy - dx - dz + dw,
        4 => dz + dx + dy - dw,
        5 => dz - dx + dy - dw,
        6 => dz + dx - dy - dw,
        7 => dz - dx - dy - dw,
        8 => dx + dy - dz - dw,
        9 => dy - dx - dz - dw,
        10 => dy + dx + dz - dw,
        11 => dy - dx + dz - dw,
        12 => dz + dx - dy + dw,
        13 => dz - dx - dy + dw,
        14 => dz + dx + dy + dw,
        _ => dz - dx + dy + dw,
    }
}

/// K-MAT13 4D Perlin gradient noise normalized to `[0,1]`.
pub fn perlin_noise_4d(x: f32, y: f32, z: f32, w: f32, seed: u32) -> f32 {
    let (ix, iy, iz, iw) = (x.floor() as i32, y.floor() as i32, z.floor() as i32, w.floor() as i32);
    let (fx, fy, fz, fw) = (x - ix as f32, y - iy as f32, z - iz as f32, w - iw as f32);
    let (ux, uy, uz, uw) = (fade(fx), fade(fy), fade(fz), fade(fw));
    let mut acc = 0.0f32;
    for dw in 0..=1 {
        for dz in 0..=1 {
            for dy in 0..=1 {
                for dx in 0..=1 {
                    let g = grad4(
                        hash3_u32(ix + dx, iy + dy, iz + dz, seed.wrapping_add((iw + dw) as u32)),
                        fx - dx as f32,
                        fy - dy as f32,
                        fz - dz as f32,
                        fw - dw as f32,
                    );
                    let weight = (if dx == 0 { 1.0 - ux } else { ux })
                        * (if dy == 0 { 1.0 - uy } else { uy })
                        * (if dz == 0 { 1.0 - uz } else { uz })
                        * (if dw == 0 { 1.0 - uw } else { uw });
                    acc += g * weight;
                }
            }
        }
    }
    // 4D gradient magnitude peaks near sqrt(4)*... normalize to [0,1].
    (0.5 + acc * 0.5).clamp(0.0, 1.0)
}

/// 3D distorted sine wave / marble band pattern in `[0, 1]`.
pub fn wave_3d(x: f32, y: f32, z: f32, distortion: f32, octaves: u32, seed: u32) -> f32 {
    let n = fbm_3d(1, x, y, z, octaves.clamp(1, 6), seed) * 2.0 - 1.0;
    let phase = (x + y + z) * std::f32::consts::TAU + n * distortion * std::f32::consts::PI;
    (0.5 + 0.5 * phase.sin()).clamp(0.0, 1.0)
}

/// Oriented 2D Gabor harmonic noise in `[0, 1]`.
pub fn gabor_2d(u: f32, v: f32, angle_rad: f32, bandwidth: f32, seed: u32) -> f32 {
    let (sa, ca) = angle_rad.sin_cos();
    let ru = u * ca + v * sa;
    let rv = -u * sa + v * ca;
    let ix = u.floor() as i32;
    let iy = v.floor() as i32;
    let bw = bandwidth.clamp(0.25, 4.0);
    let mut sum = 0.0f32;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let cx = ix + dx;
            let cy = iy + dy;
            let jx = cx as f32 + hash3_f32(cx, cy, 1, seed);
            let jy = cy as f32 + hash3_f32(cx, cy, 2, seed);
            let du = (u - jx) * ca + (v - jy) * sa;
            let dv = -(u - jx) * sa + (v - jy) * ca;
            let env = (-bw * (du * du + dv * dv)).exp();
            let phase = (ru * 1.0 + du * 4.5 + rv * 0.25) * std::f32::consts::PI;
            sum += env * phase.cos();
        }
    }
    (0.5 + 0.35 * sum).clamp(0.0, 1.0)
}

/// Brick masonry height / mortar mask (`0.0` in mortar, `[0.35..1.0]` varied per brick).
pub fn brick_2d(u: f32, v: f32, mortar_size: f32, seed: u32) -> f32 {
    let row = v.floor() as i32;
    let stagger = if (row & 1) != 0 { 0.5 } else { 0.0 };
    let bu = u + stagger;
    let col = bu.floor() as i32;
    let fu = bu - bu.floor();
    let fv = v - v.floor();
    let m = mortar_size.clamp(0.01, 0.25);
    if fu < m * 0.5 || fu > 1.0 - m * 0.5 || fv < m || fv > 1.0 - m * 0.5 {
        return 0.0;
    }
    (0.45 + 0.55 * hash3_f32(col, row, 0, seed)).clamp(0.0, 1.0)
}

/// Normalized triplanar blend weights `[wx, wy, wz]` summing to `1.0`.
pub fn triplanar_weights(normal: [f32; 3], sharpness: f32) -> [f32; 3] {
    let p = sharpness.clamp(1.0, 16.0);
    let ax = normal[0].abs().powf(p);
    let ay = normal[1].abs().powf(p);
    let az = normal[2].abs().powf(p);
    let sum = ax + ay + az;
    if sum > 1e-8 {
        [ax / sum, ay / sum, az / sum]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// Samples a scalar `eval(px, py, pz)` cleanly using triplanar weights over YZ, XZ, and XY projections.
pub fn triplanar_sample_scalar(
    pos: [f32; 3],
    normal: [f32; 3],
    sharpness: f32,
    mut eval_3d: impl FnMut(f32, f32, f32) -> f32,
) -> f32 {
    let [wx, wy, wz] = triplanar_weights(normal, sharpness);
    let vx = if wx > 1e-4 { eval_3d(pos[1], pos[2], pos[0]) } else { 0.0 };
    let vy = if wy > 1e-4 { eval_3d(pos[0], pos[2], pos[1]) } else { 0.0 };
    let vz = if wz > 1e-4 { eval_3d(pos[0], pos[1], pos[2]) } else { 0.0 };
    wx * vx + wy * vy + wz * vz
}
