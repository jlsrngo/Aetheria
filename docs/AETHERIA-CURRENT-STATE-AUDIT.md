# Aetheria Current State Audit (Pre-Forma v0.4.6 Upgrade Baseline)

This document captures the verified state of the Aetheria repository (`https://github.com/jlsrngo/Aetheria.git`, workspace `e:/JS/Aetheria`) **prior to upgrading Forma from pinned commit `5cecae8` to upstream `v0.4.6` (`48d3a98`)**. All findings, file paths, symbol names, and test counts were directly observed in source files and tool outputs.

---

## 1. Repository & Upstream Pin Baseline

- **Branch:** `main`
- **Baseline `HEAD` Commit:** `fa84669ae2451f75b6f43de0bfdafda58a5a166e` (clean working tree; synchronized with `origin/main`)
- **Last Observed Prior Reference:** `b826e636ce26b614ab5779aea2a99a135378ebf1` (`fix(render,engine): wire Normal mips, double-sided, alpha cutoff, surface_mode, and sidecar materials`)

### Commits Landed Between `b826e63` and Baseline `fa84669` (12 Commits)

| Commit | Summary |
|---|---|
| `f5eb99d` | `chore: ignore forma-100 benchmark output and drop ignored live TTS test` |
| `4503ef0` | `feat(forma-core): unify MeshBvh, add SurfaceTriMeshView, quad-aware tangents, Hammersley AO, and extended selectors` |
| `1a7c078` | `feat(material-core): add TileImage, colorspace/OKLab, micro-detail, filters, PBR classifier, packer, and layer/paint extensions` |
| `5bb5b94` | `feat(aetheria-render): add MToon alpha-blend pipelines and explicit scalar PBR factors` |
| `a1db4f9` | `feat(aetheria-engine): wire raytraced mesh maps and AO/alpha-blend preview, update audit status` |
| `6f342fc` | `docs: add canonical architecture contracts and redirect legacy ARAH-PENGERJAAN stubs` |
| `48a6551` | `docs: align AGENTS, README, docs index, and rename project vision to English` |
| `170ee49` | `docs: remove legacy ARAH-PENGERJAAN redirect stubs and record mapping in AGENTS.md` |
| `a40229e` | `docs: translate universal-parametric-engine notes to English` |
| `7dde2fa` | `refactor(kernels): replace [PERIKSA] with [CHECK] and translate validation errors to English` |
| `d6447e5` | `refactor(aetheria-render): replace [PERIKSA] with [CHECK] and translate diagnostics to English` |
| `fa84669` | `refactor(engine,scripts): replace [PERIKSA] with [CHECK] and translate errors and reference docs to English` |

### Pre-Upgrade Forma Upstream Pin Provenance

- **Lock file:** `core/forma-upstream.lock.json`
- **Pinned Upstream SHA:** `5cecae80d791c63d0e9524996b51a3183d6f472c` (`Merge pull request #165 from wrong-nebula/chore/rust-safety-and-workspace-lints`)
- **Recorded Crate Version (Stale Metadata):** `0.4.2`
- **Actual Upstream Ancestry:** `5cecae8` is **8 commits after upstream tag `v0.4.5` (`afa9ca5`)** (which itself follows `v0.4.2` [`2d6fa78`]).
  - **Root cause of version mismatch:** `scripts/forma-sync.mjs::readCrateVersion` scanned only individual crate `Cargo.toml` files in order (`forma-core`, `forma-lang`, `forma-print`, `forma-wasm`). Because `forma-core`, `forma-lang`, and `forma-wasm` inherit `version.workspace = true`, the regex skipped them and picked up `version = "0.4.2"` hardcoded inside `core/forma-print/Cargo.toml`, ignoring the upstream workspace root `Cargo.toml`.
- **Vendored Forma Scope (Baseline):** 4 upstream crates (`forma-core`, `forma-lang`, `forma-print`, `forma-wasm`), totaling **86 tracked files** (**15 patched**, **29 registered Aetheria overlays**, **42 identical**).

---

## 2. Core Architecture & Workspace Dependency Map (21 Workspace Members)

Root `Cargo.toml` defines 21 Rust workspace members (Edition 2021, MSRV `1.82`, `GPL-3.0-or-later`):

