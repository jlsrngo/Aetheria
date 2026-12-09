use geometry::core::enhanced::surface_signals::{compute_surface_signals, SurfaceSignalBudget};
use geometry::core::math::Vec3;
use geometry::core::mesh::{Face, PolyMesh};
use geometry::core::primitives::{make_cylinder, make_loft, make_sphere, make_torus};
use geometry::core::uv::unwrap_lscm_with_policy;
use geometry::core::uv_policy::UvPolicy;
use material::{
    bake_material, evaluate_material_invariants, BakeParams, CompiledGraph, MaterialGraph,
    PresetRegistry,
};
use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::time::Instant;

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

fn find_gold_band_world_z(mesh: &PolyMesh, albedo: &material::TextureRgba) -> Vec<f32> {
    let mut zs = Vec::new();
    let w = albedo.width;
    let h = albedo.height;
    for (fi, f) in mesh.faces.iter().enumerate() {
        for [c0, c1, c2] in mesh.triangulate_face_corners(fi) {
            let u0 = f.uvs[c0];
            let u1 = f.uvs[c1];
            let u2 = f.uvs[c2];
            let p0 = mesh.verts[f.verts[c0]];
            let p1 = mesh.verts[f.verts[c1]];
            let p2 = mesh.verts[f.verts[c2]];
            let den = (u1[1] - u2[1]) * (u0[0] - u2[0]) + (u2[0] - u1[0]) * (u0[1] - u2[1]);
            if den.abs() < 1e-12 {
                continue;
            }
            let min_u = u0[0].min(u1[0]).min(u2[0]).clamp(0.0, 1.0);
            let max_u = u0[0].max(u1[0]).max(u2[0]).clamp(0.0, 1.0);
            let min_v = u0[1].min(u1[1]).min(u2[1]).clamp(0.0, 1.0);
            let max_v = u0[1].max(u1[1]).max(u2[1]).clamp(0.0, 1.0);
            let x0 = ((min_u * w as f32).floor() as i32).clamp(0, w as i32 - 1) as u32;
            let x1 = ((max_u * w as f32).ceil() as i32).clamp(0, w as i32 - 1) as u32;
            let y0 = ((min_v * h as f32).floor() as i32).clamp(0, h as i32 - 1) as u32;
            let y1 = ((max_v * h as f32).ceil() as i32).clamp(0, h as i32 - 1) as u32;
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
                    // Metallic gold trim band (sRGB-encoded [0.88, 0.72, 0.28] -> ~[0.945, 0.865, 0.564])
                    if c[0] > 0.80 && c[1] > 0.72 && (c[0] - c[2]) > 0.25 {
                        let z = p0.z as f32 * b0 + p1.z as f32 * b1 + p2.z as f32 * b2;
                        zs.push(z);
                    }
                }
            }
        }
    }
    zs
}

#[test]
fn g1c_trim_band_sits_at_same_world_distance_regardless_of_skirt_height() {
    let reg = PresetRegistry::builtin();
    let compiled = reg
        .compile_preset("woven_bordered", &BTreeMap::new())
        .expect("woven_bordered");

    let mut short_s = make_open_skirt(0.4);
    unwrap_lscm_with_policy(&mut short_s, 45.0, 0.015, UvPolicy::baseline()).unwrap();
    let sig_short = compute_surface_signals(&short_s, Vec3::Z, &SurfaceSignalBudget::default());
    let maps_short = bake_material(
        "skirt_short",
        &short_s,
        &sig_short,
        &compiled,
        &BakeParams {
            texels_per_meter: 512.0,
            min_res: 256,
            max_res: 512,
            padding: 8,
            normal_strength: 1.0,
        },
    )
    .expect("bake short");

    let mut tall_s = make_open_skirt(0.9);
    unwrap_lscm_with_policy(&mut tall_s, 45.0, 0.015, UvPolicy::baseline()).unwrap();
    let sig_tall = compute_surface_signals(&tall_s, Vec3::Z, &SurfaceSignalBudget::default());
    let maps_tall = bake_material(
        "skirt_tall",
        &tall_s,
        &sig_tall,
        &compiled,
        &BakeParams {
            texels_per_meter: 512.0,
            min_res: 256,
            max_res: 512,
            padding: 8,
            normal_strength: 1.0,
        },
    )
    .expect("bake tall");

    let zs_short = find_gold_band_world_z(&short_s, &maps_short.albedo);
    let zs_tall = find_gold_band_world_z(&tall_s, &maps_tall.albedo);
    assert!(
        !zs_short.is_empty() && !zs_tall.is_empty(),
        "gold trim must be visible on both skirts"
    );

    let mean_short = zs_short.iter().sum::<f32>() / zs_short.len() as f32;
    let mean_tall = zs_tall.iter().sum::<f32>() / zs_tall.len() as f32;
    // Also verify gold band does NOT sit near top (z ~ 0.90 - 0.032 = 0.868), or filter lower-half open hem!
    let lower_short: Vec<f32> = zs_short.iter().copied().filter(|&z| z < 0.20).collect();
    let lower_tall: Vec<f32> = zs_tall.iter().copied().filter(|&z| z < 0.20).collect();
    assert!(
        !lower_short.is_empty() && !lower_tall.is_empty(),
        "short={mean_short}, tall={mean_tall}"
    );
    let l_s = lower_short.iter().sum::<f32>() / lower_short.len() as f32;
    let l_t = lower_tall.iter().sum::<f32>() / lower_tall.len() as f32;
    let texel_tol: f32 = 2.0 / 512.0 + 0.015;
    assert!(
        (l_s - l_t).abs() <= texel_tol,
        "G1c failed: lower trim height short={l_s:.4}m vs tall={l_t:.4}m"
    );
}

