//! 10-map geometry & high-to-low raycast baker (`maps.rs`).
//!
//! Adapted from TextureCraft `crates/bake/src/map/{normal_curvature.rs, seam.rs, transfer.rs, ao.rs, thickness.rs}`
//! (MIT OR Apache-2.0, Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors)
//! onto `geometry::core::{bvh, uv_gbuffer, transfer}` (`PolyMesh` + `f64` BVH, WASM-safe).

use crate::image_buf::{
    clamp_u8, diffuse_f32_pull_push, DilationMap, TextureGray, TextureRgba,
};
use geometry::core::bvh::MeshBvh;
use geometry::core::math::Vec3;
use geometry::core::mesh::PolyMesh;
use geometry::core::transfer::{
    cage_reach, hemisphere_occlusion_and_bent_normal, splitmix64, thickness_at, transfer_surface,
    HemisphereSampleResult, TransferHit,
};
use geometry::core::uv_gbuffer::{
    compute_corner_tangents, extract_uv_seams, material_id_color, SurfacePoint, UvGBuffer, NO_TRI,
};

/// Supported baked geometry/transfer mesh map channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MeshMapKind {
    Normal,
    WorldNormal,
    Id,
    AmbientOcclusion,
    Curvature,
    Position,
    Thickness,
    Height,
    BentNormal,
    Opacity,
    SdfShadow,
    MatCap,
    /// K-MAT8 signed displacement along the low shading normal (normalized
    /// by max |height| over the bake, 0.5 = zero) — requires a high/cage mesh.
    Displacement,
    /// K-MAT8 vector displacement offsets (hit - low), encoded per component.
    VectorDisplacement,
}

/// K-MAT8 bake normal space (Blender `BakeType` Normal Space).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NormalSpace {
    #[default]
    Tangent,
    Object,
    World,
    /// Camera/view space via `MeshMapSettings::camera_basis` (right, up,
    /// backward rows); falls back to World when no basis is supplied.
    Camera,
}

/// K-MAT8 bake margin mode (Blender Margin type).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarginMode {
    /// Dilate by `padding` texels only (legacy behavior).
    #[default]
    AdjacentFaces,
    /// Extend: pull-push diffusion fills the whole atlas from covered texels.
    Extend,
}

impl MeshMapKind {
    pub const ALL: [MeshMapKind; 10] = [
        MeshMapKind::Normal,
        MeshMapKind::WorldNormal,
        MeshMapKind::Id,
        MeshMapKind::AmbientOcclusion,
        MeshMapKind::Curvature,
        MeshMapKind::Position,
        MeshMapKind::Thickness,
        MeshMapKind::Height,
        MeshMapKind::BentNormal,
        MeshMapKind::Opacity,
    ];
}

/// Configuration for [`bake_mesh_maps`].
#[derive(Debug, Clone)]
pub struct MeshMapSettings {
    pub resolution: u32,
    pub padding: u32,
    pub ao_rays: u32,
    pub thickness_rays: u32,
    pub ray_distance_scale: f32,
    pub curvature_details: f32,
    pub seam_intensity: f32,
    pub pull_push_diffusion: bool,
    pub max_frontal: f64,
    pub max_rear: f64,
    pub enabled: Vec<MeshMapKind>,
    /// K-MAT8 normal space for the Normal map.
    pub normal_space: NormalSpace,
    /// K-MAT8 per-axis normal sign flips (Blender Flip X/Y/Z toggles).
    pub normal_flip: [bool; 3],
    /// K-MAT8 camera basis rows (right, up, backward) for Camera-space normals.
    pub camera_basis: Option<[[f32; 3]; 3]>,
    /// K-MAT8 supersampling factor (1, 2 or 4): bake at res*factor, box-downsample.
    pub samples: u32,
    /// K-MAT8 margin mode.
    pub margin_mode: MarginMode,
}

impl Default for MeshMapSettings {
    fn default() -> Self {
        Self {
            resolution: 256,
            padding: 8,
            ao_rays: 32,
            thickness_rays: 24,
            ray_distance_scale: 0.5,
            curvature_details: 0.5,
            seam_intensity: 1.0,
            pull_push_diffusion: true,
            max_frontal: 0.0,
            max_rear: 0.0,
            enabled: MeshMapKind::ALL.to_vec(),
            normal_space: NormalSpace::Tangent,
            normal_flip: [false; 3],
            camera_basis: None,
            samples: 1,
            margin_mode: MarginMode::AdjacentFaces,
        }
    }
}

impl MeshMapSettings {
    #[inline]
    pub fn is_enabled(&self, kind: MeshMapKind) -> bool {
        self.enabled.contains(&kind)
    }
}

/// Bundle of baked mesh maps aligned to a shared UV layout (`width x height`).
#[derive(Debug, Clone)]
pub struct BakedMeshMaps {
    pub width: u32,
    pub height: u32,
    pub covered: Vec<bool>,
    pub normal: Option<TextureRgba>,
    pub world_normal: Option<TextureRgba>,
    pub id: Option<TextureRgba>,
    pub ao: Option<TextureGray>,
    pub curvature: Option<TextureGray>,
    pub position: Option<TextureRgba>,
    pub thickness: Option<TextureGray>,
    pub height_map: Option<TextureGray>,
    pub bent_normal: Option<TextureRgba>,
    pub opacity: Option<TextureGray>,
    pub sdf_shadow: Option<TextureGray>,
    pub matcap: Option<TextureRgba>,
    /// K-MAT8 displacement map (signed height normalized, 0.5 = zero).
    pub displacement: Option<TextureGray>,
    /// K-MAT8 vector displacement map (offsets encoded 0.5 = zero).
    pub vector_displacement: Option<TextureRgba>,
}

impl BakedMeshMaps {
    /// Returns any requested map normalized to an RGBA8 buffer (`TextureGray` expanded via `to_rgba`).
    pub fn get_rgba(&self, kind: MeshMapKind) -> Option<TextureRgba> {
        match kind {
            MeshMapKind::Normal => self.normal.clone(),
            MeshMapKind::WorldNormal => self.world_normal.clone(),
            MeshMapKind::Id => self.id.clone(),
            MeshMapKind::AmbientOcclusion => self.ao.as_ref().map(TextureGray::to_rgba),
            MeshMapKind::Curvature => self.curvature.as_ref().map(TextureGray::to_rgba),
            MeshMapKind::Position => self.position.clone(),
            MeshMapKind::Thickness => self.thickness.as_ref().map(TextureGray::to_rgba),
            MeshMapKind::Height => self.height_map.as_ref().map(TextureGray::to_rgba),
            MeshMapKind::BentNormal => self.bent_normal.clone(),
            MeshMapKind::Opacity => self.opacity.as_ref().map(TextureGray::to_rgba),
            MeshMapKind::SdfShadow => self.sdf_shadow.as_ref().map(TextureGray::to_rgba),
            MeshMapKind::MatCap => self.matcap.clone(),
            MeshMapKind::Displacement => self.displacement.as_ref().map(TextureGray::to_rgba),
            MeshMapKind::VectorDisplacement => self.vector_displacement.clone(),
        }
    }
}

