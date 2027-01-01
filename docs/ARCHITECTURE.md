# Aetheria — Architecture Contract

**Document type:** Stable architecture contract  
**Status:** Foundational (aligned with Unified 11-Unit Architecture)  
**Change policy:** Changes to ownership boundaries require an explicit architecture decision.

## 1. Purpose

Aetheria is an **AI-native 3D animation-production engine** built around declarative LLM contracts outside and a unified, Blender-class incremental engine inside:

1. **Agent / LLM Production Runtime (`core/llm-runtime`):** understands user instructions, plans production, generates/edits JSON & Animation IR, invokes production tools, evaluates rendered previews, and iterates.
2. **Unified 3D Scene Core (`core/scene-core`) + Core Domain Engines:** integrates `UnifiedScene` ("DNA"), incremental `SceneDepsgraph`, shared `Arc`-backed `DatablockStore`, `ShotSequencer`, `CompositorStack`, 6 domain kernels, `render-gpu` (`wgpu`), `render-cpu`, `audio`, and native FFmpeg H.264/AAC export.

## 2. Foundational Principles

1. **Declarative outside, unified inside:** Agent/LLM & Studio continue using compact declarative contracts (`ConstructionIr`, Forma-Pipe, Rig-Pipe, Universal Motion IR, Material IR, `grammar/*.gbnf`), while runtime internals execute as one cohesive scene DNA + incremental Depsgraph.
2. **Single authority:** Every domain has exactly one authoritative crate responsible for its core data and algorithms.
3. **No competing engines or silent fallbacks:** Never create an alternative geometry generator, second rig/IK/skinning solver, parallel physics/motion runtime, duplicate material baker, or hardcoded character fallback anywhere in the repo.
4. **Fix at the owner:** Implement fixes/features directly in the owning core crate and follow [ACCEPTANCE.md](ACCEPTANCE.md) (no new `enhanced/` side-by-side splits).
5. **Workspace isolation:** The engine and IDE stay strictly isolated from user workspaces via `contains_path` and `resolve_isolated_path`.

## 3. Canonical Subsystem Ownership (`core/` 11-Unit Layout)

