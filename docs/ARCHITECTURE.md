# Aetheria — Architecture Contract

**Document type:** Stable architecture contract  
**Status:** Foundational (aligned with Unified 11-Unit Architecture)  
**Change policy:** Changes to ownership boundaries require an explicit architecture decision.

## 1. Purpose

Aetheria is an **AI-native 3D animation-production engine** built around declarative LLM contracts outside and a unified, Blender-class incremental engine inside:

1. **Agent / LLM Production Runtime (`core/llm-runtime`):** understands user instructions, plans production, generates/edits JSON & Animation IR, invokes production tools, evaluates rendered previews, and iterates.
2. **Unified 3D Scene Core (`core/scene-core`) + Core Domain Engines:** integrates `UnifiedScene` ("DNA"), incremental `SceneDepsgraph`, shared `Arc`-backed `DatablockStore`, `ShotSequencer`, `CompositorStack`, 6 domain kernels, `render-gpu` (`wgpu`), `render-cpu`, `audio`, and native FFmpeg H.264/AAC export.

## 2. Foundational Principles

1. **Declarative outside, unified inside:** Agent/LLM & Studio continue using compact declarative contracts (`ConstructionIr`, Forma-Pipe, Rig-Pipe, Universal Motion IR, Material IR, `grammar/*.gbnf`), while runtime internals execute as one cohesive scene DNA + incremental Depsgraph.
2. **Single authority:** Every domain has exactly one authoritative crate responsible for its core data and algorithms.
3. **No competing engines or silent fallbacks:** Never create an alternative geometry generator, second rig/IK/skinning solver, parallel physics/motion runtime, duplicate material baker, or hardcoded character fallback anywhere in the repo.
4. **Fix at the owner:** Implement fixes/features directly in the owning core crate and follow [ACCEPTANCE.md](ACCEPTANCE.md) (no new `enhanced/` side-by-side splits).
5. **Workspace isolation:** The engine and IDE stay strictly isolated from user workspaces via `contains_path` and `resolve_isolated_path`.

## 3. Canonical Subsystem Ownership (`core/` 11-Unit Layout)

| Domain | Authoritative Unit (`core/`) | Key Modules & Capabilities | Strictly Forbidden Elsewhere |
|---|---|---|---|
| **Geometry, Modifiers & Stroke FX** | `core/geometry` (+ `core/geometry/wasm` → `geometry.wasm`) | `core/` (polyhedral kernel, booleans, sculpt, curves, BVH, surface signals), `modifiers/` (non-destructive stack), `stroke_fx/` (anime 2D-in-3D strokes), `lang/` (Forma-Pipe/Compact + session), `print/` (DFM, 3MF, STEP) | Never build parallel mesh/character/prop generators in `scene-core`, `render-gpu`, or `apps/`. |
| **Mesh Conditioning & UV Packing** | `core/conditioning` (bridged via `scene-core/src/bridges/hullyeah_bridge.rs`) | Mesh repair, isotropic/voxel remeshing, quadrification, UV unwrap/pack, CoACD convex decomposition | Never write hand-rolled mesh repair, remeshing, or UV packers outside `core/conditioning`. |
| **Rigging, IK, Skinning & Shape Keys** | `core/rigging` (bridged via `scene-core/src/bridges/rig_core_bridge.rs`) | `bonedry_{core,bind,solve,lint}`, `core/` (`RigSystem`, GVB, CoR, DQS/LBS), `shapekeys/` (lip-sync & pose-driven correctives), `lang/` (`grammar/aetheria_rig.gbnf`) | Never add local IK solvers, auto-weighters, or LBS/DQS math in `render-gpu`, `motion`, or `apps/`. |
| **Motion, Kinematics & Physics / Cloth** | `core/motion` | `SimulationWorld`, 16-op Motion IR, `jolt_physics`, `xpbd_softbody`, `secondary_physics`, `particles`, `lang/` (`grammar/aetheria_motion.gbnf`) | Never compute physics, springs, cloth, or procedural 3D locomotion in `render-gpu` or browser JS. |
| **Materials, Smart Masks & Texture Baking** | `core/material` + `scene-core/src/{style_pack,material_painter}.rs` | `MaterialGraph` IR DAG, noise3d, paint, procedural, 3D baking, `lang/` (`grammar/aetheria_material.gbnf`) | Never add duplicate texture bakers or object-noun material hacks in `render-gpu`. |
| **Spatial BVH4 & Offline CPU Oracle** | `core/render-cpu` (bridged via `scene-core/src/bridges/jolteon_bridge.rs`) | `ir/`, `bvh/` (16-bin SAH BVH4 + Woop), `cpu/` (`path_cycles`, `fast_eevee`, OpenPBR oracle) | Never write brute-force raycast loops or a second CPU raytracer in `scene-core` or `apps/`. |
| **GPU Rendering (`wgpu`)** | `core/render-gpu` (**strict pure-leaf**, zero domain-kernel dependencies) | `renderer`, `gbuffer_pass`, `camera`, `oklab`, `mesh`, `render_settings` + 7 WGSL toon/shadow/outline shaders | Never add a second GPU renderer, and never pull domain kernels or physics/rigging into `render-gpu`. |
| **Voiceover, TTS & SFX Audio** | `core/audio` + `core/llm-runtime/src/tool/{film_audio,voicebox,sfx}.rs` | `voicebox_engine.py`, `sfx_engine.py`, `storyboard_mixer.py`, `-14 LUFS` mastering, RMS lip-sync | Never reintroduce legacy browser HTML `<audio>` / 2D stage audio workarounds for MP4 export. |
| **Scene Runtime (`DNA` + `Depsgraph`)** | `core/scene-core` (zero `llm-runtime`, `studio-host`, or `axum` dependencies) | `unified_scene`, `depsgraph`, `datablocks`, `construction/`, `compositor/`, `sequencer/`, `scene_registry`, `video_export` | Never duplicate core domain math or pull HTTP/LLM dependencies into `scene-core`. |
| **Agent / LLM Runtime** | `core/llm-runtime` | `session/`, `provider/`, `tool/`, `mcp/`, `bridge/`, `cred_store/`, `film/project_registry.rs`, `knowledge.rs`, `paths.rs` | Never bypass workspace isolation (`contains_path`, `resolve_isolated_path`). |
| **Studio Host & UI Authoring** | `core/studio-host` + `src-tauri/` + `apps/` (`viewport_tools/`, `StudioPreview`, `RigStudioPanel`, `UnifiedCharacterStudioPanel`, `Timeline`) | Axum HTTP server/guards (`studio/`, `http_guard`, `desktop/`), WebView2 host (`aetheria-engine` binary), interactive gizmo/brush viewport tools | Never implement geometry, rigging, motion/physics, or legacy 2D HTML/Chrome-CDP stage runtimes in UI. |

