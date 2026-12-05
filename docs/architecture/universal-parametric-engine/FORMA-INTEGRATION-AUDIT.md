# Forma Geometry Engine Integration Audit (Full Adoption)

**Source Repository:** `https://github.com/wrong-nebula/forma` (`5cecae80d791c63d0e9524996b51a3183d6f472c`, `core/forma-upstream.lock.json`, `GPL-3.0-or-later`)  
**Target:** Aetheria Native Geometry Kernel, AI 3D Artist, Browser WASM Runtime & CAD/3D Tools

## 1. Crate & Module Classification Matrix

| Upstream Crate / Module | Purpose | Browser / WASM | Classification | Aetheria Target & Notes |
| :--- | :--- | :--- | :--- | :--- |
| `crates/forma-core` | Double-precision `PolyMesh`, primitives (incl. `make_gear`), curves, boolean CSG + diagnostics, `deform_simple` / `solidify_mesh`, `remesh_voxel`, `decimate_mesh`, `unwrap_lscm` + `uv_policy`, `selector`, `spatial`, `features.rs`, `invariants.rs`, `scene.rs`, `import.rs`, `export.rs`, `units.rs`, `render.rs` | Yes (`#[cfg(not(target_arch = "wasm32"))]` guards native paths) | **INTEGRATED** | [`core/forma-core/`](../../../core/forma-core/) — synchronized with upstream commit `5cecae8` |
| `crates/forma-lang` | `Forma-Pipe`, `Forma-Compact`, AST, evaluator, error suggestions, `SPEC_PIPE`, `SPEC_COMPACT`, `SPEC_PIPE_GBNF`, plus extracted pure workflow (`eval_with_critique`, `inspect_route`, `tx_dispatch`, `export_target_bytes`, `process_mesh_bytes`, `inspect_mesh_bytes`) | Yes | **INTEGRATED** | [`core/forma-lang/`](../../../core/forma-lang/) + `src/workflow.rs` |
| `crates/forma-print` (library) | 9-check DFM audit, BVH, printer/material profiles, `auto_orient`, diagnostic heatmap, `.3mf` & mm `.step` export | Yes (`#[cfg(not(target_arch = "wasm32"))]` on FS helpers) | **PARTIALLY INTEGRATED** | [`core/forma-print/`](../../../core/forma-print/) — pure library integrated; standalone `main.rs`, `mcp.rs`, `cli_and_mcp.rs` excluded |
| `crates/forma-wasm` + `lib/{edge.mjs,index.d.ts,wasm.d.ts}` | `cdylib` JS/WASM bindings & Worker runtime (`run`, `render`, `process`, `inspect`, `tx`) | Yes | **INTEGRATED** | [`core/forma-wasm/`](../../../core/forma-wasm/), [`apps/public/wasm/forma.wasm`](../../../apps/public/wasm/forma.wasm), [`apps/src/lib/forma/`](../../../apps/src/lib/forma/) |
| `grammar/forma_pipe.gbnf` | Context-free GBNF grammar for LLM constrained generation | Yes | **INTEGRATED** | [`grammar/forma_pipe.gbnf`](../../../grammar/forma_pipe.gbnf) + `describe(topic="forma_gbnf")` |
| `crates/forma-mcp`, `crates/forma-server`, `crates/forma-cli` | Standalone CLI binary, stdio MCP server, Axum HTTP server transport | No (OS/TCP/stdio) | **PARTIALLY INTEGRATED** | Standalone transports **EXCLUDED UI/INFRA**; reusable pure-Rust business logic (`eval_with_critique`, `inspect_route`, `tx_dispatch`, `export_target_bytes`, `process_mesh_bytes`, `inspect_mesh_bytes`) extracted into `forma_lang::workflow` and wired into `rig_studio` & `mesh_process` |
| `lib/{index.mjs,workerd.mjs}` & Forma frontend (`sandbox/`, `notebooks/`) | Node CLI runner, Cloudflare Worker entrypoint, Forma standalone UI | N/A | **EXCLUDED UI / EXCLUDED TECHNICAL** | Excluded — Aetheria keeps its own React/Vite/Tauri UI, `wgpu`/browser renderers, and WebWorker WASM runtime |

