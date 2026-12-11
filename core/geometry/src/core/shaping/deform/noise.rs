//! Deterministic procedural noise displacement (gradient FBM + Worley cellular).
use crate::math::Vec3;
use crate::mesh::PolyMesh;

use super::sculpt::compute_area_weighted_vertex_normals;

#[inline]
fn hash_grid_3d(ix: i64, iy: i64, iz: i64, seed: u64) -> u64 {
    let mut h = seed
        .wrapping_add((ix as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add((iy as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9))
        .wrapping_add((iz as u64).wrapping_mul(0x94D0_49BB_1331_11EB));
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^ (h >> 31)
}

#[inline]
fn grad3_dot(ix: i64, iy: i64, iz: i64, dx: f64, dy: f64, dz: f64, seed: u64) -> f64 {
    let h = (hash_grid_3d(ix, iy, iz, seed) & 15) as usize;
    const GRADS: [(f64, f64, f64); 16] = [
        (1.0, 1.0, 0.0),
        (-1.0, 1.0, 0.0),
        (1.0, -1.0, 0.0),
        (-1.0, -1.0, 0.0),
        (1.0, 0.0, 1.0),
        (-1.0, 0.0, 1.0),
        (1.0, 0.0, -1.0),
        (-1.0, 0.0, -1.0),
        (0.0, 1.0, 1.0),
        (0.0, -1.0, 1.0),
        (0.0, 1.0, -1.0),
        (0.0, -1.0, -1.0),
        (1.0, 1.0, 0.0),
        (-1.0, 1.0, 0.0),
        (0.0, -1.0, 1.0),
        (0.0, -1.0, -1.0),
    ];
    let (gx, gy, gz) = GRADS[h];
    gx * dx + gy * dy + gz * dz
}

#[inline]
fn quintic_fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn gradient_noise_3d(p: Vec3, seed: u64) -> f64 {
    let ix = p.x.floor() as i64;
    let iy = p.y.floor() as i64;
    let iz = p.z.floor() as i64;
    let fx = p.x - ix as f64;
    let fy = p.y - iy as f64;
    let fz = p.z - iz as f64;
    let u = quintic_fade(fx);
    let v = quintic_fade(fy);
    let w = quintic_fade(fz);

    let n000 = grad3_dot(ix, iy, iz, fx, fy, fz, seed);
    let n100 = grad3_dot(ix + 1, iy, iz, fx - 1.0, fy, fz, seed);
    let n010 = grad3_dot(ix, iy + 1, iz, fx, fy - 1.0, fz, seed);
    let n110 = grad3_dot(ix + 1, iy + 1, iz, fx - 1.0, fy - 1.0, fz, seed);
    let n001 = grad3_dot(ix, iy, iz + 1, fx, fy, fz - 1.0, seed);
    let n101 = grad3_dot(ix + 1, iy, iz + 1, fx - 1.0, fy, fz - 1.0, seed);
    let n011 = grad3_dot(ix, iy + 1, iz + 1, fx, fy - 1.0, fz - 1.0, seed);
    let n111 = grad3_dot(ix + 1, iy + 1, iz + 1, fx - 1.0, fy - 1.0, fz - 1.0, seed);

    let nx00 = n000 + (n100 - n000) * u;
    let nx10 = n010 + (n110 - n010) * u;
    let nx01 = n001 + (n101 - n001) * u;
    let nx11 = n011 + (n111 - n011) * u;
    let nxy0 = nx00 + (nx10 - nx00) * v;
    let nxy1 = nx01 + (nx11 - nx01) * v;
    nxy0 + (nxy1 - nxy0) * w
}

/// Deterministic 3D gradient FBM noise displacement along area-weighted vertex normals.
pub fn deform_noise(
    mesh: &PolyMesh,
    scale: f64,
    amp: f64,
    octaves: usize,
    seed: u64,
    subdivs: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("noise deform: empty mesh".into());
    }
    if !scale.is_finite() || scale <= 0.0 || !amp.is_finite() {
        return Err(format!("noise deform: invalid scale={scale} or amp={amp}"));
    }
    let mut out = if subdivs > 0 {
        crate::ops::subsurf_catmull_clark(mesh, subdivs.min(2), op_id)
    } else {
        mesh.clone()
    };
    let oct = octaves.clamp(1, 6);
    let normals = compute_area_weighted_vertex_normals(&out);
    for (i, v) in out.verts.iter_mut().enumerate() {
        let mut freq = scale;
        let mut gain = 1.0;
        let mut norm_sum = 0.0;
        let mut val = 0.0;
        for o in 0..oct {
            val += gradient_noise_3d(*v * freq, seed.wrapping_add(o as u64 * 1013)) * gain;
            norm_sum += gain;
            freq *= 2.0;
            gain *= 0.5;
        }
        let disp = (val / norm_sum.max(1e-9)) * amp;
        *v = *v + normals[i] * disp;
    }
    out.ensure_outward_winding();
    Ok(out)
}

#[inline]
fn cell_jitter_hash(ix: i64, iy: i64, iz: i64, seed: u64) -> [f64; 3] {
    let mut h = (ix as u64).wrapping_mul(0x9e3779b97f4a7c15)
        ^ (iy as u64).wrapping_mul(0xbf58476d1ce4e5b9)
        ^ (iz as u64).wrapping_mul(0x94d049bb133111eb)
        ^ seed.wrapping_mul(0x517cc1b727220a95);
    let mut next_f = || -> f64 {
        h ^= h >> 30;
        h = h.wrapping_mul(0xbf58476d1ce4e5b9);
        h ^= h >> 27;
        h = h.wrapping_mul(0x94d049bb133111eb);
        h ^= h >> 31;
        ((h >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    };
    [next_f(), next_f(), next_f()]
}

/// Deterministic `f64` 3D Worley/Voronoi cellular noise returning `(f1, f2 - f1)`.
/// Adapted from Loverocks `geology.rs::crystal` (`MIT`, commit `2b0d00c`) into general-purpose `f64` Forma math.
pub fn worley_noise_3d(p: Vec3, seed: u64) -> (f64, f64) {
    let bx = p.x.floor() as i64;
    let by = p.y.floor() as i64;
    let bz = p.z.floor() as i64;
    let mut f1 = f64::INFINITY;
    let mut f2 = f64::INFINITY;
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let cx = bx + dx;
                let cy = by + dy;
                let cz = bz + dz;
                let j = cell_jitter_hash(cx, cy, cz, seed);
                let fp = Vec3::new(cx as f64 + j[0], cy as f64 + j[1], cz as f64 + j[2]);
                let d2 = (fp - p).len_sq();
                if d2 < f1 {
                    f2 = f1;
                    f1 = d2;
                } else if d2 < f2 {
                    f2 = d2;
                }
            }
        }
    }
    let d1 = f1.sqrt();
    let d2 = f2.sqrt();
    (d1, (d2 - d1).max(0.0))
}

/// Deterministic 3D Worley/Voronoi cellular displacement along area-weighted vertex normals.
/// When `ridge_mode == true`, displaces by `F2 - F1` (organic cell ridges / faceted seams);
/// otherwise displaces by `F1` (cellular bumps / organic dimples).
pub fn deform_worley(
    mesh: &PolyMesh,
    scale: f64,
    amp: f64,
    ridge_mode: bool,
    seed: u64,
    subdivs: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("worley deform: empty mesh".into());
    }
    if !scale.is_finite() || scale <= 0.0 || !amp.is_finite() {
        return Err(format!("worley deform: invalid scale={scale} or amp={amp}"));
    }
    let mut out = if subdivs > 0 {
        crate::ops::subsurf_catmull_clark(mesh, subdivs.min(2), op_id)
    } else {
        mesh.clone()
    };
    let normals = compute_area_weighted_vertex_normals(&out);
    for (i, v) in out.verts.iter_mut().enumerate() {
        let (f1, f2_f1) = worley_noise_3d(*v * scale, seed);
        let signal = if ridge_mode { f2_f1 - 0.35 } else { f1 - 0.5 };
        *v = *v + normals[i] * (signal * amp);
    }
    out.ensure_outward_winding();
    Ok(out)
}
