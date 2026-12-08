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
- **P1/P2 — Surface Modes, Parity & Sorting (`dca95fe` [ALL RESOLVED]):**
  - **`F-08` [RESOLVED]:** `rigged_glb.rs` always writes `"surfaceMode"`, `gltf_model.rs` tracks `surface_mode_explicit`, and `gltf_actor.rs` preserves explicit `"standard"` without name-heuristic override.
  - **`F-09` [RESOLVED]:** Dedicated `head_forward: [f32; 4]` propagated across `DrawItem`, `ObjectUniform`, `GbObjectUniform`, and all 5 WGSL shaders; `face_sdf` preserves `mtoon_params.xy` and evaluates in geometry-invariant 3D normal space compatible with LSCM head UVs.
  - **`F-14` [RESOLVED]:** `GpuMesh::center` added and `alpha_blend` Toon/MToon items sorted back-to-front in both NprV2 (`renderer.rs`) and NprV3 (`gbuffer_pass.rs`).
  - **`F-15` [RESOLVED]:** NprV3 (`toon_gbuffer.wgsl` / `gbuffer_pass.rs`) brought to parity with NprV2 (`apply_painterly_finish`, warm SSS terminator, `forehead_lift`, custom MToon `rim_color`/`rim_lift`, alpha-blended `Backdrop25d` and z-sorted `CutoutPart`).
  - **`F-16` / `F-17` [RESOLVED]:** Per-primitive `height_scale` with mip-aware `textureSample` clamped to `min(h_scale, 0.04)` and `data_sampler` upgraded to `AddressMode::Repeat` + `anisotropy_clamp = 8`.
  - **`F-24` [RESOLVED]:** `FaceMaterialRegion` + `resolve_face_bindings` added to `material-lang` for per-face `Tag`/`MatId` resolution.
  - **`F-27` [RESOLVED]:** `anisotropic_fiber.json` defines `"toon": { "surfaceMode": "anisotropic_strand" }` and dead `paint_procedural_part_texture_png` fallback removed from `character_preview.rs`.
  - **`F-28` [RESOLVED]:** Exact 3×3 cofactor `normal_matrix_3x3` in `toon.wgsl`, `toon_gbuffer.wgsl`, and `outline.wgsl`, plus non-collinear orthonormal fallback tangent; `m6_visual_regression` baselines refreshed and verified.

### B. Incomplete Features & Architectural Debt

- **`F2`–`F5` [RESOLVED in `535fd84`]:** Unused `motion-lang` and redundant direct `jolteon-bvh` dependencies removed from `core/aetheria-render/Cargo.toml` (`forma-print` retained for active `forma_bridge.rs` usage). All vendored subsystems are now wired through explicit runtime adapters in `UnifiedScene`: `hullyeah_bridge` (`ConditioningOp`/`ConditioningProvenance` + attribute preservation + auto skin rebind), `bonedry_bridge` (`bonedry-lint` hygiene + `bind_gvb` in `rig-lang`/`aetheria_rig.gbnf`), and `jolteon_bridge` (`RenderBackend::JolteonCpu`).
- **`F6` / `F7` [`F7` RESOLVED]:** Legacy 22-bone humanoid rigging, spring physics, and 2D texture synthesis remain inside `aetheria-render` (compatibility path); `SimulationWorld::step_fixed` now evaluates `KinematicChain` FK/FABRIK chains and exports transforms to `WorldSnapshot.transforms`, alongside `sample_interpolated` & `snapshot_to_pose_map` (`F7`). Pure-Rust WASM-safe JoltPhysics (`core/motion-core/src/jolt_physics.rs`, `2741cb3`) and vendored `tinyNeDO` WebGPU cloth (`apps/src/lib/physics/tinyNedo/` + `tinyNedoAdapter.ts`, `fd242cc`) are integrated alongside `CharacterActionSequence` (`f8778db`) and Studio `/api/studio/unified/*` + `UnifiedCharacterStudioPanel` (`059690e`).
- **`F8` / `F9` / `F-26` [RESOLVED]:** `universal_construction/planner.rs` populates `assembly_bounds` and `rig_groups` (wired into `character_preview::forma_auto_rig_scene_with_groups`) and checks `overall_bounds` + `reference_hints.bilateral_symmetry` (`F8`); `compositional_kernel` integrates `SPEC_MATERIAL_GBNF` + `material_doc` + `apply_bone_poses` and `unified_scene.rs` orchestrates all kernels (`F9`); `export_arbitrary_rig_glb_bytes` emits `TEXCOORD_0`, `TANGENT`, and glTF `materials` (`F-26`).
- **Sync Scope Deferred Items:** `crates/forma-cad` (STEP AP203/AP214/AP242 import, NURBS/Coons, ISO 286 fits, CNC DFM) remains outside the 4-crate vendor pin; `remesh.rs::sdf_boolean_blend` retains its own 24-pass saddle nudge rather than sharing `MANIFOLD_MASK`.

