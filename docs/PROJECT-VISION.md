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
| **1** | **Semantic Construction Planning** | `core/scene-core/src/construction/` (`ConstructionIr`, grammar, dependency planner) |
| **2** | **3D Modeling, Modifiers & Stroke FX** | `core/geometry` (`src/core/`, `src/core/enhanced/*`, `src/modifiers/`, `src/stroke_fx/`, `src/lang/`, `src/print/`) + `core/geometry/wasm` |
| **3** | **Mesh Conditioning & UV Packing** | `core/conditioning` (repair, remesh, quadrify, near-linear UV pack via `hullyeah_bridge.rs`) |
| **4** | **Material Graph & 3D Texture Baking** | `core/material` (Material IR, evaluator, 3D baker) + `core/scene-core/src/{style_pack,material_painter}.rs` |
| **5** | **Rigging, IK, Skinning & Shape Keys** | `core/rigging` (BoneDry GVB/CoR/DQS/LBS, FABRIK IK, hygiene lint, `ShapeKeyBank` pose drivers & lip-sync) |
| **6** | **Animation, Motion Evaluation & Physics / Cloth** | `core/motion` (Universal Motion IR, JoltPhysics rigid bodies/ragdolls/character, XPBD cloth/strands, secondary springs, particles) |
| **7** | **Spatial BVH & GPU / Offline Rendering** | `core/render-gpu` (`wgpu` + WGSL: Anime Film #1, Stylized 3D, Semi-Realistic PBR) + `core/render-cpu` (BVH4 picking & OpenPBR CPU oracle) |
| **8** | **Voiceover, Lip-Sync, SFX & Timeline Authoring** | `core/audio/` + `core/llm-runtime/src/tool/{film_audio,voicebox,sfx}.rs` + Studio UI (`apps/src/components/studio/{StudioPreview,RigStudioPanel,UnifiedCharacterStudioPanel,Timeline,RigMannequinModal}.tsx`) |
| **9** | **Compositor, Sequencer & Native H.264/AAC MP4 Export** | `core/scene-core/src/{compositor,sequencer,video_export}.rs` (`UnifiedScene` RGBA pipe + `core/audio` -> FFmpeg MP4/AAC) |

---

## 3. Hard Architecture Rules

1. **Zero Competing Engines — Fix at the Owner:**
   Whenever a capability gap, visual artifact, or performance bottleneck is found, **upgrade the owning crate** from the table above (following [ACCEPTANCE.md](ACCEPTANCE.md)). Never build a second geometry generator, local IK/skinning solver, parallel physics engine, duplicate material baker, or fallback character template.
2. **Six Core Engines + Pure Leaf GPU Renderer:**
   - Geometry (`core/geometry`), Conditioning (`core/conditioning`), Rigging (`core/rigging`), Spatial/CPU Oracle (`core/render-cpu`), Motion/Physics (`core/motion`), and Materials (`core/material`) are pure-CPU, deterministic domain engines.
   - `core/render-gpu` is a pure leaf `wgpu` GPU renderer with zero internal domain-kernel dependencies.
3. **Agent Runtime Specialization:**
   `core/llm-runtime/src/{session,provider,bridge,cred_store,mcp,tool}` provides full agent reasoning, planning, transactions, snapshots, MCP, and production tools specialized for the 3D animation workflow:
   `User Instruction -> Understanding -> Production Planning -> JSON / Animation IR -> 6-Engine Execution -> Evaluation -> Iteration -> Render / Export`.
4. **No Retired Legacy Paths:**
   Legacy 2D HTML5 / Three.js / `window.AM` film runtimes, Chrome/Edge CDP renderers, Remotion wrappers, Office/document sidecars (`aetheria-docs`), and hardcoded character fallback generators are permanently retired and must not be reintroduced.
5. **Workspace Isolation:**
   Engine and Studio remain strictly isolated from user workspaces via `contains_path` and `resolve_isolated_path`.

---

## 4. Development Focus Going Forward

With consolidation into the 11-unit `core/` workspace complete, ongoing work focuses directly on raising production quality inside the authoritative owners:
1. **Geometry & Sculpt Fidelity (`core/geometry` + `core/conditioning`):** Higher-craft organic/anatomical/garment/hard-surface modeling ops, non-destructive modifiers, anime stroke FX, and clean UV/retopology conditioning.
2. **Rigging & Deformation Quality (`core/rigging`):** Using `bonedry_bind::skin_metrics` to continuously benchmark and improve joint volume preservation, twist handling, pose-driven correctives, and facial lip-sync rigs.
3. **Motion & Physics Realism (`core/motion`):** Richer multi-track animation blending, ground contact, secondary cloth/hair dynamics, and camera choreography.
4. **Lookdev & Rendering (`core/material` + `core/render-gpu` + `core/scene-core/src/{compositor,sequencer}`):** Genshin-grade Smooth Anime Film shading, clean NPR outlines, PBR/MToon parity, and multi-shot compositor output.
5. **Audio & Export (`core/audio` + `core/scene-core/src/video_export.rs`):** Expressive voiceovers, tight lip-sync/SFX timing, and smooth native MP4 export.
