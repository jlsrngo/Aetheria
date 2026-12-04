# Aetheria Simulation Core Architecture

## 1. Design Goals
1. **Single Authoritative Solver per Domain (Zero Duplication):**
   - **Rigid Body:** `rapier3d 0.36` (`enhanced-determinism`) in `core/aetheria-rig/src/rigid_body.rs`.
   - **Cloth:** XPBD solver in `core/aetheria-rig/src/cloth_sim.rs`.
   - **Soft Body:** XPBD deformable mesh + goal-matching solver in `core/aetheria-rig/src/soft_body.rs`.
   - **Character Secondary Motion:** `angular_spring.rs`, `spring.rs`, `vrm_spring.rs`, `physics.rs` (Verlet ribbons).
2. **Unified Simulation Core (`sim_core.rs`):**
   - Shared deterministic fixed-timestep & substep scheduler (`SimScheduler`).
   - Shared collider proxy representation (`SimColliderProxy`: `Sphere`, `Capsule`, `Box`, `Plane`) extracted from Rapier `PhysicsWorld` / `PhysicsBake` or character capsules and consumed by Cloth, Soft Body, and Character physics.
   - Shared force field descriptor (`SimForceField`: gravity, directional wind + traveling gust).
   - Shared simulation progress/status & cache invalidation metadata (`SimStatus`, `SimStateVersion`).

## 2. Concrete Answers to Architectural Decisions (§10)

1. **Rigid Body Solver Choice:** Keep **`rapier3d 0.36`** (`enhanced-determinism`). Do **not** wrap Bullet C++. Extend `PhysicsShapeSpec` with `TriMesh` and `Compound` using `rapier3d`'s native `ColliderBuilder::trimesh` and `ColliderBuilder::compound`.
2. **Cloth & Soft Body Solver Choice:** Use **XPBD** (Extended Position Based Dynamics) rather than Blender's legacy implicit Newton-CG mass-spring (`implicit_blender.cc`). XPBD guarantees unconditional stability at 120Hz–240Hz substeps, deterministic constraint compliance (`alpha / dt^2`), exact per-particle inverse mass `w_i = 1 / m_i`, dihedral bending, volume preservation, and clean capsule/plane/RB collider projection.
3. **Cloth–Rigid Coupling Model:** **One-way deterministic proxy coupling (RB → Cloth/SoftBody)** for Phase 3–5. `PhysicsWorld` / `PhysicsBake` exports time-indexed `SimColliderProxy` snapshots (spheres, capsules, oriented boxes, planes) which `ClothMeshSim` and `SoftBodySim` project against during each substep. (Two-way feedback impulses can be added later if needed without breaking bake determinism.)
4. **Character Rig vs Physics Conflict Resolution:** Strict single-pass evaluation order per frame:
   1. Keyframe / Procedural / IK pose evaluation (`eval_actor_pose_inner`)
   2. `angular_spring` (skipping IK-locked or head-aimed bones)
   3. `WorldSkeleton::solve` + `apply_actor_constraints_to_skeleton`
   4. Export character bone `CapsuleCollider` / `SimColliderProxy` transforms
   5. Step/sample `ClothMeshSim`, `SoftBodySim`, `VrmSpringRuntime`, and `evaluate_verlet_chain` against those colliders.
5. **WebGPU vs CPU:** Keep simulation **100% deterministic CPU** for Phases 1–6 (matching `enhanced-determinism` and headless CI without GPU dependency). Document WebGPU compute feasibility in Phase 7 for high-particle-count cloth/fluid (>10k vertices).
6. **Cache & Timeline Parity:** Every baked timeline (`PhysicsBake`, `BakedSceneCloth`, `BakedSoftBody`) uses canonical input hashing + `SimStateVersion` invalidation, O(log N) `partition_point` scrubbing, and explicit status reporting (`LiveCpu` vs `BakedPlayback` vs `Idle`).

## 3. Module Map

| Module | Responsibility |
|---|---|
| `sim_core.rs` | `SimScheduler`, `SimColliderProxy`, `SimForceField`, `SimProgress`, `SimMetrics` |
| `rigid_body.rs` | Rapier `PhysicsWorld`, `TriMesh`/`Compound` colliders, joints, impulses |
| `cloth_sim.rs` | XPBD cloth (arbitrary triangle mesh + grid, per-particle mass, weighted pin, dihedral bend, spatial-hash self-collision, `SimColliderProxy` response) |
| `soft_body.rs` | XPBD soft body (arbitrary triangle mesh, edge/bend/volume + Blender-style goal constraints, collider response, deterministic bake & scrub) |
| `scene_physics.rs` | Scene orchestration: RB prebake → `SimColliderProxy` extraction → Cloth & SoftBody prebake + draw item emission |
| `bake.rs` | `PhysicsBake`, `PhysicsBakeCache` with explicit `clear()`, `invalidate()`, `bake_runs`, O(log N) scrub |
| `physics_intent.rs` | Declarative JSON intent parser (`drop`, `throw`, `roll`, `push`, `hinge`, `cloth`, `soft_body`) with `[PERIKSA]` guards |
| `core/aetheria-engine/src/studio/physics_bridge.rs` | Studio HTTP endpoints (`/api/studio/physics/intent`, `/api/studio/physics/bake`, status/reset) |
