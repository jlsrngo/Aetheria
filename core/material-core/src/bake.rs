//! Surface-Space UV Texture Baker (`bake.rs`).
//!
//! Rasterizes mesh triangles in UV space, interpolates geometry signals from `forma-core`,
//! evaluates `CompiledGraph` per covered texel, derives tangent-space normals via 4-tap
//! 3D tangent-plane finite differences (OpenGL Y+ glTF convention), and applies post-raster
//! gutter dilation before mipmap generation.

use crate::evaluator::{CompiledGraph, SurfaceSample};
use crate::image_buf::{clamp_u8, dilate_rgba_gutters, TextureRgba};
use crate::ir::ParamValue;
use forma_core::enhanced::surface_signals::VertexSurfaceSignals;
use forma_core::math::Vec3;
use forma_core::mesh::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BakeParams {
    pub texels_per_meter: f32,
    pub min_res: u32,
    pub max_res: u32,
    pub padding: u32,
    pub normal_strength: f32,
}

impl Default for BakeParams {
    fn default() -> Self {
        Self {
            texels_per_meter: 512.0,
            min_res: 128,
            max_res: 2048,
            padding: 8,
            normal_strength: 1.0,
        }
    }
}

/// Complete glTF-compliant baked map set produced by [`bake_material`].
#[derive(Debug, Clone)]
pub struct BakedMaterialMaps {
    /// Display sRGB RGBA base color texture.
    pub albedo: TextureRgba,
    /// Linear OpenGL Y+ tangent-space normal map.
    pub normal: TextureRgba,
    /// Linear ORM map (`R = AO`, `G = roughness`, `B = metallic`, `A = 255`).
    pub orm: TextureRgba,
    /// Optional sRGB emissive texture.
    pub emissive: Option<TextureRgba>,
    pub width: u32,
    pub height: u32,
    pub target_texels_per_meter: f32,
    /// Per-face-corner tangents `[tx, ty, tz, handedness]` matching `PolyMesh::faces[fi].verts`.
    pub corner_tangents: Vec<Vec<[f32; 4]>>,
}

#[inline]
pub fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

#[inline]
fn f32_to_arr(v: Vec3) -> [f32; 3] {
    [v.x as f32, v.y as f32, v.z as f32]
}

#[inline]
fn normalize_f3(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-8 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 0.0, 1.0]
    }
}

