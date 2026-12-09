# Authoritative 3D Scene Runtime & Single-Authority Matrix

This document defines the single authoritative runtime for mutable 3D scene state in Aetheria, its production entry points, and the current upstream crate pins.

## 1. Runtime Ownership Diagram

```mermaid
flowchart LR
    AGENT["Agent Runtime / User Intent"] --> CS["Construction Planner (engine/construction)"]
    CK["compositional_kernel (/api/studio/kernels/evaluate)"] -->|Delegates via from_forma_script| US

    CS -->|"FormaSession (PolyMesh)"| US["UnifiedScene (Single 3D Scene State Owner)"]
    US -->|"Repair / Remesh / UV Pack"| HY["Hullyeah Conditioning Bridge"]
    US -->|"RigSystem (FK/IK/GVB/DQS)"| RC["BoneDry + Rig Core"]
    US -->|"SimulationWorld + Jolt + XPBD"| MC["Motion Core + Physics"]
    US -->|"MaterialSystem + BakedMaterialMaps"| MAT["Material Core"]
    US -->|"BVH4 Pick / Offline OpenPBR"| JLT["Jolteon Bridge"]
    US -->|"evaluate_at(time_s) -> EvaluatedSceneFrame"| REN["Aetheria Render (wgpu) & Native FFmpeg MP4/AAC Export"]
    VB["Voicebox Audio (TTS / SFX / BGM)"] --> REN
```

## 2. Production Entry Point Call-Graph

| Entry Point / Route / Tool | Role | Scene State Owner | Motion / Physics | Rig / Skinning | Material | Render / Export |
|---|---|---|---|---|---|---|
| `POST /api/studio/unified/build` & `rig_studio(universal_build \| unified_character)` | Production 3D scene construction (requires validated `ConstructionIr`; opt-in `useDemoFixture: true` for isolated tests/demos only) | `UnifiedScene` (`scene_registry()`) | `SimulationWorld` + `JoltPhysicsSystem` + `XpbdSoftBody` | `RigSystem` via `UnifiedScene::evaluate_at` | `MaterialSystem` via `UnifiedScene::bake_materials` | `wgpu RigRenderer`, `JolteonCpu`, WebGL2 snapshot, GLB |
| `POST /api/studio/unified/{evaluate,mesh,render,pick,edit,export}` | Live 3D evaluation, mesh snapshot, ray-picking (`jolteon-bvh`), gizmo editing, rendering, GLB export | Same `UnifiedScene` (`scene_id`) | `step_jolt_physics`, `step_cloth`, `evaluate_at` | `UnifiedScene::evaluate_at` | `UnifiedScene::baked_materials` | `RigRenderer` / `JolteonCpu` / GLB |
| `POST /api/studio/kernels/evaluate` (`engine/compositional_kernel.rs`) | Thin 4-kernel transactional adapter (Forma/Rig/Motion/Material scripts) | Ephemeral `UnifiedScene` (`from_forma_script`) | `UnifiedScene::set_motion_doc` + `evaluate_at` | `UnifiedScene::set_rig_script` + `evaluate_at` | `UnifiedScene::set_material_doc` + `bake_materials` | `CompositionalSceneResponse` projected from `EvaluatedSceneFrame` |
| `universal_motion` tool | Author, validate, and evaluate `aetheria.universal-motion/v1` timelines | `MotionIrProgram` / `SimulationWorld` | `motion-core` + `motion-lang` | Consumed by `UnifiedScene::evaluate_at` | N/A | Consumed by `UnifiedScene` |
| `render_video` tool (`engine/video_export.rs`) | Native 3D H.264/AAC MP4 export via FFmpeg raw RGBA pipe + Voicebox audio mux | Registered `UnifiedScene` (`scene_id`) | Evaluates every frame deterministically at `fps` | `UnifiedScene::evaluate_at(t)` | Baked Material Core maps | `wgpu` / `JolteonCpu` -> FFmpeg MP4/AAC |
| `film_audio`, `voicebox_speak`, `generate_smart_sfx` | Voiceover TTS (`-14 LUFS`), `.words.json`, RMS lip-sync levels, procedural SFX/BGM | Active workspace / project folder (`projects/<slug>/`) | N/A | Lip-sync RMS consumed by facial blend/pose | N/A | Muxed into `render_video` via `audio_tracks` |

## 3. Deterministic Evaluation Order in `UnifiedScene::evaluate_at(time_s)`

1. Sample `SimulationWorld` at `time_s` (purely functional interpolation — zero cross-frame drift).
2. Apply sampled bone transforms to a transient copy of `RigSystem`, then layer explicit `bone_keyframes` overrides.
3. If `jolt_ragdoll` is active, apply live rigid-body bone deltas; otherwise apply relative `jolt_character` horizontal root offset.
4. Evaluate single-pass FK/IK (`working_rig.evaluate()`) and DQS/LBS skinning (`build_skinned_mesh_data_with_poses`) for every bound entity.
5. Overlay live `XpbdSoftBody` vertex positions for attached cloth/strand entities directly onto the evaluated `MeshData` consumed by `render_frame_with_backend`, WebGL2 mesh snapshots, `video_export`, and `export_evaluated_frame_glb_bytes`.

