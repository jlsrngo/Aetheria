# Universal Geometry Construction Engine — Phase A Repository Audit

> [!NOTE]
> **Historical Audit Document (Archived Snapshot — Baseline `32af0f8`).**  
> All 6 architectural gaps identified below have been resolved in subsequent commits on `main`. For current runtime ownership and single-authority status, see [`docs/RUNTIME-AUTHORITY.md`](RUNTIME-AUTHORITY.md) and [`docs/ARCHITECTURE.md`](ARCHITECTURE.md).
>
> | Historical Gap (`32af0f8`) | Current Resolution (`HEAD`) |
> |---|---|
> | 1. Missing Universal Construction Layer | **Resolved:** `core/aetheria-engine/src/studio/universal_construction/{ir,grammar,planner,mod}.rs` |
> | 2. Hardcoded `parametric/domains.rs` generator | **Resolved:** Deleted in `d7da579` along with `parametric/{generator,grammar,qa_loop,scene_desc,style_desc,cache}.rs` and `assets/parametric/*.generator.json` |
> | 3. Native vs WASM `KernelProfile` divergence | **Resolved:** Unified `KernelProfile::Enhanced` across `FormaSession`, `forma-wasm`, and `compositional_kernel` |
> | 4. Multi-profile sweep & `GeometryQualityReport` | **Resolved:** Implemented in `core/forma-core/src/enhanced/{sweep,quality}.rs` |
> | 5. Local geometry builders (`unified_anime_base.rs`, `character_*.rs`, `mesh_modifiers.rs`) | **Resolved:** `unified_anime_base.rs` (`d7da579`) and `character*.rs` (`d8d84d0`) deleted; `mesh.rs` & `mesh_modifiers.rs` delegate 100% to `forma_core` |
> | 6. Anime quality benchmark false negative | **Resolved:** Replaced with `universal_pipeline_e2e.rs` and `runtime_authority_and_character_benchmark_e2e.rs` |

**Audit Baseline:** `HEAD 32af0f8` (`main` — Historical)
**Scope:** Full verification of Forma geometry kernel (`core/forma-core`, `core/forma-lang`, `core/forma-wasm`), Aetheria orchestration & tools (`core/aetheria-engine`), and GPU/procedural render integration (`core/aetheria-render`, `apps/src/lib/forma/`).

---

## 1. Executive Summary

Aetheria already embeds **Forma** (`core/forma-core` + `core/forma-lang` + `core/forma-wasm`, synced against upstream pin `5cecae8` with `forma-sync --check` green) as its pure-CPU, deterministic geometry kernel alongside two symmetric peer kernels (**Rig**: `core/rig-core` + `core/rig-lang`, **Motion**: `core/motion-core` + `core/motion-lang`).

However, auditing `HEAD 32af0f8` reveals **6 concrete architectural and capability gaps** that currently block Aetheria from functioning as a truly **Universal Geometry Construction Engine**:

1. **Missing Universal Construction Layer (`Construction IR -> Grammar -> Planner`):**
   Legacy modules referenced by older docs (`studio/construction_ir.rs`, `studio/artist_3d.rs`, `studio/visual_understanding.rs`, `studio/image_to_3d_workflow.rs`) were already removed in earlier refactors, leaving no structured, domain-agnostic IR/Grammar/Planner layer between LLM/object-understanding and Forma-Pipe. Meanwhile, `core/aetheria-engine/src/tool/rig_studio.rs:89-120` still exposes orphaned schema hints (`artist_plan`, `artist_repair`) for removed actions.
2. **Hardcoded Domain Generator Still Present (`aetheria-render/src/parametric/domains.rs`):**
   Although `domains.rs` already delegates mesh generation to `forma_core` (not a separate math kernel), it hardcodes 8 fixed domain families (`Building`, `Tree`, `Road`, `Vehicle`, `Furniture`, `Machine`, `Primitive`, `Composite`) instead of compiling a general compositional `ConstructionIr`.
3. **Native vs WASM Kernel Profile Divergence (CRITICAL PARITY BUG):**
   - Native `new_sandboxed_forma_scene()` (`core/aetheria-render/src/parametric/forma_bridge.rs:857-863`) activates `KernelProfile::Enhanced` (C² cubic loft, bicubic sheet, dual-contouring QEF remesh, coplanar boolean SoS).
   - `forma_session_new()` in `core/forma-wasm/src/lib.rs:165-175` constructs `Scene::new()` (**defaults to `KernelProfile::Upstream`**) and exposes no `forma_session_set_profile` FFI.
   - `evaluate_compositional_scene()` in `core/aetheria-engine/src/studio/compositional_kernel.rs:94` also calls `Scene::new()` (**`Upstream`** + `allow_fs_import` not explicitly hardened).
