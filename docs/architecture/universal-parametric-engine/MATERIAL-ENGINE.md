# Aetheria Material Engine (Prompt 33 — M0..M8)

Evolution of `core/material-core` + `core/material-lang` into a **Generic Geometry-Aware Material & Texture Synthesis Kernel** symmetric with the other three domain kernels (`forma-core`/`forma-lang`, `rig-core`/`rig-lang`, `motion-core`/`motion-lang`), while preserving the `forma-core`/`forma-lang` language lock (`B1`), core crate dependency boundaries (`B3`), and character pipeline compatibility (`B5`).

## 1. Layer Architecture (M1–M7)

- **Geometry Layer (`core/forma-core`, M1):**
  - Overlay `core/forma-core/src/enhanced/surface_signals.rs` + `core/forma-core/tests/surface_signals_tests.rs` computes deterministic per-vertex surface signals from `PolyMesh`: mean curvature (`curvature`), ray-budgeted BVH hemisphere ambient occlusion (`ao`), open-boundary normalized distance (`boundary_dist`), sharp dihedral edge proximity (`edge_wear`), and surface orientation (`normal`, `up_dot`).
  - Registered in `scripts/forma-sync.mjs`, `core/forma-upstream.lock.json`, and `core/forma-core/ATTRIBUTION.md`. `node scripts/forma-sync.mjs --check` passes (`pin=5cecae8`, `crates=4`, `files=81`, `patched=12`, `overlays=24`).
- **Generic IR & Presets (`core/material-core`, M2 & M6):**
  - `core/material-core/src/{noise3d.rs, ir.rs, evaluator.rs, presets.rs}` defines the generic `MaterialGraph` DAG (`NodeOp`, `SurfaceSample`, `CoordSpace::{Object3D, World3D, TangentUV}`, `SdfFrame::Anchored`, acyclic `[PERIKSA]` validation), free of object-specific vocabulary (`G7`).
  - **11 built-in JSON presets** in `core/material-core/presets/`: `anchored_visage.json`, `anisotropic_alloy.json`, `anisotropic_fiber.json`, `dappled_organic.json`, `draped_weave.json`, `matte_subsurface.json`, `pebbled_hide.json`, `ringed_grain.json`, `veined_mineral.json`, `woven_bordered.json`, `woven_plain.json`.
  - `facial_surface.rs` refactored into a thin adapter over `anchored_visage.json` with a continuous 3D depth gate (`smoothstep(-1.15, -0.55, depth)`) and `compute_mesh_front_anchor` anchoring.
- **3D Tangent-Space Baker & LSCM UVs (`core/material-core` + `aetheria-engine`, M3):**
  - `core/material-core/src/bake.rs` bakes from LSCM-unwrapped `PolyMesh` into 4 separate channels (`albedo` sRGB, `normal` OpenGL `+Y` tangent-space via MikkTSpace-style Gram-Schmidt `tangent.xyz` & `tangent.w`, `orm` linear `[AO, Roughness, Metallic]`, `emissive` sRGB) with deterministic chart edge bleeding.
  - `core/material-core/src/invariants.rs` measures G2/G3/G4/G9/G10; `core/aetheria-render/src/rigged_glb.rs` removes silent `atan2` cylindrical fallback projection; `core/aetheria-engine/src/studio/forma_texture_painter.rs` & `character_preview.rs` wire `unwrap_lscm_with_policy` + `bake_material`.
- **Declarative Language `material-lang` & Grammar (`core/material-lang`, M4):**
  - `grammar/aetheria_material.gbnf`, `core/material-lang/src/lib.rs`, and `core/material-lang/tests/lang_gates_tests.rs` provide `MaterialDocument`, transactional `eval_material_doc` with `[PERIKSA]` errors and `state_hash()` rollback, and deterministic binding resolution (`Tag > Part > MatId > Group > All`) without part-name substring heuristics.
  - Character fixture sidecars in `benchmarks/anime-quality/fixtures/{anime_ranger,chibi_mage}.material.json`.
- **Multi-Channel GLB / glTF / `wgpu` Contract (`core/aetheria-render`, M5):**
  - `Vertex::tangent: [f32; 4]` and `compute_uv_tangents` in `core/aetheria-render/src/mesh.rs` & `gltf_skinning.rs`.
  - `rigged_glb.rs` & `gltf_model.rs` write and read `TANGENT`, `normalTexture`, shared ORM slots (`metallicRoughnessTexture` + `occlusionTexture`), and `emissiveTexture`.
  - Separation of `TextureColorSpace::{Srgb, Linear}`, 6 `@group(2)` bindings, neutral 1×1 fallback textures, and `material_flags`/`emissive_factor` uniforms across all 5 WGSL shaders (`toon.wgsl`, `toon_gbuffer.wgsl`, `outline.wgsl`, `shadow_25d.wgsl`, `shadow_depth.wgsl`).
