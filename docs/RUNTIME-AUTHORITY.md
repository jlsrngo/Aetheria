# Authoritative 3D Scene Runtime & Adapter Boundaries

This document defines the single authoritative runtime for mutable 3D scene state in Aetheria and maps all production entry points, compilers, and intentional 2D/HTML/SVG adapters.

## 1. Runtime Ownership Diagram

```mermaid
flowchart LR
    NL["Intent / ConstructionIr / Forma-Pipe"] --> CS["Construction Planner (universal_construction)"]
    MO["SceneMotionIntent -> motion_orchestrator"] -->|Typed UniversalMotionDoc Adapter| US
    CK["compositional_kernel (/api/studio/kernels/evaluate)"] -->|Delegates via from_forma_script| US

    CS -->|"FormaSession (PolyMesh)"| US["UnifiedScene (Single 3D Scene State Owner)"]
    US -->|"Optional Repair/Remesh"| HY["Hullyeah Conditioning Adapter"]
    US -->|"RigSystem (FK/IK/DQS)"| RC["Rig Core"]
    US -->|"SimulationWorld + Jolt + XPBD"| MC["Motion Core + Physics"]
    US -->|"MaterialSystem + BakedMaterialMaps"| MAT["Material Core"]
    US -->|"evaluate_at(time_s) -> EvaluatedSceneFrame"| REN["Aetheria Render (wgpu / JolteonCpu) & GLB Export"]

    MO -->|"2D / HTML / SVG / Film Projects"| UI2D["universal_interpreter (Separate 2D/Film Domain)"]
```

## 2. Production Entry Point Call-Graph

| Entry Point / Route | Role | Scene State Owner | Motion / Physics Evaluator | Rig / Skinning Evaluator | Material Evaluator | Render / Export Consumer |
|---|---|---|---|---|---|---|
| `POST /api/studio/unified/build` | Production 3D scene construction (requires validated `ConstructionIr` + optional `rigScript`, `materialDoc`, `stylePack`, action `sequence`/`prompt`; opt-in `useDemoFixture: true` for isolated benchmark/demo fixtures only) | `UnifiedScene` (in `scene_registry()`) | `SimulationWorld` + `JoltPhysicsSystem` + `XpbdSoftBody` | `RigSystem` via `UnifiedScene::evaluate_at` | `MaterialSystem` via `UnifiedScene::bake_materials` | `wgpu RigRenderer`, `JolteonCpu`, WebGL2 snapshot, GLB |
| `POST /api/studio/unified/{evaluate,mesh,render,pick,edit,export}` | Production 3D evaluation, live gizmo editing, ray-picking, rendering, export | Same `UnifiedScene` (`scene_id`) | `UnifiedScene::step_jolt_physics`, `step_cloth`, `evaluate_at` | `UnifiedScene::evaluate_at` | `UnifiedScene::baked_materials` | `RigRenderer` / `JolteonCpu` / `LoadedGltfModel`-validated GLB |
| `POST /api/studio/kernels/evaluate` (`compositional_kernel.rs`) | Thin 4-kernel transactional adapter (Forma/Rig/Motion/Material scripts) | Ephemeral `UnifiedScene` (`from_forma_script`) | Delegated to `UnifiedScene::set_motion_doc` + `evaluate_at` | Delegated to `UnifiedScene::set_rig_script` + `evaluate_at` | Delegated to `UnifiedScene::set_material_doc` + `bake_materials` | Returns `CompositionalSceneResponse` projected from `EvaluatedSceneFrame` |
| `motion_orchestrator::orchestrate_motion` | Universal Motion intent compiler & conflict coordinator | Stateless compiler (`UniversalMotionDoc`) | Compiles normalized `UniversalMotionDoc`; 3D scenes consume via `UnifiedScene::apply_orchestrated_motion` | Consumed by `UnifiedScene::evaluate_at` for 3D actors | N/A | Consumed by `UnifiedScene` (3D) or `universal_interpreter` (2D/HTML/SVG/film) |
| `universal_interpreter.rs` (`/api/studio/universal-motion/compile`) | 2D / HTML / SVG / DOM film project compiler & runtime | Separate 2D/Web/Film workspace project | `UniversalMotionRuntime` (2D DOM/SVG/film) | N/A (2D/Film only; legacy 3D `RigScene` deleted) | Film/CSS/SVG styles | Headless Chromium / Web / Film MP4 |