#[inline]
fn dot_f3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn cross_f3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn sub_f3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn add_f3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
fn mul_f3(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// Verifies `PolyMesh` carries valid UV coordinates on every face and computes per-face-corner
/// glTF tangents `[tx, ty, tz, w]` (`w = handedness` for `B = w * cross(N, T)` along `+v`).
pub fn compute_mesh_tangents(
    part_name: &str,
    mesh: &PolyMesh,
) -> Result<Vec<Vec<[f32; 4]>>, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err(format!("[PERIKSA] bagian {part_name} kosong"));
    }
    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.uvs.len() != f.verts.len() || f.uvs.is_empty() {
            return Err(format!(
                "[PERIKSA] bagian {part_name} (face {fi}) tidak punya UV; jalankan unwrap Forma"
            ));
        }
    }

    let corner_normals = mesh.compute_corner_normals();
    let quant_uv = |uv: [f32; 2]| -> (i32, i32) {
        (
            (uv[0] * 10_000.0).round() as i32,
            (uv[1] * 10_000.0).round() as i32,
        )
    };

    type TangentAccumMap = BTreeMap<(usize, (i32, i32)), ([f32; 3], [f32; 3])>;
    // Accumulate weighted T and B per (vertex_index, quantized_uv) so chart seams never smear
    let mut accum: TangentAccumMap = BTreeMap::new();

    for (fi, f) in mesh.faces.iter().enumerate() {
        let tris = mesh.triangulate_face_corners(fi);
        for [c0, c1, c2] in tris {
            let p0 = f32_to_arr(mesh.verts[f.verts[c0]]);
            let p1 = f32_to_arr(mesh.verts[f.verts[c1]]);
            let p2 = f32_to_arr(mesh.verts[f.verts[c2]]);
            let u0 = f.uvs[c0];
            let u1 = f.uvs[c1];
            let u2 = f.uvs[c2];

            let dp1 = sub_f3(p1, p0);
            let dp2 = sub_f3(p2, p0);
            let du1 = u1[0] - u0[0];
            let dv1 = u1[1] - u0[1];
            let du2 = u2[0] - u0[0];
            let dv2 = u2[1] - u0[1];
            let det = du1 * dv2 - du2 * dv1;
            if det.abs() < 1e-12 {
                continue;
            }
            let area_w = (cross_f3(dp1, dp2)[0].powi(2)
                + cross_f3(dp1, dp2)[1].powi(2)
                + cross_f3(dp1, dp2)[2].powi(2))
            .sqrt()
            .max(1e-6);
            let inv_det = area_w / det;
            let t_tri = mul_f3(sub_f3(mul_f3(dp1, dv2), mul_f3(dp2, dv1)), inv_det);
            let b_tri = mul_f3(sub_f3(mul_f3(dp2, du1), mul_f3(dp1, du2)), inv_det);

            for ci in [c0, c1, c2] {
                let key = (f.verts[ci], quant_uv(f.uvs[ci]));
                let ent = accum.entry(key).or_insert(([0.0; 3], [0.0; 3]));
                ent.0 = add_f3(ent.0, t_tri);
                ent.1 = add_f3(ent.1, b_tri);
            }
        }
    }

    let mut out = Vec::with_capacity(mesh.faces.len());
    for (fi, f) in mesh.faces.iter().enumerate() {
        let mut fc_t = Vec::with_capacity(f.verts.len());
        let fn_ = f32_to_arr(mesh.face_normal(fi));
        for (ci, &vi) in f.verts.iter().enumerate() {
            let n = corner_normals
                .get(fi)
                .and_then(|v| v.get(ci))
                .copied()
                .map(f32_to_arr)
                .map(normalize_f3)
                .unwrap_or_else(|| normalize_f3(fn_));
            let key = (vi, quant_uv(f.uvs[ci]));
            let (t_raw, b_raw) = accum
                .get(&key)
                .copied()
                .unwrap_or(([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]));
            let t_proj = sub_f3(t_raw, mul_f3(n, dot_f3(n, t_raw)));
            let t_len = dot_f3(t_proj, t_proj).sqrt();
            let t = if t_len > 1e-6 {
                mul_f3(t_proj, 1.0 / t_len)
            } else {
                let ref_ax = if n[2].abs() < 0.9 {
                    [0.0, 0.0, 1.0]
                } else {
                    [1.0, 0.0, 0.0]
                };
                normalize_f3(cross_f3(ref_ax, n))
            };
            let w = if dot_f3(cross_f3(n, t), b_raw) < 0.0 {
                -1.0f32
            } else {
                1.0f32
            };
            fc_t.push([t[0], t[1], t[2], w]);
        }
        out.push(fc_t);
    }
    Ok(out)
}

/// Computes automatic power-of-two texture resolution proportional to world surface area and UV utilization.
pub fn choose_bake_resolution(mesh: &PolyMesh, params: &BakeParams) -> u32 {
    let mut world_area = 0.0f64;
    let mut uv_area = 0.0f64;
    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.uvs.len() != f.verts.len() {
            continue;
        }
        for [c0, c1, c2] in mesh.triangulate_face_corners(fi) {
            let p0 = mesh.verts[f.verts[c0]];
            let p1 = mesh.verts[f.verts[c1]];
            let p2 = mesh.verts[f.verts[c2]];
            world_area += 0.5 * (p1 - p0).cross(p2 - p0).len();
            let u0 = f.uvs[c0];
            let u1 = f.uvs[c1];
            let u2 = f.uvs[c2];
            uv_area += 0.5
                * (((u1[0] - u0[0]) * (u2[1] - u0[1])) - ((u2[0] - u0[0]) * (u1[1] - u0[1]))).abs()
                    as f64;
        }
    }
    let util = uv_area.clamp(0.15, 1.0);
    let ideal_res = (world_area.max(1e-6) / util).sqrt() as f32 * params.texels_per_meter.max(16.0);
    let log_val = ideal_res.max(1.0).log2().round() as i32;
    let pow2 = 1u32
        .checked_shl(log_val.clamp(4, 12) as u32)
        .unwrap_or(params.max_res);
    pow2.clamp(params.min_res.max(16), params.max_res.clamp(64, 2048))
}

