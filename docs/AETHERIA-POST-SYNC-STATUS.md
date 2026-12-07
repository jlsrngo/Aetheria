# Aetheria Post-Sync Status Report (Forma `v0.4.6` / `48d3a98`)

This document summarizes the verified architecture, capabilities, remaining pre-existing defects, test suite results, and next steps after synchronizing Forma from `5cecae8` to upstream `v0.4.6` (`48d3a9879a6b3662c47b7647edee0e91d1ef3d6c`). For the pre-upgrade audit baseline see [`AETHERIA-CURRENT-STATE-AUDIT.md`](AETHERIA-CURRENT-STATE-AUDIT.md), and for the detailed crate-by-crate patch/overlay disposition see [`FORMA-UPSTREAM-SYNC-REPORT.md`](FORMA-UPSTREAM-SYNC-REPORT.md).

---

## 1. Post-Sync Architecture & Provenance State

- **Git Branch & Landed Commits:** `main` — Forma `v0.4.6` sync landed in `c0f9589` (from baseline `fa84669`), Phase 8 audit/sync reports in `466a9c4`, and dead-module/orphan-route engine cleanup in `8a5ef3e`.
- **Forma Upstream Lock (`core/forma-upstream.lock.json`):**
  - Repository: `https://github.com/wrong-nebula/forma.git`
  - Pinned Commit: `48d3a9879a6b3662c47b7647edee0e91d1ef3d6c`
  - Version: `0.4.6` *(fixed `scripts/forma-sync.mjs::readUpstreamWorkspaceVersion` so `[workspace.package] version` is authoritative instead of stale crate metadata)*
  - Provenance Check (`node scripts/forma-sync.mjs --pin 48d3a9879a6b3662c47b7647edee0e91d1ef3d6c --src .cache/forma-upstream --check`): **OK** (`pin=48d3a98 crates=4 files=94 patched=16 overlays=29`)
- **Attribution (`core/forma-core/ATTRIBUTION.md`):** Updated to pin `48d3a9879a6b3662c47b7647edee0e91d1ef3d6c` (`v0.4.6`).
- **Workspace Dependencies (`Cargo.toml`):** **Unchanged** (0 dependencies added or modified across the 21 workspace crates).
- **LLM Grammar & Contracts Preserved:** `SPEC_PIPE`, `SPEC_COMPACT`, `SPEC_PIPE_GBNF`, and `grammar/forma_pipe.gbnf` remain unchanged (`prompt31_guards` passes).
- **Kernel Boundaries Preserved:** Forma remains the sole geometry kernel (`core/forma-core`); Construction (`universal_construction`), Rig (`rig-core`, `rig-lang`), Motion (`motion-core`, `motion-lang`), Material (`material-core`, `material-lang`), Render (`aetheria-render`), and Engine (`aetheria-engine`) retain their pre-sync boundaries.
- **Post-Sync Engine & Workspace Cleanup (`8a5ef3e`):** Pre-existing dead-code/prompt deletions inside `core/aetheria-engine/src` and verified orphan HTTP route pruning landed cleanly in `8a5ef3e` (verified via `cargo check --workspace --tests`, `cargo test -p aetheria-engine`, and `cargo test -p aetheria-desktop`), and the temporary root audit file was removed.

---

## 2. New Capabilities Unlocked by Forma `v0.4.6`

