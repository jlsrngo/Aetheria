//! Prompt 33 M0 Pure-CPU Material Quality Probe (`core/material-core/examples/material_quality.rs`).
//!
//! Pure-CPU, deterministic, WASM-compatible metrics using only `forma-core` + `material-core`:
//! - G2 mesh-edge UV seam discontinuity metric on sphere, cylinder, and torus
//! - G3 LSCM texel density distribution metric
//! - G4 normal map & TBN convention probe
//! Writes `benchmarks/material-quality/baseline_cpu.json` when run with `--baseline`.

use forma_core::math::Vec3;
use forma_core::mesh::PolyMesh;
use forma_core::primitives::{make_cylinder, make_sphere, make_torus};
use forma_core::uv::{unwrap_lscm_with_policy, UvStats};
use forma_core::uv_policy::UvPolicy;
use material_core::{
    synthesize_strand_textures, synthesize_surface_maps, ProceduralSurfaceKind, StrandTextureParams,
    SurfaceMaterialSpec, TextureRgba,
};
use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::fs;
use std::path::Path;

fn fnv1a_bytes(bytes: &[u8]) -> String {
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
    let fx = (uv[0].clamp(0.0, 1.0) * (w - 1.0)).clamp(0.0, w - 1.0);
    let fy = (uv[1].clamp(0.0, 1.0) * (h - 1.0)).clamp(0.0, h - 1.0);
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
    for y in 0..(tex.height.saturating_sub(1)) {
        for x in 0..(tex.width.saturating_sub(1)) {
            let c = tex.get(x, y);
            let cx = tex.get(x + 1, y);
            let cy = tex.get(x, y + 1);
            let g = 0.5
                * (rgb_dist([c[0], c[1], c[2]], [cx[0], cx[1], cx[2]])
                    + rgb_dist([c[0], c[1], c[2]], [cy[0], cy[1], cy[2]]));
            grads.push(g);
        }
    }
    grads.sort_by(|a, b| a.total_cmp(b));
    if grads.is_empty() {
        return 1e-4;
    }
    let non_zero: Vec<f32> = grads.iter().copied().filter(|&v| v > 1e-4).collect();
    if non_zero.is_empty() {
        0.01
    } else {
        non_zero[non_zero.len() / 2]
    }
}

/// Apply cylindrical atan2 UVs matching `rigged_glb.rs` fallback for M0 baseline comparison.
fn apply_legacy_cylindrical_uvs(mesh: &mut PolyMesh) {
    if mesh.verts.is_empty() {
        return;
    }
    let mut mn = [f64::INFINITY; 3];
    let mut mx = [f64::NEG_INFINITY; 3];
    for v in &mesh.verts {
        mn[0] = mn[0].min(v.x);
        mn[1] = mn[1].min(v.y);
        mn[2] = mn[2].min(v.z);
        mx[0] = mx[0].max(v.x);
        mx[1] = mx[1].max(v.y);
        mx[2] = mx[2].max(v.z);
    }
    let cx = 0.5 * (mn[0] + mx[0]);
    let cy = 0.5 * (mn[1] + mx[1]);
    let span_z = (mx[2] - mn[2]).max(1e-5);
    for f in &mut mesh.faces {
        f.uvs = f
            .verts
            .iter()
            .map(|&vi| {
                let p = mesh.verts[vi];
                let ang = (p.x - cx).atan2(p.y - cy);
                let u = (ang / TAU + 0.5).clamp(0.002, 0.998) as f32;
                let v = (1.0 - (p.z - mn[2]) / span_z).clamp(0.002, 0.998) as f32;
                [u, v]
            })
            .collect();
    }
}

