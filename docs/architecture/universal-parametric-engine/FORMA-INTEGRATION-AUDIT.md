# Forma Geometry Engine Integration Audit

**Source Repository:** `https://github.com/wrong-nebula/forma` (`v0.4.5`, `GPL-3.0-or-later`)  
**Target:** Aetheria Native Geometry Toolkit (`aetheria-rig::parametric` + `aetheria-engine::studio::artist_3d`)

## 1. Forma Architecture Audit

| Crate | Purpose | Dependencies | Browser / WASM | Integration Decision |
| :--- | :--- | :--- | :--- | :--- |
| `forma-core` | Double-precision `PolyMesh`, CSG booleans (`boolean.rs`), polyhedral ops (`ops.rs`: bevel, shell, extrude, inset, Catmull-Clark subsurf), semantic selectors (`selector.rs`), spatial clearance/contact (`spatial.rs`), transactional `Scene` (`scene.rs`), `MeshInvariants` (`invariants.rs`) | `serde`, `serde_json`, `thiserror`, `smallvec` | Yes (`#[cfg(not(target_arch = "wasm32"))]` guards native thread/FS paths) | **Integrated natively** as workspace crate `core/forma-core` |
| `forma-lang` | Pipe/Compact DSL parsers | `forma-core` | Yes | **Skipped** — Aetheria LLM Artist 3D uses structured JSON IR (`Artist3dConstructionPlan`) instead of a second text DSL |
| `forma-wasm` | `cdylib` JS/WASM wrapper | `forma-core`, `forma-lang`, `serde_json` | Yes | **Reference** — `forma-core` itself is already `wasm32`-clean inside Aetheria |
| `forma-cli`, `forma-mcp`, `forma-server`, `forma-print` | CLI, MCP server, HTTP server, 3D print helpers | Native OS/IO | No | **Excluded** — Aetheria remains browser-first with zero CLI/MCP/Blender runtime dependencies |

## 2. Capability Mapping & Deduplication

- **Coordinate System Bridge:** Forma operates in `Z-up`, while Aetheria operates in `Y-up`. `core/aetheria-rig/src/parametric/forma_bridge.rs` provides lossless `y_up_to_z_up` / `z_up_to_y_up` and `mesh_data_to_poly_mesh` / `poly_mesh_to_mesh_data` conversion.
- **No Duplication:** Existing Aetheria `geometry_core.rs` primitives, curves (`Catmull-Rom`, `Bezier`), `extrude_profile`, `revolve_profile`, `sweep_along_path`, `loft_profiles`, and domain builders (`Building`, `Tree`, `Road`, `Vehicle`, `Furniture`, `Machine`) are preserved. Forma fills the exact missing polyhedral/CSG/transactional capabilities:
  - CSG Booleans: `boolean_union`, `boolean_difference`, `boolean_intersect`
  - Polyhedral ops: `bevel_edges`, `shell_solid`, `extrude_faces`, `inset_faces`, `subsurf_catmull_clark`
  - Semantic Selectors: `FaceSelector::parse_simple`, `EdgeSelector::parse_simple`
  - Spatial Constraints: `forma_clearance`, `forma_contact`
  - Transaction/Rollback: `FormaSceneSession` wrapping `forma_core::Scene` (`begin_transaction`, `commit_transaction`, `abort_transaction`, `run_transactional`, `apply_boolean_tx`)
  - Manifold/Watertight Validation: `lint_parametric_mesh_with_forma` using `MeshInvariants::compute`
  - Grid & Symmetry Grammar: `repeat_grid` -> `forma_repeat_grid` (`forma_core::ops::array_linear_bounded`) and `mirror_mesh` -> `forma_mirror_mesh` (`forma_core::ops::mirror_mesh`); manual `flip_axis()` and 3-loop grid builder removed.
- **Aetheria-Specific Helpers Retained (Documented):**
  - `transform_mesh(mesh, glam::Mat4)`: Arbitrary 4x4 SRT matrix transform on `MeshData` (Forma `PolyMesh` only exposes separate `translate`/`scale`/`rotate_deg`).
  - `merge_meshes(parts: &[MeshData])`: Fast buffer concatenation for already-generated `MeshData` parts without `PolyMesh` roundtrip.
  - `snap_to_floor(mesh, floor_y)`: O(V) `MeshData` Y-grounding helper called after every domain builder.
  - `facade_division` & `distribute_along_path`: Architectural mullion grid and polyline yaw-oriented placement not provided directly by `forma-core`.

## 3. File Inventory (Copied / Created / Modified)

- **Copied (Verbatim):** `core/forma-core/` (from `crates/forma-core`) and `core/forma-core/LICENSE` (from `LICENSE`)
- **Created:**
  - `core/forma-core/ATTRIBUTION.md`
  - `core/aetheria-rig/src/parametric/forma_bridge.rs`
  - `core/aetheria-rig/tests/forma_integration_tests.rs`
- **Modified:**
  - `Cargo.toml` (added `"core/forma-core"` workspace member)
  - `core/aetheria-rig/Cargo.toml` (added `forma-core = { path = "../forma-core" }`)
  - `core/aetheria-rig/src/parametric/mod.rs` (exported `forma_bridge`)
  - `core/aetheria-rig/src/parametric/generator.rs` (registered Forma capabilities & operators)
  - `core/aetheria-rig/src/parametric/grammar.rs` (wired `bevel_edges`, `shell_solid`, `extrude_faces`, `inset_faces`, `subsurf_catmull_clark`)
  - `core/aetheria-rig/src/parametric/domains.rs` (wired `booleanOp` CSG evaluation)
  - `core/aetheria-rig/src/parametric/qa_loop.rs` (added `lint_parametric_mesh_with_forma`)
  - `core/aetheria-engine/src/studio/artist_3d.rs` (connected Forma ops & `boolean_*` relationships to `Artist3dConstructionPlan`)
