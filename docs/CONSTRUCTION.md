# Construction — Semantic Construction Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Construction

## 1. Purpose

Construction is Aetheria’s semantic construction system. It interprets
object-building intent, represents components and relationships, plans
construction dependencies, and translates the plan into operations
executed by Forma.

It answers: **what is being built, what parts and relationships are
required, and what construction plan should be executed?**

## 2. Stable responsibilities

Construction owns: - semantic construction vocabulary and grammar; -
construction-level intermediate representation; - object/component
relationships and dependencies; - domain-specific construction rules and
constraints; - construction planning and plan validation; - translation
from semantic construction plans into Forma requests; -
construction-level diagnostics and explainability.

The exact grammar, IR schema, and planner algorithms may evolve.

## 3. Explicit non-responsibilities

Construction does not own: - mesh storage or a competing geometry
representation; - low-level mesh, Boolean, remesh, or surface-operation
kernels; - skeleton and skinning evaluation; - motion runtime or physics
solver implementation; - material graph execution; - GPU rendering or
Studio UI.

Forma remains the geometry authority.

## 4. Semantic knowledge versus geometry execution

Construction may understand that a garment has a body, sleeves, collar,
cuffs, seams, and fit constraints. It may understand that a mechanical
assembly contains connected parts, clearances, and alignment
requirements.

This semantic knowledge describes the intended object and construction
relationships. It does not mean Construction should implement the
low-level algorithms that generate and modify the resulting surfaces.

The boundary is: - **Construction:** semantic decomposition,
constraints, dependencies, planning. - **Forma:** geometry
representation and geometry operations.

## 5. Construction representation

A construction representation should make explicit, where applicable: -
object identity and semantic type; - components and hierarchy; -
relationships and attachment intent; - dimensions, proportions, and
constraints; - dependencies and operation ordering; - references to
source assets or geometry; - material and rigging intent as references,
not duplicate domain models; - validation requirements and diagnostics.

The actual fields and serialization format are implementation details
and must be documented from source.

## 6. Planning and execution

A valid construction workflow should distinguish: 1. intent
interpretation; 2. semantic decomposition; 3. constraint and dependency
analysis; 4. plan generation; 5. plan validation; 6. translation into
Forma operations; 7. Forma execution; 8. result validation and
diagnostics.

Not every stage must be a separate runtime module. Documentation must
reflect the actual implementation rather than inventing components.

## 7. Integration contracts

- Engine coordinates user intent and invokes construction workflows.
- Construction produces a semantic plan and geometry-operation requests.
- Forma executes geometry operations and returns geometry results or
  diagnostics.
- Material Core may receive material intent or references associated
  with constructed components.
- Rig may receive rigging intent or geometry references when relevant.
- Render consumes the resulting scene and domain outputs; it does not
  reinterpret construction semantics.

Cross-domain references should be explicit and avoid duplicated
ownership.

## 8. Quality and validation

Construction validation should cover, where supported: - required
components and relationships; - dependency completeness and cycle
handling; - dimensional and proportional constraints; - attachment and
alignment requirements; - operation preconditions; - Forma result
validity; - traceability from semantic request to generated result.

A successful plan does not automatically prove that the final geometry
is visually or physically correct.

## 9. Extensibility rules

New semantic object knowledge belongs in Construction when it describes
object meaning, composition, relationships, or construction constraints.

A new low-level geometric algorithm belongs in Forma.

Do not add a second geometry kernel to make a particular object category
easier to construct. Instead, express the domain-specific intent and
compose existing or newly justified Forma operations.

## 10. Implementation reference — evolving

Maintain current: - grammar, IR, planner, and compiler modules; - key
types and operation mappings; - supported semantic object categories; -
Forma integration path; - validation and test coverage; - known gaps in
planning and constraint solving.

Current **Implemented** modules & contracts:

- `core/aetheria-engine/src/studio/universal_construction/{ir.rs, grammar.rs, planner.rs, mod.rs}` (`ConstructionIr`, `ComponentNode`, `SemanticConstraint`, `SpatialRelation`).
- `planner::plan_and_build_session(&ConstructionIr) -> Result<(ConstructionBuildResult, forma_lang::session::FormaSession), String>` executes directly on `forma-lang::session::FormaSession` (with `plan_and_build` wrapping into `FormaSceneSession` for compatibility).
- `FlushWith` evaluates unplaced geometry once in-place in `session`, measures bounding box, then applies `move` and `mat` stages without double-building geometry (`F11`).
- `ConstructionBuildResult` populates `assembly_bounds: [f64; 3]` and `rig_groups: BTreeMap<String, String>`, and verifies `ir.overall_bounds` (`overallBounds`) and `ir.reference_hints.bilateral_symmetry` (`bilateralSymmetryHint`).
- Verified by `core/aetheria-engine/tests/universal_geometry_benchmarks.rs` and `core/aetheria-engine/tests/unified_kernel_e2e.rs`.

## 11. Governing rule

**Construction decides and plans what to build; Forma performs the
geometry work.**
