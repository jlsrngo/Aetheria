# Material Core — Material Graph and Texture Synthesis Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Material (`core/material`: Material Core + Material Lang)

## 1. Purpose

`core/material` is Aetheria’s sole authoritative subsystem for material semantics, procedural material graphs, smart masks, and 3D geometry-aware texture baking. It transforms declarative **Material IR JSON** and **StylePacks** into renderer-ready PBR/NPR texture maps (`albedo`, `normal`, `orm`, `emissive`, `ramp`).

## 2. Stable Responsibilities

`core/material` is the sole authoritative owner within Aetheria for:
- object-noun-free Material IR DAG & declarative grammar (`core/material/src/lang/`, `grammar/aetheria_material.gbnf`);
- procedural generators, blend modes, filters, micro-detail synthesis, and smart masks (`core/material/src/core/`);
- 3D geometry-aware baking consuming `geometry::core::surface_signals` (curvature, AO, thickness, UV space, 2D dilation padding);
- channel packing (`ORM`: Occlusion/Roughness/Metallic), sRGB/linear conversion discipline, and deterministic texture output;
- data-driven lookdev presets (`core/scene-core/assets/style_packs.json`, `face_presets.json` via `core/scene-core/src/{style_pack,material_painter}.rs`).

## 3. Explicit Non-Responsibilities

`core/material` does not own:
- geometry construction or UV mesh unwrapping/packing (**`core/geometry`** / **`core/conditioning`**);
- skeleton rigging or deformation (**`core/rigging`**);
- animation or physics (**`core/motion`**);
- GPU shader pass execution (**`core/render-gpu`**);
- hardcoded object-noun material classification hacks (retired).

## 4. Where to Implement Material & Texture Improvements (Never Build a Tandingan)

**Hard rule:** Never build a second texture baker, procedural painter, or material-graph evaluator inside `core/render-gpu` or `apps/`. Every material/texture improvement belongs strictly here:

| Improvement / Fix Needed | Exact Place to Implement | Notes |
|---|---|---|
| New procedural noise/pattern/filter/smart-mask node or baking algorithm | `core/material/src/core/` (and expose node in `core/material/src/lang/` + `grammar/aetheria_material.gbnf`) | Pure CPU, deterministic, WASM-safe. |
| Better 3D surface-signal inputs (curvature, cavity AO, thickness, tangent frames) | `core/geometry/src/core/surface/surface_signals.rs` (consumed by `core/material`) | Geometry signals live in `core/geometry`; baking logic lives in `core/material`. |
| Better UV layout / dilation seams before baking | `core/conditioning/src/uv.rs` (near-linear packer) + `core/material/src/core/baking/bake.rs` | Keep UV packing in `core/conditioning` and texel dilation in `core/material`. |
| Multi-style lookdev palettes (Anime Film / Stylized 3D / Semi-Realistic) & facial decals | `core/scene-core/assets/{style_packs,face_presets}.json` + `core/scene-core/src/{style_pack,material_painter}.rs` | Strictly data-driven; never hardcode character-specific colors in code. |
| GPU shader response to baked maps (cel ramp, rim light, outline, normal/ORM sampling) | `core/render-gpu/src/` + WGSL shaders | Render executes maps; it never synthesizes or overrides Material authoring. |

### Adding a new module in `core/material`

General rules live in [ARCHITECTURE.md](ARCHITECTURE.md) §3; below is the material-specific placement map. If no row fits, extend an existing module instead of inventing a new folder.

| New module kind | Exact folder | Declare / re-export |
|---|---|---|
| MaterialGraph IR, evaluator, presets, smart-mask layers, swatch procedural, invariants | `core/material/src/core/graph/` | `pub mod` in `graph/mod.rs` + `pub use graph::<module>` in `core/mod.rs` |
| Noise fields, procedural generators, filters, micro-detail | `core/material/src/core/synthesis/` | `pub mod` in `synthesis/mod.rs` + `pub use synthesis::<module>` in `core/mod.rs` |
| Texture buffers, color math/spaces, blending, ORM packing, PBR maps, tiling | `core/material/src/core/image/` | `pub mod` in `image/mod.rs` + `pub use image::<module>` in `core/mod.rs` |
| Geometry-aware baking, mesh maps, paint stamping, facial surfaces | `core/material/src/core/baking/` | `pub mod` in `baking/mod.rs` + `pub use baking::<module>` in `core/mod.rs` |
| New Material-Pipe binding/selector (declarative only) | `core/material/src/lang/mod.rs` + `grammar/aetheria_material.gbnf` | Parse/resolve/validate only; evaluation stays in `core/graph/` |

**Steps:** create `snake_case.rs` in the folder above → `pub mod` in its `mod.rs` → `pub use <group>::<module>` in `src/core/mod.rs` (keeps `material::core::<module>` valid) → public types in root `lib.rs` re-exports only if public API → never `use crate::lang` from `core/` → recount `../` in `include_str!` JSON/GBNF paths after moves → tests (in-file or `tests/` style) → update §4/§5 here → `cargo check -p material --tests` + `cargo test -p material`.

## 5. Implementation Reference (Current `main`)

- **Crate:** `core/material` (`core/{graph/{ir,evaluator,presets,layers,procedural},synthesis/{noise3d,generators},baking/{bake,maps,paint}}.rs`, `lang/{SPEC_MATERIAL_GBNF, eval_material_doc, resolve_binding, load_sidecar_material_system}`).
- **Engine integration:** `core/scene-core/src/{unified_scene.rs, style_pack.rs, material_painter.rs, compositional_kernel.rs}`.
- **Tests:** `cargo test -p material` and `core/scene-core/tests/unified_kernel_e2e.rs`.

## 6. Governing Rule

**`core/material` owns material semantics, procedural graphs, and texture baking; `core/render-gpu` owns GPU execution of those maps.**
