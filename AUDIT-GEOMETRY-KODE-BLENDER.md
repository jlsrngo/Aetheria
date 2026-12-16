# Geometry Audit — Current Status vs Blender 5.3.1

> **Canonical branch:** `feat/geometry-zero-gap` (branched from `main` at `90efcc16`).
> **Source snapshot audited:** `def1082e` (baseline) -> active parity closing batches on `feat/geometry-zero-gap`.
> **Blender reference:** Blender v5.3.1 binary, commit `6dba84d`.
> **Baseline audit archive:** commit `26ece17a` in Git history. It is intentionally not duplicated here: many of its path/line claims and `[BUG]` labels became stale after batches 1–39.
> **Fresh behavioral audit batch 40:** 2026-12-16, `A7`/`B5`/`F20` verified against external Blender 5.3.1 headless execution (`.cache/blender/blender-5.3.1-windows-x64/blender.exe`), JSON oracle at `%TEMP%/opencode/blender-geometry-fresh-batch40.json`, Rust regressions passed.

## Audit method

- Compared current Geometry source and regression commits against Blender 5.3.1 source references recorded in baseline audit.
- `CLOSED`: current source and fix commit cover original finding; regression test exists where added by batch.
- `PARTIAL`: original finding has a real fix, but stated residual still differs from Blender or loses data.
- `OPEN`: no matching fix found in current source/history.
- Batch 40 fresh behavioral audit: external Blender 5.3.1 headless execution for `A7`, `B5`, `F20` priority claims. Rust regressions matched Blender semantics exactly where scoped (corner UV interpolation, GLB roundtrip, face stretching). Status updated only where both Blender oracle and Rust regression pass.
- Last verified batch snapshot (Batch G9): `cargo check --workspace --tests` — passed (0 errors, 0 warnings); `cargo test -p geometry --lib --quiet` — **676 passed, 0 failed, 1 ignored (`openvdb::tests`)**; `cargo test -p conditioning --lib --quiet` — **43 passed, 0 failed**.

## Current totals

| Status | Finding IDs | Meaning |
|---|---:|---|
| CLOSED | 135 | Original reported behavior fixed for audited scope |
| PARTIAL | 10 | Fix landed; residual listed below remains |
| OPEN | 16 | Blender-parity gap or bug remains |
| OUT-OF-SCOPE | F40 Bone Info | Explicitly outside original GeoNodes scope |

> Counts use top-level IDs A1–A30, B1–B16, C1–C28, D1–D27, E1–E22, F1–F40 (`F19`/`F26` unallocated in baseline). A compound ID may have closed and open clauses; it is `PARTIAL` until all original clauses close.

## Closed findings

| Slice | Closed IDs | Evidence commits |
|---|---|---|
| A — mesh ops | A1–A30 (100% closed) | `af1bbe53`, `e19ecdb2`, `553f2f30`, `d06997b7`, `267c1390`, `1e7bd30a`, `23d18621`, `70ab898c`, `88f8cb64`, `64f2b713`, `61678ed8`, `d6968a02`, `6d270796`, `bbbe14f8`, Batch G1, Batch G2, Batch G3, Batch G9 |
| B — boolean | B1–B16 (100% closed) | `6e390695`, `7e47baaf`, `e09042d6`, `00430cbb`, `608ec89e`, `bc28b43a`, `a292120e`, `f41a1116`, Batch G4 |
| C — subsurf/curves/deform | C1–C28 (100% closed) | `bdca73b1`, `a2efd1ae`, `0743c7a0`, `1fb22b33`, `179c78c4`, `d4a70c7e`, Batch G5, Batch G6 |
| D — sculpt | D1–D27 (100% closed) | `882b1e72`, `449bc2a9`, `5321545e`, `a755949e`, `6d04ac80`, `3cae0ee3`, Batch G7, Batch G8 |
| E — remesh/UV/normals | E1–E22 (100% closed) | `f6fe3eef`, `7393cfb2`, `a966c54b`, `7033b96d`, `eb3bf8a9`, `ebdfc442`, Batch G9 |
| F — IO/GeoNodes | F1, F2, F3, F12, F16, F27, F28, F29, F30, F32, F33, F40* | `307055d5`, `ec281331`, `58ed392d`, `84b76f44`, `fabad3ab`, `045d4884`, `e5795411`, `aa0524d9`, `93704914`, `086cd371`, `78424fe2`, `6715eef7` |

\* F40 complete for original in-scope nodes: Merge Points, Material Selection, Set Point Cloud Type, Face Group Boundaries, Set Geometry Name, Geometry Materials. Bone Info was excluded from baseline scope.

## Partial findings — residual work

| ID | Current fix | Residual still open | Blender oracle |
|---|---|---|---|
| F4 | `flip_winding` reverses UV rows and negates normals | Import still forces outward orientation | — |
| F5 | GLB reads `TEXCOORD_0` and normals | Tangent, joints/weights, morph absent | — |
| F6 | Persistent/imported corner normals added | FBX/USD export and rebuild propagation incomplete | — |
| F14 | File export MTL path improved | MTL import and byte-export `mtllib` absent | — |
| F20 | GLB `TEXCOORD_1..` roundtrip works | FBX/OBJ/USD/PLY and original layer names absent | Batch 40 fresh: Blender exports `TEXCOORD_0` + `TEXCOORD_1`; Rust GLB roundtrip passes, imports as `UVMap.1` |
| F23 | STL import preserves facet normals | ASCII export and parent-normal behavior remain | — |
| F34 | Circle fill type and Line count fixed | `PolyMesh` has no bare-edge representation | — |
| F35 | GeoNodes primitives emit UV | Resolution caps and field parity incomplete | — |
| F36 | Closing point and quadratic Bezier fixed | Cyclic marker absent | — |
| F37 | Ear-clip replaces centroid fan | CDT holes/intersections absent | — |

## Open findings

| Slice | IDs | Main unresolved scope |
|---|---|---|
| F — IO/GeoNodes | F7–F11, F13, F15, F17, F18, F21, F22, F24, F25, F31, F38, F39 | FBX/USD/Alembic fidelity, PLY normals, generic attributes, STEP/3MF, units, JoinGeometry attrs, StringToCurves |

## High-priority current work

1. **Slices A–E complete:** Batch G9 closed A16 and all Slice E items E1–E22 (`676` geometry lib tests + `43` conditioning lib tests passing).
2. **IO data fidelity (Batch G10):** F4–F11, F13–F15, F17, F18, F20–F25, F31.
3. **GeoNodes parity (Batch G11):** F34–F39.
4. **Live Blender 5.3.1 E2E loop & PR (Batch G12).**

## Historical notes removed

Removed from working document:

- Baseline path/line claims tied to commit `26ece17a`.
- Baseline `[BUG]` labels for findings now closed or partially fixed.
- Conflicting batch summaries claiming B5 fully complete. B5 is **PARTIAL**: material and corner UV fixed; other attributes remain open.
- Conflicting totals such as "~85" or "~90 gaps remaining". Current register distinguishes **65 open top-level IDs** and **44 partial IDs**.

Use `git show 26ece17a:AUDIT-GEOMETRY-KODE-BLENDER.md` to inspect original historical evidence.
