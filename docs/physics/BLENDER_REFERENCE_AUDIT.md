# Blender Reference Audit — Physics & Simulation Engine

- **Audit Target:** Aetheria (`core/aetheria-rig` + `core/aetheria-engine/src/studio/physics_bridge.rs`)
- **Blender Reference Revision:** [`blender/blender@18206591495d0e112be17e3b903a6009df9da232`](https://github.com/blender/blender/tree/18206591495d0e112be17e3b903a6009df9da232)
  - Reference study areas: `intern/rigidbody/rb_bullet_api.cpp`, `source/blender/blenkernel/intern/rigidbody.cc`, `cloth.cc`, `softbody.cc`, `fluid.cc`, `source/blender/physics/intern/SIM_mass_spring.cc`, `implicit_blender.cc`.
- **Policy:** Aetheria does **not** copy Blender C/C++ source code and does **not** replace `rapier3d` with Bullet. We study Blender's physics architecture, constraint invariants, and cache lifecycle to upgrade Aetheria's native Rust simulation stack.

---

## 1. Mandatory 17-Question Codebase Audit

### Q1. Does `rapier3d` run at runtime?
- **Answer:** **Yes.** `core/aetheria-rig/Cargo.toml:15` declares `rapier3d = { version = "0.36", features = ["enhanced-determinism"] }`.
- **Evidence:** `PhysicsWorld` in `core/aetheria-rig/src/rigid_body.rs:518-538` instantiates `rapier3d::pipeline::PhysicsPipeline`, `RigidBodySet`, `ColliderSet`, `ImpulseJointSet`, `MultibodyJointSet`, `IslandManager`, `DefaultBroadPhase`, `NarrowPhase`, and `CCDSolver`, stepping them in `PhysicsWorld::step` (`rigid_body.rs:774-816`).

### Q2. What rigid body shapes are available?
- **Answer:** 5 shape variants in `PhysicsShapeSpec` (`core/aetheria-rig/src/rigid_body.rs:41-62`):
  1. `Sphere { radius_m: f32 }`
  2. `Box { half_extents_m: [f32; 3] }`
  3. `Capsule { half_height_m: f32, radius_m: f32 }`
  4. `Plane { normal: [f32; 3] }`
  5. `ConvexHull { points: Vec<[f32; 3]> }`

### Q3. Are `TriMesh` and `Compound` colliders supported?
- **Answer:** **No** (baseline). Neither `TriMesh` nor `Compound` exists in `PhysicsShapeSpec` (`rigid_body.rs:41-62`, `621-640`). Only single primitive/convex shapes are mapped to `ColliderBuilder`.

### Q4. Are joints already connected to the active scene/runtime?
- **Answer:** **Yes.** `PhysicsJointKind` (`Hinge`, `Slider`, `Fixed`, `Distance`, `Spring` at `rigid_body.rs:181-211`) is inserted in `PhysicsWorld::from_scene` (`rigid_body.rs:581-585`) via `insert_joint` (`rigid_body.rs:670+`) and preserved through `RigFilmSpec.physics` (`schema.rs:92`) → `prebake_scene_physics` (`scene_physics.rs:233`).

### Q5. Is cloth still pure PBD, or already XPBD?
- **Answer:** **Hybrid (PBD default, XPBD opt-in).** `ClothMeshSpec.xpbd_compliance: Option<f32>` (`core/aetheria-rig/src/cloth_sim.rs:59`) defaults to `None` (`cloth_sim.rs:110`).
- **Evidence:** When `xpbd_compliance` is `Some(alpha)`, `ClothMeshSim::step` (`cloth_sim.rs:422-456`) uses XPBD compliance (`alpha_tilde = alpha / sub_dt2`); when `None`, it falls back to raw PBD stiffness (`cloth_sim.rs:457-473`).

### Q6. Does cloth have `compliance` and `lambda` accumulation?
- **Answer:** **Yes (when `xpbd_compliance` is `Some`).** `ClothMeshSim` stores `lambdas: Vec<f32>`, resets `self.lambdas.fill(0.0)` per substep (`cloth_sim.rs:426`), and solves `dlambda = (-c_err - alpha_tilde * self.lambdas[c_idx]) / (w0 + w1 + alpha_tilde)` (`cloth_sim.rs:442-447`).

### Q7. Does cloth support per-particle mass?
- **Answer:** **No** (baseline). Inverse masses `w0` and `w1` are hardcoded as `if pin { 0.0 } else { 1.0 }` (`cloth_sim.rs:440-441`). `ClothMeshSpec` has no `particle_masses` or fractional `pin_weights`.

### Q8. Is cloth bending constraint distance-based or dihedral angle?
- **Answer:** **Distance-based 2-hop only.** `ClothMeshSim::new` adds 2-hop grid skip constraints (`c + 2 < cols`, `r + 2 < rows`, `rest_len = spacing_m * 2.0`, `compliance_scale = 0.45` at `cloth_sim.rs:291-306`). There is no dihedral-angle constraint across adjacent triangles.

### Q9. Can cloth support arbitrary triangle mesh topology, or only `cols x rows` grids?
- **Answer:** **`cols x rows` grid only** (baseline). `ClothMeshSpec` (`cloth_sim.rs:24-27`) requires `cols`, `rows`, `spacing_m`, and `ClothMeshSim::new` (`cloth_sim.rs:256-308`) only builds uniform rectangular grids. `scene_physics.rs:156-199` (`build_cloth_grid_mesh`) also assumes a `cols x rows` grid.

### Q10. What colliders exist for cloth?
- **Answer:** `CapsuleCollider` (`a`, `b`, `radius`, `friction` at `cloth_sim.rs:16`, enforced at `cloth_sim.rs:372-395`) and horizontal floor plane `floor_y: Option<f32>` (`cloth_sim.rs:396-404`).

### Q11. Can cloth interact with Rapier rigid bodies?
- **Answer:** **No** (baseline). `prebake_scene_cloth_meshes` (`scene_physics.rs:78-116`) runs `ClothMeshSim` completely independently of `prebake_scene_physics` (`scene_physics.rs:233-246`). Rapier `PhysicsWorld` / `PhysicsBake` body colliders are never synced to `ClothMeshSim`.

### Q12. Is cloth self-collision implemented, and how?
- **Answer:** **Yes (opt-in spatial hash).** Controlled by `enable_self_collision: bool` (default `false` at `cloth_sim.rs:108`) and `self_collision_radius` (`cloth_sim.rs:57`). When enabled, `ClothMeshSim::step` builds a deterministic `BTreeMap<(i32, i32, i32), Vec<usize>>` spatial hash (`cloth_sim.rs:479-530`) and pushes non-adjacent particles apart (`|r_diff| > 1 || |c_diff| > 1`).

### Q13. How are hair, spring bones, cloth, and rigid bodies synchronized on characters?
- **Answer:** **Partially coupled, evaluated in separate passes without a unified solver/scheduler:**
  - `RigScene` (`scene.rs:940-1009`) applies `angular_spring::apply_angular_springs` (with IK/head lock filtering) → `WorldSkeleton::solve` + `apply_actor_constraints_to_skeleton` (`scene.rs:955-956`) → stateless `spring::evaluate_stateless_spring` for hair/bowtie (`scene.rs:959-972`) → stateless `physics::evaluate_verlet_chain` for scarf/cape (`scene.rs:975-1009`).
  - For glTF/VRM actors, `gltf_actor.rs:532` calls `vrm_spring::apply_vrm_spring_bones_stateful` using `VrmSpringRuntime` stored in `gltf_smoother.rs:14`.
  - Scene props (`baked_physics` at `scene.rs:78`) and `ClothMeshSim` (`baked_cloth_meshes` at `scene.rs:77`) are pre-baked separately at `RigScene::new`, with no cross-coupling between Rapier rigid bodies and character cloth/springs.

### Q14. What runs live during playback vs baked/precomputed?
- **Answer:**
  - **Pre-baked at scene load (`RigScene::new`, `scene.rs:77-78`):** `ClothMeshSim` (`baked_cloth_meshes`) and Rapier `PhysicsBake` (`baked_physics`).
  - **On-demand baked via Studio API (`physics_bridge.rs`):** `/api/studio/physics/intent` & `/api/studio/physics/bake` using `PhysicsBakeCache`.
  - **Evaluated per-frame on CPU:** `angular_spring`, `spring::evaluate_stateless_spring`, `physics::evaluate_verlet_chain`, `vrm_spring::apply_vrm_spring_bones_stateful`, and `gltf_cloth` procedural normal modulation.

### Q15. Is random timeline scrubbing deterministic without re-running from frame 0?
- **Answer:** **Yes for baked & stateless paths, O(1) for bakes:**
  - `PhysicsBake::sample_at` (`bake.rs:114-158`) and `sample_cloth_vertices` (`scene_physics.rs:118-154`) binary-search (`partition_point`) and interpolate pre-baked frames in O(log N) / O(1) without re-simulating.
  - `spring::evaluate_stateless_spring`, `angular_spring`, and `physics::evaluate_verlet_chain` (`physics.rs:159-247`) use bounded deterministic lookback windows from `t`, so random scrubs yield identical results.
  - **Gap:** `vrm_spring` stateful runtime (`gltf_smoother.rs:14`) depends on sequential frame stepping unless reset/warmed up, and `PhysicsBakeCache` lacks an explicit `clear()` / reset / progress status API.

### Q16. Does any physics solver run on WebGPU?
- **Answer:** **No.** `wgpu` (`Cargo.toml` in `aetheria-rig`) is used strictly for toon rendering (`renderer.rs`, `gbuffer_pass.rs`). All physics (`rigid_body.rs`, `cloth_sim.rs`, `physics.rs`, `spring.rs`, `angular_spring.rs`, `vrm_spring.rs`) runs 100% on CPU. Note: `PhysicsWorld::soft_bodies: SoftBodySet` at `rigid_body.rs:529` is an unused Rapier placeholder field.

### Q17. What are the biggest gaps between Aetheria and Blender physics?
| Domain | Blender (`1820659...`) Reference | Aetheria Baseline | Gap Severity |
|---|---|---|---|
| **Simulation Core** | Unified depsgraph/scene substepping, shared effector/collider list, cache invalidation (`BKE_ptcache`) | Separate `PhysicsWorld` (240Hz), `ClothMeshSim` (120Hz), `VerletChain`, `VrmSpring` with no shared scheduler or collider proxy | **High** |
| **Rigid Body Colliders** | Bullet convex hull, mesh (`btBvhTriangleMeshShape`), compound (`btCompoundShape`) | `rapier3d` has `Sphere`, `Box`, `Capsule`, `Plane`, `ConvexHull` — missing `TriMesh` & `Compound` | **High** |
| **Cloth Topology & Mass** | Arbitrary triangle mesh, vertex mass, weighted pin vertex group, angular/dihedral bending | `cols x rows` grid only, binary pin (`0`/`1`), uniform `w=1`, 2-hop distance bending only | **High** |
| **Cloth–Rigid Interaction** | Cloth collides against scene rigid/effector meshes | `ClothMeshSim` completely isolated from `PhysicsWorld` / `PhysicsBake` | **High** |
| **Soft Body** | `softbody.cc`: arbitrary mesh, goal pinning, edge/bend springs, volume/aero, collision | Unused `SoftBodySet` placeholder in `rigid_body.rs:529`; no soft body solver | **High** |
| **Cache & Scrubbing** | Point cache (`ptcache`) with bake progress, cancel, invalidation, frame scrub parity | `PhysicsBakeCache` LRU works for RB; lacks explicit reset/cancel/progress & soft-body/coupled-cloth cache | **Medium** |
| **Fluid / WebGPU** | Mantaflow (`fluid.cc` / `MANTA_main.cpp`) CPU/GPU | None (not implemented; future roadmap) | **Long-term** |
