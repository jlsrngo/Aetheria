# Authoritative 3D Scene Runtime & Single-Authority Matrix

This document defines the single authoritative runtime for mutable 3D scene state in Aetheria, its isolated crate boundaries, and its production entry points.

## 1. Runtime Ownership Diagram

```mermaid
flowchart LR
    AGENT["core/llm-runtime (Agent / Tool Runtime)"] --> CS["scene_core::construction (Construction Planner)"]
    CK["scene_core::compositional_kernel (/api/studio/kernels/evaluate)"] -->|Delegates via from_forma_script| US

    CS -->|"geometry::lang::session (PolyMesh)"| US["UnifiedScene (scene-core DNA + Depsgraph + Datablocks)"]
    US -->|"Repair / Remesh / UV Pack"| HY["core/conditioning"]
    US -->|"RigSystem + ShapeKeyBank"| RC["core/rigging (Core + Bind/Solve/Lint + Lang)"]
    US -->|"SimulationWorld + Jolt + XPBD"| MC["core/motion (Core + Lang)"]
    US -->|"MaterialSystem + BakedMaterialMaps"| MAT["core/material (Core + Lang)"]
    US -->|"BVH4 Pick / Offline OpenPBR"| JLT["core/render-cpu"]
    US -->|"evaluate_at(time_s) -> Arc&lt;EvaluatedSceneFrame&gt;"| REN["core/render-gpu (wgpu pure-leaf) -> Compositor/Sequencer -> FFmpeg MP4/AAC"]
    AUD["core/audio (TTS / SFX / Lip-Sync RMS)"] --> REN
```

## 2. Production Entry Point Call-Graph

| Entry Point / Route / Tool | Role | Scene State Owner | Motion / Physics | Rig / Skinning | Material | Render / Export |
|---|---|---|---|---|---|---|
| `POST /api/studio/unified/build` & `rig_studio` (`universal_build` / `unified_character`) | Production 3D scene construction (requires validated `ConstructionIr`) | `UnifiedScene` (`scene_core::scene_registry`) | `SimulationWorld` + `JoltPhysicsSystem` + `XpbdSoftBody` | `RigSystem` + `ShapeKeyBank` | `MaterialSystem` via `bake_materials` | `render-gpu` (`wgpu`), `render-cpu`, WebGL2 snapshot, GLB |
| `POST /api/studio/unified/{evaluate,mesh,render,pick,edit,export}` | Live 3D evaluation, mesh snapshot, BVH4 picking, gizmo/tool edits, render, GLB export | Same `UnifiedScene` (`scene_id`) | `step_jolt_physics`, `step_cloth`, `evaluate_at_shared` | `evaluate_at_shared` | Incremental `DatablockStore` | `RigRenderer` / `render-cpu` / GLB |
| `POST /api/studio/kernels/evaluate` (`scene-core/src/compositional_kernel.rs`) | Thin 4-kernel transactional adapter | Ephemeral `UnifiedScene` | `set_motion_doc` + `evaluate_at` | `set_rig_script` + `evaluate_at` | `set_material_doc` + `bake_materials` | `CompositionalSceneResponse` |
| `universal_motion` tool (`llm-runtime`) | Author, validate, and evaluate `aetheria.universal-motion/v1` timelines | `MotionIrProgram` / `SimulationWorld` | `core/motion` | Consumed by `UnifiedScene::evaluate_at` | N/A | Consumed by `UnifiedScene` |
| `render_video` tool (`scene-core/src/video_export.rs`) | Native 3D H.264/AAC MP4 export via FFmpeg raw RGBA pipe + `ShotSequencer` / `CompositorStack` + `core/audio` | Registered `UnifiedScene` (`scene_id`) | Deterministic evaluation at `fps` | `evaluate_at(t)` | Cached `DatablockStore` maps | `render-gpu` / `render-cpu` -> FFmpeg MP4/AAC |
| `film_audio`, `voicebox_speak`, `generate_smart_sfx` | Voiceover TTS (`-16 LUFS` / `-1.0 dBTP`), `.words.json`, RMS lip-sync, procedural SFX/BGM | Native `scene.json` inside `projects/<slug>/` | N/A | RMS drives `ShapeKeyBank::apply_lipsync_rms` | N/A | Muxed into `render_video` via `audio_tracks` (sidechain duck + loudnorm) |

## 3. Clean 11-Unit `core/` Layout

- `core/geometry/` (+ `core/geometry/wasm/` -> `apps/public/wasm/geometry.wasm`) — Modeling kernel, non-destructive `modifiers/`, 2D-in-3D `stroke_fx/`, Forma-Pipe `lang/`, 3D print DFM `print/`.
- `core/conditioning/` — Topological repair, isotropic/voxel remesh, quadrify, UV unwrap/pack, CoACD collision hulls.
- `core/rigging/` — Consolidated `core`, `bind`, `solve`, `lint`, `RigSystem`, `shapekeys/`, and `lang/` (`aetheria_rig.gbnf`).
- `core/motion/` — `SimulationWorld`, JoltPhysics, XPBD soft bodies, secondary springs, particles, and `lang/` (`aetheria_motion.gbnf`).
- `core/material/` — `MaterialGraph` IR DAG, noise3d, 3D baking, paint, presets, and `lang/` (`aetheria_material.gbnf`).
- `core/render-cpu/` — Consolidated 16-bin SAH BVH4, `fast_eevee`, and `path_cycles` OpenPBR CPU oracle.
- `core/render-gpu/` — Pure leaf GPU (`wgpu` + 7 WGSL shaders, **zero** internal domain-kernel dependencies).
- `core/audio/` — Voicebox TTS, Pedalboard broadcast DSP, SFX engine, storyboard mixer.
- `core/scene-core/` — `UnifiedScene`, incremental `SceneDepsgraph`, `DatablockStore`, `compositor/`, `sequencer/`, `construction/`, `scene_registry`, `video_export` (**zero** `axum`, `llm-runtime`, or `studio-host` dependencies).
- `core/llm-runtime/` — Agent turn loop, `session/`, `provider/`, `tool/`, `mcp/`, `bridge/`, `cred_store/`, `film/project_registry.rs`.
- `core/studio-host/` — Axum HTTP server (`studio/`, `desktop/`, `http_guard`), `studio-host::main` (`aetheria-engine` binary), and Tauri backend dependency.

## 4. Guarded Architectural Invariants

Enforced automatically by `core/studio-host/tests/`:
- `scene_core_depsgraph_and_boundaries_e2e.rs`: proves `core/scene-core` has zero imports/deps on `llm-runtime`, `studio-host`, or `axum`, and verifies incremental dirty-flag cache hits across material, pose, and single-part geometry edits.
- `runtime_authority_and_character_benchmark_e2e.rs`: enforces pure-leaf `core/render-gpu`, delegates picking to `core/render-cpu` BVH4, forbids duplicate character fallbacks or retired 2D/HTML paths, and verifies full 6-engine causality + native FFmpeg MP4 export.
