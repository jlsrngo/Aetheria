# Construction — Semantic Construction Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Construction (`core/aetheria-engine/src/engine/construction/`)

## 1. Purpose

Construction is Aetheria’s semantic construction layer. It interprets object-building intent, represents semantic components and spatial relationships, resolves dependencies, and translates the plan into geometry operations executed by **Forma** (`Sculta/Forma`).

It answers: **what is being built, what parts and spatial relationships are required, and in what order should Forma execute them?**

## 2. Stable Responsibilities

Construction owns:
- semantic construction vocabulary and grammar (`grammar.rs`);
- construction intermediate representation (`ConstructionIr`, `ComponentNode`, `SemanticConstraint`, `SpatialRelation` in `ir.rs`);
- dependency resolution, spatial placement (`FlushWith`, symmetry hints, overall bounds), and plan validation (`planner.rs`);
- translation from semantic construction plans into transactional `FormaSession` operations;
- construction-level diagnostics and rig/material group tagging (`rig_groups`, material slots).

## 3. Explicit Non-Responsibilities

Construction does not own:
- mesh storage, raw vertex generation, or a competing geometry kernel (**Forma** owns geometry);
- mesh repair, remeshing, or UV packing (**Hullyeah** owns conditioning);
- skeleton/IK/skinning math (**BoneDry / Rig Core**);
- motion timelines or physics (**Motion Core**);
- material graph evaluation or texture baking (**Material Core**);
- hardcoded character/prop silhouette fallbacks (production `POST /api/studio/unified/build` rejects missing `ConstructionIr` with a `[CHECK]` error; opt-in test fixtures stay isolated in `engine/demo_fixtures.rs`).

## 4. Where to Implement Construction Improvements & Updates (Never Build a Tandingan)

**Hard rule:** Keep semantic planning in Construction and geometric execution in Forma. Never bypass `ConstructionIr` with category-specific generator modules (e.g., no separate character generator or prop generator).

| Improvement / Fix Needed | Exact Place to Implement | Forbidden Alternative |
|---|---|---|
| New semantic node fields, spatial constraints, proportion rules, or symmetry checks | `core/aetheria-engine/src/engine/construction/{ir.rs, grammar.rs, planner.rs}` | Never add a parallel `character_*.rs` or `parametric/*.rs` generator. |
| Better anatomical/organic/mechanical surface shape quality or new primitive/sculpt/loft operations | `core/forma-core/src/enhanced/*` + `core/forma-lang` (then invoke from `construction/planner.rs`) | Never emit triangle soup or custom mesh loops inside `construction/planner.rs`. |
| Cleaner topology / UV packing after construction | `core/hullyeah-core/src/` via `engine/bridges/hullyeah_bridge.rs` | Never write ad-hoc mesh welding or UV hacks inside `construction/`. |
| Better default rig-group attachment or bone binding | Tag semantic groups in `ConstructionBuildResult::rig_groups` and solve weights in `core/rig-core` / `core/bonedry-bind` | Never compute skin weights or bone matrices inside `construction/`. |
| Better LLM authoring of `ConstructionIr` | Improve schema/validation diagnostics in `construction/{ir,grammar,planner}.rs` and prompt/tool contracts in `tool/rig_studio.rs` | Never silently substitute a hardcoded fallback character when IR is invalid. |

## 5. Planning & Execution Flow

```text
User / Agent Intent -> ConstructionIr -> Validation & Dependency Plan (planner.rs)
    -> Transactional FormaSession Execution (Sculta/Forma)
    -> ConstructionBuildResult (PolyMesh + assembly_bounds + rig_groups)
    -> Hullyeah Conditioning -> UnifiedScene (Rig + Motion + Material + Render)
```

## 6. Implementation Reference (Current `main`)

- **Modules:** `core/aetheria-engine/src/engine/construction/{ir.rs, grammar.rs, planner.rs, mod.rs}`.
- **Key entry point:** `planner::plan_and_build_session(&ConstructionIr) -> Result<(ConstructionBuildResult, forma_lang::session::FormaSession), String>`.
- **Spatial placement & validation:**
  - `FlushWith` evaluates unplaced geometry in-place, measures exact bounds, then applies transform & material stages without double-building.
  - Populates `assembly_bounds: [f64; 3]` and `rig_groups: BTreeMap<String, String>`, and validates `overall_bounds` and `bilateral_symmetry`.
- **Tests:** `core/aetheria-engine/tests/runtime_authority_and_character_benchmark_e2e.rs`, `core/aetheria-engine/tests/unified_kernel_e2e.rs`, `core/aetheria-engine/tests/universal_pipeline_e2e.rs`.

## 7. Governing Rule

**Construction decides and plans what to build; Forma performs the geometry work.** Never build a second geometry engine or category-locked generator in Construction.
