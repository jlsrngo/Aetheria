# Aetheria Physics & Simulation Implementation Roadmap

Based on [`BLENDER_REFERENCE_AUDIT.md`](./BLENDER_REFERENCE_AUDIT.md) and [`SIMULATION_CORE_ARCHITECTURE.md`](./SIMULATION_CORE_ARCHITECTURE.md).

---

## Phase 0 — Audit & Architecture (Completed)
- Read-only codebase audit across all 17 questions with exact `file:line` citations.
- Architectural alignment against Blender `18206591495d0e112be17e3b903a6009df9da232`.
- Deliverables: `BLENDER_REFERENCE_AUDIT.md`, `SIMULATION_CORE_ARCHITECTURE.md`, `PHYSICS_IMPLEMENTATION_ROADMAP.md`.

## Phase 1 — Unified Simulation Core (`sim_core.rs`) — Completed
- **Implemented:** `core/aetheria-rig/src/sim_core.rs` (`SimExecutionMode`, `SimStatus`, `SimForceField`, `SimColliderProxy` for `Sphere`/`Capsule`/`Box`/`Plane`, `SimScheduler` fixed-timestep substepper, `invalidate()`).
- **Verified:** `cargo test -p aetheria-rig --lib` (`3/3` `sim_core::tests` passed).

## Phase 2 — XPBD Cloth Upgrade (`cloth_sim.rs`) — Completed
- **Implemented:** Per-particle mass (`particle_masses`), fractional `pin_weights` (`w_i = (1 - pin_weight) / mass`), arbitrary triangle mesh constructor (`ClothMeshSim::from_triangle_mesh`), XPBD dihedral-angle bending (`enable_dihedral_bend`, `bend_compliance`), topology-aware spatial-hash self-collision, and `SimColliderProxy` collision.
- **Verified:** `cargo test -p aetheria-rig --lib` (`7/7` `cloth_sim::tests` passed).

## Phase 3 — Collision System & Cloth–Rigid Coupling (`rigid_body.rs`, `scene_physics.rs`) — Completed
- **Implemented:** `TriMesh` & `Compound` shapes in `PhysicsShapeSpec` (`validate_shape` + `build_shared_shape`), `extract_sim_colliders`, and `prebake_scene_cloth_meshes_with_physics` wired into `RigScene::new`.
- **Verified:** `cargo test -p aetheria-rig --lib` (`2/2` `scene_physics::tests` passed) + `physics_gate` (`6/6` passed).

## Phase 4 — Soft Body Solver (`soft_body.rs`, `physics_intent.rs`) — Completed
- **Implemented:** `core/aetheria-rig/src/soft_body.rs` (`SoftBodySim`, edge stretch, Blender-style weighted `goal_weights`, closed-mesh XPBD volume preservation, `SimColliderProxy` collision, deterministic `SoftBodyBake` & O(log N) `sample_at`), plus `"cloth"` & `"soft_body"` intent evaluation in `physics_intent.rs`.
- **Verified:** `cargo test -p aetheria-rig --lib` (`3/3` `soft_body::tests` passed).

## Phase 5 — Character Physics Coordination (`vrm_spring.rs`, `scene.rs`) — Completed
- **Implemented:** Single-pass deterministic order (`prebake_scene_physics` → `prebake_scene_cloth_meshes_with_physics` in `RigScene::new`) and explicit `VrmSpringRuntime::reset()`.
- **Verified:** `cargo test -p aetheria-rig --lib` (`vrm_spring::tests` + `scene_physics::tests` passed).

## Phase 6 — Cache, Timeline Scrubbing & Studio Bridge (`bake.rs`, `physics_bridge.rs`) — Completed
- **Implemented:** `PhysicsBakeCache::clear()`, `invalidate` request flag, and honest `simMode` (`"baked_playback"` vs `"live_cpu_baked"`) in `core/aetheria-engine/src/studio/physics_bridge.rs`.
- **Verified:** `cargo check --workspace --tests` (0 errors, 0 warnings) + `cargo test -p aetheria-rig --lib` (`bake::tests` passed).

---

## Phase 7 — CPU / WASM / WebGPU Compute Feasibility (Study & Roadmap)
- **Current Reality:** All solvers (`rapier3d`, `cloth_sim`, `soft_body`, `vrm_spring`) execute deterministically on CPU. `wgpu` is used only for rendering.
- **Bottleneck Analysis:**
  - Rigid bodies (<500 bodies) and character cloth (<2,500 vertices) run comfortably in `<2 ms/frame` on CPU.
  - High-resolution garment cloth (>10,000 vertices) and particle fluids (>20,000 particles) become CPU-bound in O(N) constraint/spatial-hash loops.
- **Future WebGPU Compute Path (Out of Scope for Current Milestone):**
  1. Upload vertex positions, prev_positions, rest constraints (graph-colored batches for parallel Gauss-Seidel/Jacobi XPBD) to `wgpu::Buffer`.
  2. Dispatch WGSL compute shaders (`predict_step`, `solve_distance_batch`, `solve_collision`, `update_velocities`) directly into vertex buffers used by `renderer.rs` (zero CPU readback during playback).
  3. Keep CPU fallback for headless deterministic CI and baking.

## Phase 8 — Fluid Simulation Long-Term Study (Blender Mantaflow Reference)
- **Reference:** Blender `source/blender/blenkernel/intern/fluid.cc` & `intern/mantaflow/intern/MANTA_main.cpp`.
- **Recommended Path for Aetheria:**
  - Do **not** embed Mantaflow C++ directly.
  - Start with a lightweight **2.5D/3D Flip/PIC or SPH particle solver** for stylized anime water/smoke splashes, coupled with `SimColliderProxy` and exported as particle/isosurface mesh caches (`ptcache`-style baked frames) so timeline scrubbing remains O(1).