## 3. Deterministic Evaluation Order in `UnifiedScene::evaluate_at(time_s)`

1. Sample `SimulationWorld` at `time_s` (purely functional interpolation — zero cross-frame drift).
2. Apply sampled bone transforms to a transient copy of `RigSystem`, then layer explicit `bone_keyframes` overrides.
3. If `jolt_ragdoll` is active, apply live rigid-body bone deltas; otherwise apply relative `jolt_character` horizontal root offset.
4. Evaluate single-pass FK/IK (`working_rig.evaluate()`) and DQS skinning (`build_skinned_mesh_data_with_poses`) for every bound entity.
5. Overlay live `XpbdSoftBody` vertex positions for attached cloth entities (`cloak`, etc.) directly onto the evaluated `MeshData` consumed by `render_frame_with_backend`, WebGL2 mesh snapshots, and `export_evaluated_frame_glb_bytes`.

## 4. Retained Separate Domains & Migration Notes

- **`universal_interpreter.rs` (`core/aetheria-engine/src/film/universal_interpreter.rs`)** is intentionally isolated under `src/film/` as the separate 2D/HTML/SVG film compiler. It does not own mutable 3D `UnifiedScene` state and no longer emits legacy `rig-film.json`.
- **`compositional_kernel.rs` (`core/aetheria-engine/src/engine/compositional_kernel.rs`)** is a thin 4-kernel adapter over `UnifiedScene` (enforced by `runtime_authority_and_character_benchmark_e2e.rs`).
- **Clean Module Separation in `core/aetheria-engine/src/` and `core/aetheria-render/src/`:**
  - `core/aetheria-render/src/` — Pure leaf GPU (`wgpu`) renderer ONLY (7 `.rs` files + 7 `.wgsl` shaders, **zero** internal domain-kernel crate dependencies: accepts render-ready `MeshData`, textures, `Camera3D`, `NprV3Settings` and produces RGBA frames).
  - `core/aetheria-engine/src/engine/` — Core 3D Engine Orchestrator (`UnifiedScene`, `bridges/{forma_bridge,hullyeah_bridge,rig_core_bridge,jolteon_bridge,glb_reader}`, `construction/`, `style_pack`, `compositional_kernel`, `material_painter`, `motion_orchestrator`, `physics_bridge`, `demo_fixtures`).
  - `core/aetheria-engine/src/studio/` — Thin UI ↔ Engine HTTP/IPC Bridge ONLY (9 flat files, 0 subfolders: `mod.rs`, `unified_scene_bridge.rs`, `assets.rs`, `asset_registry.rs`, `media_stream.rs`, `gpu.rs`, `presets.rs`, `styles.rs`, `types.rs`).
  - `core/aetheria-engine/src/film/` — Isolated 2D/HTML5 Canvas/SVG Video & FFmpeg Film Pipeline.
- **Complete Legacy 3D Runtime Elimination:** The entire legacy `RigScene` / `RigFilmSpec` / `PartSpec` / procedural character animation / 22-bone `rigged_glb` / `character_preview` / `rig_bridge` / `decal_paint` / `mannequin` / `bvh` runtime (~100+ legacy files, assets, examples, tests, plus `tiny-skia` dependency) has been permanently deleted. Production `POST /api/studio/unified/build` and `rig_studio(unified_character)` validate `ConstructionIr` upfront and reject missing `constructionIr` with a `[CHECK]` error unless `useDemoFixture: true` is explicitly specified; test/demo fixtures live strictly in `core/aetheria-engine/src/engine/demo_fixtures.rs`.

