//! Forma Kernel Quality & Baseline Measurement Probe (`kernel_quality.rs`).
//!
//! Measures §1.2 Boolean Fuzz (generic / aligned-coplanar / touching-grazing),
//! E1 Loft (sphere K=5/9/17 + vase K=6), E2 Sheet (5x5/7x7 sin-cos, folded cloth, wrap_u),
//! E3 Remesh (box, thin plate, cylinder, sphere), and E5 conditional ops
//! (deform bend, solidify, decimate, sweep), writing JSON to `--out <path>`.

use geometry::core::boolean::{boolean_op, BoolOp};
use geometry::core::deform::{deform_simple, solidify_mesh};
use geometry::core::math::Vec3;
use geometry::core::mesh::PolyMesh;
use geometry::core::ops::{decimate_mesh, subsurf_catmull_clark};
use geometry::core::primitives::{
    make_box, make_cone, make_cylinder, make_loft, make_sheet, make_sphere, make_sweep, make_torus,
};
use geometry::core::remesh::remesh_voxel;
use geometry::core::MeshInvariants;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::time::Instant;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }
    fn pick(&mut self, n: usize) -> usize {
        ((self.next() * n as f64) as usize).min(n - 1)
    }
}

fn shape(kind: usize, rng: &mut Rng, aligned: bool) -> PolyMesh {
    let q = |rng: &mut Rng, lo: f64, hi: f64| -> f64 {
        let v = rng.range(lo, hi);
        if aligned {
            (v / 0.25).round().max(1.0) * 0.25
        } else {
            v
        }
    };
    match kind {
        0 => make_box(q(rng, 0.3, 1.6), q(rng, 0.3, 1.6), q(rng, 0.3, 1.6), 1),
        1 => make_cylinder(q(rng, 0.25, 0.8), q(rng, 0.3, 1.6), 32, 1),
        2 => make_sphere(q(rng, 0.25, 0.9), 32, 16, 1),
        3 => make_torus(q(rng, 0.5, 0.9), q(rng, 0.12, 0.3), 32, 16, 1),
        _ => make_cone(q(rng, 0.3, 0.8), q(rng, 0.0, 0.4), q(rng, 0.4, 1.4), 32, 1),
    }
}

fn ok_topo(m: &PolyMesh) -> bool {
    if m.faces.is_empty() {
        return true;
    }
    let i = MeshInvariants::compute(m);
    i.watertight
        && i.consistent_winding
        && i.non_manifold_edges == 0
        && i.boundary_edges == 0
        && i.nan_verts == 0
}

fn vol(m: &PolyMesh) -> f64 {
    if m.faces.is_empty() {
        0.0
    } else {
        MeshInvariants::compute(m).volume
    }
}

fn nearest(m: &PolyMesh, p: Vec3) -> f64 {
    m.verts
        .iter()
        .map(|v| (*v - p).len())
        .fold(f64::INFINITY, f64::min)
}

fn max_adjacent_dihedral_deg(m: &PolyMesh) -> f64 {
    use std::collections::BTreeMap;
    let mut edge_faces: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (fi, f) in m.faces.iter().enumerate() {
        let n = f.verts.len();
        for k in 0..n {
            let a = f.verts[k];
            let b = f.verts[(k + 1) % n];
            let key = if a < b { (a, b) } else { (b, a) };
            edge_faces.entry(key).or_default().push(fi);
        }
    }
    let mut max_deg = 0.0f64;
    for fs in edge_faces.values() {
        if fs.len() == 2 {
            let n0 = m.face_normal(fs[0]);
            let n1 = m.face_normal(fs[1]);
            if n0.len() > 1e-12 && n1.len() > 1e-12 {
                let deg = n0.dot(n1).clamp(-1.0, 1.0).acos().to_degrees();
                if deg < 85.0 {
                    // ignore sharp cap boundaries (90 deg) when measuring smooth side curvature
                    max_deg = max_deg.max(deg);
                }
            }
        }
    }
    max_deg
}

