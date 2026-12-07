# Aetheria Render — Rendering Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Aetheria Render

## 1. Purpose

Aetheria Render is the authoritative visual execution subsystem. It
prepares scene data for GPU execution and produces rendered images from
geometry, transforms, deformation, materials, lighting, and camera
state.

It answers: **how is the evaluated scene converted into the final visual
result?**

## 2. Stable responsibilities

Render owns: - render-scene ingestion and preparation; - GPU resource
representation and lifecycle; - rendering passes and frame execution; -
camera and lighting execution; - visibility, depth, shading, and
compositing operations within the renderer; - GPU-facing geometry,
deformation, and material consumption; - renderer diagnostics and visual
validation.

Specific APIs, graphics backends, pass structures, and shader
implementations may evolve.

## 3. Explicit non-responsibilities

Render does not own: - semantic object construction planning; -
authoritative geometry construction; - skeleton authoring or rig
semantics; - authoritative motion grammar or runtime; - material
authoring semantics and procedural material generation; - Studio’s
user-facing workflow.

Render may contain adapters and GPU representations, but not competing
domain kernels.

## 4. Input contracts

Render consumes evaluated outputs from domain systems. Interfaces should
define, as applicable: - scene identity and object lifetime; - geometry
and attribute formats; - coordinate and unit conventions; - object,
world, view, and projection spaces; - evaluated transforms and
deformation data; - material parameters and texture resources; -
lighting and camera state; - visibility and render-layer state; -
synchronization and resource ownership.

The actual supported contract must be documented from source and tests.

## 5. Domain integration

- Forma provides authoritative geometry data.
- Rig provides or participates in evaluated deformation output.
- Motion provides evaluated movement and scene state, often through Rig
  or scene transforms.
- Material Core provides material semantics and processed material data.
- Engine and Studio coordinate scene lifecycle and user workflows.

Render should consume these outputs through explicit adapters and stable
contracts.

## 6. Renderer-specific representations

GPU buffers, bind groups, textures, shader structures, caches, and
render graphs are legitimate renderer-owned execution representations.

They must remain derived from authoritative domain data. They must not
become independent authoring truth for geometry, rig, motion, or
materials.

## 7. Quality and validation

Rendering validation should include, where supported: - correctness of
asset ingestion; - geometry and attribute preservation; - normal and
tangent behavior; - material and texture parity; - transparency and
alpha handling; - lighting and shadow correctness; - deformation and
animation integration; - deterministic image regression where
practical; - GPU resource lifecycle and error handling; - performance on
representative scenes.

Unit tests of material or scene contracts do not replace image-based
visual regression.

## 8. Extensibility rules

New rendering features belong in Render when they concern visual
execution, GPU resource handling, or render-pass behavior.

If a feature changes geometry semantics, motion meaning, rig behavior,
or material authoring semantics, its authoritative implementation
belongs in the corresponding domain subsystem.

## 9. Implementation reference — evolving

Maintain current: - renderer crate and module paths; - graphics backend
and device lifecycle; - scene ingestion and asset adapters; - render
passes and shader interfaces; - geometry, Rig, Motion, and Material
integration; - supported formats and sidecar behavior; - visual
regression tests and benchmarks.

## 10. Governing rule

**Render owns visual execution, not the upstream meaning of the scene.**
It renders authoritative domain outputs and may maintain derived GPU
representations for that purpose.
