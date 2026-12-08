# Aetheria Documentation

This folder contains the canonical architecture contracts and supporting project references for AetheriaNexus.

## Canonical Architecture (read first)

1. [ARCHITECTURE.md](ARCHITECTURE.md) — system-wide ownership boundaries and integration contract.
2. [FORMA.md](FORMA.md) — geometry kernel contract (Forma).
3. [CONSTRUCTION.md](CONSTRUCTION.md) — semantic construction contract.
4. [RIG.md](RIG.md) — rigging/deformation contract.
5. [MOTION.md](MOTION.md) — motion/simulation contract.
6. [MATERIAL.md](MATERIAL.md) — material/texture contract.
7. [RENDER.md](RENDER.md) — GPU render execution contract.
8. [STUDIO.md](STUDIO.md) — studio/authoring workflow contract.

These 8 documents are the canonical architecture split. When source code and documentation disagree, record the discrepancy and resolve it through an explicit decision (see [ARCHITECTURE.md](ARCHITECTURE.md)).

## Supporting Project Documents

- [RUNTIME-AUTHORITY.md](RUNTIME-AUTHORITY.md) — authoritative 3D scene runtime (`UnifiedScene`), production call-graph, and retained 2D/HTML/SVG adapters.
- [UNIVERSAL-PIPELINE-GAP-AUDIT.md](UNIVERSAL-PIPELINE-GAP-AUDIT.md) — audit of 8-engine wiring (`Forma/Sculta`, `Hullyeah`, `Loverocks`, `TextureCraft`, `BoneDry`, `JoltPhysics`, `Jolteon`, `tinyNeDO`), visual/integration gaps, and roadmap to eliminate character-specific code paths in favor of a single Universal pipeline.
- [PROJECT-VISION.md](PROJECT-VISION.md) — product vision and 9-stage animation-film pipeline.
- [FORMA-ECOSYSTEM-AUDIT-REPORT.md](FORMA-ECOSYSTEM-AUDIT-REPORT.md) — ecosystem audit record (evidence/report).
- [TEXTURECRAFT-INTEGRATION-AUDIT.md](TEXTURECRAFT-INTEGRATION-AUDIT.md) — TextureCraft integration audit/reconciliation record.
- [UNIVERSAL-GEOMETRY-ENGINE-AUDIT.md](UNIVERSAL-GEOMETRY-ENGINE-AUDIT.md) — universal geometry engine audit record.
- [UNIVERSAL-GEOMETRY-ENGINE-IMPLEMENTATION-REPORT.md](UNIVERSAL-GEOMETRY-ENGINE-IMPLEMENTATION-REPORT.md) — implementation report.
- [architecture/universal-parametric-engine/](architecture/universal-parametric-engine/) — parametric-engine implementation notes (non-canonical reference).

## Notes

- Legacy `ARAH-PENGERJAAN-*.md` stubs were removed; historical references in audit reports map directly to `FORMA.md`, `MATERIAL.md`, `MOTION.md`, `RIG.md`, and `RENDER.md` (also noted in `AGENTS.md` §3).
- Audit/report documents describe evidence at the time written; they do not override the canonical contracts.
