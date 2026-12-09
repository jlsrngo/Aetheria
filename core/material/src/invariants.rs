//! Objective surface & bake invariant evaluator (`invariants.rs`).
//!
//! Mirrors `geometry::core::invariants::MeshInvariants`: quantifies G2 mesh-edge UV seams,
//! G3 texel density consistency, G4 tangent-space normal validity, G9 determinism hashes,
//! and G10 lack of baked lighting inside albedo.

use crate::bake::BakedMaterialMaps;
use crate::evaluator::{CompiledGraph, SurfaceSample};
use crate::image_buf::TextureRgba;
use geometry::core::mesh::PolyMesh;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct MaterialQualityReport {
    pub seam_edge_count: usize,
    pub mean_seam_ratio: f32,
    pub max_seam_ratio: f32,
    pub target_texels_per_meter: f32,
    pub median_texels_per_meter: f32,
    pub pct_tris_in_density_band: f32,
    pub pct_unit_normals: f32,
    pub albedo_ao_correlation: f32,
    pub albedo_hash: String,
    pub normal_hash: String,
    pub orm_hash: String,
    /// G11: All present optional auxiliary maps match `(width, height)` & expected byte lengths.
    pub g11_aux_maps_valid: bool,
    /// G12: Percentage of unit-length texels inside `bent_normal` when present.
    pub g12_pct_unit_bent_normals: Option<f32>,
}

fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn sample_bilinear_rgb(tex: &TextureRgba, uv: [f32; 2]) -> [f32; 3] {
    let w = tex.width.max(1) as f32;
    let h = tex.height.max(1) as f32;
    let fx = (uv[0].clamp(0.0, 1.0) * w - 0.5).clamp(0.0, w - 1.0);
    let fy = (uv[1].clamp(0.0, 1.0) * h - 0.5).clamp(0.0, h - 1.0);
    let x0 = fx.floor() as u32;
    let y0 = fy.floor() as u32;
    let x1 = (x0 + 1).min(tex.width - 1);
    let y1 = (y0 + 1).min(tex.height - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let c00 = tex.get(x0, y0);
    let c10 = tex.get(x1, y0);
    let c01 = tex.get(x0, y1);
    let c11 = tex.get(x1, y1);
    let mut out = [0.0f32; 3];
    for k in 0..3 {
        let a = c00[k] + (c10[k] - c00[k]) * tx;
        let b = c01[k] + (c11[k] - c01[k]) * tx;
        out[k] = a + (b - a) * ty;
    }
    out
}

fn rgb_dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dr = a[0] - b[0];
    let dg = a[1] - b[1];
    let db = a[2] - b[2];
    (dr * dr + dg * dg + db * db).sqrt()
}

fn median_local_gradient(tex: &TextureRgba) -> f32 {
    let mut grads = Vec::with_capacity((tex.width * tex.height) as usize);
    for y in 0..tex.height.saturating_sub(1) {
        for x in 0..tex.width.saturating_sub(1) {
            let c = tex.get(x, y);
            let cx = tex.get(x + 1, y);
            let cy = tex.get(x, y + 1);
            let g = 0.5
                * (rgb_dist([c[0], c[1], c[2]], [cx[0], cx[1], cx[2]])
                    + rgb_dist([c[0], c[1], c[2]], [cy[0], cy[1], cy[2]]));
            grads.push(g);
        }
    }
    let mut nz: Vec<f32> = grads.into_iter().filter(|&v| v > 2e-3).collect();
    if nz.is_empty() {
        return 0.01;
    }
    nz.sort_by(|a, b| a.total_cmp(b));
    nz[nz.len() / 2]
}