| Crate | Direct Internal Dependencies | Direct Dependents | Role / Audit Status |
|---|---|---|---|
| `aetheria-desktop` (`src-tauri`) | `aetheria-engine` | *(binary shell)* | Clean Tauri v2 desktop wrapper. |
| `aetheria-engine` | `forma-core`, `forma-lang`, `material-core`, `material-lang`, `motion-core`, `motion-lang`, `rig-core`, `rig-lang`, `aetheria-render` | `aetheria-desktop` | Host orchestration, HTTP/IPC tools, Universal Construction. Must route through `aetheria-render` for `FormaSceneSession` (Finding `F2`). |
| `aetheria-render` | `material-core`, `motion-core`, **`motion-lang`**, `rig-core`, `rig-lang`, `forma-core`, `forma-lang`, `forma-print`, **`hullyeah-core`**, **`jolteon-bvh`**, **`jolteon-cpu`**, **`jolteon-ir`** | `aetheria-engine` | Monolithic hub violating renderer boundaries (`F2`, `F3`, `F4`, `F6`). `motion-lang` & `jolteon-bvh` have 0 direct imports; `hullyeah-core` & `jolteon-{ir,cpu}` are test-only. |
| `forma-core` | *(none)* | `forma-lang`, `forma-print`, `forma-wasm`, `rig-{core,lang}`, `motion-core`, `material-{core,lang}`, `aetheria-render`, `aetheria-engine` | Leaf pure-CPU geometry kernel (`PolyMesh`, booleans, bevels, BVH, surface signals). |
| `forma-lang` | `forma-core` | `forma-print`, `forma-wasm`, `aetheria-render`, `aetheria-engine` | Forma-Pipe/Compact DSL, GBNF, and in-process `workflow` module. |
| `forma-print` | `forma-core`, `forma-lang` | `aetheria-render` *(only)* | Library-only 3D-print DFM/orientation/3MF/STEP exporter (misplaced behind `aetheria-render`, `F2`). |
| `forma-wasm` | `forma-core`, `forma-lang` | *(standalone `cdylib`)* | Clean browser WASM FFI bindings. |
| `rig-core` | `forma-core`, `bonedry-core`, `bonedry-bind`, `bonedry-solve`, **`bonedry-lint`** | `rig-lang`, `aetheria-render`, `aetheria-engine` | Pure-CPU DAG skeleton/IK/skinning kernel; duplicates some `bonedry-*` math (`F5`), has state mutation bug in `evaluate()` (`F1`). `bonedry-lint` unused. |
| `rig-lang` | `rig-core`, `forma-core` | `aetheria-render`, `aetheria-engine` | Pure-CPU Rig-Pipe parser/evaluator; missing GVB/CoR exposure (`F9`). |
| `motion-core` | `forma-core` | `motion-lang`, `aetheria-render`, `aetheria-engine` | Pure-CPU motion/physics/XPBD kernel; contains unused `SimulationWorld.chains` (`F7`) and duplicate inertia math (`F5`). |
| `motion-lang` | `motion-core` | `aetheria-render` *(unused)*, `aetheria-engine` | Universal Motion JSON v1 & GBNF validator. |
| `material-core` | `forma-core` | `material-lang`, `aetheria-render`, `aetheria-engine` | Clean CPU Material IR DAG & texture baker; `height_to_normal_rgba` sign mismatch (`F-12`). |
| `material-lang` | `material-core`, `forma-core` | `aetheria-engine` | Clean DSL & sidecar parser; part-level binding granularity mismatch (`F-24`). |
| `bonedry-core`, `bonedry-bind`, `bonedry-solve`, `bonedry-lint` | *(internal hierarchy)* | `rig-core` | Vendored `wrong-nebula/bonedry`; `bonedry-lint` has 0 workspace imports (`F5`). |
| `hullyeah-core` | *(none)* | `aetheria-render` *(only)* | Vendored geometry conditioning; 0 runtime callers outside tests (`F3`). |
| `jolteon-ir`, `jolteon-bvh`, `jolteon-cpu` | *(internal hierarchy)* | `aetheria-render` *(only)* | Vendored second CPU path-tracing/EEVEE renderer; 0 runtime callers (`F4`). |

---

## 3. End-to-End Rendering & Material Audit Summary (10 Traced Paths)

