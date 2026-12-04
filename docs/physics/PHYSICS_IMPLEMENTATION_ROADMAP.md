# Aetheria Physics & Simulation Implementation Roadmap

Based on [`BLENDER_REFERENCE_AUDIT.md`](./BLENDER_REFERENCE_AUDIT.md) and [`SIMULATION_CORE_ARCHITECTURE.md`](./SIMULATION_CORE_ARCHITECTURE.md).

---

## Phase 0 — Audit & Architecture (Completed)
- Read-only codebase audit across all 17 questions with exact `file:line` citations.
- Architectural alignment against Blender `18206591495d0e112be17e3b903a6009df9da232`.
- Deliverables: `BLENDER_REFERENCE_AUDIT.md`, `SIMULATION_CORE_ARCHITECTURE.md`, `PHYSICS_IMPLEMENTATION_ROADMAP.md`.

## Phase 1 — Unified Simulation Core (`sim_core.rs`)
- **Goal:** Establish shared deterministic fixed-timestep/substep scheduling, collider proxies (`SimColliderProxy`), force fields (`SimForceField`), and reset/invalidation state tracking.
- **Verification:** Unit tests for deterministic substep accumulation, collider proxy projection (`Sphere`, `Capsule`, `Box`, `Plane`), and state version invalidation.

## Phase 2 — XPBD Cloth Upgrade (`cloth_sim.rs`)
- **Goal:** Upgrade `ClothMeshSim` beyond `cols x rows` grids:
  - Per-particle mass (`particle_masses`) and fractional `pin_weights` (`0.0..=1.0`, `w_i = (1 - pin_weight) / mass`).
  - Arbitrary triangle mesh support (`ClothMeshSim::from_triangle_mesh(positions, indices, ...)`).
  - Dihedral-angle bending constraints (`enable_dihedral_bend`, XPBD compliance + lambda).
  - Topology-aware spatial-hash self-collision (excludes 1-ring adjacent vertices on arbitrary meshes).
- **Verification:** Unit tests for mass-ratio drape, arbitrary triangle mesh fall/pin, dihedral bending stiffness, and self-collision separation.

## Phase 3 — Collision System & Cloth–Rigid Coupling (`rigid_body.rs`, `scene_physics.rs`)
- **Goal:**
  - Add `TriMesh { vertices, indices }` and `Compound { parts }` to `PhysicsShapeSpec` with finite/bounds `[PERIKSA]` validation.
  - Extract `SimColliderProxy` snapshots from `PhysicsWorld` / `PhysicsBake` and feed them per-frame into `ClothMeshSim` in `scene_physics.rs`.
- **Verification:** Rapier tests for `TriMesh` & `Compound` collisions; integration test for cloth draping over a Rapier rigid-body sphere/box.

## Phase 4 — Soft Body Solver (`soft_body.rs`, `physics_intent.rs`)
- **Goal:**
  - Implement modular XPBD Soft Body solver for arbitrary triangle meshes with mass distribution, edge stretch, dihedral bending, **goal constraints** (weighted rest/target attraction inspired by Blender `softbody.cc`), volume/shape preservation, and `SimColliderProxy` collision.
  - Add `"soft_body"` and `"cloth"` declarative intents to `physics_intent.rs`.
- **Verification:** Unit tests for soft-body squash/rebound on floor, goal-weight follow, and intent validation (`[PERIKSA]` on invalid inputs).

## Phase 5 — Character Physics Coordination (`scene.rs`, `scene_physics.rs`, `vrm_spring.rs`)
- **Goal:**
  - Enforce deterministic single-pass evaluation order (skeleton + constraints → bone collider proxies → cloth/soft-body/VRM spring) with zero rig-vs-physics transform fighting.
  - Add `VrmSpringRuntime::reset()` for clean timeline rewind/seek.
- **Verification:** Multi-frame character + cloth + spring determinism test.

## Phase 6 — Cache, Timeline Scrubbing & Studio Bridge (`bake.rs`, `physics_bridge.rs`)
- **Goal:**
  - Explicit `PhysicsBakeCache::clear()` / invalidation, honest `simMode` status (`"baked_playback"` vs `"live_cpu"`), and random scrub parity tests.
- **Verification:** `cargo test -p aetheria-rig --test physics_gate` + `node scripts/test-physics-determinism-e2e.mjs` + `node scripts/test-physics-intent-e2e.mjs`.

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