fn boolean_fuzz(fast: bool) -> Value {
    println!("== BOOLEAN FUZZ (deterministik, seed tetap) ==");
    let counts = if fast {
        [("generic", 60usize, 11u64), ("aligned/koplanar", 100, 22), ("touching/grazing", 50, 33)]
    } else {
        [("generic", 500usize, 11u64), ("aligned/koplanar", 500, 22), ("touching/grazing", 300, 33)]
    };
    let mut rows = Vec::new();
    for (class, n, seed) in counts {
        let mut rng = Rng(seed);
        let (mut total, mut err, mut topo_bad, mut vol_bad, mut vol_checked) = (0usize, 0, 0, 0, 0);
        let (mut touch_only, mut overlap_bad) = (0usize, 0usize);
        let t0 = Instant::now();
        for _ in 0..n {
            let aligned = class.starts_with("aligned");
            let ka = rng.pick(5);
            let kb = rng.pick(5);
            let mut a = shape(ka, &mut rng, aligned);
            let mut b = shape(kb, &mut rng, aligned);
            if a.faces.is_empty() || b.faces.is_empty() {
                continue;
            }
            match class {
                "generic" => {
                    b.rotate_deg(
                        rng.range(0.0, 90.0),
                        rng.range(0.0, 90.0),
                        rng.range(0.0, 90.0),
                    );
                    b.translate(Vec3::new(
                        rng.range(-0.7, 0.7),
                        rng.range(-0.7, 0.7),
                        rng.range(-0.7, 0.7),
                    ));
                }
                "aligned/koplanar" => {
                    let d = |rng: &mut Rng| (rng.range(-0.8, 0.8) / 0.25).round() * 0.25;
                    b.translate(Vec3::new(d(&mut rng), d(&mut rng), d(&mut rng)));
                }
                _ => {
                    a = make_box(1.0, 1.0, 1.0, 1);
                    b = make_box(rng.range(0.4, 1.2), rng.range(0.4, 1.2), rng.range(0.4, 1.2), 1);
                    let eps = [0.0, 1e-9, -1e-9, 1e-7][rng.pick(4)];
                    let bb = b.aabb();
                    let sx = (bb.max.x - bb.min.x) * 0.5;
                    b.translate(Vec3::new(0.5 + sx - eps, 0.0, 0.0));
                }
            }
            let va = vol(&a);
            let vb = vol(&b);
            let u = boolean_op(&a, &b, BoolOp::Union, None, 2);
            let d = boolean_op(&a, &b, BoolOp::Difference, None, 2);
            let i = boolean_op(&a, &b, BoolOp::Intersect, None, 2);
            total += 3;
            let touching = class.starts_with("touching");
            let mut all_ok = true;
            for (name, r) in [("U", &u), ("D", &d), ("I", &i)] {
                match r {
                    Err(_) => {
                        if !(name == "I" && touching) {
                            err += 1;
                        }
                        all_ok = false;
                    }
                    Ok(m) => {
                        if !ok_topo(m) {
                            topo_bad += 1;
                            all_ok = false;
                            if let Ok(ii) = &i {
                                if vol(ii) <= 1e-9 {
                                    touch_only += 1;
                                } else {
                                    overlap_bad += 1;
                                }
                            }
                        }
                    }
                }
            }
            if all_ok {
                if let (Ok(u), Ok(d), Ok(i)) = (&u, &d, &i) {
                    vol_checked += 1;
                    let (vu, vd, vi) = (vol(u), vol(d), vol(i));
                    let tol = 1e-6 * (va + vb);
                    if (vu + vi - va - vb).abs() > tol || (vd - (va - vi)).abs() > tol {
                        vol_bad += 1;
                    }
                }
            }
        }
        let secs = t0.elapsed().as_secs_f64();
        println!(
            "{class:<18} ops={total:<5} Err={err:<4} topo_bad={topo_bad:<4} (touch={touch_only}, overlap={overlap_bad}) vol_bad={vol_bad}/{vol_checked} t={secs:.2}s"
        );
        rows.push(json!({
            "class": class, "seed": seed, "ops": total, "err": err,
            "topo_bad": topo_bad, "touch_only": touch_only, "overlap_bad": overlap_bad,
            "vol_checked": vol_checked, "vol_bad": vol_bad, "seconds": secs
        }));
    }
    Value::Array(rows)
}

