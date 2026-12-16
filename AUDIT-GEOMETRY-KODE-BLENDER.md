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
- Last code verification before docs-only refresh: `cargo test -p geometry --lib` — **645 passed, 0 failed, 1 ignored**; `cargo check --workspace --tests` — passed.

## Current totals

| Status | Finding IDs | Meaning |
|---|---:|---|
| CLOSED | 54 | Original reported behavior fixed for audited scope |
| PARTIAL | 42 | Fix landed; residual listed below remains |
| OPEN | 64 | Blender-parity gap or bug remains |
| OUT-OF-SCOPE | F40 Bone Info | Explicitly outside original GeoNodes scope |

> Counts use top-level IDs A1–A30, B1–B16, C1–C28, D1–D27, E1–E22, F1–F40. A compound ID may have closed and open clauses; it is `PARTIAL` until all original clauses close.

## Closed findings

| Slice | Closed IDs | Evidence commits |
|---|---|---|
| A — mesh ops | A1, A2, A3, A4, A5, A6, A7, A9, A11, A17, A18, A20, A21, A23, A24, A29 | `af1bbe53`, `e19ecdb2`, `553f2f30`, `d06997b7`, `267c1390`, `1e7bd30a`, `23d18621`, `70ab898c`, `88f8cb64`, `64f2b713`, `61678ed8`, `d6968a02`, `6d270796`, `bbbe14f8`, Batch G1 |
| B — boolean | B2, B4, B6, B9, B11, B14, B16 | `6e390695`, `7e47baaf`, `e09042d6`, `00430cbb`, `608ec89e`, `bc28b43a`, `a292120e`, `f41a1116` |
| C — subsurf/curves/deform | C1, C2, C11, C21, C22, C28 | `bdca73b1`, `a2efd1ae`, `0743c7a0`, `1fb22b33`, `179c78c4`, `d4a70c7e` |
| D — sculpt | D1, D3, D5, D6, D24 | `882b1e72`, `449bc2a9`, `5321545e`, `a755949e`, `6d04ac80`, `3cae0ee3` |
| E — remesh/UV/normals | E2, E6, E10, E11, E19, E20, E21, E22 | `f6fe3eef`, `7393cfb2`, `a966c54b`, `7033b96d`, `eb3bf8a9`, `ebdfc442` |
| F — IO/GeoNodes | F1, F2, F3, F12, F16, F27, F28, F29, F30, F32, F33, F40* | `307055d5`, `ec281331`, `58ed392d`, `84b76f44`, `fabad3ab`, `045d4884`, `e5795411`, `aa0524d9`, `93704914`, `086cd371`, `78424fe2`, `6715eef7` |

\* F40 complete for original in-scope nodes: Merge Points, Material Selection, Set Point Cloud Type, Face Group Boundaries, Set Geometry Name, Geometry Materials. Bone Info was excluded from baseline scope.

## Partial findings — residual work

