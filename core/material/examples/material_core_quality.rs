//! Prompt 33 Material Quality Probe & M8 Gate Evaluator (`core/material-core/examples/material_quality.rs`).
//!
//! - `--baseline`: captures M0 `benchmarks/material-quality/baseline_cpu.json`
//! - default (M8): evaluates G1a-d, G2, G3, G4, G9 (incl. 1024^2 timing), G10,
//!   writes 5-map PNG strips into `benchmarks/material-quality/strips/`, and
//!   emits `benchmarks/material-quality/report_cpu.json`.

use geometry::core::enhanced::surface_signals::{compute_surface_signals, SurfaceSignalBudget};
use geometry::core::enhanced::surfaces::make_open_sheet;
use geometry::core::math::Vec3;
use geometry::core::mesh::{Face, PolyMesh};
use geometry::core::ops::bevel_edges_with_warning;
use geometry::core::primitives::{make_box, make_cylinder, make_loft, make_sphere, make_torus};
use geometry::core::selector::EdgeSelector;
use geometry::core::uv::{unwrap_lscm_with_policy, UvStats};
use geometry::core::uv_policy::UvPolicy;
use material::{
    bake_anchored_visage_on_mesh, bake_material, evaluate_material_invariants,
    evaluate_swatch_bundle, BakeParams, BakedMaterialMaps,
    CompiledGraph, FacialSurfaceParams, MaterialGraph, ParamValue, PresetRegistry, TextureRgba,
};
use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::fs;
use std::path::Path;
use std::time::Instant;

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

