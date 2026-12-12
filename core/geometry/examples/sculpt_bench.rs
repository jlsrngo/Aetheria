//! Sculpt locality benchmark (parity section 9): per-dab `deform_sculpt`
//! cost on a >= 500k-triangle sphere, small brush radius vs whole-mesh
//! radius. Run with: cargo run -p geometry --example sculpt_bench
//! Timings are dev-profile indicative numbers; the documented results live
//! in `benchmarks/sculpt-locality/results.md`.

#![expect(
    clippy::unwrap_used,
    reason = "standalone benchmark harness panics immediately on setup failure"
)]

use geometry::core::math::Vec3;
use geometry::core::shaping::deform::{deform_sculpt, SculptMode, SculptParams, SculptSession};
use geometry::core::PolyMesh;

/// Lat-long sphere with exact segment counts (make_sphere clamps its
/// segment parameters, so the benchmark builds its own >= 500k-tri mesh).
fn big_sphere(radius: f64, u_segs: usize, v_segs: usize, op_id: u32) -> PolyMesh {
    let mut mesh = PolyMesh::new();
    for j in 0..=v_segs {
        let phi = std::f64::consts::PI * j as f64 / v_segs as f64;
        for i in 0..u_segs {
            let theta = std::f64::consts::TAU * i as f64 / u_segs as f64;
            mesh.add_vert(Vec3::new(
                radius * phi.sin() * theta.cos(),
                radius * phi.cos(),
                radius * phi.sin() * theta.sin(),
            ));
        }
    }
    let idx = |i: usize, j: usize| j * u_segs + (i % u_segs);
    for j in 0..v_segs {
        for i in 0..u_segs {
            let (a, b, c, d) = (
                idx(i, j),
                idx(i + 1, j),
                idx(i + 1, j + 1),
                idx(i, j + 1),
            );
            let face: smallvec::SmallVec<[usize; 4]> = [a, b, c, d].into_iter().collect();
            mesh.add_face(face, op_id, None);
        }
    }
    mesh
}
use std::hint::black_box;
use std::time::Instant;

fn bench_ms<F: FnMut()>(iters: usize, mut f: F) -> f64 {
    f(); // warmup
    let mut times = Vec::with_capacity(iters);
    for _ in 0..iters {
        let t0 = Instant::now();
        f();
        times.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    times.sort_by(|a, b| a.total_cmp(&b));
    times[times.len() / 2]
}

fn main() {
    // ~1M triangles (1024 x 512 quads), well above the 500k-tri gate.
    let mesh = big_sphere(1.0, 1024, 512, 1);
    let quad_faces = mesh.faces.len();
    println!(
        "mesh: {} verts, {} faces (~{} tris)",
        mesh.verts.len(),
        quad_faces,
        quad_faces * 2
    );
    // Equator point: lat-long density is uniform there (the pole would
    // over-concentrate vertices inside a small-radius brush).
    let center = Vec3::new(1.0, 0.0, 0.0);
    let dir = Vec3::new(1.0, 0.0, 0.0);

    let count_displaced = |radius: f64| -> usize {
        let out = deform_sculpt(&mesh, SculptMode::Grab, center, radius, 0.3, dir, 0, 1).unwrap();
        out.verts
            .iter()
            .zip(&mesh.verts)
            .filter(|(a, b)| a != b)
            .count()
    };

    let small_radius = 0.05;
    let small_displaced = count_displaced(small_radius);
    let small_ms = bench_ms(3, || {
        black_box(
            deform_sculpt(&mesh, SculptMode::Grab, center, small_radius, 0.3, dir, 0, 1)
                .unwrap(),
        );
    });
    println!(
        "grab r={small_radius}: {small_ms:.1} ms/dab, {small_displaced} verts displaced"
    );

    let large_radius = 3.0;
    let large_displaced = count_displaced(large_radius);
    let large_ms = bench_ms(1, || {
        black_box(
            deform_sculpt(&mesh, SculptMode::Grab, center, large_radius, 0.3, dir, 0, 1)
                .unwrap(),
        );
    });
    println!(
        "grab r={large_radius}: {large_ms:.1} ms/dab, {large_displaced} verts displaced"
    );

    let mut session = SculptSession::new(mesh.clone(), small_radius);
    let sess_small_ms = bench_ms(10, || {
        black_box(
            session
                .apply_dab(
                    SculptMode::Grab,
                    center,
                    small_radius,
                    0.3,
                    dir,
                    SculptParams::default(),
                    2,
                )
                .unwrap(),
        );
    });
    println!(
        "session grab r={small_radius}: {sess_small_ms:.3} ms/dab ({small_displaced} verts displaced)"
    );

    let mut large_session = SculptSession::new(mesh, small_radius);
    let sess_large_ms = bench_ms(1, || {
        black_box(
            large_session
                .apply_dab(
                    SculptMode::Grab,
                    center,
                    large_radius,
                    0.3,
                    dir,
                    SculptParams::default(),
                    3,
                )
                .unwrap(),
        );
    });
    println!(
        "session grab r={large_radius}: {sess_large_ms:.3} ms/dab ({large_displaced} verts displaced)"
    );
}
