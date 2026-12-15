# Aetheria Documentation

This folder contains the canonical architecture contracts and live runtime references for **Aetheria** (AI-Native 3D Animation Production Engine: Rust + Tauri v2 + React).

## Canonical Architecture Contracts (Read First)

1. [ARCHITECTURE.md](ARCHITECTURE.md) — system-wide ownership boundaries, 11-unit `core/` topology, exact **"Where to Implement Improvements"** routing table, and the mandatory **module / concern-group / crate creation checklist** (§3) every new file must follow.
2. [GEOMETRY.md](GEOMETRY.md) — Geometry Kernel contract (`core/geometry` + `core/conditioning` + `core/render-cpu` spatial BVH).
3. [CONSTRUCTION.md](CONSTRUCTION.md) — Semantic Construction contract (`core/scene-core/src/construction/`: `ConstructionIr`, grammar, dependency planner).
4. [RIG.md](RIG.md) — Rigging, IK, Skinning, and Shape-Key contract (`core/rigging`: Rig Core + Bind/Solve/Lint + Rig Lang + ShapeKeyBank).
5. [MOTION.md](MOTION.md) — Motion, Simulation, and Physics contract (`core/motion`: Motion IR + JoltPhysics + XPBD).
6. [MATERIAL.md](MATERIAL.md) — Material Graph & Texture Baking contract (`core/material`: Material IR + 3D surface-signal baker).
7. [RENDER.md](RENDER.md) — GPU Rendering & Lookdev execution contract (`core/render-gpu` `wgpu` + `core/render-cpu` offline oracle).
8. [STUDIO.md](STUDIO.md) — Studio UI, Agent/User production environment, and native audio/MP4 export workflow (`apps/` + `core/studio-host` + `core/llm-runtime` + `core/audio`).

## Supporting Live References

- [RUNTIME-AUTHORITY.md](RUNTIME-AUTHORITY.md) — authoritative 3D runtime (`UnifiedScene`), production HTTP/tool entry points, single-authority enforcement matrix, and 11-unit layout.
- [HOW-LLM.md](HOW-LLM.md) — canonical LLM & Agent execution contract (production loop, GBNF grammars, and anti-drift guardrails).
- [PROJECT-VISION.md](PROJECT-VISION.md) — product goal, 9-stage 3D animation production pipeline, and hard architectural rules.
- [ACCEPTANCE.md](ACCEPTANCE.md) — staged kernel patch acceptance, mandatory Before-vs-After human validation gate, and zero-`enhanced/` single-authority policy.
- [AUDIT-GUIDE.md](AUDIT-GUIDE.md) — read-only HEAD audit methodology (10 stages covering refactor token diffs, guards, disconnected code, Blender parity reproducibility, and `npm run test:fast` gate verification).

## Governance Rule

- **Single authority, zero competing engines:** If a quality issue, missing capability, or bug appears in geometry, conditioning, rigging, motion/physics, materials, rendering, or audio, **fix or upgrade the authoritative owning crate** listed in [ARCHITECTURE.md](ARCHITECTURE.md) — never build a parallel generator, fallback solver, or duplicate engine in `core/scene-core`, `core/render-gpu`, `core/studio-host`, or `apps/`.
- Historical audit/migration reports (`FORMA-ECOSYSTEM-AUDIT-REPORT.md`, `TEXTURECRAFT-INTEGRATION-AUDIT.md`, `UNIVERSAL-GEOMETRY-ENGINE-*.md`, `UNIVERSAL-PIPELINE-GAP-AUDIT.md`, `docs/architecture/`) were retired once their migrations completed.