4. **Forma Core Geometry Capability Gaps:**
   - **No multi-profile variable cross-section 3D sweep:** `forma_core::curves::make_sweep_advanced` (`core/forma-core/src/curves.rs:496`) only accepts a *single* 2D profile with linear `scale_end` and linear `twist_deg`. It cannot morph smoothly between distinct cross-section profiles or non-linear taper curves along a 3D rail (needed for organic hair locks, ergonomic handles, horns, curved limbs, aerodynamic ducts, and mechanical square-to-round transitions).
   - **No unified `GeometryQualityReport` aggregator:** Topology invariants (`MeshInvariants`), self-intersection checks (`check_self_intersections`), and surface smoothness/dihedral continuity live in separate helpers without a single deterministic quality gate structure.
5. **Local Procedural Geometry Builders Remaining Outside Forma (`core/aetheria-render/src/`):**
   - `unified_anime_base.rs` (585 lines): builds head, neck, torso, pelvis, limbs, and hair base via local `push_loft_tube()`, `push_limb_tube()`, `uv_sphere()` vertex loops instead of `forma_core::primitives`.
   - `character_head.rs` (208 lines), `character_limbs.rs` (185 lines), `mannequin.rs` (484 lines), `mesh.rs` (338 lines): shared unit primitive emitters for legacy `RigScene` cartoon/mannequin playback.
   - `mesh_modifiers.rs` (263 lines): `Subsurf` and `Solidify` already route through Forma, while `ClothFolds`, `Shrinkwrap`, and `CurveRibbon` still deform `MeshData` vertices locally.
6. **Anime Quality Benchmark False Negative (`examples/anime_quality.rs`):**
   After commit `32af0f8` switched face rendering to a 512×512 front-planar projected `face_atlas` texture directly on `head`, `anime_quality.rs` still checks for a separate `face_decal` part name, causing `hasFaceDecal = false` even though the projected anime face is verified active and rendered.

---

## 2. File Inventory & Verification at `HEAD 32af0f8`

### A. Forma Geometry Kernel (`core/forma-*`)

