# Full Forma Engine Adoption Report — Aetheria

**Upstream Source:** [`wrong-nebula/forma`](https://github.com/wrong-nebula/forma) (`v0.4.5`, commit `91b530c`, license `GPL-3.0-or-later`)  
**Target Repository:** `jlsrngo/Aetheria` (`e:\AetheriaNexus`)  
**Target Pipeline:** `LLM Artist -> Artist3dConstructionPlan / Forma-Pipe -> Forma Engine -> Aetheria Scene Adapter -> Browser / Headless wgpu Renderer`

---

## 1. Classification Matrix (All Upstream Forma Crates & Modules)

| Upstream Path | Scope & Technical Capabilities | Browser / WASM | Classification | Notes & Destination |
| :--- | :--- | :--- | :--- | :--- |
| `crates/forma-core` (`lib.rs`, `mesh.rs`, `math.rs`, `ops.rs`, `primitives.rs`, `boolean.rs`, `remesh.rs`, `deform.rs`, `curves.rs`, `selector.rs`, `spatial.rs`, `features.rs`, `invariants.rs`, `scene.rs`, `units.rs`, `import.rs`, `export.rs`, `uv.rs`, `uv_policy.rs`, `instancing.rs`, `render.rs`) | Double-precision `PolyMesh`, primitives + `make_gear`, curves/sweeps/lofts, CSG booleans + bad-edge diagnostics, `deform_simple`/`solidify_mesh`, `remesh_voxel`, `decimate_mesh`, LSCM `unwrap_lscm` + `uv_policy`, semantic face/edge selectors, clearance/contact/section spatial analysis, deterministic `features.rs` compiler (`PlanarRegion`, `CylindricalFeature`, `WallThicknessReport`, `symmetry`), `MeshInvariants::compute`, transactional copy-on-write `Scene` + checkpoint/rollback/undo, GLB/OBJ/STL/STEP/3MF import/export | Yes | **INTEGRATED** | Synchronized into [`core/forma-core/`](../../core/forma-core/) including `features.rs`, `vol_origin` invariants fix, boolean diagnostics, and `Scene::features()` cache; bridged via [`forma_bridge.rs`](../../core/aetheria-rig/src/parametric/forma_bridge.rs). |
| `crates/forma-lang` (`lib.rs`, `pipeline.rs`, `compact.rs`, `grammar/forma_pipe.gbnf`, `SKILL.md`, `AGENTS.md`) | `Forma-Pipe` & `Forma-Compact` DSL parsers/evaluators, progressive disclosure specs (`SPEC_PIPE`, `SPEC_COMPACT`, `SPEC_PIPE_GBNF`), suggestion diagnostics, + extracted pure workflow module (`eval_with_critique`, `inspect_route`, `tx_dispatch`, `export_target_bytes`, `process_mesh_bytes`, `inspect_mesh_bytes`) | Yes | **INTEGRATED** | Vendored at [`core/forma-lang/`](../../core/forma-lang/), [`grammar/forma_pipe.gbnf`](../../grammar/forma_pipe.gbnf), [`docs/references/forma/`](../references/forma/), plus `core/forma-lang/src/workflow.rs`. |
| `crates/forma-print` (pure library: `bvh.rs`, `dfm.rs`, `export_3mf.rs`, `heatmap.rs`, `orient.rs`, `profiles.rs`, `units.rs`, `lib.rs`) | 9-check physical 3D printability DFM audit, BVH acceleration, 18 printer & 9 material profiles, `auto_orient`, per-face heatmap & `.3mf` (Deflate + Bambu/Orca/Prusa metadata) / mm `.step` export | Yes | **PARTIALLY INTEGRATED** | Library integrated at [`core/forma-print/`](../../core/forma-print/) with FS/stdin helpers gated `#[cfg(not(target_arch = "wasm32"))]`. Standalone `main.rs`, `mcp.rs`, & `cli_and_mcp.rs` **EXCLUDED UI/INFRA**. |
| `crates/forma-wasm` + `lib/{edge.mjs,index.d.ts,wasm.d.ts}` | Browser WebAssembly bindings (`run`, `render`, `process`, `inspect`, `tx`) with zero native CLI/MCP/Blender dependency | Yes | **INTEGRATED** | [`core/forma-wasm/`](../../core/forma-wasm/), compiled WASM at [`apps/public/wasm/forma.wasm`](../../apps/public/wasm/forma.wasm) (`1,258,610` bytes), Worker client at [`apps/src/lib/forma/`](../../apps/src/lib/forma/) (`edge.mjs`, `edge.d.mts`, `forma.worker.ts`, `workerClient.ts`). |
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

**Preserved Aetheria-Unique Systems:**
- `aetheria-rig` domain composers (`Building`, `Tree`, `Road`, `Vehicle`, `Furniture`, `Machine`), `UnifiedAnimeRig` / DQS skinning, `BVH` & `ControlRig`, `cloth_sim` & `vrm_spring`, `mesh_modifiers.rs` (UV-preserving open-shell character cards), `DescriptiveStyleSpec` cel-shading, and headless `wgpu` + browser stage renderers.

---

## 3. Observed Verification Results (Frozen Codebase)

| Check Command | Observed Result | Notes |
| :--- | :--- | :--- |
| `cargo check --workspace --tests` | **Exit 0** | Clean check across all workspace crates (`forma-core`, `forma-lang`, `forma-print`, `forma-wasm`, `aetheria-motion`, `aetheria-rig`, `aetheria-engine`, `aetheria-desktop`). |
| `cargo test -p forma-core -p forma-lang -p forma-print` | **Exit 0 — 247 passed, 0 failed** | `forma-core`: 11 unit + 108 integration (`adversarial_soundness` 7, `boolean_seams` 4, `clearance_fit` 5, `feature_extraction` 7, `fuzz_features` 7, `fuzz_invariants` 5, `issue_regressions` 24, `kernel_tests` 27, `mcp_ergonomics` 5, `regression_fixes` 8, `units_export` 9); `forma-lang`: 8 unit + 44 integration; `forma-print`: 71 unit + 5 `library_pipeline`. |
| `cargo build -p forma-wasm --target wasm32-unknown-unknown --profile wasm-release` | **Exit 0** | Produces `apps/public/wasm/forma.wasm` (`1,258,610` bytes). |
| `npm run typecheck` | **Exit 0** | `tsc -b apps/tsconfig.json`. |
| `npm run build` | **Exit 0** | `tsc --noEmit && vite build` (`2216` modules transformed). |
| `(cd apps && npx vitest run)` | **Exit 0 — 42 files, 155 passed, 0 failed** | Includes `src/lib/forma/formaRuntime.test.ts` running compiled `forma.wasm`. |
| `cargo test -p aetheria-rig --test forma_integration_tests --test parametric_foundation_tests --test parametric_engine_gate --example parametric_showcase` | **Exit 0 — 15 passed, 0 failed** | Covers CSG booleans, polyhedral ops, clearances, rollback, deform/solidify/radial_array/decimate/remesh_voxel/uv_unwrap/features/DFM/GLB+OBJ+STL+STEP+3MF/Forma-Pipe, domain builders, QA, style, cache, render. |
| `cargo test -p aetheria-rig --lib --tests --no-fail-fast -- --test-threads=1` | **lib 162/162 + physics/motion/parametric passed; 2 pre-existing failures** | Pre-existing failures outside Forma scope: `m3_docs_and_scope` (`H10` intro 2747B > 2048B) and `m6_visual_regression` (missing legacy `'cube'` prop kind). Examples `part_spike.rs` & `vrm_360_turnaround.rs` fail on pre-existing removed `cutout_rig` field on `HEAD`. |
| `cargo test -p aetheria-engine --test artist_3d_integration --test p25_konsep_pipeline` | **Exit 0 — 6 passed, 0 failed** | Includes `artist_3d_integration` 2/2 (all 27 advertised geometry ops, 10 benchmarks, `forma_pipe`, `forma_inspect`, `forma_export` 3MF, `forma_dfm`, `forma_gbnf`) & `p25_konsep_pipeline` 4/4. |
| `cargo test -p aetheria-engine --tests --no-fail-fast -- --test-threads=4` | **454/456 lib (1 ignored, 1 pre-existing fail) + 16/17 integration tests** | Passing: `artist_3d_integration` (2/2), `final_project_e2e` (2/2), `p25_konsep_pipeline` (4/4), `unified_motion_orchestration_e2e` (8/8), `mesh_process` unit (1/1 incl. Forma inspect/STEP). Pre-existing visual-eval `D5` failures outside Forma scope: `studio::ai_benchmark::tests::all_12_ai_e2e_benchmark_scenarios_pass_end_to_end` & `chickxel_pilar9_16_integration`. |
| `npm run build:engine && npm run test:mesh-process` | **Exit 0** | `{"ok":true,"e2e":"mesh_process_mcp_success_overwrite_traversal"}`. |
| `npx playwright test e2e/rig-studio.spec.ts e2e/studio-motion-editor.spec.ts e2e/gelombang1-security-studio.spec.ts --workers=1` | **Exit 0 — 5 passed, 0 failed** | Real `aetheria-engine` + GPU + Chromium browser across all 5 E2E tests. |