| # | Audited Capability | Status | Key Pre-Upgrade Verification Summary |
|---|---|---|---|
| 1 | **Normal map & mip handling** | Partial / Defects | Renormalized vector mip generation (`renderer.rs:1168-1188`), `Rgba8Unorm` binding, `TANGENT.w` handedness, and Z-up→Y-up tangent conversion work. Defects: missing `@builtin(front_facing)` flip (`F-01`), `stage.rs` inverse-transpose tangent bug (`F-13`), `[1,0,0,1]` degenerate fallback (`F-28`), `+gy` vs `-dh_db` in `pack.rs` (`F-12`). |
| 2 | **Double-sided rendering** | Broken on backfaces & shadows | Rasterizer `nocull` pipelines and outline suppression work, but shaders omit `@builtin(front_facing)` (`F-01`) and `shadow_depth_pipeline` always back-face culls (`F-02`). |
| 3 | **Alpha cutoff & transparency (`MASK` / `BLEND`)** | Broken (multiple bugs) | Double opacity multiplication `opacity²` (`F-03`); solid shadows for `MASK` cutouts (`F-04`); untextured Forma alpha < 1.0 loses `BLEND` (`F-05`); untextured `MASK` never discards and `OPAQUE` leaks alpha (`F-06`); no back-to-front sorting for transparent items (`F-14`). |
| 4 | **`FacePatch` alpha blending vs MToon blending** | Broken in NprV3 | `alpha_mtoon_*` correctly disables MRT1–3 writes, whereas NprV3 `FacePatch` (`alpha_pipeline`) leaves `ColorWrites::ALL`, corrupting MRT1–3 and drawing false outline rings (`F-07`). Also misses alpha blend on `CutoutPart`/`Backdrop25d` (`F-15`). |
| 5 | **Surface mode (`standard` / `face_sdf` / `anisotropic_strand`)** | Partial / Defects | Explicit `"standard"` is omitted on export and overridden by name heuristics (`F-08`); `face_sdf` overwrites `mtoon_params.xy` (`shadeShift`/`shadeToony`) and assumes planar front UVs incompatible with LSCM heads (`F-09`); `anisotropic_fiber.json` lacks `toon.surfaceMode` (`F-27`). |
| 6 | **Height / parallax mapping** | Partial | Single-tap offset limiting works identically in NprV2/NprV3, but uses hard-coded `height_scale = 0.015`, mip-0 sampling, and `±0.04` clamp wider than 8px UV gutters (`F-16`). |
| 7 | **Material sidecar loading (`*.material.json`)** | Incomplete / Buggy | `forma_resolve_material_system` ignores `outputPaths` (plural), reads dead `scriptPath`, skips non-`autoRig` exports, and doesn't re-validate derived sidecar path with `contains_path` (`F-10`). |
| 8 | **PBR map preservation (GLB roundtrip)** | Broken | `albedo`, `normal`, `orm`, `emissive`, `height` roundtrip; `enrich_baked_maps_with_mesh_maps` overwrites combined AO with raytraced-only AO (`F-11`); `thickness`, `bent_normal`, `position`, `id` are baked then discarded (`F-18`, `F-21`); scalar PBR factors neutralized (`F-19`); AO-only glTF defaults to 100% metal (`F-20`); `baseColorFactor` sRGB vs linear mismatch (`F-22`); `emissiveFactor` lost on textured parts (`F-23`). |
| 9 | **Material binding & semantic selectors** | Mismatch + Gamma bug | `material-lang` binds 1 material per whole part rather than per-face (`F-24`); `forma_texture_painter.rs` passes Forma sRGB colors as linear `base_color` (`F-25`). |
| 10 | **Preview rendering vs exported GLB parity** | Multiple divergences | `autoRig: true, view: "mtoon"` matches NprV2 GLB; non-`mtoon` views, `autoRig: false` exports, `arbitrary_rig` exports (`F-26`), `NprV3` vs `NprV2` (`F-15`), and `stage.rs` GLB props (`F-13`) diverge. |

---

## 4. Classified Pre-Upgrade Findings Register

### A. Architectural, Rig, Motion, Construction & Integration Findings (`F1`–`F12`)