| File | Exists | Verified Capabilities | Notes / Gaps |
| :--- | :---: | :--- | :--- |
| `core/forma-core/src/primitives.rs` | Yes | `make_box`, `make_cylinder`, `make_cone`, `make_sphere`, `make_torus`, `make_revolve`, `make_tube`, `make_arc_tube`, `make_pipe`, `make_loft`, `make_loft_ext`, `make_loft_ext_profiled`, `make_sheet`, `make_sheet_profiled`, `make_thread`, `make_gear` | Loft & sheet dispatch to `enhanced::{loft, sheet}` when `KernelProfile::Enhanced` is set. |
| `core/forma-core/src/curves.rs` | Yes | `bezier_curve`, `bspline_curve`, `nurbs_curve`, `make_sweep`, `make_sweep_advanced` | **Gap:** `make_sweep_advanced` supports only 1 profile + linear `scale_end`/`twist_deg`; lacks multi-profile variable cross-section sweep along 3D rails. |
| `core/forma-core/src/enhanced/loft.rs` | Yes | Chord-length not-a-knot C² cubic spline multi-section loft + shell thickness | Verified in Prompt 31 (`0.00%` drift, smooth silhouette). |
| `core/forma-core/src/enhanced/sheet.rs` | Yes | Adaptive bicubic surface sheet + solidified walls | Verified in Prompt 31 (`0.129mm` max chord error). |
| `core/forma-core/src/enhanced/remesh.rs` | Yes | Dual-contouring QEF sharp-feature isotropic remesh + hemisphere thin-plate filter | Verified in Prompt 31 (`0.00%` box corner error, `0.02%` thin-plate error). |
| `core/forma-core/src/enhanced/boolean.rs` | Yes | Deterministic Simulation-of-Simplicity (SoS) coplanar boolean recovery | Verified in Prompt 31 (`0` overlap defects). |
| `core/forma-core/src/deform.rs` | Yes | `taper`, `twist`, `bend`, `stretch`, `bulge`, `noise`, `shear`, `ripple`, `wave`, `ffd` (3D lattice FFD) | Rich deterministic deformation suite already present; under-utilized by high-level planner. |
| `core/forma-core/src/ops.rs` | Yes | `extrude`, `inset`, `bevel`, `shell`, `subdivide_catmull_clark`, `mirror`, `pattern_linear`, `pattern_radial`, `decimate`, `repair`, `bridge_loops`, `solidify`, `bisect`, `laplacian_smooth`, `taubin_smooth` | Complete topological modeling & refinement toolkit. |
| `core/forma-core/src/mesh.rs` & `verify.rs` | Yes | `PolyMesh` half-edge/indexed mesh, `MeshInvariants` (manifold, watertight, winding, Euler χ, volume, area, AABB), `check_self_intersections`, `verify_quality` | **Gap:** No single unified `GeometryQualityReport` combining invariants + self-intersections + degenerate tri count + dihedral continuity. |
| `core/forma-lang/src/pipeline.rs` | Yes | 60+ Forma-Pipe verbs (`box`, `cyl`, `cone`, `sphere`, `torus`, `revolve`, `tube`, `arc_tube`, `pipe`, `loft`, `sheet`, `sweep`, `gear`, `thread`, `bezier`, `nurbs`, `add/cut/intersect`, `bevel`, `shell`, `extrude`, `inset`, `subsurf`, `mirror`, `array`, `radial`, `deform`, `solidify`, `smooth`, `remesh`, `repair`, `bridge`, `bisect`, `align`, `on`, `mat`, `color`, `group`, `checkpoint/rollback/undo`, `clearance`, `section`, `features`) | Complete transactional DSL + `grammar/forma_pipe.gbnf`. Must remain backwards-compatible and unchanged in wire contract. |
| `core/forma-wasm/src/lib.rs` | Yes | `forma_session_new`, `eval`, `export`, `features`, `verify_quality`, `insert_asset`, `set_unit` | **Parity Gap:** `forma_session_new()` creates `Scene::new()` (`KernelProfile::Upstream`) instead of `Enhanced`, and lacks `forma_session_set_profile`. |

### B. Aetheria Construction & Orchestration (`core/aetheria-engine`)

| File | Exists | Status & Findings |
| :--- | :---: | :--- |
| `core/aetheria-engine/src/studio/construction_ir.rs` | **No** | Previously removed; must be built cleanly as universal `studio/universal_construction/{ir,grammar,planner,mod}.rs`. |
| `core/aetheria-engine/src/studio/artist_3d.rs` | **No** | Previously removed (legacy). |
| `core/aetheria-engine/src/studio/visual_understanding.rs` | **No** | Previously removed; visual reference hints will be represented cleanly inside `ConstructionIr::reference_hints`. |
| `core/aetheria-engine/src/studio/image_to_3d_workflow.rs` | **No** | Previously removed; universal planner accepts optional image-derived proportions/silhouettes cleanly. |
| `core/aetheria-engine/src/studio/compositional_kernel.rs` | Yes | Active 3-kernel bridge (`/api/studio/kernels/{grammars,evaluate}`). **Bug found:** line 94 uses `Scene::new()` (`Upstream`) instead of `new_sandboxed_forma_scene()` (`Enhanced`). |
| `core/aetheria-engine/src/studio/character_preview.rs` | Yes | Active Forma -> `rig-core` auto-rig -> GLB -> `RigRenderer` preview pipeline (used by anime benchmarks & studio). |
| `core/aetheria-engine/src/studio/forma_texture_painter.rs` | Yes | Active procedural & layered 512×512 anime `face_atlas` texture painter for Forma parts. |
| `core/aetheria-engine/src/tool/rig_studio.rs` | Yes | Active LLM tool exposing `forma_pipe`, `forma_tx`, `forma_inspect`, `forma_export`, `forma_dfm`, `preview`, `render`. **Cleanup needed:** lines 89–120 contain stale schema properties for removed `artist_plan`/`artist_repair`. |
| `core/aetheria-engine/examples/anime_quality.rs` | Yes | Active anime quality benchmark harness (`chibi_mage.forma`, `anime_ranger.forma`). **Fix needed:** `hasFaceDecal` check should accept front-planar projected face texture on `head`. |

### C. Rendering & Geometry Integration (`core/aetheria-render` & `apps/`)

