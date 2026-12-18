//! Surface-Space UV Texture Baker (`bake.rs`).
//!
//! Rasterizes mesh triangles in UV space, interpolates geometry signals from `forma-core`,
//! evaluates `CompiledGraph` per covered texel, derives tangent-space normals via 4-tap
//! 3D tangent-plane finite differences (OpenGL Y+ glTF convention), and applies post-raster
//! gutter dilation before mipmap generation.

use crate::evaluator::{CompiledGraph, SurfaceSample};
use crate::image_buf::{clamp_u8, DilationMap, TextureGray, TextureRgba};
use crate::ir::ParamValue;
use geometry::core::math::Vec3;
use geometry::core::mesh::PolyMesh;
use geometry::core::surface_signals::VertexSurfaceSignals;
use geometry::core::uv_gbuffer::compute_corner_tangents;
use std::collections::BTreeSet;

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

/// Mean physical OpenPBR/Principled surface lobes sampled across baked texels
/// (`K-MAT18` forwarding to CPU/GPU integrators).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceLobeSummary {
    pub ior: f32,
    pub subsurface_weight: f32,
    pub transmission_weight: f32,
    pub coat_weight: f32,
    pub coat_roughness: f32,
    pub sheen_weight: f32,
    pub coat_ior: f32,
    pub sheen_roughness: f32,
    pub subsurface_scale: f32,
    pub specular_ior_level: f32,
    pub anisotropic: f32,
    pub thin_film_thickness: f32,
    pub thin_film_ior: f32,
    pub transmission_dispersion: f32,
    pub transmission_dispersion_abbe_number: f32,
}

impl Default for SurfaceLobeSummary {
    fn default() -> Self {
        Self {
            ior: 1.5,
            subsurface_weight: 0.0,
            transmission_weight: 0.0,
            coat_weight: 0.0,
            coat_roughness: 0.03,
            sheen_weight: 0.0,
            coat_ior: 1.5,
            sheen_roughness: 0.5,
            subsurface_scale: 0.05,
            specular_ior_level: 0.5,
            anisotropic: 0.0,
            thin_film_thickness: 0.0,
            thin_film_ior: 1.33,
            transmission_dispersion: 0.0,
            transmission_dispersion_abbe_number: 20.0,
        }
    }
}

impl SurfaceLobeSummary {
    pub fn is_non_default(&self) -> bool {
        (self.ior - 1.5).abs() > 1e-4
            || self.subsurface_weight > 1e-4
            || self.transmission_weight > 1e-4
            || self.coat_weight > 1e-4
            || self.sheen_weight > 1e-4
    }
}

/// Cycles-style bake pass kind (`MAT-04`, Blender `eBakePassType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BakePassType {
    #[default]
    Combined,
    Emit,
    Diffuse,
    Glossy,
    Transmission,
    Subsurface,
    Ao,
    Normal,
}

/// Cycles-style pass filter flags (`MAT-04`, Blender `R_BAKE_PASS_FILTER_{DIRECT,INDIRECT,COLOR}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BakePassFilter {
    pub direct: bool,
    pub indirect: bool,
    pub color: bool,
}

impl Default for BakePassFilter {
    fn default() -> Self {
        Self {
            direct: true,
            indirect: true,
            color: true,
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
    /// Optional 8-bit linear height/displacement map.
    pub height_map: Option<TextureGray>,
    /// Optional 8-bit ambient occlusion map.
    pub ao_map: Option<TextureGray>,
    /// Optional 8-bit opacity mask (`alpha`).
    pub opacity_map: Option<TextureGray>,
    /// Optional 8-bit thickness map.
    pub thickness_map: Option<TextureGray>,
    /// Optional world-space bent normal map (`[0..1]` encoded).
    pub bent_normal: Option<TextureRgba>,
    /// Optional bounding-box normalized position map.
    pub position_map: Option<TextureRgba>,
    /// Optional material ID color map.
    pub id_map: Option<TextureRgba>,
    pub width: u32,
    pub height: u32,
    pub target_texels_per_meter: f32,
    /// Per-face-corner tangents `[tx, ty, tz, handedness]` matching `PolyMesh::faces[fi].verts`.
    pub corner_tangents: Vec<Vec<[f32; 4]>>,
    /// Average Principled/OpenPBR lobe weights evaluated across covered texels (`K-MAT18`).
    pub surface_lobes: Option<SurfaceLobeSummary>,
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
        return Err(format!("[CHECK] part {part_name} is empty"));
    }
    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.uvs.len() != f.verts.len() || f.uvs.is_empty() {
            return Err(format!(
                "[CHECK] part {part_name} (face {fi}) has no UVs; run Forma unwrap"
            ));
        }
    }
    compute_corner_tangents(mesh)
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
    // `clamp` panics when min > max, so normalize inverted bounds first: the
    // (already clamped) maximum is the hard ceiling and the minimum is pulled
    // down to it. For sane configs (min_res <= max_res) this is the identity.
    let lo = params.min_res.max(16);
    let hi = params.max_res.clamp(64, 2048);
    let lo = lo.min(hi);
    pow2.clamp(lo, hi)
}

/// Validates that every per-vertex `VertexSurfaceSignals` attribute has exactly one value
/// per mesh vertex. Attributes sampled by direct indexing during rasterization (`ao`,
/// `axis_height`, `boundary_dist`, `curvature`, `edge_wear`) would otherwise panic
/// mid-bake — inside the parallel Pass-2 thread scope — on incomplete input;
/// `thickness`/`bent_normals` are read tolerantly via `.get()`, but a
/// non-empty-but-truncated array is still a contract violation and is rejected here
/// instead of silently degrading to defaults.
fn validate_surface_signals(
    signals: &VertexSurfaceSignals,
    vert_count: usize,
) -> Result<(), String> {
    let per_vertex: [(&str, usize); 8] = [
        ("ao", signals.ao.len()),
        ("axis_height", signals.axis_height.len()),
        ("boundary_dist", signals.boundary_dist.len()),
        ("curvature", signals.curvature.len()),
        ("edge_wear", signals.edge_wear.len()),
        ("vertex_normals", signals.vertex_normals.len()),
        ("bent_normals", signals.bent_normals.len()),
        ("thickness", signals.thickness.len()),
    ];
    for (name, len) in per_vertex {
        if len != vert_count {
            return Err(format!(
                "[CHECK] surface signals {name} vert count ({len}) != mesh.verts.len() ({vert_count})"
            ));
        }
    }
    Ok(())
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
    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 8);
    bake_material_with_threads(part_name, mesh, signals, compiled, params, n_threads)
}

