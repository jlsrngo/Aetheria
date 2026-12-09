# Attribution & License Notice — Geometry (`core/geometry`)

> **Consolidation Note:** `core/forma-core`, `core/forma-lang`, `core/forma-print`, and `core/forma-wasm` were consolidated into `core/geometry`, and both `core/forma-patches/` and the `enhanced/` staging split (`KernelProfile`) have been retired and merged directly into `core/geometry/src/core/`. The ledger below is preserved strictly as historical provenance for upstream `sculta` and third-party MIT/Apache-2.0 attributions.

- **Upstream Repository:** https://github.com/wrong-nebula/sculta.git
- **Pinned Commit SHA:** `afcc929145b9e225f439472562b7a4cecd4c4e9e`
- **Crate Version:** `0.4.6`
- **License:** GNU General Public License v3.0 or later (`GPL-3.0-or-later`, see [`LICENSE`](./LICENSE))

## Vendored Crates

| Crate | Total Files | Identical | Patched | Overlay |
|---|---:|---:|---:|---:|
| `forma-core` | 67 | 31 | 11 | 25 |
| `forma-lang` | 23 | 16 | 2 | 5 |
| `forma-print` | 10 | 8 | 2 | 0 |
| `forma-wasm` | 2 | 0 | 2 | 0 |

## Saved Patches (`core/forma-patches/`)

- `core/forma-patches/forma-core/src/boolean.rs.patch`: Add boolean_op_profiled dispatching Enhanced profile to enhanced::boolean.
- `core/forma-patches/forma-core/src/deform.rs.patch`: Add declarative sculpt (inflate/grab/pinch/flatten/crease/smooth), 3D Perlin FBM noise, and 3D Worley cellular noise deformers (Loverocks MIT).
- `core/forma-patches/forma-core/src/features.rs.patch`: Delegate symmetry point-on-surface and wall-thickness raycasts onto enhanced::bvh::MeshBvh.
- `core/forma-patches/forma-core/src/lib.rs.patch`: Expose pub mod verify and pub mod enhanced overlays in forma-core crate root.
- `core/forma-patches/forma-core/src/ops.rs.patch`: Add repair_mesh, Taubin smooth, and bridge_face_loops topology operators.
- `core/forma-patches/forma-core/src/primitives.rs.patch`: Add make_loft_smooth, make_sheet_smooth, and profiled loft/sheet entrypoints (Prompt 31 D2/D4/D5).
- `core/forma-patches/forma-core/src/remesh.rs.patch`: Add sdf_boolean_blend and remesh_voxel_ext_profiled dispatching Enhanced QEF placement (Prompt 31 D6).
- `core/forma-patches/forma-core/src/scene.rs.patch`: Add Scene.kernel_profile, OnceLock part BVH/surface_signals cache, and reuse cached BVHs in clearance/features/lint.
- `core/forma-patches/forma-core/src/selector.rs.patch`: Add additive FaceSelector (MatId, MaterialName, Lineage, UvIsland, SpatialSphere, SpatialBox) and EdgeSelector::UvSeam.
- `core/forma-patches/forma-core/src/spatial.rs.patch`: Unify spatial clearance & contact queries onto enhanced::bvh::MeshBvh with cached BVH entrypoints.
- `core/forma-patches/forma-core/tests/fuzz_invariants.rs.patch`: Align debug-mode per-chain timeout/limit to 60s so unoptimized Windows cargo test runs all 300 extreme-argument chains including seed 253 (~30s) without false hang.
- `core/forma-patches/forma-lang/src/lib.rs.patch`: Expose pub mod session, pub mod workflow overlays, keep forma-pipe/forma-dsl dialect aliases, point SPEC_PIPE_GBNF to grammar/forma_pipe.gbnf, and add progressive topic hints for Forma evolution ops.
- `core/forma-patches/forma-lang/src/pipeline.rs.patch`: Wire Scene.kernel_profile to profiled loft/sheet/remesh entrypoints, evolution ops, and variable-profile/tapered sweep keywords.
- `core/forma-patches/forma-print/Cargo.toml.patch`: Drop [[bin]] forma-print entry because Aetheria vendors forma-print as library-only.
- `core/forma-patches/forma-print/src/lib.rs.patch`: Drop pub mod mcp and gate wasm32-incompatible IO/render/export helpers under cfg(not(target_arch = "wasm32")).
- `core/forma-patches/forma-wasm/Cargo.toml.patch`: Keep local Forma description on vendored forma-wasm crate.
- `core/forma-patches/forma-wasm/src/lib.rs.patch`: Preserve forma_* C-ABI export names and add forma_session_verify_quality, forma_session_verify_against, and forma_session_set_profile exports on top of upstream WASM FFI.

## Registered Aetheria Overlays