## 4. Clean Module Layout (`core/aetheria-engine/src/` & `core/aetheria-render/src/`)

- `core/aetheria-render/src/` — Pure leaf GPU (`wgpu`) renderer ONLY (7 `.rs` files + 7 `.wgsl` shaders, **zero** internal domain-kernel dependencies).
- `core/aetheria-engine/src/engine/` — Core 3D Engine Orchestrator (`unified_scene.rs`, `compositional_kernel.rs`, `style_pack.rs`, `character_style.rs`, `material_painter.rs`, `video_export.rs`, `demo_fixtures.rs`, `construction/`, `bridges/{forma_bridge,hullyeah_bridge,rig_core_bridge,jolteon_bridge,glb_reader}.rs`).
- `core/aetheria-engine/src/studio/` — Thin UI ↔ Engine HTTP/IPC Bridge ONLY (7 flat files, 0 subfolders: `mod.rs`, `unified_scene_bridge.rs`, `assets.rs`, `media_stream.rs`, `gpu.rs`, `presets.rs`, `types.rs`).
- `core/aetheria-engine/src/film/` — Workspace Project Registry ONLY (`project_registry.rs`, isolated `<workspace>/projects/<slug>/` subfolders). Legacy 2D HTML5/Three.js stage, `window.AM` scripts, Chrome/Edge CDP exporter, and document/table extractors are **permanently retired**.
- `core/aetheria-engine/src/{session,provider,bridge,cred_store,mcp,tool}/` — Complete AI Agent / LLM Runtime including all 9 core production/system tools (`read`, `write`, `edit`, `apply_patch`, `glob`, `grep`, `bash`, `codemode`, `lsp`) plus `snapshot`, `get_project_context`, `rig_studio`, `universal_motion`, `film_audio`, `voicebox_speak`, `generate_smart_sfx`, `generate_image`, and `render_video`.

## 5. Single-Authority Kernel & Upstream Pin Matrix

Enforced continuously by `core/aetheria-engine/tests/runtime_authority_and_character_benchmark_e2e.rs` and `node scripts/upstream-manager.mjs --validate`:

| Domain | Single Authoritative Implementation | Current Pin / Source | Where to Make Fixes & Upgrades |
|---|---|---|---|
| **Geometry & Surfaces** | `core/forma-{core,lang,print,wasm}` (Sculta + Aetheria `enhanced/*` + Loverocks SDF/deform) via `engine/bridges/forma_bridge.rs` | Sculta `afcc929` (`v0.4.6`) + Loverocks `2b0d00c` | `core/forma-core/src/enhanced/` (or upstream patch in `core/forma-patches/` via `scripts/forma-sync.mjs`) |
| **Mesh Conditioning & UV Pack** | `core/hullyeah-core` via `engine/bridges/hullyeah_bridge.rs` | Hullyeah `da43dee` (`v0.4.0`) | `core/hullyeah-core/src/` (or sync upstream via `scripts/upstream-manager.mjs`) |
| **Rigging, GVB, CoR, LBS/DQS, IK & Quality Metrics** | `core/bonedry-{core,bind,solve,lint}` + `core/rig-core` + `core/rig-lang` via `engine/bridges/rig_core_bridge.rs` | BoneDry `b5e2333` (`v0.1.0`) | `core/bonedry-*/src/` (core math/metrics) or `core/rig-core/src/` (compositional rigging/constraints) |
| **Motion, Kinematics, Physics & Cloth** | `core/motion-core` + `core/motion-lang` (pure-Rust JoltPhysics, `XpbdSoftBody`, `secondary_physics`, `particles`, `bonedry-solve` FABRIK IK) | Native + JoltPhysics `33df8bc` (`v5.7.0`) | `core/motion-core/src/` & `core/motion-lang/src/` |
| **Material & Baking** | `core/material-core` + `core/material-lang` + `engine/{style_pack,material_painter}.rs` | TextureCraft CPU port `13aef20` (`v0.7.2`) | `core/material-core/src/` & `core/material-lang/src/` |
| **Spatial BVH4 & Offline CPU Oracle** | `core/jolteon-{ir,bvh,cpu}` via `engine/bridges/jolteon_bridge.rs` | Jolteon `138fa41` (`v0.1.0-baseline`) | `core/jolteon-*/src/` |
| **GPU Rendering (`wgpu`)** | `core/aetheria-render` (7 `.rs` + 7 `.wgsl`, zero domain-kernel dependencies) | Native Aetheria | `core/aetheria-render/src/` |
| **Audio / TTS / SFX** | `core/voicebox/` + `tool/{film_audio,voicebox,sfx}.rs` | Native Aetheria | `core/voicebox/` & `core/aetheria-engine/src/tool/{film_audio,voicebox,sfx}.rs` |
| **Scene Orchestration & Export** | `core/aetheria-engine/src/engine/{unified_scene,video_export}.rs` | Native Aetheria | `core/aetheria-engine/src/engine/` (wiring/orchestration only — never duplicate kernel math) |