/// Abstract ray/visibility tracer backend (defaulting to [`CpuBakeTracer`]).
pub trait BakeTracer {
    fn ao_and_bent_normal(
        &self,
        origin: Vec3,
        normal: Vec3,
        geo_normal: Vec3,
        rays: u32,
        d_max: f64,
        seed: u64,
    ) -> HemisphereSampleResult;

    fn thickness(
        &self,
        origin: Vec3,
        normal: Vec3,
        geo_normal: Vec3,
        rays: u32,
        d_max: f64,
        seed: u64,
    ) -> f32;

    fn transfer(
        &self,
        high: &PolyMesh,
        low_pt: &SurfacePoint,
        max_frontal: f64,
        max_rear: f64,
    ) -> Option<TransferHit>;
}

/// CPU BVH ray tracer backed by `geometry::core::bvh::MeshBvh`.
pub struct CpuBakeTracer<'a> {
    pub bvh: &'a MeshBvh,
}

impl<'a> CpuBakeTracer<'a> {
    pub fn new(bvh: &'a MeshBvh) -> Self {
        Self { bvh }
    }
}

impl BakeTracer for CpuBakeTracer<'_> {
    fn ao_and_bent_normal(
        &self,
        origin: Vec3,
        normal: Vec3,
        geo_normal: Vec3,
        rays: u32,
        d_max: f64,
        seed: u64,
    ) -> HemisphereSampleResult {
        hemisphere_occlusion_and_bent_normal(
            self.bvh, origin, normal, geo_normal, rays, d_max, seed,
        )
    }

    fn thickness(
        &self,
        origin: Vec3,
        normal: Vec3,
        geo_normal: Vec3,
        rays: u32,
        d_max: f64,
        seed: u64,
    ) -> f32 {
        thickness_at(self.bvh, origin, normal, geo_normal, rays, d_max, seed)
    }

    fn transfer(
        &self,
        high: &PolyMesh,
        low_pt: &SurfacePoint,
        max_frontal: f64,
        max_rear: f64,
    ) -> Option<TransferHit> {
        transfer_surface(high, self.bvh, low_pt, max_frontal, max_rear)
    }
}

#[inline]
fn world_to_tangent_opengl(n_ws: Vec3, low_tangent: [f64; 4], low_normal: Vec3) -> [f32; 3] {
    let n = low_normal.normalized();
    let t_raw = Vec3::new(low_tangent[0], low_tangent[1], low_tangent[2]);
    let mut t = t_raw - n * n.dot(t_raw);
    if t.len_sq() < 1e-12 {
        let ax = if n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
        t = ax.cross(n);
    }
    t = t.normalized();
    let b = n.cross(t).normalized() * low_tangent[3];
    let ts = Vec3::new(n_ws.dot(t), n_ws.dot(b), n_ws.dot(n)).normalized();
    [ts.x as f32, ts.y as f32, ts.z as f32]
}

fn per_vertex_face_reach(_mesh: &PolyMesh, vertex_reach: &[f64]) -> Vec<[f64; 2]> {
    // Average vertex reach at texels via face lookup; simpler & exact per triangle corner later.
    vertex_reach
        .iter()
        .map(|&r| [r, r])
        .collect::<Vec<[f64; 2]>>()
}

/// Computes curvature `[0..1]` (`0.5` flat, `>0.5` convex, `<0.5` concave) from baked world normals
/// along per-triangle surface UV derivative directions (TextureCraft `normal_curvature.rs`).
pub fn curvature_from_normal(
    world_normal_01: &[f32],
    gbuf: &UvGBuffer,
    mesh: &PolyMesh,
    details: f32,
) -> Vec<f32> {
    let w = gbuf.width as usize;
    let h = gbuf.height as usize;
    let total = w * h;
    let mut out = vec![0.5f32; total];
    if w == 0 || h == 0 || world_normal_01.len() < total * 3 {
        return out;
    }

    let n_tris = gbuf.tri_count();
    let mut dirs = vec![[Vec3::ZERO; 2]; n_tris];
    let scale_u = w as f32;
    let scale_v = h as f32;
    for (ti, slot) in dirs.iter_mut().enumerate() {
        let Some(([u0, u1, u2], [p0, p1, p2])) = gbuf.triangle_uvs(mesh, ti) else {
            continue;
        };
        let t0 = [u0[0] * scale_u, u0[1] * scale_v];
        let t1 = [u1[0] * scale_u, u1[1] * scale_v];
        let t2 = [u2[0] * scale_u, u2[1] * scale_v];
        let dp1 = p1 - p0;
        let dp2 = p2 - p0;
        let e1 = [t1[0] - t0[0], t1[1] - t0[1]];
        let e2 = [t2[0] - t0[0], t2[1] - t0[1]];
        let det = (e1[0] * e2[1] - e1[1] * e2[0]) as f64;
        if det.abs() < 1e-12 {
            continue;
        }
        let along_x = (dp1 * (e2[1] as f64) - dp2 * (e1[1] as f64)) * (1.0 / det);
        let along_y = (dp2 * (e1[0] as f64) - dp1 * (e2[0] as f64)) * (1.0 / det);
        let ax = if along_x.len_sq() > 1e-18 {
            along_x.normalized()
        } else {
            Vec3::ZERO
        };
        let ay = if along_y.len_sq() > 1e-18 {
            along_y.normalized()
        } else {
            Vec3::ZERO
        };
        *slot = [ax, ay];
    }

    let normal_at = |idx: usize| -> Vec3 {
        let b = idx * 3;
        Vec3::new(
            (world_normal_01[b] * 2.0 - 1.0) as f64,
            (world_normal_01[b + 1] * 2.0 - 1.0) as f64,
            (world_normal_01[b + 2] * 2.0 - 1.0) as f64,
        )
    };
    let neighbour = |idx: usize, dx: i32, dy: i32| -> Option<usize> {
        let x = (idx % w) as i32 + dx;
        let y = (idx / w) as i32 + dy;
        if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
            return None;
        }
        let ni = (y as usize) * w + (x as usize);
        (gbuf.covered.get(ni) == Some(&true)).then_some(ni)
    };

    let mut turn_x = vec![0.0f32; total];
    let mut turn_y = vec![0.0f32; total];
    for i in 0..total {
        if !gbuf.covered[i] {
            continue;
        }
        let ti = gbuf.tri[i];
        if ti == NO_TRI || (ti as usize) >= n_tris {
            continue;
        }
        let [dx_dir, dy_dir] = dirs[ti as usize];
        let cx = match (neighbour(i, 1, 0), neighbour(i, -1, 0)) {
            (Some(a), Some(b)) => (normal_at(a) - normal_at(b)) * 0.5,
            (Some(a), None) => normal_at(a) - normal_at(i),
            (None, Some(b)) => normal_at(i) - normal_at(b),
            (None, None) => Vec3::ZERO,
        };
        let cy = match (neighbour(i, 0, 1), neighbour(i, 0, -1)) {
            (Some(a), Some(b)) => (normal_at(a) - normal_at(b)) * 0.5,
            (Some(a), None) => normal_at(a) - normal_at(i),
            (None, Some(b)) => normal_at(i) - normal_at(b),
            (None, None) => Vec3::ZERO,
        };
        turn_x[i] = cx.dot(dx_dir) as f32;
        turn_y[i] = cy.dot(dy_dir) as f32;
    }

    let avg_along = |buf: &[f32], idx: usize, step: (i32, i32)| -> f32 {
        let mut w_sum = 2.0f32;
        let mut v_sum = buf[idx] * 2.0;
        if let Some(n) = neighbour(idx, step.0, step.1) {
            v_sum += buf[n];
            w_sum += 1.0;
        }
        if let Some(n) = neighbour(idx, -step.0, -step.1) {
            v_sum += buf[n];
            w_sum += 1.0;
        }
        v_sum / w_sum
    };

    let slope =
        3.0 * (w.min(h) as f32 / 2048.0).max(0.05) * 2.0f32.powf((details.clamp(0.0, 1.0) - 0.5) * 4.0);
    for i in 0..total {
        if !gbuf.covered[i] {
            continue;
        }
        let curv = avg_along(&turn_x, i, (0, 1)) + avg_along(&turn_y, i, (1, 0));
        out[i] = 0.5 + 0.5 * (2.0 * slope * curv).tanh();
    }
    out
}

