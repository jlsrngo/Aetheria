# Geometry — Geometry Kernel Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Geometry (`core/geometry` + `core/conditioning` + `core/render-cpu` spatial BVH)

## 1. Purpose

`core/geometry` (incorporating the Forma/Sculta polyhedral kernel) is Aetheria’s sole authoritative geometry subsystem. It owns the representation, construction, modification, surface analysis, non-destructive modifier stacks, stylized stroke FX, and validation of all 3D geometric data.

`core/geometry` is a pure-CPU domain kernel, not the semantic planner that decides what an object means (`Construction` in `core/scene-core`) and not the application orchestrator (`core/studio-host` / `core/llm-runtime`).

## 2. Stable Responsibilities

`core/geometry` is the sole authoritative owner within Aetheria for:
- geometric representations (`PolyMesh`) and geometry-level attributes;
- primitive, organic, loft, sweep, revolve, NURBS/surface, Boolean, SDF, and declarative sculpting operations (`core/geometry/src/core/`);
- non-destructive procedural modifier stacks (`core/geometry/src/modifiers/`) and stylized anime 2D-in-3D stroke FX (`core/geometry/src/stroke_fx/`);
- topology-aware modification, bevel/extrude/inset/shell/subdivision, and deformation;
- geometry surface signals (curvature, thickness, AO, geodesic/UV signals) and spatial BVH queries;
- transactional script evaluation (**Forma-Pipe** / **Forma-Lang** / `core/geometry/src/lang/` / `grammar/forma_pipe.gbnf`);
- geometry-level validation and interchange (`GLB`, `OBJ`, `STL`, `STEP`, `3MF`).

Companion geometry-pipeline authorities:
- **Conditioning (`core/conditioning`)**: post-construction mesh conditioning (manifold repair, remeshing, decimation, quadrification, near-linear UV packing). It conditions geometry output; it never replaces `core/geometry` as the authoring kernel. Since GEO-04, its voxel remeshing and UV unwrap/pack delegate to the canonical `core/geometry` implementations; conditioning retains repair, decimation, quadrification, and print-prep adapters.
- **Spatial BVH & CPU Oracle (`core/render-cpu`)**: SIMD BVH4 spatial ray-picking and offline CPU OpenPBR visual oracle.

## 3. Explicit Non-Responsibilities

`core/geometry` does not own:
- high-level semantic interpretation or object-assembly planning (`Construction`);
- skeleton design, IK, skinning, or rig constraints (`core/rigging`);
- animation timelines, motion evaluation, or physics (`core/motion`);
- material graphs or texture baking (`core/material`);
- GPU rendering (`core/render-gpu`) or Studio UI (`apps/`).

## 4. Where to Implement Geometry Improvements & Updates (Never Build a Tandingan)

**Hard rule:** If a 3D shape, silhouette, Boolean, organic sculpt, loft/sweep, UV unwrap, mesh repair, or deformation looks wrong or lacks a capability, **never** create a separate mesh generator, character builder, or procedural geometry module inside `core/scene-core`, `core/render-gpu`, `core/studio-host`, or `apps/`. Implement the upgrade strictly in the owning crate:

| Improvement / Fix Needed | Exact Place to Implement | Notes |
|---|---|---|
| Core modeling, loft/sweep/surface, SDF/sculpt, deformation, modifiers, stroke FX, or surface-signal ops | `core/geometry/src/{core,modifiers,stroke_fx}/` + expose op in `core/geometry/src/lang/` & `grammar/forma_pipe.gbnf` | Follow [ACCEPTANCE.md](ACCEPTANCE.md) (no `enhanced/` splits; direct core patches with human Before-vs-After validation). |
| Mesh repair, watertightness, remesh, quad retopo, or UV packing speed/quality | `core/geometry/src/core/shaping/remesh/` (voxel remesh) + `core/geometry/src/core/surface/uv/` (UV unwrap/pack); `core/conditioning/src/` for repair/quadrify/print adapters (wired via `core/scene-core/src/bridges/hullyeah_bridge.rs`) | Never duplicate mesh repair/remesh outside their canonical owners (geometry for voxel remesh/UV since GEO-04; conditioning for print repair/quadrify). |
| Ray-picking speed / BVH acceleration | `core/render-cpu/src/bvh/` (wired via `core/scene-core/src/bridges/jolteon_bridge.rs`) | Never write brute-force ray-triangle loops in `core/scene-core`. |
| Translating user/LLM intent into multi-part assembly plans | `core/scene-core/src/construction/` (`ConstructionIr` -> `FormaSession`) | Plans & composes Forma ops; never emits raw vertices outside `core/geometry`. |

### Adding a new module in `core/geometry`

