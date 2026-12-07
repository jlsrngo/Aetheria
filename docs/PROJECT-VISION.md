# Project Vision & Final Direction — AetheriaNexus

This document summarizes the **final product goal**, the **9-stage 3D animation studio pipeline**, **hard architecture rules**, and **module cleanup & roadmap status** in AetheriaNexus.

---

## 1. Final Product Goal

**AetheriaNexus** is an **LLM-native 3D Animation Film Editor & Production Studio** — a unified desktop application (Tauri v2 + Rust + React) where humans and LLM agents build animated films from concept/script to ready-to-publish MP4 video.

Fundamental difference from Blender:
- **Blender** is designed for *human operators* (interactive click/drag workflows, thousands of menus/modifiers).
- **AetheriaNexus** is designed **LLM-native & declaratively**: the entire production pipeline from 3D modeling to final film export can be driven deterministically by LLMs through compact text/JSON contracts, while remaining inspectable and editable by humans in the studio UI.

---

## 2. Core 9-Stage 3D Animation Studio Pipeline

The entire AetheriaNexus architecture is dedicated to the following **9 core stages of 3D animated film production**:

| # | Pipeline Stage | Authoritative Crate / Core Modules |
|---|---|---|
| **1** | **Modeling** | `core/forma-core`, `core/forma-lang` |
| **2** | **Sculpting (Declarative / Field-Based)** | `core/forma-core` |
| **3** | **UV & Shading / Material** | `core/forma-core` (`uv`, `surface_signals`), `core/material-core`, `core/material-lang`, `core/aetheria-render` (NPR/MToon/PBR GPU shading) |
| **4** | **Rigging** | `core/rig-core`, `core/rig-lang` (arbitrary DAG, constraints, IK, DQS/LBS skinning), `core/aetheria-render` (`rig_core_bridge`, `gltf_skinning`, `rigged_glb` runtime/interchange) |
| **5** | **Animation & Physics** | `core/motion-core`, `core/motion-lang` (motion IR/kernel, physics, XPBD soft-body/cloth, constraints), `core/aetheria-render` (runtime playback & GPU bridges) |
| **6** | **Camera & GPU Rendering** | `core/aetheria-render` (`renderer`, `gbuffer_pass`, `camera`, `scene`, `stage` — `wgpu` + WGSL) |
| **7** | **Compositing** | `core/aetheria-render` / `core/aetheria-engine` (post-process, color grading, bloom, DOF, overlay) |
| **8** | **Video Sequence Editor (Timeline) + Audio** | `apps/` (`Timeline`, `StudioPreview`, `RigStudioPanel`, `SceneAudioSync`), `core/aetheria-engine` (`film_timeline_ops`, `subtitles`, `sfx`, `voicebox`), `core/voicebox` |
| **9** | **MP4 Export via FFmpeg** | `core/aetheria-engine` (`ffmpeg_pipeline`, `media_stream`, `render_cache`) |

---

## 3. Hard Architecture Rules

1. **Single Geometry Kernel (`core/forma-core`).**
   No alternative geometry engines, parallel modeling systems, or separate mesh generators in other crates may replace Forma. Full ownership details are defined in [`docs/FORMA.md`](FORMA.md) and [`docs/ARCHITECTURE.md`](ARCHITECTURE.md).
2. **4 Pure-CPU Domain Kernels + 1 GPU Renderer.**
   Geometry (`forma-core`/`forma-lang`), Rigging (`rig-core`/`rig-lang`), Motion & Physics (`motion-core`/`motion-lang`), and Material & Texture Synthesis (`material-core`/`material-lang`) remain deterministic, pure-CPU, WASM-safe domain kernels governed by [`docs/ARCHITECTURE.md`](ARCHITECTURE.md).
3. **LLM Contracts & Grammars Stay Intact.**
   LLM ↔ kernel communication (**Forma-Pipe**, **Rig-Pipe**, **Motion IR**, **Material-Pipe**, and `grammar/*.gbnf`) and transactional execution remain intact; capability upgrades strengthen internal kernel algorithms while preserving backward-compatible contracts.
