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
| `POST /api/studio/unified/build` | Production 3D scene construction (`ConstructionIr` + optional `rigScript`, `materialDoc`, `stylePack`, action `sequence`/`prompt`) | `UnifiedScene` (in `scene_registry()`) | `SimulationWorld` + `JoltPhysicsSystem` + `XpbdSoftBody` | `RigSystem` via `UnifiedScene::evaluate_at` | `MaterialSystem` via `UnifiedScene::bake_materials` | `wgpu RigRenderer`, `JolteonCpu`, WebGL2 snapshot, GLB |
| `POST /api/studio/unified/{evaluate,mesh,render,pick,edit,export}` | Production 3D evaluation, live gizmo editing, ray-picking, rendering, export | Same `UnifiedScene` (`scene_id`) | `UnifiedScene::step_jolt_physics`, `step_cloth`, `evaluate_at` | `UnifiedScene::evaluate_at` | `UnifiedScene::baked_materials` | `RigRenderer` / `JolteonCpu` / `LoadedGltfModel`-validated GLB |
| `POST /api/studio/kernels/evaluate` (`compositional_kernel.rs`) | Thin 4-kernel transactional adapter (Forma/Rig/Motion/Material scripts) | Ephemeral `UnifiedScene` (`from_forma_script`) | Delegated to `UnifiedScene::set_motion_doc` + `evaluate_at` | Delegated to `UnifiedScene::set_rig_script` + `evaluate_at` | Delegated to `UnifiedScene::set_material_doc` + `bake_materials` | Returns `CompositionalSceneResponse` projected from `EvaluatedSceneFrame` |
| `motion_orchestrator::orchestrate_motion` | Universal Motion intent compiler & conflict coordinator | Stateless compiler (`UniversalMotionDoc`) | Compiles normalized `UniversalMotionDoc`; 3D scenes consume via `UnifiedScene::apply_orchestrated_motion` | Consumed by `UnifiedScene::evaluate_at` for 3D actors | N/A | Consumed by `UnifiedScene` (3D) or `universal_interpreter` (2D/HTML/SVG/film) |
| `universal_interpreter.rs` (`/api/studio/universal-motion/compile`) | 2D / HTML / SVG / DOM / RigFilm project compiler & runtime | Separate 2D/Web/Film workspace project | `UniversalMotionRuntime` (2D DOM/SVG/film) | `RigScene` for film preview exports | Film/CSS/SVG styles | Headless Chromium / Web / Film MP4 |

## 3. Deterministic Evaluation Order in `UnifiedScene::evaluate_at(time_s)`

1. Sample `SimulationWorld` at `time_s` (purely functional interpolation — zero cross-frame drift).
2. Apply sampled bone transforms to a transient copy of `RigSystem`, then layer explicit `bone_keyframes` overrides.
3. If `jolt_ragdoll` is active, apply live rigid-body bone deltas; otherwise apply relative `jolt_character` horizontal root offset.
4. Evaluate single-pass FK/IK (`working_rig.evaluate()`) and DQS skinning (`build_skinned_mesh_data_with_poses`) for every bound entity.
5. Overlay live `XpbdSoftBody` vertex positions for attached cloth entities (`cloak`, etc.) directly onto the evaluated `MeshData` consumed by `render_frame_with_backend`, WebGL2 mesh snapshots, and `export_evaluated_frame_glb_bytes`.

## 4. Retained Separate Domains & Migration Notes

- **`universal_interpreter.rs` (2D/HTML/SVG/Film)** is intentionally retained as a separate domain for web motion-graphics & film compilation. It does not own mutable 3D `UnifiedScene` state.
- **`compositional_kernel.rs`** was consolidated from an independent evaluation pipeline into a thin adapter over `UnifiedScene` (enforced by `runtime_authority_and_character_benchmark_e2e.rs`).
- **Single Universal Construction Path:** The separate character-only `character_spec.rs` (`CharacterSpecIr`) path has been fully retired and deleted in accordance with `docs/CONSTRUCTION.md` and `docs/UNIVERSAL-PIPELINE-GAP-AUDIT.md`. All 3D object domains (organic characters, clothing, sculpted props, and hard-surface mechanical assemblies) flow through `ConstructionIr -> Forma/Sculta/Loverocks -> Hullyeah -> Material Core -> Rig Core -> Motion/Jolt/XPBD -> UnifiedScene::from_universal_scene`.