| Domain | Authoritative Unit (`core/`) | Key Modules & Capabilities | Strictly Forbidden Elsewhere |
|---|---|---|---|
| **Geometry, Modifiers & Stroke FX** | `core/geometry` | `core/` (polyhedral kernel, `measure/` anchors/sections/mirror/regularity, booleans, sculpt, curves, BVH, surface signals), `modifiers/` (non-destructive stack), `stroke_fx/` (2D-in-3D strokes), `lang/` (Forma-Pipe/Compact + session), `print/` (DFM, 3MF, STEP) | Never build parallel mesh/character/prop generators or raw vertex-measurement loops in `scene-core`, `render-gpu`, or `ui/`. |
| **Mesh Conditioning & UV Packing** | `core/conditioning` (bridged via `scene-core/src/bridges/hullyeah_bridge.rs`) | Mesh repair, isotropic/voxel remeshing, quadrification, UV unwrap/pack, CoACD convex decomposition | Never write hand-rolled mesh repair, remeshing, or UV packers outside `core/conditioning`. |
| **Rigging, IK, Skinning & Shape Keys** | `core/rigging` (bridged via `scene-core/src/bridges/rig_core_bridge.rs`) | `core/{graph,anim,deform,drivers}/` (`RigSystem`, rig graph, GVB, CoR, DQS/LBS, constraints), `bind/` (GVB, CoR, LBS/DQS, skin metrics), `solve/` (FABRIK, CCD, limits), `lint/` (rig hygiene), `shapekeys/` (lip-sync & pose-driven correctives), `lang/` (`grammar/aetheria_rig.gbnf`) | Never add local IK solvers, auto-weighters, or LBS/DQS math in `render-gpu`, `motion`, or `ui/`. |
| **Motion, Kinematics & Physics / Cloth** | `core/motion` | `core/` (`SimulationWorld`, 16-op Motion IR, `jolt_physics`, `xpbd_softbody`, `secondary_physics`, `particles`), `lang/` (`grammar/aetheria_motion.gbnf`) | Never compute physics, springs, cloth, or procedural 3D locomotion in `render-gpu` or browser JS. |
| **Materials, Smart Masks & Texture Baking** | `core/material` + `scene-core/src/{style_pack,material_painter}.rs` | `core/` (`MaterialGraph` IR DAG, noise3d, paint, procedural, 3D baking), `lang/` (`grammar/aetheria_material.gbnf`) | Never add duplicate texture bakers or object-noun material hacks in `render-gpu`. |
| **Spatial BVH4 & Offline CPU Oracle** | `core/render-cpu` (bridged via `scene-core/src/bridges/jolteon_bridge.rs`) | `ir/`, `bvh/` (16-bin SAH BVH4 + Woop), `cpu/{path,preview,post,assets,blender}/` (`path_cycles`, `fast_eevee`, OpenPBR oracle) | Never write brute-force raycast loops or a second CPU raytracer in `scene-core` or `ui/`. |
| **GPU Rendering (`wgpu`)** | `core/render-gpu` (**strict pure-leaf**, zero domain-kernel dependencies) | `pipeline/{renderer,gbuffer_pass,csm_shadows,render_settings}`, `scene/{camera,mesh}`, `color/oklab` + 7 WGSL shaders in `shaders/` (historical `render_gpu::<module>` paths kept via root re-exports) | Never add a second GPU renderer, and never pull domain kernels or physics/rigging into `render-gpu`. |
| **Voiceover, TTS & SFX Audio** | `core/audio` + `core/llm-runtime/src/tool/{film_audio,voicebox,sfx}.rs` | `voicebox_engine.py`, `sfx_engine.py`, `storyboard_mixer.py`, `-16 LUFS` mastering, RMS lip-sync | Never reintroduce legacy browser HTML `<audio>` / 2D stage audio workarounds for MP4 export. |
| **Scene Runtime (`DNA` + `Depsgraph`)** | `core/scene-core` (zero `llm-runtime`, `studio-host`, or `axum` dependencies) | `unified_scene`, `depsgraph`, `datablocks`, `construction/` (`ir`, `grammar`, `packs`, `measure_doc`, `evaluate`, `planner` + JSON `assets/constraint_packs.json`), `compositor/`, `sequencer/`, `scene_registry`, `video_export` | Never duplicate core domain math, hardcode category/anatomy rules in Rust, or pull HTTP/LLM dependencies into `scene-core`. |
| **Agent / LLM Runtime** | `core/llm-runtime` | `session/`, `provider/`, `tool/` (`rig_studio/`, `perception/`), `mcp/`, `bridge/`, `cred_store/`, `film/project_registry.rs`, `knowledge.rs`, `paths.rs` | Never bypass workspace isolation (`contains_path`, `resolve_isolated_path`). |
| **Studio Host & UI Authoring** | `core/studio-host` + `ui/` (`panels/studio/{viewport,studio_preview,rig_studio,timeline,outliner}`) | Axum HTTP server/guards (`studio/`, `http_guard`, `desktop/`), native GPUI desktop shell (`aetheria-ui`), headless engine daemon (`aetheria-engine`) | Never implement geometry, rigging, motion/physics, or legacy 2D HTML/Chrome-CDP stage runtimes in UI. |

**Kernel crate layout convention:** every 3D domain kernel (`core/geometry`, `core/rigging`, `core/motion`, `core/material`) keeps algorithms in `src/core/` grouped by concern (e.g. `geometry/core/{model,csg,shaping,surface,io,queries,foundation}`, `rigging/core/{graph,anim,deform,drivers}`, `motion/core/{ir,timeline,sim,fx}`, `material/core/{graph,synthesis,image,baking}`) and the declarative grammar/IR facade in `src/lang/`, with extra domain subfolders at crate level (e.g. `modifiers/`, `bind/`, `solve/`, `lint/`, `shapekeys/`) only where a concern is large enough to warrant one. No domain-kernel module lives loose at the `src/` root besides `lib.rs`, and every `core::<module>` path stays valid via re-export from its concern group. The render crates follow the same grouping instinct inside their existing roots (`render-gpu` → `pipeline/`, `scene/`, `color/`, `shaders/`; `render-cpu` → `bvh/`, `ir/`, `cpu/{path,preview,post,assets,blender}/`) without a forced `core/`/`lang/` split, since they execute prepared data rather than own declarative domains.