| ID | Class | Location | Symbol / Function | Impact & Recommended Correction |
|---|---|---|---|---|
| **F1** | Confirmed bug | `core/rig-core/src/{rig_scene,constraints}.rs`, `core/rig-lang/src/lib.rs`, `core/aetheria-render/src/rig_core_bridge.rs` | `RigSystem::evaluate`, `evaluate_rig_constraints`, `eval_rig_pipe_to_render_meshes` | Mutates `bone.local_rot`/`local_pos` in-place; called inside `rig-lang` AND once per bound part in `rig_core_bridge.rs`, applying `driver`s 2×..N+1× across parts. **Fix:** make `RigSystem::evaluate(&self)` non-mutating using a transient pose buffer and evaluate once per frame. |
| **F2** | Architectural problem | `core/aetheria-render/Cargo.toml`, `core/aetheria-render/src/parametric/{forma_bridge,*}.rs` | `FormaSceneSession`, `new_sandboxed_forma_scene` | `aetheria-engine` (`universal_construction`, `compositional_kernel`, `rig_studio`, `character_preview`) must import Forma sessions via `aetheria-render`. **Fix:** relocate `FormaSceneSession` + `forma-print` bridge to `forma-lang` / session crate. |
| **F3** | Incomplete integration | `core/aetheria-render/src/parametric/hullyeah_bridge.rs`, `core/hullyeah-core/` | `hullyeah_*_forma` | 0 runtime callers outside unit tests; overlaps `forma-core` remesh/repair/BVH/UV. **Fix:** promote needed algorithms into `forma-core::enhanced` or remove dead dep from `aetheria-render`. |
| **F4** | Architectural problem | `core/aetheria-render/{Cargo.toml,src/jolteon_bridge.rs}`, `core/jolteon-*` | `render_forma_scene_offline_cpu` | Second CPU renderer inside `aetheria-render` with 0 runtime callers (`jolteon-bvh` has 0 imports). **Fix:** remove unused dep / gate behind explicit feature flag or remove unused crates. |
| **F5** | Technical debt | `core/rig-core/src/{bonedry_bridge,gvb,skinning,constraints}.rs`, `core/motion-core/src/forma_bridge.rs` | `bind_forma_mesh_geodesic_voxel`, `solve_fabrik_on_skeleton`, `exact_polyhedral_mass_inertia` | `rig-core` depends on 4 `bonedry-*` crates (`bonedry-lint` unused) while re-implementing GVB/CoR/FABRIK/DQS/LBS; `motion-core` duplicates inertia. **Fix:** drop `bonedry-lint` or wire it, and deduplicate solvers. |
| **F6** | Architectural problem | `core/aetheria-render/src/{skeleton,constraints,control_rig,ik,skin25d,auto_weight,spring,angular_spring,vrm_spring,physics,procedural*,decal_paint,face_atlas}.rs` | `WorldSkeleton::solve`, `solve_ccd_ik_chain`, `apply_vrm_spring_bones`, etc. | Parallel 22-bone humanoid rigging, spring physics, locomotion, and 2D texture synthesis still reside inside `aetheria-render`. **Fix:** migrate pure-CPU logic to `rig-core`, `motion-core`, and `material-core`. |
| **F7** | Incomplete integration | `core/motion-core/src/{kernel,world}.rs`, `core/aetheria-render/Cargo.toml` | `KinematicChain`, `SimulationWorld::chains` | `SimulationWorld::step_fixed` never updates `self.chains`; `aetheria-render` carries unused `motion-lang` dep. **Fix:** remove `motion-lang` dep from render and route kinematics through `rig-core`. |
| **F8** | Incomplete integration | `core/aetheria-engine/src/studio/universal_construction/{ir,grammar,planner}.rs` | `ConstructionIr::{overall_bounds,reference_hints}`, `ComponentNode::rig_group`, `compile_ir_to_forma_pipe` | Declared IR fields are never read; `grammar::compile_ir_to_forma_pipe` is dead code duplicated by `planner.rs`; `autoRig` ignores `rig_group`. **Fix:** unify compiler helper and enforce/wire fields. |
| **F9** | Incomplete integration | `core/aetheria-engine/src/studio/compositional_kernel.rs`, `core/rig-lang/src/lib.rs` | `get_compositional_grammars`, `evaluate_compositional_scene` | Omits `material-lang` GBNF/IR; Motion runs disconnected from Forma/Rig outputs; `rig-lang` lacks `bind_gvb`/CoR ops. |
| **F10** | Performance concern | `core/aetheria-render/src/rig_core_bridge.rs:89-104` | `eval_rig_pipe_to_render_meshes` | Calls `rig.evaluate()` redundantly per bound part instead of once per frame. |
| **F11** | Performance concern | `core/aetheria-engine/src/studio/universal_construction/planner.rs:149-206` | `plan_and_build` | Rebuilds every `FlushWith` component twice from scratch (throwaway `FormaSceneSession` + main session). |
| **F12** | Potential regression | `core/aetheria-render/src/rig_core_bridge.rs:13-85` | `build_skinned_mesh_data` | Hardcodes `[0,0]` UVs, dummy tangents, and skips Z-up → Y-up transform unlike `export_arbitrary_rig_glb_bytes`. |

