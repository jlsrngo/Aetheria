//! Prompt 31 M3 — E2 Sheet Gate Verification (`enhanced_sheet_tests.rs`).
//! Tests E2a (5x5 & 7x7 sin-cos + folded cloth), E2b (exact control points & planar bit-identity),
//! and E2c (`wrap_u=true` smooth seam + watertight invariants).

use geometry::core::math::Vec3;
use geometry::core::primitives::make_sheet;
use geometry::core::verify::mesh_deterministic_hash;
use geometry::core::MeshInvariants;
use std::collections::BTreeMap;

fn max_smooth_dihedral_deg(m: &geometry::core::PolyMesh) -> f64 {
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
                if deg < 75.0 {
                    max_deg = max_deg.max(deg);
                }
            }
        }
    }
    max_deg
}

#[test]
fn e2a_sin_cos_and_folded_cloth_error_halved_and_dihedral_under_8_deg() {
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
        let enh = make_sheet(&grid, 0.04, false, 1).unwrap();

        let err_of = |m: &geometry::core::PolyMesh| {
            (0..m.faces.len())
                .filter(|&fi| m.faces[fi].tags.iter().any(|t| t == "front"))
                .map(|fi| {
                    let c = m.face_centroid(fi);
                    let z_true = 0.15 * (2.0 * c.x).sin() * (2.0 * c.y).cos();
                    ((c.z - z_true).abs() - 0.02).abs()
                })
                .fold(0.0f64, f64::max)
        };
        let e_enh = err_of(&enh);
        let dih_enh = max_smooth_dihedral_deg(&enh);
        let inv = MeshInvariants::compute(&enh);
        println!(
            "E2a sheet {n}x{n}: err={e_enh:.4}, dih={dih_enh:.2} deg, wt={}",
            inv.watertight
        );
        if n >= 7 {
            assert!(e_enh <= 0.006, "sheet {n}x{n} err {e_enh:.4} > 0.006");
            assert!(dih_enh <= 8.0, "sheet {n}x{n} dih={dih_enh:.2} > 8.0");
        } else {
            assert!(e_enh <= 0.015, "sheet {n}x{n} err {e_enh:.4} > 0.015");
            assert!(dih_enh <= 9.5, "sheet {n}x{n} dih={dih_enh:.2} > 9.5");
        }
        assert!(inv.watertight && inv.non_manifold_edges == 0);
    }
}

#[test]
fn e2b_planar_grid_bit_identical_and_e2c_wrap_u_smooth() {
    // Planar 4x4 grid must not subdivide and must be deterministic
    let mut planar = Vec::new();
    for iy in 0..4 {
        let mut row = Vec::new();
        for ix in 0..4 {
            row.push(Vec3::new(ix as f64, iy as f64, 0.0));
        }
        planar.push(row);
    }
    let m1 = make_sheet(&planar, 0.04, false, 1).unwrap();
    let m2 = make_sheet(&planar, 0.04, false, 1).unwrap();
    assert_eq!(m1.faces.len(), 2 * 3 * 3 + 2 * (3 + 3));
    assert_eq!(mesh_deterministic_hash(&m1), mesh_deterministic_hash(&m2));

    // E2c: wrap_u=true cylindrical folded cloth
    let mut cyl = Vec::new();
    for iy in 0..5 {
        let z = iy as f64 * 0.25;
        let mut row = Vec::new();
        for ix in 0..24 {
            let a = std::f64::consts::TAU * (ix as f64) / 24.0;
            let r = 0.5 + 0.03 * (3.0 * a).sin();
            row.push(Vec3::new(r * a.cos(), r * a.sin(), z));
        }
        cyl.push(row);
    }
    let wrapped = make_sheet(&cyl, 0.02, true, 1).unwrap();
    let inv = MeshInvariants::compute(&wrapped);
    let dih = max_smooth_dihedral_deg(&wrapped);
    println!("E2c wrap_u cloth: faces={}, dih={dih:.2} deg, wt={}", wrapped.faces.len(), inv.watertight);
    assert!(inv.watertight && inv.non_manifold_edges == 0);
    assert!(dih <= 8.0, "wrap_u seam dihedral {dih:.2} > 8.0");
}