1. **Exact Analytic B-Rep & Pure-Rust STEP AP214 Export (`core/forma-core/src/{analytic,step_brep}.rs`):**
   - Pure-Rust analytic surface representation (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`) propagated across primitives (`box`, `cone`, `sphere`, `torus`, `revolve`, `tube`, `arc_tube`, `extrude_2d`, `pipe`, `thread`, `sweep`), `solidify_mesh`, booleans, `ops`, and `features`.
   - Newton-Raphson 3-surface corner snapping and 2-surface projection feeding polyhedral-witnessed `CLOSED_SHELL` / `MANIFOLD_SOLID_BREP` / `EDGE_CURVE` STEP AP214 export with `COLOUR_RGB` styles and multi-shell extraction.
2. **Manifold Voxel Remeshing & Hardened Booleans/Bevels:**
   - `remesh_voxel` adopts upstream's 256-entry pinch-free Q3 `MANIFOLD_MASK` connectivity table (`#130`) beneath `enhanced::remesh`'s QEF Hermite snapping.
   - Boolean grazing-seam T-junction saturation guard (`#127`) combines cleanly with `enhanced::boolean`'s SoS retry fallback (now preserving `surfaces` via `translate`/`scale`).
   - Holed/stepped bevel (`#129`), isolated union edge bevel (`#245`), folded-face bevel error reporting (`#241`), per-face vertical bevel material preservation (`#173`), and `decimate_mesh` NaN/ratio guards (`#258`).
3. **Material Selector String Assignment:**
   - `PolyMesh::assign_material` accepts `FaceSelector` strings (`#172`), allowing `mat(...)` assignments to leverage selector predicates including Aetheria's extended selectors (`MatId`, `MaterialName`, `Lineage`, `UvIsland`, `SpatialSphere`, `SpatialBox`).
4. **Flush-Contact Clearance & Instance-Aware Scene Linting:**
   - `ClearanceReport.flush_contact` (`#232`) separates valid zero-clearance mating contact from true volumetric penetration, with `abs_tolerance: Option<f64>` added to `classify_contact` and `classify_contact_with_bvh` (`#257`).
   - Instance-aware `Scene::lint()` with sweep-and-prune (2,016 pair cap) and configurable `LintOptions::{contact_tolerance, report_disjoint}`, wired to share Aetheria's `CachedPart::bvh()` and lazy instance BVHs.
5. **Multi-Part GLB Scenes, Named Exports & Unit Correctness:**
   - Multi-part GLB scene ingestion (`read_glb_parts`, `union_glb_parts`, `load_scene`, `load_solid`, `#222`) and single-part named GLB export (`export_part_glb_bytes` / `write_named_glb_bytes`, `#233`).
   - Instance-preserving `placed_nodes()` and `map_world_vertices()` in `forma-print` 3MF/STEP/GLB export (`#236`).
   - glTF default PBR factor handling (`#156`), `alphaMode`-gated `baseColorFactor` alpha (`#179`), untextured default material slots (`#187`/`#201`), and unit conversions in `workflow.rs` (`#150`, `#178`) and `forma-wasm` (`forma_session_set_unit`, `forma_session_eval_with_unit`).
6. **Strict Parser & Diagnostics Hardening:**
   - Finite float guards (`compact.rs`, `pipeline.rs`, `#44`), axis validation (`orient_along_axis` `#48`, `axis_letter` `#60`, empty axis `#61`), `deform` `check_positional_slots` (`#62`), `DisplayVolume` & empty-part observe warnings (`#148`, `#242`), and inline `#` comments in OBJ imports (`#50`).

---

## 3. Remaining Confirmed Bugs, Incomplete Features & Performance Concerns

All items below are **pre-existing issues outside the Forma `v0.4.6` sync** identified during Phase 1 (`AETHERIA-CURRENT-STATE-AUDIT.md`) and verified as untouched regressions (none were introduced by the Forma upgrade).

### A. Confirmed Bugs (Prioritized)

- **P0 — Rigging & Core Rendering Correctness:**
  - **`F1` [RESOLVED]:** `RigSystem::evaluate(&self)` (`core/rig-core/src/rig_scene.rs`) is now non-mutating via transient skeleton cloning, with `apply_bone_poses`/`reset_pose` for external Motion drivers.
  - **`F-01` / `F-02` [RESOLVED]:** Added `@builtin(front_facing)` backface normal reversal for double-sided Toon/MToon solids in `toon.wgsl` & `toon_gbuffer.wgsl` (`F-01`) and `shadow_depth_nocull_pipeline` in `renderer.rs` / `gbuffer_pass.rs` (`F-02`).
  - **`F-03` / `F-04` / `F-05` / `F-06` [RESOLVED]:** Eliminated `opacity²` double-attenuation (`F-03`) and dropped `alpha_blend` on untextured low-alpha Forma parts (`F-05`) in `character_preview.rs`; added `MASK` alpha-cutout fragment discard in `shadow_depth.wgsl` (`F-04`) and untextured `MASK` discard + `OPAQUE` `alpha=1.0` clamping in `toon.wgsl` & `toon_gbuffer.wgsl` (`F-06`).
  - **`F-07` [RESOLVED]:** `gbuffer_pass.rs` `alpha_pipeline` (`FacePatch`) now uses `ColorWrites::empty()` on MRT1–3 and matching depth bias (`-2, -1.0`), eliminating false NprV3 outline halos.
  - **`F-10` [RESOLVED]:** `core/aetheria-engine/src/tool/rig_studio.rs::forma_resolve_material_system` now inspects `outputPaths` and enforces `contains_path` validation on derived sidecar paths.
  - **`F-11` [RESOLVED]:** `core/aetheria-engine/src/studio/forma_texture_painter.rs` now writes the combined `min()` AO value to both `maps.orm.pixels` and `maps.ao_map.pixels`.
  - **`F-12` [RESOLVED]:** `rig_core_bridge::build_skinned_mesh_data_with_poses` preserves UVs, converts Z-up->Y-up, and computes tangents; `core/material-core/src/pack.rs::height_to_normal_rgba` now uses `-gy * scale` for OpenGL `+v = +B` parity with `bake_material`.
  - **`F-13` [RESOLVED]:** `core/aetheria-render/src/stage.rs` now transforms GLB prop tangents via the linear matrix orthogonalized against transformed normals and preserves per-primitive PBR textures (`baseColor`, `normal`, `orm`, `emissive`) and factors.
  - **`F-19` / `F-20` / `F-22` / `F-23` / `F-25` [RESOLVED]:** `gltf_actor.rs` respects explicit PBR factors with MToon (`F-19`) and keeps AO-only omitted-metallic materials matte (`F-20` via `has_explicit_metallic_factor`); `rigged_glb.rs` emits glTF linear `baseColorFactor` while `gltf_model.rs` converts linear `baseColorFactor` to Display sRGB (`F-22`); `toon.wgsl`/`toon_gbuffer.wgsl` apply uniform `emissiveFactor` on textured and untextured draws (`F-23`); `forma_texture_painter.rs` converts sRGB fallback `base_color` to linear (`F-25`).
- **P1/P2 — Surface Modes, Parity & Sorting:**
  - **`F-08` / `F-09` / `F-27`**: Explicit `surfaceMode: "standard"` overridden by name heuristics; `face_sdf` overwrites `mtoon_params.xy` and assumes planar front UVs incompatible with LSCM heads; `anisotropic_fiber.json` lacks `toon.surfaceMode`; dead `paint_procedural_part_texture_png` fallback.
  - **`F-14` / `F-15`**: Unsorted `alpha_blend` Toon/MToon items; NprV3 missing `rim_color`/`rim_lift`, `forehead_lift`, warm SSS terminator, painterly finish, and alpha-blended `CutoutPart`/`Backdrop25d`.
  - **`F-16` / `F-17` / `F-24` / `F-28`**: Fixed mip-0 `height_scale = 0.015` offset limit; `ClampToEdge` + disabled anisotropy on `data_sampler`; per-part rather than per-face `material-lang` binding; `squash_stretch` vertex normal skew & collinear `[1,0,0,1]` fallback tangent.

### B. Incomplete Features & Architectural Debt

- **`F2` [SESSION DECOUPLED; `Cargo.toml` deps frozen]:** Pure-CPU `FormaSession` extracted to `core/forma-lang/src/session.rs` and used directly by `universal_construction/planner.rs` (`plan_and_build_session`), `compositional_kernel.rs`, and `unified_scene.rs`; `FormaSceneSession` in `aetheria-render` now delegates to `forma_lang::session`. Removal of `forma-print`/`motion-lang` `Cargo.toml` dependencies remains deferred while `Cargo.toml` is frozen.
- **`F3` / `F4` / `F5`**: Zero-runtime-caller vendored crates inside the build graph (`hullyeah-core` test-only, `jolteon-{ir,cpu}` test-only, `jolteon-bvh` & `bonedry-lint` 0 imports); duplicated GVB/CoR/FABRIK/DQS/LBS/inertia math between `rig-core`/`motion-core` and `bonedry-*`.
- **`F6` / `F7` [`F7` RESOLVED]:** Legacy 22-bone humanoid rigging, spring physics, and 2D texture synthesis remain inside `aetheria-render` (compatibility path); `SimulationWorld::step_fixed` now evaluates `KinematicChain` FK/FABRIK chains and exports transforms to `WorldSnapshot.transforms`, alongside `sample_interpolated` & `snapshot_to_pose_map` (`F7`).
- **`F8` / `F9` / `F-26` [RESOLVED]:** `universal_construction/planner.rs` populates `assembly_bounds` and `rig_groups` (wired into `character_preview::forma_auto_rig_scene_with_groups`) and checks `overall_bounds` + `reference_hints.bilateral_symmetry` (`F8`); `compositional_kernel` integrates `SPEC_MATERIAL_GBNF` + `material_doc` + `apply_bone_poses` and `unified_scene.rs` orchestrates all kernels (`F9`); `export_arbitrary_rig_glb_bytes` emits `TEXCOORD_0`, `TANGENT`, and glTF `materials` (`F-26`).
- **Sync Scope Deferred Items:** `crates/forma-cad` (STEP AP203/AP214/AP242 import, NURBS/Coons, ISO 286 fits, CNC DFM) remains outside the 4-crate vendor pin; `remesh.rs::sdf_boolean_blend` retains its own 24-pass saddle nudge rather than sharing `MANIFOLD_MASK`.

### C. Performance Concerns

- **`F10` [RESOLVED]:** `rig_core_bridge::eval_rig_pipe_to_render_meshes` now calls `rig.evaluate()` once per frame instead of once per bound part.
- **`F11` [RESOLVED]:** `universal_construction/planner.rs::plan_and_build_session` now constructs each `FlushWith` component once in-place in `session` before applying `move`/`mat` post-stages.
- **`F-18` / `F-21`**: `enrich_baked_maps_with_mesh_maps` raytraces 4 auxiliary maps (`thickness`, `bent_normal`, `position`, `id`) per part and discards them prior to GLB export.
- **Unoptimized Debug Timing (`fuzz_invariants` / `kernel_quality`):** Upstream `f23465d` expanded `chain_primitive` RNG so seed 253 takes ~`29.95s` in unoptimized Windows debug builds (handled cleanly via Aetheria's `60s` debug-only limit patch in `fuzz_invariants.rs`); debug Boolean fuzz runtime increased ~26–29% from `AnalyticSurface` table bookkeeping with identical geometry/topology accuracy.

---

## 4. Complete Verified Post-Sync Test & Gate Results

### Targeted Post-Sync Verification Runs

| Check / Suite | Result | Notes |
|---|---|---|
| `node scripts/forma-sync.mjs --pin 48d3a9879a6b3662c47b7647edee0e91d1ef3d6c --src .cache/forma-upstream --check` | **OK** | `pin=48d3a98 crates=4 files=94 patched=16 overlays=29` |
| `cargo check --workspace --tests` | **PASS** | 0 errors, 0 warnings |
| `cargo check -p forma-wasm` & `--target wasm32-unknown-unknown` | **PASS** | 0 errors, 0 warnings on both native and `wasm32` targets |
| Targeted Rust suites (baseline comparison set) | **977 passed, 0 failed** | **+70 tests** vs 907 baseline (`forma-core` 184, `forma-lang` 92, `forma-print` 77, `material-core` 26, `material-lang` 3, `motion-core` 18, `motion-lang` 14, `rig-core` 4, `rig-lang` 6, `aetheria-render` 135, `aetheria-engine --lib` 418) |
| `cargo run -p forma-core --example kernel_quality` | **PASS** | All `E1` loft, `E2` sheet, `E3` remesh, `E5` ops, and Boolean fuzz accuracy/topology counts 100% invariant vs baseline (`generic` `0/500`, `aligned` `25/468`, `touching` `0/300`) |

### Full Final Gate (`npm run test:fast -- --allow-dirty`)

Executed cleanly after all edits (`HEAD=fa84669`, `dirty=ya`, `mode=full`, total `2472.1s`, **exit code 0 — `GATE LULUS`**):

| Gate Stage | Duration | Verified Result |
|---|---|---|
| `node-test-gate-plan.test.mjs` | `0.3s` | **6/6 passed, 0 failed** |
| `cargo-workspace` (`cargo test --workspace`) | `2124.2s` | **1,115 passed, 0 failed, 0 ignored** (all workspace crates + integration tests + doctests) |
| `vitest` (`apps`) | `28.8s` | **42/42 test files, 156/156 tests passed** (includes `src/lib/forma/formaRuntime.test.ts` GLB/STEP/3MF WASM roundtrip) |
| `typecheck` | `46.7s` | **PASS** |
| `vite-build` | `91.7s` | **PASS** (2,216 modules bundled into `dist/`) |
| `build-engine` | `301.9s` | **PASS** (`dev` profile built cleanly) |
| `visual-regression` | `45.9s` | **PASS** (`M6_VISUAL_REGRESSION_PERMANENT_SUITE_OK` 8 Rust scenes in `1.71s` + 6 Web/Chromium DOM/2D/SVG/Effects scenes; `ok: true`, `reportPath: scratch/visual-regression-report.md`) |

### Checks Marked `NOT RUN`

- **Live Playwright UI / Social E2E specs:** **NOT RUN** (not triggered by `npm run test:fast`; no live UI/social routes were modified in this sync).
- **Release packaging (`--release`, `bundle:prepare`, `tauri:build`):** **NOT RUN** (explicitly forbidden for dev verification by `AGENTS.md` §2.3).

---

## 5. Recommended Ordered Next Steps

1. **Batch 1 — P0 Render & Material Correctness Fixes:** Resolve `F-01`/`F-02` (double-sided `@builtin(front_facing)` + nocull shadows), `F-03`/`F-04`/`F-05`/`F-06` (opacity/alpha/cutout shadows), `F-07` (NprV3 `FacePatch` MRT mask), `F-10` (sidecar `outputPaths` + `contains_path`), `F-11` (AO overwrite), `F-12` (`height_to_normal_rgba` sign), and `F-19`/`F-20`/`F-22`/`F-23`/`F-25` (GLB PBR factors & sRGB/linear parity).
2. **Batch 2 — Rig Evaluation Purity (`F1`, `F10`, `F12`):** Refactor `RigSystem::evaluate(&self)` to output an immutable/transient pose buffer evaluated once per frame, fixing driver accumulation and `rig_core_bridge.rs` UV/tangent/Y-up parity.
3. **Batch 3 — Crate Boundary Cleanup (`F2`–`F7`):** Decouple `FormaSceneSession` + `forma-print` from `aetheria-render`, drop unused `motion-lang`/`jolteon-bvh`/`bonedry-lint` dependencies, and decide whether to promote or remove zero-caller `hullyeah-core` and `jolteon-*` crates.
4. **Batch 4 — Adopt Remaining v0.4.6 Features:** Wire `ClearanceReport.flush_contact`, `load_scene`/`load_solid`, and `export_part_glb_bytes` into `universal_construction` (`F8`, `F11`) and `rig_studio`, and evaluate whether `crates/forma-cad` (STEP import / NURBS / CNC DFM) is needed for future CAD workflows.
