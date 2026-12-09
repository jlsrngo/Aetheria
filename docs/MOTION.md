# Motion — Movement, Kinematics, and Physics Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Motion (`motion-core` + `motion-lang`)

## 1. Purpose

Motion is Aetheria’s sole authoritative subsystem for representing, evaluating, and simulating movement over time: deterministic motion timelines (`aetheria.universal-motion/v1`), kinematic interpolation, rigid-body physics, character ground-contact physics, ragdolls, secondary springs, particles, and XPBD cloth/soft-body simulation.

**Central principle:** The Agent/LLM expresses movement intent via Universal Motion JSON; Motion Core validates, plans, simulates, and evaluates it deterministically.

## 2. Stable Responsibilities

Motion is the sole authoritative owner within Aetheria for:
- motion grammar & IR (`core/motion-lang`, `grammar/aetheria_motion.gbnf`, `UniversalMotionDoc` -> `MotionIrProgram`);
- deterministic time sampling, easing, blending, and channel conflict coordination (`SimulationWorld::sample_interpolated`, `coordinator.rs`);
- pure-Rust, WASM-safe JoltPhysics rigid bodies, broadphase/narrowphase collision, sequential impulse constraints, `JoltCharacterVirtual`, and `JoltRagdoll` (`core/motion-core/src/jolt_physics.rs`);
- authoritative XPBD cloth & hair/strand dynamics (`core/motion-core/src/xpbd_softbody.rs`) and secondary spring dynamics (`core/motion-core/src/secondary_physics.rs`);
- particle emitters (`assets/fx/*.emitter.json`);
- exporting evaluated world/bone snapshots (`WorldSnapshot`, `snapshot_to_pose_map`) for `UnifiedScene` and `Rig Core`.

## 3. Explicit Non-Responsibilities

Motion does not own:
- geometry construction or mesh conditioning (**Forma** / **Hullyeah**);
- skeleton definition, skin binding, or duplicate IK solvers (**BoneDry / Rig Core** — `motion-core/src/kernel.rs` delegates FABRIK IK to `bonedry-solve`);
- material evaluation or GPU rendering (**Material Core** / **Aetheria Render**);
- browser-side 2D/JS animation or cloth engines (all legacy 2D HTML5 `window.AM` runtimes and duplicate browser cloth solvers are permanently retired).

## 4. Where to Implement Motion & Physics Improvements (Never Build a Tandingan)

**Hard rule:** Never compute physics, springs, cloth, ragdolls, or procedural 3D locomotion inside `aetheria-render`, `aetheria-engine`, or `apps/`. Every motion/physics upgrade belongs strictly in `motion-core` / `motion-lang`:

| Improvement / Fix Needed | Exact Place to Implement | Forbidden Alternative |
|---|---|---|
| New motion operation, curve/easing, track blending, or conflict rules | `core/motion-core/src/{motion_ir,interpolation,coordinator,kernel,world}.rs` + `core/motion-lang/src/` + `grammar/aetheria_motion.gbnf` | Never add a meta-orchestrator or duplicate timeline interpreter in `aetheria-engine` or `apps/`. |
| Rigid bodies, collision shapes, joint constraints, character ground contact, or ragdolls | `core/motion-core/src/jolt_physics.rs` | Never build a toy `physics_bridge` solver in `aetheria-engine` or `aetheria-render`. |
| Cloth, cape, hair strands, or soft-body deformation | `core/motion-core/src/xpbd_softbody.rs` & `secondary_physics.rs` | Never add a browser JS/TS cloth solver in `apps/`. |
| Particle FX emitters | `core/motion-core/src/particles.rs` + data-driven `assets/fx/*.emitter.json` | Never hardcode particle loops in `aetheria-render` or HTML scripts. |
| IK accuracy inside kinematic chains | `core/bonedry-solve/src/` (invoked from `motion-core/src/kernel.rs`) | Never re-implement FABRIK/CCD inside `motion-core`. |

## 5. Relationship with Rig, UnifiedScene, and Render

```text
Universal Motion JSON -> motion-lang -> MotionIrProgram -> SimulationWorld
    + JoltPhysicsSystem + XpbdSoftBody
    -> UnifiedScene::evaluate_at(time_s)
    -> RigSystem::apply_bone_poses + DQS/LBS + XPBD vertex overlay
    -> Aetheria Render (wgpu / JolteonCpu) & Native FFmpeg MP4 Export
```

## 6. Implementation Reference (Current `main`)

- **Crates:** `core/motion-core` (`world.rs`, `kernel.rs`, `motion_ir.rs`, `contract.rs`, `coordinator.rs`, `interpolation.rs`, `jolt_physics.rs`, `xpbd_softbody.rs`, `secondary_physics.rs`, `particles.rs`), `core/motion-lang` (`SPEC_MOTION_GBNF`, `eval_motion_json`).
- **Upstream reference:** JoltPhysics (`33df8bc`, `v5.7.0`).
- **Engine tool & runtime integration:** `core/aetheria-engine/src/tool/universal_motion_tool.rs` and `core/aetheria-engine/src/engine/unified_scene.rs`.
- **Tests:** `cargo test -p motion-core -p motion-lang` and `core/aetheria-engine/tests/runtime_authority_and_character_benchmark_e2e.rs`.

## 7. Governing Rule

**Motion Core owns movement semantics, deterministic timeline evaluation, and physics/cloth simulation.** Never build parallel motion or physics engines in Render, Engine, or Studio UI.