/// Measure G2 mesh-edge UV seam discontinuity across edges with split corner UVs.
fn measure_mesh_edge_seam_ratio(mesh: &PolyMesh, albedo: &TextureRgba) -> (usize, f32, f32) {
    let mut edge_map: BTreeMap<(usize, usize), Vec<(usize, [f32; 2], [f32; 2])>> = BTreeMap::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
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
            edge_map.entry(key).or_default().push((fi, u0, u1));
        }
    }

    let grad = median_local_gradient(albedo).max(1e-4);
    let n_samples = 16usize;
    let mut seam_edges = 0usize;
    let mut diffs = Vec::new();

    for entries in edge_map.values() {
        if entries.len() != 2 {
            continue;
        }
        let (_, a0, a1) = entries[0];
        let (_, b0, b1) = entries[1];
        let d0 = (a0[0] - b0[0]).hypot(a0[1] - b0[1]);
        let d1 = (a1[0] - b1[0]).hypot(a1[1] - b1[1]);
        if d0 < 1e-4 && d1 < 1e-4 {
            continue;
        }
        seam_edges += 1;
        for s in 0..n_samples {
            let t = (s as f32 + 0.5) / n_samples as f32;
            let ua = [a0[0] + (a1[0] - a0[0]) * t, a0[1] + (a1[1] - a0[1]) * t];
            let ub = [b0[0] + (b1[0] - b0[0]) * t, b0[1] + (b1[1] - b0[1]) * t];
            let ca = sample_bilinear_rgb(albedo, ua);
            let cb = sample_bilinear_rgb(albedo, ub);
            diffs.push(rgb_dist(ca, cb) / grad);
        }
    }
    if diffs.is_empty() {
        return (seam_edges, 0.0, 0.0);
    }
    let sum: f32 = diffs.iter().sum();
    let max_v = diffs.iter().copied().fold(0.0f32, f32::max);
    (seam_edges, sum / diffs.len() as f32, max_v)
}

/// Measure G3 texel density distribution vs target texels/meter.
fn measure_texel_density(mesh: &PolyMesh, tex_w: u32, tex_h: u32, target_tpm: f32) -> (f32, f32) {
    let mut densities = Vec::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.uvs.len() != f.verts.len() {
            continue;
        }
        let tris = mesh.triangulate_face_corners(fi);
        for [c0, c1, c2] in tris {
            let p0 = mesh.verts[f.verts[c0]];
            let p1 = mesh.verts[f.verts[c1]];
            let p2 = mesh.verts[f.verts[c2]];
            let world_area = 0.5 * (p1 - p0).cross(p2 - p0).len() as f32;
            if world_area <= 1e-10 {
                continue;
            }
            let u0 = f.uvs[c0];
            let u1 = f.uvs[c1];
            let u2 = f.uvs[c2];
            let uv_area_px2 = 0.5
                * (((u1[0] - u0[0]) * tex_w as f32) * ((u2[1] - u0[1]) * tex_h as f32)
                    - ((u2[0] - u0[0]) * tex_w as f32) * ((u1[1] - u0[1]) * tex_h as f32))
                    .abs();
            densities.push((uv_area_px2 / world_area).sqrt());
        }
    }
    if densities.is_empty() {
        return (0.0, 0.0);
    }
    densities.sort_by(|a, b| a.total_cmp(b));
    let median = densities[densities.len() / 2];
    let lo = 0.5 * target_tpm;
    let hi = 2.0 * target_tpm;
    let in_band = densities.iter().filter(|&&d| d >= lo && d <= hi).count();
    (median, (in_band as f32 / densities.len() as f32) * 100.0)
}