fn loft_probe() -> Value {
    println!("\n== E1 LOFT (bola R=1 & vas) ==");
    let segs = 64usize;
    let mut rows = Vec::new();
    for k in [5usize, 9, 17] {
        let secs: Vec<(f64, Vec<(f64, f64)>)> = (0..k)
            .map(|s| {
                let th = (12.0 + 156.0 * (s as f64) / ((k - 1) as f64)).to_radians();
                let (z, r) = (th.cos(), th.sin());
                let ring: Vec<(f64, f64)> = (0..segs)
                    .map(|i| {
                        let a = std::f64::consts::TAU * (i as f64) / (segs as f64);
                        (r * a.cos(), r * a.sin())
                    })
                    .collect();
                (z, ring)
            })
            .collect();
        let m = make_loft(&secs, segs, 1).expect("loft sphere");
        let side = m.faces.len().saturating_sub(2);
        let mut max_rad = 0.0f64;
        let mut max_dih = 0.0f64;
        for fi in 0..side {
            let c = m.face_centroid(fi);
            max_rad = max_rad.max((c.len() - 1.0).abs());
            if fi + segs < side {
                let n0 = m.face_normal(fi);
                let n1 = m.face_normal(fi + segs);
                max_dih = max_dih.max(n0.dot(n1).clamp(-1.0, 1.0).acos().to_degrees());
            }
        }
        let v0 = vol(&m);
        println!(
            "sphere K={k:<2}: faces={:<5} max_rad_err={:.4} ({:.2}%) max_dih={:.1} deg vol={:.4}",
            m.faces.len(),
            max_rad,
            max_rad * 100.0,
            max_dih,
            v0
        );
        rows.push(json!({
            "shape": "sphere", "k": k, "faces": m.faces.len(),
            "max_radial_err": max_rad, "max_dihedral_deg": max_dih, "volume": v0, "watertight": ok_topo(&m)
        }));
    }

    // Vase r(z) = 0.5 + 0.3 * sin(2.5 * z), K=6 on z in [0, 2]
    let k = 6usize;
    let vase_secs: Vec<(f64, Vec<(f64, f64)>)> = (0..k)
        .map(|s| {
            let z = 2.0 * (s as f64) / ((k - 1) as f64);
            let r = 0.5 + 0.3 * (2.5 * z).sin();
            let ring: Vec<(f64, f64)> = (0..segs)
                .map(|i| {
                    let a = std::f64::consts::TAU * (i as f64) / (segs as f64);
                    (r * a.cos(), r * a.sin())
                })
                .collect();
            (z, ring)
        })
        .collect();
    let vm = make_loft(&vase_secs, segs, 1).expect("loft vase");
    let vside = vm.faces.len().saturating_sub(2);
    let mut vmax_rad = 0.0f64;
    let mut vmax_dih = 0.0f64;
    for fi in 0..vside {
        let c = vm.face_centroid(fi);
        let r_true = 0.5 + 0.3 * (2.5 * c.z).sin();
        let r_meas = (c.x * c.x + c.y * c.y).sqrt();
        vmax_rad = vmax_rad.max((r_meas - r_true).abs());
        if fi + segs < vside {
            let n0 = vm.face_normal(fi);
            let n1 = vm.face_normal(fi + segs);
            vmax_dih = vmax_dih.max(n0.dot(n1).clamp(-1.0, 1.0).acos().to_degrees());
        }
    }
    println!(
        "vase   K=6 : faces={:<5} max_rad_err={:.4} max_dih={:.1} deg watertight={}",
        vm.faces.len(),
        vmax_rad,
        vmax_dih,
        ok_topo(&vm)
    );
    rows.push(json!({
        "shape": "vase", "k": k, "faces": vm.faces.len(),
        "max_radial_err": vmax_rad, "max_dihedral_deg": vmax_dih, "watertight": ok_topo(&vm)
    }));
    Value::Array(rows)
}