### Creating a new module, concern group, or crate

Every new file must land in exactly one place from the ladder below — never at a crate `src/` root, never as a parallel engine, never under a vendor-prefixed name (`bonedry_*` is retired; upstream provenance lives only in that crate's `ATTRIBUTION.md`).

**Decision ladder (top to bottom — stop at the first rung that fits):**

1. **New feature file in the existing concern group** — one feature (node kind, field family, operator, modifier, brush, or sculpt mode) per `snake_case.rs` file in the owning crate (§3 routing table); the central enum/registry and dispatch stay in the group `mod.rs` (or its graph module), while the feature's declaration, evaluation, and in-file tests live in the feature file. Default choice.
2. **New module in an existing concern group** — new file under `src/core/<group>/` (module recipe below).
3. **New concern group** — only when ≥3 related files or a distinct responsibility boundary justifies it (group recipe below).
4. **Crate-level domain folder** (`geometry/modifiers/`, `rigging/{bind,solve,lint,shapekeys}/`) — only for a sibling subsystem with its own public surface at crate root.
5. **New crate** — only for a new authoritative domain with its own contract. Never for a feature that fits an existing owner (fix-at-the-owner rule).

**Module recipe (3D domain kernels):**

- One feature per file, `snake_case.rs`, inside its concern group: each node kind, field family, operator, modifier, brush, or sculpt mode owns its file holding its declaration, evaluation, and in-file tests; the group `mod.rs` holds only the central enum/registry, dispatch, and re-exports — no `utils`/`helpers`/`common` dump files, and no multi-feature accumulator files. When a module file grows past roughly 1,500 lines or mixes responsibilities, split it feature-by-feature along existing seams (pure moves + re-exports, public paths unchanged) in the same change that would otherwise grow it further.
- Declare `pub mod <name>;` in the group `mod.rs`. If the new file is a submodule of an existing module (`mod x;` → `x/*.rs`, e.g. `render/camera.rs`, `mesh/weld_tests.rs`), keep the Rust-2018 sibling layout.
- **Path stability:** re-export the module at `core::<name>` in `src/core/mod.rs` (`pub use <group>::<name>;`) and re-export public types at the crate root in `lib.rs`. Regrouping files later must never break `crate::<module>::…` or external `motion::world`-style paths.
- Algorithms/evaluators only in `core/`. **Never import `crate::lang` from `core/`** — the dependency is one-way (`lang` → `core`). Declarative grammar, GBNF embedding, parsing, and transactional evaluation belong in `src/lang/` (facade over `core` IR types; grammar files stay in `grammar/*.gbnf`).
- Recount relative paths after moving: each folder level costs one `../` (`src/core/<group>/file.rs` → repo root needs `"../../../../…"` for `include_str!`). Test modules using `use super::*;` stay valid across moves.
- Update, in the same change: the domain contract doc (`docs/<DOMAIN>.md`, `docs/ARCHITECTURE.md` §3), any test/script that reads the source file by literal path, and `rg '<old>.rs'` must return no stale hits.

**Concern-group recipe:**

- New folder `src/core/<group>/` with `mod.rs` carrying a `//!` responsibility doc; declare its modules there.
- **The group name must not collide** with any module inside it or any other `core::*` alias (E0255). If module `bake` needs a group, name the group `baking/`; if `procedural` is taken by `graph::procedural`, name the group `synthesis/`. Rename the group, never the public module path.
- Register in `src/core/mod.rs`: `pub mod <group>;` plus `pub use <group>::{…};` for every module in the group.

**New-crate recipe:**

- Architecture decision first: add the domain row to the §3 table and write `docs/<DOMAIN>.md` (Purpose / Responsibilities / Non-Responsibilities / routing table, mirroring existing contracts), indexed from `docs/README.md` and §6 below. No crate without its contract.
- Root `Cargo.toml`: add `"core/<name>"` to `workspace.members`. Crate `Cargo.toml` uses workspace inheritance (`version.workspace = true`, `edition.workspace = true`, `license.workspace = true`), a one-line `description`, and path dependencies for internal crates. Keep `core/render-gpu` a pure leaf (zero domain-kernel dependencies).
- Layout from day one: 3D domain kernel → `src/core/<concern-groups>/` + `src/lang/`; non-kernel host/bridge crates (`scene-core`, `studio-host`, `llm-runtime`) → domain folders only, no forced `core/`/`lang/`. `src/lib.rs` is the only root file besides domain folders; its root re-exports are the crate's public API surface.
- Add crate tests under `tests/` (oracle/integration style of sibling crates), then verify per the checklist below plus `cargo check --workspace --tests` before the final gate (AGENTS.md §2).

**Verification checklist (every rung):**

- [ ] `cargo check -p <crate> --tests` clean (no new warnings)
- [ ] `cargo test -p <crate>` passes
- [ ] If a file moved or a public path changed: `cargo check --workspace --tests` + `rg '<old-path>'` over `docs/`, tests, and scripts returns zero stale hits
- [ ] Docs updated in the same change; `npm run test:fast` run once at the end on the frozen tree

## 4. Production Data Flow

```text
User Instruction
       |
       v
Agent Runtime (core/llm-runtime)
       |  Declarative contracts: ConstructionIr, Forma-Pipe, Rig-Pipe, Motion IR, Material IR (*.gbnf)
       v
UnifiedScene Core (core/scene-core: DNA + Incremental Depsgraph + Shared Datablocks)
  ├── Construction & Geometry   : construction -> geometry (+ modifiers, stroke_fx) -> conditioning
  ├── Rigging & Shape Keys      : rigging (RigSystem + bind/solve/lint + ShapeKeyBank)
  ├── Motion, Physics & Audio   : motion (JoltPhysics, XPBD) + core/audio (TTS, SFX, lip-sync)
  └── Material & Lookdev        : material (MaterialGraph + Surface Signals)
       |
       +---> render-gpu (wgpu pure-leaf) / render-cpu (BVH4 + OpenPBR oracle)
       |
       v
Compositor & Sequencer (compositor/, sequencer/) -> Native FFmpeg H.264/AAC Export & GLB
```

## 5. Coordinate System, Units & Determinism

- **Units:** Meters (`1.0` = `1.0 m`) everywhere.
- **Handedness:** Right-handed **Z-up** in `geometry::PolyMesh`, `ConstructionIr`, and `RigSkeleton`; right-handed **Y-up** in `render_gpu::MeshData`, glTF 2.0 `.glb`, `render-cpu`, `JoltPhysicsSystem`, and `XpbdSoftBody`. Exact conversions `(x, y, z)_Zup <-> (x, z, -y)_Yup` happen strictly at explicit bridge boundaries (`forma_bridge`, `rig_core_bridge`, `unified_scene`).
- **Incremental Determinism:** `SceneDepsgraph` tracks `geom_rev`, `uv_rev`, `rig_rev`, `mat_rev`, `style_rev`, `pose_rev`, and per-entity deterministic FNV-1a geometry hashes (`mesh_deterministic_hash`) paired with `DatablockStore` `Arc` caches.
- **Change Control:** Architectural changes must update this document and pass `core/studio-host/tests/{runtime_authority_and_character_benchmark_e2e,scene_core_depsgraph_and_boundaries_e2e}.rs`.

## 6. Canonical Domain Contracts

- [Acceptance Policy](ACCEPTANCE.md)
- [Geometry](GEOMETRY.md)
- [Construction](CONSTRUCTION.md)
- [Rig](RIG.md)
- [Motion & Physics](MOTION.md)
- [Material Core](MATERIAL.md)
- [Aetheria Render](RENDER.md)
- [Studio & Audio/Export](STUDIO.md)
- [Runtime Authority](RUNTIME-AUTHORITY.md)