## 4. Production Data Flow

```text
User Instruction
       |
       v
Agent Runtime (core/llm-runtime)
       |  Declarative contracts: ConstructionIr, Forma-Pipe, Rig-Pipe, Motion IR, Material IR (*.gbnf)
       v
UnifiedScene Core (core/scene-core: DNA + Incremental Depsgraph + Shared Datablocks)
  ├── Construction & Geometry   : construction -> geometry (+ modifiers, stroke_fx) -> conditioning
  ├── Rigging & Shape Keys      : rigging (BoneDry + RigSystem + ShapeKeyBank)
  ├── Motion, Physics & Audio   : motion (JoltPhysics, XPBD) + core/audio (TTS, SFX, lip-sync)
  └── Material & Lookdev        : material (MaterialGraph + Surface Signals)
       |
       +---> render-gpu (wgpu pure-leaf) / render-cpu (BVH4 + OpenPBR oracle)
       |
       v
Compositor & Sequencer (compositor/, sequencer/) -> Native FFmpeg H.264/AAC Export & GLB
```

## 5. Coordinate System, Units & Determinism

- **Units:** Meters (`1.0` = `1.0 m`) everywhere.
- **Handedness:** Right-handed **Z-up** in `geometry::PolyMesh`, `ConstructionIr`, and `RigSkeleton`; right-handed **Y-up** in `render_gpu::MeshData`, glTF 2.0 `.glb`, `render-cpu`, `JoltPhysicsSystem`, and `XpbdSoftBody`. Exact conversions `(x, y, z)_Zup <-> (x, z, -y)_Yup` happen strictly at explicit bridge boundaries (`forma_bridge`, `rig_core_bridge`, `unified_scene`).
- **Incremental Determinism:** `SceneDepsgraph` tracks `geom_rev`, `uv_rev`, `rig_rev`, `mat_rev`, `style_rev`, `pose_rev`, and per-entity deterministic FNV-1a geometry hashes (`mesh_deterministic_hash`) paired with `DatablockStore` `Arc` caches.
- **Change Control:** Architectural changes must update this document and pass `core/studio-host/tests/{runtime_authority_and_character_benchmark_e2e,scene_core_depsgraph_and_boundaries_e2e}.rs`.

## 6. Canonical Domain Contracts

- [Acceptance Policy](ACCEPTANCE.md)
- [Forma & Geometry](FORMA.md)
- [Construction](CONSTRUCTION.md)
- [Rig & BoneDry](RIG.md)
- [Motion & Physics](MOTION.md)
- [Material Core](MATERIAL.md)
- [Aetheria Render](RENDER.md)
- [Studio & Audio/Export](STUDIO.md)
- [Runtime Authority](RUNTIME-AUTHORITY.md)