### B. Rendering & Material Findings (`F-01`–`F-28`)

- **Confirmed bugs (`F-01`–`F-15`, `F-19`, `F-20`, `F-22`, `F-23`, `F-25`):**
  - **`F-01`** (`toon.wgsl`, `toon_gbuffer.wgsl::fs_main`): Double-sided backfaces do not flip normals via `@builtin(front_facing)`.
  - **`F-02`** (`renderer.rs:484`, `gbuffer_pass.rs:1032`): `shadow_depth_pipeline` hardcodes `Face::Back`, preventing double-sided shadow casting.
  - **`F-03`** (`bake.rs:513`, `character_preview.rs:355`, `gltf_actor.rs:624`): Opacity is squared (`opacity²`) when both `albedo.a` and `opacity_texture_png` carry opacity.
  - **`F-04`** (`shadow_depth.wgsl`, `renderer.rs:483`): Shadow pass has `fragment: None`, casting solid rectangles for `MASK` materials.
  - **`F-05`** (`character_preview.rs:478`): Untextured Forma parts with `color[3] < 1.0` drop `alphaMode: "BLEND"` under `autoRig`.
  - **`F-06`** (`toon.wgsl:352,411`, `toon_gbuffer.wgsl:335,370`): Untextured `MASK` skips alpha discard and untextured `OPAQUE` leaks `base_color.a` into output alpha.
  - **`F-07`** (`gbuffer_pass.rs:357-363`, `toon_gbuffer.wgsl:328`): `FacePatch` (`alpha_pipeline`) writes `ColorWrites::ALL` to MRT1–3 and lacks depth bias, creating false outline halos in NprV3.
  - **`F-08`** (`rigged_glb.rs:583`, `gltf_model.rs:331`, `gltf_actor.rs:1267`): Explicit `surfaceMode: "standard"` is omitted and overridden by name heuristics.
  - **`F-09`** (`gltf_actor.rs:1268`, `toon.wgsl:233`, `toon_gbuffer.wgsl:245`): `face_sdf` overwrites `mtoon_params.xy` and evaluates nose/brow SDFs in planar `[0..1]` UVs incompatible with LSCM heads.
  - **`F-10`** (`rig_studio.rs:726-756,790,1429`): Sidecar `.material.json` discovery ignores `outputPaths`, checks unused `scriptPath`, skips non-`autoRig` exports, and skips `contains_path` check on derived sidecar path.
  - **`F-11`** (`forma_texture_painter.rs:175`): `maps.ao_map` overwrites combined `min(ev.ao, rt_ao)` with raytraced-only AO, losing procedural AO on GLB export/re-import.
  - **`F-12`** (`pack.rs:113` vs `bake.rs:477`): `height_to_normal_rgba` uses opposite Y-slope sign relative to `bake_material` and glTF `+v = +B`.
  - **`F-13`** (`stage.rs:354-422`): GLB prop loader transforms tangents by inverse-transpose (`normal_transform`) and drops PBR maps past `textures[0]`.
  - **`F-14`** (`renderer.rs:1932`, `gbuffer_pass.rs:1208`): `alpha_blend` Toon/MToon items lack back-to-front depth sorting.
  - **`F-15`** (`toon_gbuffer.wgsl`, `gbuffer_pass.rs`): NprV3 omits custom MToon `rim_color`/`rim_lift`, `forehead_lift`, warm SSS terminator, painterly finish, and alpha blend on `CutoutPart`/`Backdrop25d`.
  - **`F-19`** (`gltf_actor.rs:1338`, `character_preview.rs:483`): `prim.mtoon.shade_color.is_some()` disables scalar `has_explicit_pbr_factors` for all `autoRig` exports.
  - **`F-20`** (`gltf_actor.rs:734`, `gltf_model.rs:289`): glTF models with `occlusionTexture` and omitted `metallicRoughnessTexture`/`metallicFactor` get glTF default `metallicFactor = 1.0` packed into `orm.B`, turning matte models metallic.
  - **`F-22`** (`rigged_glb.rs:511` vs `forma-core/src/export.rs:65` & `toon.wgsl:227`): Color-space mismatch (`rigged_glb.rs` emits sRGB factors while `forma-core` & glTF 2.0 emit linear factors; shaders decode sRGB again).
  - **`F-23`** (`gltf_actor.rs:1151`, `toon.wgsl:325`): Uniform `emissiveFactor` without `emissiveTexture` is dropped on textured primitives.
  - **`F-25`** (`forma_texture_painter.rs:61-65`, `character_style.rs:231`): Passes Forma sRGB `base_rgba` into linear `material-core` inputs (double-gamma lightening).
