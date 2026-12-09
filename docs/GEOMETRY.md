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
- **Conditioning (`core/conditioning`)**: post-construction mesh conditioning (manifold repair, remeshing, decimation, quadrification, near-linear UV packing). It conditions geometry output; it never replaces `core/geometry` as the authoring kernel.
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
| Mesh repair, watertightness, remesh, quad retopo, or UV packing speed/quality | `core/conditioning/src/` (wired via `core/scene-core/src/bridges/hullyeah_bridge.rs`) | Never duplicate mesh repair/remesh outside `core/conditioning`. |
| Ray-picking speed / BVH acceleration | `core/render-cpu/src/bvh/` (wired via `core/scene-core/src/bridges/jolteon_bridge.rs`) | Never write brute-force ray-triangle loops in `core/scene-core`. |
| Translating user/LLM intent into multi-part assembly plans | `core/scene-core/src/construction/` (`ConstructionIr` -> `FormaSession`) | Plans & composes Forma ops; never emits raw vertices outside `core/geometry`. |

## 5. Relationship with Other Subsystems

- **Construction** plans *what* parts, spatial relations, and constraints exist and translates them into Forma calls; **`core/geometry`** executes all geometry operations.
- **`core/rigging`** binds skeletons and deforms `geometry::PolyMesh` via `rig_core_bridge`.
- **`core/material`** consumes UVs, normals, positions, and `geometry::core::surface_signals` to bake PBR/NPR maps.
- **`core/render-gpu`** receives converted Y-up `MeshData` through explicit bridges (`forma_bridge` / `rig_core_bridge` / `unified_scene`).

## 6. Geometry Conventions & Validation

- **Coordinate space:** Right-handed **Z-up** in meters (`1.0 = 1.0 m`). Conversion to Render Y-up (`(x, z, -y)`) occurs strictly at explicit bridges.
- **Validation:** Check index validity, manifoldness, normal winding, UV bounds, and watertightness (`core/geometry/src/verify.rs` + `core/scene-core/tests/forma_integration_tests.rs`).

## 7. Implementation Reference (Current `main`)

- **Crates:** `core/geometry` (`core/`, `modifiers/`, `stroke_fx/`, `lang/`, `print/`, `verify.rs`), `core/geometry/wasm`, `core/conditioning`, `core/render-cpu`.
- **Engine bridges:** `core/scene-core/src/bridges/{forma_bridge,hullyeah_bridge,jolteon_bridge}.rs`.
- **Browser WASM:** `core/geometry/wasm` -> `apps/public/wasm/geometry.wasm` (tested by `apps/src/lib/geometry/geometryRuntime.test.ts`).
- **Tests:** `cargo test -p geometry -p conditioning` and `cargo test -p scene-core --test forma_integration_tests`.

## 8. Governing Rule

**`core/geometry` owns geometry execution and geometry truth.** Higher-level systems may describe, plan, condition, bind, or render geometry, but they never establish a second authoritative geometry kernel.
