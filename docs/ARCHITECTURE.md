# Aetheria — Architecture Contract

**Document type:** Stable architecture contract  
**Status:** Foundational (aligned with current `main`)  
**Change policy:** Changes to ownership boundaries require an explicit architecture decision.

## 1. Purpose

Aetheria is an **AI-native 3D animation-production engine** built around two tightly integrated pillars:

1. **Agent / LLM Production Runtime** (`core/aetheria-engine/src/{session,provider,bridge,cred_store,mcp,tool}`): understands user instructions, plans production, generates/edits JSON & Animation IR, invokes production tools, evaluates rendered previews, and iterates.
2. **Single-Authority 6-Engine 3D Production Pipeline** (`UnifiedScene` + 6 Core Engines + `aetheria-render` + `core/voicebox` + native FFmpeg MP4/AAC export).

## 2. Foundational Principles

1. **Single authority:** Every domain has exactly one authoritative engine/crate responsible for its core data and algorithms.
2. **No competing engines or silent fallbacks:** Never create an alternative geometry generator, second rig/IK/skinning solver, parallel physics/motion runtime, duplicate material baker, or hardcoded character fallback anywhere in the repo.
3. **Fix at the owner:** Whenever visual quality, topology, rigging, physics, shading, audio, or render speed needs improvement, **implement the fix or feature directly in the owning core engine** (or sync/patch its upstream crate via `scripts/upstream-manager.mjs`), never as a workaround wrapper outside the owner.
4. **Intent is not execution:** The Agent/LLM and Studio express intent and JSON/IR contracts (`ConstructionIr`, Forma-Pipe, Rig-Pipe, Universal Motion JSON, Material IR); domain kernels validate and execute them deterministically.
5. **Explicit contracts & layered isolation:** Semantic planning, CPU domain computation, GPU rendering, audio synthesis, and Studio UI stay strictly separated.
6. **Workspace isolation:** The engine and IDE stay strictly isolated from user workspaces via `contains_path` and `resolve_isolated_path`.

## 3. Canonical Subsystem Ownership & Where to Implement Improvements

| Domain | Authoritative Owner (Implement Updates Here) | Upstream / Sync Path | Strictly Forbidden Elsewhere |
|---|---|---|---|
| **Semantic Construction Planning** | `core/aetheria-engine/src/engine/construction/{ir,grammar,planner,mod}.rs` | Native Aetheria | Never build mesh vertices/Booleans/lofting here — emit `FormaSession` operations only. |
| **Geometry & Surfaces** | `core/forma-core`, `core/forma-lang`, `core/forma-print`, `core/forma-wasm` (Sculta + Enhanced overlays in `forma-core/src/enhanced/*`) | `wrong-nebula/forma` (`scripts/forma-sync.mjs`, `core/forma-patches/`) | Never build parallel mesh/character/prop generators in `aetheria-engine`, `aetheria-render`, or `apps/`. |
| **Mesh Conditioning & UV Packing** | `core/hullyeah-core` (bridged via `engine/bridges/hullyeah_bridge.rs`) | `wrong-nebula/hullyeah` (`scripts/upstream-manager.mjs`) | Never write hand-rolled mesh repair, remeshing, or UV packers outside `hullyeah-core`. |
| **Rigging, IK, Skinning & Quality Metrics** | `core/bonedry-{core,bind,solve,lint}` + `core/rig-core` + `core/rig-lang` (`grammar/aetheria_rig.gbnf`; bridged via `engine/bridges/rig_core_bridge.rs`) | `wrong-nebula/bonedry` (`scripts/upstream-manager.mjs`) | Never add local IK solvers, auto-weighters, or LBS/DQS math in `aetheria-render`, `motion-core`, or `apps/`. |
| **Motion, Kinematics & Physics / Cloth** | `core/motion-core` + `core/motion-lang` (`grammar/aetheria_motion.gbnf`, pure-Rust `jolt_physics.rs`, `xpbd_softbody.rs`, `secondary_physics.rs`) | Native Aetheria + JoltPhysics (`33df8bc`) | Never compute physics, springs, cloth, or procedural 3D locomotion in `aetheria-render` or browser JS. |
| **Materials, Smart Masks & Texture Baking** | `core/material-core` + `core/material-lang` (`grammar/aetheria_material.gbnf`) + `engine/{style_pack,material_painter}.rs` | TextureCraft CPU port (`13aef20`) | Never add duplicate texture bakers or object-noun material hacks in `aetheria-render`. |
| **Spatial BVH & Offline CPU Oracle** | `core/jolteon-{ir,bvh,cpu}` (bridged via `engine/bridges/jolteon_bridge.rs`) | `wrong-nebula/jolteon` (`scripts/upstream-manager.mjs`) | Never write brute-force raycast loops or a second CPU raytracer in `aetheria-engine` or `apps/`. |
| **GPU Rendering (`wgpu`)** | `core/aetheria-render` (pure leaf GPU crate: 7 `.rs` modules + 7 `.wgsl` shaders, zero domain-kernel dependencies) | Native Aetheria | Never add a second GPU renderer, and never pull domain kernels or physics/rigging into `aetheria-render`. |
| **Voiceover, TTS & SFX Audio** | `core/voicebox/` + `core/aetheria-engine/src/tool/{film_audio,voicebox,sfx}.rs` | Native Aetheria | Never reintroduce legacy browser HTML `<audio>` / 2D stage audio workarounds for MP4 export. |
| **Agent Runtime, Scene Orchestration & Export** | `core/aetheria-engine/src/{session,provider,bridge,cred_store,mcp,tool}` + `engine/{unified_scene,compositional_kernel,video_export}.rs` | Native Aetheria | Never duplicate core domain math inside `aetheria-engine`; orchestrate via bridges and native FFmpeg RGBA+AAC muxing. |
| **Studio UI & Authoring Shell** | `apps/` (`StudioPreview`, `RigStudioPanel`, `UnifiedCharacterStudioPanel`, `Timeline`, `RigMannequinModal`) + thin HTTP bridge `core/aetheria-engine/src/studio/` | Native Aetheria | Never implement geometry, rigging, motion/physics, or legacy 2D HTML/Chrome-CDP stage runtimes in UI. |

