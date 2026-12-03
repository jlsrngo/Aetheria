# Testing, Acceptance, Prosedur Kerja, dan Laporan

# Part 4 — Testing and acceptance criteria

Add unit, integration, and end-to-end tests using the repository's current test conventions.

At minimum, verify the following scenarios.

## Scenario 1 — Image cleanup

Input: a PNG with a solid background and a foreground object.

Expected:

- Input is preserved.
- Background removal produces valid alpha.
- Edge cleanup does not destroy the foreground.
- Output is registered as a derived asset.
- Preview and metadata are available.
- The result can be reopened.

## Scenario 2 — Image to separated parts

Input: a character sheet or image with multiple visually separated regions.

Expected:

- Extracted parts have stable IDs and bounds.
- Transparent PNG outputs are valid.
- Manifest and atlas are consistent.
- Low-confidence or ambiguous extraction is reported.
- User/AI can inspect and adjust the result.
- Do not claim semantic body-part recognition unless it is actually implemented.

## Scenario 3 — Pixel-art processing

Input: a non-pixel image.

Expected:

- Grid/pixel-size assumptions are inspectable.
- Palette reduction works within specified limits.
- Pinned and excluded colors behave correctly.
- Preview is available before finalizing.
- Output preserves transparency where applicable.
- The system clearly distinguishes pixelation from manual pixel editing.

## Scenario 4 — Raster to vector

Input: a simple high-contrast illustration.

Expected:

- Vector output is valid SVG.
- Paths are bounded and do not contain invalid coordinates.
- Output can be previewed and exported.
- Source remains unchanged.
- Test quality on noisy/complex images and report limitations.

## Scenario 5 — AI-controlled multi-operation workflow

Example intent:

"Remove the background from this character image, separate the visible body parts, prepare the parts for a 2.5D puppet, and show me a preview before rigging."

Expected:

- LLM discovers the required capabilities.
- Aetheria validates the operation plan.
- Processing occurs in the correct order.
- Each output is registered.
- Preview is returned.
- The AI can inspect and revise.
- Rigging does not begin without required user confirmation or sufficient confidence.

## Scenario 6 — Native operation without external provider

Disable or make unavailable all optional image-generation and image-to-3D providers.

Expected:

- Native import, image processing, drawing/editing primitives, asset registry, procedural geometry, and local export continue working.
- Provider-dependent operations fail clearly and gracefully.
- No hidden network call is made for a native operation.

## Scenario 7 — Security and resource limits

Test:

- Path traversal.
- Invalid and corrupt images.
- Oversized dimensions/files.
- Excessive frame counts.
- Malformed operation JSON.
- Unknown capability IDs.
- Invalid parameters and schema versions.
- Cancellation and worker failures.
- Temporary-file cleanup.

## Definition of done

A phase is complete only when:

- Implementation is connected to the real application workflow.
- Tests cover the new behavior and important failure cases.
- Existing tests continue passing.
- Existing project files remain readable.
- API/MCP schemas are documented and validated.
- No duplicate asset registry, document model, or rendering engine was introduced.
- UI and AI use the same underlying engine capability.
- Limitations are stated honestly.

Do not report a feature as complete just because a function or endpoint exists.


# Part 6 — Work procedure and reporting

Follow this sequence:

### Step 1: Baseline

- Check branch and latest commit.
- Check working tree; do not overwrite user changes.
- Identify build/test commands.
- Run relevant existing tests before changes when feasible.
- Record baseline failures separately from failures introduced by your changes.

### Step 2: Audit report

Create or update a Markdown report in an appropriate existing documentation location. Include:

- Capability matrix.
- Actual call paths.
- Missing integrations.
- Duplicate/overlapping abstractions.
- Risks and performance concerns.
- Prioritized roadmap.
- Evidence from source and tests.

### Step 3: Implementation plan

Break work into small phases with:
- Goal.
- Files/modules affected.
- Reusable existing code.
- Compatibility risks.
- Tests to add.
- Acceptance criteria.

Do not start a broad refactor before this plan is clear.

### Step 4: Implement incrementally

Implement one coherent phase at a time. After each phase:
- Format code.
- Run focused tests.
- Run broader relevant tests.
- Inspect diffs.
- Update documentation.
- Report any unresolved limitations.

### Step 5: Final verification

Run all feasible relevant checks. Report exact commands and outcomes. If a test could not be run, say why. Do not fabricate successful results.

---

# Final response required from the coding agent

At the end, provide:

1. **What was already present** before changes.
2. **What was missing or disconnected**.
3. **What you implemented**, with exact file paths.
4. **How the new flow works**, from AI intent to engine output.
5. **Tests run**, exact commands, pass/fail counts, and skipped tests.
6. **Performance/security considerations**.
7. **Remaining limitations**, clearly separated from completed work.
8. **Recommended next phase**, based on evidence.

Prioritize a coherent, reusable creative engine over adding a long list of disconnected features.

The central acceptance test is:

> An LLM should be able to describe a creative result in structured intent, discover and compose Aetheria's capabilities, operate the same native engines as the UI, inspect the resulting editable asset, and iteratively improve it — without having to write the entire implementation code and without requiring an external generative model for every operation.
