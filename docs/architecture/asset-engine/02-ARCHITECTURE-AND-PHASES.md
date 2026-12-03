# Target Arsitektur, Fase Implementasi, dan Constraint

# Part 2 — Target architecture

Improve the existing system toward this logical architecture. Reuse current modules where appropriate; do not create duplicate registries or parallel asset models.

```text
User
  ↓
Connected LLM (Gemini / OpenAI / other configured provider)
  ↓
Aetheria AI Creative Interface
  ↓
Structured Intent / Operation JSON
  ↓
Schema Validation + Semantic Validation
  ↓
Task Planner / Operation Graph
  ↓
Capability Registry
  ↓
Native Aetheria Engines
  ├── Image Processing
  ├── 2D Drawing and Compositing
  ├── Raster / Vector Editing
  ├── Pixel and Sprite Processing
  ├── Asset / Layer / Timeline
  ├── Geometry and Mesh Processing
  ├── Character Construction
  ├── Rigging and Animation
  └── Import / Export
  ↓
Validation + Visual QA + Feedback
  ↓
Unified Asset / Scene Store
  ↓
Aetheria Studio UI, Preview, and Export
```

This is a logical architecture, not an instruction to create one giant module. Preserve clear module boundaries and existing project conventions.

## Core design principles

1. **Intent over generated source code**  
   For normal creative tasks, the LLM should return structured intent and operations, not a large block of custom JavaScript/Rust/Python that implements the drawing or geometry from scratch.

2. **Capabilities over style presets**  
   Do not hardcode a closed list of styles such as anime, realistic, cartoon, watercolor, or low-poly as the foundation. The LLM should describe visual characteristics freely. The engine exposes composable capabilities such as paths, curves, strokes, fills, masks, materials, geometry, transforms, and lighting.

3. **One coherent asset model**  
   A processed image, vector drawing, sprite, 3D mesh, and character should have consistent identity, metadata, provenance, and lifecycle semantics where appropriate. Do not force all media into an unsuitable identical representation.

4. **Non-destructive operations**  
   Prefer operations that preserve source assets and create editable derived assets or operation history. Make destructive behavior explicit.

5. **Composable operations**  
   A workflow should be able to connect image import → background removal → segmentation → palette processing → vectorization → layer assembly → export without bespoke glue code for every combination.

6. **Native-first, provider-optional**  
   Aetheria owns its asset document, processing, scene, and editing. External models can provide optional generated content or difficult inference tasks, but should be adapters behind explicit interfaces.

7. **Inspectable results**  
   Every operation should return structured output: status, warnings, asset IDs, paths/URIs where appropriate, dimensions, metadata, provenance, and suggested next actions.

8. **Backward compatibility**  
   Preserve existing project files, API contracts, MCP clients, tool names, and asset formats wherever feasible. Use migrations and compatibility adapters when necessary.

---

# Part 3 — Implementation work

Implement in small, testable phases. Before each phase, identify existing code to reuse and files that will change. Avoid broad rewrites.

## Phase 1 — Unify the asset document and operation contracts

First determine whether the current asset manifest, registry, scene asset store, and project document already provide these functions. Extend rather than duplicate.

Establish or improve:

- Stable asset ID.
- Asset kind/media type.
- Source/original asset relationship.
- Version/revision and provenance.
- Dimensions, bounds, color mode, alpha/transparency, frame count, and other relevant metadata.
- Layer/group relationships where supported.
- Workspace/project ownership.
- Operation history or derivation graph.
- Validation state and warnings.
- References to external model/provider outputs when applicable.

Define a versioned, validated operation contract for engine actions. An operation should include, where applicable:

- `operationId`
- `schemaVersion`
- `operation`
- `inputAssetIds`
- `parameters`
- `output`
- `preserveSource`
- `metadata`

Use the repository's established naming conventions and serialization format. Do not force these exact field names if the existing architecture has a better compatible convention.

Ensure all operation outputs are registered consistently and can be found again by the UI and AI.

## Phase 2 — Make image processing composable

Build on existing image-processing code. Do not rewrite working algorithms just to create a new abstraction.

Provide reusable operations for:

- Import/decode and normalization.
- Background removal/matting.
- Alpha cleanup and edge refinement.
- Region/connected-component extraction.
- Cutout extraction and atlas/sheet creation.
- Palette extraction and quantization.
- Pinned/excluded palette editing.
- Grid detection and snapping.
- Raster-to-vector conversion.
- Resize/resample and format conversion.
- Preview and quality metrics.

Requirements:

