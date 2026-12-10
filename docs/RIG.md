# Rig — Articulation, IK, and Skinning Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Rig (`core/rigging`: Rig Core + Bind + Solve + Lint + Shape Keys + Rig Lang)

## 1. Purpose

`core/rigging` owns the pure-CPU structural and computational systems that connect any articulated 3D structure (humanoid, creature, mechanical, prop) to its deformable `geometry::PolyMesh`: skeletons, joints, constraints, IK solvers, skin binding (GVB / CoR / heat / harmonic), deformation (DQS / LBS), pose-driven/lip-sync shape keys (`ShapeKeyBank`), and skinning quality metrics.

## 2. Stable Responsibilities

`core/rigging` is the sole authoritative owner within Aetheria for:
- arbitrary compositional skeleton DAGs (`SkeletonDag`, free from humanoid preset lock-in);
- rig controls, aim/orient/parent constraints, and IK solvers (`core/rigging/src/solve/`);
- geodesic voxel binding (`bind_gvb`), Center-of-Rotation (CoR), and LBS/DQS skinning (`core/rigging/src/bind/` + `core/rigging/src/core/`);
- rig hygiene linting (`core/rigging/src/lint/`) and objective skinning quality metrics (`bind::skin_metrics`);
- pose-driven corrective shapes and audio RMS lip-sync blending (`core/rigging/src/shapekeys/`);
- declarative rigging grammar (**Rig-Pipe** / `core/rigging/src/lang/` / `grammar/aetheria_rig.gbnf`);
- non-mutating, idempotent frame pose evaluation (`RigSystem::evaluate(&self)`).

## 3. Explicit Non-Responsibilities

`core/rigging` does not own:
- geometry construction or mesh conditioning (**`core/geometry`** / **`core/conditioning`**);
- semantic assembly planning (**Construction**);
- timeline scheduling, motion blending, or physics/cloth simulation (**`core/motion`**);
- material evaluation or texture baking (**`core/material`**);
- GPU rendering (`core/render-gpu`) or Studio UI (`apps/`).

## 4. Where to Implement Rigging Improvements & Updates (Never Build a Tandingan)

**Hard rule:** Never implement a second IK solver, custom auto-weighter, or local skinning math inside `core/render-gpu`, `core/motion`, `core/scene-core`, or `apps/`. Every rigging upgrade belongs strictly in `core/rigging`:

| Improvement / Fix Needed | Exact Place to Implement | Notes |
|---|---|---|
| Core weight binding (GVB, harmonic, CoR), inertia, LBS/DQS math, or skinning quality metrics | `core/rigging/src/bind/` | Includes `skin_metrics.rs` (`skin_quality`, `motion_preservation`, `sample_skin_poses`). |
| IK solvers (FABRIK, CCD, limits) | `core/rigging/src/solve/` | Both `rigging` and `motion` delegate IK here; never duplicate IK elsewhere. |
| Skeleton/rig hygiene checks & validation rules | `core/rigging/src/lint/` + `core/rigging/src/core/graph/bridge.rs` | Exposed via `RigSystem::lint_hygiene()`. |
| Compositional rig DAG, `RigSystem`, skeleton FK, body colliders, transactional state | `core/rigging/src/core/graph/` | Includes `bridge.rs` (Forma ↔ rig conversion, hygiene entry `lint_rig_hygiene`). |
| Clips/tracks, cloth garments & groom curves, gamedev state machines, rig DSL & spec registry, 2D rig kernel | `core/rigging/src/core/anim/` (+ `anim/d2/`) | Data/IR + DSL definitions; no solver math (delegates to `solve/`/`bind/`). |
| Forma GVB/CoR binding evaluation, DQS/LBS skinning evaluation, skin-collapse diagnostics | `core/rigging/src/core/deform/` | `gvb.rs` + `skinning.rs`; delegates raw GVB/CoR/LBS math to `bind/`. |
| Aim/orient/parent constraints & driver channels | `core/rigging/src/core/drivers/` | Evaluated per frame by `RigSystem`; never re-implemented in `motion`. |
| Shape keys / facial lip-sync & pose-driven correctives | `core/rigging/src/shapekeys/` | `ShapeKeyBank`; audio RMS input comes from `core/audio`. |
| New Rig-Pipe declarative operation | `core/rigging/src/lang/mod.rs` + `grammar/aetheria_rig.gbnf` | Grammar/parse/validate/transaction only — execution delegates to `core/`, `bind/`, `solve/`. |
| Z-up ↔ Y-up mesh skinning conversion, smooth normals/tangents, or GLB skin export | `core/scene-core/src/bridges/rig_core_bridge.rs` | Explicit adapter boundary only; no solver logic here. |

### Adding a new module in `core/rigging`

