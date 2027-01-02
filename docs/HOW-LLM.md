# How LLM & Agents Operate in Aetheria (`HOW-LLM`)

**Document type:** Canonical LLM & Agent execution contract  
**Status:** Foundational  
**Scope:** Both Aetheria’s in-app Production Agent (`core/llm-runtime`) and repository Coding Agents (`AGENTS.md`).

---

## 1. Purpose

Keep every LLM session deterministic, single-path, and faithful to Aetheria’s architecture so the model never drifts into legacy 2D HTML/Three.js workarounds, competing engines, fake placeholders, or unverified edits.

---

## 2. Canonical Production Loop (In-App Agent)

Every 3D production task must follow one fixed causal path:

```text
User Instruction
  -> Understanding & Planning (`rig_studio(action: "describe", ...)` when specs are unknown)
  -> Declarative IR Authoring (`ConstructionIr`, `Forma-Pipe`, `Rig-Pipe`, `Universal Motion IR`, `Material IR`)
  -> Single-Authority Execution (`UnifiedScene` via `rig_studio`, `universal_motion`, `film_audio`/`voicebox_speak`/`generate_smart_sfx`)
  -> Visual & Metric Evaluation (`forma_inspect`, rendered preview frames, `[CHECK]` diagnostics)
  -> Targeted Iteration (`forma_tx`, scene edits, `snapshot`)
  -> Final Export (`render_video` / `unified_render_video` only when requested)
```

### Mandatory Declarative Contracts (`grammar/`)

| Stage | Contract / Schema | Grammar | Primary Tool |
|---|---|---|---|
| Geometry & Assembly | `ConstructionIr` (`StrokeFx`, `SlashArc`, `ModifierOp::Stack`) / Forma-Pipe | [`grammar/forma_pipe.gbnf`](../grammar/forma_pipe.gbnf) | `rig_studio` (`universal_build`, `unified_character`, `forma_pipe`) |
| Rigging & Skinning | Rig-Pipe + `ShapeKeyBank` | [`grammar/aetheria_rig.gbnf`](../grammar/aetheria_rig.gbnf) | `rig_studio` (`unified_character`, `describe` topic `"capabilities"`) |
| Motion & Physics | `aetheria.universal-motion/v1` | [`grammar/aetheria_motion.gbnf`](../grammar/aetheria_motion.gbnf) | `universal_motion` (`validate`, `evaluate`, `edit_effects`, `apply`) |
| Materials & Style | `MaterialDocument` + `StylePack` | [`grammar/aetheria_material.gbnf`](../grammar/aetheria_material.gbnf) | `rig_studio` (`describe` topic `"styles"` / `"material"`) |
| Audio & Lip-Sync | `-14 LUFS` WAV, `.words.json`, `.levels.json` | N/A | `film_audio`, `voicebox_speak`, `generate_smart_sfx` |
| Video & Compositing | `UnifiedRenderVideoRequest` + `ShotSequencer` + `CompositorStack` | N/A | `render_video` / `rig_studio(unified_render_video)` |

---

## 3. Non-Negotiable Guardrails (Anti-Drift Rules)

1. **Never fabricate parallel engines or fallback geometry.** Do not emit inline triangle soup, hardcoded character templates, browser JS physics, or HTML/Canvas/Three.js/CDP video pipelines. Reject invalid inputs loudly with `[CHECK]` errors.
2. **Respect single-authority ownership.** If a defect belongs to geometry (`core/geometry`), conditioning (`core/conditioning`), rigging (`core/rigging`), motion (`core/motion`), material (`core/material`), CPU oracle (`core/render-cpu`), GPU rendering (`core/render-gpu`), audio (`core/audio`), or scene runtime (`core/scene-core`), route the fix strictly to that owner. New modules, concern groups, and crates must follow the creation checklist in [ARCHITECTURE.md](ARCHITECTURE.md) §3 (algorithms in `src/core/<group>/`, declarative facade in `src/lang/`, no loose files at `src/` root, public paths kept stable via re-export). See [ARCHITECTURE.md](ARCHITECTURE.md).
3. **Never skip validation before rendering.** Validate motion docs (`universal_motion(validate)`), check strict watertightness (`forma_pipe` `strict: true`), inspect previews/metrics before reporting success, and only invoke `render_video` when the user explicitly requests video/MP4 export.
4. **Preserve workspace isolation.** Never read or write outside the active workspace sandbox (`contains_path`, `resolve_isolated_path`). Keep `workspace/` and `benchmarks/` assets unbundled from the engine.
5. **Follow the Before-vs-After gate for kernel changes.** Coding agents upgrading core math or shaders must follow [ACCEPTANCE.md](ACCEPTANCE.md) (no `enhanced/` splits; direct human Before-vs-After validation on core patches).
6. **Verify with real execution, never guess.** Report only observed command outputs, file paths, and symbol names. If a check fails or is skipped, state it explicitly.
7. **Measurable constraint & reference-critic loop (no tolerance loosening).** Use `rig_studio(action: "describe", topic: "packs")` to discover data-driven constraint packs (`ConstraintPackCatalog`), or `rig_studio(action: "measure_reference", inputPath: ...)` to extract a `MeasureDoc` + compiled constraints (and optional `headSpec` for `GeometryIntent::ParametricSpec { builder: "head_form" }`) from a reference image. After `universal_build` or `unified_character`, if any item in `constraintResults` has `passed: false` (or `rig_studio(action: "critique_render", referencePath: ..., renderPath: ...)` reports `critic.passed: false`), read the structured errors (`measured`, `targetMin`, `targetMax`, `error`, `silhouetteIoU`, `sliceDeltas`, `landmarkErrors`, `hints`), modify the **shape/IR parameters or placement** (never loosen pack tolerances — pack locks reject loosening with `[CHECK]` warnings), and rebuild for at most **5 iterations**; if any failure remains after 5 iterations, report the measured numbers vs targets as-is.

---

## 4. Cross-References

- System prompt source: [`core/llm-runtime/src/session/prompt/default.txt`](../core/llm-runtime/src/session/prompt/default.txt)
- Coding agent rules: [`AGENTS.md`](../AGENTS.md)
- Subsystem contracts: [README.md](README.md), [ARCHITECTURE.md](ARCHITECTURE.md), [RUNTIME-AUTHORITY.md](RUNTIME-AUTHORITY.md), [STUDIO.md](STUDIO.md), [ACCEPTANCE.md](ACCEPTANCE.md)