- **Architectural / Incomplete / Performance / Technical Debt (`F-16`, `F-17`, `F-18`, `F-21`, `F-24`, `F-26`, `F-27`, `F-28`):**
  - **`F-16`**: Single-tap mip-0 height offset limiting with hardcoded `height_scale = 0.015`.
  - **`F-17`**: Samplers force `ClampToEdge`; `data_sampler` disables anisotropy (`anisotropy_clamp = 1`).
  - **`F-18` / `F-21`**: `enrich_baked_maps_with_mesh_maps` raytraces 4 auxiliary maps (`thickness`, `bent_normal`, `position`, `id`) per part that are immediately dropped before GLB export.
  - **`F-24`**: `material-lang` resolves per-part rather than per-face `Tag`/`MatId`.
  - **`F-26`**: `export_arbitrary_rig_glb_bytes` omits materials, UVs, tangents, and textures.
  - **`F-27`**: Dead `paint_procedural_part_texture_png` fallback in `character_preview.rs` and missing `toon.surfaceMode` on `presets/anisotropic_fiber.json`.
  - **`F-28`**: `squash_stretch` vertex normal skew (`mat3(model)` instead of cofactor matrix) and `[1,0,0,1]` fallback tangent collinear with `±X`.

---

## 5. Pre-Upgrade Baseline Verification Results

### Executed Checks & Test Suites (Commit `fa84669`, Clean Tree)

| Check / Suite | Command | Result |
|---|---|---|
| Forma sync verification | `node scripts/forma-sync.mjs --pin 5cecae8 --src .cache/forma-upstream --check` | **OK** (`pin=5cecae8 crates=4 files=86 patched=15 overlays=29`) |
| Workspace compile & lints | `cargo check --workspace --tests` | **PASS** (0 errors, 0 warnings; `21.47s`) |
| `forma-wasm` (native) | `cargo check -p forma-wasm` | **PASS** (`0.45s`) |
| `forma-wasm` (`wasm32-unknown-unknown`) | `cargo check -p forma-wasm --target wasm32-unknown-unknown` | **PASS** (`11.43s`) |
| `forma-core` (17 binaries) | `cargo test -p forma-core` | **PASS — 146 passed, 0 failed** |
| `forma-lang` (10 binaries) | `cargo test -p forma-lang` | **PASS — 61 passed, 0 failed** |
| `forma-print` (2 binaries) | `cargo test -p forma-print` | **PASS — 76 passed, 0 failed** (`71 + 5`) |
| `material-core` (6 binaries) | `cargo test -p material-core` | **PASS — 26 passed, 0 failed** |
| `material-lang` (`lang_gates_tests`) | `cargo test -p material-lang` | **PASS — 3 passed, 0 failed** |
| `motion-core` (`lib`) | `cargo test -p motion-core` | **PASS — 18 passed, 0 failed** |
| `motion-lang` (3 binaries) | `cargo test -p motion-lang` | **PASS — 14 passed, 0 failed** |
| `rig-core` (`lib`) | `cargo test -p rig-core` | **PASS — 4 passed, 0 failed** |
| `rig-lang` (`rig_kernel_benchmarks`) | `cargo test -p rig-lang` | **PASS — 6 passed, 0 failed** |
| `aetheria-render` (lib + contract + bridge) | `cargo test -p aetheria-render --lib --test material_contract_tests --test rig_core_bridge_test` | **PASS — 135 passed, 0 failed** (`129 + 5 + 1`) |
| `aetheria-engine` (`--lib`) | `cargo test -p aetheria-engine --lib` | **PASS — 418 passed, 0 failed** |
| **Total Baseline Rust Tests Run** | *(sum across executed suites)* | **907 passed, 0 failed** |

