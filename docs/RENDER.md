# Aetheria Render — GPU Rendering & Lookdev Execution Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** GPU Renderer (`core/render-gpu`) + Offline CPU Oracle (`core/render-cpu`)

## 1. Purpose

`core/render-gpu` is Aetheria’s sole GPU rendering engine (`wgpu` + WGSL). It is a **pure leaf GPU execution crate** that accepts render-ready `MeshData`, baked textures, `Camera3D`, and `NprV3Settings` and produces final RGBA frames across Aetheria’s target visual styles:
1. **Priority #1:** Smooth Anime Film (Genshin-grade cel/toon shading, clean outlines, hair specular, soft rim lighting).
2. **Priority #2:** Stylized 3D.
3. **Priority #3:** Semi-Realistic PBR.

For offline CPU ground-truth rendering and visual oracle comparison, `core/render-cpu` (OpenPBR) is invoked via `core/scene-core/src/bridges/jolteon_bridge.rs`.

## 2. Stable Responsibilities

`core/render-gpu` is the sole authoritative owner within Aetheria for:
- `wgpu` GPU device/pipeline/buffer/texture lifecycle;
- G-Buffer, NPR/MToon/PBR shading, shadow, outline, bloom/post-process, and compositing WGSL passes;
- camera projection, lighting execution, and OKLab color-space math (`core/render-gpu/src/color/oklab.rs`);
- headless RGBA frame readback for Studio previews, `CompositorStack` / `ShotSequencer` passes, and native FFmpeg MP4 export (`core/scene-core/src/video_export.rs`).

## 3. Explicit Non-Responsibilities (Zero Domain-Kernel Dependencies)

`core/render-gpu` holds **ZERO** Cargo dependencies on internal domain kernels (`geometry`, `conditioning`, `rigging`, `motion`, `material`, `render-cpu`, `gltf`). It must NEVER own:
- geometry construction, mesh repair, or procedural asset generators;
- skeleton/IK/skinning/deformation math;
- animation timelines, motion blending, or physics/cloth simulation;
- material graph evaluation or CPU texture baking;
- asset catalogs, VRM/glTF loaders, or Studio UI workflows.

## 4. Where to Implement Rendering & Visual Quality Improvements (Never Build a Tandingan)

**Hard rule:** Never add a second GPU renderer (no Three.js, no browser WebGL2 authoring replacement, no Chrome/Edge CDP screen capture). Route visual fixes strictly by root cause:

| Visual Issue / Improvement Needed | Exact Place to Implement | Why |
|---|---|---|
| Shading, cel-ramp smoothness, shadow bias, outline thickness/artifacts, rim light, bloom, tone-mapping, MSAA, or GPU pass speed | `core/render-gpu/src/{pipeline,scene,color}/` + `core/render-gpu/src/shaders/*.wgsl` | `render-gpu` owns GPU visual execution and lookdev shaders. |
| Offline CPU path-traced / OpenPBR reference rendering | `core/render-cpu/src/cpu/` (wired via `core/scene-core/src/bridges/jolteon_bridge.rs`) | Single authoritative CPU visual oracle. |
| Post-render multi-shot transitions or compositor color/bloom grading | `core/scene-core/src/{sequencer,compositor}/` | Scene-level sequencing and RGBA compositor passes. |
| Blocky/rough silhouettes, bad topology, or seam artifacts | `core/geometry/src/` (geometry) & `core/conditioning/src/` (conditioning/UVs) | Do NOT try to hide bad geometry inside a shader hack. |
| Flat or muddy textures / wrong colors / missing AO | `core/material/src/` & `core/scene-core/assets/style_packs.json` | Textures & palettes belong to `core/material` / StylePacks. |
| Stretched joints / broken skinning in poses | `core/rigging/src/` | Deformation belongs to `core/rigging`. |
| Stiff motion or clipping cloth | `core/motion/src/core/{sim/jolt_physics,sim/xpbd_softbody,timeline/interpolation}.rs` | Physics & motion belong to `core/motion`. |

### Adding a new module in the render crates

General rules live in [ARCHITECTURE.md](ARCHITECTURE.md) §3; the render crates group by concern inside their existing roots (no forced `core/`/`lang/` — they are execution crates, not domain kernels). If no row fits, extend an existing module instead of inventing a new folder.