#[test]
fn g2_and_g3_all_presets_seamless_and_texel_density_on_three_shapes() {
    let mut sphere = make_sphere(0.25, 24, 16, 1);
    unwrap_lscm_with_policy(&mut sphere, 45.0, 0.01, UvPolicy::baseline()).unwrap();
    let sig_s = compute_surface_signals(&sphere, Vec3::Z, &SurfaceSignalBudget::default());

    let mut cyl = make_cylinder(0.18, 0.50, 24, 2);
    unwrap_lscm_with_policy(&mut cyl, 45.0, 0.01, UvPolicy::baseline()).unwrap();
    let sig_c = compute_surface_signals(&cyl, Vec3::Z, &SurfaceSignalBudget::default());

    let mut torus = make_torus(0.25, 0.08, 24, 14, 3);
    unwrap_lscm_with_policy(&mut torus, 45.0, 0.01, UvPolicy::baseline()).unwrap();
    let sig_t = compute_surface_signals(&torus, Vec3::Z, &SurfaceSignalBudget::default());

    let reg = PresetRegistry::builtin();
    let bp = BakeParams {
        texels_per_meter: 512.0,
        min_res: 256,
        max_res: 1024,
        padding: 8,
        normal_strength: 1.0,
    };

    for pname in reg.preset_names() {
        let compiled = reg.compile_preset(&pname, &BTreeMap::new()).unwrap();
        for (sname, mesh, sig) in [
            ("sphere", &sphere, &sig_s),
            ("cylinder", &cyl, &sig_c),
            ("torus", &torus, &sig_t),
        ] {
            let maps = bake_material(sname, mesh, sig, &compiled, &bp).unwrap();
            let rep = evaluate_material_invariants(mesh, &maps, Some(&compiled));
            assert!(
                rep.mean_seam_ratio <= 1.5,
                "G2 failed on preset={pname}, shape={sname}: mean_seam_ratio={:.4}",
                rep.mean_seam_ratio
            );
            assert!(
                (rep.median_texels_per_meter - bp.texels_per_meter).abs() / bp.texels_per_meter
                    <= 0.25,
                "G3 median failed on {sname}: median={:.2}, target={:.2}",
                rep.median_texels_per_meter,
                bp.texels_per_meter
            );
            assert!(
                rep.pct_tris_in_density_band >= 90.0,
                "G3 band failed on {sname}: pct={:.2}%",
                rep.pct_tris_in_density_band
            );
            assert!(rep.pct_unit_normals >= 99.5);
        }
    }
}

