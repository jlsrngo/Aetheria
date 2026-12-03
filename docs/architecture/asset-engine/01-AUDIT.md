# Audit Wajib Sebelum Implementasi

# Part 1 — Required audit before implementation



Do not start by adding code. First establish what is already implemented and what is missing.



For each capability below, classify it as:



1. **Implemented and integrated** — real implementation is reachable through the product workflow.

2. **Implemented but isolated** — code exists but is not connected to the normal AI/UI/workflow path.

3. **Partial** — some functionality exists, but important expected behavior is missing.

4. **External adapter only** — Aetheria delegates the core operation to an external provider/service.

5. **Missing** — no meaningful implementation found.

6. **Broken or unverified** — implementation exists but tests/runtime evidence do not establish that it works.



Provide evidence: exact file paths, symbols, callers, API/tool names, relevant tests, and concrete gaps. Do not infer a capability from a filename, comment, README, or type name alone.



## Audit A — Image processing and conversion



Inspect and verify:



- Image import and decoding.

- Background removal and transparency/matte generation.

- Object/region segmentation and cutout extraction.

- Alpha-edge cleanup, de-spill, padding, and contour handling.

- Palette extraction, quantization, pinned colors, excluded colors, and palette editing.

- Pixel/grid detection and grid snapping.

- Raster-to-vector conversion and SVG editing/export.

- Candidate generation, result comparison, confidence/scoring, and user selection.

- Image resize/resample and quality controls.

- Whether the operations can be composed into reusable workflows rather than invoked only through one-off endpoints.



Important distinction: do not claim that Aetheria has a complete pixel-art editor merely because it has palette quantization or grid snapping. Verify actual pixel-level editing, preview, undo/redo, layer integration, and export behavior.



## Audit B — Asset model and editing experience



Inspect:



- Asset registry and metadata.

- Asset identity, stable IDs, provenance, source references, hashes, versions, and dependency tracking.

- Raster, vector, sprite, animation, audio, and 3D asset representation.

- Layers, groups, masks, clipping, transforms, blend/composite operations, and visibility/locking.

- Frame/timeline representation and animation editing.

- Non-destructive editing and operation history.

- Undo/redo and reproducibility.

- Asset preview, thumbnails, inspection, and validation.

- Import/export and round-trip preservation.



Identify whether Aetheria has a coherent editable asset/document model or only a collection of processing outputs and metadata records.



## Audit C — AI control and MCP



Trace the complete path:



`User request → selected LLM/provider → tool discovery/catalog → MCP or native tool call → validation → planner/router → engine operation → result/asset registration → response to user`



Verify:



- Which creative capabilities are actually exposed to LLMs.

- Whether tool schemas are clear and sufficient for reliable calls.

- Whether AI can discover capabilities dynamically.

- Whether the LLM can compose primitive operations.

- Whether operations return stable asset IDs and structured results.

- Whether the AI can inspect the result and iteratively correct it.

- Whether scope/profile restrictions accidentally hide required tools.

- Whether tool aliases, duplicate tools, or overly specialized tools make capability discovery confusing.

- Whether MCP exposes a coherent set of primitives or only high-level task-specific endpoints.

- Whether the AI can operate the same engine functions available to the UI.



Do not expose arbitrary filesystem, shell, or unrestricted code execution as a substitute for a proper creative API.



## Audit D — Native generation and 3D



Verify the difference between native operations and provider adapters.



Inspect:



- `generate_image` and all provider routing.

- `image_to_3d` and external sidecar requirements.

- Mesh import, validation, cleanup, remeshing, decimation, normals, UVs, materials, and export.

- Procedural geometry and character construction.

- Rigging, skinning, animation, and scene integration.

- What Aetheria can create or modify without calling a remote model or sidecar.

- Failure handling when optional providers are unavailable.



Do not attempt to train or embed a large generative model as part of this task. Do not remove existing provider integrations. The goal is to make native capabilities strong and provider adapters optional and cleanly separated.



## Audit E — Quality, reliability, and security



Inspect:



- Input validation and schema versioning.

- Workspace/path isolation and traversal protections.

- File size, image dimension, memory, CPU, and GPU limits.

- Async/blocking work separation.

- Cancellation, progress reporting, and timeouts.

- Deterministic outputs where possible.

- Error messages and recovery behavior.

- Resource cleanup and temporary-file handling.

- Tests for malformed images, large images, transparency edge cases, empty output, and unsupported formats.

- Whether generated outputs can be reopened and edited.



Produce a concise audit report and a prioritized implementation plan before making changes.



---
