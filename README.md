# Aetheria Nexus

Local-first Windows desktop AI 3D animation production studio built with **GPUI (`ui/`)**, **Rust**, and the unified 11-unit `core/` engine architecture.

## Canonical Architecture (Mandatory)

- **System contract:** [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)
- **Domain contracts:** [`docs/GEOMETRY.md`](docs/GEOMETRY.md), [`docs/CONSTRUCTION.md`](docs/CONSTRUCTION.md), [`docs/RIG.md`](docs/RIG.md), [`docs/MOTION.md`](docs/MOTION.md), [`docs/MATERIAL.md`](docs/MATERIAL.md), [`docs/RENDER.md`](docs/RENDER.md), [`docs/STUDIO.md`](docs/STUDIO.md)
- **Project vision & 9-stage pipeline:** [`docs/PROJECT-VISION.md`](docs/PROJECT-VISION.md)
- **LLM & Agent workflow contract:** [`docs/HOW-LLM.md`](docs/HOW-LLM.md)
- **Agent rules:** [`AGENTS.md`](AGENTS.md)
- **Docs index:** [`docs/README.md`](docs/README.md)

## Architecture & Core Modules

- **`core/geometry/`** — Polyhedral geometry kernel, non-destructive `modifiers/`, 2D-in-3D `stroke_fx/`, Forma-Pipe `lang/`, and 3D print DFM `print/`.
- **`core/conditioning/`, `core/rigging/`, `core/motion/`, `core/material/`, `core/render-cpu/`** — Pure-CPU domain kernels (mesh repair/remesh/UVs, Rig+Bind/Solve/Lint+ShapeKeys, JoltPhysics+XPBD motion, Material IR+3D baker, SAH BVH4+OpenPBR CPU oracle).
- **`core/render-gpu/`** — Pure zero-dependency `wgpu` GPU leaf renderer (7 Rust modules + 7 WGSL shaders).
- **`core/scene-core/`** — Authoritative 3D runtime (`UnifiedScene`, `SceneDepsgraph`, `DatablockStore`, `construction/`, `compositor/`, `sequencer/`, `video_export.rs`).
- **`core/llm-runtime/` & `core/audio/`** — Agent turn runtime (`session/`, `provider/`, `tool/`, `mcp/`, `film/project_registry.rs`) and Voicebox TTS/SFX/lip-sync audio engine.
- **`core/studio-host/`** — Axum HTTP server & Studio bridge (`studio/`, `desktop/`, `http_guard`).
- **`ui/`** — Native Rust GPUI + `gpui-component` desktop workstation (`panels/studio/`, `panels/chat/`, `panels/settings/`, `shell/`).
- **`core/studio-host/`** — Axum HTTP server, Studio routes, origin/auth guards, and `aetheria-engine` daemon binary.

## Quick Start

```bash
npm install
npm run build:engine   # Debug Rust engine build
npm run dev            # Native GPUI desktop workstation (with embedded engine)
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
