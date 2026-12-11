# Sculpt locality benchmark — parity section 9

Harness: `core/geometry/examples/sculpt_bench.rs`
(`cargo run -p geometry --example sculpt_bench`, dev profile, median of 3
small-radius dabs after 1 warmup; large-radius figure is a single dab).

Mesh: lat-long sphere built by the harness, radius 1, 1024×512 quad faces =
525,312 verts / 524,288 faces (~1,048,576 triangles, above the §9 gate of
500k tris). Brush center at the equator point (1,0,0) (uniform lat-long
density); Grab mode, strength 0.3.

| Case | Radius | Displaced verts | Time per dab |
|---|---|---|---|
| Small brush | 0.05 | 213 | 2291.8 ms |
| Whole mesh | 3.0 | 525,312 | 2274.2 ms |

## Interpretation (measured, not extrapolated)

- The §9 kernel (uniform-grid affected-set lookup inside
  `deform_sculpt_inner`, cell = brush radius, exact `len() < radius`
  predicate) reduces displacement evaluations per small dab from 525,312
  to 213 (about 2,466× fewer), and the affected set is proven identical
  to brute force by unit tests (`affected_indices_match_brute_force`,
  `grab_result_identical_with_grid_lookup` in `deform/sculpt.rs`).
- End-to-end per-dab wall time does **not** improve at this API level:
  both cases cost ~2.3 s in the dev profile because the fixed per-call
  costs dominate — cloning the 525k-vert mesh, recomputing area-weighted
  vertex normals over 524k faces, and the signed-volume winding pass at
  the end of `deform_sculpt_inner`. The grid build itself is one linear
  counting-sort pass with no per-vertex sqrt/falloff evaluation.
- Conclusion: the remaining bottleneck for headless sculpt dabs on
  ≥500k-tri meshes is the stateless per-call pipeline (clone + normals +
  volume), not the brush scan. A persistent PBVH-style sculpt session
  (Blender's model) would amortize those fixed costs; that is beyond the
  §9 lookup kernel and is recorded here as the profiled next step. The
  same reasoning applies to `quadrify`: no streaming work is justified
  until a profile shows its whole-mesh passes dominate its callers.
- Timings are dev-profile indicative values on the development machine;
  absolute numbers will differ by hardware/profile, the displaced-count
  ratio and the fixed-cost conclusion are the durable findings.
