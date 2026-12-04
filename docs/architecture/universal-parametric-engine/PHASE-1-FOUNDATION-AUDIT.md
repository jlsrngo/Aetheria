# PHASE 1: Universal Creation Engine — Foundation Audit

**Scope:** Phase 1 Foundation Hardening (`aetheria-rig::parametric` + `aetheria-engine::studio::artist_3d` + `aetheria-engine::tool::rig_studio`).  
**Baseline:** Git `HEAD` `e83559b` on `main`.

## 1. Architecture & Execution Flow

Current end-to-end execution path:
```
LLM Tool Call (rig_studio: action="artist_plan" | "artist_repair" | "describe" topic="geometry_ops")
  -> core/aetheria-engine/src/tool/rig_studio.rs (execute_rig_studio)
  -> core/aetheria-engine/src/studio/artist_3d.rs (Artist3dConstructionPlan::compile_to_generator -> execute_artist_plan)
  -> core/aetheria-rig/src/parametric/cache.rs (get_or_generate_mesh)
  -> core/aetheria-rig/src/parametric/domains.rs (evaluate_generator -> build_* / eval_recursive)
  -> core/aetheria-rig/src/parametric/geometry_core.rs & grammar.rs (primitives, profile ops, grammar operators)
  -> core/aetheria-rig/src/parametric/qa_loop.rs (lint_parametric_mesh)
  -> core/aetheria-rig/src/parametric/scene_desc.rs (emit_parametric_prop_draw_items) & rig_bridge::render_rig_preview_png_sync
```

## 2. Confirmed Defects

| # | Area | File / Symbol | Confirmed Defect |
| :--- | :--- | :--- | :--- |
| 1 | Tool Schema | `core/aetheria-engine/src/tool/rig_studio.rs` (`rig_studio_tool_definition`, `execute_rig_studio`) | `action.enum` advertises `artist_plan` & `artist_repair`, but `properties` omits `plan`, `previewOutPath`, `componentId`, and `replacement`. `artist_repair` ignores `previewOutPath`. |
| 2 | Capability & Execution | `core/aetheria-engine/src/studio/artist_3d.rs` (`map_construction_to_family`, `compile_to_generator`), `core/aetheria-rig/src/parametric/domains.rs` (`build_primitive`) | `prim_torus`, `extrude_profile`, `revolve_profile`, `sweep_along_path`, `loft_profiles`, `subdivide_midpoint`, `repeat_grid`, `mirror`, `snap_to_floor` all map to `ParametricFamily::Primitive` without setting a matching `shapeKind` or geometry op, silently falling back to `prim_box` in `build_primitive`. `facade_division` maps to `ParametricFamily::Building`. Capability list is not shared from `aetheria-rig`. |
| 3 | Component Graph & Relationships | `core/aetheria-engine/src/studio/artist_3d.rs` (`Artist3dConstructionPlan::validate`, `compile_to_generator`) | Components are flattened into independent children. Multi-node `depends_on` cycles (`A -> B -> A`) are not detected, topological ordering is missing, `parentId` transform hierarchy is absent, and `relationships` (`attached_to`, `connected_to`, `parent_of`, `aligned_with`, `symmetrical_to`, `above`, `below`) are never executed. |
| 4 | Resource Budgets | `core/aetheria-engine/src/studio/artist_3d.rs` (`ArtistResourceBudget`, `execute_artist_plan`, `repair_artist_component`) | `max_plan_iterations`, `max_repair_iterations`, and `max_tool_calls` are stored on `ArtistResourceBudget` but never enforced. Vertex/triangle budgets are checked only after full evaluation. |
| 5 | Generator Framework | `core/aetheria-rig/src/parametric/generator.rs` (`ParametricGeneratorSpec`, `GeneratorRegistry`) | `ParametricGeneratorSpec` lacks an explicit `version` field and operator pre-validation. |
| 6 | Shape Grammar | `core/aetheria-rig/src/parametric/grammar.rs` (`apply_operators`) | `facade_division` and `distribute_along_path` are implemented as functions but not wired into `apply_operators`. |
| 7 | Geometry QA | `core/aetheria-rig/src/parametric/qa_loop.rs` (`lint_parametric_mesh`, `ParametricQaReport`) | Missing degenerate/zero-area triangle checks, duplicate vertex index checks, normal/winding consistency checks, and structured diagnostics (severity, code, component_id, remediation). |
| 8 | Generator Cache | `core/aetheria-rig/src/parametric/cache.rs` (`get_or_generate_mesh`) | Cache key hashes only `spec`, ignoring generator engine version and referenced `ref_id` definitions in `GeneratorRegistry` (stale cache risk on registry updates). |
| 9 | Test Isolation | `core/aetheria-engine/tests/artist_3d_integration.rs` | Uncommitted test `hahi_street_girl_blueprint_runs_through_rig_studio_engine` hardcodes `scratch/hahi_ws` path outside crate test temp dirs. |

## 3. Implementation Mapping

1. **`core/aetheria-rig/src/parametric/geometry_core.rs` + `domains.rs`:** Add a canonical `ParametricCapability` registry in `aetheria-rig::parametric`, add real `ParametricFamily` / `shapeKind` / operator execution for `prim_torus`, `extrude_profile`, `revolve_profile`, `sweep_along_path`, `loft_profiles`, `subdivide_midpoint`, `repeat_grid`, `mirror`, `facade_division`, `snap_to_floor`, and explicit `UNSUPPORTED_CAPABILITY` (`[PERIKSA]`) errors with zero silent box fallbacks.
2. **`core/aetheria-rig/src/parametric/generator.rs`:** Add `version: u32` (default `1` for backward compatibility), `validate_operators()`, and `resolve_dependency_fingerprint()`.
3. **`core/aetheria-rig/src/parametric/grammar.rs`:** Wire `facade_division` and `distribute_along_path` into `apply_operators` with strict parameter bounds.
4. **`core/aetheria-rig/src/parametric/qa_loop.rs`:** Add `QaSeverity`, `QaDiagnostic`, degenerate/zero-area triangle detection, duplicate-index detection, winding/normal checks, while keeping `findings: Vec<String>` for backward compatibility.
5. **`core/aetheria-rig/src/parametric/cache.rs`:** Include engine version + resolved `GeneratorRegistry` dependency hashes in cache keys, plus cache stats & targeted invalidation helpers.
6. **`core/aetheria-engine/src/studio/artist_3d.rs`:** Implement real component graph (topological sort + cycle detection on `depends_on` & `parent_id`, hierarchical transform propagation, spatial relationship solver for `attached_to`, `connected_to`, `parent_of`, `aligned_with`, `symmetrical_to`, `above`, `below`), full `ArtistResourceBudget` enforcement, and single-source capability delegation.
7. **`core/aetheria-engine/src/tool/rig_studio.rs`:** Add complete JSON schema definitions for `plan`, `previewOutPath`, `componentId`, `replacement`, `iteration`, `toolCallCount`, and wire `previewOutPath` in `artist_repair`.
8. **Tests & Verification:** Add comprehensive unit, integration, and end-to-end tests in `aetheria-rig` and `aetheria-engine` covering all advertised ops, cycles, relationships, budgets, QA malformed meshes, cache invalidation, scene serialization/reload, and preview rendering.