/// Bakes all channels (`albedo`, `normal`, `orm`, optional `emissive`) on `mesh` using its Forma UVs
/// and `VertexSurfaceSignals`.
pub fn bake_material(
    part_name: &str,
    mesh: &PolyMesh,
    signals: &VertexSurfaceSignals,
    compiled: &CompiledGraph,
    params: &BakeParams,
) -> Result<BakedMaterialMaps, String> {
    let corner_tangents = compute_mesh_tangents(part_name, mesh)?;
    if signals.ao.len() != mesh.verts.len() {
        return Err(format!(
            "[PERIKSA] surface signals vert count ({}) != mesh.verts.len() ({})",
            signals.ao.len(),
            mesh.verts.len()
        ));
    }

    let res = choose_bake_resolution(mesh, params);
    let w = res as usize;
    let h = res as usize;
    let corner_normals = mesh.compute_corner_normals();

    // Initialize with alpha = 0 so `dilate_rgba_gutters` fills ONLY uncovered gutter pixels
    let mut albedo = TextureRgba::filled(res, res, [0, 0, 0, 0]);
    let mut normal = TextureRgba::filled(res, res, [128, 128, 255, 0]);
    let mut orm = TextureRgba::filled(res, res, [255, 200, 0, 0]);
    let mut has_emissive = false;
    let mut emissive_buf = TextureRgba::filled(res, res, [0, 0, 0, 0]);
    let mut best_bary_err = vec![f32::INFINITY; w * h];
    let mut final_alpha = vec![255u8; w * h];

    let tex_step_m = (1.0 / params.texels_per_meter.max(16.0)).clamp(1e-4, 0.01);
    let mut regs: Vec<ParamValue> = Vec::with_capacity(64);
    let mut regs_h: Vec<ParamValue> = Vec::with_capacity(64);

    for (fi, f) in mesh.faces.iter().enumerate() {
        let mut face_tags = BTreeSet::new();
        for t in &f.tags {
            face_tags.insert(t.clone());
        }
        let fnorm = f32_to_arr(mesh.face_normal(fi));
        let mut sample = SurfaceSample {
            tags: face_tags,
            ..SurfaceSample::default()
        };
        for [c0, c1, c2] in mesh.triangulate_face_corners(fi) {
            let vi0 = f.verts[c0];
            let vi1 = f.verts[c1];
            let vi2 = f.verts[c2];
            let p0 = f32_to_arr(mesh.verts[vi0]);
            let p1 = f32_to_arr(mesh.verts[vi1]);
            let p2 = f32_to_arr(mesh.verts[vi2]);
            let u0 = f.uvs[c0];
            let u1 = f.uvs[c1];
            let u2 = f.uvs[c2];

            let den = (u1[1] - u2[1]) * (u0[0] - u2[0]) + (u2[0] - u1[0]) * (u0[1] - u2[1]);
            if den.abs() < 1e-12 {
                continue;
            }

            let n0 = corner_normals
                .get(fi)
                .and_then(|c| c.get(c0))
                .copied()
                .map(f32_to_arr)
                .unwrap_or(fnorm);
            let n1 = corner_normals
                .get(fi)
                .and_then(|c| c.get(c1))
                .copied()
                .map(f32_to_arr)
                .unwrap_or(fnorm);
            let n2 = corner_normals
                .get(fi)
                .and_then(|c| c.get(c2))
                .copied()
                .map(f32_to_arr)
                .unwrap_or(fnorm);
            let t0 = corner_tangents[fi][c0];
            let t1 = corner_tangents[fi][c1];
            let t2 = corner_tangents[fi][c2];
            let handedness = t0[3];

            let min_u = u0[0].min(u1[0]).min(u2[0]).clamp(0.0, 1.0);
            let max_u = u0[0].max(u1[0]).max(u2[0]).clamp(0.0, 1.0);
            let min_v = u0[1].min(u1[1]).min(u2[1]).clamp(0.0, 1.0);
            let max_v = u0[1].max(u1[1]).max(u2[1]).clamp(0.0, 1.0);

            let x0 = ((min_u * res as f32).floor() as i32 - 1).clamp(0, w as i32 - 1) as usize;
            let x1 = ((max_u * res as f32).ceil() as i32 + 1).clamp(0, w as i32 - 1) as usize;
            let y0 = ((min_v * res as f32).floor() as i32 - 1).clamp(0, h as i32 - 1) as usize;
            let y1 = ((max_v * res as f32).ceil() as i32 + 1).clamp(0, h as i32 - 1) as usize;

            for py in y0..=y1 {
                let v = (py as f32 + 0.5) / res as f32;
                for px in x0..=x1 {
                    let u = (px as f32 + 0.5) / res as f32;
                    let b0 = ((u1[1] - u2[1]) * (u - u2[0]) + (u2[0] - u1[0]) * (v - u2[1])) / den;
                    let b1 = ((u2[1] - u0[1]) * (u - u2[0]) + (u0[0] - u2[0]) * (v - u2[1])) / den;
                    let b2 = 1.0 - b0 - b1;

                    let inside_strict = b0 >= -1e-4 && b1 >= -1e-4 && b2 >= -1e-4;
                    let idx = py * w + px;
                    let err = if inside_strict {
                        0.0
                    } else {
                        (-b0).max(-b1).max(-b2)
                    };
                    if err > 0.5 || err >= best_bary_err[idx] {
                        continue;
                    }
                    best_bary_err[idx] = err;

                    let (cb0, cb1, cb2) = if inside_strict {
                        (b0.max(0.0), b1.max(0.0), b2.max(0.0))
                    } else {
                        let c0_c = b0.max(0.0);
                        let c1_c = b1.max(0.0);
                        let c2_c = b2.max(0.0);
                        let s = (c0_c + c1_c + c2_c).max(1e-6);
                        (c0_c / s, c1_c / s, c2_c / s)
                    };

                    let pos = [
                        p0[0] * cb0 + p1[0] * cb1 + p2[0] * cb2,
                        p0[1] * cb0 + p1[1] * cb1 + p2[1] * cb2,
                        p0[2] * cb0 + p1[2] * cb1 + p2[2] * cb2,
                    ];
                    let n_vec = normalize_f3([
                        n0[0] * cb0 + n1[0] * cb1 + n2[0] * cb2,
                        n0[1] * cb0 + n1[1] * cb1 + n2[1] * cb2,
                        n0[2] * cb0 + n1[2] * cb1 + n2[2] * cb2,
                    ]);
                    let t_raw = [
                        t0[0] * cb0 + t1[0] * cb1 + t2[0] * cb2,
                        t0[1] * cb0 + t1[1] * cb1 + t2[1] * cb2,
                        t0[2] * cb0 + t1[2] * cb1 + t2[2] * cb2,
                    ];
                    let t_ortho = normalize_f3(sub_f3(t_raw, mul_f3(n_vec, dot_f3(n_vec, t_raw))));
                    let b_vec = normalize_f3(mul_f3(cross_f3(n_vec, t_ortho), handedness));

                    sample.position_obj = pos;
                    sample.position_world = pos;
                    sample.normal = n_vec;
                    sample.tangent = t_ortho;
                    sample.bitangent = b_vec;
                    sample.uv = [u, v];
                    sample.axis_height = signals.axis_height[vi0] * cb0
                        + signals.axis_height[vi1] * cb1
                        + signals.axis_height[vi2] * cb2;
                    sample.boundary_dist = signals.boundary_dist[vi0] * cb0
                        + signals.boundary_dist[vi1] * cb1
                        + signals.boundary_dist[vi2] * cb2;
                    sample.curvature = signals.curvature[vi0] * cb0
                        + signals.curvature[vi1] * cb1
                        + signals.curvature[vi2] * cb2;
                    sample.ao =
                        (signals.ao[vi0] * cb0 + signals.ao[vi1] * cb1 + signals.ao[vi2] * cb2)
                            .clamp(0.0, 1.0);
                    sample.edge_wear = (signals.edge_wear[vi0] * cb0
                        + signals.edge_wear[vi1] * cb1
                        + signals.edge_wear[vi2] * cb2)
                        .clamp(0.0, 1.0);

                    let ev = compiled.evaluate_into(&sample, &mut regs);
                    let px_u = px as u32;
                    let py_u = py as u32;
                    albedo.set(
                        px_u,
                        py_u,
                        [
                            linear_to_srgb(ev.base_color[0]),
                            linear_to_srgb(ev.base_color[1]),
                            linear_to_srgb(ev.base_color[2]),
                            1.0,
                        ],
                    );
                    final_alpha[idx] = clamp_u8(ev.opacity);

                    let o_i = idx * 4;
                    orm.pixels[o_i] = clamp_u8(ev.ao);
                    orm.pixels[o_i + 1] = clamp_u8(ev.roughness);
                    orm.pixels[o_i + 2] = clamp_u8(ev.metallic);
                    orm.pixels[o_i + 3] = 255;

                    if ev.emissive.iter().any(|&v| v > 1e-4) {
                        has_emissive = true;
                        emissive_buf.set(
                            px_u,
                            py_u,
                            [
                                linear_to_srgb(ev.emissive[0]),
                                linear_to_srgb(ev.emissive[1]),
                                linear_to_srgb(ev.emissive[2]),
                                1.0,
                            ],
                        );
                    } else {
                        emissive_buf.set(px_u, py_u, [0.0, 0.0, 0.0, 1.0]);
                    }

                    // 4-tap 3D tangent-plane finite-difference normal (OpenGL Y+ glTF convention)
                    // Mutate `sample` in place so there are ZERO heap allocations per texel.
                    let tp = add_f3(pos, mul_f3(t_ortho, tex_step_m));
                    sample.position_obj = tp;
                    sample.position_world = tp;
                    let h_tp = compiled.evaluate_height_into(&sample, &mut regs_h);

                    let tm = sub_f3(pos, mul_f3(t_ortho, tex_step_m));
                    sample.position_obj = tm;
                    sample.position_world = tm;
                    let h_tm = compiled.evaluate_height_into(&sample, &mut regs_h);

                    let bp = add_f3(pos, mul_f3(b_vec, tex_step_m));
                    sample.position_obj = bp;
                    sample.position_world = bp;
                    let h_bp = compiled.evaluate_height_into(&sample, &mut regs_h);

                    let bm = sub_f3(pos, mul_f3(b_vec, tex_step_m));
                    sample.position_obj = bm;
                    sample.position_world = bm;
                    let h_bm = compiled.evaluate_height_into(&sample, &mut regs_h);

                    let dh_dt = ((h_tp - h_tm) / (2.0 * tex_step_m)) * params.normal_strength;
                    let dh_db = ((h_bp - h_bm) / (2.0 * tex_step_m)) * params.normal_strength;
                    let n_ts = normalize_f3([-dh_dt, -dh_db, 1.0]);
                    normal.set(
                        px_u,
                        py_u,
                        [
                            n_ts[0] * 0.5 + 0.5,
                            n_ts[1] * 0.5 + 0.5,
                            n_ts[2] * 0.5 + 0.5,
                            1.0,
                        ],
                    );
                }
            }
        }
    }

    let mip_levels = (res as f32).log2().floor() as u32;
    let pad = params
        .padding
        .max(1u32.checked_shl(mip_levels.min(4)).unwrap_or(8))
        .min(32);

    dilate_rgba_gutters(&mut albedo, pad);
    dilate_rgba_gutters(&mut normal, pad);
    dilate_rgba_gutters(&mut orm, pad);
    if has_emissive {
        dilate_rgba_gutters(&mut emissive_buf, pad);
    }

    // Re-normalize every normal map texel (including dilated gutter & default pixels) and seal alphas
    for (i, &a) in final_alpha.iter().enumerate() {
        albedo.pixels[i * 4 + 3] = a;
        let n_i = i * 4;
        let nx = (normal.pixels[n_i] as f32 / 255.0) * 2.0 - 1.0;
        let ny = (normal.pixels[n_i + 1] as f32 / 255.0) * 2.0 - 1.0;
        let nz = (normal.pixels[n_i + 2] as f32 / 255.0) * 2.0 - 1.0;
        let nl = (nx * nx + ny * ny + nz * nz).sqrt();
        if nl > 1e-3 {
            normal.pixels[n_i] = clamp_u8((nx / nl) * 0.5 + 0.5);
            normal.pixels[n_i + 1] = clamp_u8((ny / nl) * 0.5 + 0.5);
            normal.pixels[n_i + 2] = clamp_u8((nz / nl) * 0.5 + 0.5);
        } else {
            normal.pixels[n_i] = 128;
            normal.pixels[n_i + 1] = 128;
            normal.pixels[n_i + 2] = 255;
        }
        normal.pixels[n_i + 3] = 255;
        orm.pixels[n_i + 3] = 255;
        if has_emissive {
            emissive_buf.pixels[n_i + 3] = 255;
        }
    }

    Ok(BakedMaterialMaps {
        albedo,
        normal,
        orm,
        emissive: has_emissive.then_some(emissive_buf),
        width: res,
        height: res,
        target_texels_per_meter: params.texels_per_meter,
        corner_tangents,
    })
}
