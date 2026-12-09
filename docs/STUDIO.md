# Aetheria Studio — Authoring Environment, Agent Runtime & Audio/Export Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Aetheria Studio (`apps/` + `core/studio-host` + `core/llm-runtime` + `core/audio`)

## 1. Purpose

Aetheria Studio is the user-facing desktop production environment (Tauri v2 + React + Rust HTTP/IPC bridge) where humans and the **Aetheria Agent Runtime** collaborate to build 3D assets, rig and animate scenes, produce synchronized voiceovers & SFX, inspect 3D previews, and export final H.264/AAC MP4 videos.

## 2. Stable Responsibilities

Studio & Application Shell own:
- **Workstation & 3D Viewport UI (`apps/src/`):** Chat + Agent turn streaming, `StudioPreview` (directly mounting native 3D `RigStudioPanel` / `UnifiedCharacterStudioPanel` with gizmo & viewport brush tools), `Timeline` (tracks, Graph Editor, Dope Sheet, NLA, Drivers), `RigMannequinModal`, `StudioMarkupOverlay`, `StudioProjectSelector`, and `CanvasView` (for script/storyboard/JSON inspection).
- **Thin Studio HTTP Bridge (`core/studio-host/src/studio/`):** 7 flat files (`mod.rs`, `unified_scene_bridge.rs`, `assets.rs`, `media_stream.rs`, `gpu.rs`, `presets.rs`, `types.rs`) forwarding UI actions to `UnifiedScene` and workspace files strictly inside the active project sandbox.
- **Isolated Project Registry (`core/llm-runtime/src/film/project_registry.rs`):** Per-project subfolders `<workspace>/projects/<slug>/` (`scene.json`, `audio/`, `output/`, `.aetheria/`).
- **Audio & SFX Production (`core/audio/` + `core/llm-runtime/src/tool/{film_audio,voicebox,sfx}.rs`):** Kokoro/Edge/VoxCPM TTS (`-14 LUFS`), `.words.json` word timestamps, RMS lip-sync levels, procedural SFX/BGM, and synchronized AAC muxing in `render_video`.
- **AI Agent / LLM Production Runtime (`core/llm-runtime/src/{session,provider,bridge,cred_store,mcp,tool}/`):** Multi-turn reasoning, planning (`plan.rs`, `plan_executor.rs`), turn transactions & snapshots (`transaction.rs`, `snapshot.rs`), MCP integration (`mcp/`), and core production/system tools (`read`, `write`, `edit`, `apply_patch`, `glob`, `grep`, `bash`, `codemode`, `lsp`) alongside 3D production tools (`rig_studio`, `universal_motion`, `film_audio`, `voicebox_speak`, `generate_smart_sfx`, `generate_image`, `render_video`, `get_project_context`).

## 3. Explicit Non-Responsibilities

Studio (`apps/` & `core/studio-host/src/studio/`) must NEVER own:
- a parallel geometry kernel, mesh generator, or character template generator;
- a local rigging, IK, or skinning solver;
- a duplicate animation/motion runtime or browser physics/cloth solver;
- a legacy 2D HTML5 / Three.js / `window.AM` / Chrome-CDP video renderer (permanently retired);
- a document/Office/spreadsheet sidecar (`aetheria-docs`, permanently retired).

## 4. Where to Implement Studio, Agent & Audio Improvements (Never Build a Tandingan)

| Improvement / Fix Needed | Exact Place to Implement | Forbidden Alternative |
|---|---|---|
| 3D viewport controls, timeline UX, markup pins, or chat/tool display | `apps/src/components/{studio,workstation}/` + thin endpoints in `core/studio-host/src/studio/` | Never embed geometry, physics, or animation-engine math in React/TS. |
| Agent reasoning, planning, context retrieval, tool schemas, or verification gates | `core/llm-runtime/src/session/agent_turn/` + `core/llm-runtime/src/tool/` (governed by [HOW-LLM.md](HOW-LLM.md)) | Never add a second LLM pipeline or bypass JSON/IR validation with hardcoded fallbacks. |
| Voiceover emotion, lip-sync RMS, SFX synthesis, or loudness mastering | `core/audio/` + `core/llm-runtime/src/tool/{film_audio,voicebox,sfx}.rs` | Never build ad-hoc browser `<audio>` hacks for final video output. |
| MP4 encoding, bitrate, resolution, sequencer/compositor, or audio-track muxing | `core/scene-core/src/video_export.rs` + `core/llm-runtime/src/tool/render.rs` | Never reintroduce Chrome/Edge CDP or Remotion. |
| Underlying 3D visual, geometry, rig, motion, or material quality | Implement directly in the owning Core Engine (`GEOMETRY.md`, `RIG.md`, `MOTION.md`, `MATERIAL.md`, `RENDER.md`) | Never patch around engine flaws in Studio UI. |

## 5. Implementation Reference (Current `main`)

- **Frontend (`apps/`):** React 19 + TypeScript + Vite + Tailwind v4 + Tauri v2 (`apps/src/components/studio/StudioPreview.tsx`, `RigStudioPanel.tsx`, `UnifiedCharacterStudioPanel.tsx`, `Timeline.tsx`, `RigMannequinModal.tsx`).
- **Studio HTTP Bridge:** `core/studio-host/src/studio/{mod,unified_scene_bridge,assets,media_stream,gpu,presets,types}.rs`.
- **Voicebox Audio:** `core/audio/` + `core/llm-runtime/src/tool/{film_audio,voicebox,sfx}.rs`.
- **Verification:** `npm run typecheck`, `npx vitest run --dir apps`, `npm run build`, and Rust E2E tests in `core/scene-core/tests/` and `core/studio-host/tests/`.

## 6. Governing Rule

**Studio owns the authoring and production experience; the Core Engines and `render-gpu` own all 3D domain computation.**
