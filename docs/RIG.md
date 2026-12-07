# Rig — Character Structure and Deformation Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Rig

## 1. Purpose

Rig owns the structural and computational systems that connect a
character’s control structure to its deformable geometry. It defines
skeletons, joints, rig controls, constraints, skin binding, and
deformation evaluation.

Rig answers: **what is the character’s articulated structure, how is it
controlled, and how does that structure deform bound geometry?**

## 2. Stable responsibilities

Rig owns: - skeleton and joint representations; - hierarchy and
articulation relationships; - rig controls and drivers; - joint and rig
constraints; - skin binding and deformation weights; - deformation
algorithms and evaluation; - rig-level validation and diagnostics; -
interfaces for applying evaluated rig state to geometry and rendering.

Specific algorithms and data layouts may change.

## 3. Explicit non-responsibilities

Rig does not own: - high-level user intent interpretation; - semantic
construction planning; - general-purpose geometry construction; - motion
authoring intent or the overall motion timeline; - material authoring or
texture generation; - GPU rendering; - application UI.

Forma remains the geometry authority. Motion remains the motion
authority.

## 4. Relationship with Motion

Motion describes and evaluates intended movement over time, including
applicable constraints and simulation behavior.

Rig defines the articulated structure and evaluates how a pose/control
state affects joints and bound geometry.

The intended separation is: - Motion supplies or coordinates
time-varying movement and pose intent. - Rig resolves rig controls,
joint relationships, constraints, and deformation. - Render consumes the
resulting evaluated scene state.

The exact call direction, data contract, and scheduling must be verified
against the runtime implementation.

## 5. Relationship with Forma

Rig consumes or references geometry through explicit interfaces for
binding and deformation. It must not become an alternative geometry
kernel.

Deformation may update vertex positions or provide evaluated transforms,
but ownership, caching, and mutation rules must be explicit so that Rig
and Forma do not maintain conflicting authoritative geometry states.

## 6. Rig contract

Interfaces should make explicit, as applicable: - joint identity and
hierarchy; - local, parent, and world transform spaces; - rest and pose
state; - constraint inputs and outputs; - control and driver evaluation
order; - skinning method and weight semantics; - bind-space
conventions; - geometry reference and deformation output; - numerical
validity and failure behavior.

Coordinate conventions must be sourced from implementation and
documented explicitly.

## 7. Quality and validation

Rig validation should use representative articulated assets and include,
where supported: - hierarchy integrity; - constraint validity and
stability; - weight normalization and binding validity; - deformation
continuity; - joint-volume preservation; - twist behavior; - shoulder,
elbow, wrist, hip, knee, and finger articulation; - face or other
specialized rigs where supported; - performance under realistic
character complexity.

The presence of a skinning algorithm does not by itself establish
deformation quality.

## 8. Extensibility rules

New rig features should preserve a clear distinction between: - rig
structure and controls; - motion generation and scheduling; - geometry
construction; - final rendering.

Do not place core rigging mathematics in Render merely because Render
currently evaluates or displays the result.

## 9. Implementation reference — evolving

Maintain current: - rig crates and module paths; - skeleton, joint,
control, and constraint types; - binding and deformation
implementations; - supported skinning algorithms; - bridges to Motion,
Forma, and Render; - validation assets, tests, and known limitations.

Current **Implemented** modules & contracts:

- `core/rig-core` + `core/rig-lang`: pure-CPU arbitrary compositional rigging (`RigSystem`, `SkeletonDag`, DQS/LBS skinning, IK/aim/driver constraints).
- `RigSystem::evaluate(&self) -> Result<BTreeMap<String, BoneWorldPose>, String>` (`core/rig-core/src/rig_scene.rs`) is non-mutating and idempotent via transient skeleton cloning (`F1`), with `apply_bone_poses(&mut self, poses)` and `reset_pose(&mut self)` applying external Motion poses.
- `core/aetheria-render/src/rig_core_bridge.rs`: `build_skinned_mesh_data_with_poses` converts Forma Z-up positions to Aetheria Y-up, preserves split face-corner UVs, and recomputes welded smooth normals & `compute_uv_tangents` (`F12`); `eval_rig_pipe_to_render_meshes` evaluates `rig.evaluate()` once per frame (`F10`); `export_arbitrary_rig_glb_bytes` emits `TEXCOORD_0`, `TANGENT`, and glTF `materials` with sRGB->linear `baseColorFactor` (`F-26`).
- `core/aetheria-engine/src/studio/character_preview.rs`: `forma_auto_rig_scene_with_groups` wires explicit `ConstructionBuildResult::rig_groups` into bone binding inference.

## 10. Governing rule

**Rig owns articulation and deformation.** Motion determines how
movement evolves; Rig determines how the articulated structure and bound
geometry respond.