| ID | Current fix | Residual still open | Blender oracle |
|---|---|---|---|
| A8 | UV/color interpolation added (`a3887ae5`) | Named-layer alignment can still desync | — |
| A10 | Stack options, strip material, `mark_sharp` added | Asymmetric Percent/Absolute legs, `mark_seam`, `spread` | — |
| A12 | Profile routing and explicit stack rejection added | Kernel hard maximum differs from Blender | — |
| A14 | `subdivide_edgering` preserves layers | Other insertion paths can still emit `(0,0)` or lose attributes | — |
| A15 | Kernel/stack unified; preserves data | Corner seam fidelity through collapse absent | — |
| A16 | `triangulated()`, `append_mesh()`, `weld_and_clean()`, `compact_unused_verts()` & spatial `transfer_attributes_nearest_barycentric` landed (Batch G1) | Rebuild-op callsite wiring in ops/modifiers remaining (Batches G2–G9) | — |
| A19 | Factor/iteration variants added | Legacy paths not all Blender-equivalent | — |
| A22 | Concave raycast uses ear clipping | Face-cut output still has fan/attribute limits | — |
| A25 | Connected shell added | Junction center can pinch/non-manifold | — |
| A27 | Checked primitives, caps, UV variants, ico segments | Direct legacy helpers still silently return empty mesh | — |
| A30 | Several parity claims now true | Documentation-claim sweep absent | — |
| B3 | Perturbed candidate volume gate added | Perturbation still runs before exact attempt | — |
| B5 | Material remap + barycentric corner UV interpolation (`8a418961`) | Tags, colors, surface refs, generic attributes still absent from `ExactTri` output | Batch 40 fresh: Blender Exact union preserves 2 UV layers, 56/56 corners; Rust preserves active corner UV, named layers absent |
| B8 | Primary clean-result acceptance hardened | Unchecked/disjoint-group paths remain | — |
| B12 | Signed winding classification added | Nested/combined operand behavior still differs | — |
| C7 | UV/layers/pivot/colors/corner normals/surface refs added | Unaligned-layer preservation incomplete | — |
| C12 | Per-span resolution and validation added | Arbitrary knot/cyclic evaluator gap | — |
| C13 | Patch finite-error handling improved | Curve-side clamp/fallback remains | — |
| C18 | — | Scale-clamp behavior remains | — |
| C20 | Finite/range validation added | Amount-unit contract ambiguous | — |
| C23 | `LatticeObject` wired | Vertex-group masking absent | — |
| C24 | Negative axes/radius/tilt/non-stretch added | Language plumbing incomplete | — |
| C26 | Smooth/Linear/Constant/Cosine falloffs added | Other falloffs, matrices, vertex group absent | — |
| D4 | `PolyMesh::sculpt_mask` persistent per-vertex layer landed (Batch G1) | Brush/session consumer wiring remaining (Batch G7) | — |
| D9 | ClothFold/XPBD progress | Blender cloth modes and stroke simulation absent | — |
| D13 | Winding now per connected component | Sculpt still calls winding correction per output | — |
| D22 | Bounded stroke loop improved | Voxel route one-shot/capped | — |
| D25 | Degenerate handling narrowed | Base-axis degeneracy remains | — |
| E8 | LSCM all-pin solve fixed | ABF still anchor-pair behavior | — |
| E9 | Default fill-holes fixed | Intra-chart overlap detection absent | — |
| E16 | Persistent `sharp_faces` & `uv_seams` + flat-neighbor corner-normal exclusion matching Blender landed (Batch G1) | Full op/exporter propagation remaining (Batches G2, G9, G10) | Verified vs Blender 5.3.1 `use_smooth=False` cube |
| E17 | Modes, weight grouping, `keep_sharp` added | Stack vertex-group coverage incomplete | — |
| E18 | GLB/corner-normal clauses improved | Averaging and rebuild loss remain | — |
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
| A — mesh ops | A13, A26, A28 | Subdivide pattern family; connect/fit semantics; missing standalone BMesh ops |
| B — boolean | B1, B7, B10, B13, B15 | Solver model, PWN validation, Manifold solver, exact validation symmetry, coplanar tolerance control |
| C — subsurf/curves/deform | C3–C6, C8–C10, C14–C17, C19, C25, C27 | Field subsurf, adaptive/crease rules, NURBS/Bezier shaping, SimpleDeform controls, curve-deform, Shrinkwrap controls |
| D — sculpt | D2, D7, D8, D10–D12, D14–D21, D23, D26, D27 | Session parity, Trim/Paint, brush topology/automask/falloff/modes, pose and Kelvinlet behavior |
| E — remesh/UV/normals | E1, E3–E5, E7, E12–E15 | Voxel cavity/adaptivity/quad mode; UV packing and SLIM |
| F — IO/GeoNodes | F7–F11, F13, F15, F17, F18, F21, F22, F24, F25, F31, F38, F39 | FBX/USD/Alembic fidelity, PLY normals, generic attributes, STEP/3MF, units, JoinGeometry attrs, StringToCurves |

## High-priority current work

1. **Attribute preservation:** A16, C7, F38, plus B5 residual. E6 voxel remesh complete (`7393cfb2`); 25 rebuild sites remain (inset/decimate/dual_mesh/solidify/etc). Pattern established: nearest-face lookup + barycentric interpolation.
2. **Sculpt core:** D2, D7, D8. Unify session/stateless semantics before adding brush variants.
3. **Boolean solver parity:** B1, B7, B10, B13, B15. Do not add parallel solver outside `core/geometry`.
4. **UV/remesh:** E4–E5, E7, E15. Adaptivity, cavity semantics, quad mode, SLIM solver.
5. **IO data fidelity:** F5/F6/F20 residuals, then F7–F18.

## Historical notes removed

Removed from working document:

- Baseline path/line claims tied to commit `26ece17a`.
- Baseline `[BUG]` labels for findings now closed or partially fixed.
- Conflicting batch summaries claiming B5 fully complete. B5 is **PARTIAL**: material and corner UV fixed; other attributes remain open.
- Conflicting totals such as "~85" or "~90 gaps remaining". Current register distinguishes **65 open top-level IDs** and **44 partial IDs**.

Use `git show 26ece17a:AUDIT-GEOMETRY-KODE-BLENDER.md` to inspect original historical evidence.