/// Smooths scalar `0..1` map values across UV seam edges (TextureCraft `seam.rs`).
pub fn fix_uv_seams_f32(
    mesh: &PolyMesh,
    covered: &[bool],
    width: u32,
    height: u32,
    intensity: f32,
    values: &mut [f32],
) {
    if intensity <= 0.0 || width == 0 || height == 0 || values.len() < (width * height) as usize {
        return;
    }
    let seams = extract_uv_seams(mesh);
    if seams.is_empty() {
        return;
    }
    let wf = width as f32;
    let hf = height as f32;
    let source = values.to_vec();
    let texel = |u: f32, v: f32| -> Option<usize> {
        let x = (u * wf).floor() as i32;
        let y = (v * hf).floor() as i32;
        if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
            return None;
        }
        let idx = (y as usize) * (width as usize) + (x as usize);
        (covered.get(idx) == Some(&true)).then_some(idx)
    };

    let nudge_inward = |p: [f32; 2], interior: [f32; 2]| -> [f32; 2] {
        let dx = (interior[0] - p[0]) * wf;
        let dy = (interior[1] - p[1]) * hf;
        let len = dx.hypot(dy);
        if len > 1e-4 {
            [p[0] + (dx / len) * (0.75 / wf), p[1] + (dy / len) * (0.75 / hf)]
        } else {
            p
        }
    };

    for s in seams {
        let len_a = ((s.a_uv[1][0] - s.a_uv[0][0]) * wf).hypot((s.a_uv[1][1] - s.a_uv[0][1]) * hf);
        let len_b = ((s.b_uv[1][0] - s.b_uv[0][0]) * wf).hypot((s.b_uv[1][1] - s.b_uv[0][1]) * hf);
        let steps = len_a
            .max(len_b)
            .ceil()
            .clamp(1.0, width.max(height) as f32 * 2.0) as usize;
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let ua_edge = [
                s.a_uv[0][0] + (s.a_uv[1][0] - s.a_uv[0][0]) * t,
                s.a_uv[0][1] + (s.a_uv[1][1] - s.a_uv[0][1]) * t,
            ];
            let ub_edge = [
                s.b_uv[0][0] + (s.b_uv[1][0] - s.b_uv[0][0]) * t,
                s.b_uv[0][1] + (s.b_uv[1][1] - s.b_uv[0][1]) * t,
            ];
            let ua = nudge_inward(ua_edge, s.interior_a);
            let ub = nudge_inward(ub_edge, s.interior_b);
            if let (Some(ia), Some(ib)) = (
                texel(ua[0], ua[1]).or_else(|| texel(ua_edge[0], ua_edge[1])),
                texel(ub[0], ub[1]).or_else(|| texel(ub_edge[0], ub_edge[1])),
            ) {
                let va = source[ia];
                let vb = source[ib];
                let avg = 0.5 * (va + vb);
                values[ia] = va + (avg - va) * intensity;
                values[ib] = vb + (avg - vb) * intensity;
            }
        }
    }
}

/// Bakes up to all 10 mesh maps (`Normal`, `WorldNormal`, `Id`, `AmbientOcclusion`, `Curvature`,
/// `Position`, `Thickness`, `Height`, `BentNormal`, `Opacity`) onto `low` with optional high-poly transfer.
pub fn bake_mesh_maps(
    low: &PolyMesh,
    high: Option<&PolyMesh>,
    settings: &MeshMapSettings,
) -> Result<BakedMeshMaps, String> {
    bake_mesh_maps_supersampled(low, high, None, settings)
}

/// K-MAT8 bake with an explicit custom cage mesh: transfer rays target the
/// cage (Blender Custom Cage), falling back to `high` when no cage is given.
pub fn bake_mesh_maps_with_cage(
    low: &PolyMesh,
    high: Option<&PolyMesh>,
    cage: Option<&PolyMesh>,
    settings: &MeshMapSettings,
) -> Result<BakedMeshMaps, String> {
    bake_mesh_maps_supersampled(low, high, cage, settings)
}