| File | Exists | Status & Findings |
| :--- | :---: | :--- |
| `core/aetheria-rig/` | **No** | Renamed to `core/aetheria-render` in `1d651ba`; generic rigging lives in `core/rig-core` + `core/rig-lang`. |
| `core/aetheria-render/src/parametric/forma_bridge.rs` | Yes | Canonical native Forma bridge (`new_sandboxed_forma_scene()`, `FormaSceneSession`, `poly_mesh_to_mesh_data`, `forma_contact`). Uses `KernelProfile::Enhanced`. |
| `core/aetheria-render/src/parametric/domains.rs` | Yes | Active 468-line hardcoded 8-family generator (`Building`, `Tree`, `Road`, `Vehicle`, `Furniture`, `Machine`, `Primitive`, `Composite`) that calls `forma_core` internally. Candidate to supersede with `UniversalConstructionEngine`. |
| `core/aetheria-render/src/mesh_modifiers.rs` | Yes | `Subsurf` & `Solidify` delegate to Forma; `ClothFolds`, `Shrinkwrap`, `CurveRibbon` mutate `MeshData` locally. |
| `core/aetheria-render/src/unified_anime_base.rs` | Yes | **Local Geometry Builder (585 lines):** uses local `push_loft_tube()`, `push_limb_tube()`, `uv_sphere()` to generate vertices. **Target for Phase D migration to Forma `make_loft_ext_profiled` / `make_sphere`!** |
| `core/aetheria-render/src/character_head.rs` | Yes | Legacy `RigScene` draw-item emitter using shared unit meshes (`MESH_SPHERE`, `MESH_LIMB_UNIT`, `MESH_FACE_PATCH`). Used by legacy `RigFilmSpec` playback; do not break legacy playback without migration. |
| `core/aetheria-render/src/character_limbs.rs` | Yes | Legacy `RigScene` torso/arm/leg emitter using shared unit meshes + `hand_rig`. |
| `core/aetheria-render/src/character_def.rs` | Yes | Declarative JSON catalog validator (`assets/characters/catalog.json`) for legacy `RigScene` modules — **descriptor only, NOT a geometry engine.** |
| `apps/src/lib/forma/forma.worker.ts` | Yes | Browser WebWorker executing `eval`, `export`, `features`, `verifyQuality` via `forma.wasm`. Needs parity test + Enhanced profile alignment. |
| `scripts/copy-wasm.mjs` | Yes | Copies `target/wasm32-unknown-unknown/wasm-release/forma_wasm.wasm` -> `apps/public/wasm/forma.wasm`. |

---

## 3. Seven Audit Questions — Direct Answers

1. **Capabilities genuinely available in Forma today:**
   Primitives (`box`, `cyl`, `cone`, `sphere`, `torus`, `revolve`, `tube`, `arc_tube`, `pipe`, `thread`, `gear`), C² cubic `loft` + shell, adaptive bicubic `sheet` + solidify, single-profile `sweep`, NURBS/Bezier curves, Booleans (`union`/`sub`/`intersect` with SoS coplanar recovery), topological ops (`extrude`, `inset`, `bevel`, `shell`, `subsurf`, `mirror`, linear/radial `pattern`, `bridge`, `bisect`, `solidify`, `decimate`, `repair`, Laplacian/Taubin `smooth`, QEF `remesh`), 10 deformations (`taper`, `twist`, `bend`, `stretch`, `bulge`, `noise`, `shear`, `ripple`, `wave`, `ffd`), spatial placement (`align`, `on`), materials, transactional checkpoints/rollback/undo, and `MeshInvariants`/`verify_quality`.
2. **Capabilities available in Forma but under-utilized by Aetheria:**
   `deform` (`bend`/`twist`/`taper`/`bulge`/`ffd`), `sheet` (bicubic draped surfaces), `revolve` (lathed organic/mechanical bodies), `sweep` (curved structural ribs/strands/handles), `bridge_loops`, `gear`/`thread`, `bisect`, `remesh`, and `clearance` verification are largely unused outside raw hand-written `.forma` scripts.
3. **Capabilities missing or immature in Forma:**
   - Multi-profile / variable cross-section 3D sweep (`enhanced::sweep`) with smooth profile morphing and non-linear organic tapering along 3D splines.
   - Unified `GeometryQualityReport` (`enhanced::quality`) aggregating manifoldness, watertightness, winding consistency, self-intersection count, degenerate triangle count, and dihedral smoothness in one deterministic check.