- `core/forma-core/ATTRIBUTION.md`: Generated upstream provenance and divergence ledger notice.
- `core/forma-core/LICENSE`: Upstream GPL-3.0-or-later LICENSE copied from upstream repository root.
- `core/forma-core/examples/kernel_quality.rs`: Prompt 31 M0/D9: Forma kernel quality & baseline measurement probe.
- `core/forma-core/src/enhanced/boolean.rs`: Prompt 31 M5: Deterministic SoS micro-perturbation recovery for overlapping coplanar booleans.
- `core/forma-core/src/enhanced/bvh.rs`: TextureCraft integration P1 (adapted from TextureCraft, Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0): Unified 12-bin SAH MeshBvh with closest/any/occluded/nearest/aabb/spatial queries.
- `core/forma-core/src/enhanced/loft.rs`: Prompt 31 M2: Chord-length C2 cubic spline loft refinement with minimax dihedral allocation.
- `core/forma-core/src/enhanced/mod.rs`: Prompt 31 M1: KernelProfile (Upstream/Enhanced), adaptive face budget, and deterministic mesh hash.
- `core/forma-core/src/enhanced/quality.rs`: Universal Geometry Engine: Unified deterministic GeometryQualityReport and assembly contact verification.
- `core/forma-core/src/enhanced/remesh.rs`: Prompt 31 M4: Dual-Contouring 3x3 QEF vertex placement with outward normal filter and Surface Nets fallback.
- `core/forma-core/src/enhanced/repair.rs`: Forma Ecosystem Stage 2A (adapted from Hullyeah MIT/Apache-2.0): Non-manifold fin pruning, pinch-vertex split, Newell ear-clip hole filling, debris pruning, and SPD cotangent-Laplacian fairing.
- `core/forma-core/src/enhanced/sdf.rs`: Forma Ecosystem Stage 2A (adapted from Loverocks MIT): Generic analytic/procedural f64 SDF field extraction and smooth half-space algebra.
- `core/forma-core/src/enhanced/sheet.rs`: Prompt 31 M3: Separable bicubic Catmull-Rom sheet refinement with periodic wrap_u.
- `core/forma-core/src/enhanced/surface_signals.rs`: Prompt 33 M1: Deterministic per-vertex geometry surface signals (cotangent curvature, Hammersley BVH AO, bent_normals, thickness, geodesic boundary_dist, axis_height, convex edge_wear).
- `core/forma-core/src/enhanced/surface_view.rs`: TextureCraft integration Batch 2A: Pure-CPU read-only triangulated SurfaceTriMeshView for UvGBuffer & baking.
- `core/forma-core/src/enhanced/surfaces.rs`: Universal Geometry Unification Phase 1: Generic watertight capsule, tapered capsule, open surface sheet, conformal spherical patch, topology-frozen dynamic ribbon, analytical UVs, and radial/cavity/halfspace deformers.
- `core/forma-core/src/enhanced/sweep.rs`: Universal Geometry Engine: Variable multi-profile 3D rail sweep and non-linear tapered curve sweep.
- `core/forma-core/src/enhanced/tangents.rs`: TextureCraft integration Batch 2A (adapted from TextureCraft, Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0): Quad-aware corner tangents and opposing-shell welded smooth normals.
- `core/forma-core/src/enhanced/transfer.rs`: TextureCraft integration P1 (adapted from TextureCraft, Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0): High-to-low surface transfer, fitted cage reach, and hemisphere occlusion/bent-normal/thickness.
- `core/forma-core/src/enhanced/uv_gbuffer.rs`: TextureCraft integration P1 (adapted from TextureCraft, Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0): Canonical per-corner tangents, UvGBuffer, UV seams, island partition, ID colors.
- `core/forma-core/src/verify.rs`: Pure-Rust geometric verification (Chamfer, IoU, sliceability, UV overlap) ported from Forma bench scripts for native/WASM without Python.
- `core/forma-core/tests/enhanced_boolean_tests.rs`: Prompt 31 M5: E4 coplanar boolean classification and verification tests.
- `core/forma-core/tests/enhanced_loft_tests.rs`: Prompt 31 M2: E1a-E1g enhanced loft verification tests.
- `core/forma-core/tests/enhanced_remesh_tests.rs`: Prompt 31 M4: E3a-E3c enhanced dual-contouring remesh verification tests.
- `core/forma-core/tests/enhanced_sheet_tests.rs`: Prompt 31 M3: E2a-E2c enhanced sheet verification tests.
- `core/forma-core/tests/surface_signals_tests.rs`: Prompt 33 M1: G1a AO, G1b edge wear, and G1d curvature verification tests.
- `core/forma-lang/src/session.rs`: Pure-CPU renderer-independent sandboxed FormaSession extracted from aetheria-render.
- `core/forma-lang/src/workflow.rs`: Pure-Rust in-process workflow adapters (eval_with_critique, inspect_route, tx_dispatch, export/process/inspect) verified against forma-cli/mcp/server.
- `core/forma-lang/tests/canonical_tasks_and_cegar.rs`: Aetheria integration tests verifying canonical Forma-Pipe tasks and CEGAR workflow loops.
- `core/forma-lang/tests/kernel_evolution_benchmarks.rs`: Aetheria Forma Kernel Evolution 8-category complex 3D modeling benchmarks.
- `core/forma-lang/tests/prompt31_guards.rs`: Prompt 31 B1/B2 language lock and Upstream determinism guard tests.
