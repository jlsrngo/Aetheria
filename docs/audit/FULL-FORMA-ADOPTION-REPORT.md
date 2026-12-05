# Full Forma Engine Adoption Report — Aetheria

**Upstream Source:** [`wrong-nebula/forma`](https://github.com/wrong-nebula/forma) (`5cecae80d791c63d0e9524996b51a3183d6f472c`, `core/forma-upstream.lock.json`, license `GPL-3.0-or-later`)  
**Target Repository:** `jlsrngo/Aetheria` (`e:\AetheriaNexus`)  
**Target Pipeline:** `User Input -> Multimodal/Visual Understanding -> UniversalConstructionIR -> Forma Engine -> Aetheria Rigging/Skinning/Animation -> Aetheria Renderer / Skinned GLB Export`

---

## 1. Classification Matrix (All Upstream Forma Crates & Modules)

| Upstream Path | Scope & Technical Capabilities | Browser / WASM | Classification | Notes & Destination |
| :--- | :--- | :--- | :--- | :--- |
| `crates/forma-core` (`lib.rs`, `mesh.rs`, `math.rs`, `ops.rs`, `primitives.rs`, `boolean.rs`, `remesh.rs`, `deform.rs`, `curves.rs`, `selector.rs`, `spatial.rs`, `features.rs`, `invariants.rs`, `scene.rs`, `units.rs`, `import.rs`, `export.rs`, `uv.rs`, `uv_policy.rs`, `instancing.rs`, `render.rs`) | Double-precision `PolyMesh`, primitives + `make_gear`, curves/sweeps/lofts, CSG booleans + bad-edge diagnostics, `deform_simple`/`solidify_mesh`, `remesh_voxel`, `decimate_mesh`, LSCM `unwrap_lscm` + `uv_policy`, semantic face/edge selectors, clearance/contact/section spatial analysis, deterministic `features.rs` compiler (`PlanarRegion`, `CylindricalFeature`, `WallThicknessReport`, `symmetry`), `MeshInvariants::compute`, transactional copy-on-write `Scene` + checkpoint/rollback/undo, GLB/OBJ/STL/STEP/3MF import/export | Yes | **INTEGRATED** | Synchronized into [`core/forma-core/`](../../core/forma-core/) including `features.rs`, `vol_origin` invariants fix, boolean diagnostics, and `Scene::features()` cache; bridged via [`forma_bridge.rs`](../../core/aetheria-rig/src/parametric/forma_bridge.rs). |
| `crates/forma-lang` (`lib.rs`, `pipeline.rs`, `compact.rs`, `grammar/forma_pipe.gbnf`, `SKILL.md`, `AGENTS.md`) | `Forma-Pipe` & `Forma-Compact` DSL parsers/evaluators, progressive disclosure specs (`SPEC_PIPE`, `SPEC_COMPACT`, `SPEC_PIPE_GBNF`), suggestion diagnostics, + extracted pure workflow module (`eval_with_critique`, `inspect_route`, `tx_dispatch`, `export_target_bytes`, `process_mesh_bytes`, `inspect_mesh_bytes`) | Yes | **INTEGRATED** | Vendored at [`core/forma-lang/`](../../core/forma-lang/), [`grammar/forma_pipe.gbnf`](../../grammar/forma_pipe.gbnf), [`docs/references/forma/`](../references/forma/), plus `core/forma-lang/src/workflow.rs`. |
| `crates/forma-print` (pure library: `bvh.rs`, `dfm.rs`, `export_3mf.rs`, `heatmap.rs`, `orient.rs`, `profiles.rs`, `units.rs`, `lib.rs`) | 9-check physical 3D printability DFM audit, BVH acceleration, 18 printer & 9 material profiles, `auto_orient`, per-face heatmap & `.3mf` (Deflate + Bambu/Orca/Prusa metadata) / mm `.step` export | Yes | **PARTIALLY INTEGRATED** | Library integrated at [`core/forma-print/`](../../core/forma-print/) with FS/stdin helpers gated `#[cfg(not(target_arch = "wasm32"))]`. Standalone `main.rs`, `mcp.rs`, & `cli_and_mcp.rs` **EXCLUDED UI/INFRA**. |
| `crates/forma-wasm` + `lib/{edge.mjs,index.d.ts,wasm.d.ts}` | Browser WebAssembly bindings (`run`, `render`, `process`, `inspect`, `tx`) with zero native CLI/MCP/Blender dependency | Yes | **INTEGRATED** | [`core/forma-wasm/`](../../core/forma-wasm/), compiled WASM via `npm run build:wasm` into `apps/public/wasm/forma.wasm`, Worker client at [`apps/src/lib/forma/`](../../apps/src/lib/forma/) (`edge.mjs`, `edge.d.mts`, `forma.worker.ts`, `workerClient.ts`). |
| `crates/forma-cli`, `crates/forma-mcp`, `crates/forma-server` | Standalone terminal CLI binary, stdio JSON-RPC MCP daemon, Axum HTTP server | No | **PARTIALLY INTEGRATED** | Standalone binary/HTTP/MCP transports **EXCLUDED TECHNICAL/UI**; reusable pure-Rust workflow logic extracted into `core/forma-lang/src/workflow.rs` and wired into [`rig_studio.rs`](../../core/aetheria-engine/src/tool/rig_studio.rs) & [`mesh_process.rs`](../../core/aetheria-engine/src/tool/mesh_process.rs). |
| `lib/{index.mjs,workerd.mjs}`, `sandbox/`, `notebooks/`, Forma presentation HTML UI | Node wrapper, Cloudflare Worker wrapper, Forma standalone web UI | N/A | **EXCLUDED UI / EXCLUDED TECHNICAL** | Excluded — Aetheria keeps its own React/Vite/Tauri UI and `wgpu` + HTML5 canvas rendering pipelines (`forma-core/src/render.rs` remains available purely for wireframe PNG / SVG blueprint inspection outputs). |

---

## 2. Legacy Aetheria Geometry Code Migrated & Removed

- **Deleted `core/aetheria-rig/src/parametric/geometry_core.rs`:** Migrated all callers (`domains.rs`, `grammar.rs`, `forma_integration_tests.rs`, `parametric_engine_gate.rs`) onto Forma primitives (`make_box`, `make_sphere`, `make_cylinder`, `make_cone`, `make_torus`, `make_extrude_2d`, `make_revolve`, `make_loft`, `make_gear`), curves (`make_sweep_advanced`), operators (`array_linear_bounded`, `array_radial_ex_bounded`, `mirror_mesh`, `boolean_op`), and `forma_bridge.rs`.
- **Removed manual `build_machine` tooth loop (`domains.rs`):** Replaced with `forma_core::primitives::make_gear`.
- **Removed silent `.unwrap_or` mirror fallbacks (`domains.rs`):** Forma errors propagate explicitly with `[PERIKSA]`.
- **Replaced manual vertex/bounds loops (`qa_loop.rs`, `artist_3d.rs`):** Delegated NaN/Inf, degenerate faces, bounds, non-manifold, and watertight checks to `MeshInvariants::compute` (`forma_check_invariants`), plus added `lint_parametric_mesh_with_features` & `WallThicknessReport` warnings.
- **Wired style slots (`scene_desc.rs`):** `emit_parametric_prop_draw_items` now resolves `gen.material_slots` via `DescriptiveStyleSpec`.
- **Fixed hardcoded selector & false unsupported claims (`artist_3d.rs`):** `describe_geometry_ops_compact()` advertises CSG booleans + full `formaEngine` capabilities (`forma_pipe`, `forma_inspect`, `forma_export`, `forma_dfm`, `forma_gbnf`), and `build_component_generator_spec` forwards component selectors + exposes `deform_simple`, `solidify_mesh`, `radial_array`, `decimate`, `remesh_voxel`, `uv_unwrap`, `MeshFeatures`, and `forma_clearance`/`forma_contact` diagnostics.
- **Removed dead `rig_studio.rs` schema fields:** Cleaned legacy unreachable parameter schemas (`sdf_extrude`, `visual_hull`, `cutout_*`, `blueprint_*`, `auto_rig_hull`, `compare_silhouette`, `asset_validate`, `job_ledger`) and added native Forma actions `forma_pipe`, `forma_inspect`, `forma_export`, `forma_dfm`, plus progressive `describe` topics (`forma_pipe`, `forma_compact`, `forma_gbnf`, `deform`, `curves`, `uv`, `remesh`, `scene`, `print`).
- **Removed duplicate `mesh_modifiers.rs` kernels & dead `artist_3d.rs` helpers:** Removed manual Loop subdivision (`subdivide_mesh_loop`) and manual double-shell `solidify_mesh`, routing `Subsurf`/`Solidify` directly to `forma_subsurf_catmull_clark` & `forma_solidify_mesh` with corner UV preservation (`forma_bridge::mesh_data_to_poly_mesh`), and removed unused `execute_artist_plan_with_mesh` / `repair_artist_component_with_mesh`.
- **Removed external sidecar GLB bypass (`tool/image_to_3d.rs`, `studio/asset_ops.rs`):** Removed HTTP sidecar bypass (`SIDECAR_REMOVED`) and `AssetOperationKind::ImageTo3dSidecar`, routing all Image-to-3D geometry strictly through `Visual Understanding -> UniversalConstructionIR -> Forma`.
- **Single-path IR + genuine Rigged/Animated `.glb` export + WASM Worker Parity (`construction_ir.rs`, `image_to_3d_workflow.rs`, `aetheria_rig::rigged_glb`, `forma.worker.ts`):** Unified `UniversalConstructionIR` under `FormaSceneSession` + bounded cache, exported genuine skinned/animated character `.glb` assets (`JOINTS_0`, `WEIGHTS_0`, `skins`, `inverseBindMatrices`, 22 bones, PBR materials, VRM humanoid metadata, `idle_motion` animation) verified via `LoadedGltfModel::load_from_bytes` re-import, and verified Chromium WebWorker WASM parity against native `aetheria-engine` (`e2e/forma-wasm-worker.spec.ts`).

**Preserved Aetheria-Unique Systems:**
- `aetheria-rig` domain composers (`Building`, `Tree`, `Road`, `Vehicle`, `Furniture`, `Machine`), `WorldSkeleton` 22-bone FK/IK & `auto_weight` + DQS skinning, `rigged_glb` exporter/verifier, `BVH` & `ControlRig`, `cloth_sim` & `vrm_spring`, `mesh_modifiers.rs` (`ClothFolds`, `Shrinkwrap`, `CurveRibbon`), `DescriptiveStyleSpec` cel-shading, and headless `wgpu` + browser stage renderers.

---

## 3. Observed Verification Results (Frozen Codebase)

| Check Command | Observed Result | Notes |
| :--- | :--- | :--- |
| `cargo check --workspace --tests` | **Exit 0** | Clean check across all workspace crates (`forma-core`, `forma-lang`, `forma-print`, `forma-wasm`, `aetheria-rig`, `aetheria-engine`, `aetheria-desktop`). |
| `cargo test -p forma-core -p forma-lang -p forma-print` | **Exit 0 — 252 passed, 0 failed** | `forma-core`: 122 (`14` unit + `108` integration); `forma-lang`: 54; `forma-print`: 76 (`71` unit + `5` `library_pipeline`). |
| `npm run build:wasm` | **Exit 0** | Builds `core/forma-wasm` and copies `apps/public/wasm/forma.wasm`. |
| `npm run typecheck` | **Exit 0** | `tsc -b apps/tsconfig.json`. |
| `npm run build` | **Exit 0** | `tsc --noEmit && vite build` (`2216` modules transformed). |
| `(cd apps && npx vitest run)` | **Exit 0 — 42 files, 156 passed, 0 failed** | Includes `src/lib/forma/formaRuntime.test.ts` (2/2) running compiled `forma.wasm`. |
| `cargo test -p aetheria-rig --lib --tests --no-fail-fast -- --test-threads=1` | **Exit 0 — 220 passed, 0 failed** | `164` lib (incl. `rigged_glb`, `mesh_modifiers`, `part_attach`) + `56` integration across 20 suites. |
| `cargo test -p aetheria-engine --tests --no-fail-fast -- --test-threads=4` + isolated rerun | **460/460 runnable lib + 18/18 integration passed (1 ignored)** | Passing: `artist_3d_integration` (2/2), `chickxel_pilar9_16_integration` (1/1), `final_project_e2e` (2/2), `p25_konsep_pipeline` (4/4), `unified_motion_orchestration_e2e` (8/8), `unify_image_to_3d_integration` (1/1 incl. rigged GLB re-import). `e2e_parallel_subagents_default_background_standby_wakeup_and_ui_notice` failed under `--test-threads=4` contention (`2.37s`) and passed isolated (`0.72s`). `test_voice_preset_live_tts_synthesis` ignored. |
| `npm run build:engine` + `npm run test:mesh-process` | **Exit 0** | `{"ok":true,"e2e":"mesh_process_mcp_success_overwrite_traversal"}`. |
| `npx playwright test e2e/forma-wasm-worker.spec.ts e2e/rig-studio.spec.ts --workers=1` | **Exit 0 — 2 passed, 0 failed** | Real Chromium WebWorker WASM vs Native Rust parity (`23.9s`) + live Engine+GPU Rig Studio (`36.0s`). |
| `python scripts/verify-forma-parity.py` | **Exit 0 — 12/12 passed (`5cecae8`)** | All 12 canonical CAD tasks (`flange_plate` .. `chess_pawn`) match Forma upstream `5cecae8` (`WT=True`, `NM=0`, `IoU=1.000`, `slices=16/16`). |