4. **No Additional LLMs.**
   Asset and film quality are raised through deterministic engine algorithms, not by adding extra AI model chains.
5. **Render on GPU, Encode via FFmpeg.**
   `core/aetheria-render` is the sole GPU renderer (`wgpu` + WGSL); FFmpeg is used only at the final stage to mux rendered RGBA frames and audio into MP4 video.

---

## 4. Repository Cleanliness Map (Retained vs Retired)

### Retained & Excluded from Deletion
- **Forma companion crates (#5):** `core/forma-print`, `core/forma-wasm`, `core/forma-patches` — retained as part of the Forma kernel package.
- **Future supporting tools (#6 — `[PLANNED FOR EXPANSION]`):**
  - **Social publishing (`social_publisher.rs` + `scheduler.rs`):** kept optional behind `#[cfg(feature = "social")]` in `core/aetheria-engine/Cargo.toml` (skipped in default builds; re-enable with `--features social`).
  - **Other tools:** `ai_benchmark.rs`, `tool/codemode.rs`, `tool/lsp.rs`, `tool/visual_search.rs`, `tool/fetch_web_image.rs` — retained for future development.

### Retired & Removed (Outside the 9-Stage Pipeline)
1. **Group #1 — HTML5/Keynote/Collage/Story Motion Graphics Linters (removed):** `collage_lint.rs`, `generic_kit_lint.rs`, `keynote_lint.rs`, `story_camera_lint.rs`, `story_checks.rs`, `story_dialect.rs`, `story_lint.rs`, `story_characterization_tests.rs`. *(Note: `core/aetheria-motion` holds the `UniversalMotionDoc` schema for Stages 5/8 and is kept; legacy `HtmlFilmStage`/`html_renderer` UI remains frozen as compatibility until the Stage 8 3D Video Sequence Editor fully supersedes it.)*
2. **Group #2 — Python Video Reference Clone (`ref_extractor`, removed):** `core/ref_extractor/`, `tool/ref_extractor.rs`, `tool/ref_probe.rs`, `tool/ref_filmstrip.rs`, `studio/reference_compare.rs`, `studio/video_reference.rs`, `aetheria-render/src/marker_solver.rs`.
3. **Group #3 — 2D / 2.5D Sprite & Spine Pipeline (removed):** `sprite_actor.rs`, `sprite_clip.rs`, `spine_importer.rs`, `warp25d.rs`, `raster_vectorize*.rs`, `sheet_split.rs`, `turnaround_bake.rs`. *(Note: `skin25d.rs` is kept because it holds 3D DQS `BoneInfluence`/`DualQuat` types used in 3D rigging.)*
4. **Group #4 — Parallel 3D Geometry Generators in `aetheria-engine` (removed):** `artist_3d.rs`, `artist_3d_knowledge.rs`, `character_sculpt.rs`, `construction_ir.rs`, `image_contour.rs`, `image_to_3d_workflow.rs`, `visual_understanding.rs`, `tool/image_to_3d.rs`, `tool/mesh_process.rs`. *(Note: older internal preset generators in `aetheria-render` remain frozen for legacy regression until all scenes use full `forma-core` assets.)*

---

## 5. Execution Sequence

1. **Stage 0 — Repository Cleanup (Completed):** Legacy groups #1–#4 removed in tested batches to focus the workspace on the 9-stage pipeline.
2. **Phase 1 — Domain Kernel Hardening (`forma-core`, `rig-core`, `motion-core`, `material-core`):** Pure-CPU geometry modeling/BVH/signals, arbitrary compositional rigging & DQS/LBS, deterministic motion/XPBD physics, and 3D geometry-aware material synthesis & baking.
3. **Phase 2 — Lookdev & GPU Runtime Integration (`core/aetheria-render`):** Multi-style lookdev (Smooth Anime Film priority #1, Stylized 3D, Semi-Realistic PBR-lite), glTF/VRM & PBR channel parity, and GPU character runtime.
4. **Phase 3 — Studio Film Editor, Compositing, Audio & MP4 Export (`apps/` + `core/aetheria-engine`):** Interactive Studio authoring workflows, timeline/compositing/audio sync, and deterministic MP4 export.
