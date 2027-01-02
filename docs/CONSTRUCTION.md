# Construction — Semantic Construction Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Construction (`core/scene-core/src/construction/`)

## 1. Purpose

Construction is Aetheria’s semantic construction layer. It interprets object-building intent, represents semantic components and spatial relationships, resolves dependencies, and translates the plan into geometry operations executed by **`core/geometry`**.

It answers: **what is being built, what parts and spatial relationships are required, and in what order should `geometry` execute them?**

## 2. Stable Responsibilities

Construction owns:
- semantic construction vocabulary and grammar (`grammar.rs`, including `CONSTRUCTION_CONSTRAINTS_SPEC`);
- construction intermediate representation (`ConstructionIr`, `ComponentNode`, `RoleBinding`, `AnchorDef`, `PackRef`, `SemanticConstraint`, `SpatialRelation` in `ir.rs`, including `StrokeFx`, `SlashArc`, non-destructive `ModifierOp::Stack`, and generic measurable constraints `Distance`, `RatioOfDistances`, `Count`, `Regularity`, `Attachment`, and mirror `Symmetry`);
- data-driven constraint pack catalog & expansion with pack tolerance lock (`packs.rs` loading JSON packs from `core/scene-core/assets/constraint_packs.json` or isolated workspace JSON, mirroring `StylePackCatalog`);
- dependency resolution, spatial placement (`FlushWith`, symmetry hints, explicit `overallBoundsTolerance`), and structured constraint evaluation (`planner.rs`, `evaluate.rs`, delegating all mesh measurements strictly to `core/geometry::measure`);
- translation from semantic construction plans into transactional `FormaSession` operations;
- construction-level diagnostics (`ConstraintEvalResult { id, kind, measured, targetMin, targetMax, error, passed, hint, summary, warning }`) and rig/material group tagging (`rig_groups`, material slots).

## 3. Explicit Non-Responsibilities

Construction does not own:
- mesh storage, raw vertex generation, or a competing geometry kernel (**`core/geometry`** owns geometry);
- mesh repair, remeshing, or UV packing (**`core/conditioning`** owns conditioning);
- skeleton/IK/skinning math (**`core/rigging`**);
- motion timelines or physics (**`core/motion`**);
- material graph evaluation or texture baking (**`core/material`**);
- hardcoded character/prop silhouette fallbacks (production `POST /api/studio/unified/build` rejects missing `ConstructionIr` with a `[CHECK]` error; opt-in test fixtures stay isolated in `core/scene-core/src/demo_fixtures.rs`).

## 4. Where to Implement Construction Improvements & Updates (Never Build a Tandingan)

**Hard rule:** Keep semantic planning in Construction and geometric execution in `core/geometry`. Never bypass `ConstructionIr` with category-specific generator modules (e.g., no separate character generator or prop generator).

| Improvement / Fix Needed | Exact Place to Implement | Forbidden Alternative |
|---|---|---|
| New semantic node fields, spatial constraints, proportion rules, or symmetry checks | `core/scene-core/src/construction/{ir.rs, grammar.rs, packs.rs, evaluate.rs, planner.rs}` + JSON packs in `core/scene-core/assets/constraint_packs.json` | Never add a parallel `character_*.rs` or `parametric/*.rs` generator, and never hardcode category/anatomy literals or proportion constants in Rust. |
| New mesh measurement primitives (anchors, cross-sections, mirror surface distance, spacing regularity) | `core/geometry/src/core/model/measure/` (then invoke from `construction/evaluate.rs`) | Never write raw `.verts` loops or mesh measurement math inside `construction/`. |
| Better anatomical/organic/mechanical surface shape quality or new primitive/sculpt/loft operations | `core/geometry/src/` (then invoke from `construction/planner.rs`) | Never emit triangle soup or custom mesh loops inside `construction/planner.rs`. |
| Cleaner topology / UV packing after construction | `core/conditioning/src/` via `core/scene-core/src/bridges/hullyeah_bridge.rs` | Never write ad-hoc mesh welding or UV hacks inside `construction/`. |
| Better default rig-group attachment or bone binding | Tag semantic groups in `ConstructionBuildResult::rig_groups` and solve weights in `core/rigging` | Never compute skin weights or bone matrices inside `construction/`. |
| Better LLM authoring of `ConstructionIr` | Improve schema/validation diagnostics in `construction/{ir,grammar,planner,evaluate}.rs` and prompt/tool contracts in `core/llm-runtime/src/tool/rig_studio/` | Never silently substitute a hardcoded fallback character when IR is invalid or loosen locked pack tolerances. |

## 5. Planning & Execution Flow

```text
User / Agent Intent -> ConstructionIr (roles, anchors, packs, constraints)
    -> Validation, Pack Expansion & Dependency Plan (grammar.rs, packs.rs, planner.rs)
    -> Transactional FormaSession Execution (core/geometry)
    -> Measurable Constraint Evaluation (evaluate.rs -> core/geometry::measure)
    -> ConstructionBuildResult (PolyMesh + ConstraintEvalResult[] + warnings + assembly_bounds + rig_groups)
    -> Conditioning (core/conditioning) -> UnifiedScene (Rig + Motion + Material + Render)
```

## 6. Implementation Reference (Current `main`)

- **Modules:** `core/scene-core/src/construction/{ir.rs, grammar.rs, packs.rs, measure_doc.rs, evaluate.rs, planner.rs, mod.rs}` + data packs `core/scene-core/assets/constraint_packs.json`.
- **Key entry point:** `planner::plan_and_build_session(&ConstructionIr) -> Result<(ConstructionBuildResult, geometry::lang::session::FormaSession), String>`.
- **Spatial placement & measurable validation:**
  - `FlushWith` evaluates unplaced geometry in-place, measures exact bounds, then applies transform & material stages without double-building.
  - `packs::expand_packs` loads JSON packs (`ConstraintPackCatalog`), resolves role bindings, applies named tolerance levels (`ketat`, `normal`, `longgar`), and enforces the pack tolerance lock (`[CHECK]` warning if IR attempts to loosen pack bounds).
  - `measure_doc::compile_measure_doc` / `apply_measure_doc_to_ir` compiles reference-image `MeasureDoc` measurements (`aspectRatio`, `sliceWidths`, `pairRatios`, `symmetryX`) into the same `AnchorDef` + `SemanticConstraint` representation evaluated by `evaluate.rs`; `GeometryIntent::ParametricSpec` connects JSON parameter receivers such as `geometry::core::primitives::make_head_form` (`HeadFormParams`).
  - `evaluate::evaluate_all_constraints` delegates anchor, distance, cross-section, BVH attachment gap, surface mirror symmetry, and spacing regularity measurements to `core/geometry::measure`, and returns structured `ConstraintEvalResult` items plus explicit `overallBoundsTolerance` validation.
- **Tests:** `core/scene-core/tests/construction_architecture_guard.rs`, `core/scene-core/tests/cross_category_constraints_e2e.rs`, `core/studio-host/tests/runtime_authority_and_character_benchmark_e2e.rs`, `core/scene-core/tests/unified_kernel_e2e.rs`, `core/scene-core/tests/universal_pipeline_e2e.rs`.

## 7. Governing Rule

**Construction decides and plans what to build; `core/geometry` performs the geometry work.** Never build a second geometry engine or category-locked generator in Construction.