General rules live in [ARCHITECTURE.md](ARCHITECTURE.md) §3; below is the geometry-specific placement map. If no row fits, extend an existing module instead of inventing a new folder. Geometry follows the feature-file convention of §3: one node kind, field family, operator, modifier, brush, or sculpt mode per `snake_case.rs` file in its concern folder (e.g. `nodes/<feature>.rs`, `modifiers/<modifier>.rs`, `core/model/ops/<operator>.rs`), with the central enum and dispatch kept in the folder `mod.rs` or graph module, the feature's evaluation and in-file tests in the feature file, and public paths preserved by re-export. Multi-feature accumulator files are split along existing seams instead of grown further.

| New module kind | Exact folder | Declare / re-export |
|---|---|---|
| Mesh/scene kernel, primitives, ops, selectors, features, instancing, quality, verify, invariants | `core/geometry/src/core/model/` | `pub mod` in `model/mod.rs` + `pub use model::<module>` in `core/mod.rs` |
| Booleans, SDF fields, analytic surfaces | `core/geometry/src/core/csg/` | `pub mod` in `csg/mod.rs` + `pub use csg::<module>` in `core/mod.rs` |
| Deformers, curves/sketches, generic surfaces, sweeps, remesh, repair/fairing | `core/geometry/src/core/shaping/` | `pub mod` in `shaping/mod.rs` + `pub use shaping::<module>` in `core/mod.rs` |
| Surface signals/views, tangents, transfer, UV unwrap/G-buffer/policy | `core/geometry/src/core/surface/` | `pub mod` in `surface/mod.rs` + `pub use surface::<module>` in `core/mod.rs` |
| Import, export (glTF/OBJ/STL/3MF/STEP), export options | `core/geometry/src/core/io/` | `pub mod` in `io/mod.rs` + `pub use io::<module>` in `core/mod.rs` |
| BVH queries, spatial inspection | `core/geometry/src/core/queries/` | `pub mod` in `queries/mod.rs` + `pub use queries::<module>` in `core/mod.rs` |
| Vector/transform math, length units | `core/geometry/src/core/foundation/` | `pub mod` in `foundation/mod.rs` + `pub use foundation::<module>` in `core/mod.rs` |
| Headless software preview renderer | `core/geometry/src/core/render/` (module's own folder, e.g. `render/camera.rs` pattern) | Declare submodule in `render/mod.rs`; `core::render` path unchanged |
| Non-destructive modifier / stroke FX / 3D-print concern | `core/geometry/src/{modifiers,stroke_fx,print}/` | Follow that folder's existing `mod.rs` pattern |
| New Forma-Pipe declarative operation | `core/geometry/src/lang/` (+ submodules `pipeline`/`compact`/`session`/`workflow`) + `grammar/forma_pipe.gbnf` | Grammar/parse/transaction only; execution delegates to `core/` |

**Steps:** create `snake_case.rs` in the folder above → `pub mod` in its `mod.rs` → `pub use <group>::<module>` in `src/core/mod.rs` (keeps `geometry::core::<module>` valid) → public types in root `lib.rs` re-exports only if public API → never `use crate::lang` from `core/` → mesh-changing ops must preserve watertightness/invariants (see §6) → tests (in-file or `tests/` style) → update §4/§7 here → `cargo check -p geometry --tests` + `cargo test -p geometry`.

## 5. Relationship with Other Subsystems

- **Construction** plans *what* parts, spatial relations, and constraints exist and translates them into Forma calls; **`core/geometry`** executes all geometry operations.
- **`core/rigging`** binds skeletons and deforms `geometry::PolyMesh` via `rig_core_bridge`.
- **`core/material`** consumes UVs, normals, positions, and `geometry::core::surface_signals` to bake PBR/NPR maps.
- **`core/render-gpu`** receives converted Y-up `MeshData` through explicit bridges (`forma_bridge` / `rig_core_bridge` / `unified_scene`).

## 6. Geometry Conventions & Validation

- **Coordinate space:** Right-handed **Z-up** in meters (`1.0 = 1.0 m`). Conversion to Render Y-up (`(x, z, -y)`) occurs strictly at explicit bridges.
- **Validation:** Check index validity, manifoldness, normal winding, UV bounds, and watertightness (`core/geometry/src/core/model/verify.rs` + `core/scene-core/tests/forma_integration_tests.rs`).

## 7. Implementation Reference (Current `main`)

- **Crates:** `core/geometry` (`core/{model,csg,shaping,surface,io,queries,foundation,render}/`, `modifiers/`, `stroke_fx/`, `lang/`, `print/`), `core/geometry/wasm`, `core/conditioning`, `core/render-cpu`.
- **Engine bridges:** `core/scene-core/src/bridges/{forma_bridge,hullyeah_bridge,jolteon_bridge}.rs`.
- **Browser WASM:** `core/geometry/wasm` -> `apps/public/wasm/geometry.wasm` (tested by `apps/src/lib/geometry/geometryRuntime.test.ts`).
- **Tests:** `cargo test -p geometry -p conditioning` and `cargo test -p scene-core --test forma_integration_tests`.

## 8. Governing Rule

**`core/geometry` owns geometry execution and geometry truth.** Higher-level systems may describe, plan, condition, bind, or render geometry, but they never establish a second authoritative geometry kernel.