4. **Active construction paths still using local geometry implementations:**
   - `core/aetheria-render/src/unified_anime_base.rs` (`push_loft_tube`, `push_limb_tube`, `uv_sphere`).
   - `core/aetheria-render/src/mesh_modifiers.rs` (`ClothFolds`, `Shrinkwrap`, `CurveRibbon`).
   - Legacy `RigScene` cartoon rig (`mesh.rs`, `character_head.rs`, `character_limbs.rs`, `mannequin.rs`) — kept isolated for backwards-compatible `RigFilmSpec` playback while all new 3D asset construction routes through Forma.
5. **Duplicate or legacy construction paths:**
   - `core/aetheria-render/src/parametric/domains.rs` duplicates construction planning via hardcoded per-domain Rust builders rather than a universal `ConstructionIr -> Grammar -> Planner`.
   - `core/aetheria-engine/src/tool/rig_studio.rs` contains stale JSON schema entries for removed `artist_plan`/`artist_repair`.
6. **Native vs WASM vs Browser inconsistencies:**
   - **Kernel profile mismatch:** Native `FormaSceneSession` runs `KernelProfile::Enhanced`; `forma-wasm` (`forma_session_new`) and `compositional_kernel.rs` run `KernelProfile::Upstream`.
   - **WASM build artifact freshness:** `apps/public/wasm/forma.wasm` must be rebuilt after any `forma-core`/`forma-wasm` upgrade and verified against native output hashes.
7. **Active vs unused code:**
   - Active: `forma-core`, `forma-lang`, `forma-wasm`, `rig-core`, `rig-lang`, `motion-core`, `motion-lang`, `aetheria-render` (wgpu toon/PBR renderer + `forma_bridge.rs` + `rig_core_bridge.rs` + `rigged_glb.rs`), `aetheria-engine` (`studio/compositional_kernel.rs`, `studio/character_preview.rs`, `studio/forma_texture_painter.rs`, `tool/rig_studio.rs`).
   - Unused / stale: orphaned `artist_plan`/`artist_repair` schema fields in `rig_studio.rs`; local vertex loops in `unified_anime_base.rs` that duplicate Forma's loft/sphere primitives.

---

## 4. Execution Roadmap (Phases B–I)

| Phase | Target Deliverable | Files Touched |
| :--- | :--- | :--- |
| **B & E** | Universal Construction Architecture (`ConstructionIr`, `ConstructionGrammar`, `ConstructionPlanner`, DAG spatial solver, object decomposition, HTTP + tool integration) | `core/aetheria-engine/src/studio/universal_construction/{mod,ir,grammar,planner}.rs`, `studio/mod.rs`, `studio/compositional_kernel.rs`, `tool/rig_studio.rs` |
| **C** | Forma Core Kernel Upgrades (`enhanced/sweep.rs` variable multi-profile 3D sweep, `enhanced/quality.rs` unified `GeometryQualityReport`, `forma-wasm` Enhanced parity + `forma_session_set_profile`, `forma-sync` ledger sync) | `core/forma-core/src/enhanced/{mod,sweep,quality}.rs`, `core/forma-core/src/curves.rs`, `core/forma-lang/src/pipeline.rs`, `core/forma-wasm/src/lib.rs`, `scripts/forma-sync.mjs`, `core/forma-upstream.lock.json` |
| **D & H** | Migrate `unified_anime_base.rs` local geometry builders to Forma `PolyMesh`, fix `anime_quality.rs` `hasFaceDecal` check, clean stale `rig_studio.rs` schema & deprecate hardcoded `domains.rs` path where superseded | `core/aetheria-render/src/unified_anime_base.rs`, `core/aetheria-engine/examples/anime_quality.rs` |
| **F, G & I** | 8-Domain Universal Geometry Benchmarks (including complex anime character + GLB rigging verification), WASM rebuild & native-vs-WASM/browser worker parity test, full regression gates, and `docs/UNIVERSAL-GEOMETRY-ENGINE-IMPLEMENTATION-REPORT.md` | `core/aetheria-engine/tests/universal_geometry_benchmarks.rs`, `apps/src/lib/forma/formaRuntime.test.ts`, `docs/UNIVERSAL-GEOMETRY-ENGINE-IMPLEMENTATION-REPORT.md` |
