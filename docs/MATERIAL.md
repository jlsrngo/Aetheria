# Material Core — Material and Texture Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Material Core

## 1. Purpose

Material Core is Aetheria’s authoritative subsystem for material
semantics and material/texture processing. It defines material data,
evaluates material descriptions, generates or processes texture data,
and prepares material outputs for downstream rendering.

It answers: **what is the surface made to look and behave like, and what
material data is required to represent it?**

## 2. Stable responsibilities

Material Core owns: - material vocabulary, representation, and semantic
rules; - material graph or equivalent evaluation model; - procedural
material and texture generation; - texture baking and material
processing; - material-related masks and painting workflows at the
domain level; - material map semantics and conventions; - material
validation, serialization, and interchange contracts.

Specific graph models, generators, map sets, and algorithms may evolve.

## 3. Explicit non-responsibilities

Material Core does not own: - geometry construction and topology; -
skeleton or deformation systems; - motion evaluation; - GPU rendering
execution; - Studio UI and application orchestration.

Forma owns geometry. Rig owns deformation. Motion owns movement. Render
owns GPU execution.

## 4. Material contract

Material interfaces should explicitly define, as applicable: - material
identity and parameters; - shader or surface model semantics; - texture
slots and map meaning; - color space and value ranges; - UV channel and
coordinate assumptions; - tangent-space and normal-map conventions; -
texture resolution and mip behavior; - alpha and transparency
semantics; - units and physical parameter conventions; - serialization
and version compatibility.

Never infer conventions from a filename or visual appearance alone.
Document them from the actual implementation and interchange
specification.

## 5. Relationship with Forma

Material Core may consume geometry-derived data such as UVs, normals,
positions, identifiers, and surface signals. Forma remains authoritative
for geometry and geometry attributes.

Material Core may associate material assignments with geometry faces or
components through explicit identifiers, but it must not create a
parallel geometry representation.

## 6. Relationship with Render

Material Core defines and processes material data. Render maps supported
material contracts to GPU resources, shaders, and rendering passes.

Render may have GPU-specific representations or caches, but these are
execution representations, not competing authoring sources of truth.

Unsupported material features must be reported or handled through
documented fallback behavior rather than silently misrepresented.

## 7. Quality and validation

Material validation should include, where supported: - graph and
parameter validity; - texture channel and color-space correctness; - UV
and tangent-space compatibility; - normal-map orientation and mip
correctness; - alpha and transparency behavior; - texture seam and
dilation behavior; - baking consistency; - interchange round-trip
preservation; - renderer parity for supported material features.

A valid material data structure does not prove visual correctness in the
renderer.

## 8. Extensibility rules

New material features should define their semantics independently of a
particular renderer implementation. Renderer-specific limitations belong
in the Render integration contract.

Do not duplicate material authoring or procedural generation inside
Render.

## 9. Implementation reference — evolving

Maintain current: - Material Core crates and module paths; - grammar,
IR, evaluator, and graph model; - procedural generators and baking
pipeline; - map types and conventions; - painting and smart-mask
integrations; - serialization and GLB/sidecar paths; - Render
integration and regression tests.

Current **Implemented** modules & contracts:

- `core/material-core` (`ir.rs`, `evaluator.rs`, `bake.rs`, `pack.rs`, `presets.rs`) + `core/material-lang` (`SPEC_MATERIAL_GBNF`, `eval_material_doc`, `resolve_binding`, `load_sidecar_material_system`).
- `core/aetheria-engine/src/engine/unified_scene.rs::UnifiedScene::bake_materials` triggers `forma_core::uv::unwrap_lscm` on missing part UVs and bakes Material Core `albedo`/`normal`/`orm`/`emissive` textures into GPU `RigRenderer` via `DrawItem`; `engine/compositional_kernel.rs` exposes `material_gbnf` and consumes `material_doc` (`F9`).
- Resolved Material/PBR integration fixes: `F-03` (omit redundant `opacity_png` when `albedo_png` already carries alpha in `character_preview.rs`), `F-05` (alpha blend on untextured low-alpha Forma parts in `character_preview.rs`), `F-10` (support `outputPaths` + `contains_path` check in `rig_studio.rs::forma_resolve_material_system`), `F-11` (sync combined procedural+raytraced AO into `ao_map` & `orm` in `forma_texture_painter.rs`), `F-19` (respect `has_explicit_pbr_factors` alongside MToon `shade_color` in `gltf_actor.rs`), and `F-25` (sRGB->linear fallback `base_color` in `forma_texture_painter.rs`).

## 10. Governing rule

**Material Core owns material meaning and material processing; Render
owns GPU execution of supported material outputs.**