/// Evaluates G2, G3, G4 unit-length, G9 hashes, and G10 correlation for any baked mesh + maps.
pub fn evaluate_material_invariants(
    mesh: &PolyMesh,
    maps: &BakedMaterialMaps,
    compiled: Option<&CompiledGraph>,
) -> MaterialQualityReport {
    type EdgeUvMap = BTreeMap<(usize, usize), Vec<([f32; 2], [f32; 2])>>;
    // G2 mesh-edge seam discontinuity
    let mut edge_map: EdgeUvMap = BTreeMap::new();
    for f in &mesh.faces {
        if f.uvs.len() != f.verts.len() {
            continue;
        }
        let n = f.verts.len();
        for ci in 0..n {
            let a = f.verts[ci];
            let b = f.verts[(ci + 1) % n];
            let uva = f.uvs[ci];
            let uvb = f.uvs[(ci + 1) % n];
            let (key, u0, u1) = if a < b {
                ((a, b), uva, uvb)
            } else {
                ((b, a), uvb, uva)
            };
            edge_map.entry(key).or_default().push((u0, u1));
        }
    }

    let grad = median_local_gradient(&maps.albedo).max(1e-3);
    let mut seam_edges = 0usize;
    let mut ratios = Vec::new();
    let n_samples = 16usize;
    for entries in edge_map.values() {
        if entries.len() != 2 {
            continue;
        }
        let (a0, a1) = entries[0];
        let (b0, b1) = entries[1];
        if (a0[0] - b0[0]).hypot(a0[1] - b0[1]) < 1e-4
            && (a1[0] - b1[0]).hypot(a1[1] - b1[1]) < 1e-4
        {
            continue;
        }
        seam_edges += 1;
        for s in 0..n_samples {
            let t = (s as f32 + 0.5) / n_samples as f32;
            let ua = [a0[0] + (a1[0] - a0[0]) * t, a0[1] + (a1[1] - a0[1]) * t];
            let ub = [b0[0] + (b1[0] - b0[0]) * t, b0[1] + (b1[1] - b0[1]) * t];
            let diff = rgb_dist(
                sample_bilinear_rgb(&maps.albedo, ua),
                sample_bilinear_rgb(&maps.albedo, ub),
            );
            ratios.push(diff / grad);
        }
    }
    let (mean_seam_ratio, max_seam_ratio) = if ratios.is_empty() {
        (0.0, 0.0)
    } else {
        (
            ratios.iter().sum::<f32>() / ratios.len() as f32,
            ratios.iter().copied().fold(0.0f32, f32::max),
        )
    };

    // G3 texel density across mesh triangles
    let mut densities = Vec::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.uvs.len() != f.verts.len() {
            continue;
        }
        for [c0, c1, c2] in mesh.triangulate_face_corners(fi) {
            let p0 = mesh.verts[f.verts[c0]];
            let p1 = mesh.verts[f.verts[c1]];
            let p2 = mesh.verts[f.verts[c2]];
            let wa = 0.5 * (p1 - p0).cross(p2 - p0).len() as f32;
            if wa <= 1e-10 {
                continue;
            }
            let u0 = f.uvs[c0];
            let u1 = f.uvs[c1];
            let u2 = f.uvs[c2];
            let ua_px2 = 0.5
                * (((u1[0] - u0[0]) * maps.width as f32) * ((u2[1] - u0[1]) * maps.height as f32)
                    - ((u2[0] - u0[0]) * maps.width as f32)
                        * ((u1[1] - u0[1]) * maps.height as f32))
                    .abs();
            densities.push((ua_px2 / wa).sqrt());
        }
    }
    let (median_texels_per_meter, pct_tris_in_density_band) = if densities.is_empty() {
        (0.0, 0.0)
    } else {
        densities.sort_by(|a, b| a.total_cmp(b));
        let med = densities[densities.len() / 2];
        let lo = 0.5 * maps.target_texels_per_meter;
        let hi = 2.0 * maps.target_texels_per_meter;
        let ok = densities.iter().filter(|&&d| d >= lo && d <= hi).count();
        (med, (ok as f32 / densities.len() as f32) * 100.0)
    };

    // G4 unit-length normal validity
    let mut unit_ok = 0usize;
    let total_px = (maps.normal.width * maps.normal.height) as usize;
    for y in 0..maps.normal.height {
        for x in 0..maps.normal.width {
            let p = maps.normal.get(x, y);
            let nx = p[0] * 2.0 - 1.0;
            let ny = p[1] * 2.0 - 1.0;
            let nz = p[2] * 2.0 - 1.0;
            let len = (nx * nx + ny * ny + nz * nz).sqrt();
            if (len - 1.0).abs() <= 0.01 {
                unit_ok += 1;
            }
        }
    }
    let pct_unit_normals = (unit_ok as f32 / total_px.max(1) as f32) * 100.0;

    // G10 albedo-AO correlation probe when graph supplied
    let albedo_ao_correlation = if let Some(cg) = compiled {
        let mut ls = Vec::new();
        let mut aos = Vec::new();
        for i in 0..256 {
            let a = i as f32 / 255.0;
            let s = SurfaceSample {
                position_obj: [a - 0.5, 0.0, 0.25],
                uv: [a, 0.5],
                ao: a,
                ..SurfaceSample::default()
            };
            let ev = cg.evaluate(&s);
            let lum =
                0.2126 * ev.base_color[0] + 0.7152 * ev.base_color[1] + 0.0722 * ev.base_color[2];
            ls.push(lum);
            aos.push(ev.ao);
        }
        let n = ls.len() as f32;
        let ml = ls.iter().sum::<f32>() / n;
        let ma = aos.iter().sum::<f32>() / n;
        let mut cov = 0.0f32;
        let mut vl = 0.0f32;
        let mut va = 0.0f32;
        for i in 0..ls.len() {
            cov += (ls[i] - ml) * (aos[i] - ma);
            vl += (ls[i] - ml).powi(2);
            va += (aos[i] - ma).powi(2);
        }
        if vl > 1e-8 && va > 1e-8 {
            (cov / (vl.sqrt() * va.sqrt())).abs()
        } else {
            0.0
        }
    } else {
        0.0
    };

    let w = maps.width;
    let h = maps.height;
    let gray_ok = |g: &Option<crate::image_buf::TextureGray>| -> bool {
        match g {
            None => true,
            Some(t) => {
                t.width == w && t.height == h && t.pixels.len() == (w as usize) * (h as usize)
            }
        }
    };
    let rgba_ok = |r: &Option<TextureRgba>| -> bool {
        match r {
            None => true,
            Some(t) => {
                t.width == w && t.height == h && t.pixels.len() == (w as usize) * (h as usize) * 4
            }
        }
    };
    let g11_aux_maps_valid = gray_ok(&maps.height_map)
        && gray_ok(&maps.ao_map)
        && gray_ok(&maps.opacity_map)
        && gray_ok(&maps.thickness_map)
        && rgba_ok(&maps.bent_normal)
        && rgba_ok(&maps.position_map)
        && rgba_ok(&maps.id_map);

    let g12_pct_unit_bent_normals = maps.bent_normal.as_ref().map(|bn| {
        let mut ok = 0usize;
        let tot = (bn.width * bn.height) as usize;
        for y in 0..bn.height {
            for x in 0..bn.width {
                let p = bn.get(x, y);
                let x3 = p[0] * 2.0 - 1.0;
                let y3 = p[1] * 2.0 - 1.0;
                let z3 = p[2] * 2.0 - 1.0;
                let l = (x3 * x3 + y3 * y3 + z3 * z3).sqrt();
                if (l - 1.0).abs() <= 0.02 {
                    ok += 1;
                }
            }
        }
        (ok as f32 / tot.max(1) as f32) * 100.0
    });

    MaterialQualityReport {
        seam_edge_count: seam_edges,
        mean_seam_ratio,
        max_seam_ratio,
        target_texels_per_meter: maps.target_texels_per_meter,
        median_texels_per_meter,
        pct_tris_in_density_band,
        pct_unit_normals,
        albedo_ao_correlation,
        albedo_hash: fnv1a_hex(&maps.albedo.pixels),
        normal_hash: fnv1a_hex(&maps.normal.pixels),
        orm_hash: fnv1a_hex(&maps.orm.pixels),
        g11_aux_maps_valid,
        g12_pct_unit_bent_normals,
    }
}