### Pre-Upgrade `forma-core::kernel_quality` Benchmark Metrics

- **Boolean Fuzz:**
  - `generic`: `ops=1500 Err=0 topo_bad=0 (touch=0, overlap=0) vol_bad=0/500 t=36.41s`
  - `aligned/koplanar`: `ops=1500 Err=0 topo_bad=33 (touch=13, overlap=20) vol_bad=25/468 t=31.68s`
  - `touching/grazing`: `ops=900 Err=0 topo_bad=0 (touch=0, overlap=0) vol_bad=0/300 t=1.00s`
- **E1 Loft:** `sphere K=5/9/17`: `max_rad_err = 5.84% / 1.56% / 0.48%`, `max_dih = 39.0 / 19.5 / 9.8 deg`; `vase K=6`: `max_rad_err=0.0376`, `watertight=true`
- **E2 Sheet:** `5x5`: `faces=48 max_err=0.0303 max_dih=13.8 deg wt=true`; `7x7`: `faces=96 max_err=0.0193 max_dih=10.4 deg wt=true`
- **E3 Remesh:** `kotak` (`0` / `0.05`): `wt=true vol/v0=1.000 corner_err=3.9% / 2.8%`; `pelat` (`0` / `0.05`): `wt=true vol/v0=1.000`; `silinder` / `bola`: `wt=true vol/v0=1.0000`
- **E5 Ops:** `deform_bend 90deg`: `faces=768 wt=true`; `solidify(0.05) sphere`: `faces=576 wt=true`; `decimate(0.25) sphere`: `faces 1104->552 hausdorff/diag=0.56%`; `sweep helix`: `faces=98 wt=true`

### Baseline Checks Marked `NOT RUN` (Deferred to Post-Sync Full Gate)

- `aetheria-render` standalone visual binary (`m6_visual_regression`, `parametric_engine_gate`), `aetheria-engine` integration tests, frontend `vite build` / `tsc` / `vitest`, Playwright E2E, and visual regression script were **NOT RUN** on the pre-upgrade baseline (verified via `npm run test:fast` after sync in [`AETHERIA-POST-SYNC-STATUS.md`](AETHERIA-POST-SYNC-STATUS.md)).

---

## 6. Prioritized Recommendations (Independent of Forma Sync)

1. **P0 — Fix active rendering & rigging correctness bugs:** `RigSystem::evaluate` non-mutating pose buffer (`F1`), double-sided `@builtin(front_facing)` + nocull shadows (`F-01`, `F-02`), `opacity²` double-multiply (`F-03`), `FacePatch` NprV3 `aux_mask` (`F-07`), linear vs sRGB `baseColorFactor` reconciliation (`F-22`, `F-25`), and `enrich_baked_maps_with_mesh_maps` AO overwrite (`F-11`).
2. **P1 — Fix shader/material/sidecar parity gaps:** cutout shadows (`F-04`), untextured alpha/mask handling (`F-05`, `F-06`), `surfaceMode: "standard"` + `face_sdf` LSCM incompatibility (`F-08`, `F-09`), `forma_resolve_material_system` `outputPaths` + `contains_path` (`F-10`), `stage.rs` tangents/PBR (`F-13`), AO-only glTF metallic default (`F-20`), `emissiveFactor` on textured draws (`F-23`), transparent sort (`F-14`), sampler repeat/anisotropy (`F-17`), and NprV3 parity (`F-15`).
3. **P2 — Clean architectural boundaries:** Extract `FormaSceneSession` + `forma-print` out of `aetheria-render` (`F2`), decide retention vs removal of zero-caller crates (`hullyeah-core` `F3`, `jolteon-*` `F4`, `bonedry-lint` `F5`), remove unused dependencies (`motion-lang`, `jolteon-bvh` from `aetheria-render`), and wire `universal_construction` (`F8`, `F11`) + `compositional_kernel` (`F9`).