fn bake_mesh_maps_supersampled(
    low: &PolyMesh,
    high: Option<&PolyMesh>,
    cage: Option<&PolyMesh>,
    settings: &MeshMapSettings,
) -> Result<BakedMeshMaps, String> {
    let factor = settings.samples.clamp(1, 4);
    if factor <= 1 {
        return bake_mesh_maps_inner(low, high, cage, settings);
    }
    let mut hi_settings = settings.clone();
    hi_settings.resolution = settings.resolution.saturating_mul(factor).min(4096);
    hi_settings.samples = 1;
    let maps = bake_mesh_maps_inner(low, high, cage, &hi_settings)?;
    Ok(downsample_maps(maps, factor))
}

/// Box-downsamples every map in a supersampled bake by `factor`.
fn downsample_maps(maps: BakedMeshMaps, factor: u32) -> BakedMeshMaps {
    let f = factor.max(1) as usize;
    if f == 1 {
        return maps;
    }
    let (ow, oh) = (maps.width as usize / f, maps.height as usize / f);
    let (iw, ih) = (maps.width as usize, maps.height as usize);
    let ds_rgba = |t: &TextureRgba| -> TextureRgba {
        let mut px = vec![0u8; ow * oh * 4];
        for y in 0..oh {
            for x in 0..ow {
                let mut acc = [0u32; 4];
                for dy in 0..f {
                    for dx in 0..f {
                        let i = ((y * f + dy) * iw + (x * f + dx)) * 4;
                        for c in 0..4 {
                            acc[c] += t.pixels[i + c] as u32;
                        }
                    }
                }
                let o = (y * ow + x) * 4;
                for c in 0..4 {
                    px[o + c] = (acc[c] / (f * f) as u32) as u8;
                }
            }
        }
        TextureRgba { width: ow as u32, height: oh as u32, pixels: px }
    };
    let ds_gray = |t: &TextureGray| -> TextureGray {
        let mut px = vec![0u8; ow * oh];
        for y in 0..oh {
            for x in 0..ow {
                let mut acc = 0u32;
                for dy in 0..f {
                    for dx in 0..f {
                        acc += t.pixels[(y * f + dy) * iw + (x * f + dx)] as u32;
                    }
                }
                px[y * ow + x] = (acc / (f * f) as u32) as u8;
            }
        }
        TextureGray { width: ow as u32, height: oh as u32, pixels: px }
    };
    let _ = ih;
    let mut covered = vec![false; ow * oh];
    for y in 0..oh {
        for x in 0..ow {
            covered[y * ow + x] = (0..f)
                .any(|dy| (0..f).any(|dx| maps.covered[(y * f + dy) * iw + x * f + dx]));
        }
    }
    BakedMeshMaps {
        width: ow as u32,
        height: oh as u32,
        covered,
        normal: maps.normal.as_ref().map(ds_rgba),
        world_normal: maps.world_normal.as_ref().map(ds_rgba),
        id: maps.id.as_ref().map(ds_rgba),
        ao: maps.ao.as_ref().map(ds_gray),
        curvature: maps.curvature.as_ref().map(ds_gray),
        position: maps.position.as_ref().map(ds_rgba),
        thickness: maps.thickness.as_ref().map(ds_gray),
        height_map: maps.height_map.as_ref().map(ds_gray),
        bent_normal: maps.bent_normal.as_ref().map(ds_rgba),
        opacity: maps.opacity.as_ref().map(ds_gray),
        sdf_shadow: maps.sdf_shadow.as_ref().map(ds_gray),
        matcap: maps.matcap.as_ref().map(ds_rgba),
        displacement: maps.displacement.as_ref().map(ds_gray),
        vector_displacement: maps.vector_displacement.as_ref().map(ds_rgba),
    }
}

