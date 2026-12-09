# Aetheria Documentation

This folder contains the canonical architecture contracts and live runtime references for **Aetheria** (AI-Native 3D Animation Production Engine: Rust + Tauri v2 + React).

## Canonical Architecture Contracts (Read First)

1. [ARCHITECTURE.md](ARCHITECTURE.md) — system-wide ownership boundaries, 6-engine + Agent Runtime topology, and exact **"Where to Implement Improvements"** routing table.
2. [FORMA.md](FORMA.md) — Geometry Kernel contract (`Sculta/Forma` + `Hullyeah` mesh conditioning + `Jolteon` spatial BVH).
3. [CONSTRUCTION.md](CONSTRUCTION.md) — Semantic Construction contract (`ConstructionIr`, grammar, dependency planner).
4. [RIG.md](RIG.md) — Rigging, IK, and Skinning contract (`BoneDry` + `rig-core` + `rig-lang`).
5. [MOTION.md](MOTION.md) — Motion, Simulation, and Physics contract (`motion-core` + `motion-lang` + JoltPhysics/XPBD).
6. [MATERIAL.md](MATERIAL.md) — Material Graph & Texture Baking contract (`material-core` + `material-lang`).
7. [RENDER.md](RENDER.md) — GPU Rendering & Lookdev execution contract (`aetheria-render` `wgpu` + `jolteon-cpu` offline oracle).
8. [STUDIO.md](STUDIO.md) — Studio UI, Agent/User production environment, and native audio/MP4 export workflow (`apps/` + `aetheria-engine` + `voicebox`).

## Supporting Live References

- [RUNTIME-AUTHORITY.md](RUNTIME-AUTHORITY.md) — authoritative 3D runtime (`UnifiedScene`), production HTTP/tool entry points, single-authority enforcement matrix, and upstream crate pins.
- [PROJECT-VISION.md](PROJECT-VISION.md) — product goal, 9-stage 3D animation production pipeline, and hard architectural rules.
- [ACCEPTANCE.md](ACCEPTANCE.md) — staged kernel patch acceptance, mandatory Before-vs-After human validation gate, and retirement policy for `enhanced/` overlays.

## Governance Rule

- **Single authority, zero competing engines:** If a quality issue, missing capability, or bug appears in geometry, conditioning, rigging, motion/physics, materials, rendering, or audio, **fix or upgrade the authoritative owning crate** listed in [ARCHITECTURE.md](ARCHITECTURE.md) — never build a parallel generator, fallback solver, or duplicate engine in `aetheria-engine`, `aetheria-render`, or `apps/`.
- Historical audit/migration reports (`FORMA-ECOSYSTEM-AUDIT-REPORT.md`, `TEXTURECRAFT-INTEGRATION-AUDIT.md`, `UNIVERSAL-GEOMETRY-ENGINE-*.md`, `UNIVERSAL-PIPELINE-GAP-AUDIT.md`, `docs/architecture/`) were retired once their migrations completed.
