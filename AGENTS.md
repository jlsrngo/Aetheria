# AGENTS.md

General rules for AI agents (and humans) working in this repository (**Windows-first: native GPUI (`ui/`) + Rust + Native 6-Engine 3D Animation Production Engine**). If any rule conflicts with the reality in the codebase, **stop and report** — do not make silent choices and do not fabricate contents of files that do not exist.

---

## 1. General Working Principles

1. **Think first.** State assumptions. If there are multiple interpretations or mismatches with the existing setup, surface them — do not choose silently. Mention simpler solutions when available.
2. **Simple & surgical.** Write the minimum code needed to solve the problem. Touch only what is necessary; do not refactor or delete legacy code/comments/`any` outside the request (just report them). Every diff line must be traceable to the request.
3. **Goal-oriented & evidence-backed.** Reproduce a bug before fixing it; verify criteria through real tests (without mocking the modified layer) before claiming completion.
4. **Workspace isolation (mandatory).** The Engine/IDE must remain strictly isolated from the user's `workspace/` via `contains_path` & `resolve_isolated_path`; never statically bundle `workspace/` or `benchmarks/` assets into the engine build.
5. **Module documents are approval-gated (mandatory).** The module-layout rules in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) §3 (creation checklist + layout convention) and the routing / "Adding a new module" sections of the domain contracts (`docs/{GEOMETRY,CONSTRUCTION,RIG,MOTION,MATERIAL,RENDER,STUDIO}.md`) must **never** be edited on an agent's own initiative — only on explicit user request or user approval. Changing placement rules, concern-group names, or the decision ladder always needs approval first; purely mechanical path sync inside those docs is allowed only as part of a user-requested/approved move.
6. **Strictly No Comments in Code (mandatory).** **FORBIDDEN** to write comments (`//`, `/* ... */`, `///`, `//!`, `{/* ... */}`) in any application code (`core/**`, `ui/**`), **except** `// SAFETY:` comments directly documenting `unsafe` blocks (`clippy::undocumented_unsafe_blocks`).

---

## 2. Efficient Execution Rules (Mandatory)

1. **1 task = focused batch (1–2 topics).** Split large cross-crate/cross-area tasks into sequential sub-topics verified individually (`cargo test -p <crate>` + `vitest`), rather than piling up broad changes before testing.
2. **Preflight before full gate.** Run `cargo check --workspace --tests` (~15s, without linking) before calling `npm run test:fast` so cross-crate test compile errors are caught immediately.
3. **Do not waste build/cache time:**
   - **Forbidden** to use `--release` (`start`, `cargo --release`) for dev or E2E; use `npm run build:engine` / `dev:engine` / `build:ui`.
   - **Freeze the tree** (`core/`, `ui/`, `Cargo.toml`) while `cargo`/`build:engine` is running, and **never run two Cargo commands concurrently** (`target/.cargo-lock`).
   - **Do not touch `Cargo.toml`** without a task-specific reason (invalidates the entire Rust dependency cache).
   - **Avoid cold `git worktree` rebuilds** purely for investigation; inspect commit history (`git show`/`git log`) first.
   - Run `npm run test:fast` (or `-- --allow-dirty`) **1× at the end** on a frozen tree.
4. **Parallel multi-agent collaboration (mandatory isolation):** When 2+ agents run concurrently, each agent must use a separate `git worktree` + branch with *disjoint* file ownership (no overlap, `Cargo.toml` frozen), separate or non-conflicting Cargo cache (`target/.cargo-lock`), and non-overlapping live E2E port turns (`4196`/`5173`) — merge to `main` then run `npm run test:fast` 1× at the end.
5. **Pinned toolchain & cross-platform build/oracle (Windows-first + Linux CI):**
   - Rust is pinned to **`1.100.0`** in [`rust-toolchain.toml`](rust-toolchain.toml) (`components = ["clippy", "rustfmt"]`) and `rust-version = "1.100"` in [`Cargo.toml`](Cargo.toml). CI uses `dtolnay/rust-toolchain@master` so it always reads `rust-toolchain.toml`.
   - Windows & Linux preflight: `cargo check --workspace --tests` (Linux requires GPUI/Vulkan dev libs plus `mesa-vulkan-drivers libvulkan1` for `lvp_icd.json`).
   - Cross-platform Blender 5.3.1 (`6dba84d904e6`) provisioning & oracle runner: `node scripts/ensure-blender-bin.mjs --install` and `node scripts/run-oracle.mjs <audio|geometry|grease_pencil|physics|rigging|rendering|shading|all>`.

---

## 3. Development Direction & References