/// [`bake_material`] with an explicit Pass-2 thread count (clamped to `1..=8`).
/// Exists so tests can prove serial (`1`) and parallel (`8`) baking are byte-identical.
fn bake_material_with_threads(
    part_name: &str,
    mesh: &PolyMesh,
    signals: &VertexSurfaceSignals,
    compiled: &CompiledGraph,
    params: &BakeParams,
    n_threads: usize,
) -> Result<BakedMaterialMaps, String> {
    let corner_tangents = compute_mesh_tangents(part_name, mesh)?;
    validate_surface_signals(signals, mesh.verts.len())?;

    if params.min_res > params.max_res {
        return Err(format!(
            "[CHECK] bake params min_res ({}) must not exceed max_res ({})",
            params.min_res, params.max_res
        ));
    }
    let res = choose_bake_resolution(mesh, params);
    let w = res as usize;
    let h = res as usize;
    let corner_normals = mesh.compute_corner_normals();

    // Initialize with alpha = 0 so `DilationMap` fills ONLY uncovered gutter pixels
    let mut albedo = TextureRgba::filled(res, res, [0, 0, 0, 0]);
    let mut normal = TextureRgba::filled(res, res, [128, 128, 255, 0]);
    let mut orm = TextureRgba::filled(res, res, [255, 200, 0, 0]);
    let mut height_map = TextureGray::filled(res, res, 128);
    let mut ao_map = TextureGray::filled(res, res, 255);
    let mut opacity_map = TextureGray::filled(res, res, 255);
    let mut emissive_buf = TextureRgba::filled(res, res, [0, 0, 0, 0]);
    let mut covered = vec![false; w * h];
    let mut best_bary_err = vec![f32::INFINITY; w * h];

    #[derive(Clone, Copy)]
    struct TriSetup {
        fi: u32,
        vi: [usize; 3],
        p: [[f32; 3]; 3],
        n: [[f32; 3]; 3],
        t: [[f32; 4]; 3],
        handedness: f32,
        e_u: [f32; 3],
        e_v: [f32; 3],
        g00: f32,
        g01: f32,
        g11: f32,
        g_det: f32,
    }

    #[derive(Clone, Copy)]
    struct RasterHit {
        tri_idx: u32,
        cb: [f32; 3],
        u: f32,
        v: f32,
    }

    let mut face_tags: Vec<BTreeSet<String>> = Vec::with_capacity(mesh.faces.len());
    let mut face_mats: Vec<u32> = Vec::with_capacity(mesh.faces.len());
    let mut tri_setups: Vec<TriSetup> = Vec::with_capacity(mesh.faces.len() * 2);
    let mut winners: Vec<Option<RasterHit>> = vec![None; w * h];

    // Pass 1: Fast deterministic UV rasterization collecting only the winning triangle per texel (zero overdraw shading)
    for (fi, f) in mesh.faces.iter().enumerate() {
        let mut tags = BTreeSet::new();
        for t in &f.tags {
            tags.insert(t.clone());
        }
        face_tags.push(tags);
        face_mats.push(f.mat_id as u32);
        let fnorm = f32_to_arr(mesh.face_normal(fi));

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

            let dp1 = sub_f3(p1, p0);
            let dp2 = sub_f3(p2, p0);
            let du1 = u1[0] - u0[0];
            let dv1 = u1[1] - u0[1];
            let du2 = u2[0] - u0[0];
            let dv2 = u2[1] - u0[1];
            let uv_det = du1 * dv2 - du2 * dv1;
            let (e_u, e_v, g00, g01, g11, g_det) = if uv_det.abs() > 1e-12 {
                let eu = mul_f3(sub_f3(mul_f3(dp1, dv2), mul_f3(dp2, dv1)), 1.0 / uv_det);
                let ev = mul_f3(sub_f3(mul_f3(dp2, du1), mul_f3(dp1, du2)), 1.0 / uv_det);
                let g00 = dot_f3(eu, eu);
                let g01 = dot_f3(eu, ev);
                let g11 = dot_f3(ev, ev);
                let gdet = g00 * g11 - g01 * g01;
                (eu, ev, g00, g01, g11, gdet)
            } else {
                ([0.0; 3], [0.0; 3], 0.0, 0.0, 0.0, 0.0)
            };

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
            let tri_setup_idx = tri_setups.len() as u32;
            tri_setups.push(TriSetup {
                fi: fi as u32,
                vi: [vi0, vi1, vi2],
                p: [p0, p1, p2],
                n: [n0, n1, n2],
                t: [t0, t1, t2],
                handedness: t0[3],
                e_u,
                e_v,
                g00,
                g01,
                g11,
                g_det,
            });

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
                    covered[idx] = true;
                    let (cb0, cb1, cb2) = if inside_strict {
                        (b0.max(0.0), b1.max(0.0), b2.max(0.0))
                    } else {
                        let c0_c = b0.max(0.0);
                        let c1_c = b1.max(0.0);
                        let c2_c = b2.max(0.0);
                        let s = (c0_c + c1_c + c2_c).max(1e-6);
                        (c0_c / s, c1_c / s, c2_c / s)
                    };
                    winners[idx] = Some(RasterHit {
                        tri_idx: tri_setup_idx,
                        cb: [cb0, cb1, cb2],
                        u,
                        v,
                    });
                }
            }
        }
    }

    // Pass 2: Parallel row-partitioned shader evaluation + optional 4-tap normal finite differences
    let tex_step_m = (1.0 / params.texels_per_meter.max(16.0)).clamp(1e-4, 0.01);
    let const_height = compiled.has_constant_height();
    let n_threads = n_threads.clamp(1, 8);
    let rows_per_chunk = ((h + n_threads - 1) / n_threads).max(1);
    let chunk_px = rows_per_chunk * w;
    let chunk_rgba = chunk_px * 4;
    let has_emissive_atomic = std::sync::atomic::AtomicBool::new(false);
    let lobe_acc_mutex = std::sync::Mutex::new(([0.0f64; 14], 0u64));

    let uv_delta_for_world_step = |ts: &TriSetup, step: [f32; 3]| -> [f32; 2] {
        if ts.g_det.abs() <= 1e-16 {
            return [0.0, 0.0];
        }
        let r0 = dot_f3(step, ts.e_u);
        let r1 = dot_f3(step, ts.e_v);
        let inv = 1.0 / ts.g_det;
        [
            ((ts.g11 * r0 - ts.g01 * r1) * inv).clamp(-0.1, 0.1),
            ((-ts.g01 * r0 + ts.g00 * r1) * inv).clamp(-0.1, 0.1),
        ]
    };

    let (mesh_bbox_min, mesh_bbox_max) = if mesh.verts.is_empty() {
        ([0.0f32; 3], [1.0f32; 3])
    } else {
        let mut bmin = [f32::INFINITY; 3];
        let mut bmax = [f32::NEG_INFINITY; 3];
        for v in &mesh.verts {
            let p = f32_to_arr(*v);
            for k in 0..3 {
                bmin[k] = bmin[k].min(p[k]);
                bmax[k] = bmax[k].max(p[k]);
            }
        }
        (bmin, bmax)
    };

    std::thread::scope(|scope| {
        let win_chunks = winners.chunks(chunk_px);
        let alb_chunks = albedo.pixels.chunks_mut(chunk_rgba);
        let nrm_chunks = normal.pixels.chunks_mut(chunk_rgba);
        let orm_chunks = orm.pixels.chunks_mut(chunk_rgba);
        let h_chunks = height_map.pixels.chunks_mut(chunk_px);
        let ao_chunks = ao_map.pixels.chunks_mut(chunk_px);
        let op_chunks = opacity_map.pixels.chunks_mut(chunk_px);
        let em_chunks = emissive_buf.pixels.chunks_mut(chunk_rgba);

        for (win_c, (alb_c, (nrm_c, (orm_c, (h_c, (ao_c, (op_c, em_c))))))) in win_chunks.zip(
            alb_chunks.zip(
                nrm_chunks
                    .zip(orm_chunks.zip(h_chunks.zip(ao_chunks.zip(op_chunks.zip(em_chunks))))),
            ),
        ) {
            let tri_setups_ref = &tri_setups;
            let face_tags_ref = &face_tags;
            let face_mats_ref = &face_mats;
            let has_em_ref = &has_emissive_atomic;
            let lobe_acc_ref = &lobe_acc_mutex;

            scope.spawn(move || {
                let mut regs: Vec<ParamValue> = Vec::with_capacity(64);
                let mut regs_h: Vec<ParamValue> = Vec::with_capacity(64);
                let mut sample = SurfaceSample {
                    bbox_min: mesh_bbox_min,
                    bbox_max: mesh_bbox_max,
                    ..SurfaceSample::default()
                };
                let mut last_fi: u32 = u32::MAX;
                let mut local_emissive = false;
                let mut local_lobes = [0.0f64; 14];
                let mut local_lobe_count = 0u64;

                for (local_idx, hit_opt) in win_c.iter().enumerate() {
                    let Some(hit) = *hit_opt else {
                        continue;
                    };
                    let ts = &tri_setups_ref[hit.tri_idx as usize];
                    if ts.fi != last_fi {
                        last_fi = ts.fi;
                        sample.tags = face_tags_ref[ts.fi as usize].clone();
                        sample.mat_id = face_mats_ref[ts.fi as usize];
                    }

                    let [cb0, cb1, cb2] = hit.cb;
                    let [vi0, vi1, vi2] = ts.vi;
                    let pos = [
                        ts.p[0][0] * cb0 + ts.p[1][0] * cb1 + ts.p[2][0] * cb2,
                        ts.p[0][1] * cb0 + ts.p[1][1] * cb1 + ts.p[2][1] * cb2,
                        ts.p[0][2] * cb0 + ts.p[1][2] * cb1 + ts.p[2][2] * cb2,
                    ];
                    let n_vec = normalize_f3([
                        ts.n[0][0] * cb0 + ts.n[1][0] * cb1 + ts.n[2][0] * cb2,
                        ts.n[0][1] * cb0 + ts.n[1][1] * cb1 + ts.n[2][1] * cb2,
                        ts.n[0][2] * cb0 + ts.n[1][2] * cb1 + ts.n[2][2] * cb2,
                    ]);
                    let t_raw = [
                        ts.t[0][0] * cb0 + ts.t[1][0] * cb1 + ts.t[2][0] * cb2,
                        ts.t[0][1] * cb0 + ts.t[1][1] * cb1 + ts.t[2][1] * cb2,
                        ts.t[0][2] * cb0 + ts.t[1][2] * cb1 + ts.t[2][2] * cb2,
                    ];
                    let t_ortho = normalize_f3(sub_f3(t_raw, mul_f3(n_vec, dot_f3(n_vec, t_raw))));
                    let b_vec = normalize_f3(mul_f3(cross_f3(n_vec, t_ortho), ts.handedness));

                    sample.position_obj = pos;
                    sample.position_world = pos;
                    sample.normal = n_vec;
                    sample.tangent = t_ortho;
                    sample.bitangent = b_vec;
                    sample.uv = [hit.u, hit.v];
                    sample.barycentric = [cb0, cb1, cb2];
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
                    sample.thickness = (signals.thickness.get(vi0).copied().unwrap_or(1.0) * cb0
                        + signals.thickness.get(vi1).copied().unwrap_or(1.0) * cb1
                        + signals.thickness.get(vi2).copied().unwrap_or(1.0) * cb2)
                        .clamp(0.0, 1.0);
                    let bn0 = signals
                        .bent_normals
                        .get(vi0)
                        .copied()
                        .map(f32_to_arr)
                        .unwrap_or(n_vec);
                    let bn1 = signals
                        .bent_normals
                        .get(vi1)
                        .copied()
                        .map(f32_to_arr)
                        .unwrap_or(n_vec);
                    let bn2 = signals
                        .bent_normals
                        .get(vi2)
                        .copied()
                        .map(f32_to_arr)
                        .unwrap_or(n_vec);
                    sample.bent_normal = normalize_f3([
                        bn0[0] * cb0 + bn1[0] * cb1 + bn2[0] * cb2,
                        bn0[1] * cb0 + bn1[1] * cb1 + bn2[1] * cb2,
                        bn0[2] * cb0 + bn1[2] * cb1 + bn2[2] * cb2,
                    ]);

                    let ev = compiled.evaluate_into(&sample, &mut regs);
                    local_lobes[0] += ev.ior as f64;
                    local_lobes[1] += ev.subsurface_weight as f64;
                    local_lobes[2] += ev.transmission_weight as f64;
                    local_lobes[3] += ev.coat_weight as f64;
                    local_lobes[4] += ev.coat_roughness as f64;
                    local_lobes[5] += ev.sheen_weight as f64;
                    local_lobes[6] += ev.coat_ior as f64;
                    local_lobes[7] += ev.sheen_roughness as f64;
                    local_lobes[8] += ev.subsurface_scale as f64;
                    local_lobes[9] += ev.specular_ior_level as f64;
                    local_lobes[10] += ev.anisotropic as f64;
                    local_lobes[11] += ev.thin_film_thickness as f64;
                    local_lobes[12] += ev.thin_film_ior as f64;
                    local_lobes[13] += ev.transmission_dispersion as f64;
                    local_lobe_count += 1;
                    let px_off = local_idx * 4;
                    alb_c[px_off] = clamp_u8(linear_to_srgb(ev.base_color[0]));
                    alb_c[px_off + 1] = clamp_u8(linear_to_srgb(ev.base_color[1]));
                    alb_c[px_off + 2] = clamp_u8(linear_to_srgb(ev.base_color[2]));
                    alb_c[px_off + 3] = 255;

                    let a_u8 = clamp_u8(ev.opacity);
                    let ao_u8 = clamp_u8(ev.ao);
                    ao_c[local_idx] = ao_u8;
                    op_c[local_idx] = a_u8;
                    h_c[local_idx] = clamp_u8(ev.height);

                    orm_c[px_off] = ao_u8;
                    orm_c[px_off + 1] = clamp_u8(ev.roughness);
                    orm_c[px_off + 2] = clamp_u8(ev.metallic);
                    orm_c[px_off + 3] = 255;

                    if ev.emissive.iter().any(|&v| v > 1e-4) {
                        local_emissive = true;
                        em_c[px_off] = clamp_u8(linear_to_srgb(ev.emissive[0]));
                        em_c[px_off + 1] = clamp_u8(linear_to_srgb(ev.emissive[1]));
                        em_c[px_off + 2] = clamp_u8(linear_to_srgb(ev.emissive[2]));
                        em_c[px_off + 3] = 255;
                    } else {
                        em_c[px_off] = 0;
                        em_c[px_off + 1] = 0;
                        em_c[px_off + 2] = 0;
                        em_c[px_off + 3] = 255;
                    }

                    let mut n_ts = if let Some(n_ws) = ev.normal {
                        // Project world-space surface normal override into tangent space (MAT-08).
                        normalize_f3([
                            dot_f3(n_ws, t_ortho),
                            dot_f3(n_ws, b_vec),
                            dot_f3(n_ws, n_vec),
                        ])
                    } else {
                        [0.0, 0.0, 1.0]
                    };
                    if !const_height {
                        let t_step = mul_f3(t_ortho, tex_step_m);
                        let b_step = mul_f3(b_vec, tex_step_m);
                        let duv_t = uv_delta_for_world_step(ts, t_step);
                        let duv_b = uv_delta_for_world_step(ts, b_step);

                        let tp = add_f3(pos, t_step);
                        sample.position_obj = tp;
                        sample.position_world = tp;
                        sample.uv = [hit.u + duv_t[0], hit.v + duv_t[1]];
                        let h_tp = compiled.evaluate_height_into(&sample, &mut regs_h);

                        let tm = sub_f3(pos, t_step);
                        sample.position_obj = tm;
                        sample.position_world = tm;
                        sample.uv = [hit.u - duv_t[0], hit.v - duv_t[1]];
                        let h_tm = compiled.evaluate_height_into(&sample, &mut regs_h);

                        let bp = add_f3(pos, b_step);
                        sample.position_obj = bp;
                        sample.position_world = bp;
                        sample.uv = [hit.u + duv_b[0], hit.v + duv_b[1]];
                        let h_bp = compiled.evaluate_height_into(&sample, &mut regs_h);

                        let bm = sub_f3(pos, b_step);
                        sample.position_obj = bm;
                        sample.position_world = bm;
                        sample.uv = [hit.u - duv_b[0], hit.v - duv_b[1]];
                        let h_bm = compiled.evaluate_height_into(&sample, &mut regs_h);

                        let dh_dt = ((h_tp - h_tm) / (2.0 * tex_step_m)) * params.normal_strength;
                        let dh_db = ((h_bp - h_bm) / (2.0 * tex_step_m)) * params.normal_strength;
                        n_ts = normalize_f3([n_ts[0] - dh_dt, n_ts[1] - dh_db, n_ts[2]]);
                    }
                    nrm_c[px_off] = clamp_u8(n_ts[0] * 0.5 + 0.5);
                    nrm_c[px_off + 1] = clamp_u8(n_ts[1] * 0.5 + 0.5);
                    nrm_c[px_off + 2] = clamp_u8(n_ts[2] * 0.5 + 0.5);
                    nrm_c[px_off + 3] = 255;
                }

                if local_emissive {
                    has_em_ref.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                if local_lobe_count > 0 {
                    if let Ok(mut guard) = lobe_acc_ref.lock() {
                        for i in 0..14 {
                            guard.0[i] += local_lobes[i];
                        }
                        guard.1 += local_lobe_count;
                    }
                }
            });
        }
    });

    let has_emissive = has_emissive_atomic.load(std::sync::atomic::Ordering::Relaxed);

    let mip_levels = (res as f32).log2().floor() as u32;
    let pad = params
        .padding
        .max(1u32.checked_shl(mip_levels.min(4)).unwrap_or(8))
        .min(32);

    let dmap = DilationMap::new(&covered, res, res, Some(pad));
    dmap.apply_rgba_rgb_only(&mut albedo.pixels);
    dmap.apply_rgba_rgb_only(&mut normal.pixels);
    dmap.apply_rgba_rgb_only(&mut orm.pixels);
    dmap.apply(&mut height_map.pixels, 1);
    dmap.apply(&mut ao_map.pixels, 1);
    dmap.apply(&mut opacity_map.pixels, 1);
    if has_emissive {
        dmap.apply_rgba_rgb_only(&mut emissive_buf.pixels);
    }

    // Re-normalize every normal map texel (including dilated gutter & default pixels) and seal alphas
    for (i, &a) in opacity_map.pixels.iter().enumerate() {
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

    let surface_lobes = lobe_acc_mutex.into_inner().ok().and_then(|(sums, count)| {
        if count == 0 {
            None
        } else {
            let inv = 1.0 / count as f64;
            Some(SurfaceLobeSummary {
                ior: (sums[0] * inv) as f32,
                subsurface_weight: (sums[1] * inv) as f32,
                transmission_weight: (sums[2] * inv) as f32,
                coat_weight: (sums[3] * inv) as f32,
                coat_roughness: (sums[4] * inv) as f32,
                sheen_weight: (sums[5] * inv) as f32,
                coat_ior: (sums[6] * inv) as f32,
                sheen_roughness: (sums[7] * inv) as f32,
                subsurface_scale: (sums[8] * inv) as f32,
                specular_ior_level: (sums[9] * inv) as f32,
                anisotropic: (sums[10] * inv) as f32,
                thin_film_thickness: (sums[11] * inv) as f32,
                thin_film_ior: (sums[12] * inv) as f32,
                transmission_dispersion: (sums[13] * inv) as f32,
                transmission_dispersion_abbe_number: 20.0,
            })
        }
    });

    Ok(BakedMaterialMaps {
        albedo,
        normal,
        orm,
        emissive: has_emissive.then_some(emissive_buf),
        height_map: Some(height_map),
        ao_map: Some(ao_map),
        opacity_map: Some(opacity_map),
        thickness_map: None,
        bent_normal: None,
        position_map: None,
        id_map: None,
        width: res,
        height: res,
        target_texels_per_meter: params.texels_per_meter,
        corner_tangents,
        surface_lobes,
    })
}

/// Bakes a single Cycles-style pass (`Emit`, `Diffuse`, `Glossy`, `Transmission`,
/// `Subsurface`, `Combined`, `Ao`, `Normal`) filtered by `Direct`/`Indirect`/`Color` (`MAT-04`).
pub fn bake_material_pass(
    part_name: &str,
    mesh: &PolyMesh,
    signals: &VertexSurfaceSignals,
    compiled: &CompiledGraph,
    kind: BakePassType,
    filter: BakePassFilter,
    params: &BakeParams,
) -> Result<TextureRgba, String> {
    let base = bake_material(part_name, mesh, signals, compiled, params)?;
    if kind == BakePassType::Normal {
        return Ok(base.normal);
    }
    if kind == BakePassType::Ao {
        let mut out = TextureRgba::filled(base.width, base.height, [0, 0, 0, 0]);
        if let Some(ao_map) = &base.ao_map {
            for (i, &v) in ao_map.pixels.iter().enumerate() {
                out.pixels[i * 4] = v;
                out.pixels[i * 4 + 1] = v;
                out.pixels[i * 4 + 2] = v;
                out.pixels[i * 4 + 3] = 255;
            }
        }
        return Ok(out);
    }
    if kind == BakePassType::Emit {
        return Ok(base
            .emissive
            .unwrap_or_else(|| TextureRgba::filled(base.width, base.height, [0, 0, 0, 0])));
    }

    let w = base.width as usize;
    let h = base.height as usize;
    let mut out = TextureRgba::filled(base.width, base.height, [0, 0, 0, 0]);
    let lobes = base.surface_lobes.unwrap_or_default();
    let n_px = w * h;
    let indirect_map: Option<Vec<[f32; 3]>> = if filter.indirect {
        Some(compute_indirect_irradiance_map(mesh, &base, w, h))
    } else {
        None
    };
    let srgb_to_lin = |u: u8| -> f32 {
        let x = u as f32 / 255.0;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    let to_u8 = |v: f32| -> u8 { (v.clamp(0.0, 1.0) * 255.0).round() as u8 };
    for i in 0..n_px {
        let p = i * 4;
        let a = base.albedo.pixels[p + 3];
        if a == 0 {
            continue;
        }
        let alb = [
            srgb_to_lin(base.albedo.pixels[p]),
            srgb_to_lin(base.albedo.pixels[p + 1]),
            srgb_to_lin(base.albedo.pixels[p + 2]),
        ];
        let ao = base.orm.pixels[p] as f32 / 255.0;
        let rough = base.orm.pixels[p + 1] as f32 / 255.0;
        let met = base.orm.pixels[p + 2] as f32 / 255.0;
        let em = base
            .emissive
            .as_ref()
            .map(|e| [srgb_to_lin(e.pixels[p]), srgb_to_lin(e.pixels[p + 1]), srgb_to_lin(e.pixels[p + 2])])
            .unwrap_or([0.0; 3]);
        let direct_lum = if filter.direct { (0.35 + 0.65 * ao) * 0.72 } else { 0.0 };
        let indir = indirect_map.as_ref().map(|m| m[i]).unwrap_or([0.0; 3]);
        let ao_mod = 0.35 + 0.65 * ao;
        let light_rgb = [
            direct_lum + indir[0] * ao_mod,
            direct_lum + indir[1] * ao_mod,
            direct_lum + indir[2] * ao_mod,
        ];
        let has_light = filter.direct || filter.indirect;
        let col = match kind {
            BakePassType::Diffuse => {
                let diff_w = (1.0 - met) * (1.0 - lobes.transmission_weight).max(0.0);
                let c = if filter.color { alb } else { [1.0, 1.0, 1.0] };
                if has_light {
                    [c[0] * light_rgb[0] * diff_w, c[1] * light_rgb[1] * diff_w, c[2] * light_rgb[2] * diff_w]
                } else {
                    [c[0] * diff_w, c[1] * diff_w, c[2] * diff_w]
                }
            }
            BakePassType::Glossy => {
                let spec_w = (0.04 + 0.96 * met + 0.5 * lobes.coat_weight) * (1.0 - 0.5 * rough);
                let spec_c = if filter.color {
                    [
                        0.04 * (1.0 - met) + alb[0] * met,
                        0.04 * (1.0 - met) + alb[1] * met,
                        0.04 * (1.0 - met) + alb[2] * met,
                    ]
                } else {
                    [1.0, 1.0, 1.0]
                };
                if has_light {
                    [spec_c[0] * light_rgb[0] * spec_w, spec_c[1] * light_rgb[1] * spec_w, spec_c[2] * light_rgb[2] * spec_w]
                } else {
                    [spec_c[0] * spec_w, spec_c[1] * spec_w, spec_c[2] * spec_w]
                }
            }
            BakePassType::Transmission => {
                let tw = lobes.transmission_weight;
                let c = if filter.color { alb } else { [1.0, 1.0, 1.0] };
                if has_light {
                    [c[0] * light_rgb[0] * tw, c[1] * light_rgb[1] * tw, c[2] * light_rgb[2] * tw]
                } else {
                    [c[0] * tw, c[1] * tw, c[2] * tw]
                }
            }
            BakePassType::Subsurface => {
                let sw = lobes.subsurface_weight;
                let c = if filter.color { alb } else { [1.0, 1.0, 1.0] };
                if has_light {
                    [c[0] * light_rgb[0] * sw, c[1] * light_rgb[1] * sw, c[2] * light_rgb[2] * sw]
                } else {
                    [c[0] * sw, c[1] * sw, c[2] * sw]
                }
            }
            BakePassType::Combined => {
                let diff_w = (1.0 - met) * (1.0 - lobes.transmission_weight).max(0.0);
                let spec_w = (0.04 + 0.96 * met + 0.5 * lobes.coat_weight) * (1.0 - 0.5 * rough);
                let w_sum = diff_w + spec_w;
                [
                    alb[0] * light_rgb[0] * w_sum + em[0],
                    alb[1] * light_rgb[1] * w_sum + em[1],
                    alb[2] * light_rgb[2] * w_sum + em[2],
                ]
            }
            BakePassType::Emit | BakePassType::Ao | BakePassType::Normal => unreachable!(),
        };
        out.pixels[p] = to_u8(linear_to_srgb(col[0]));
        out.pixels[p + 1] = to_u8(linear_to_srgb(col[1]));
        out.pixels[p + 2] = to_u8(linear_to_srgb(col[2]));
        out.pixels[p + 3] = a;
    }
    Ok(out)
}

/// Traces 1-bounce cosine-weighted hemisphere rays against `MeshBvh` to gather
/// indirect color bleeding from facing surfaces (`MAT-04`).
fn compute_indirect_irradiance_map(
    mesh: &PolyMesh,
    base: &BakedMaterialMaps,
    w: usize,
    h: usize,
) -> Vec<[f32; 3]> {
    let n_px = w * h;
    let mut out = vec![[0.28f32; 3]; n_px];
    if mesh.faces.is_empty() || mesh.verts.is_empty() || w == 0 || h == 0 {
        return out;
    }
    let bvh = geometry::core::queries::bvh::MeshBvh::build(mesh);
    let mut texel_geo: Vec<Option<(Vec3, Vec3, usize)>> = vec![None; n_px];
    let mut tri_uvs: Vec<[[f32; 2]; 3]> = Vec::new();
    let mut face_tri_start: Vec<usize> = Vec::with_capacity(mesh.faces.len());

    for (fi, f) in mesh.faces.iter().enumerate() {
        face_tri_start.push(tri_uvs.len());
        let n = f.verts.len();
        if n < 3 {
            continue;
        }
        let fnrm = mesh.face_normal(fi);
        for k in 1..n - 1 {
            let uv0 = f.uvs.first().copied().unwrap_or([0.0, 0.0]);
            let uv1 = f.uvs.get(k).copied().unwrap_or([0.0, 0.0]);
            let uv2 = f.uvs.get(k + 1).copied().unwrap_or([0.0, 0.0]);
            tri_uvs.push([uv0, uv1, uv2]);

            let p0 = mesh.verts[f.verts[0]];
            let p1 = mesh.verts[f.verts[k]];
            let p2 = mesh.verts[f.verts[k + 1]];

            let min_u = uv0[0].min(uv1[0]).min(uv2[0]);
            let max_u = uv0[0].max(uv1[0]).max(uv2[0]);
            let min_v = uv0[1].min(uv1[1]).min(uv2[1]);
            let max_v = uv0[1].max(uv1[1]).max(uv2[1]);
            let x0 = ((min_u * w as f32).floor() as isize).clamp(0, w as isize - 1) as usize;
            let x1 = ((max_u * w as f32).ceil() as isize).clamp(0, w as isize - 1) as usize;
            let y0 = ((min_v * h as f32).floor() as isize).clamp(0, h as isize - 1) as usize;
            let y1 = ((max_v * h as f32).ceil() as isize).clamp(0, h as isize - 1) as usize;
            let denom = (uv1[1] - uv2[1]) * (uv0[0] - uv2[0]) + (uv2[0] - uv1[0]) * (uv0[1] - uv2[1]);
            if denom.abs() < 1e-10 {
                continue;
            }
            for py in y0..=y1 {
                let v = (py as f32 + 0.5) / h as f32;
                for px in x0..=x1 {
                    let u = (px as f32 + 0.5) / w as f32;
                    let w0 = ((uv1[1] - uv2[1]) * (u - uv2[0]) + (uv2[0] - uv1[0]) * (v - uv2[1])) / denom;
                    let w1 = ((uv2[1] - uv0[1]) * (u - uv2[0]) + (uv0[0] - uv2[0]) * (v - uv2[1])) / denom;
                    let w2 = 1.0 - w0 - w1;
                    if w0 >= -1e-3 && w1 >= -1e-3 && w2 >= -1e-3 {
                        let pos = p0 * w0 as f64 + p1 * w1 as f64 + p2 * w2 as f64;
                        texel_geo[py * w + px] = Some((pos, fnrm, fi));
                    }
                }
            }
        }
    }

    let srgb_to_lin = |u: u8| -> f32 {
        let x = u as f32 / 255.0;
        if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
    };
    let sample_rgba = |tex: &TextureRgba, uv: [f32; 2]| -> [f32; 3] {
        let sx = ((uv[0].clamp(0.0, 1.0) * (w - 1) as f32).round() as usize).min(w - 1);
        let sy = ((uv[1].clamp(0.0, 1.0) * (h - 1) as f32).round() as usize).min(h - 1);
        let idx = (sy * w + sx) * 4;
        [
            srgb_to_lin(tex.pixels[idx]),
            srgb_to_lin(tex.pixels[idx + 1]),
            srgb_to_lin(tex.pixels[idx + 2]),
        ]
    };

    const SAMPLES: usize = 16;
    for i in 0..n_px {
        let Some((pos, nrm, fi)) = texel_geo[i] else {
            continue;
        };
        if nrm.len_sq() < 1e-12 {
            continue;
        }
        let n = nrm.normalized();
        let up = if n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
        let t = up.cross(n).normalized();
        let b = n.cross(t);
        let origin = pos + n * 1e-4;
        let mut acc = [0.0f32; 3];
        for s in 0..SAMPLES {
            // R2 low-discrepancy sequence on [0, 1)^2 -> cosine-weighted hemisphere
            let u1 = ((s as f64 + 0.5) / SAMPLES as f64).clamp(0.001, 0.999);
            let u2 = (((s as f64) * 0.61803398875).fract()) * std::f64::consts::TAU;
            let r = u1.sqrt();
            let z = (1.0 - u1).sqrt();
            let dir = t * (r * u2.cos()) + b * (r * u2.sin()) + n * z;
            if let Some(hit) = bvh.intersect_closest_filtered(origin, dir, 1e-4, f64::INFINITY, |tri| tri.face != fi) {
                let uvs = bvh
                    .tri_by_id(hit.tri)
                    .map(|t| t.uvs)
                    .unwrap_or([[0.0; 2]; 3]);
                let w1 = hit.bary[0] as f32;
                let w2 = hit.bary[1] as f32;
                let w0 = 1.0 - w1 - w2;
                let huv = [
                    uvs[0][0] * w0 + uvs[1][0] * w1 + uvs[2][0] * w2,
                    uvs[0][1] * w0 + uvs[1][1] * w1 + uvs[2][1] * w2,
                ];
                let halbedo = sample_rgba(&base.albedo, huv);
                let hemiss = base
                    .emissive
                    .as_ref()
                    .map(|em| sample_rgba(em, huv))
                    .unwrap_or([0.0; 3]);
                acc[0] += halbedo[0] * 0.72 + hemiss[0];
                acc[1] += halbedo[1] * 0.72 + hemiss[1];
                acc[2] += halbedo[2] * 0.72 + hemiss[2];
            } else {
                acc[0] += 0.28;
                acc[1] += 0.28;
                acc[2] += 0.28;
            }
        }
        out[i] = [acc[0] / SAMPLES as f32, acc[1] / SAMPLES as f32, acc[2] / SAMPLES as f32];
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::MaterialGraph;
    use geometry::core::mesh::{Face, PolyMesh};
    use geometry::core::surface_signals::{compute_surface_signals, SurfaceSignalBudget};

    fn test_quad() -> PolyMesh {
        let mut quad = PolyMesh::new();
        let v0 = quad.add_vert(Vec3::new(0.0, 1.0, 0.0));
        let v1 = quad.add_vert(Vec3::new(1.0, 1.0, 0.0));
        let v2 = quad.add_vert(Vec3::new(1.0, 0.0, 0.0));
        let v3 = quad.add_vert(Vec3::new(0.0, 0.0, 0.0));
        let mut f = Face::new([v3, v2, v1, v0], 1, 1);
        f.uvs = vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        quad.faces.push(f);
        quad
    }

    fn test_compiled() -> CompiledGraph {
        // Height-varying graph so the parallel 4-tap normal path is exercised too.
        let graph_json = r#"{
      "version": 1,
      "params": {},
      "nodes": {
        "sx": { "op": "stretch", "axis": [0.0, 1.0, 0.0], "factor": 0.0 },
        "sxz": { "op": "stretch", "coord": "sx", "axis": [0.0, 0.0, 1.0], "factor": 0.0 },
        "w": { "op": "weave", "coord": "sxz", "freq_u": 4.0, "freq_v": 1.0, "ratio": 1.0, "depth": 1.0 },
        "h_scaled": { "op": "mul", "a": "w", "b": 0.024 }
      },
      "outputs": {
        "base_color": [0.7, 0.7, 0.7],
        "roughness": 0.5,
        "metallic": 0.0,
        "height": "h_scaled",
        "ao": 1.0
      }
    }"#;
        let g: MaterialGraph = serde_json::from_str(graph_json).unwrap();
        CompiledGraph::compile(&g, "bake_validation.quad").unwrap()
    }

    fn test_params() -> BakeParams {
        BakeParams {
            texels_per_meter: 512.0,
            min_res: 128,
            max_res: 128,
            padding: 8,
            normal_strength: 1.0,
        }
    }

    fn full_signals(mesh: &PolyMesh) -> VertexSurfaceSignals {
        compute_surface_signals(mesh, Vec3::Z, &SurfaceSignalBudget::default())
    }

    /// Regression: every per-vertex signal attribute must be length-validated up front.
    /// Truncating any one of them must produce a clear error naming the attribute,
    /// never a panic from index-based sampling during rasterization.
    #[test]
    fn bake_material_rejects_truncated_surface_signals() {
        let quad = test_quad();
        let compiled = test_compiled();
        let params = test_params();
        let vert_count = quad.verts.len();

        let truncations: [(&str, fn(&mut VertexSurfaceSignals)); 8] = [
            ("ao", |s| {
                s.ao.pop();
            }),
            ("axis_height", |s| {
                s.axis_height.pop();
            }),
            ("boundary_dist", |s| {
                s.boundary_dist.pop();
            }),
            ("curvature", |s| {
                s.curvature.pop();
            }),
            ("edge_wear", |s| {
                s.edge_wear.pop();
            }),
            ("vertex_normals", |s| {
                s.vertex_normals.pop();
            }),
            ("bent_normals", |s| {
                s.bent_normals.pop();
            }),
            ("thickness", |s| {
                s.thickness.pop();
            }),
        ];
        for (name, truncate) in truncations {
            let mut signals = full_signals(&quad);
            truncate(&mut signals);
            let err = bake_material("truncated", &quad, &signals, &compiled, &params)
                .expect_err("truncated signals must be rejected before rasterization");
            assert!(
                err.contains("[CHECK]")
                    && err.contains(name)
                    && err.contains(&format!("({})", vert_count - 1)),
                "{name}: error must name the attribute and the actual count, got: {err}"
            );
        }

        // Over-long arrays are equally invalid (the contract is exact-length).
        let mut signals = full_signals(&quad);
        signals.curvature.push(0.0);
        let err = bake_material("overlong", &quad, &signals, &compiled, &params)
            .expect_err("over-long signals must be rejected");
        assert!(err.contains("curvature"), "got: {err}");
    }

    /// Regression: parallel Pass-2 chunking must not change the baked result.
    /// The same inputs baked with 1 thread (serial) and 8 threads (parallel)
    /// must produce byte-identical maps.
    #[test]
    fn bake_material_serial_and_parallel_outputs_are_identical() {
        let quad = test_quad();
        let signals = full_signals(&quad);
        let compiled = test_compiled();
        let params = test_params();

        let serial =
            bake_material_with_threads("det", &quad, &signals, &compiled, &params, 1).unwrap();
        let parallel =
            bake_material_with_threads("det", &quad, &signals, &compiled, &params, 8).unwrap();

        assert_eq!(serial.width, parallel.width);
        assert_eq!(serial.height, parallel.height);
        assert_eq!(
            serial.albedo.pixels, parallel.albedo.pixels,
            "albedo differs serial vs parallel"
        );
        assert_eq!(
            serial.normal.pixels, parallel.normal.pixels,
            "normal differs serial vs parallel"
        );
        assert_eq!(
            serial.orm.pixels, parallel.orm.pixels,
            "orm differs serial vs parallel"
        );
        assert_eq!(
            serial.height_map.as_ref().map(|t| &t.pixels),
            parallel.height_map.as_ref().map(|t| &t.pixels),
            "height differs serial vs parallel"
        );
        assert_eq!(
            serial.ao_map.as_ref().map(|t| &t.pixels),
            parallel.ao_map.as_ref().map(|t| &t.pixels),
            "ao differs serial vs parallel"
        );
        assert_eq!(
            serial.opacity_map.as_ref().map(|t| &t.pixels),
            parallel.opacity_map.as_ref().map(|t| &t.pixels),
            "opacity differs serial vs parallel"
        );
        assert_eq!(
            serial.emissive.as_ref().map(|t| &t.pixels),
            parallel.emissive.as_ref().map(|t| &t.pixels),
            "emissive differs serial vs parallel"
        );
    }

    /// Regression: inverted resolution bounds must never panic `clamp`.
    /// `choose_bake_resolution` normalizes (max is the hard ceiling), so the
    /// result stays within the clamped maximum.
    #[test]
    fn choose_bake_resolution_tolerates_inverted_min_max() {
        let quad = test_quad();
        let inverted = BakeParams {
            texels_per_meter: 512.0,
            min_res: 2048,
            max_res: 128,
            padding: 8,
            normal_strength: 1.0,
        };
        assert_eq!(choose_bake_resolution(&quad, &inverted), 128);

        // Zero-ish bounds are clamped to the sane floor instead of panicking.
        let degenerate = BakeParams {
            min_res: 0,
            max_res: 0,
            ..inverted
        };
        assert_eq!(choose_bake_resolution(&quad, &degenerate), 64);
    }

    /// Regression: normal config resolution is unchanged by the bounds hardening.
    #[test]
    fn choose_bake_resolution_normal_config_unchanged() {
        let quad = test_quad();
        // 1x1 m quad with full UV coverage at 512 texels/m -> ideal 512 (pow2),
        // inside the default [128, 2048] window.
        assert_eq!(choose_bake_resolution(&quad, &BakeParams::default()), 512);
        // Fixed min == max config pins the resolution exactly.
        assert_eq!(choose_bake_resolution(&quad, &test_params()), 128);
    }

    /// Regression: `bake_material` rejects inverted params with a clear error
    /// instead of panicking inside `choose_bake_resolution`.
    #[test]
    fn bake_material_rejects_inverted_resolution_params() {
        let quad = test_quad();
        let signals = full_signals(&quad);
        let compiled = test_compiled();
        let inverted = BakeParams {
            min_res: 2048,
            max_res: 128,
            ..test_params()
        };
        let err = bake_material("inverted", &quad, &signals, &compiled, &inverted)
            .expect_err("inverted min/max_res must be rejected");
        assert!(
            err.contains("[CHECK]") && err.contains("min_res") && err.contains("max_res"),
            "got: {err}"
        );
    }

    #[test]
    fn mat03_procedural_textures_and_surface_lobe_summary() {
        use crate::ir::{
            CoordSpace, GaborType, NodeInput, NodeOp, OutputSlots, TextureColorOrFac, WaveDirection,
            WaveProfile, WaveType, MATERIAL_IR_VERSION,
        };
        use crate::compile_graph_wgsl;
        use std::collections::BTreeMap;

        let mut nodes = BTreeMap::new();
        nodes.insert(
            "chk".to_string(),
            NodeOp::CheckerTexture {
                coord: None,
                color1: NodeInput::Vec3([0.9, 0.1, 0.1]),
                color2: NodeInput::Vec3([0.1, 0.2, 0.9]),
                scale: 4.0,
                output: TextureColorOrFac::Color,
                space: CoordSpace::Uv,
            },
        );
        nodes.insert(
            "brk".to_string(),
            NodeOp::BrickTexture {
                coord: None,
                color1: NodeInput::Vec3([0.7, 0.3, 0.2]),
                color2: NodeInput::Vec3([0.5, 0.2, 0.1]),
                mortar: NodeInput::Vec3([0.05, 0.05, 0.05]),
                scale: 4.0,
                mortar_size: 0.04,
                mortar_smooth: 0.02,
                bias: 0.0,
                brick_width: 0.5,
                row_height: 0.25,
                offset: 0.5,
                offset_frequency: 2,
                squash: 1.0,
                squash_frequency: 2,
                output: TextureColorOrFac::Color,
                space: CoordSpace::Uv,
                seed: 7,
            },
        );
        nodes.insert(
            "wav".to_string(),
            NodeOp::WaveTexture {
                coord: None,
                wave_type: WaveType::Bands,
                direction: WaveDirection::X,
                wave_profile: WaveProfile::Sin,
                scale: 3.0,
                distortion: 1.5,
                detail: 2.0,
                detail_scale: 1.0,
                detail_roughness: 0.5,
                phase_offset: 0.0,
                space: CoordSpace::Uv,
                seed: 11,
            },
        );
        nodes.insert(
            "gab".to_string(),
            NodeOp::GaborTexture {
                coord: None,
                gabor_type: GaborType::Dim2,
                scale: 4.0,
                frequency: 2.0,
                anisotropy: 0.8,
                orientation: [1.0, 0.5, 0.0],
                space: CoordSpace::Uv,
                seed: 13,
            },
        );
        nodes.insert(
            "bsdf".to_string(),
            NodeOp::Principled {
                base_color: NodeInput::Node("brk".to_string()),
                metallic: Some(NodeInput::Scalar(0.1)),
                roughness: Some(NodeInput::Node("wav".to_string())),
                ior: Some(NodeInput::Scalar(1.45)),
                alpha: Some(NodeInput::Scalar(1.0)),
                normal: None,
                tangent: None,
                subsurface_weight: Some(NodeInput::Scalar(0.25)),
                subsurface_radius: None,
                subsurface_scale: None,
                specular_ior_level: None,
                anisotropic: None,
                transmission_weight: Some(NodeInput::Scalar(0.4)),
                coat_weight: Some(NodeInput::Scalar(0.6)),
                coat_roughness: Some(NodeInput::Scalar(0.08)),
                coat_ior: None,
                coat_tint: None,
                coat_normal: None,
                sheen_weight: Some(NodeInput::Scalar(0.15)),
                sheen_roughness: None,
                sheen_tint: None,
                diffuse_roughness: None,
                subsurface_ior: None,
                subsurface_anisotropy: None,
                specular_tint: None,
                anisotropic_rotation: None,
                transmission_roughness: None,
                transmission_dispersion: None,
                transmission_dispersion_scale: None,
                transmission_dispersion_abbe_number: None,
                thin_film_thickness: None,
                thin_film_ior: None,
                thin_walled: None,
                emission: None,
                emission_strength: None,
                weight: None,
            },
        );
        let graph = MaterialGraph {
            version: MATERIAL_IR_VERSION,
            params: BTreeMap::new(),
            nodes,
            outputs: OutputSlots {
                base_color: NodeInput::Node("bsdf".to_string()),
                roughness: NodeInput::Node("wav".to_string()),
                metallic: NodeInput::Scalar(0.1),
                height: NodeInput::Node("gab".to_string()),
                ao: NodeInput::Scalar(1.0),
                emissive: None,
                opacity: None,
                normal: None,
                aovs: BTreeMap::new(),
            },
            toon: None,
            bake_lighting_into_albedo: false,
            context: crate::ir::ShaderContext::Object,
            groups: BTreeMap::new(),
        };
        let compiled = crate::evaluator::CompiledGraph::compile(&graph, "mat03_test")
            .expect("MAT-03 procedural textures + Principled lobes must compile");
        let quad = test_quad();
        let signals = full_signals(&quad);
        let maps = bake_material("mat03", &quad, &signals, &compiled, &test_params())
            .expect("bake must succeed");
        let lobes = maps.surface_lobes.expect("surface lobes summary must be recorded");
        assert!((lobes.ior - 1.45).abs() < 1e-3);
        assert!((lobes.subsurface_weight - 0.25).abs() < 1e-3);
        assert!((lobes.transmission_weight - 0.4).abs() < 1e-3);
        assert!((lobes.coat_weight - 0.6).abs() < 1e-3);
        assert!((lobes.coat_roughness - 0.08).abs() < 1e-3);
        assert!((lobes.sheen_weight - 0.15).abs() < 1e-3);

        // WGSL codegen also covers CheckerTexture + BrickTexture.
        let mut wgsl_nodes = BTreeMap::new();
        wgsl_nodes.insert(
            "chk".to_string(),
            NodeOp::CheckerTexture {
                coord: None,
                color1: NodeInput::Vec3([0.9, 0.1, 0.1]),
                color2: NodeInput::Vec3([0.1, 0.2, 0.9]),
                scale: 4.0,
                output: TextureColorOrFac::Color,
                space: CoordSpace::Uv,
            },
        );
        wgsl_nodes.insert(
            "brk".to_string(),
            NodeOp::BrickTexture {
                coord: None,
                color1: NodeInput::Node("chk".to_string()),
                color2: NodeInput::Vec3([0.5, 0.2, 0.1]),
                mortar: NodeInput::Vec3([0.05, 0.05, 0.05]),
                scale: 4.0,
                mortar_size: 0.04,
                mortar_smooth: 0.02,
                bias: 0.0,
                brick_width: 0.5,
                row_height: 0.25,
                offset: 0.5,
                offset_frequency: 2,
                squash: 1.0,
                squash_frequency: 2,
                output: TextureColorOrFac::Color,
                space: CoordSpace::Uv,
                seed: 7,
            },
        );
        let wgsl_graph = MaterialGraph {
            version: MATERIAL_IR_VERSION,
            params: BTreeMap::new(),
            nodes: wgsl_nodes,
            outputs: OutputSlots {
                base_color: NodeInput::Node("brk".to_string()),
                roughness: NodeInput::Scalar(0.5),
                metallic: NodeInput::Scalar(0.0),
                height: NodeInput::Scalar(0.5),
                ao: NodeInput::Scalar(1.0),
                emissive: None,
                opacity: None,
                normal: None,
                aovs: BTreeMap::new(),
            },
            toon: None,
            bake_lighting_into_albedo: false,
            context: crate::ir::ShaderContext::Object,
            groups: BTreeMap::new(),
        };
        let wgsl = compile_graph_wgsl(&wgsl_graph).expect("Brick + Checker WGSL must compile");
        assert!(wgsl.contains("checker_fac") && wgsl.contains("brick_mortar_fac"));
    }

    #[test]
    fn mat03_mat07_env_texture_and_generated_bbox_normalize() {
        use crate::ir::{
            CoordSpace, EnvProjection, ImageTextureData, MaterialGraph, NodeInput, NodeOp,
            OutputSlots, TexCoordOutput, MATERIAL_IR_VERSION,
        };
        use std::collections::BTreeMap;
        let env_img = ImageTextureData {
            width: 2,
            height: 2,
            pixels: vec![
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 1.0, 0.0],
            ],
            ..Default::default()
        };
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "gen".to_string(),
            NodeOp::TextureCoordinate {
                output: TexCoordOutput::Generated,
            },
        );
        nodes.insert(
            "env".to_string(),
            NodeOp::EnvironmentTexture {
                image: env_img,
                coord: None,
                projection: EnvProjection::Equirectangular,
                space: CoordSpace::Object3d,
            },
        );
        let graph = MaterialGraph {
            version: MATERIAL_IR_VERSION,
            params: BTreeMap::new(),
            nodes,
            outputs: OutputSlots {
                base_color: NodeInput::Node("gen".to_string()),
                roughness: NodeInput::Scalar(0.5),
                metallic: NodeInput::Scalar(0.0),
                height: NodeInput::Scalar(0.5),
                ao: NodeInput::Scalar(1.0),
                emissive: Some(NodeInput::Node("env".to_string())),
                opacity: None,
                normal: None,
                aovs: BTreeMap::new(),
            },
            toon: None,
            bake_lighting_into_albedo: false,
            context: crate::ir::ShaderContext::Object,
            groups: BTreeMap::new(),
        };
        let cg = crate::evaluator::CompiledGraph::compile(&graph, "mat03_07").unwrap();
        let ev = cg.evaluate(&crate::evaluator::SurfaceSample {
            position_obj: [5.0, 0.0, -2.0],
            bbox_min: [-5.0, -1.0, -2.0],
            bbox_max: [5.0, 1.0, 2.0],
            incoming: [1.0, 0.0, 0.0],
            ..Default::default()
        });
        assert!((ev.base_color[0] - 1.0).abs() < 1e-5);
        assert!((ev.base_color[1] - 0.5).abs() < 1e-5);
        assert!((ev.base_color[2] - 0.0).abs() < 1e-5);
        assert!(ev.emissive.iter().all(|c| c.is_finite()));
    }

    #[test]
    fn mat01_mat07_full_34_principled_sockets_and_wireframe() {
        use crate::ir::MaterialGraph;
        let json = r#"{
          "version": 1,
          "params": {},
          "nodes": {
            "wf": { "op": "wireframe", "size_in_pixels": 2.0 },
            "pr": {
              "op": "principled",
              "base_color": [0.7, 0.3, 0.2],
              "diffuse_roughness": 0.35,
              "subsurface_ior": 1.38,
              "subsurface_anisotropy": 0.25,
              "specular_tint": [0.9, 0.8, 0.7],
              "anisotropic_rotation": 0.4,
              "coat_tint": [0.6, 0.7, 0.8],
              "coat_normal": [0.0, 0.0, 1.0],
              "transmission_roughness": 0.15,
              "transmission_dispersion": 0.1,
              "thin_film_thickness": 450.0,
              "thin_film_ior": 1.52,
              "thin_walled": 1.0,
              "weight": 0.85
            }
          },
          "outputs": { "base_color": "pr", "roughness": 0.4, "metallic": 0.0, "height": "wf", "ao": 1.0 }
        }"#;
        let graph: MaterialGraph = serde_json::from_str(json).expect("parse 34-socket Principled");
        let cg = crate::evaluator::CompiledGraph::compile(&graph, "mat01_34").unwrap();
        let ev_edge = cg.evaluate(&crate::evaluator::SurfaceSample {
            barycentric: [0.01, 0.49, 0.50],
            ..Default::default()
        });
        assert!((ev_edge.height - 1.0).abs() < 1e-5);
        assert!((ev_edge.diffuse_roughness - 0.35).abs() < 1e-5);
        assert!((ev_edge.subsurface_ior - 1.38).abs() < 1e-5);
        assert!((ev_edge.subsurface_anisotropy - 0.25).abs() < 1e-5);
        assert!((ev_edge.specular_tint[0] - 0.9).abs() < 1e-5);
        assert!((ev_edge.anisotropic_rotation - 0.4).abs() < 1e-5);
        assert!((ev_edge.coat_tint[2] - 0.8).abs() < 1e-5);
        assert_eq!(ev_edge.coat_normal, Some([0.0, 0.0, 1.0]));
        assert!((ev_edge.transmission_roughness - 0.15).abs() < 1e-5);
        assert!((ev_edge.transmission_dispersion - 0.1).abs() < 1e-5);
        assert!((ev_edge.thin_film_thickness - 450.0).abs() < 1e-5);
        assert!((ev_edge.thin_film_ior - 1.52).abs() < 1e-5);
        assert!(ev_edge.thin_walled);
        assert!((ev_edge.weight - 0.85).abs() < 1e-5);
        let ev_center = cg.evaluate(&crate::evaluator::SurfaceSample {
            barycentric: [0.33, 0.33, 0.34],
            ..Default::default()
        });
        assert!((ev_center.height - 0.0).abs() < 1e-5);
    }

    #[test]
    fn mat04_mat06_bake_pass_filter_and_external_image_loader() {
        use crate::ir::{ImageTextureData, MaterialGraph};

        let tmp_dir = std::env::temp_dir().join("aetheria_mat06_test");
        let _ = std::fs::create_dir_all(&tmp_dir);
        let tex_path = tmp_dir.join("tex_0003.png");
        let mut png_buf = image::RgbaImage::new(2, 2);
        for p in png_buf.pixels_mut() {
            *p = image::Rgba([200, 100, 50, 255]);
        }
        png_buf.save(&tex_path).expect("save temp PNG");

        let mut img_data = ImageTextureData {
            source_path: Some(tmp_dir.join("tex_$F4.png").to_string_lossy().into_owned()),
            ..Default::default()
        };
        img_data.load_from_source_path(Some(3)).expect("MAT-06 $F4 load");
        assert_eq!((img_data.width, img_data.height), (2, 2));
        assert_eq!(img_data.pixels.len(), 4);
        assert!(img_data.pixels[0][0] > img_data.pixels[0][1]);
        let _ = std::fs::remove_file(&tex_path);
        let _ = std::fs::remove_dir(&tmp_dir);

        let json = r#"{
          "version": 1,
          "params": {},
          "nodes": {
            "pr": {
              "op": "principled",
              "base_color": [0.8, 0.4, 0.2],
              "metallic": 0.2,
              "roughness": 0.3,
              "subsurface_weight": 0.5,
              "transmission_weight": 0.25,
              "emission": [0.1, 0.2, 0.3],
              "emission_strength": 1.0
            }
          },
          "outputs": { "base_color": "pr", "roughness": 0.3, "metallic": 0.2, "height": 0.5, "ao": 1.0, "emissive": "pr" }
        }"#;
        let graph: MaterialGraph = serde_json::from_str(json).expect("parse MAT-04 graph");
        let cg = crate::evaluator::CompiledGraph::compile(&graph, "mat04").unwrap();
        let quad = test_quad();
        let signals = full_signals(&quad);
        let params = test_params();
        let diff_direct = bake_material_pass(
            "mat04_dd",
            &quad,
            &signals,
            &cg,
            BakePassType::Diffuse,
            BakePassFilter { direct: true, indirect: false, color: true },
            &params,
        ).unwrap();
        let diff_indirect = bake_material_pass(
            "mat04_di",
            &quad,
            &signals,
            &cg,
            BakePassType::Diffuse,
            BakePassFilter { direct: false, indirect: true, color: true },
            &params,
        ).unwrap();
        let diff_color_only = bake_material_pass(
            "mat04_dc",
            &quad,
            &signals,
            &cg,
            BakePassType::Diffuse,
            BakePassFilter { direct: false, indirect: false, color: true },
            &params,
        ).unwrap();
        assert!(diff_direct.pixels[0] > diff_indirect.pixels[0]);
        assert!(diff_color_only.pixels[0] > diff_direct.pixels[0]);
    }

    #[test]
    fn mat04_indirect_pass_captures_color_bleeding_from_facing_emissive_wall() {
        // L-corner: white floor (u in [0, 0.45]) + red emissive wall (u in [0.55, 1.0]).
        let mut corner = PolyMesh::new();
        let f0 = corner.add_vert(Vec3::new(0.0, 0.0, 0.0));
        let f1 = corner.add_vert(Vec3::new(1.0, 0.0, 0.0));
        let f2 = corner.add_vert(Vec3::new(1.0, 1.0, 0.0));
        let f3 = corner.add_vert(Vec3::new(0.0, 1.0, 0.0));
        let mut floor = Face::new([f0, f1, f2, f3], 1, 1);
        floor.uvs = vec![[0.0, 0.0], [0.45, 0.0], [0.45, 1.0], [0.0, 1.0]];
        corner.faces.push(floor);

        let w0 = corner.add_vert(Vec3::new(0.0, 0.0, 0.0));
        let w1 = corner.add_vert(Vec3::new(0.0, 1.0, 0.0));
        let w2 = corner.add_vert(Vec3::new(0.0, 1.0, 1.0));
        let w3 = corner.add_vert(Vec3::new(0.0, 0.0, 1.0));
        let mut wall = Face::new([w0, w1, w2, w3], 1, 1);
        wall.uvs = vec![[0.55, 0.0], [1.0, 0.0], [1.0, 1.0], [0.55, 1.0]];
        corner.faces.push(wall);

        use crate::ir::{
            MaterialGraph, NodeInput, NodeOp, OutputSlots, TexCoordOutput, MATERIAL_IR_VERSION,
        };
        use std::collections::BTreeMap;
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "uv".to_string(),
            NodeOp::TextureCoordinate {
                output: TexCoordOutput::Uv,
            },
        );
        nodes.insert(
            "u".to_string(),
            NodeOp::SeparateXyz {
                input: NodeInput::Node("uv".to_string()),
                component: 0,
            },
        );
        nodes.insert(
            "is_wall".to_string(),
            NodeOp::Threshold {
                input: NodeInput::Node("u".to_string()),
                cutoff: 0.5,
                softness: 0.0,
            },
        );
        nodes.insert(
            "alb".to_string(),
            NodeOp::Mix {
                t: NodeInput::Node("is_wall".to_string()),
                a: NodeInput::Vec3([0.9, 0.9, 0.9]),
                b: NodeInput::Vec3([1.0, 0.05, 0.05]),
            },
        );
        nodes.insert(
            "em".to_string(),
            NodeOp::Mix {
                t: NodeInput::Node("is_wall".to_string()),
                a: NodeInput::Vec3([0.0, 0.0, 0.0]),
                b: NodeInput::Vec3([1.0, 0.0, 0.0]),
            },
        );
        let graph = MaterialGraph {
            version: MATERIAL_IR_VERSION,
            params: BTreeMap::new(),
            nodes,
            outputs: OutputSlots {
                base_color: NodeInput::Node("alb".to_string()),
                roughness: NodeInput::Scalar(0.8),
                metallic: NodeInput::Scalar(0.0),
                height: NodeInput::Scalar(0.5),
                ao: NodeInput::Scalar(1.0),
                emissive: Some(NodeInput::Node("em".to_string())),
                opacity: None,
                normal: None,
                aovs: BTreeMap::new(),
            },
            toon: None,
            bake_lighting_into_albedo: false,
            context: crate::ir::ShaderContext::Object,
            groups: BTreeMap::new(),
        };
        let cg = crate::evaluator::CompiledGraph::compile(&graph, "mat04_bleed").unwrap();
        let signals = full_signals(&corner);
        let mut params = test_params();
        params.min_res = 32;
        params.max_res = 32;
        let indirect = bake_material_pass(
            "mat04_bleed",
            &corner,
            &signals,
            &cg,
            BakePassType::Diffuse,
            BakePassFilter { direct: false, indirect: true, color: true },
            &params,
        )
        .unwrap();
        // Sample white floor texel close to the red wall (u ~ 0.1, v ~ 0.5).
        let sx = (0.10 * indirect.width as f32) as usize;
        let sy = (0.50 * indirect.height as f32) as usize;
        let idx = (sy * indirect.width as usize + sx) * 4;
        let (r, g, b) = (indirect.pixels[idx], indirect.pixels[idx + 1], indirect.pixels[idx + 2]);
        assert!(r > g + 15 && r > b + 15, "expected red indirect color bleeding on floor, got rgb=({r},{g},{b})");
    }

    #[test]
    fn mat06_exr_hdr_image_texture_loads_linear_values_above_one() {
        use exr::prelude::*;
        let tmp = std::env::temp_dir().join("aetheria_mat06_test.exr");
        write_rgba_file(&tmp, 2, 2, |x, y| {
            if x == 0 && y == 0 {
                (2.5f32, 0.5f32, 0.25f32, 0.8f32)
            } else {
                (0.1f32, 0.2f32, 0.3f32, 1.0f32)
            }
        })
        .unwrap();
        let mut img = crate::ir::ImageTextureData {
            source_path: Some(tmp.to_string_lossy().into_owned()),
            ..Default::default()
        };
        img.load_from_source_path(None).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!((img.width, img.height), (2, 2));
        assert!((img.pixels[0][0] - 2.5).abs() < 1e-3, "HDR >1.0 preserved: {:?}", img.pixels[0]);
        assert!((img.alpha[0] - 0.8).abs() < 1e-3, "alpha preserved: {}", img.alpha[0]);
    }
}