| New module kind | Exact folder | Declare / re-export |
|---|---|---|
| New GPU forward/G-buffer pass, shadow pass, or renderer settings | `core/render-gpu/src/pipeline/` + WGSL in `core/render-gpu/src/shaders/` | `pub mod` in `pipeline/mod.rs`; re-export module at crate root in `lib.rs` (`pub use pipeline::<module>;`) so `render_gpu::<module>` stays valid; `include_str!("../shaders/…")` |
| Camera model or prepared mesh/vertex data | `core/render-gpu/src/scene/` | `pub mod` in `scene/mod.rs` + root re-export in `lib.rs` |
| Color-space math (Oklab successors) | `core/render-gpu/src/color/` | `pub mod` in `color/mod.rs` + root re-export in `lib.rs` |
| CPU BVH / spatial acceleration | `core/render-cpu/src/bvh/` | Follow `bvh/mod.rs` pattern |
| CPU scene IR (materials, textures, shader IR, scene data) | `core/render-cpu/src/ir/` | Follow `ir/mod.rs` pattern |
| Path-tracing engine, BSDF, sampling, environment, volumes, oracle | `core/render-cpu/src/cpu/path/` | `pub mod` in `path/mod.rs` + `pub use path::<module>` in `src/cpu/mod.rs` (keeps `render_cpu::cpu::<module>` valid) |
| Fast/preview or real-time CPU engine mode | `core/render-cpu/src/cpu/preview/` | `pub mod` in `preview/mod.rs` + `pub use preview::<module>` in `src/cpu/mod.rs` |
| Post: denoise, tonemap/color management, image encode/decode | `core/render-cpu/src/cpu/post/` | `pub mod` in `post/mod.rs` + `pub use post::<module>` in `src/cpu/mod.rs` (include-only data files like `filmic_lut.rs` stay beside `postfx.rs`, undeclared) |
| Scene loaders (glTF/OBJ/STL/USD/.blend), procedural fixtures | `core/render-cpu/src/cpu/assets/` | `pub mod` in `assets/mod.rs` + `pub use assets::<module>` in `src/cpu/mod.rs` |
| Blender background-process interop | `core/render-cpu/src/cpu/blender/` (script ships alongside) | Native-only `#[cfg(not(target_arch = "wasm32"))]` in `blender/mod.rs` + cfg'd re-export in `src/cpu/mod.rs` |

**Steps:** create the file in the folder above → declare in its `mod.rs` → re-export at the parent level (`render-gpu` root / `render-cpu::cpu`) so existing public paths never break → shaders/data via correct relative `include_str!` depth → **never add domain-kernel dependencies to `render-gpu`** (pure leaf) and never move geometry/rigging/motion/material semantics into render → tests (in-file or `tests/` style) → update §4/§5 here → `cargo check -p <render-crate> --tests` + `cargo test -p <render-crate>`.

## 5. Implementation Reference (Current `main`)

- **Pure leaf crate:** `core/render-gpu/src/` — grouped modules (`pipeline/{renderer,gbuffer_pass,csm_shadows,render_settings}`, `scene/{camera,mesh}`, `color/oklab`; historical `render_gpu::<module>` paths kept via root re-exports) + 7 WGSL shaders in `shaders/`.
- **CPU Oracle:** `core/render-cpu` (`bvh/`, `ir/`, `cpu/{path,preview,post,assets,blender}/`) via `core/scene-core/src/bridges/jolteon_bridge.rs`.
- **Video output:** `core/scene-core/src/video_export.rs` pipes rendered RGBA frames from `UnifiedScene` (`render_sequenced_frame_rgba` / `render_frame_with_backend`) + `core/audio` tracks directly into FFmpeg H.264/AAC MP4.
- **Tests:** `cargo test -p render-gpu` and `core/scene-core/tests/{unified_kernel_e2e,universal_pipeline_e2e}.rs` + `core/studio-host/tests/runtime_authority_and_character_benchmark_e2e.rs`.

## 6. Governing Rule

**`core/render-gpu` owns GPU visual execution, never upstream domain semantics.** Keep `core/render-gpu` a pure leaf crate with zero competing renderers.