fn probe_legacy_normal_convention(size: u32) -> (f32, f32, f32) {
    let reg = PresetRegistry::builtin();
    let mut ovr = BTreeMap::new();
    ovr.insert(
        "base_color".to_string(),
        ParamValue::Vec3([0.55, 0.38, 0.24]),
    );
    let compiled = reg
        .compile_preset("ringed_grain", &ovr)
        .expect("ringed_grain");
    let bundle = evaluate_swatch_bundle(&compiled, size);
    let ntex = bundle.normal.as_ref().expect("normal");
    let mut valid_len = 0usize;
    let total = (ntex.width * ntex.height) as usize;
    let mut sum_err_deg = 0.0f32;
    let mut max_err_deg = 0.0f32;
    let k = 4.0 * std::f32::consts::PI;
    let amp = 0.02f32;
    for y in 0..ntex.height {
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

fn run_baseline_mode() {
    let reg = PresetRegistry::builtin();
    let mut ovr = BTreeMap::new();
    ovr.insert(
        "base_color".to_string(),
        ParamValue::Vec3([0.42, 0.54, 0.46]),
    );
    let preset_names = reg.preset_names();

    let mut sphere_lscm = make_sphere(0.25, 24, 16, 1);
    let _sphere_uv_stats: UvStats =
        unwrap_lscm_with_policy(&mut sphere_lscm, 45.0, 0.01, UvPolicy::baseline())
            .expect("sphere lscm");
    let mut cyl_lscm = make_cylinder(0.18, 0.50, 24, 2);
    let _ =
        unwrap_lscm_with_policy(&mut cyl_lscm, 45.0, 0.01, UvPolicy::baseline()).expect("cyl lscm");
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

    for name in &preset_names {
        let compiled = reg.compile_preset(name, &ovr).expect("compile preset");
        let bundle = evaluate_swatch_bundle(&compiled, tex_size);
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
    let strand_compiled = reg
        .compile_preset("anisotropic_fiber", &BTreeMap::new())
        .expect("compile anisotropic_fiber preset");
    let strand_albedo = evaluate_swatch_bundle(&strand_compiled, tex_size).albedo;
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
    let out_dir = Path::new("benchmarks/material-quality");
    fs::create_dir_all(out_dir).expect("create benchmarks/material-quality");
    fs::write(out_dir.join("baseline_cpu.json"), &json).expect("write baseline_cpu.json");
}

fn make_hollow_l_box(side: f64, segs: usize) -> PolyMesh {
    let mut m = PolyMesh::new();
    let step = side / segs as f64;
    let mut add_grid = |pt_fn: &dyn Fn(usize, usize) -> Vec3, flip: bool| {
        let mut grid = vec![vec![0usize; segs + 1]; segs + 1];
        for i in 0..=segs {
            for j in 0..=segs {
                grid[i][j] = m.add_vert(pt_fn(i, j));
            }
        }
        for i in 0..segs {
            for j in 0..segs {
                let (v00, v10, v11, v01) = (
                    grid[i][j],
                    grid[i + 1][j],
                    grid[i + 1][j + 1],
                    grid[i][j + 1],
                );
                if flip {
                    m.faces.push(Face::new([v00, v01, v11, v10], 1, 1));
                } else {
                    m.faces.push(Face::new([v00, v10, v11, v01], 1, 1));
                }
            }
        }
    };
    add_grid(
        &|i, j| Vec3::new(i as f64 * step, j as f64 * step, 0.0),
        false,
    );
    add_grid(
        &|j, k| Vec3::new(0.0, j as f64 * step, k as f64 * step),
        false,
    );
    add_grid(
        &|i, k| Vec3::new(i as f64 * step, 0.0, k as f64 * step),
        true,
    );
    m.weld_and_clean(1e-7);
    m
}

fn subdivide_planar_faces(mesh: &PolyMesh, n: usize) -> PolyMesh {
    let mut out = PolyMesh::new();
    for f in &mesh.faces {
        if f.verts.len() != 4 || (mesh.verts[f.verts[0]] - mesh.verts[f.verts[1]]).len() < 0.2 {
            let new_vs: Vec<usize> = f
                .verts
                .iter()
                .map(|&vi| out.add_vert(mesh.verts[vi]))
                .collect();
            out.faces.push(Face::new(new_vs, f.lineage, f.op_id));
            continue;
        }
        let (p00, p10, p11, p01) = (
            mesh.verts[f.verts[0]],
            mesh.verts[f.verts[1]],
            mesh.verts[f.verts[2]],
            mesh.verts[f.verts[3]],
        );
        let mut grid = vec![vec![0usize; n + 1]; n + 1];
        for i in 0..=n {
            let u = i as f64 / n as f64;
            for j in 0..=n {
                let v = j as f64 / n as f64;
                let p = p00 * ((1.0 - u) * (1.0 - v))
                    + p10 * (u * (1.0 - v))
                    + p11 * (u * v)
                    + p01 * ((1.0 - u) * v);
                grid[i][j] = out.add_vert(p);
            }
        }
        for i in 0..n {
            for j in 0..n {
                out.faces.push(Face::new(
                    [
                        grid[i][j],
                        grid[i + 1][j],
                        grid[i + 1][j + 1],
                        grid[i][j + 1],
                    ],
                    f.lineage,
                    f.op_id,
                ));
            }
        }
    }
    out.weld_and_clean(1e-6);
    out.ensure_outward_winding();
    out
}

fn make_open_skirt(height: f64) -> PolyMesh {
    let segs = 32usize;
    let rings = 6usize;
    let mut m = PolyMesh::new();
    let mut grid = Vec::new();
    for rz in 0..=rings {
        let t = rz as f64 / rings as f64;
        let z = t * height;
        let r = 0.24 - 0.10 * t;
        let mut row = Vec::with_capacity(segs);
        for s in 0..segs {
            let a = s as f64 * TAU / segs as f64;
            row.push(m.add_vert(Vec3::new(r * a.cos(), r * a.sin(), z)));
        }
        grid.push(row);
    }
    for rz in 0..rings {
        for s in 0..segs {
            let sn = (s + 1) % segs;
            m.faces.push(Face::new(
                [grid[rz][s], grid[rz][sn], grid[rz + 1][sn], grid[rz + 1][s]],
                1,
                1,
            ));
        }
    }
    m
}

fn find_gold_band_z_mean(mesh: &PolyMesh, albedo: &TextureRgba) -> f32 {
    let mut zs = Vec::new();
    let (w, h) = (albedo.width, albedo.height);
    for (fi, f) in mesh.faces.iter().enumerate() {
        for [c0, c1, c2] in mesh.triangulate_face_corners(fi) {
            let (u0, u1, u2) = (f.uvs[c0], f.uvs[c1], f.uvs[c2]);
            let (p0, p1, p2) = (
                mesh.verts[f.verts[c0]],
                mesh.verts[f.verts[c1]],
                mesh.verts[f.verts[c2]],
            );
            let den = (u1[1] - u2[1]) * (u0[0] - u2[0]) + (u2[0] - u1[0]) * (u0[1] - u2[1]);
            if den.abs() < 1e-12 {
                continue;
            }
            let x0 = ((u0[0].min(u1[0]).min(u2[0]).clamp(0.0, 1.0) * w as f32).floor() as i32)
                .clamp(0, w as i32 - 1) as u32;
            let x1 = ((u0[0].max(u1[0]).max(u2[0]).clamp(0.0, 1.0) * w as f32).ceil() as i32)
                .clamp(0, w as i32 - 1) as u32;
            let y0 = ((u0[1].min(u1[1]).min(u2[1]).clamp(0.0, 1.0) * h as f32).floor() as i32)
                .clamp(0, h as i32 - 1) as u32;
            let y1 = ((u0[1].max(u1[1]).max(u2[1]).clamp(0.0, 1.0) * h as f32).ceil() as i32)
                .clamp(0, h as i32 - 1) as u32;
            for py in y0..=y1 {
                let v = (py as f32 + 0.5) / h as f32;
                for px in x0..=x1 {
                    let u = (px as f32 + 0.5) / w as f32;
                    let b0 = ((u1[1] - u2[1]) * (u - u2[0]) + (u2[0] - u1[0]) * (v - u2[1])) / den;
                    let b1 = ((u2[1] - u0[1]) * (u - u2[0]) + (u0[0] - u2[0]) * (v - u2[1])) / den;
                    let b2 = 1.0 - b0 - b1;
                    if b0 < 0.0 || b1 < 0.0 || b2 < 0.0 {
                        continue;
                    }
                    let c = albedo.get(px, py);
                    if c[0] > 0.80 && c[1] > 0.72 && (c[0] - c[2]) > 0.25 {
                        zs.push(p0.z as f32 * b0 + p1.z as f32 * b1 + p2.z as f32 * b2);
                    }
                }
            }
        }
    }
    let hem: Vec<f32> = zs.into_iter().filter(|&z| z < 0.20).collect();
    if hem.is_empty() {
        0.0
    } else {
        hem.iter().sum::<f32>() / hem.len() as f32
    }
}

fn write_5_map_strips(dir: &Path, name: &str, maps: &BakedMaterialMaps) {
    fs::create_dir_all(dir).expect("create strips dir");
    fs::write(
        dir.join(format!("{name}_albedo.png")),
        maps.albedo.encode_png().unwrap(),
    )
    .unwrap();
    fs::write(
        dir.join(format!("{name}_normal.png")),
        maps.normal.encode_png().unwrap(),
    )
    .unwrap();

    let (w, h) = (maps.width, maps.height);
    let mut rough = TextureRgba::filled(w, h, [0, 0, 0, 255]);
    let mut metal = TextureRgba::filled(w, h, [0, 0, 0, 255]);
    let mut ao = TextureRgba::filled(w, h, [0, 0, 0, 255]);
    for i in 0..(w as usize * h as usize) {
        let base = i * 4;
        let r_ao = maps.orm.pixels[base];
        let r_rg = maps.orm.pixels[base + 1];
        let r_mt = maps.orm.pixels[base + 2];
        ao.pixels[base..base + 4].copy_from_slice(&[r_ao, r_ao, r_ao, 255]);
        rough.pixels[base..base + 4].copy_from_slice(&[r_rg, r_rg, r_rg, 255]);
        metal.pixels[base..base + 4].copy_from_slice(&[r_mt, r_mt, r_mt, 255]);
    }
    fs::write(dir.join(format!("{name}_ao.png")), ao.encode_png().unwrap()).unwrap();
    fs::write(
        dir.join(format!("{name}_roughness.png")),
        rough.encode_png().unwrap(),
    )
    .unwrap();
    fs::write(
        dir.join(format!("{name}_metallic.png")),
        metal.encode_png().unwrap(),
    )
    .unwrap();
}

fn run_m8_cpu_gates() {
    let out_dir = Path::new("benchmarks/material-quality");
    let strips_dir = out_dir.join("strips");
    fs::create_dir_all(&strips_dir).expect("create strips dir");
    let reg = PresetRegistry::builtin();

    // G1a: Hollow L-box inner corner AO <= 0.6 * open face AO
    let side = 1.0f64;
    let mut lbox = make_hollow_l_box(side, 20);
    unwrap_lscm_with_policy(&mut lbox, 45.0, 0.015, UvPolicy::baseline()).unwrap();
    let sig_lbox = compute_surface_signals(&lbox, Vec3::Z, &SurfaceSignalBudget::default());
    let (mut in_ao, mut in_n, mut out_ao, mut out_n) = (0.0f64, 0usize, 0.0f64, 0usize);
    for (vi, &p) in lbox.verts.iter().enumerate() {
        if p.len() <= 0.05 * side + 1e-6 {
            in_ao += sig_lbox.ao[vi] as f64;
            in_n += 1;
        }
        if p.x > 0.65 * side && p.y > 0.65 * side && p.z < 0.01 {
            out_ao += sig_lbox.ao[vi] as f64;
            out_n += 1;
        }
    }
    let g1a_inner = in_ao / in_n.max(1) as f64;
    let g1a_outer = out_ao / out_n.max(1) as f64;
    let g1a_ratio = g1a_inner / g1a_outer.max(1e-6);

    // G1b: 1-segment bevel box edge wear >= 3x face center
    let b_raw = make_box(1.0, 1.0, 1.0, 1);
    let bevel_w = 0.06f64;
    let (beveled, _) = bevel_edges_with_warning(&b_raw, &EdgeSelector::All, bevel_w, 1, 2).unwrap();
    let mut bevel_box = subdivide_planar_faces(&beveled, 4);
    unwrap_lscm_with_policy(&mut bevel_box, 45.0, 0.015, UvPolicy::baseline()).unwrap();
    let sig_bevel = compute_surface_signals(&bevel_box, Vec3::Z, &SurfaceSignalBudget::default());
    let (mut e_sum, mut e_n, mut c_sum, mut c_n) = (0.0f64, 0usize, 0.0f64, 0usize);
    for (vi, &p) in bevel_box.verts.iter().enumerate() {
        let (ax, ay, az) = (p.x.abs(), p.y.abs(), p.z.abs());
        let dist_b = ((0.5 - ax)
            .max(0.5 - ay)
            .min((0.5 - ax).max(0.5 - az))
            .min((0.5 - ay).max(0.5 - az)))
        .abs();
        let max_c = ax.max(ay).max(az);
        let second_c = (ax + ay + az) - max_c - ax.min(ay).min(az);
        let in_center = max_c > 0.49 && second_c < 0.25;
        let near_edge = (0.5 - second_c) <= 1.5 * bevel_w * 1.5 || dist_b <= 1.5 * bevel_w;
        if near_edge && !in_center {
            e_sum += sig_bevel.edge_wear[vi] as f64;
            e_n += 1;
        } else if in_center {
            c_sum += sig_bevel.edge_wear[vi] as f64;
            c_n += 1;
        }
    }
    let g1b_edge = e_sum / e_n.max(1) as f64;
    let g1b_center = (c_sum / c_n.max(1) as f64).max(1e-6);
    let g1b_ratio = g1b_edge / g1b_center;

    // G1c: Tall vs short skirt trim world Z distance
    let comp_wb = reg
        .compile_preset("woven_bordered", &BTreeMap::new())
        .unwrap();
    let mut short_s = make_open_skirt(0.4);
    unwrap_lscm_with_policy(&mut short_s, 45.0, 0.015, UvPolicy::baseline()).unwrap();
    let sig_short = compute_surface_signals(&short_s, Vec3::Z, &SurfaceSignalBudget::default());
    let bp_skirt = BakeParams {
        texels_per_meter: 512.0,
        min_res: 256,
        max_res: 512,
        padding: 8,
        normal_strength: 1.0,
    };
    let maps_short =
        bake_material("skirt_short", &short_s, &sig_short, &comp_wb, &bp_skirt).unwrap();

    let mut tall_s = make_open_skirt(0.9);
    unwrap_lscm_with_policy(&mut tall_s, 45.0, 0.015, UvPolicy::baseline()).unwrap();
    let sig_tall = compute_surface_signals(&tall_s, Vec3::Z, &SurfaceSignalBudget::default());
    let maps_tall = bake_material("skirt_tall", &tall_s, &sig_tall, &comp_wb, &bp_skirt).unwrap();
    write_5_map_strips(&strips_dir, "woven_bordered_skirt", &maps_tall);

    let z_short = find_gold_band_z_mean(&short_s, &maps_short.albedo);
    let z_tall = find_gold_band_z_mean(&tall_s, &maps_tall.albedo);
    let g1c_delta_m = (z_short - z_tall).abs();
    let g1c_delta_texels = g1c_delta_m * 512.0;

    // G1d: Curvature sphere R=0.35 & cylinder R=0.25
    let sph_r = 0.35f64;
    let sph_curv_mesh = make_sphere(sph_r, 32, 24, 1);
    let sig_sc = compute_surface_signals(&sph_curv_mesh, Vec3::Z, &SurfaceSignalBudget::default());
    let sc_vals: Vec<f64> = sph_curv_mesh
        .verts
        .iter()
        .enumerate()
        .filter(|(_, p)| p.z.abs() < sph_r * 0.96)
        .map(|(i, _)| sig_sc.curvature[i] as f64)
        .collect();
    let sph_h = sc_vals.iter().sum::<f64>() / sc_vals.len().max(1) as f64;
    let sph_err_pct = ((sph_h - 1.0 / sph_r).abs() / (1.0 / sph_r)) * 100.0;

    let cyl_r = 0.25f64;
    let ring: Vec<(f64, f64)> = (0..36)
        .map(|i| {
            let a = i as f64 * TAU / 36.0;
            (cyl_r * a.cos(), cyl_r * a.sin())
        })
        .collect();
    let cyl_sections: Vec<(f64, Vec<(f64, f64)>)> =
        (0..=8).map(|k| (k as f64 * 0.125, ring.clone())).collect();
    let cyl_curv_mesh = make_loft(&cyl_sections, 36, 2).unwrap();
    let sig_cc = compute_surface_signals(&cyl_curv_mesh, Vec3::Z, &SurfaceSignalBudget::default());
    let cc_vals: Vec<f64> = cyl_curv_mesh
        .verts
        .iter()
        .enumerate()
        .filter(|(_, p)| p.z > 0.15 && p.z < 0.85)
        .map(|(i, _)| sig_cc.curvature[i] as f64)
        .collect();
    let cyl_h = cc_vals.iter().sum::<f64>() / cc_vals.len().max(1) as f64;
    let cyl_err_pct = ((cyl_h - 1.0 / (2.0 * cyl_r)).abs() / (1.0 / (2.0 * cyl_r))) * 100.0;

    // G2 & G3 across all 11 presets x 3 shapes
    let mut sphere = make_sphere(0.25, 24, 16, 1);
    unwrap_lscm_with_policy(&mut sphere, 45.0, 0.015, UvPolicy::baseline()).unwrap();
    let sig_sphere = compute_surface_signals(&sphere, Vec3::Z, &SurfaceSignalBudget::default());

    let mut cyl = make_cylinder(0.18, 0.50, 24, 2);
    unwrap_lscm_with_policy(&mut cyl, 45.0, 0.015, UvPolicy::baseline()).unwrap();
    let sig_cyl = compute_surface_signals(&cyl, Vec3::Z, &SurfaceSignalBudget::default());

    let mut torus = make_torus(0.25, 0.08, 24, 14, 3);
    unwrap_lscm_with_policy(&mut torus, 45.0, 0.015, UvPolicy::baseline()).unwrap();
    let sig_torus = compute_surface_signals(&torus, Vec3::Z, &SurfaceSignalBudget::default());

    let bp512 = BakeParams {
        texels_per_meter: 512.0,
        min_res: 256,
        max_res: 512,
        padding: 8,
        normal_strength: 1.0,
    };
    let mut preset_rows = Vec::new();
    let mut max_g2 = 0.0f32;
    let mut min_g3_in_band = 100.0f32;
    let mut sphere_density = (0.0f32, 0.0f32);
    let mut cyl_density = (0.0f32, 0.0f32);
    let mut torus_density = (0.0f32, 0.0f32);

    for pname in reg.preset_names() {
        let compiled = reg.compile_preset(&pname, &BTreeMap::new()).unwrap();
        let ms = bake_material(
            &format!("{pname}_sph"),
            &sphere,
            &sig_sphere,
            &compiled,
            &bp512,
        )
        .unwrap();
        let mc = bake_material(&format!("{pname}_cyl"), &cyl, &sig_cyl, &compiled, &bp512).unwrap();
        let mt = bake_material(
            &format!("{pname}_tor"),
            &torus,
            &sig_torus,
            &compiled,
            &bp512,
        )
        .unwrap();
        let rs = evaluate_material_invariants(&sphere, &ms, Some(&compiled));
        let rc = evaluate_material_invariants(&cyl, &mc, Some(&compiled));
        let rt = evaluate_material_invariants(&torus, &mt, Some(&compiled));
        max_g2 = max_g2
            .max(rs.mean_seam_ratio)
            .max(rc.mean_seam_ratio)
            .max(rt.mean_seam_ratio);
        min_g3_in_band = min_g3_in_band
            .min(rs.pct_tris_in_density_band)
            .min(rc.pct_tris_in_density_band)
            .min(rt.pct_tris_in_density_band);
        if pname == "woven_plain" {
            sphere_density = (rs.median_texels_per_meter, rs.pct_tris_in_density_band);
            cyl_density = (rc.median_texels_per_meter, rc.pct_tris_in_density_band);
            torus_density = (rt.median_texels_per_meter, rt.pct_tris_in_density_band);
        }
        if pname == "pebbled_hide" {
            write_5_map_strips(&strips_dir, "pebbled_hide_sphere", &ms);
        }
        preset_rows.push(format!(
            "    \"{}\": {{\"meanSeam\": [{:.4}, {:.4}, {:.4}], \"g10Corr\": {:.4}}}",
            json_escape(&pname),
            rs.mean_seam_ratio,
            rc.mean_seam_ratio,
            rt.mean_seam_ratio,
            rs.albedo_ao_correlation
        ));
    }

    // Strips for anisotropic_alloy bevel box, folded cloth sheet, and anchored_visage head
    let comp_alloy = reg
        .compile_preset("anisotropic_alloy", &BTreeMap::new())
        .unwrap();
    let maps_alloy =
        bake_material("bevel_alloy", &bevel_box, &sig_bevel, &comp_alloy, &bp512).unwrap();
    write_5_map_strips(&strips_dir, "anisotropic_alloy_bevel", &maps_alloy);

    let comp_hide = reg
        .compile_preset("pebbled_hide", &BTreeMap::new())
        .unwrap();
    let _maps_lbox = bake_material("lbox_hide", &lbox, &sig_lbox, &comp_hide, &bp512).unwrap();

    let mut cloth_grid = Vec::new();
    for iy in 0..=16 {
        let y = -0.3 + 0.6 * (iy as f64 / 16.0);
        let mut row = Vec::new();
        for ix in 0..=16 {
            let x = -0.3 + 0.6 * (ix as f64 / 16.0);
            let z = 0.04 * (x * 16.0).sin() * (y * 10.0).cos();
            row.push(Vec3::new(x, y, z));
        }
        cloth_grid.push(row);
    }
    let mut sheet = make_open_sheet(&cloth_grid, false, 1).unwrap();
    unwrap_lscm_with_policy(&mut sheet, 45.0, 0.015, UvPolicy::baseline()).unwrap();
    let sig_sheet = compute_surface_signals(&sheet, Vec3::Z, &SurfaceSignalBudget::default());
    let comp_drape = reg
        .compile_preset("draped_weave", &BTreeMap::new())
        .unwrap();
    let maps_sheet =
        bake_material("folded_sheet", &sheet, &sig_sheet, &comp_drape, &bp512).unwrap();
    write_5_map_strips(&strips_dir, "draped_weave_sheet", &maps_sheet);

    let mut head = make_sphere(0.12, 24, 18, 1);
    unwrap_lscm_with_policy(&mut head, 45.0, 0.015, UvPolicy::baseline()).unwrap();
    let sig_head = compute_surface_signals(&head, Vec3::Z, &SurfaceSignalBudget::default());
    let fparams = FacialSurfaceParams {
        anchor_point: Some([0.0, -0.12, 0.0]),
        anchor_up: Some([0.0, 0.0, 1.0]),
        anchor_normal: Some([0.0, -1.0, 0.0]),
        anchor_scale: Some([0.10, 0.11]),
        ..FacialSurfaceParams::default()
    };
    let maps_visage =
        bake_anchored_visage_on_mesh("visage", &head, &sig_head, &fparams, &bp512).unwrap();
    write_5_map_strips(&strips_dir, "anchored_visage_head", &maps_visage);

    // G4: Analytical sine bump on known UV quad
    let mut quad = PolyMesh::new();
    let v0 = quad.add_vert(Vec3::new(0.0, 0.0, 0.0));
    let v1 = quad.add_vert(Vec3::new(1.0, 0.0, 0.0));
    let v2 = quad.add_vert(Vec3::new(1.0, 1.0, 0.0));
    let v3 = quad.add_vert(Vec3::new(0.0, 1.0, 0.0));
    let mut qf = Face::new([v3, v2, v1, v0], 1, 1);
    qf.uvs = vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    quad.faces.push(qf);
    let sig_q = compute_surface_signals(&quad, Vec3::Z, &SurfaceSignalBudget::default());
    let amp = 0.012f32;
    let freq_cycles = 4.0f32;
    let g4_json = format!(
        r#"{{"version":1,"params":{{}},"nodes":{{"sx":{{"op":"stretch","axis":[0.0,1.0,0.0],"factor":0.0}},"sxz":{{"op":"stretch","coord":"sx","axis":[0.0,0.0,1.0],"factor":0.0}},"w":{{"op":"weave","coord":"sxz","freq_u":{freq_cycles},"freq_v":1.0,"ratio":1.0,"depth":1.0}},"h":{{"op":"mul","a":"w","b":{two_amp}}}}},"outputs":{{"base_color":[0.7,0.7,0.7],"roughness":0.5,"metallic":0.0,"height":"h","ao":1.0}}}}"#,
        two_amp = 2.0 * amp
    );
    let g4_graph: MaterialGraph = serde_json::from_str(&g4_json).unwrap();
    let g4_comp = CompiledGraph::compile(&g4_graph, "g4.quad").unwrap();
    let g4_maps = bake_material(
        "g4_quad",
        &quad,
        &sig_q,
        &g4_comp,
        &BakeParams {
            texels_per_meter: 512.0,
            min_res: 512,
            max_res: 512,
            padding: 8,
            normal_strength: 1.0,
        },
    )
    .unwrap();
    let t4 = g4_maps.corner_tangents[0][0];
    let t_v = [t4[0], t4[1], t4[2]];
    let n_v = [0.0f32, 0.0, 1.0];
    let b_v = [
        (n_v[1] * t_v[2] - n_v[2] * t_v[1]) * t4[3],
        (n_v[2] * t_v[0] - n_v[0] * t_v[2]) * t4[3],
        (n_v[0] * t_v[1] - n_v[1] * t_v[0]) * t4[3],
    ];
    let k = freq_cycles * std::f32::consts::TAU;
    let (mut g4_sum, mut g4_max, mut g4_cnt, mut g4_unit, mut g4_tot) =
        (0.0f32, 0.0f32, 0usize, 0usize, 0usize);
    for py in 8..(g4_maps.height - 8) {
        for px in 8..(g4_maps.width - 8) {
            let x = (px as f32 + 0.5) / g4_maps.width as f32;
            let p = g4_maps.normal.get(px, py);
            let nts = [p[0] * 2.0 - 1.0, p[1] * 2.0 - 1.0, p[2] * 2.0 - 1.0];
            let l = (nts[0] * nts[0] + nts[1] * nts[1] + nts[2] * nts[2]).sqrt();
            g4_tot += 1;
            if (l - 1.0).abs() <= 0.01 {
                g4_unit += 1;
            }
            let nw = [
                t_v[0] * nts[0] + b_v[0] * nts[1] + n_v[0] * nts[2],
                t_v[1] * nts[0] + b_v[1] * nts[1] + n_v[1] * nts[2],
                t_v[2] * nts[0] + b_v[2] * nts[1] + n_v[2] * nts[2],
            ];
            let nwl = (nw[0] * nw[0] + nw[1] * nw[1] + nw[2] * nw[2]).sqrt();
            let nw = [nw[0] / nwl, nw[1] / nwl, nw[2] / nwl];
            let dh_dx = amp * k * (k * x).cos();
            let al = (dh_dx * dh_dx + 1.0).sqrt();
            let dot = (nw[0] * (-dh_dx / al) + nw[2] * (1.0 / al)).clamp(-1.0, 1.0);
            let err = dot.acos().to_degrees();
            g4_sum += err;
            g4_max = g4_max.max(err);
            g4_cnt += 1;
        }
    }
    let g4_mean_err = g4_sum / g4_cnt as f32;
    let g4_unit_pct = (g4_unit as f32 / g4_tot as f32) * 100.0;

    // G9 determinism + 1024^2 timing (~40 nodes)
    let comp_vis = reg
        .compile_preset("anchored_visage", &BTreeMap::new())
        .unwrap();
    let bp1024 = BakeParams {
        texels_per_meter: 4096.0,
        min_res: 1024,
        max_res: 1024,
        padding: 8,
        normal_strength: 1.0,
    };
    let t0 = Instant::now();
    let d1 = bake_material("det1024", &sphere, &sig_sphere, &comp_vis, &bp1024).unwrap();
    let bake_1024_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let d2 = bake_material("det1024", &sphere, &sig_sphere, &comp_vis, &bp1024).unwrap();
    let g9_deterministic = d1.albedo.pixels == d2.albedo.pixels
        && d1.normal.pixels == d2.normal.pixels
        && d1.orm.pixels == d2.orm.pixels;

    // G10 albedo-AO correlation on fiber & subsurface presets
    let mut comp_g10_fiber = reg
        .compile_preset("anisotropic_fiber", &BTreeMap::new())
        .unwrap();
    let m_fiber =
        bake_material("g10_fiber", &sphere, &sig_sphere, &comp_g10_fiber, &bp512).unwrap();
    let inv_fiber = evaluate_material_invariants(&sphere, &m_fiber, Some(&comp_g10_fiber));
    let comp_g10_sub = reg
        .compile_preset("matte_subsurface", &BTreeMap::new())
        .unwrap();
    let m_sub = bake_material("g10_sub", &sphere, &sig_sphere, &comp_g10_sub, &bp512).unwrap();
    let inv_sub = evaluate_material_invariants(&sphere, &m_sub, Some(&comp_g10_sub));
    let _ = &mut comp_g10_fiber;

    let report = format!(
        "{{\n  \"phase\": \"M8_cpu_gates\",\n  \"g1GeometryIntegration\": {{\n    \"g1aLboxInnerCornerRatio\": {:.4},\n    \"g1aPassed\": {},\n    \"g1bBevelEdgeWearRatio\": {:.4},\n    \"g1bPassed\": {},\n    \"g1cSkirtTrimDeltaM\": {:.5},\n    \"g1cSkirtTrimDeltaTexels\": {:.2},\n    \"g1cPassed\": {},\n    \"g1dSphereCurvatureErrPct\": {:.3},\n    \"g1dCylinderCurvatureErrPct\": {:.3},\n    \"g1dPassed\": {}\n  }},\n  \"g2MaxMeanSeamRatio\": {:.4},\n  \"g2Passed\": {},\n  \"g2Presets\": {{\n{}\n  }},\n  \"g3TexelDensityAt512\": {{\n    \"targetTpm\": 512.0,\n    \"sphere\": {{\"medianTpm\": {:.2}, \"pctInBand\": {:.2}}},\n    \"cylinder\": {{\"medianTpm\": {:.2}, \"pctInBand\": {:.2}}},\n    \"torus\": {{\"medianTpm\": {:.2}, \"pctInBand\": {:.2}}},\n    \"minPctInBand\": {:.2},\n    \"passed\": {}\n  }},\n  \"g4BakedNormalProbe\": {{\n    \"unitLengthPct\": {:.2},\n    \"meanAngleErrDeg\": {:.3},\n    \"maxAngleErrDeg\": {:.3},\n    \"passed\": {}\n  }},\n  \"g9DeterminismAndTiming\": {{\n    \"bitDeterministic\": {},\n    \"bake1024Ms\": {:.2},\n    \"nodeCount\": {},\n    \"hash1024Albedo\": \"{}\",\n    \"hash1024Normal\": \"{}\",\n    \"hash1024Orm\": \"{}\"\n  }},\n  \"g10AlbedoAoCorrelation\": {{\n    \"anisotropicFiberCorr\": {:.4},\n    \"matteSubsurfaceCorr\": {:.4},\n    \"passed\": {}\n  }}\n}}\n",
        g1a_ratio, g1a_ratio <= 0.6,
        g1b_ratio, g1b_ratio >= 3.0,
        g1c_delta_m, g1c_delta_texels, g1c_delta_texels <= 2.0,
        sph_err_pct, cyl_err_pct, sph_err_pct <= 5.0 && cyl_err_pct <= 5.0,
        max_g2, max_g2 <= 1.5,
        preset_rows.join(",\n"),
        sphere_density.0, sphere_density.1,
        cyl_density.0, cyl_density.1,
        torus_density.0, torus_density.1,
        min_g3_in_band, min_g3_in_band >= 90.0,
        g4_unit_pct, g4_mean_err, g4_max, g4_unit_pct >= 99.5 && g4_mean_err <= 3.0 && g4_max <= 8.0,
        g9_deterministic, bake_1024_ms, reg.resolve_ref(&material::MaterialRef::Preset { preset: "anchored_visage".into(), params: Default::default() }, "p", &Default::default()).unwrap().nodes.len(),
        fnv1a_bytes(&d1.albedo.pixels), fnv1a_bytes(&d1.normal.pixels), fnv1a_bytes(&d1.orm.pixels),
        inv_fiber.albedo_ao_correlation, inv_sub.albedo_ao_correlation,
        inv_fiber.albedo_ao_correlation.abs() < 0.35 && inv_sub.albedo_ao_correlation.abs() < 0.35,
    );

    println!("{report}");
    fs::write(out_dir.join("report_cpu.json"), &report).expect("write report_cpu.json");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--baseline") {
        run_baseline_mode();
    } else {
        run_m8_cpu_gates();
    }
}