fn bake_mesh_maps_inner(
    low: &PolyMesh,
    high: Option<&PolyMesh>,
    cage: Option<&PolyMesh>,
    settings: &MeshMapSettings,
) -> Result<BakedMeshMaps, String> {
    // K-MAT8: transfer source is the custom cage when given, else high mesh.
    let transfer_src = cage.or(high);
    if low.verts.is_empty() || low.faces.is_empty() {
        return Err("[CHECK] bake_mesh_maps: low-poly mesh is empty".into());
    }
    let res = settings.resolution.clamp(16, 2048);
    let w = res as usize;
    let h = res as usize;
    let total = w * h;

    let corner_normals = low.compute_corner_normals();
    let corner_tangents = compute_corner_tangents(low)?;
    let gbuf = UvGBuffer::build(low, None, res, res)?;

    let bb = low.aabb();
    let bmin = bb.min;
    let bsize = (bb.max - bb.min).max(Vec3::new(1e-6, 1e-6, 1e-6));
    let diag = bsize.len().max(1e-4);
    let ray_dist = diag * (settings.ray_distance_scale.max(0.05) as f64);

    let low_bvh = MeshBvh::build(low);
    let high_bvh_storage = transfer_src.map(MeshBvh::build);
    let active_bvh = high_bvh_storage.as_ref().unwrap_or(&low_bvh);
    let tracer = CpuBakeTracer::new(active_bvh);

    let need_ao = settings.is_enabled(MeshMapKind::AmbientOcclusion)
        || settings.is_enabled(MeshMapKind::BentNormal);
    let need_bent = settings.is_enabled(MeshMapKind::BentNormal);
    let need_thick = settings.is_enabled(MeshMapKind::Thickness);
    let need_curv = settings.is_enabled(MeshMapKind::Curvature);
    let need_sdf = settings.is_enabled(MeshMapKind::SdfShadow);
    let need_matcap = settings.is_enabled(MeshMapKind::MatCap);
    let need_wn = settings.is_enabled(MeshMapKind::WorldNormal) || need_curv || need_sdf;
    let need_norm = settings.is_enabled(MeshMapKind::Normal);
    let need_pos = settings.is_enabled(MeshMapKind::Position);
    let need_id = settings.is_enabled(MeshMapKind::Id);
    let need_height = settings.is_enabled(MeshMapKind::Height);
    let need_opacity = settings.is_enabled(MeshMapKind::Opacity);
    let need_disp = settings.is_enabled(MeshMapKind::Displacement);
    let need_vdisp = settings.is_enabled(MeshMapKind::VectorDisplacement);

    let vertex_reach = if let Some(hp) = transfer_src {
        cage_reach(low, hp, active_bvh)
    } else {
        Vec::new()
    };
    let reach = per_vertex_face_reach(low, &vertex_reach);
    let fallback_reach = diag * 0.02;

    let mut wn_f32 = vec![0.5f32; total * 3];
    let mut ts_f32 = vec![0.5f32; total * 3];
    let mut bent_f32 = vec![0.5f32; total * 3];
    let mut pos_f32 = vec![0.0f32; total * 3];
    let mut id_rgb = vec![0.0f32; total * 3];
    let mut ao_f32 = vec![1.0f32; total];
    let mut thick_f32 = vec![1.0f32; total];
    let mut height_f32 = vec![0.5f32; total];
    let mut max_abs_h = 1e-5f64;
    let mut raw_signed_h = vec![0.0f64; total];
    let mut disp_vec_f32 = vec![0.0f32; total * 3];
    let mut max_abs_disp = 1e-5f64;

    for i in 0..total {
        if !gbuf.covered[i] {
            continue;
        }
        let Some(low_pt) = gbuf.surface(low, &corner_normals, &corner_tangents, i) else {
            continue;
        };

        let mut trace_pt = low_pt;
        let mut transferred_from_high = false;
        if let Some(hp) = transfer_src {
            let interp_reach = gbuf
                .texel_corners_and_bary(low, i)
                .map(|([v0, v1, v2], [b0, b1, b2])| {
                    let r0 = reach.get(v0).map_or(fallback_reach, |r| r[0]);
                    let r1 = reach.get(v1).map_or(fallback_reach, |r| r[0]);
                    let r2 = reach.get(v2).map_or(fallback_reach, |r| r[0]);
                    (r0 * b0 + r1 * b1 + r2 * b2).max(1e-4)
                })
                .unwrap_or(fallback_reach);
            let f_reach = if settings.max_frontal > 0.0 {
                settings.max_frontal
            } else {
                interp_reach
            };
            let r_reach = if settings.max_rear > 0.0 {
                settings.max_rear
            } else {
                interp_reach
            };
            if let Some(hit) = tracer.transfer(hp, &low_pt, f_reach, r_reach) {
                trace_pt = hit.surface;
                transferred_from_high = true;
                if need_height || need_disp {
                    raw_signed_h[i] = hit.signed_height;
                    max_abs_h = max_abs_h.max(hit.signed_height.abs());
                }
                if need_vdisp {
                    let off = hit.surface.pos - low_pt.pos;
                    disp_vec_f32[i * 3] = off.x as f32;
                    disp_vec_f32[i * 3 + 1] = off.y as f32;
                    disp_vec_f32[i * 3 + 2] = off.z as f32;
                    max_abs_disp = max_abs_disp
                        .max(off.x.abs())
                        .max(off.y.abs())
                        .max(off.z.abs());
                }
            }
        }

        if need_wn || need_norm {
            let wn = trace_pt.shading_normal.normalized();
            wn_f32[i * 3] = wn.x as f32 * 0.5 + 0.5;
            wn_f32[i * 3 + 1] = wn.y as f32 * 0.5 + 0.5;
            wn_f32[i * 3 + 2] = wn.z as f32 * 0.5 + 0.5;
        }
        if need_norm {
            // K-MAT8 normal space + per-axis flip toggles (encoded space).
            let raw_n: [f32; 3] = match settings.normal_space {
                NormalSpace::Tangent => world_to_tangent_opengl(
                    trace_pt.shading_normal,
                    low_pt.tangent,
                    low_pt.shading_normal,
                ),
                NormalSpace::Object => {
                    let n = low_pt.shading_normal.normalized();
                    [n.x as f32, n.y as f32, n.z as f32]
                }
                NormalSpace::World => {
                    let n = trace_pt.shading_normal.normalized();
                    [n.x as f32, n.y as f32, n.z as f32]
                }
                NormalSpace::Camera => {
                    let n = trace_pt.shading_normal.normalized();
                    match settings.camera_basis {
                        Some(b) => [
                            (n.x * b[0][0] as f64 + n.y * b[0][1] as f64 + n.z * b[0][2] as f64) as f32,
                            (n.x * b[1][0] as f64 + n.y * b[1][1] as f64 + n.z * b[1][2] as f64) as f32,
                            (n.x * b[2][0] as f64 + n.y * b[2][1] as f64 + n.z * b[2][2] as f64) as f32,
                        ],
                        None => [n.x as f32, n.y as f32, n.z as f32],
                    }
                }
            };
            for c in 0..3 {
                let enc = raw_n[c] * 0.5 + 0.5;
                ts_f32[i * 3 + c] = if settings.normal_flip[c] { 1.0 - enc } else { enc };
            }
        }
        if need_pos {
            let p = trace_pt.pos;
            pos_f32[i * 3] = ((p.x - bmin.x) / bsize.x).clamp(0.0, 1.0) as f32;
            pos_f32[i * 3 + 1] = ((p.y - bmin.y) / bsize.y).clamp(0.0, 1.0) as f32;
            pos_f32[i * 3 + 2] = ((p.z - bmin.z) / bsize.z).clamp(0.0, 1.0) as f32;
        }
        if need_id {
            let mat_owner = if transferred_from_high {
                high.unwrap_or(low)
            } else {
                low
            };
            let mat = mat_owner.materials.get(trace_pt.mat_id as usize);
            let c = material_id_color(trace_pt.mat_id, mat);
            id_rgb[i * 3] = c[0];
            id_rgb[i * 3 + 1] = c[1];
            id_rgb[i * 3 + 2] = c[2];
        }
        let seed = splitmix64((i as u64).wrapping_add(0x9e37_79b9));
        if need_ao {
            let hr = tracer.ao_and_bent_normal(
                trace_pt.pos,
                trace_pt.shading_normal,
                trace_pt.geo_normal,
                settings.ao_rays,
                ray_dist,
                seed,
            );
            ao_f32[i] = hr.ao;
            if need_bent {
                bent_f32[i * 3] = hr.bent_normal.x as f32 * 0.5 + 0.5;
                bent_f32[i * 3 + 1] = hr.bent_normal.y as f32 * 0.5 + 0.5;
                bent_f32[i * 3 + 2] = hr.bent_normal.z as f32 * 0.5 + 0.5;
            }
        }
        if need_thick {
            thick_f32[i] = tracer.thickness(
                trace_pt.pos,
                trace_pt.shading_normal,
                trace_pt.geo_normal,
                settings.thickness_rays,
                ray_dist,
                seed ^ 0x5555_5555,
            );
        }
    }

    if (need_height || need_disp) && transfer_src.is_some() {
        for i in 0..total {
            if gbuf.covered[i] {
                height_f32[i] = ((raw_signed_h[i] / max_abs_h) * 0.5 + 0.5).clamp(0.0, 1.0) as f32;
            }
        }
    }
    let mut disp_f32 = vec![0.5f32; total];
    if need_disp && transfer_src.is_some() {
        for i in 0..total {
            if gbuf.covered[i] {
                disp_f32[i] = ((raw_signed_h[i] / max_abs_h) * 0.5 + 0.5).clamp(0.0, 1.0) as f32;
            }
        }
    }
    let mut vdisp_f32 = vec![0.5f32; total * 3];
    if need_vdisp {
        for i in 0..total {
            if gbuf.covered[i] {
                for c in 0..3 {
                    vdisp_f32[i * 3 + c] =
                        ((disp_vec_f32[i * 3 + c] as f64 / max_abs_disp) * 0.5 + 0.5).clamp(0.0, 1.0) as f32;
                }
            }
        }
    }

    let mut curv_f32 = if need_curv {
        curvature_from_normal(&wn_f32, &gbuf, low, settings.curvature_details)
    } else {
        vec![0.5f32; total]
    };

    if settings.seam_intensity > 0.0 {
        if need_curv {
            fix_uv_seams_f32(
                low,
                &gbuf.covered,
                res,
                res,
                settings.seam_intensity,
                &mut curv_f32,
            );
        }
        if need_ao {
            fix_uv_seams_f32(
                low,
                &gbuf.covered,
                res,
                res,
                settings.seam_intensity,
                &mut ao_f32,
            );
        }
    }

    let dmap = DilationMap::new(
        &gbuf.covered,
        res,
        res,
        (settings.padding > 0).then_some(settings.padding),
    );
    let dilated_covered: Vec<bool> = (0..total).map(|i| dmap.is_filled(i)).collect();

    // K-MAT8: Extend margin forces pull-push fill regardless of the legacy toggle.
    let use_pull_push = settings.pull_push_diffusion || settings.margin_mode == MarginMode::Extend;
    let finish_rgb = |mut buf: Vec<f32>, normalize_vec: bool| -> TextureRgba {
        dmap.apply(&mut buf, 3);
        if use_pull_push {
            diffuse_f32_pull_push(&mut buf, 3, w, h, &dilated_covered);
        }
        let mut pixels = vec![0u8; total * 4];
        for i in 0..total {
            let mut rgb = [buf[i * 3], buf[i * 3 + 1], buf[i * 3 + 2]];
            if normalize_vec {
                let x = rgb[0] * 2.0 - 1.0;
                let y = rgb[1] * 2.0 - 1.0;
                let z = rgb[2] * 2.0 - 1.0;
                let len = (x * x + y * y + z * z).sqrt();
                if len > 1e-4 {
                    rgb = [
                        x / len * 0.5 + 0.5,
                        y / len * 0.5 + 0.5,
                        z / len * 0.5 + 0.5,
                    ];
                } else {
                    rgb = [0.5, 0.5, 1.0];
                }
            }
            pixels[i * 4] = clamp_u8(rgb[0]);
            pixels[i * 4 + 1] = clamp_u8(rgb[1]);
            pixels[i * 4 + 2] = clamp_u8(rgb[2]);
            pixels[i * 4 + 3] = 255;
        }
        TextureRgba {
            width: res,
            height: res,
            pixels,
        }
    };

    let finish_gray = |mut buf: Vec<f32>| -> TextureGray {
        dmap.apply(&mut buf, 1);
        if use_pull_push {
            diffuse_f32_pull_push(&mut buf, 1, w, h, &dilated_covered);
        }
        TextureGray {
            width: res,
            height: res,
            pixels: buf.into_iter().map(clamp_u8).collect(),
        }
    };

    let sdf_shadow = need_sdf.then(|| {
        bake_anime_sdf_shadow_map(&gbuf.covered, &wn_f32, res, settings.padding)
    });
    let normal = settings
        .is_enabled(MeshMapKind::Normal)
        .then(|| finish_rgb(ts_f32, true));
    let world_normal = settings
        .is_enabled(MeshMapKind::WorldNormal)
        .then(|| finish_rgb(wn_f32, true));
    let id = need_id.then(|| finish_rgb(id_rgb, false));
    let ao = settings
        .is_enabled(MeshMapKind::AmbientOcclusion)
        .then(|| finish_gray(ao_f32));
    let curvature = need_curv.then(|| finish_gray(curv_f32));
    let position = need_pos.then(|| finish_rgb(pos_f32, false));
    let thickness = need_thick.then(|| finish_gray(thick_f32));
    let height_map = need_height.then(|| finish_gray(height_f32));
    let bent_normal = need_bent.then(|| finish_rgb(bent_f32, true));
    let opacity = need_opacity.then(|| TextureGray {
        width: res,
        height: res,
        pixels: gbuf
            .covered
            .iter()
            .map(|&c| if c { 255 } else { 0 })
            .collect(),
    });
    let matcap = need_matcap.then(|| {
        bake_anime_matcap_sphere(res, [0.4, 0.7, 0.55], [0.95, 0.90, 0.88], [0.72, 0.62, 0.68], [1.0, 0.96, 0.90], 24.0)
    });

    let displacement = need_disp.then(|| finish_gray(disp_f32));
    let vector_displacement = need_vdisp.then(|| finish_rgb(vdisp_f32, false));

    Ok(BakedMeshMaps {
        width: res,
        height: res,
        covered: gbuf.covered,
        normal,
        world_normal,
        id,
        ao,
        curvature,
        position,
        thickness,
        height_map,
        bent_normal,
        opacity,
        sdf_shadow,
        matcap,
        displacement,
        vector_displacement,
    })
}