## 2. Legacy Removal & Single-Kernel Pipeline

**Target Flow:** `LLM Artist -> Artist3dConstructionPlan / Forma-Pipe -> Forma Engine -> Aetheria Scene Adapter -> Browser / Headless wgpu Renderer`

- **Removed Legacy Duplicates:**
  - Deleted `core/aetheria-rig/src/parametric/geometry_core.rs` (`prim_*`, `Profile2d`, `extrude_profile`, `revolve_profile`, `sweep_along_path`, `loft_profiles`, `merge_meshes`, `transform_mesh`, `subdivide_midpoint`, `sample_catmull_rom`).
  - Replaced manual `build_machine` gear tooth loop with `forma_core::primitives::make_gear`.
  - Replaced manual vertex/bounds loops in `qa_loop.rs` & `artist_3d.rs` with `MeshInvariants::compute` and added `lint_parametric_mesh_with_features`.
  - Removed silent `.unwrap_or` mirror fallbacks in `domains.rs`; Forma errors propagate cleanly with `[PERIKSA]`.
  - Cleaned stale dead schema params (`sdf_extrude`, `visual_hull`, `cutout_*`, `blueprint_*`, `auto_rig_hull`, `compare_silhouette`, `asset_validate`, `job_ledger`) out of `rig_studio.rs`.
  - Removed false `"unsupported": ["boolean_csg"]` in `artist_3d.rs::describe_geometry_ops_compact()`.
  - Deleted `subdivide_mesh_loop` and manual `solidify_mesh` from `core/aetheria-rig/src/mesh_modifiers.rs`, delegating `Subsurf`/`Solidify` to `forma_subsurf_catmull_clark` & `forma_solidify_mesh` with corner UV preservation in `forma_bridge::mesh_data_to_poly_mesh`.
  - Removed unused `execute_artist_plan_with_mesh` / `repair_artist_component_with_mesh` (`artist_3d.rs`), removed `to_artist_plan()` & component branching (`construction_ir.rs`), and removed the external HTTP sidecar GLB bypass (`tool/image_to_3d.rs` -> `SIDECAR_REMOVED`) and `AssetOperationKind::ImageTo3dSidecar` (`asset_ops.rs`).
- **Preserved Aetheria-Unique Systems:**
  - Character rigging (`WorldSkeleton` 22-bone FK/IK, `auto_weight` + DQS skinning, `rigged_glb` skinned/animated GLB export & re-import verification), F-Curve / `ControlRig`, BVH/mocap, `cloth_sim`, `vrm_spring`, `mesh_modifiers.rs` (`ClothFolds`, `Shrinkwrap`, `CurveRibbon`), `DescriptiveStyleSpec` cel-shading, and headless `wgpu` / HTML5 canvas renderers remain 100% intact.

## 3. Native & Tool Entrypoints

- [`core/aetheria-rig/src/parametric/forma_bridge.rs`](../../../core/aetheria-rig/src/parametric/forma_bridge.rs) — unified Y-up <-> Z-up adapter, primitives/curves/deform/remesh/UV/features/DFM/export/Forma-Pipe session.
- [`core/aetheria-engine/src/tool/rig_studio.rs`](../../../core/aetheria-engine/src/tool/rig_studio.rs) — actions `artist_plan`, `artist_repair`, `forma_pipe`, `forma_inspect`, `forma_export`, `forma_dfm`, plus `describe` topics (`geometry_ops`, `forma_pipe`, `forma_compact`, `forma_gbnf`, `deform`, `curves`, `uv`, `remesh`, `scene`, `print`).
- [`core/aetheria-engine/src/tool/mesh_process.rs`](../../../core/aetheria-engine/src/tool/mesh_process.rs) — preserves skinned-safe `modifiers` pipeline and adds Forma stateless `inspectOnly`, `scale`, `centerZ0`, `decimateRatio`, `targetFaces`, multi-format export.
- [`apps/src/lib/forma/workerClient.ts`](../../../apps/src/lib/forma/workerClient.ts) — browser WebWorker runtime calling `apps/public/wasm/forma.wasm`.