- **Legacy Cleanup (`core/material-core`, M7):**
  - Removed `profile.rs` (`LookdevProfile`, `SurfaceClass`) and `groom.rs`; marked `sdf_lighting.rs` and `character_style::classify_material_class` as `#[deprecated]`; extended `G7` anti-noun scanning across all `.rs` files in `core/material-core/src/`.

## 2. Quality Gate Table (G1–G10: M0 Baseline → M8 Final)

| Gate | Test Description | M0 Baseline | M8 Final Result | Status |
|---|---|---|---|---|
| **G1a** | `hollow L-box` inner corner AO ratio (`≤ 0.60×` open face) | No geometric AO signal | **`0.3618`** (`g1aPassed: true`) | Passed |
| **G1b** | `bevel_box` edge-wear concentration ratio (`> 2.0×`) | No `edge_wear` signal | **`121168.6954`** (`g1bPassed: true`) | Passed |
| **G1c** | Short vs long skirt: trim-band distance delta from open edge | Distorted UV projection | **`0.00102 m` / `0.52 texel`** (`z < 0.20`, `g1cPassed: true`) | Passed |
| **G1d** | Analytic `mean_curvature` error on R=1 sphere & R=1 cylinder | No `curvature` signal | Sphere **`0.049%`**, cylinder **`0.000%`** | Passed |
| **G2** | LSCM UV seam discontinuity across all presets (`max meanSeam ≤ 2.0`) | `maxSeamRatioLscm = 20.9108` *(8 legacy)* | **`0.7462`** *(worst `veined_mineral` G-ch across 11 presets)* | Passed |
| **G3** | Texel density on 512² atlas (sphere, cylinder, torus; `minPctInBand ≥ 90%`) | `100.00%` (`433.15` / `506.88` / `449.11` tpm) | **`100.00%`** (`428.74` / `504.32` / `438.68` tpm) | Passed |
| **G4** | Baked glTF TBN normal match vs analytic sine surface (`mean ≤ 3°`) | `16.86°` mean / `55.53°` max | **`100.00%` unit, `0.254°` mean / `0.329°` max** | Passed |
| **G5** | Multi-channel GLB contract & `gltf_model` reader (`G5a`/`G5b`/`G5c`) | 0 normal / 0 ORM / 0 AO / 0 tangent | **`g5a = true`, `g5b = true`, `g5c = true`** (`material_contract_tests` 2/2; `anime_ranger` 35/35 prim, `chibi_mage` 27/28 textured + 28/28 tangent) | Passed |
| **G6** | Headless `wgpu` differential GPU render (`Intel(R) UHD Graphics 620`, normal + AO + sRGB/linear) | Unmeasured / inactive in toon shader | **`g5c_and_g6_gpu_color_space_and_differential_normal_and_ao` ok** | Passed |
| **G7** | Zero object nouns in `material-core`/`material-lang`/`.gbnf` + runtime JSON presets | Tied to object classes in `profile.rs` | **`g7_new_ir_modules_have_zero_object_nouns`, `g7_material_lang_and_gbnf_have_zero_object_nouns`, `g7_loads_runtime_rust_patina_and_scaled_hide_json_without_rust_changes` ok** | Passed |
| **G8** | `grammar/aetheria_material.gbnf` (`≤ 1500` tokens), 30 valid + 30 invalid `[PERIKSA]` + rollback invariance | No material language | **`g8_grammar_spec_size_and_30_valid_30_invalid_plus_rollback` ok** | Passed |
| **G9** | Bit-identical 2× bake & 1024² ~40-node graph bake latency (37 nodes) | No IR graph | **`bitDeterministic: true`**, `bake1024Ms = 14598.06 ms` *(native debug; WASM compile ok, WASM runtime benchmark not measured)* | Passed |
| **G10** | Zero baked lighting / highlight bands in `albedo` (`|corr(luma, AO)|` & zero highlight band) | Highlight band baked into albedo | **`anisotropicFiberCorr = 0.0825`**, `matteSubsurfaceCorr = 0.0` (`g10Passed: true`) | Passed |

