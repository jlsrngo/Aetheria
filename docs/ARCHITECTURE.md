# Aetheria — Architecture Contract

**Document type:** Stable architecture contract  
**Status:** Foundational  
**Change policy:** Changes to this contract require an explicit
architecture decision.

## 1. Purpose

Aetheria is a modular 3D creation and motion system. Its architecture
separates semantic intent, construction planning, geometry, rigging,
motion, materials, rendering, and the user-facing production
environment.

The purpose of this document is to define enduring ownership boundaries
and integration principles. It is not a claim that every described
capability is already implemented.

## 2. Foundational principles

1.  **Single authority:** Each domain has one authoritative subsystem
    responsible for its core data and operations.
2.  **Intent is not execution:** AI or user-facing systems express
    intent and constraints; domain systems validate, interpret, and
    execute them.
3.  **No duplicate kernels:** A subsystem must not silently recreate
    another subsystem’s authoritative kernel.
4.  **Explicit contracts:** Cross-subsystem communication uses
    documented data contracts and stable interfaces, not hidden
    knowledge of internal implementation.
5.  **Layered responsibility:** Semantic planning, domain computation,
    rendering, and UI remain distinct concerns.
6.  **Evidence-based status:** Documentation distinguishes implemented,
    partial, planned, and unverified capabilities.
7.  **Replaceable implementation:** Internal algorithms and data
    structures may evolve while preserving the subsystem’s
    responsibility and external contracts.

## 3. Canonical subsystem ownership

| Subsystem       | Authoritative responsibility                                                                                                |
|-----------------|-----------------------------------------------------------------------------------------------------------------------------|
| Aetheria Engine | Application-level orchestration, semantic interpretation, planning coordination, and lifecycle                              |
| Construction    | Semantic construction knowledge, construction representation, dependency planning, and translation into geometry operations |
| Forma           | Authoritative geometry representation and geometry operations                                                               |
| Rig             | Skeletons, rig controls, joint constraints, skin binding, and deformation                                                   |
| Motion          | Motion representation, evaluation, movement logic, and simulation orchestration                                             |
| Material Core   | Material representation, material evaluation, texture generation, and material processing                                   |
| Aetheria Render | GPU-facing scene preparation and visual rendering                                                                           |
| Aetheria Studio | User-facing authoring and production workflow                                                                               |

These ownership statements are architectural contracts. They do not
imply that all integrations are complete in the current codebase.

## 4. Conceptual data flow

``` text
User / AI Intent
       |
       v
Aetheria Engine
       |
       +----> Construction ----> Forma
       |
       +----> Motion ----------> Rig / Scene State
       |
       +----> Material Core
                    |
                    v
              Aetheria Render
                    |
                    v
              Aetheria Studio
```

This is a responsibility map, not a mandatory linear execution sequence.
Actual runtime scheduling may be asynchronous, iterative, or
scene-dependent.

## 5. Integration principles

- Construction describes what must be built and plans the required
  operations; Forma performs geometry operations.
- Motion describes and evaluates movement; Rig owns skeleton and
  deformation semantics.
- Material Core defines and processes material data; Render translates
  supported material data into GPU execution.
- Render consumes authoritative outputs from domain systems. It must not
  become a second geometry, rigging, motion, or material authoring
  kernel.
- Studio presents and coordinates workflows. UI technologies may change
  without changing domain ownership.
- Engine coordinates workflows but must not absorb every domain’s
  specialized computation.

## 6. Change control

A change is architectural when it changes any of the following:

- subsystem ownership;
- authoritative data model;
- dependency direction;
- cross-subsystem contract;
- responsibility for a core computation;
- the existence or removal of a domain subsystem.

Architectural changes require: 1. a written rationale; 2. affected
subsystem contracts to be identified; 3. migration and compatibility
implications; 4. updates to this document and affected subsystem
documents; 5. tests or validation appropriate to the changed contract.

Internal refactors, algorithm replacements, performance work, and file
reorganizations are not automatically architectural changes if contracts
and ownership remain intact.

## 7. Implementation status policy

Every implementation-specific statement must be classified where
relevant:

- **Implemented:** supported by current source code.
- **Partially implemented:** only part of the described behavior exists.
- **Planned:** an explicit future target, not current capability.
- **Unverified:** insufficient evidence to establish status.

Never describe a planned feature as implemented. Never infer runtime
quality from the existence of a type, module, or test alone.

## 8. Canonical documentation

- [Forma](FORMA.md)
- [Construction](CONSTRUCTION.md)
- [Rig](RIG.md)
- [Motion](MOTION.md)
- [Material Core](MATERIAL.md)
- [Render](RENDER.md)
- [Studio](STUDIO.md)

Each document owns the stable contract for its subsystem. Implementation
paths and API references are maintained as evolving references.

Current cross-kernel orchestration contracts (**Implemented**):