fn sheet_probe() -> Value {
    println!("\n== E2 SHEET (5x5, 7x7 sin-cos & wrap_u) ==");
    let mut rows = Vec::new();
    for n in [5usize, 7] {
        let mut grid = Vec::with_capacity(n);
        for iy in 0..n {
            let y = -1.0 + 2.0 * (iy as f64) / ((n - 1) as f64);
            let mut row = Vec::with_capacity(n);
            for ix in 0..n {
                let x = -1.0 + 2.0 * (ix as f64) / ((n - 1) as f64);
                let z = 0.15 * (2.0 * x).sin() * (2.0 * y).cos();
                row.push(Vec3::new(x, y, z));
            }
            grid.push(row);
        }
        let m = make_sheet(&grid, 0.04, false, 1).expect("make_sheet");
        let mut max_err = 0.0f64;
        for fi in 0..m.faces.len() {
            let c = m.face_centroid(fi);
            let z_true = 0.15 * (2.0 * c.x).sin() * (2.0 * c.y).cos();
            // top surface offset is +0.02, bottom -0.02
            let err = ((c.z - z_true).abs() - 0.02).abs();
            max_err = max_err.max(err);
        }
        let max_dih = max_adjacent_dihedral_deg(&m);
        println!(
            "sheet {n}x{n}  : faces={:<5} max_err={:.4} max_dih={:.1} deg watertight={}",
            m.faces.len(),
            max_err,
            max_dih,
            ok_topo(&m)
        );
        rows.push(json!({
            "kind": format!("sin_cos_{n}x{n}"), "faces": m.faces.len(),
            "max_err": max_err, "max_dihedral_deg": max_dih, "watertight": ok_topo(&m)
        }));
    }
    Value::Array(rows)
}

fn remesh_probe() -> Value {
    println!("\n== E3 REMESH (kotak, pelat, silinder, bola) ==");
    let mut rows = Vec::new();
    for (name, sx, sy, sz) in [("kotak", 1.0, 1.0, 1.0), ("pelat", 1.0, 1.0, 0.03)] {
        for h in [0.0, 0.05] {
            let src = make_box(sx, sy, sz, 1);
            let v0 = vol(&src);
            let t0 = Instant::now();
            match remesh_voxel(&src, h, 2) {
                Err(e) => println!("{name} h={h}: Err {e}"),
                Ok(r) => {
                    let mut worst = 0.0f64;
                    for &x in &[-0.5, 0.5] {
                        for &y in &[-0.5, 0.5] {
                            for &z in &[-0.5 * sz, 0.5 * sz] {
                                worst = worst.max(nearest(&r, Vec3::new(x * sx, y * sy, z)));
                            }
                        }
                    }
                    let inv = MeshInvariants::compute(&r);
                    let pct = 100.0 * worst / sx.min(sy).min(sz);
                    println!(
                        "{name:<8} voxel={h:<5} faces={:<6} wt={} vol/v0={:.3} corner_err={:.4} ({:.1}%) t={:.2}s",
                        r.faces.len(),
                        inv.watertight,
                        inv.volume / v0,
                        worst,
                        pct,
                        t0.elapsed().as_secs_f64()
                    );
                    rows.push(json!({
                        "shape": name, "voxel": h, "faces": r.faces.len(),
                        "watertight": inv.watertight, "vol_ratio": inv.volume / v0,
                        "corner_err": worst, "corner_err_pct": pct,
                        "seconds": t0.elapsed().as_secs_f64()
                    }));
                }
            }
        }
    }
    for (name, src) in [
        ("silinder", make_cylinder(0.5, 1.2, 32, 1)),
        ("bola", make_sphere(0.6, 32, 16, 1)),
    ] {
        let v0 = vol(&src);
        let t0 = Instant::now();
        if let Ok(r) = remesh_voxel(&src, 0.0, 2) {
            let inv = MeshInvariants::compute(&r);
            println!(
                "{name:<8} voxel=0     faces={:<6} wt={} vol/v0={:.4} t={:.2}s",
                r.faces.len(),
                inv.watertight,
                inv.volume / v0,
                t0.elapsed().as_secs_f64()
            );
            rows.push(json!({
                "shape": name, "voxel": 0.0, "faces": r.faces.len(),
                "watertight": inv.watertight, "vol_ratio": inv.volume / v0,
                "seconds": t0.elapsed().as_secs_f64()
            }));
        }
    }
    Value::Array(rows)
}