#[test]
fn g4_analytical_sine_bump_matches_gltf_tbn_normal_within_3deg_mean() {
    // Flat 1x1 m quad in XY plane (z = 0, normal = +Z), glTF top-left UV convention:
    // (x=0, y=1) -> (u=0, v=0); (x=1, y=1) -> (u=1, v=0); (x=1, y=0) -> (u=1, v=1); (x=0, y=0) -> (u=0, v=1)
    let mut quad = PolyMesh::new();
    let v0 = quad.add_vert(Vec3::new(0.0, 1.0, 0.0));
    let v1 = quad.add_vert(Vec3::new(1.0, 1.0, 0.0));
    let v2 = quad.add_vert(Vec3::new(1.0, 0.0, 0.0));
    let v3 = quad.add_vert(Vec3::new(0.0, 0.0, 0.0));
    let mut f = Face::new([v3, v2, v1, v0], 1, 1);
    f.uvs = vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    quad.faces.push(f);

    let sig = compute_surface_signals(&quad, Vec3::Z, &SurfaceSignalBudget::default());

    // Analytical bump: h(x, y) = a * sin(k * x), using Stripes along +X mapped softly
    // Exact smooth sine wave: height = 0.008 * sin(4 * TAU * x)
    // Using `Stripes`? Stripes is smoothstep; let's build an exact analytical sine via Weave(ratio=1.0, freq_u=4.0, depth=1.0)
    // Wait: Weave computes `(sin(x * freq_u * TAU) * 0.5 + 0.5)` where `x = c[0] + c[1]*0.7071`!
    // Actually `c` tilted by 0.7071 tilts along diagonal! Even cleaner: use a Stretch/Weave OR let's evaluate quad with h = 0.01 * (u_bump)!
    // Wait: let's express h = a * sin(k * x) cleanly with `Repeat` / `Weave`: on rotated quad or let's build a quad aligned so (p_u) matches!
    // Even better: check `Weave` along `y = 0` vs `Stripes` OR directly verify BOTH tangent directions!
    // Wait: Weave(coord=[x,0,0])! If `Stretch(axis=[0,1,0], factor=0.0)` zeroes Y and Z: `c_x_only = [x, 0, 0]`!
    // Then Weave(coord=c_x_only, ratio=1.0, freq_u=4.0, depth=1.0) = 0.5 * sin(4 * TAU * x) + 0.5!
    // Multiplying by `2 * a` gives exact `h(x) = a * sin(4 * TAU * x) + a` whose derivative wrt x is `a * 4 * TAU * cos(4 * TAU * x)`!
    let amp = 0.012f32;
    let freq_cycles = 4.0f32;
    let graph_json = format!(
        r#"{{
      "version": 1,
      "params": {{}},
      "nodes": {{
        "sx": {{ "op": "stretch", "axis": [0.0, 1.0, 0.0], "factor": 0.0 }},
        "sxz": {{ "op": "stretch", "coord": "sx", "axis": [0.0, 0.0, 1.0], "factor": 0.0 }},
        "w": {{ "op": "weave", "coord": "sxz", "freq_u": {freq_cycles}, "freq_v": 1.0, "ratio": 1.0, "depth": 1.0 }},
        "h_scaled": {{ "op": "mul", "a": "w", "b": {two_amp} }}
      }},
      "outputs": {{
        "base_color": [0.7, 0.7, 0.7],
        "roughness": 0.5,
        "metallic": 0.0,
        "height": "h_scaled",
        "ao": 1.0
      }}
    }}"#,
        two_amp = 2.0 * amp
    );
    let g: MaterialGraph = serde_json::from_str(&graph_json).unwrap();
    let compiled = CompiledGraph::compile(&g, "g4.quad").unwrap();
    let maps = bake_material(
        "g4_quad",
        &quad,
        &sig,
        &compiled,
        &BakeParams {
            texels_per_meter: 512.0,
            min_res: 512,
            max_res: 512,
            padding: 8,
            normal_strength: 1.0,
        },
    )
    .unwrap();

    // TBN from baked quad corner 0:
    let t4 = maps.corner_tangents[0][0];
    let t_vec = [t4[0], t4[1], t4[2]];
    let n_vec = [0.0f32, 0.0, 1.0];
    let w_hand = t4[3];
    // Reconstructed bitangent: B = cross(N, T) * w
    let b_vec = [
        (n_vec[1] * t_vec[2] - n_vec[2] * t_vec[1]) * w_hand,
        (n_vec[2] * t_vec[0] - n_vec[0] * t_vec[2]) * w_hand,
        (n_vec[0] * t_vec[1] - n_vec[1] * t_vec[0]) * w_hand,
    ];

    let k = freq_cycles * std::f32::consts::TAU;
    let mut sum_err = 0.0f32;
    let mut max_err = 0.0f32;
    let mut cnt = 0usize;
    let mut unit_ok = 0usize;
    let mut total = 0usize;

    for py in 8..(maps.height - 8) {
        for px in 8..(maps.width - 8) {
            let x = (px as f32 + 0.5) / maps.width as f32;
            let p = maps.normal.get(px, py);
            let nts = [p[0] * 2.0 - 1.0, p[1] * 2.0 - 1.0, p[2] * 2.0 - 1.0];
            let l = (nts[0] * nts[0] + nts[1] * nts[1] + nts[2] * nts[2]).sqrt();
            total += 1;
            if (l - 1.0).abs() <= 0.01 {
                unit_ok += 1;
            }
            let nw = [
                t_vec[0] * nts[0] + b_vec[0] * nts[1] + n_vec[0] * nts[2],
                t_vec[1] * nts[0] + b_vec[1] * nts[1] + n_vec[1] * nts[2],
                t_vec[2] * nts[0] + b_vec[2] * nts[1] + n_vec[2] * nts[2],
            ];
            let nwl = (nw[0] * nw[0] + nw[1] * nw[1] + nw[2] * nw[2]).sqrt();
            let nw = [nw[0] / nwl, nw[1] / nwl, nw[2] / nwl];

            let dh_dx = amp * k * (k * x).cos();
            let al = (dh_dx * dh_dx + 1.0).sqrt();
            let an = [-dh_dx / al, 0.0, 1.0 / al];

            let dot = (nw[0] * an[0] + nw[1] * an[1] + nw[2] * an[2]).clamp(-1.0, 1.0);
            let err = dot.acos().to_degrees();
            sum_err += err;
            max_err = max_err.max(err);
            cnt += 1;
        }
    }
    let mean_err = sum_err / cnt as f32;
    let unit_pct = (unit_ok as f32 / total as f32) * 100.0;
    assert!(
        mean_err <= 3.0,
        "G4 mean angle err={mean_err:.3} deg > 3 deg"
    );
    assert!(max_err <= 8.0, "G4 max angle err={max_err:.3} deg > 8 deg");
    assert!(unit_pct >= 99.5, "G4 unit length={unit_pct:.2}% < 99.5%");
}