/// K-MAT8 UDIM batch bake: bakes one tile-local map set per requested UDIM
/// tile by shifting the low mesh UVs into that tile's local [0,1] square.
pub fn bake_mesh_maps_udim(
    low: &PolyMesh,
    high: Option<&PolyMesh>,
    settings: &MeshMapSettings,
    tiles: &[u32],
) -> Result<std::collections::BTreeMap<u32, BakedMeshMaps>, String> {
    let mut out = std::collections::BTreeMap::new();
    for &tile in tiles {
        let d = tile as i32 - 1001;
        let (tu, tv) = (d.rem_euclid(10) as f64, d.div_euclid(10) as f64);
        let mut shifted = low.clone();
        for f in shifted.faces.iter_mut() {
            for uv in f.uvs.iter_mut() {
                uv[0] = (uv[0] as f64 - tu) as f32;
                uv[1] = (uv[1] as f64 - tv) as f32;
            }
        }
        let maps = bake_mesh_maps(&shifted, high, settings)?;
        out.insert(tile, maps);
    }
    Ok(out)
}

/// K-MAT8 bake target = vertex colors: samples baked albedo at each
/// vertex's corner UVs and averages per vertex (sRGB 0..1 RGBA).
pub fn vertex_colors_from_maps(
    mesh: &PolyMesh,
    maps: &crate::bake::BakedMaterialMaps,
) -> Vec<[f32; 4]> {
    let mut sums = vec![[0.0f32; 4]; mesh.verts.len()];
    let mut counts = vec![0u32; mesh.verts.len()];
    for f in &mesh.faces {
        if f.uvs.len() != f.verts.len() {
            continue;
        }
        for (ci, &gv) in f.verts.iter().enumerate() {
            if gv >= mesh.verts.len() {
                continue;
            }
            let uv = f.uvs[ci];
            let x = ((uv[0].clamp(0.0, 0.999_999)) * maps.width as f32) as u32;
            let y = ((uv[1].clamp(0.0, 0.999_999)) * maps.height as f32) as u32;
            let c = maps.albedo.get(x.min(maps.width.saturating_sub(1)), y.min(maps.height.saturating_sub(1)));
            for ch in 0..4 {
                sums[gv][ch] += c[ch];
            }
            counts[gv] += 1;
        }
    }
    sums.iter()
        .zip(counts.iter())
        .map(|(s, &n)| {
            if n == 0 {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                s.map(|v| v / n as f32)
            }
        })
        .collect()
}