## 4. Production Data Flow

```text
User Instruction
       |
       v
Agent Runtime (session / agent_turn / planning / JSON & IR tools)
       |
       v
Construction IR & Planner (engine/construction)
       |
       v
Sculta / Forma (forma-core + forma-lang)      [Geometry Authority]
       |
       v
Hullyeah (hullyeah-core)                      [Mesh Conditioning & UV Pack]
       |
       v
BoneDry / Rig Core (bonedry-* + rig-*)        [Skeleton, IK, GVB, DQS/LBS]
       |
       v
Motion Core (motion-core + motion-lang)       [Animation, JoltPhysics, XPBD]
       |
       v
Material Core (material-core + material-lang) [Material Graph & 3D Map Baking]
       |
       v
UnifiedScene (engine/unified_scene.rs)        [Single 3D Scene State Owner]
       |
       +---> Aetheria Render (wgpu) / Jolteon CPU (jolteon-cpu)
       +---> Voicebox Audio (TTS / SFX / BGM)
       |
       v
Native Video Export (engine/video_export.rs -> FFmpeg H.264/AAC MP4) & Studio UI
```

## 5. Implemented Cross-Kernel Contracts

- **Transactional Forma geometry:** `core/forma-lang/src/session.rs` (`FormaSession`) wrapped by `core/aetheria-engine/src/engine/bridges/forma_bridge.rs` (`FormaSceneSession`).
- **Unified 3D Scene Runtime:** `core/aetheria-engine/src/engine/unified_scene.rs` (`UnifiedScene`, `SceneEntity`, `EvaluatedSceneFrame`) + `engine/compositional_kernel.rs` + `engine/style_pack.rs` + `engine/video_export.rs`, exposed via `studio/unified_scene_bridge.rs` (`/api/studio/unified/{build,evaluate,mesh,render,pick,edit,export}`).
- **Pure leaf GPU renderer:** `core/aetheria-render` holds **zero** internal domain-kernel dependencies (`forma-*`, `hullyeah-core`, `rig-*`, `motion-core`, `material-core`, `jolteon-*`, `gltf`). It consists solely of 7 `.rs` modules (`camera`, `gbuffer_pass`, `lib`, `mesh`, `oklab`, `render_settings`, `renderer`) and 7 `.wgsl` shaders.
- **Coordinate System, Units & Determinism:**
  - **Units:** Meters (`1.0` = `1.0 m`) everywhere.
  - **Handedness:** Right-handed **Z-up** in `forma-core::PolyMesh`, `ConstructionIr`, and `RigSkeleton`; right-handed **Y-up** in `aetheria-render::MeshData`, glTF 2.0 `.glb`, `Jolteon`, `JoltPhysicsSystem`, and `XpbdSoftBody`. Exact conversions `(x, y, z)_Zup <-> (x, z, -y)_Yup` happen strictly at explicit bridge boundaries (`forma_bridge`, `rig_core_bridge`, `unified_scene`).
  - **Transforms & Time:** Column-major `glam::Mat4` (TRS), 3×3 cofactor normal matrix in WGSL, continuous seconds (`f32`), fixed physics step (`dt = 1/60 s`), non-mutating pose evaluation (`RigSystem::evaluate(&self)`).

## 6. Change Control & Governing Rule

An architectural change modifies subsystem ownership, dependency direction, or cross-subsystem contracts and requires updating this document, affected domain docs, and E2E guard tests (`core/aetheria-engine/tests/runtime_authority_and_character_benchmark_e2e.rs`).

When source code and documentation disagree, record the discrepancy from code evidence and resolve it explicitly rather than silently creating a parallel path.

## 7. Canonical Domain Contracts

- [Forma & Geometry](FORMA.md)
- [Construction](CONSTRUCTION.md)
- [Rig & BoneDry](RIG.md)
- [Motion & Physics](MOTION.md)
- [Material Core](MATERIAL.md)
- [Aetheria Render](RENDER.md)
- [Studio & Audio/Export](STUDIO.md)
- [Runtime Authority](RUNTIME-AUTHORITY.md)