General rules (decision ladder, path stability, verification) live in [ARCHITECTURE.md](ARCHITECTURE.md) §3; below is the rigging-specific placement map. If no row fits, extend an existing module instead of inventing a new folder. New concern groups under `src/core/` follow the group recipe in ARCHITECTURE.md (group name must not collide with a module inside it).

| New module kind | Exact folder | Declare / re-export |
|---|---|---|
| New IK/FK solver, cloth/groom solver, collision resolver | `core/rigging/src/solve/` (+ `solve/d2/` for 2D) | `pub mod` + `pub use` in `solve/mod.rs`; pure functions, no scene/`UnifiedScene` dependency |
| New weight-binding algorithm (GVB variant, heat, CoR, inertia) or skin metric | `core/rigging/src/bind/` (+ `bind/d2/` for 2D) | `pub mod` + `pub use` in `bind/mod.rs`; metrics join `skin_metrics.rs` surface |
| New hygiene/validation rule | `core/rigging/src/lint/` (+ `lint/d2/` for 2D) | `pub mod` in `lint/mod.rs`; wire the check into `LintConfig` + hygiene report, surface via `RigSystem::lint_hygiene()` |
| New shape key / corrective / viseme behavior | `core/rigging/src/shapekeys/` | Extend `ShapeKeyBank` in `shapekeys/mod.rs` |
| Rig DAG, scene, skeleton, collider, or transaction feature | `core/rigging/src/core/graph/` | `pub mod` in `graph/mod.rs` + `pub use graph::<module>` in `core/mod.rs` (keeps `rigging::core::<module>` valid) |
| Clip, cloth/groom data, gamedev, addon, or DSL feature | `core/rigging/src/core/anim/` (`d2/` for 2D) | `pub mod` in `anim/mod.rs` + `pub use anim::<module>` in `core/mod.rs` |
| Forma binding or DQS/LBS evaluation feature | `core/rigging/src/core/deform/` | `pub mod` in `deform/mod.rs` + `pub use deform::<module>` in `core/mod.rs`; raw math stays in `bind/` |
| New constraint/driver kind | `core/rigging/src/core/drivers/` | `pub mod` in `drivers/mod.rs` + `pub use drivers::<module>` in `core/mod.rs` |
| New Rig-Pipe operation (declarative only) | `core/rigging/src/lang/mod.rs` + `grammar/aetheria_rig.gbnf` | Grammar + parse/validate + transactional dispatch only; never solver math in `lang/` |

**Steps for every new module:**

1. Create `snake_case.rs` in the folder above (one responsibility per file; no `utils`/`helpers` dumps, no vendor prefixes).
2. Add `pub mod <name>;` to that folder's `mod.rs`, plus `pub use` of its public types following the folder's existing pattern.
3. Under `core/<group>/`, also add `pub use <group>::<name>;` in `src/core/mod.rs` so `rigging::core::<name>` keeps working; add public types to the crate-root re-exports in `src/lib.rs` only if they are public API.
4. Never `use crate::lang` from `core/`, `bind/`, `solve/`, or `lint/` (dependency is one-way: `lang` → `core`).
5. Tests: in-file `#[cfg(test)]` unit tests, or an oracle test under `core/rigging/tests/` (`*_oracle.rs` style) for numeric claims.
6. Update the §4 table above (and §6 if a folder changed) in the same change; verify with `cargo check -p rigging --tests` and `cargo test -p rigging`.

## 5. Relationship with Other Subsystems

- **`core/geometry`** supplies `PolyMesh`; **Construction** supplies semantic `rig_groups`; **`core/rigging`** binds and deforms them without creating a parallel mesh kernel.
- **`core/motion`** evaluates time-varying bone/joint transforms and physics deltas and feeds them into `RigSystem::apply_bone_poses(&mut self, poses)` inside `UnifiedScene::evaluate_at(time_s)`.
- **`core/render-gpu`** consumes already-skinned Y-up `MeshData` from `rig_core_bridge`; `core/render-gpu` holds zero rigging crate dependencies.

## 6. Implementation Reference (Current `main`)

- **Crate:** `core/rigging` (`core/{graph,anim,deform,drivers}`, `bind`, `solve`, `lint`, `shapekeys`, `lang`).
- **Engine bridge:** `core/scene-core/src/bridges/rig_core_bridge.rs` (`build_skinned_mesh_data_with_poses`, `eval_rig_pipe_to_render_meshes`, `export_arbitrary_rig_glb_bytes`).
- **Tests:** `cargo test -p rigging` and `core/scene-core/tests/unified_kernel_e2e.rs`.

## 7. Governing Rule

**`core/rigging` (Rig Core + Bind + Solve + Lint) owns articulation, IK, skinning, shape keys, and deformation.** Motion drives poses over time; Geometry owns meshes; Render displays the evaluated mesh.