* **Documentation index:** [`docs/README.md`](docs/README.md)
* **Canonical architecture contracts (MUST read before modifying any subsystem):** [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md), [`docs/RUNTIME-AUTHORITY.md`](docs/RUNTIME-AUTHORITY.md), [`docs/PROJECT-VISION.md`](docs/PROJECT-VISION.md), [`docs/HOW-LLM.md`](docs/HOW-LLM.md), plus domain contracts [`docs/GEOMETRY.md`](docs/GEOMETRY.md), [`docs/CONSTRUCTION.md`](docs/CONSTRUCTION.md), [`docs/RIG.md`](docs/RIG.md), [`docs/MOTION.md`](docs/MOTION.md), [`docs/MATERIAL.md`](docs/MATERIAL.md), [`docs/RENDER.md`](docs/RENDER.md), [`docs/STUDIO.md`](docs/STUDIO.md).
* **Fix-at-the-owner rule (MANDATORY):** Whenever quality, topology, rigging, physics, shading, audio, or rendering needs improvement, **implement the fix or feature directly in its authoritative owning crate** (see routing table in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) §3). **Forbidden** to create a parallel generator, second solver, fallback character template, or competing engine outside the owner.
* **Module / crate creation (MANDATORY):** New files, concern groups (`src/core/<group>/`), `lang/` facades, and new crates must follow the creation checklist in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) §3 — algorithms in `src/core/<group>/`, declarative grammar only in `src/lang/`, no loose modules at a crate `src/` root, public paths kept stable via re-export, docs updated in the same change. One feature per file is the norm: each node kind, field family, operator, modifier, brush, or sculpt mode lives in its own `snake_case.rs` in its concern folder (central enum/registry + dispatch only in the folder `mod.rs` or graph module, feature evaluation and in-file tests in the feature file); split multi-feature accumulator files along existing seams instead of growing them further. That checklist and the per-domain "Adding a new module" sections are themselves approval-gated (§1 rule 5): do not rewrite them without explicit user request or approval.
* **Geometry (MANDATORY):** [`docs/GEOMETRY.md`](docs/GEOMETRY.md)
  - All 3D modeling capability improvements (organic modeling, advanced surface construction, Boolean, declarative sculpting, deformation, procedural geometry, modifiers, stroke FX, topology management) **must** be developed inside `core/geometry` (following [`docs/ACCEPTANCE.md`](docs/ACCEPTANCE.md); no new `enhanced/` splits). Mesh repair/remesh/UV packing belongs in `core/conditioning`; BVH/offline CPU oracle belongs in `core/render-cpu`.
  - **Forbidden** to create an alternative geometry engine, parallel modeling system, separate mesh generator outside `core/geometry`, or add a new LLM.
  - LLM ↔ Geometry communication, **Forma-Pipe**, **Forma-Lang**, **GBNF grammar**, and transactional execution mechanisms remain **unchanged**.
* **Construction (MANDATORY):** [`docs/CONSTRUCTION.md`](docs/CONSTRUCTION.md)
  - Construction (`core/scene-core/src/construction/`) plans semantic meaning/components/dependencies; `core/geometry` executes geometry operations. Forbidden to build a second mesh kernel or hardcoded fallback character in Construction.
* **Motion (MANDATORY):** [`docs/MOTION.md`](docs/MOTION.md)
  - `core/motion` forms the Motion & Physics Kernel (Grammar/IR, Motion Kernel, JoltPhysics, XPBD cloth/strands, secondary springs, Simulation World).
  - Universal Motion JSON & `grammar/aetheria_motion.gbnf` serve as the LLM communication contract; the renderer does not compute physics; ownership boundaries between Geometry (`core/geometry`), Rig (`core/rigging`), and Motion (`core/motion`) must be preserved.
* **Rig (MANDATORY):** [`docs/RIG.md`](docs/RIG.md)
  - `core/rigging` + `grammar/aetheria_rig.gbnf` form the Arbitrary Compositional Rigging, IK, Skinning, Shape-Key & Quality-Metrics Kernel (pure CPU, free from humanoid preset lock-in, fully transactional, DQS/LBS directly onto `geometry::PolyMesh`).
  - Generic rigging/IK/skinning math must not be mixed with GPU code in `core/render-gpu`.
* **Material (MANDATORY):** [`docs/MATERIAL.md`](docs/MATERIAL.md)
  - `core/material` + `grammar/aetheria_material.gbnf` form the Material & Texture Synthesis Kernel (Material IR DAG, 3D geometry-aware baker using `geometry::core::surface_signals`, object-noun-free JSON presets, and transactional selectors).
* **Render (MANDATORY):** [`docs/RENDER.md`](docs/RENDER.md)
  - `core/render-gpu` is the sole pure-leaf GPU renderer (`wgpu` + WGSL, zero internal domain-kernel dependencies; priority #1 **Smooth Anime Film akin to Genshin**, followed by Stylized 3D & Semi-Realistic) — forbidden to add a second renderer or compute physics/geometry/rigging inside the renderer.
* **Studio, Agent Runtime & Audio/Export (MANDATORY):** [`docs/STUDIO.md`](docs/STUDIO.md)
  - Studio (`ui/` + `core/studio-host/src/studio/`) is the authoring/production environment; `core/audio/` owns TTS/SFX audio; `core/scene-core/src/video_export.rs` owns native FFmpeg MP4/AAC export; `core/llm-runtime/src/{session,tool,mcp}/` own the Agent Runtime. Studio must never become a parallel domain kernel or reintroduce retired 2D HTML/Chrome-CDP/document-sidecar paths.

---

## 4. Closing Report (Mandatory Format)

```
Status: Complete | Partially Complete | Blocked
Changed: <1–2 sentences>
Verified: <command -> result>
E2E: <scenario -> result, tested commit> | not applicable — <reason>
Not verified: <what + reason> | none
Out-of-scope findings: <if any>
```

`Complete` may only be used when all relevant verifications pass and the request is fully satisfied. If any gate fails due to pre-existing code, verify it on the prior baseline, report it under *Out-of-scope findings*, and do not silently fix it out of scope.