/// Measure G4 unit-length normal validity & analytical sine bump convention on a quad.
fn probe_legacy_normal_convention(size: u32) -> (f32, f32, f32) {
    let bundle = synthesize_surface_maps(
        &SurfaceMaterialSpec::new(ProceduralSurfaceKind::WoodGrain, [0.55, 0.38, 0.24]),
        size,
    );
    let ntex = bundle.normal.as_ref().expect("normal");
    let mut valid_len = 0usize;
    let total = (ntex.width * ntex.height) as usize;
    let mut sum_err_deg = 0.0f32;
    let mut max_err_deg = 0.0f32;

    // Reference analytical bump h(x, y) = 0.02 * sin(4*pi*x) -> n = normalize(-dh/dx, 0, 1)
    // Legacy procedural.rs outputs heightfield normals unrelated to analytical quad bump,
    // plus has toroidal wrap at edges — record both unit-length % and error vs analytical quad bump.
    let k = 4.0 * std::f32::consts::PI;
    let amp = 0.02f32;
    for y in 0..ntex.height {
        let _v = y as f32 / (ntex.height - 1) as f32;
        for x in 0..ntex.width {
            let u = x as f32 / (ntex.width - 1) as f32;
            let p = ntex.get(x, y);
            let nx = p[0] * 2.0 - 1.0;
            let ny = p[1] * 2.0 - 1.0;
            let nz = p[2] * 2.0 - 1.0;
            let len = (nx * nx + ny * ny + nz * nz).sqrt();
            if (len - 1.0).abs() <= 0.01 {
                valid_len += 1;
            }
            let dh_dx = amp * k * (k * u).cos();
            let an_len = (dh_dx * dh_dx + 1.0).sqrt();
            let ax = -dh_dx / an_len;
            let az = 1.0 / an_len;
            let dot = ((nx / len.max(1e-6)) * ax + (nz / len.max(1e-6)) * az).clamp(-1.0, 1.0);
            let err_deg = dot.acos().to_degrees();
            sum_err_deg += err_deg;
            max_err_deg = max_err_deg.max(err_deg);
        }
    }
    (
        (valid_len as f32 / total.max(1) as f32) * 100.0,
        sum_err_deg / total.max(1) as f32,
        max_err_deg,
    )
}

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let write_baseline = args.iter().any(|a| a == "--baseline");

    let kinds = [
        ("cloth_pleated", ProceduralSurfaceKind::ClothPleated),
        ("tunic_hem_trim", ProceduralSurfaceKind::TunicHemTrim),
        ("draped_cloak", ProceduralSurfaceKind::DrapedCloak),
        ("leather", ProceduralSurfaceKind::Leather),
        ("wood_grain", ProceduralSurfaceKind::WoodGrain),
        ("stone_marble", ProceduralSurfaceKind::StoneMarble),
        ("brushed_metal", ProceduralSurfaceKind::BrushedMetal),
        ("skin_matte", ProceduralSurfaceKind::SkinMatte),
        ("foliage", ProceduralSurfaceKind::Foliage),
    ];

    let mut sphere_lscm = make_sphere(0.25, 24, 16, 1);
    let _sphere_uv_stats: UvStats =
        unwrap_lscm_with_policy(&mut sphere_lscm, 45.0, 0.01, UvPolicy::baseline())
            .expect("sphere lscm");
    let mut cyl_lscm = make_cylinder(0.18, 0.50, 24, 2);
    let _ = unwrap_lscm_with_policy(&mut cyl_lscm, 45.0, 0.01, UvPolicy::baseline())
        .expect("cyl lscm");
    let mut torus_lscm = make_torus(0.25, 0.08, 24, 14, 3);
    let _ = unwrap_lscm_with_policy(&mut torus_lscm, 45.0, 0.01, UvPolicy::baseline())
        .expect("torus lscm");

    let mut sphere_cyl_uv = make_sphere(0.25, 24, 16, 4);
    apply_legacy_cylindrical_uvs(&mut sphere_cyl_uv);
    let mut cyl_cyl_uv = make_cylinder(0.18, 0.50, 24, 5);
    apply_legacy_cylindrical_uvs(&mut cyl_cyl_uv);
    let mut torus_cyl_uv = make_torus(0.25, 0.08, 24, 14, 6);
    apply_legacy_cylindrical_uvs(&mut torus_cyl_uv);

    let tex_size = 192u32;
    let target_tpm = 512.0f32;
    let mut g2_rows = Vec::new();
    let mut max_lscm_seam = 0.0f32;
    let mut max_cyl_seam = 0.0f32;

    for (name, kind) in kinds {
        let bundle = synthesize_surface_maps(&SurfaceMaterialSpec::new(kind, [0.42, 0.54, 0.46]), tex_size);
        let (_, l_s, _) = measure_mesh_edge_seam_ratio(&sphere_lscm, &bundle.albedo);
        let (_, l_c, _) = measure_mesh_edge_seam_ratio(&cyl_lscm, &bundle.albedo);
        let (_, l_t, _) = measure_mesh_edge_seam_ratio(&torus_lscm, &bundle.albedo);
        let (_, c_s, _) = measure_mesh_edge_seam_ratio(&sphere_cyl_uv, &bundle.albedo);
        let (_, c_c, _) = measure_mesh_edge_seam_ratio(&cyl_cyl_uv, &bundle.albedo);
        let (_, c_t, _) = measure_mesh_edge_seam_ratio(&torus_cyl_uv, &bundle.albedo);
        max_lscm_seam = max_lscm_seam.max(l_s).max(l_c).max(l_t);
        max_cyl_seam = max_cyl_seam.max(c_s).max(c_c).max(c_t);
        g2_rows.push(format!(
            "    \"{}\": {{\"lscm\": [{:.4}, {:.4}, {:.4}], \"cylindrical\": [{:.4}, {:.4}, {:.4}], \"hash\": \"{}\"}}",
            json_escape(name),
            l_s, l_c, l_t, c_s, c_c, c_t,
            fnv1a_bytes(&bundle.albedo.pixels)
        ));
    }
    let (strand_albedo, _) =
        synthesize_strand_textures(&StrandTextureParams::from_base_rgb([0.2, 0.3, 0.6]), tex_size);
    let (_, sl_s, _) = measure_mesh_edge_seam_ratio(&sphere_lscm, &strand_albedo);
    let (_, sl_c, _) = measure_mesh_edge_seam_ratio(&cyl_lscm, &strand_albedo);
    let (_, sl_t, _) = measure_mesh_edge_seam_ratio(&torus_lscm, &strand_albedo);
    let (_, sc_s, _) = measure_mesh_edge_seam_ratio(&sphere_cyl_uv, &strand_albedo);
    let (_, sc_c, _) = measure_mesh_edge_seam_ratio(&cyl_cyl_uv, &strand_albedo);
    let (_, sc_t, _) = measure_mesh_edge_seam_ratio(&torus_cyl_uv, &strand_albedo);
    max_lscm_seam = max_lscm_seam.max(sl_s).max(sl_c).max(sl_t);
    max_cyl_seam = max_cyl_seam.max(sc_s).max(sc_c).max(sc_t);
    g2_rows.push(format!(
        "    \"strand_tex\": {{\"lscm\": [{:.4}, {:.4}, {:.4}], \"cylindrical\": [{:.4}, {:.4}, {:.4}], \"hash\": \"{}\"}}",
        sl_s, sl_c, sl_t, sc_s, sc_c, sc_t,
        fnv1a_bytes(&strand_albedo.pixels)
    ));

    let (med_s, pct_s) = measure_texel_density(&sphere_lscm, 512, 512, target_tpm);
    let (med_c, pct_c) = measure_texel_density(&cyl_lscm, 512, 512, target_tpm);
    let (med_t, pct_t) = measure_texel_density(&torus_lscm, 512, 512, target_tpm);
    let (n_valid_pct, n_mean_err, n_max_err) = probe_legacy_normal_convention(192);
    let mut sphere_probe = Vec3::new(0.0, 0.0, 1.0);
    let _ = &mut sphere_probe;

    let json = format!(
        "{{\n  \"phase\": \"M0_cpu_baseline\",\n  \"texSizeLegacy\": {},\n  \"maxSeamRatioLscm\": {:.4},\n  \"maxSeamRatioCylindrical\": {:.4},\n  \"g2MeshEdgeSeam\": {{\n{}\n  }},\n  \"g3TexelDensityAt512\": {{\n    \"targetTpm\": {:.1},\n    \"sphere\": {{\"medianTpm\": {:.2}, \"pctInBand\": {:.2}}},\n    \"cylinder\": {{\"medianTpm\": {:.2}, \"pctInBand\": {:.2}}},\n    \"torus\": {{\"medianTpm\": {:.2}, \"pctInBand\": {:.2}}}\n  }},\n  \"g4LegacyNormalProbe\": {{\n    \"unitLengthPct\": {:.2},\n    \"meanAngleErrVsAnalyticalQuadDeg\": {:.2},\n    \"maxAngleErrVsAnalyticalQuadDeg\": {:.2}\n  }}\n}}\n",
        tex_size,
        max_lscm_seam,
        max_cyl_seam,
        g2_rows.join(",\n"),
        target_tpm,
        med_s, pct_s,
        med_c, pct_c,
        med_t, pct_t,
        n_valid_pct,
        n_mean_err,
        n_max_err,
    );

    println!("{json}");
    if write_baseline {
        let out_dir = Path::new("benchmarks/material-quality");
        fs::create_dir_all(out_dir).expect("create benchmarks/material-quality");
        fs::write(out_dir.join("baseline_cpu.json"), &json).expect("write baseline_cpu.json");
    }
}
