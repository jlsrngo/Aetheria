# Forma — Geometry Kernel Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Forma

## 1. Purpose

Forma is Aetheria’s authoritative geometry subsystem. It owns the
representation, construction, modification, analysis, and validation of
geometric data.

Forma is a domain kernel, not the semantic system that decides what an
object means or the application layer that coordinates an entire
creative workflow.

## 2. Stable responsibilities

Forma is the sole authoritative owner within Aetheria for: - geometric
representations and geometry-level attributes; - mesh and surface
construction; - geometry operations and geometric transformations; -
topology-aware modification and repair; - geometry queries and spatial
acceleration structures; - geometry-level validation and quality
measurements; - geometry interchange at the kernel boundary.

The exact supported operation set is an implementation reference and may
evolve.

## 3. Explicit non-responsibilities

Forma does not own: - high-level semantic interpretation of user or AI
intent; - domain-specific object meaning and assembly planning; -
skeleton design, rig controls, or skinning policy; - motion intent,
animation scheduling, or character behavior; - material authoring
semantics and procedural material design; - GPU rendering and
application UI.

Other subsystems may request Forma operations through defined
interfaces. They must not create competing authoritative geometry
kernels.

## 4. Relationship with Construction

Construction determines what geometric result is needed, interprets
semantic components and relationships, and plans the operations.

Forma executes the geometry operations and owns the resulting geometry
data.

Construction may contain domain knowledge such as garment components,
product features, anatomical parts, or mechanical assemblies. That
knowledge does not authorize Construction to implement an independent
mesh kernel.

## 5. Relationship with Rig, Motion, Material, and Render

- Rig may reference or consume geometry for binding and deformation.
- Motion may request scene or object transformations and coordinate
  simulation outputs.
- Material Core may use geometry attributes, UVs, positions, and surface
  signals as inputs to material workflows.
- Render consumes geometry prepared through authoritative geometry
  interfaces.

Any mutation of authoritative geometry must have explicit ownership and
lifecycle semantics. Consumers must not maintain conflicting copies as
competing sources of truth.

## 6. Geometry contract

A geometry-facing interface should make explicit, as applicable: -
coordinate system and unit conventions; - topology and index validity; -
attribute semantics and interpolation; - normal and tangent
conventions; - UV channel conventions; - transform spaces; - ownership,
mutability, and lifetime; - error and validation behavior.

These conventions must be documented from actual implementation. They
must not be guessed or silently standardized by a consumer.

## 7. Quality and validation

Geometry correctness is not established merely because an operation
returns a mesh.

Validation should be selected according to the operation and asset
class. Relevant measures may include: - index and attribute validity; -
manifoldness and boundary analysis; - self-intersection checks where
supported; - normal consistency; - surface deviation and continuity; -
UV distortion and seam behavior; - geometric tolerance and dimensional
accuracy; - stability under repeated operations.

A validation result must state which checks ran and which were not
available.

## 8. Extensibility rules

New geometry capabilities should: 1. belong in Forma when they are
general geometry operations; 2. expose explicit inputs, outputs,
invariants, and failure modes; 3. include focused tests and
representative asset tests; 4. preserve compatibility where required; 5.
avoid duplicating existing kernel capabilities without a documented
reason.

A domain-specific planner may compose Forma operations but must not
quietly replace them.

## 9. Implementation reference — evolving

Maintain this section against the current repository: - current crate
and module paths; - public geometry types and operation interfaces; -
upstream version and commit pin; - Aetheria-specific patches and
overlays; - supported formats and interchange paths; - test and
benchmark locations.

These details may change without changing this contract.

## 10. Governing rule

**Forma owns geometry execution and geometry truth.** Higher-level
systems may describe, plan, constrain, or consume geometry, but they do
not establish a second authoritative geometry kernel.