## 5. Single-Authority Kernel & Upstream Sync Matrix

Enforced continuously by `runtime_authority_and_character_benchmark_e2e::single_3d_runtime_architecture_guard_and_cross_kernel_causality`:

| Domain | Single Authoritative Implementation | Eliminated Duplicate / Legacy Path |
|---|---|---|
| **Geometry & Surfaces** | `core/forma-{core,lang,print,wasm}` (Sculta + Enhanced + Loverocks SDF/deform) via `engine/bridges/forma_bridge.rs` | `character_spec.rs`, `parametric/{domains,generator,grammar,qa_loop,scene_desc,style_desc,cache}.rs`, `assets/parametric/*.generator.json`, `unified_anime_base.rs`, `character*.rs`, `vector2d.rs` (all deleted); `aetheria-render` has zero `forma-*` dependencies |
| **Mesh Conditioning** | `core/hullyeah-core` (`5813da5`) via `engine/bridges/hullyeah_bridge.rs` | Hand-rolled repair loops consolidated behind `hullyeah_bridge` |
| **Rigging, GVB, CoR, LBS, IK** | `core/rig-core` + `core/rig-lang` delegating to vendored `core/bonedry-{core,bind,solve,lint}` (`a2cc208`) via `engine/bridges/rig_core_bridge.rs` | Hand-reimplemented GVB Dijkstra, O(V·T) CoR, and LBS replaced with `bonedry-bind`; legacy `ik.rs`, `auto_weight.rs`, `skin25d.rs`, `skeleton.rs`, `vrm_extensions.rs`, `vrm_spring.rs`, `gltf_model.rs`, duplicate CCD IK, `constraints.rs`, and `solve_cone_fabrik_ik` deleted |
| **Motion, Kinematics, Physics & Cloth** | `core/motion-core` + `core/motion-lang` (pure-Rust JoltPhysics `33df8bc`, `XpbdSoftBody`, `secondary_physics`, `particles`, `bonedry-solve` FABRIK IK) | Duplicate FABRIK IK in `motion-core/src/kernel.rs` delegated to `bonedry-solve`; legacy `physics.rs`, `spring.rs`, `motion.rs`, `vrm_spring.rs` deleted from `aetheria-render`; non-whitelist `apps/src/lib/physics/tinyNedo/` duplicate cloth solver deleted |
| **Material & Baking** | `core/material-core` + `core/material-lang` (TextureCraft `0.7.2` / `13aef207` adapted port) + `engine/style_pack.rs` | Deprecated object-noun `classify_material_class` & 4 legacy fallbacks deleted; `world_catalog.rs` & `face_atlas.rs` moved out of `aetheria-render` into `engine/style_pack.rs` |
| **Spatial BVH & Offline Oracle** | `core/jolteon-{ir,bvh,cpu}` (`138fa41`) via `engine/bridges/jolteon_bridge.rs` (`pick_meshes_with_jolteon_bvh` 4-wide SIMD BVH4 picking + offline OpenPBR oracle) | Local brute-force `ray_triangle_intersect` loop in `unified_scene_bridge.rs` deleted |
| **Rendering (`wgpu`)** | `core/aetheria-render` (100% pure zero-dependency `wgpu` GPU leaf crate: 7 `.rs` files + 7 `.wgsl` shaders) | Zero domain-kernel dependencies (`forma-*`, `hullyeah-core`, `rig-*`, `motion-core`, `material-core`, `jolteon-*`, `gltf`); zero duplicate GPU renderer; zero catalogs/VRM loaders/solvers inside `aetheria-render` |
| **Scene Orchestration** | `core/aetheria-engine/src/engine/unified_scene.rs` (`UnifiedScene`) | Hardcoded 17-part humanoid isolated to `engine/demo_fixtures.rs` (opt-in `useDemoFixture: true` only; zero silent production fallback) |
