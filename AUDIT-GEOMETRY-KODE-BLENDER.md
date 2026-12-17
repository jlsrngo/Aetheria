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
> **Last verified batch snapshot (Batch G12):** Live headless Blender v5.3.1 (`hash 6dba84d`) differential E2E & bidirectional IO roundtrip loop finished with **0 remaining real findings** (`blender_golden`: **33 passed, 0 failed**; bidirectional `.obj`, `.glb`, `.fbx` Binary 7.4, `.usda`, `.usdc`, `.abc` Ogawa, `.ply`, `.stl` verified). See `Current totals` below.

## Current totals

| Status | Finding IDs | Meaning |
|---|---:|---|
| CLOSED | 161 | Original reported behavior fixed for audited scope |
| PARTIAL | 0 | Fix landed; residual listed below remains |
| OPEN | 0 | Blender-parity gap or bug remains |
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
| F — IO/GeoNodes | F1–F18, F20–F25, F27–F40* (100% closed for audited scope) | `307055d5`, `ec281331`, `58ed392d`, `84b76f44`, `fabad3ab`, `045d4884`, `e5795411`, `aa0524d9`, `93704914`, `086cd371`, `78424fe2`, `6715eef7`, Batch G10a, Batch G10b, Batch G11 |

\* F40 complete for original in-scope nodes: Merge Points, Material Selection, Set Point Cloud Type, Face Group Boundaries, Set Geometry Name, Geometry Materials. Bone Info was excluded from baseline scope.

## Partial findings — residual work

_None (`0` partial items remaining across Slices A–F)._

## Open findings

_None (`0` open items remaining across Slices A–F; `F40 Bone Info` remains explicitly out-of-scope)._

## High-priority current work

1. **Slices A–E complete:** Batch G9 closed A16 and all Slice E items E1–E22 (`676` geometry lib tests + `43` conditioning lib tests passing).
2. **IO data fidelity (Batch G10):** Complete (G10a closed F4, F5, F14, F21–F24; G10b closed F6–F11, F13, F15, F17, F18, F20, F25, F31 — `685` geometry lib tests passing).
3. **GeoNodes parity (Batch G11):** Complete (closed F34–F39 — `686` geometry lib tests passing).
4. **Live Blender 5.3.1 E2E loop & PR (Batch G12):** **Complete (0 findings across 33 `blender_golden` tests)** — aligned `SimpleDeform` test fixtures to subdivided Blender inputs (`blender_golden.rs`), fixed `FillCurve` Eberly hole bridging (`cdt_bridge_hole` collinear ray-vertex guard in `eval_mesh.rs`), added USDA/USDC custom `color3*`/`color4*` primvar decoding (`primvars:Col`, Vec4f/Vec4d in `usd.rs`), fixed Alembic Ogawa `hasTimeSampling`/`.prop`-first/32-byte `ObjectHeader`/`PodType::Uint32`/`.arbGeomParams` color layers (`alembic.rs` + `import.rs`), added Binary FBX 7.4 exporter (`write_fbx_binary_bytes_with_unit` in `fbx.rs` + `dispatch.rs`), and fixed `AttributeStorage::Single` `#[serde(tag = "kind", content = "value")]` recursive serialization (`attributes.rs`).

## Historical notes removed

Removed from working document:

- Baseline path/line claims tied to commit `26ece17a`.
- Baseline `[BUG]` labels for findings now closed or partially fixed.
- Conflicting batch summaries claiming B5 fully complete. B5 is **PARTIAL**: material and corner UV fixed; other attributes remain open.
- Conflicting totals such as "~85" or "~90 gaps remaining". Current register distinguishes **65 open top-level IDs** and **44 partial IDs**.

Use `git show 26ece17a:AUDIT-GEOMETRY-KODE-BLENDER.md` to inspect original historical evidence.
