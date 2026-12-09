# Construction — Semantic Construction Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Construction (`core/scene-core/src/construction/`)

## 1. Purpose

Construction is Aetheria’s semantic construction layer. It interprets object-building intent, represents semantic components and spatial relationships, resolves dependencies, and translates the plan into geometry operations executed by **`core/geometry`**.

It answers: **what is being built, what parts and spatial relationships are required, and in what order should `geometry` execute them?**

## 2. Stable Responsibilities

Construction owns:
- semantic construction vocabulary and grammar (`grammar.rs`);
- construction intermediate representation (`ConstructionIr`, `ComponentNode`, `SemanticConstraint`, `SpatialRelation` in `ir.rs`, including `AnimeStroke`, `SlashArc`, and non-destructive `ModifierOp::Stack`);
- dependency resolution, spatial placement (`FlushWith`, symmetry hints, overall bounds), and plan validation (`planner.rs`);
- translation from semantic construction plans into transactional `FormaSession` operations;
- construction-level diagnostics and rig/material group tagging (`rig_groups`, material slots).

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
| New semantic node fields, spatial constraints, proportion rules, or symmetry checks | `core/scene-core/src/construction/{ir.rs, grammar.rs, planner.rs}` | Never add a parallel `character_*.rs` or `parametric/*.rs` generator. |
| Better anatomical/organic/mechanical surface shape quality or new primitive/sculpt/loft operations | `core/geometry/src/` (then invoke from `construction/planner.rs`) | Never emit triangle soup or custom mesh loops inside `construction/planner.rs`. |
| Cleaner topology / UV packing after construction | `core/conditioning/src/` via `core/scene-core/src/bridges/hullyeah_bridge.rs` | Never write ad-hoc mesh welding or UV hacks inside `construction/`. |
| Better default rig-group attachment or bone binding | Tag semantic groups in `ConstructionBuildResult::rig_groups` and solve weights in `core/rigging` | Never compute skin weights or bone matrices inside `construction/`. |
| Better LLM authoring of `ConstructionIr` | Improve schema/validation diagnostics in `construction/{ir,grammar,planner}.rs` and prompt/tool contracts in `core/llm-runtime/src/tool/rig_studio.rs` | Never silently substitute a hardcoded fallback character when IR is invalid. |

## 5. Planning & Execution Flow

```text
User / Agent Intent -> ConstructionIr -> Validation & Dependency Plan (planner.rs)
    -> Transactional FormaSession Execution (core/geometry)
    -> ConstructionBuildResult (PolyMesh + assembly_bounds + rig_groups)
    -> Conditioning (core/conditioning) -> UnifiedScene (Rig + Motion + Material + Render)
```

## 6. Implementation Reference (Current `main`)

- **Modules:** `core/scene-core/src/construction/{ir.rs, grammar.rs, planner.rs, mod.rs}`.
- **Key entry point:** `planner::plan_and_build_session(&ConstructionIr) -> Result<(ConstructionBuildResult, geometry::lang::session::FormaSession), String>`.
- **Spatial placement & validation:**
  - `FlushWith` evaluates unplaced geometry in-place, measures exact bounds, then applies transform & material stages without double-building.
  - Populates `assembly_bounds: [f64; 3]` and `rig_groups: BTreeMap<String, String>`, and validates `overall_bounds` and `bilateral_symmetry`.
- **Tests:** `core/studio-host/tests/runtime_authority_and_character_benchmark_e2e.rs`, `core/scene-core/tests/unified_kernel_e2e.rs`, `core/scene-core/tests/universal_pipeline_e2e.rs`.

## 7. Governing Rule

**Construction decides and plans what to build; `core/geometry` performs the geometry work.** Never build a second geometry engine or category-locked generator in Construction.