fn e5_conditional_probe() -> Value {
    println!("\n== E5 OP BERSYARAT (deform bend, solidify, decimate, sweep) ==");
    // 1. deform("bend") 90 deg on 1 x 0.2 x 0.2 box along x, subdivs=0
    let bar = make_box(1.0, 0.2, 0.2, 1);
    let bent = deform_simple(&bar, "bend", 'x', 90.0, 0.0, 0, 2).expect("deform bend");
    let bend_dih = max_adjacent_dihedral_deg(&bent);
    let bend_wt = ok_topo(&bent);
    println!("deform_bend 90deg (subdivs=0): faces={} max_dih={:.1} deg wt={}", bent.faces.len(), bend_dih, bend_wt);

    // 2. solidify(0.05) on sphere
    let sph = make_sphere(0.6, 24, 12, 1);
    let sol = solidify_mesh(&sph, 0.05, 0.0, false, 2).expect("solidify");
    let sol_wt = ok_topo(&sol);
    println!("solidify(0.05) sphere        : faces={} vol={:.4} wt={}", sol.faces.len(), vol(&sol), sol_wt);

    // 3. decimate(0.25) on subdivided sphere
    let sub_sph = subsurf_catmull_clark(&sph, 1, 2);
    let tags_before: BTreeSet<String> = sub_sph.faces.iter().flat_map(|f| f.tags.iter().cloned()).collect();
    let dec = decimate_mesh(&sub_sph, 0.25, None, 3).expect("decimate");
    let tags_after: BTreeSet<String> = dec.faces.iter().flat_map(|f| f.tags.iter().cloned()).collect();
    let max_rad_err = dec.verts.iter().map(|v| (v.len() - 0.6).abs()).fold(0.0f64, f64::max);
    let diag = (sub_sph.aabb().max - sub_sph.aabb().min).len();
    println!(
        "decimate(0.25) subsurf sphere: faces {}->{} hausdorff/diag={:.2}% tags_kept={}/{}",
        sub_sph.faces.len(),
        dec.faces.len(),
        100.0 * max_rad_err / diag.max(1e-9),
        tags_after.len(),
        tags_before.len()
    );

    // 4. sweep square profile along 3D helix curve
    let prof = vec![(-0.08, -0.08), (0.08, -0.08), (0.08, 0.08), (-0.08, 0.08)];
    let path: Vec<Vec3> = (0..25)
        .map(|i| {
            let t = (i as f64) / 24.0 * std::f64::consts::PI;
            Vec3::new(0.5 * t.cos(), 0.5 * t.sin(), 0.4 * t)
        })
        .collect();
    let sw = make_sweep(&prof, &path, false, 2).expect("sweep");
    println!("sweep helix                  : faces={} wt={}", sw.faces.len(), ok_topo(&sw));

    json!({
        "deform_bend": { "faces": bent.faces.len(), "max_dihedral_deg": bend_dih, "watertight": bend_wt },
        "solidify_sphere": { "faces": sol.faces.len(), "volume": vol(&sol), "watertight": sol_wt },
        "decimate_sphere": {
            "faces_before": sub_sph.faces.len(), "faces_after": dec.faces.len(),
            "hausdorff_pct_diag": 100.0 * max_rad_err / diag.max(1e-9),
            "tags_before": tags_before.len(), "tags_after": tags_after.len()
        },
        "sweep_helix": { "faces": sw.faces.len(), "watertight": ok_topo(&sw) }
    })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let fast = args.iter().any(|a| a == "--fast");
    let out_path = args
        .windows(2)
        .find(|w| w[0] == "--out")
        .map(|w| w[1].clone())
        .unwrap_or_else(|| "benchmarks/forma-kernel/report.json".to_string());

    let report = json!({
        "boolean_fuzz": boolean_fuzz(fast),
        "e1_loft": loft_probe(),
        "e2_sheet": sheet_probe(),
        "e3_remesh": remesh_probe(),
        "e5_conditional": e5_conditional_probe(),
    });

    if let Some(parent) = std::path::Path::new(&out_path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&out_path, serde_json::to_string_pretty(&report).unwrap()).expect("write report");
    println!("\nWrote report to {out_path}");
}
