# AGENTS.md

General rules for AI agents (and humans) working in this repository (**Windows-first: Tauri v2 + Rust + React + HTML5/JS motion engine**). If any rule conflicts with the reality in the codebase, **stop and report** — do not make silent choices and do not fabricate contents of files that do not exist.

---

## 1. General Working Principles

1. **Think first.** State assumptions. If there are multiple interpretations or mismatches with the existing setup, surface them — do not choose silently. Mention simpler solutions when available.
2. **Simple & surgical.** Write the minimum code needed to solve the problem. Touch only what is necessary; do not refactor or delete legacy code/comments/`any` outside the request (just report them). Every diff line must be traceable to the request.
3. **Goal-oriented & evidence-backed.** Reproduce a bug before fixing it; verify criteria through real tests (without mocking the modified layer) before claiming completion.
4. **Workspace isolation (mandatory).** The Engine/IDE must remain strictly isolated from the user's `workspace/` via `contains_path` & `resolve_isolated_path`; never statically bundle `workspace/` or `benchmarks/` assets into the engine build.

---

## 2. Efficient Execution Rules (Mandatory)

1. **1 task = focused batch (1–2 topics).** Split large cross-crate/cross-area tasks into sequential sub-topics verified individually (`cargo test -p <crate>` + `vitest`), rather than piling up broad changes before testing.
2. **Preflight before full gate.** Run `cargo check --workspace --tests` (~15s, without linking) before calling `npm run test:fast` so cross-crate test compile errors are caught immediately.
3. **Do not waste build/cache time:**
   - **Forbidden** to use `--release` (`bundle:prepare`, `tauri:build`, `start`, `cargo --release`) for dev or E2E; use `npm run build:engine` / `dev:engine` / `tauri:dev`.
   - **Freeze the tree** (`core/`, `src-tauri/`, `Cargo.toml`) while `cargo`/`build:engine` is running, and **never run two Cargo commands concurrently** (`target/.cargo-lock`).
   - **Do not touch `Cargo.toml`** without a task-specific reason (invalidates the entire Rust dependency cache).
   - **Avoid cold `git worktree` rebuilds** purely for investigation; inspect commit history (`git show`/`git log`) first.
   - Run `npm run test:fast` (or `-- --allow-dirty`) **1× at the end** on a frozen tree (plus `node scripts/run-visual-regression.mjs` or the relevant Playwright spec).
4. **Parallel multi-agent collaboration (mandatory isolation):** When 2+ agents run concurrently, each agent must use a separate `git worktree` + branch with *disjoint* file ownership (no overlap, `Cargo.toml` frozen), separate or non-conflicting Cargo cache (`target/.cargo-lock`), and non-overlapping live E2E port turns (`4196`/`5173`) — merge to `main` then run `npm run test:fast` 1× at the end.

---

## 3. Development Direction & References

* **Documentation index:** [`docs/README.md`](docs/README.md)
* **Canonical architecture contracts (MUST read before modifying any subsystem):** [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) + domain contracts [`docs/FORMA.md`](docs/FORMA.md), [`docs/CONSTRUCTION.md`](docs/CONSTRUCTION.md), [`docs/RIG.md`](docs/RIG.md), [`docs/MOTION.md`](docs/MOTION.md), [`docs/MATERIAL.md`](docs/MATERIAL.md), [`docs/RENDER.md`](docs/RENDER.md), [`docs/STUDIO.md`](docs/STUDIO.md).
* **Legacy doc pointers (historical audits):** Former `docs/ARAH-PENGERJAAN-{FORMA,MATERIAL,MOTION,RIG,RENDER}.md` filenames were removed and map directly to [`docs/FORMA.md`](docs/FORMA.md), [`docs/MATERIAL.md`](docs/MATERIAL.md), [`docs/MOTION.md`](docs/MOTION.md), [`docs/RIG.md`](docs/RIG.md), and [`docs/RENDER.md`](docs/RENDER.md).
* **Forma (MANDATORY):** [`docs/FORMA.md`](docs/FORMA.md)
  - All 3D modeling capability improvements (organic modeling, advanced surface construction, Boolean, declarative sculpting, deformation, procedural geometry, topology management) **must** be developed inside the existing `core/forma-core` kernel.
  - **Forbidden** to create an alternative geometry engine, parallel modeling system, separate mesh generator outside Forma, or add a new LLM.
  - LLM ↔ Forma communication, **Forma-Pipe**, **Forma-Lang**, **GBNF grammar**, and transactional execution mechanisms remain **unchanged**.
* **Construction (MANDATORY):** [`docs/CONSTRUCTION.md`](docs/CONSTRUCTION.md)
  - Construction plans semantic meaning/components/dependencies; Forma executes geometry operations. Forbidden to build a second mesh kernel in Construction.
* **Motion (MANDATORY):** [`docs/MOTION.md`](docs/MOTION.md)
  - `core/motion-core` + `core/motion-lang` form the Motion & Physics Kernel (Grammar/IR, Motion Kernel, FK/IK, Physics & Constraint Solver, Simulation World), not a mere JSON keyframe-easing interpreter.
  - Universal Motion JSON & `grammar/aetheria_motion.gbnf` serve as the LLM communication contract; the renderer does not compute physics; ownership boundaries between Forma (geometry), Rig (skeleton & skinning), and Motion (movement & physics) must be preserved.
* **Rig (MANDATORY):** [`docs/RIG.md`](docs/RIG.md)
  - `core/rig-core` + `core/rig-lang` + `grammar/aetheria_rig.gbnf` form the Arbitrary Compositional Rigging & Skinning Kernel (pure CPU, free from humanoid preset lock-in, fully transactional, DQS/LBS directly onto `forma-core::PolyMesh`).
  - `core/aetheria-render` remains the GPU (`wgpu`) character renderer & glTF/VRM runtime; generic rigging math must not be mixed with GPU code.
* **Material (MANDATORY):** [`docs/MATERIAL.md`](docs/MATERIAL.md)
  - `core/material-core` + `core/material-lang` + `grammar/aetheria_material.gbnf` form the Material & Texture Synthesis Kernel (Material IR DAG, 3D geometry-aware baker using `forma-core::enhanced::surface_signals`, object-noun-free JSON presets, and transactional selectors).
* **Render (MANDATORY):** [`docs/RENDER.md`](docs/RENDER.md)
  - `core/aetheria-render` is the sole GPU renderer & multi-style lookdev engine (priority #1 **Smooth Anime Film akin to Genshin**, followed by Stylized 3D & Semi-Realistic) — forbidden to add a second renderer or compute physics/geometry/rigging inside the renderer.
* **Studio (MANDATORY):** [`docs/STUDIO.md`](docs/STUDIO.md)
  - Studio is the authoring/production environment; it must not become a parallel domain kernel (geometry/rig/motion/material/render).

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
