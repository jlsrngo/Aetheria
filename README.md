# Aetheria Nexus

Local-first Windows desktop AI animation film studio built with **Tauri v2**, **Rust**, **React 19**, and the **Forma** parametric/organic 3D geometry kernel (`core/forma-core`, `core/forma-lang`).

## Canonical Architecture (Mandatory)

- **System contract:** [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)
- **Domain contracts:** [`docs/FORMA.md`](docs/FORMA.md), [`docs/CONSTRUCTION.md`](docs/CONSTRUCTION.md), [`docs/RIG.md`](docs/RIG.md), [`docs/MOTION.md`](docs/MOTION.md), [`docs/MATERIAL.md`](docs/MATERIAL.md), [`docs/RENDER.md`](docs/RENDER.md), [`docs/STUDIO.md`](docs/STUDIO.md)
- **Project vision & 9-stage pipeline:** [`docs/PROJECT-VISION.md`](docs/PROJECT-VISION.md)
- **Agent rules:** [`AGENTS.md`](AGENTS.md)
- **Docs index:** [`docs/README.md`](docs/README.md)

## Architecture & Core Modules

- **`core/aetheria-render/`** — Pure zero-dependency `wgpu` GPU leaf renderer (7 Rust modules + 7 WGSL shaders).
- **`core/aetheria-engine/src/engine/`** — Core 3D Engine Orchestrator (`UnifiedScene`, `bridges/`, `construction/`, `style_pack`, `compositional_kernel`, `material_painter`, `motion_orchestrator`, `physics_bridge`).
- **`core/aetheria-engine/src/film/`** — Isolated 2D / HTML5 Canvas / SVG Motion Film & FFmpeg pipeline (`project_registry.rs`, `motion.rs`, `film_inspector.rs`, `motion_linter.rs`, `film_static_server.rs`, `preview_capture.rs`, `html_renderer.rs`, `ffmpeg_pipeline.rs`).
- **`core/aetheria-engine/src/studio/`** — Thin UI ↔ Engine HTTP/IPC bridge (`unified_scene_bridge.rs`, `assets.rs`, `media_stream.rs`, `gpu.rs`, `presets.rs`, `types.rs`).
- **`core/aetheria-engine/src/session/agent_turn/`** — Multi-agent orchestration:
  - `runner.rs`, `subagent_store.rs`: Coordinates `audio-director`, `motion-designer`, and `qa-verifier`.
  - `command_resolvers.rs`: Resolves `/audio:*` voice presets, `@file` mentions, and reference video blueprints.
- **`apps/src/`** — React + Vite + Tailwind UI:
  - `components/studio/`: Canvas stage (`StudioPreview`, `HtmlMotionPlayer`, `StudioProjectSelector`), timeline, and audio sync.
  - `components/workstation/`, `hooks/`, `lib/`: Chat workstation, TanStack Query / `apiFetch` engine client, and workspace stores.
- **`src-tauri/`** — Tauri v2 desktop shell, window management, and native IPC commands.

## Quick Start

```bash
npm install
npm run build:engine   # Debug Rust engine build
npm run tauri:dev      # Desktop shell + Vite HMR
```

## Verification

```bash
npm run typecheck
npm run build
cd apps && npx vitest run
cargo test --workspace
npm run test:e2e
```

## License

[GPL-3.0-or-later](LICENSE)
