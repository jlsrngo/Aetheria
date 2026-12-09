# Rig — Articulation, IK, and Skinning Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Rig (`core/rigging`: BoneDry + Rig Core + Rig Lang + Shape Keys)

## 1. Purpose

`core/rigging` owns the pure-CPU structural and computational systems that connect any articulated 3D structure (humanoid, creature, mechanical, prop) to its deformable `geometry::PolyMesh`: skeletons, joints, constraints, IK solvers, skin binding (GVB / CoR / heat / harmonic), deformation (DQS / LBS), pose-driven/lip-sync shape keys (`ShapeKeyBank`), and skinning quality metrics.

## 2. Stable Responsibilities

`core/rigging` is the sole authoritative owner within Aetheria for:
- arbitrary compositional skeleton DAGs (`SkeletonDag`, free from humanoid preset lock-in);
- rig controls, aim/orient/parent constraints, and IK solvers (`bonedry_solve`);
- geodesic voxel binding (`bind_gvb`), Center-of-Rotation (CoR), and LBS/DQS skinning (`bonedry_bind` + `core/rigging/src/core/`);
- rig hygiene linting (`bonedry_lint`) and objective skinning quality metrics (`bonedry_bind::skin_metrics`);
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
| Core weight binding (GVB, harmonic, CoR), inertia, LBS/DQS math, or skinning quality metrics | `core/rigging/src/bonedry_bind/` | Includes `skin_metrics.rs` (`skin_quality`, `motion_preservation`, `sample_skin_poses`). |
| IK solvers (FABRIK, CCD, limits) | `core/rigging/src/bonedry_solve/` | Both `rigging` and `motion` delegate IK here; never duplicate IK elsewhere. |
| Skeleton/rig hygiene checks & validation rules | `core/rigging/src/bonedry_lint/` + `core/rigging/src/core/bonedry_bridge.rs` | Exposed via `RigSystem::lint_hygiene()`. |
| Compositional rig DAG, drivers, shape keys / facial lip-sync, or non-humanoid rigging | `core/rigging/src/{core,shapekeys,lang}/` + `grammar/aetheria_rig.gbnf` | Pure CPU, transactional, WASM-safe. |
| Z-up ↔ Y-up mesh skinning conversion, smooth normals/tangents, or GLB skin export | `core/scene-core/src/bridges/rig_core_bridge.rs` | Explicit adapter boundary only; no solver logic here. |

## 5. Relationship with Other Subsystems

- **`core/geometry`** supplies `PolyMesh`; **Construction** supplies semantic `rig_groups`; **`core/rigging`** binds and deforms them without creating a parallel mesh kernel.
- **`core/motion`** evaluates time-varying bone/joint transforms and physics deltas and feeds them into `RigSystem::apply_bone_poses(&mut self, poses)` inside `UnifiedScene::evaluate_at(time_s)`.
- **`core/render-gpu`** consumes already-skinned Y-up `MeshData` from `rig_core_bridge`; `core/render-gpu` holds zero rigging crate dependencies.

## 6. Implementation Reference (Current `main`)

- **Crate:** `core/rigging` (`bonedry_core`, `bonedry_bind`, `bonedry_solve`, `bonedry_lint`, `core`, `shapekeys`, `lang`).
- **Engine bridge:** `core/scene-core/src/bridges/rig_core_bridge.rs` (`build_skinned_mesh_data_with_poses`, `eval_rig_pipe_to_render_meshes`, `export_arbitrary_rig_glb_bytes`).
- **Tests:** `cargo test -p rigging` and `core/scene-core/tests/unified_kernel_e2e.rs`.

## 7. Governing Rule

**`core/rigging` (BoneDry + Rig Core) owns articulation, IK, skinning, shape keys, and deformation.** Motion drives poses over time; Geometry owns meshes; Render displays the evaluated mesh.
