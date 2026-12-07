# Motion — Movement Representation and Evaluation Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Motion

## 1. Purpose

Motion is Aetheria’s authoritative subsystem for representing,
evaluating, and coordinating movement over time. It turns declared
movement intent and simulation inputs into evaluated motion state that
can be applied to scene objects and articulated structures.

Motion answers: **what movement is intended, how does it evolve over
time, and what evaluated state should be produced?**

## 2. Central design principle

**AI describes the intended movement; Aetheria Motion interprets,
validates, evaluates, and executes it.**

An AI system should not need to generate the complete animation engine,
low-level runtime code, or a manually implemented frame-by-frame
animation system for every request.

AI-generated data is an input contract, not the runtime itself. Motion
owns the semantics and execution of that input.

## 3. Stable responsibilities

Motion owns: - motion vocabulary and grammar; - motion intermediate
representation; - motion operation semantics; - time-dependent movement
evaluation; - motion constraints and blending where supported; -
movement and simulation orchestration; - motion runtime state and
evaluation lifecycle; - motion-level diagnostics and validation.

The exact grammar, IR schema, operation set, solver choices, and runtime
architecture may evolve.

## 4. Explicit non-responsibilities

Motion does not own: - general geometry construction or mesh editing; -
skeleton definition, rig controls, skin binding, or deformation
algorithms; - material authoring; - GPU rendering; - Studio timeline
UI; - application-level semantic orchestration beyond its motion domain.

Forma owns geometry. Rig owns articulation and deformation. Studio may
provide authoring controls but is not the authoritative motion runtime.

## 5. Conceptual motion pipeline

``` text
User / AI Movement Intent
          |
          v
     Motion Grammar
          |
          v
        Motion IR
          |
          v
  Validation / Planning
   (if implemented)
          |
          v
      Motion Kernel
          |
          v
     Motion Runtime
          |
          v
  Evaluated Motion State
          |
          +------> Rig / Scene Transforms
          |
          v
    Aetheria Render
```

This diagram defines conceptual responsibilities, not guaranteed current
modules. If planning, compilation, or a specific stage does not exist in
source, document it as missing or partial.

## 6. Motion representation principles

A motion description should express semantic movement rather than
implementation code. Depending on the supported contract, it may
describe: - target object or articulated subject; - movement intent and
operation; - time interval or temporal constraints; - target transforms,
paths, or spatial constraints; - reference coordinate space; - easing or
temporal profile; - contact, limits, or physical constraints; -
relationships between simultaneous or sequential actions; - required
evaluation outputs.

The actual schema must be documented from source. Do not invent a
universal JSON schema and present it as implemented.

## 7. Evaluation principles

A motion evaluation system should define: - deterministic time and
sampling semantics; - coordinate and transform spaces; - operation
ordering; - dependency resolution; - constraint handling; - blending and
composition rules; - simulation stepping and state lifecycle; - reset,
seek, and replay behavior; - error handling and invalid-input behavior.

If deterministic evaluation is a target but not yet guaranteed, label it
as a target.

## 8. Relationship with Rig

Motion produces or coordinates time-varying movement state. Rig
interprets applicable pose/control state through skeleton hierarchy,
constraints, skin binding, and deformation.

The boundary must remain explicit. Motion must not implement a duplicate
skeleton or skinning system. Rig must not absorb the semantic meaning
and scheduling of all motion operations.

## 9. Relationship with Forma and Render

- Motion may request object transforms or other scene changes, but it
  does not become a geometry kernel.
- Motion may drive Rig, which produces evaluated deformation.
- Render consumes evaluated transforms and deformation outputs for
  visual presentation.
- Rendering interpolation or GPU execution must not silently become the
  authoritative motion semantics.

## 10. Simulation and physical behavior

Physics and secondary motion may be part of the Motion domain when they
describe time-evolving behavior. Solver implementation details may be
delegated to specialized libraries or modules, but Motion remains
responsible for the movement-level contract and orchestration.

The existence of a physics module does not prove complete character
animation, contact handling, or physically plausible behavior.

## 11. Quality and validation

Motion validation should include, where supported: - temporal
continuity; - transform-space correctness; - deterministic evaluation
and seeking; - constraint satisfaction; - collision and contact
behavior; - foot planting and sliding; - balance and weight transfer; -
motion blending; - secondary motion; - simulation stability; -
performance at representative scene complexity.

Tests should include both isolated operations and end-to-end movement
through Motion, Rig, and Render.

## 12. Extensibility rules

New motion operations must have defined semantics, input/output
contracts, time behavior, composition rules, and tests.

Do not add operation types merely to increase feature count. Prefer a
coherent grammar and composable semantics over a large collection of
unrelated commands.

Do not move the motion runtime into Studio or create a parallel
animation engine in UI technologies.

## 13. Implementation reference — evolving

Maintain current: - Motion crates and module paths; - grammar and IR
definitions; - operation kinds and kernel behavior; - runtime and
coordinator flow; - physics and simulation integration; - Rig and Render
interfaces; - tests, benchmarks, and known gaps.

Current **Implemented** modules & contracts:

- `core/motion-core` (`world.rs`, `kernel.rs`, `motion_ir.rs`, `contract.rs`) + `core/motion-lang` (`SPEC_MOTION_GBNF`, `eval_motion_json`): authoritative causal motion & simulation runtime (`UniversalMotionDoc` -> `MotionIrProgram` -> `SimulationWorld`).
- `SimulationWorld::step_fixed()` evaluates `self.chains` (`KinematicChain` FK & FABRIK IK via `chain_targets` / `MotionOpKind::Constrain`) and exports chain joint transforms to `WorldSnapshot.transforms` (`F7`).
- `SimulationWorld::sample_interpolated(t)` provides smooth frame interpolation (`Quat::slerp`, position/scale lerp) and `SimulationWorld::snapshot_to_pose_map(&snap)` bridges evaluated transforms into `RigSystem::apply_bone_poses` inside `UnifiedScene::evaluate_at` and `compositional_kernel::evaluate_compositional_scene`.

## 14. Governing rule

**Motion owns movement semantics and evaluation over time.** AI
expresses intent; Motion evaluates it; Rig resolves articulation and
deformation; Render displays the evaluated result.
