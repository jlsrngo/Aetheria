# Sculpt locality benchmark — parity section 9

Harness: `core/geometry/examples/sculpt_bench.rs`
(`cargo run -p geometry --example sculpt_bench`, dev profile, median of 3
small-radius dabs after 1 warmup; large-radius figure is a single dab).

Mesh: lat-long sphere built by the harness, radius 1, 1024×512 quad faces =
525,312 verts / 524,288 faces (~1,048,576 triangles, above the §9 gate of
500k tris). Brush center at the equator point (1,0,0) (uniform lat-long
density); Grab mode, strength 0.3.

| Case | Radius | Displaced verts | Stateless (`deform_sculpt`) | Persistent (`SculptSession::apply_dab`) |
|---|---|---|---|---|
| Small brush | 0.05 | 213 | 1713.7 ms | **1.012 ms** (~1,693× faster) |
| Whole mesh | 3.0 | 525,312 | 1773.7 ms | **1147.4 ms** |

## Interpretation (measured, not extrapolated)

- **Stateless `deform_sculpt_inner`:** uniform-grid affected-set lookup (cell = brush radius, exact `len() < radius` predicate, verified equal to brute force by `affected_indices_match_brute_force` & `grab_result_identical_with_grid_lookup`) cuts displacement evaluations from 525,312 to 213 (~2,466× fewer), but per-call wall time stays ~1.71–1.77 s in dev profile due to whole-mesh clone, full vertex-normal rebuild, and full signed-volume winding scan.
- **Persistent PBVH-style [`SculptSession`](file:///e:/JS/Aetheria/core/geometry/src/core/shaping/deform/sculpt_session.rs) (§9 follow-up):** keeps the spatial grid, `vert_faces`, and cached face weighted normals persistent across dabs and updates only moved vertices' hash cells + 1-ring vertex normals (deferring the single outward-winding pass to `into_mesh()`). On the same ≥1M-tri sphere, small-radius dab wall time drops from **`1713.7 ms` to `1.012 ms` (~1,693× faster)**, and whole-mesh radius drops from `1773.7 ms` to `1147.4 ms`.
- Timings are dev-profile indicative values on the development machine (`cargo run -p geometry --example sculpt_bench`); absolute numbers vary by hardware/profile, while the ~1,693× small-dab locality speedup is the durable result.
