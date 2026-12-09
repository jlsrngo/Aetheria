# Forma — Geometry Kernel Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Forma (`Sculta/Forma` + `Hullyeah` conditioning + `Jolteon` spatial acceleration)

## 1. Purpose

Forma is Aetheria’s sole authoritative geometry subsystem. It owns the representation, construction, modification, surface analysis, and validation of all 3D geometric data.

Forma is a pure-CPU domain kernel, not the semantic planner that decides what an object means (`Construction`) and not the application orchestrator (`aetheria-engine`).

## 2. Stable Responsibilities

Forma is the sole authoritative owner within Aetheria for:
- geometric representations (`PolyMesh`) and geometry-level attributes;
- primitive, organic, loft, sweep, revolve, NURBS/surface, Boolean, SDF, and declarative sculpting operations;
- topology-aware modification, bevel/extrude/inset/shell/subdivision, and deformation;
- geometry surface signals (curvature, thickness, AO, geodesic/UV signals) and spatial BVH queries;
- transactional script evaluation (**Forma-Pipe** / **Forma-Lang** / `grammar/aetheria_forma.gbnf`);
- geometry-level validation and interchange (`GLB`, `OBJ`, `STL`, `STEP`, `3MF`).

Companion geometry-pipeline authorities:
- **Hullyeah (`core/hullyeah-core`)**: post-construction mesh conditioning (manifold repair, remeshing, decimation, quadrification, near-linear UV packing). It conditions Forma output; it never replaces Forma as the authoring geometry kernel.
- **Jolteon (`core/jolteon-{ir,bvh,cpu}`)**: SIMD BVH4 spatial ray-picking and offline CPU OpenPBR visual oracle.

## 3. Explicit Non-Responsibilities

Forma does not own:
- high-level semantic interpretation or object-assembly planning (`Construction`);
- skeleton design, IK, skinning, or rig constraints (`BoneDry` / `Rig Core`);
- animation timelines, motion evaluation, or physics (`Motion Core`);
- material graphs or texture baking (`Material Core`);
- GPU rendering (`Aetheria Render`) or Studio UI (`apps/`).

## 4. Where to Implement Geometry Improvements & Updates (Never Build a Tandingan)

**Hard rule:** If a 3D shape, silhouette, Boolean, organic sculpt, loft/sweep, UV unwrap, mesh repair, or deformation looks wrong or lacks a capability, **never** create a separate mesh generator, character builder, or procedural geometry module inside `aetheria-engine`, `aetheria-render`, `construction`, or `apps/`. Implement the upgrade strictly in the owning crate:

| Improvement / Fix Needed | Exact Place to Implement | Notes |
|---|---|---|
| New organic modeling, loft/sweep/surface, SDF/sculpt, deformation, tangent/UV G-Buffer, or surface-signal ops | `core/forma-core/src/enhanced/*` + expose op in `core/forma-lang/src/` & `grammar/aetheria_forma.gbnf` | Official Aetheria overlay inside Forma; preserves upstream sync cleanliness. |
| Patch to upstream Sculta/Forma core ops | Edit in `core/forma-{core,lang,print,wasm}` and record/sync via `core/forma-patches/` & `scripts/forma-sync.mjs` | Always verify with `node scripts/upstream-manager.mjs --validate`. |
| Mesh repair, watertightness, remesh, quad retopo, or UV packing speed/quality | `core/hullyeah-core/src/` (wired via `core/aetheria-engine/src/engine/bridges/hullyeah_bridge.rs`) | Pull upstream fixes via `scripts/upstream-manager.mjs` before writing custom code. |
| Ray-picking speed / BVH acceleration | `core/jolteon-bvh/src/` (wired via `core/aetheria-engine/src/engine/bridges/jolteon_bridge.rs`) | Never write brute-force ray-triangle loops in `aetheria-engine`. |
| Translating user/LLM intent into multi-part assembly plans | `core/aetheria-engine/src/engine/construction/` (`ConstructionIr` -> `FormaSession`) | Plans & composes Forma ops; never emits raw vertices outside Forma. |

## 5. Relationship with Other Subsystems

- **Construction** plans *what* parts, spatial relations, and constraints exist and translates them into Forma calls; **Forma** executes all geometry operations.
- **Rig** binds skeletons and deforms Forma `PolyMesh` via `rig_core_bridge`.
- **Material Core** consumes Forma UVs, normals, positions, and `forma_core::enhanced::surface_signals` to bake PBR/NPR maps.
- **Render** receives converted Y-up `MeshData` through explicit bridges (`forma_bridge` / `rig_core_bridge` / `unified_scene`).

## 6. Geometry Conventions & Validation

- **Coordinate space:** Right-handed **Z-up** in meters (`1.0 = 1.0 m`). Conversion to Render Y-up (`(x, z, -y)`) occurs strictly at explicit bridges.
- **Validation:** Check index validity, manifoldness, normal winding, UV bounds, and watertightness (`core/forma-core/src/verify.rs` + `core/aetheria-engine/tests/forma_integration_tests.rs`).

## 7. Implementation Reference (Current `main`)

- **Crates:** `core/forma-core`, `core/forma-lang`, `core/forma-print`, `core/forma-wasm`, `core/forma-patches`, `core/hullyeah-core`, `core/jolteon-{ir,bvh,cpu}`.
- **Upstream pins:** Sculta `afcc929` (`v0.4.6`), Loverocks `2b0d00c`, Hullyeah `da43dee` (`v0.4.0`), Jolteon `138fa41` (`v0.1.0-baseline`).
- **Aetheria overlays:** 15 modules in `core/forma-core/src/enhanced/*`, `core/forma-core/src/verify.rs`, `core/forma-lang/src/{session,workflow}.rs`.
- **Engine bridges:** `core/aetheria-engine/src/engine/bridges/{forma_bridge,hullyeah_bridge,jolteon_bridge}.rs`.
- **Browser WASM:** `core/forma-wasm` -> `apps/public/wasm/forma.wasm` (tested by `apps/src/lib/forma/formaRuntime.test.ts`).
- **Tests:** `cargo test -p forma-core -p forma-lang -p hullyeah-core` and `cargo test -p aetheria-engine --test forma_integration_tests`.

## 8. Governing Rule

**Forma owns geometry execution and geometry truth.** Higher-level systems may describe, plan, condition, bind, or render geometry, but they never establish a second authoritative geometry kernel.