- Pure-CPU transactional geometry sessions live in `core/forma-lang/src/session.rs` (`FormaSession`, `new_sandboxed_forma_scene`, `eval_sandboxed_script`), while `core/aetheria-engine/src/engine/bridges/forma_bridge.rs::FormaSceneSession` acts as the official engine bridge preserving `MeshData` & `forma-print` adapters.
- Scene entity graphs linking Construction -> Forma -> Hullyeah -> BoneDry/RigCore -> Motion/Jolt/XPBD -> Material Core -> Render (`wgpu` / `Jolteon` CPU) / GLB without duplicating any domain kernel live in `core/aetheria-engine/src/engine/unified_scene.rs` (`UnifiedScene`, `SceneEntity`, `EvaluatedSceneFrame`, `CharacterActionSequence`) alongside `core/aetheria-engine/src/engine/compositional_kernel.rs` (`evaluate_compositional_scene`), `core/aetheria-engine/src/engine/style_pack.rs` (`StylePackCatalog`, `FaceLook`), and the thin Studio HTTP bridge `core/aetheria-engine/src/studio/unified_scene_bridge.rs` (`/api/studio/unified/{build,evaluate,render,pick,edit,export}`).
- Pure leaf GPU renderer (`core/aetheria-render`): holds **zero** internal domain-kernel dependencies (`forma-*`, `hullyeah-core`, `rig-*`, `motion-core`, `material-core`, `jolteon-*`, `gltf`) and consists solely of 7 Rust modules (`camera`, `gbuffer_pass`, `lib`, `mesh`, `oklab`, `render_settings`, `renderer`) + 7 WGSL shaders accepting render-ready `MeshData`, textures, `Camera3D`, and `NprV3Settings`.
- Adapter contracts (**Implemented**):
  - **Hullyeah conditioning:** `core/aetheria-engine/src/engine/bridges/hullyeah_bridge.rs` (`ConditioningOp`, `ConditioningProvenance`, `hullyeah_condition_forma_mesh`) preserves Forma ownership, UVs, normals, material slots, face tags, and auto-rebinds skin weights on topology change.
  - **BoneDry rigging & hygiene:** `core/rig-core/src/bonedry_bridge.rs` (`RigHygieneReport`, `lint_rig_with_bonedry`), `RigSystem::lint_hygiene()`, `core/aetheria-engine/src/engine/bridges/rig_core_bridge.rs`, and `bind_gvb` in `core/rig-lang/src/lib.rs` + `grammar/aetheria_rig.gbnf`.
  - **JoltPhysics & XPBD cloth (pure-Rust, WASM-safe):** `core/motion-core/src/jolt_physics.rs` (`JoltPhysicsSystem`, `JoltCharacterVirtual`, `JoltRagdoll`, `PhysicsAdapter`) and `core/motion-core/src/xpbd_softbody.rs` (`XpbdSoftBody`, `XpbdStrandParams`, `evaluate_xpbd_strand_chain`) provide rigid bodies, broadphase/narrowphase collision, sequential impulse solver, 5 joint constraints, ground-contact character physics, and authoritative cloth/strand simulation with zero C++ dependency and zero duplicate browser cloth solver.
  - **Jolteon spatial BVH4 & offline CPU renderer / visual oracle:** `core/aetheria-engine/src/engine/bridges/jolteon_bridge.rs` (`pick_meshes_with_jolteon_bvh`, `render_glb_bytes_offline_cpu_with_camera_and_bg`) exposed via `/api/studio/unified/pick` and `UnifiedScene::render_frame_with_backend(RenderBackend::JolteonCpu { .. })`.

### Coordinate System, Units, Transform Order & Time Conventions (**Implemented**)

- **Units:** Meters (`1.0` unit = `1.0 m`) across geometry, rigging, physics, cloth, and rendering.
- **Coordinate system & handedness:**
  - **Forma (`forma-core::PolyMesh`, `ConstructionIr`, `RigSkeleton`):** Right-handed **Z-up** (`+X` right, `+Y` forward, `+Z` up).
  - **Render (`aetheria-render::MeshData`, glTF 2.0 `.glb`, `RigRenderer`, `Jolteon`) & Physics (`JoltPhysicsSystem`, `XpbdSoftBody`):** Right-handed **Y-up** (`+X` right, `+Y` up, `+Z` forward).
  - Deterministic conversions `(x, y, z)_Zup -> (x, z, -y)_Yup` and inverse `(x, y, z)_Yup -> (x, -z, y)_Zup` occur strictly at explicit bridge boundaries (`forma_bridge`, `rig_core_bridge`, `unified_scene`).
- **Transform order & normals:** Column-major `glam::Mat4` with TRS composition (`scale -> quaternion rotate -> translate`); non-uniform normal transforms use exact 3×3 cofactor matrices (`normal_matrix_3x3` in WGSL shaders).
- **Time & determinism:** Continuous timeline seconds (`f32`), deterministic fixed-timestep physics (`dt = 1/60 s`), and non-mutating pose evaluation (`RigSystem::evaluate(&self)`) so forward/backward scrubbing never accumulates transform or driver offsets.

## 9. Non-goals

This document does not prescribe: - a permanent programming language or
framework; - a fixed directory layout; - specific algorithms where
multiple implementations may satisfy the contract; - performance or
visual-quality claims without benchmarks; - a guarantee that current
code already conforms to the target architecture.

## 10. Governing rule

When source code and documentation disagree, do not silently assume
either is correct. Record the discrepancy, establish the current
implementation from evidence, and resolve the architectural question
through an explicit decision. Update implementation references without
casually weakening the stable contract.
