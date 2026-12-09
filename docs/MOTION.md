# Motion — Movement, Kinematics, and Physics Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Motion (`core/motion`: Motion Core + Motion Lang)

## 1. Purpose

`core/motion` is Aetheria’s sole authoritative subsystem for representing, evaluating, and simulating movement over time: deterministic motion timelines (`aetheria.universal-motion/v1`), kinematic interpolation, rigid-body physics, character ground-contact physics, ragdolls, secondary springs, particles, and XPBD cloth/soft-body simulation.

**Central principle:** The Agent/LLM expresses movement intent via Universal Motion JSON; `core/motion` validates, plans, simulates, and evaluates it deterministically.

## 2. Stable Responsibilities

`core/motion` is the sole authoritative owner within Aetheria for:
- motion grammar & IR (`core/motion/src/lang/`, `grammar/aetheria_motion.gbnf`, `UniversalMotionDoc` -> `MotionIrProgram`);
- deterministic time sampling, easing, blending, and channel conflict coordination (`SimulationWorld::sample_interpolated`, `coordinator.rs`);
- pure-Rust, WASM-safe JoltPhysics rigid bodies, broadphase/narrowphase collision, sequential impulse constraints, `JoltCharacterVirtual`, and `JoltRagdoll` (`core/motion/src/core/jolt_physics.rs`);
- authoritative XPBD cloth & hair/strand dynamics (`core/motion/src/core/xpbd_softbody.rs`) and secondary spring dynamics (`core/motion/src/core/secondary_physics.rs`);
- particle emitters (`assets/fx/*.emitter.json`);
- exporting evaluated world/bone snapshots (`WorldSnapshot`, `snapshot_to_pose_map`) for `UnifiedScene` and `core/rigging`.

## 3. Explicit Non-Responsibilities

`core/motion` does not own:
- geometry construction or mesh conditioning (**`core/geometry`** / **`core/conditioning`**);
- skeleton definition, skin binding, or duplicate IK solvers (**`core/rigging`** — `core/motion/src/core/kernel.rs` delegates FABRIK IK to `rigging::bonedry_solve`);
- material evaluation or GPU rendering (**`core/material`** / **`core/render-gpu`**);
- browser-side 2D/JS animation or cloth engines (all legacy 2D HTML5 `window.AM` runtimes and duplicate browser cloth solvers are permanently retired).

## 4. Where to Implement Motion & Physics Improvements (Never Build a Tandingan)

**Hard rule:** Never compute physics, springs, cloth, ragdolls, or procedural 3D locomotion inside `core/render-gpu`, `core/scene-core`, or `apps/`. Every motion/physics upgrade belongs strictly in `core/motion`:

| Improvement / Fix Needed | Exact Place to Implement | Forbidden Alternative |
|---|---|---|
| New motion operation, curve/easing, track blending, or conflict rules | `core/motion/src/core/{motion_ir,interpolation,coordinator,kernel,world}.rs` + `core/motion/src/lang/` + `grammar/aetheria_motion.gbnf` | Never add a meta-orchestrator or duplicate timeline interpreter in `core/scene-core` or `apps/`. |
| Rigid bodies, collision shapes, joint constraints, character ground contact, or ragdolls | `core/motion/src/core/jolt_physics.rs` | Never build a toy `physics_bridge` solver in `core/scene-core` or `core/render-gpu`. |
| Cloth, cape, hair strands, or soft-body deformation | `core/motion/src/core/xpbd_softbody.rs` & `secondary_physics.rs` | Never add a browser JS/TS cloth solver in `apps/`. |
| Particle FX emitters | `core/motion/src/core/particles.rs` + data-driven `assets/fx/*.emitter.json` | Never hardcode particle loops in `core/render-gpu` or HTML scripts. |
| IK accuracy inside kinematic chains | `core/rigging/src/bonedry_solve/` (invoked from `core/motion/src/core/kernel.rs`) | Never re-implement FABRIK/CCD inside `core/motion`. |

## 5. Relationship with Rig, UnifiedScene, and Render

```text
Universal Motion JSON -> motion::lang -> MotionIrProgram -> SimulationWorld
    + JoltPhysicsSystem + XpbdSoftBody
    -> UnifiedScene::evaluate_at(time_s)
    -> RigSystem::apply_bone_poses + DQS/LBS + ShapeKeyBank + XPBD vertex overlay
    -> core/render-gpu (wgpu) / core/render-cpu & Native FFmpeg MP4 Export
```

## 6. Implementation Reference (Current `main`)

- **Crate:** `core/motion` (`core/{world,kernel,motion_ir,contract,coordinator,interpolation,jolt_physics,xpbd_softbody,secondary_physics,particles}.rs`, `lang/{SPEC_MOTION_GBNF, eval_motion_json}`).
- **Engine tool & runtime integration:** `core/llm-runtime/src/tool/universal_motion_tool.rs` and `core/scene-core/src/unified_scene.rs`.
- **Tests:** `cargo test -p motion` and `core/studio-host/tests/runtime_authority_and_character_benchmark_e2e.rs`.

## 7. Governing Rule

**`core/motion` owns movement semantics, deterministic timeline evaluation, and physics/cloth simulation.** Never build parallel motion or physics engines in Render, Scene Core, or Studio UI.
