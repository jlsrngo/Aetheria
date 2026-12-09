# Project Vision & Final Direction — Aetheria

This document summarizes Aetheria’s **single product focus**, the **9-stage 3D animation production pipeline**, and the **non-negotiable architectural rules** governing all future improvements.

---

## 1. Product Goal

**Aetheria** is an **AI-Native 3D Animation Production Engine & Studio** (Tauri v2 + Rust + React) focused on one clear end-to-end production loop:

> **Create 3D assets -> rig & animate them with physics -> synthesize & integrate voiceover/SFX audio -> render high-quality video output.**

Fundamental difference from traditional 3D tools:
- Traditional tools (e.g., Blender) are built for manual click-and-drag editing.
- **Aetheria** pairs an autonomous **Agent / LLM Runtime** with **6 deterministic, pure-CPU Core Engines + 1 pure GPU Renderer (`wgpu`) + Voicebox Audio + FFmpeg MP4/AAC export**, driven through compact, inspectable JSON/IR contracts (`ConstructionIr`, Forma-Pipe, Rig-Pipe, Universal Motion JSON, Material IR) that humans can also refine directly in Studio.

---

## 2. Core 9-Stage 3D Animation Production Pipeline

| # | Pipeline Stage | Authoritative Owner (Implement Improvements Here) |
|---|---|---|
| **1** | **Semantic Construction Planning** | `core/aetheria-engine/src/engine/construction/` (`ConstructionIr`, grammar, dependency planner) |
| **2** | **3D Modeling & Declarative Sculpting** | `core/forma-core`, `core/forma-lang`, `core/forma-print`, `core/forma-wasm` (**Sculta / Forma** + `enhanced/*` + Loverocks) |
| **3** | **Mesh Conditioning & UV Packing** | `core/hullyeah-core` (repair, remesh, quadrify, near-linear UV pack via `hullyeah_bridge.rs`) |
| **4** | **Material Graph & 3D Texture Baking** | `core/material-core`, `core/material-lang` (TextureCraft CPU port) + `engine/{style_pack,material_painter}.rs` |
| **5** | **Rigging, IK, Skinning & Quality Metrics** | `core/bonedry-{core,bind,solve,lint}` + `core/rig-core`, `core/rig-lang` (GVB, CoR, DQS/LBS, FABRIK IK, `skin_metrics`) |
| **6** | **Animation, Motion Evaluation & Physics / Cloth** | `core/motion-core`, `core/motion-lang` (Universal Motion IR, JoltPhysics rigid bodies/ragdolls/character, XPBD cloth/strands, secondary springs, particles) |
| **7** | **Spatial BVH & GPU / Offline Rendering** | `core/aetheria-render` (`wgpu` + WGSL: Anime Film #1, Stylized 3D, Semi-Realistic PBR) + `core/jolteon-{ir,bvh,cpu}` (BVH4 picking & OpenPBR CPU oracle) |
| **8** | **Voiceover, Lip-Sync, SFX & Timeline Authoring** | `core/voicebox/` + `tool/{film_audio,voicebox,sfx}.rs` + Studio UI (`apps/src/components/studio/{StudioPreview,RigStudioPanel,Timeline,RigMannequinModal}.tsx`) |
| **9** | **Native H.264 / AAC MP4 Export** | `core/aetheria-engine/src/engine/video_export.rs` (`UnifiedScene` RGBA pipe + Voicebox audio -> FFmpeg MP4/AAC) |

---

## 3. Hard Architecture Rules

1. **Zero Competing Engines — Fix at the Owner:**
   Whenever a capability gap, visual artifact, or performance bottleneck is found, **upgrade the owning engine crate** from the table above (or sync its upstream via `scripts/upstream-manager.mjs`). Never build a second geometry generator, local IK/skinning solver, parallel physics engine, duplicate material baker, or fallback character template.
2. **Six Core Engines + Pure Leaf GPU Renderer:**
   - Geometry (`Sculta/Forma`), Conditioning (`Hullyeah`), Rigging (`BoneDry` + `Rig Core`), Spatial/CPU Oracle (`Jolteon`), Motion/Physics (`Motion Core`), and Materials (`Material Core`) are pure-CPU, deterministic domain engines.
   - `core/aetheria-render` is a pure leaf `wgpu` GPU renderer with zero internal domain-kernel dependencies.
3. **Agent Runtime Specialization:**
   `core/aetheria-engine/src/{session,provider,bridge,cred_store,mcp,tool}` provides full agent reasoning, planning, transactions, snapshots, MCP, and the 9 core production/system tools (`read`, `write`, `edit`, `apply_patch`, `glob`, `grep`, `bash`, `codemode`, `lsp`) specialized for the 3D animation production workflow:
   `User Instruction -> Understanding -> Production Planning -> JSON / Animation IR -> 6-Engine Execution -> Evaluation -> Iteration -> Render / Export`.
4. **No Retired Legacy Paths:**
   Legacy 2D HTML5 / Three.js / `window.AM` film runtimes, Chrome/Edge CDP renderers, Remotion wrappers, Office/document sidecars (`aetheria-docs`), and hardcoded character fallback generators are permanently retired and must not be reintroduced.
5. **Workspace Isolation:**
   Engine and Studio remain strictly isolated from user workspaces via `contains_path` and `resolve_isolated_path`.

---

## 4. Development Focus Going Forward

With legacy cleanup complete, all ongoing work focuses directly on raising production quality inside the authoritative owners:
1. **Geometry & Sculpt Fidelity (`forma-core/src/enhanced/*` + `hullyeah-core`):** Higher-craft organic/anatomical/garment/hard-surface modeling ops and clean UV/retopology conditioning.
2. **Rigging & Deformation Quality (`bonedry-*` + `rig-core`):** Using `bonedry-bind::skin_metrics` to continuously benchmark and improve joint volume preservation, twist handling, and facial rigs.
3. **Motion & Physics Realism (`motion-core`):** Richer multi-track animation blending, ground contact, secondary cloth/hair dynamics, and camera choreography.
4. **Lookdev & Rendering (`material-core` + `aetheria-render`):** Genshin-grade Smooth Anime Film shading, clean NPR outlines, PBR/MToon parity, and fast GPU frame output.
5. **Audio & Export (`voicebox` + `video_export.rs`):** Expressive voiceovers, tight lip-sync/SFX timing, and smooth native MP4 export.