### C. Performance Concerns

- **`F10` [RESOLVED]:** `rig_core_bridge::eval_rig_pipe_to_render_meshes` now calls `rig.evaluate()` once per frame instead of once per bound part.
- **`F11` [RESOLVED]:** `universal_construction/planner.rs::plan_and_build_session` now constructs each `FlushWith` component once in-place in `session` before applying `move`/`mat` post-stages.
- **`F-18` / `F-21` [RESOLVED in `dca95fe`]:** `enrich_baked_maps_with_mesh_maps` now raytraces only `MeshMapKind::AmbientOcclusion` by default (merged into ORM), while `enrich_baked_maps_with_mesh_maps_ext(..., true)` preserves opt-in full auxiliary map baking.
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

## 5. Minimum Viable Capability (`AT-01` .. `AT-12`) & Integrated Verification Summary

All 12 MVC acceptance tests, interactive Studio 60fps WebGL2 + live `tinyNeDO` cloth viewport, `rig-core`/`BoneDry` auto-rigging migration, and full workspace `npm run test:fast` gate pass on `main` (`829adda`..`8bbc8f4`):

- **Stage 1 (`829adda`):** Aligned Rust ↔ TypeScript `camelCase` JSON contracts (`RigHygieneReport`, `ConditioningProvenance`, `ClothBindingSpec`, `CharacterActionStep`), cached `RigRenderer` in `/api/studio/unified/render`, and wired single-source `tinyNedoAssetsPlugin` in `apps/vite.config.ts` to serve `/tinyNedo/{shaders,weights}/*` in dev and bundle into `dist/tinyNedo/`.
- **Stage 2 (`c807273`):** Routed `rig-core::constraints::solve_fabrik_on_skeleton` through `bonedry_bridge::solve_cone_limited_fabrik_chain`, unified `JoltPhysicsSystem` inside `motion-core::SimulationWorld`, fed authoritative Jolt ground height & character controller travel directly into `UnifiedScene::evaluate_at()`, added live bone-derived body sphere/capsule colliders and deterministic timeline scrub reset to `XpbdSoftBody`, and exported real Forma `cloak` geometry (`restPositionsYup` + `indices`) to Studio's `TinyNedoClothAdapter`.
- **Stage 3 (`807c2d6`):** Honored caller `Camera3D` in `jolteon_bridge::render_glb_bytes_offline_cpu_with_camera` via `Mat4::yup_to_zup()`, and embedded baked Material Core PBR PNG textures (`albedo`, `orm`, `normal`, `emissive`) + multi-bone sampled `SimulationWorld` animation clips into exported `.glb` and posed-frame `JolteonCpu` `.glb`.
- **Stage 4 (`2325389`):** Upgraded `CharacterActionSequence` to full-body articulation (`root`, `pelvis`, `spine`, `chest`, `neck`, `head`, `shoulder_l/r`, `arm_l/r`, `thigh_l/r`, `shin_l/r` knees, `foot_l/r` ankles), added arbitrary `ConstructionIr` auto-rig/material builder & natural-language prompt planner (`UnifiedScene::build_from_prompt`), accepted `constructionIr`/`prompt` on `/api/studio/unified/build`, and exposed `rig_studio(action="unified_character")` to the AI agent.
- **Stage 5 & Audit Fixes (`ed5c715`, `4d9e903`):** Added `/api/studio/unified/pick` (exact perspective ray-triangle 3D picking) & `/api/studio/unified/edit` (live Forma Transform Gizmo with cloth resync, Material Core parameter inspector + ORM roughness/metallic re-bake + auto-UV, editable `CharacterActionSequence` tracks), prompt sequence sync, and non-destructive Jolt foot-lift guard.
- **Stage A (`f8857b1`):** Added `eye_l`, `eye_r`, `jaw` facial bones (19-bone humanoid) with eye-gaze saccades, periodic blink, and jaw articulation, plus `POST /api/studio/unified/mesh` exporting evaluated Y-up geometry, `bodyCapsules`, and live `clothPinTargets`.
- **Stage B (`72f7e91`):** Added zero-dependency 60fps client-side WebGL2 3D viewport (`apps/src/lib/studio/unifiedWebglViewport.ts`) streaming live deformed cloth vertices directly from `TinyNedoClothAdapter` (WebGPU / CPU XPBD) with recomputed smooth normals and direct interactive 3D X/Y/Z Transform Gizmo arrow dragging (alongside `wgpu` GPU Final & `Jolteon` CPU backend toggles).
- **Stage C (`8bbc8f4`):** Migrated `universal_build(autoRig=true)` onto mature `UnifiedScene` (`rig-core` + `BoneDry` + Material Core PBR), delegated `aetheria-render::auto_weight::skin_mesh_dqs_general` directly to `rig_core::evaluate_dqs_skinning`, and removed dead legacy wrappers (`export_rigged_character_glb`, deprecated snake_case TS cloth fields).
- **Stage D Full Gate (`npm run test:fast -- --allow-dirty` on `HEAD=8bbc8f4`):** **GATE LULUS (`TOTAL 1910.4s`, exit 0)** — `node-test-gate-plan.test.mjs` (`6/6`), `cargo-workspace` (all workspace crates + integration + doctests PASS), `vitest` (`45/45` files, `166/166` tests), `typecheck` (PASS), `vite-build` (`2,221` modules + `dist/tinyNedo/*`), `build-engine` (PASS), and `visual-regression` (`M6_VISUAL_REGRESSION_PERMANENT_SUITE_OK` 8 Rust scenes + 6 headless Chromium scenes, `ok: true`).
- **Batch 1A (`31cb6d1`):** Wired end-to-end `JoltRagdoll` (`enable_jolt_ragdoll` / `disable_jolt_ragdoll`, `GroupFilterTable`-style constrained-pair collision exclusion, angular-inertia-aware effective mass, Y-up→Z-up delta mapping), `transparentBackground` (alpha=0 clear color on both `wgpu` `RenderProfile::NprV2` and `JolteonCpu`), explicit `anticipation` & `follow_through` animation phases, and editable per-bone `BoneKeyframe` tracks.
- **Batch 1B (`10dc827`):** Added Studio Prev/Next frame buttons (`±1/30s` + frame counter), `Ragdoll` and `Alpha BG` toolbar toggles (WebGL2 alpha canvas + checkerboard + server `transparentBackground`), per-bone keyframe editor row, and real-browser Playwright E2E spec `e2e/unified-character-studio.spec.ts` (`AT-11`).
- **Batch 2A (`38d2c5e`):** Unified `motion-core::SimulationWorld` and `studio/physics_bridge.rs` onto strictly ONE authoritative rigid-body solver (`JoltPhysicsSystem`, adding `JoltShape::TriangleMesh`, `JoltConstraint::Spring`, and exact pre-solve PGS restitution bias) and deleted legacy `PhysicsWorld` (~620 lines of duplicate solver removed; Target Architecture Rule 5 satisfied).
- **Batch 2B (`1d25ae1`):** Consolidated `DualQuat`, `evaluate_indexed_fk`, `solve_ccd_ik_chain`, `point_segment_distance`, and `compute_inverse_quartic_weights` into the single authoritative `rig-core` kernel and deleted all duplicate FK/IK/DQS/auto-weight math from `aetheria-render` (Target Architecture Rules 4 & 11 satisfied).
- **Final Full Gate (`HEAD=1d25ae1`):** `npm run test:fast -- --allow-dirty` **GATE LULUS (`TOTAL 2333.3s`, exit 0)** + `e2e/unified-character-studio.spec.ts` **PASS (27.7s)** + `e2e/rig-studio.spec.ts` **PASS (13.1s)**.