/// K-MAT8 writes per-vertex colors into per-corner `Face::colors`.
pub fn write_vertex_colors(mesh: &mut PolyMesh, colors: &[[f32; 4]]) {
    for f in mesh.faces.iter_mut() {
        f.colors = f
            .verts
            .iter()
            .map(|&gv| colors.get(gv).copied().unwrap_or([1.0, 1.0, 1.0, 1.0]))
            .collect();
    }
}

/// Computes standard Mari/Blender UDIM tile ID (`1001 + tile_u + tile_v * 10`) for UV coordinate `(u, v)`.
pub fn udim_tile_for_uv(u: f32, v: f32) -> u32 {
    let tu = (u.floor() as i32).clamp(0, 9) as u32;
    let tv = (v.floor() as i32).clamp(0, 99) as u32;
    1001 + tu + tv * 10
}

/// Maps world UV `(u, v)` into `(udim_tile_id, [local_u, local_v])` in `[0, 1]^2`.
pub fn udim_local_uv(u: f32, v: f32) -> (u32, [f32; 2]) {
    let tile = udim_tile_for_uv(u, v);
    (tile, [(u - u.floor()).clamp(0.0, 1.0), (v - v.floor()).clamp(0.0, 1.0)])
}

/// Bakes a Smooth Anime directional SDF shadow threshold map over world normals (`[0..1]` encoded RGB)
/// across UV coverage (`covered`), storing smooth horizon sweep thresholds in `[0..255]`.
pub fn bake_anime_sdf_shadow_map(
    covered: &[bool],
    world_normals_encoded: &[f32],
    res: u32,
    padding: u32,
) -> TextureGray {
    let w = res as usize;
    let h = res as usize;
    let mut vals = vec![0.5f32; w * h];
    for (i, &cov) in covered.iter().enumerate() {
        if !cov || i * 3 + 2 >= world_normals_encoded.len() {
            continue;
        }
        let nx = world_normals_encoded[i * 3] * 2.0 - 1.0;
        let ny = world_normals_encoded[i * 3 + 1] * 2.0 - 1.0;
        let nz = world_normals_encoded[i * 3 + 2] * 2.0 - 1.0;
        let horiz = nx.hypot(nz).max(1e-5);
        // Signed transition threshold: center/front-lit = ~0.15, side terminator = ~0.5, back = ~0.95
        let facing = ny.clamp(-1.0f32, 1.0f32);
        let lat_bias = (nx / horiz).abs() * 0.25f32;
        let threshold = (0.5f32 - 0.35f32 * facing + lat_bias * 0.35f32).clamp(0.02f32, 0.98f32);
        vals[i] = threshold;
    }
    let dmap = DilationMap::new(covered, res, res, Some(padding.max(2)));
    dmap.apply(&mut vals, 1);
    TextureGray {
        width: res,
        height: res,
        pixels: vals.into_iter().map(clamp_u8).collect(),
    }
}

/// Bakes a smooth view-space normal MatCap sphere texture (`res x res` RGBA8) for Anime / Stylized lookdev.
pub fn bake_anime_matcap_sphere(
    res: u32,
    key_dir: [f32; 3],
    lit_color: [f32; 3],
    shadow_color: [f32; 3],
    rim_color: [f32; 3],
    spec_power: f32,
) -> TextureRgba {
    let n = res.clamp(32, 1024) as usize;
    let kl = (key_dir[0] * key_dir[0] + key_dir[1] * key_dir[1] + key_dir[2] * key_dir[2])
        .sqrt()
        .max(1e-5);
    let kd = [key_dir[0] / kl, key_dir[1] / kl, key_dir[2] / kl];
    let half_v = [kd[0], kd[1], kd[2] + 1.0];
    let hl = (half_v[0] * half_v[0] + half_v[1] * half_v[1] + half_v[2] * half_v[2])
        .sqrt()
        .max(1e-5);
    let hvec = [half_v[0] / hl, half_v[1] / hl, half_v[2] / hl];

    let mut pixels = vec![255u8; n * n * 4];
    for y in 0..n {
        let ny = 1.0 - ((y as f32 + 0.5) / n as f32) * 2.0;
        for x in 0..n {
            let nx = ((x as f32 + 0.5) / n as f32) * 2.0 - 1.0;
            let r2 = nx * nx + ny * ny;
            let nz = if r2 <= 1.0 { (1.0 - r2).sqrt() } else { 0.0 };
            let len = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-5);
            let (vx, vy, vz) = (nx / len, ny / len, nz / len);
            let ndotl = (vx * kd[0] + vy * kd[1] + vz * kd[2]).clamp(-1.0, 1.0);
            // Smooth 2-band anime cel ramp
            let ramp = ((ndotl - 0.05) / 0.14).clamp(0.0, 1.0);
            let band = ramp * ramp * (3.0 - 2.0 * ramp);
            let fresnel = (1.0 - vz.clamp(0.0, 1.0)).powf(3.5) * 0.45;
            let spec = (vx * hvec[0] + vy * hvec[1] + vz * hvec[2])
                .max(0.0)
                .powf(spec_power.max(2.0))
                * 0.35;

            let idx = (y * n + x) * 4;
            for c in 0..3 {
                let base = shadow_color[c] + (lit_color[c] - shadow_color[c]) * band;
                let out = (base + rim_color[c] * fresnel + spec).clamp(0.0, 1.0);
                pixels[idx + c] = clamp_u8(out);
            }
            pixels[idx + 3] = 255;
        }
    }
    TextureRgba {
        width: n as u32,
        height: n as u32,
        pixels,
    }
}

