# Rig — Articulation, IK, and Skinning Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Rig (`BoneDry` + `rig-core` + `rig-lang`)

## 1. Purpose

Rig owns the pure-CPU structural and computational systems that connect any articulated 3D structure (humanoid, creature, mechanical, prop) to its deformable `forma-core::PolyMesh` geometry: skeletons, joints, constraints, IK solvers, skin binding (GVB / CoR / heat / harmonic), deformation (DQS / LBS), and skinning quality metrics.

## 2. Stable Responsibilities

Rig is the sole authoritative owner within Aetheria for:
- arbitrary compositional skeleton DAGs (`SkeletonDag`, free from humanoid preset lock-in);
- rig controls, aim/orient/parent constraints, and IK solvers (delegated to `bonedry-solve`);
- geodesic voxel binding (`bind_gvb`), Center-of-Rotation (CoR), and LBS/DQS skinning (`bonedry-bind` + `rig-core`);
- rig hygiene linting (`bonedry-lint`) and objective skinning quality metrics (`bonedry-bind::skin_metrics`);
- declarative rigging grammar (**Rig-Pipe** / `core/rig-lang` / `grammar/aetheria_rig.gbnf`);
- non-mutating, idempotent frame pose evaluation (`RigSystem::evaluate(&self)`).

## 3. Explicit Non-Responsibilities

Rig does not own:
- geometry construction or mesh conditioning (**Forma** / **Hullyeah**);
- semantic assembly planning (**Construction**);
- timeline scheduling, motion blending, or physics/cloth simulation (**Motion Core**);
- material evaluation or texture baking (**Material Core**);
- GPU rendering (`Aetheria Render`) or Studio UI (`apps/`).

## 4. Where to Implement Rigging Improvements & Updates (Never Build a Tandingan)

**Hard rule:** Never implement a second IK solver, custom auto-weighter, or local skinning math inside `aetheria-render`, `motion-core`, `aetheria-engine`, or `apps/`. Every rigging upgrade belongs strictly in the owning crate:

| Improvement / Fix Needed | Exact Place to Implement | Notes |
|---|---|---|
| Core weight binding (GVB, harmonic, CoR), inertia, LBS/DQS math, or skinning quality metrics | `core/bonedry-bind/src/` (or sync upstream `wrong-nebula/bonedry` via `scripts/upstream-manager.mjs`) | Includes `skin_metrics.rs` (`skin_quality`, `motion_preservation`, `sample_skin_poses`). |
| IK solvers (FABRIK, CCD, limits) | `core/bonedry-solve/src/` | Both `rig-core` and `motion-core` delegate IK here; never duplicate IK elsewhere. |
| Skeleton/rig hygiene checks & validation rules | `core/bonedry-lint/src/` + `core/rig-core/src/bonedry_bridge.rs` | Exposed via `RigSystem::lint_hygiene()`. |
| Compositional rig DAG, drivers, facial/blend controls, or non-humanoid rigging | `core/rig-core/src/` + `core/rig-lang/src/` + `grammar/aetheria_rig.gbnf` | Pure CPU, transactional, WASM-safe. |
| Z-up ↔ Y-up mesh skinning conversion, smooth normals/tangents, or GLB skin export | `core/aetheria-engine/src/engine/bridges/rig_core_bridge.rs` | Explicit adapter boundary only; no solver logic here. |

## 5. Relationship with Other Subsystems

- **Forma** supplies `PolyMesh`; **Construction** supplies semantic `rig_groups`; **Rig** binds and deforms them without creating a parallel mesh kernel.
- **Motion Core** evaluates time-varying bone/joint transforms and physics deltas and feeds them into `RigSystem::apply_bone_poses(&mut self, poses)` inside `UnifiedScene::evaluate_at(time_s)`.
- **Aetheria Render** consumes already-skinned Y-up `MeshData` from `rig_core_bridge`; `aetheria-render` holds zero rigging crate dependencies.

## 6. Implementation Reference (Current `main`)

- **Crates:** `core/bonedry-core`, `core/bonedry-bind`, `core/bonedry-solve`, `core/bonedry-lint` (upstream pin `b5e2333`, `v0.1.0`), `core/rig-core`, `core/rig-lang`.
- **Engine bridge:** `core/aetheria-engine/src/engine/bridges/rig_core_bridge.rs` (`build_skinned_mesh_data_with_poses`, `eval_rig_pipe_to_render_meshes`, `export_arbitrary_rig_glb_bytes`).
- **Tests:** `cargo test -p bonedry-core -p bonedry-bind -p bonedry-solve -p bonedry-lint -p rig-core -p rig-lang` and `core/aetheria-engine/tests/unified_kernel_e2e.rs`.

## 7. Governing Rule

**Rig (BoneDry + Rig Core) owns articulation, IK, skinning, and deformation.** Motion drives poses over time; Forma owns geometry; Render displays the evaluated mesh.
