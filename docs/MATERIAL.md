# Material Core — Material Graph and Texture Synthesis Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Material Core (`material-core` + `material-lang`)

## 1. Purpose

Material Core is Aetheria’s sole authoritative subsystem for material semantics, procedural material graphs, smart masks, and 3D geometry-aware texture baking. It transforms declarative **Material IR JSON** and **StylePacks** into renderer-ready PBR/NPR texture maps (`albedo`, `normal`, `orm`, `emissive`, `ramp`).

## 2. Stable Responsibilities

Material Core is the sole authoritative owner within Aetheria for:
- object-noun-free Material IR DAG & declarative grammar (`core/material-lang`, `grammar/aetheria_material.gbnf`);
- procedural generators, blend modes, filters, micro-detail synthesis, and smart masks (`core/material-core`);
- 3D geometry-aware baking consuming `forma-core::enhanced::surface_signals` (curvature, AO, thickness, UV space, 2D dilation padding);
- channel packing (`ORM`: Occlusion/Roughness/Metallic), sRGB/linear conversion discipline, and deterministic texture output;
- data-driven lookdev presets (`core/aetheria-engine/assets/style_packs.json`, `face_presets.json` via `engine/style_pack.rs` & `engine/material_painter.rs`).

## 3. Explicit Non-Responsibilities

Material Core does not own:
- geometry construction or UV mesh unwrapping/packing (**Forma** / **Hullyeah**);
- skeleton rigging or deformation (**BoneDry / Rig Core**);
- animation or physics (**Motion Core**);
- GPU shader pass execution (**Aetheria Render**);
- hardcoded object-noun material classification hacks (retired).

## 4. Where to Implement Material & Texture Improvements (Never Build a Tandingan)

**Hard rule:** Never build a second texture baker, procedural painter, or material-graph evaluator inside `aetheria-render` or `apps/`. Every material/texture improvement belongs strictly here:

| Improvement / Fix Needed | Exact Place to Implement | Notes |
|---|---|---|
| New procedural noise/pattern/filter/smart-mask node or baking algorithm | `core/material-core/src/` (and expose node in `core/material-lang/src/` + `grammar/aetheria_material.gbnf`) | Pure CPU, deterministic, WASM-safe (TextureCraft CPU algorithm port). |
| Better 3D surface-signal inputs (curvature, cavity AO, thickness, tangent frames) | `core/forma-core/src/enhanced/surface_signals.rs` (consumed by `material-core`) | Geometry signals live in Forma; baking logic lives in Material Core. |
| Better UV layout / dilation seams before baking | `core/hullyeah-core/src/uv.rs` (near-linear packer) + `core/material-core/src/bake.rs` | Keep UV packing in Hullyeah and texel dilation in Material Core. |
| Multi-style lookdev palettes (Anime Film / Stylized 3D / Semi-Realistic) & facial decals | `core/aetheria-engine/assets/{style_packs,face_presets}.json` + `engine/{style_pack,material_painter}.rs` | Strictly data-driven; never hardcode character-specific colors in code. |
| GPU shader response to baked maps (cel ramp, rim light, outline, normal/ORM sampling) | `core/aetheria-render/src/` + WGSL shaders | Render executes maps; it never synthesizes or overrides Material Core authoring. |

## 5. Implementation Reference (Current `main`)

- **Crates:** `core/material-core` (`ir.rs`, `evaluator.rs`, `bake.rs`, `pack.rs`, `presets.rs`, `maps.rs`, `layers.rs`), `core/material-lang` (`SPEC_MATERIAL_GBNF`, `eval_material_doc`, `resolve_binding`, `load_sidecar_material_system`).
- **Upstream reference:** TextureCraft CPU baking algorithms (`13aef20`, `v0.7.2`).
- **Engine integration:** `core/aetheria-engine/src/engine/{unified_scene.rs, style_pack.rs, material_painter.rs, compositional_kernel.rs}`.
- **Tests:** `cargo test -p material-core -p material-lang` and `core/aetheria-engine/tests/unified_kernel_e2e.rs`.

## 6. Governing Rule

**Material Core owns material semantics, procedural graphs, and texture baking; Aetheria Render owns GPU execution of those maps.**