- Every operation validates parameters and input dimensions.
- Preserve original input unless explicitly requested otherwise.
- Return structured warnings when confidence is low or assumptions are used.
- Support batch operations where it makes sense.
- Provide preview/preview metadata before committing expensive or destructive changes.
- Ensure transparent edges do not acquire halos or unwanted background colors.
- Add regression tests for difficult alpha, palette, and segmentation cases.

Do not advertise automatic semantic object segmentation if the implementation only performs color keying or connected-component extraction. Make algorithm limitations explicit in capability descriptions.

## Phase 3 — Provide a general 2D drawing and compositing foundation

Audit the current renderer/editor first. If primitive editing APIs are missing, introduce a minimal reusable set of engine operations rather than a large editor rewrite.

Potential primitives:

- Create document/canvas.
- Create/delete/reorder layers and groups.
- Add path, line, polygon, ellipse, rectangle, text, and image objects.
- Set path points, stroke, fill, opacity, transform, and blend/composite settings.
- Create/edit masks and clipping relationships.
- Apply transforms and filters.
- Import/export raster and vector formats.
- Create, duplicate, reorder, and edit animation frames.
- Inspect object/layer/document state.

The API must support both UI use and AI/MCP use. Do not implement a second drawing engine exclusively for MCP.

If a full feature is too large, implement a clearly scoped minimum viable primitive layer and document unsupported operations. Do not claim feature parity with a mature pixel-art editor unless it is genuinely implemented.

## Phase 4 — Make AI capability discovery and orchestration reliable

Create or improve a capability registry that exposes metadata, not internal source code.

Each capability description should contain:

- Stable capability ID and version.
- Human-readable name and concise purpose.
- Input and output schema.
- Parameters, defaults, constraints, and examples.
- Required engine/runtime dependencies.
- Supported media types.
- Whether it is native or an external adapter.
- Availability and resource requirements.
- Side effects and whether it modifies source assets.
- Known limitations.

The LLM should be able to:

1. Discover relevant capabilities.
2. Understand their input/output contracts.
3. Plan a multi-step operation graph.
4. Call operations in dependency order.
5. Inspect structured results.
6. Request previews or QA.
7. Correct parameters and retry safely.
8. Explain limitations to the user.

Do not send the entire capability catalog and all schemas on every turn if that causes excessive context. Implement relevant capability discovery or category-based filtering consistent with the existing tool architecture.

Avoid an explosion of one-off tools. Keep task-level convenience tools when useful, but implement them as compositions of shared engine operations.

## Phase 5 — Improve asset preview, review, and feedback

Ensure the UI can display:

- Original versus processed result.
- Transparent checkerboard preview.
- Extracted parts and their labels/bounds.
- Palette before and after.
- Vector outline preview.
- Layer/frame hierarchy where available.
- 3D mesh preview and metadata.
- Warnings and confidence.
- Operation history and derived asset relationships.

Where visual comparison is useful, provide before/after or candidate comparison. Do not add a scoring system unless its score is meaningful, documented, and tested.

The AI should receive enough structured inspection data to make useful corrections without needing to guess from filenames.

## Phase 6 — Separate native engines from external providers

Refactor only as needed to establish clear interfaces.

Examples:

- Native image processing interface.
- Optional image-generation provider adapter.
- Native geometry/mesh processing interface.
- Optional image-to-3D provider adapter.
- Native asset storage and scene ownership.

Provider unavailability must not disable native editing, compositing, asset management, or procedural geometry.

Do not silently route a supposedly native operation to an external paid service. Make provider use explicit in operation metadata and user-facing results.

Do not remove Gemini/OpenAI or existing sidecar support. Keep provider configuration and credentials secure.

---

# Part 5 — Engineering constraints

- Follow existing Rust, TypeScript, and project conventions.
- Inspect workspace manifests and dependency versions before adding dependencies.
- Prefer existing libraries and utilities where suitable.
- Avoid introducing heavyweight dependencies without a measured need.
- Keep browser-first/runtime constraints intact where they apply.
- Do not introduce Remotion.
- Do not introduce a second independent asset pipeline.
- Do not make the system dependent on a single external model provider.
- Do not replace working algorithms without benchmarks or test evidence.
- Avoid unnecessary renames and public API breaks.
- Add migrations for persisted schema changes.
- Keep CPU-heavy image operations off async runtime threads.
- Apply explicit memory/dimension limits to image processing.
- Ensure filesystem operations remain workspace-isolated.
- Keep MCP permissions and scope restrictions intact.
- Never expose provider API keys in logs, tool outputs, or frontend payloads.
- Do not claim visual quality improvements without representative before/after tests.