#[cfg(test)]
mod batch2_material_tests {
    use super::*;
    use crate::noise3d::{brick_2d, fbm_3d, gabor_2d, triplanar_sample_scalar, wave_3d};

    #[test]
    fn procedural_noises_triplanar_udim_and_anime_sdf_matcap_bake_cleanly() {
        assert!((0.0..=1.0).contains(&fbm_3d(3, 1.2, 2.3, 0.4, 4, 7)));
        assert!((0.0..=1.0).contains(&fbm_3d(4, 1.2, 2.3, 0.4, 4, 7)));
        assert!((0.0..=1.0).contains(&wave_3d(0.5, 0.25, 0.1, 2.0, 3, 11)));
        assert!((0.0..=1.0).contains(&gabor_2d(0.3, 0.7, 0.5, 1.5, 19)));
        assert_eq!(brick_2d(0.0, 0.0, 0.1, 3), 0.0);
        assert!(brick_2d(0.5, 0.5, 0.1, 3) > 0.3);

        let tp = triplanar_sample_scalar([0.4, 0.2, 0.8], [0.0, 1.0, 0.0], 4.0, |x, y, z| {
            fbm_3d(1, x, y, z, 3, 5)
        });
        assert!((0.0..=1.0).contains(&tp));

        assert_eq!(udim_tile_for_uv(0.5, 0.5), 1001);
        assert_eq!(udim_tile_for_uv(2.2, 1.4), 1013);
        let (tile, loc) = udim_local_uv(2.25, 1.75);
        assert_eq!(tile, 1013);
        assert!((loc[0] - 0.25).abs() < 1e-5 && (loc[1] - 0.75).abs() < 1e-5);

        let mc = bake_anime_matcap_sphere(
            64,
            [0.3, 0.6, 0.7],
            [0.95, 0.92, 0.9],
            [0.65, 0.55, 0.62],
            [1.0, 0.98, 0.9],
            20.0,
        );
        assert_eq!(mc.pixels.len(), 64 * 64 * 4);
    }

    #[test]
    fn kmot_mat8_bake_expansions() {
        use geometry::core::primitives::{make_box, make_sphere};
        use geometry::core::uv::unwrap_lscm;
        let mut low = make_sphere(0.5, 16, 12, 1);
        unwrap_lscm(&mut low, 66.0, 0.001).unwrap();
        let mut high = make_sphere(0.56, 20, 14, 1);
        unwrap_lscm(&mut high, 66.0, 0.001).unwrap();

        // Displacement kinds with high->low transfer.
        let mut settings = MeshMapSettings {
            resolution: 64,
            enabled: vec![MeshMapKind::Displacement, MeshMapKind::VectorDisplacement, MeshMapKind::Normal],
            ..Default::default()
        };
        let maps = bake_mesh_maps(&low, Some(&high), &settings).unwrap();
        let disp = maps.displacement.clone().expect("displacement baked");
        assert_eq!(disp.pixels.len(), 64 * 64);
        // Concentric spheres: signed height ~ +0.06 everywhere -> encoded > 0.5 for most covered texels.
        let covered_vals: Vec<u8> = maps
            .covered
            .iter()
            .zip(disp.pixels.iter())
            .filter(|(&c, _)| c)
            .map(|(_, &p)| p)
            .collect();
        assert!(!covered_vals.is_empty());
        let mean: f64 = covered_vals.iter().map(|&p| p as f64).sum::<f64>() / covered_vals.len() as f64;
        assert!(mean > 140.0, "concentric offset displacement must encode positive, mean byte {mean}");
        let vd = maps.vector_displacement.clone().expect("vector displacement baked");
        assert_eq!(vd.pixels.len(), 64 * 64 * 4);

        // Normal spaces differ: Object vs Tangent encodings must not be identical.
        settings.enabled = vec![MeshMapKind::Normal];
        settings.normal_space = NormalSpace::Tangent;
        let tangent_maps = bake_mesh_maps(&low, None, &settings).unwrap();
        settings.normal_space = NormalSpace::World;
        let world_maps = bake_mesh_maps(&low, None, &settings).unwrap();
        let t_norm = tangent_maps.normal.unwrap();
        let w_norm = world_maps.normal.unwrap();
        assert_ne!(t_norm.pixels, w_norm.pixels, "world vs tangent normal spaces must differ");

        // Supersampling: samples=2 output resolution returns to requested size.
        settings.samples = 2;
        settings.resolution = 32;
        let ss = bake_mesh_maps(&low, None, &settings).unwrap();
        assert_eq!(ss.width, 32);
        assert_eq!(ss.normal.unwrap().pixels.len(), 32 * 32 * 4);
        settings.samples = 1;
        settings.resolution = 64;

        // Custom cage = high sphere as cage only.
        let caged = bake_mesh_maps_with_cage(&low, None, Some(&high), &settings).unwrap();
        assert!(caged.normal.is_some());

        // UDIM batch: two tiles present with distinct covered sets.
        let mut udim_low = make_box(2.0, 2.0, 2.0, 1);
        unwrap_lscm(&mut udim_low, 66.0, 0.001).unwrap();
        // Shift half the faces' UVs into tile 1002 space for a two-tile bake.
        let half = udim_low.faces.len() / 2;
        for f in udim_low.faces.iter_mut().take(half) {
            for uv in f.uvs.iter_mut() {
                uv[0] += 1.0;
            }
        }
        let batch = bake_mesh_maps_udim(&udim_low, None, &settings, &[1001, 1002]).unwrap();
        assert_eq!(batch.len(), 2);
        let c1 = batch[&1001].covered.iter().filter(|&&c| c).count();
        let c2 = batch[&1002].covered.iter().filter(|&&c| c).count();
        assert!(c1 > 0 && c2 > 0, "both UDIM tiles must bake covered texels ({c1},{c2})");
    }
}