## 3. Invariant Table (B1–B6) & F4 Runtime UV Audit

| Invariant | Description | Verification Result | Status |
|---|---|---|---|
| **B1** | `forma-lang` (`SPEC_PIPE`, `SPEC_COMPACT`, `forma_pipe.gbnf`, interpreter arg tables) bit-identical to M0 | `b1MatchesM0Baseline: true` (`specPipeHash=cc29ed6711dc0372`, `specCompactHash=239669c7819d62d1`, `formaPipeGbnfHash=86b4394d93c2ea7c`, `interpreterArgTablesHash=6fa335321da87f01`) + `prompt31_guards` ok | Passed |
| **B2** | All core crate test suites remain passing without regression | `forma-core` `143/143`, `forma-lang` `61/61`, `forma-print` `76/76`, `motion-core` `18/18`, `rig-core` `4/4` (`material-core` `12/12`, `material-lang` `3/3`, `aetheria-render` `129/129` lib + `2/2` contract) | Passed |
| **B3** | `cargo tree -p forma-core` depends only on `{serde, serde_json, smallvec, thiserror}` | `forma-core` depends only on `serde 1.0.229`, `serde_json 1.0.154`, `smallvec 1.16.3`, `thiserror 2.0.21` | Passed |
| **B4** | `wasm32-unknown-unknown` build, `clippy --no-deps`, and formatting hygiene of new code | `wasm32` build 0 errors; `clippy --no-deps -p material-core -p material-lang -p aetheria-render --tests` exit 0 (0 errors, 0 new warnings in P33 `material-core` files); new files formatted via `rustfmt` (`material-lang` `fmt --check` exit 0; 556 other workspace files pre-existing) | Passed |
| **B5** | Parity of `anime_quality` path & `character_style.json` table unchanged | `anime_quality --phase p33_final`: `anime_ranger` (`35/35` prim, `35` MToon, `nanVerts=0`, `glbVerificationPassed=true`) & `chibi_mage` (`28/28` prim, `28` MToon, `nanVerts=0`, `glbVerificationPassed=true`); no style schema change | Passed |
| **B6** | `forma_auto_rig_scene` stays compatible via delegation to the new pipeline | Runs cleanly across all studio tests & benchmarks | Passed |

**Runtime UV Audit Finding (F4):**
On the M0 baseline, `FormaSceneSession` produced raw `PolyMesh` geometry with **`rawFormaAnyFaceHasUvs = false`** across 100% of parts in `anime_ranger` (35 parts) and `chibi_mage` (28 parts), causing `rigged_glb.rs` previously to overwrite UV coordinates using cylindrical `atan2` projection without `TANGENT`, `normalTexture`, `metallicRoughnessTexture`, or `occlusionTexture`. With M3+M5, LSCM unwrap embeds clean margin-bounded UVs prior to export and `rigged_glb.rs` exports MikkTSpace-like tangents together with all PBR/ORM maps into GLB.

## 4. Visual Inspection Grid (D11)

- `RigRenderer` render grid: `benchmarks/material-quality/d11_visual_grid.png` (`report.json` → `d11VisualGrid.rendered = true`).
  - Crop 0: `draped_weave` on folded fabric sheet.
  - Crop 1: `pebbled_hide` on `hollow L-box` (inner corner AO).
  - Crop 2: `anisotropic_alloy` on `bevel box` (edge wear + anisotropic relief).
  - Crop 3: `woven_bordered` on tall skirt (world-distance trim band from open edge).
  - Crop 4: `anime_ranger.forma` + `anime_ranger.material.json` (3/4 view).
  - Crop 5: `chibi_mage.forma` + `chibi_mage.material.json` (face/outfit closeup with `anchored_visage`).
- Individual texture map strips (albedo, normal, AO, roughness, metallic) are stored in `benchmarks/material-quality/strips/`.

## 5. Planned Gaps (P34 / P35)

- **P34 (Mesh-baked SDF & Screen-Space Polish):** Replace legacy `sdf_lighting.rs` (currently marked `#[deprecated]`) with directly mesh-baked face SDFs, plus screen-space bloom / SSAO / multi-lobe SSS in `core/aetheria-render`.
- **P35 (Hair Shader & Curve/Strand Groom):** Add Kajiya-Kay / Marschner anisotropic hair highlights in WGSL shaders and a dedicated curve/strand groom system once hair curve/surface architecture is finalized.
