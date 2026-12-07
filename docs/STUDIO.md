# Aetheria Studio — Authoring and Production Environment Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Aetheria Studio

## 1. Purpose

Aetheria Studio is the user-facing environment for creating, inspecting,
editing, organizing, previewing, and exporting Aetheria projects.

It coordinates production workflows while relying on the domain
subsystems for authoritative computation.

## 2. Stable responsibilities

Studio owns: - application shell and user interaction; - project and
workspace workflows; - scene and asset browsing interfaces; - viewport
presentation and interaction; - timeline and authoring interfaces; -
editing workflows and user-facing controls; - preview, review, and
export workflows; - user preferences and application-level presentation
state.

The exact feature set depends on implementation and may evolve.

## 3. Explicit non-responsibilities

Studio does not own: - the authoritative geometry kernel; - semantic
construction planning; - skeleton and deformation algorithms; -
authoritative motion evaluation or physics runtime; - material semantics
or procedural material generation; - the renderer’s GPU execution
kernel.

Studio can expose controls for these systems and present their results,
but must not silently implement parallel authoritative versions.

## 4. UI technology independence

Studio may use web technologies, native frameworks, Tauri, React, HTML,
JavaScript, or other appropriate UI technologies.

The choice of UI technology does not change domain ownership.

A UI animation, preview, or interaction helper is not automatically the
authoritative Aetheria Motion runtime. A viewport helper is not a
geometry kernel. UI-side material controls are not Material Core.

## 5. Relationship with Engine and domain systems

- Engine coordinates application-level intent and workflows.
- Studio presents user actions and results and invokes supported
  application contracts.
- Construction, Forma, Rig, Motion, and Material Core remain
  authoritative for their respective domains.
- Render provides visual execution and viewport output.
- Studio coordinates save, preview, and export flows without duplicating
  domain semantics.

The actual integration mechanism must be documented from source.

## 6. Project and data lifecycle

Studio workflows should make explicit, where implemented: - project
identity and version; - asset references and ownership; - scene
save/load lifecycle; - dirty state and recovery; - undo/redo
boundaries; - background task and cancellation behavior; - preview
versus final-render settings; - export configuration and error
reporting.

Do not claim these features exist until confirmed in the implementation.

## 7. Quality and validation

Studio validation should include, where supported: - usability of core
authoring workflows; - project open/save reliability; - asset lifecycle
and missing-reference handling; - timeline and viewport
synchronization; - undo/redo correctness; - preview/final consistency; -
cancellation and error recovery; - export correctness and
reproducibility.

UI tests do not replace domain-level tests for Forma, Rig, Motion,
Material Core, or Render.

## 8. Extensibility rules

New UI workflows belong in Studio when they concern user interaction and
production orchestration.

When a workflow requires new authoritative domain behavior, implement
that behavior in the appropriate domain subsystem and expose a supported
contract to Studio.

## 9. Implementation reference — evolving

Maintain current: - application entry points and UI stack; - project and
scene management modules; - viewport and timeline implementation; -
Engine and Render integration; - asset, save/load, and export
workflows; - tests and known workflow limitations.

## 10. Governing rule

**Studio owns the production experience, not the domain engines.** It
provides the interface through which users control Aetheria’s
authoritative subsystems.