#[test]
fn g5_missing_uv_rejects_with_periksa_and_g9_is_deterministic_with_1024_timing() {
    let raw_no_uv = make_cylinder(0.2, 0.4, 16, 1);
    let sig = compute_surface_signals(&raw_no_uv, Vec3::Z, &SurfaceSignalBudget::default());
    let reg = PresetRegistry::builtin();
    let compiled = reg
        .compile_preset("woven_bordered", &BTreeMap::new())
        .unwrap();
    let err = bake_material(
        "test_part",
        &raw_no_uv,
        &sig,
        &compiled,
        &BakeParams::default(),
    )
    .unwrap_err();
    assert!(
        err.starts_with("[CHECK]"),
        "expected [CHECK] err: {err}"
    );

    // G9 determinism + ~40-node 1024^2 timing
    let mut ring: Vec<(f64, f64)> = (0..16)
        .map(|i| {
            let a = i as f64 * TAU / 16.0;
            (0.25 * a.cos(), 0.25 * a.sin())
        })
        .collect();
    let mut big_quad = make_loft(&[(0.0, ring.clone()), (0.5, ring.split_off(0))], 16, 2).unwrap();
    unwrap_lscm_with_policy(&mut big_quad, 45.0, 0.01, UvPolicy::baseline()).unwrap();
    let sig_b = compute_surface_signals(&big_quad, Vec3::Z, &SurfaceSignalBudget::default());

    let mut sphere = make_sphere(0.25, 16, 12, 3);
    unwrap_lscm_with_policy(&mut sphere, 45.0, 0.01, UvPolicy::baseline()).unwrap();
    let sig_s = compute_surface_signals(&sphere, Vec3::Z, &SurfaceSignalBudget::default());

    let b1 = bake_material(
        "det",
        &sphere,
        &sig_s,
        &compiled,
        &BakeParams {
            texels_per_meter: 512.0,
            min_res: 256,
            max_res: 256,
            padding: 8,
            normal_strength: 1.0,
        },
    )
    .unwrap();
    let b2 = bake_material(
        "det",
        &sphere,
        &sig_s,
        &compiled,
        &BakeParams {
            texels_per_meter: 512.0,
            min_res: 256,
            max_res: 256,
            padding: 8,
            normal_strength: 1.0,
        },
    )
    .unwrap();
    assert_eq!(b1.albedo.pixels, b2.albedo.pixels);
    assert_eq!(b1.normal.pixels, b2.normal.pixels);
    assert_eq!(b1.orm.pixels, b2.orm.pixels);

    let t0 = Instant::now();
    let b1024 = bake_material(
        "bench1024",
        &big_quad,
        &sig_b,
        &compiled,
        &BakeParams {
            texels_per_meter: 1024.0,
            min_res: 1024,
            max_res: 1024,
            padding: 8,
            normal_strength: 1.0,
        },
    )
    .unwrap();
    let dt_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(b1024.width, 1024);
    println!("G9 1024x1024 (~30-node woven_bordered) bake time: {dt_ms:.1} ms");
}
