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
- camera projection, lighting execution, and OKLab color-space math (`oklab.rs`);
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
| Shading, cel-ramp smoothness, shadow bias, outline thickness/artifacts, rim light, bloom, tone-mapping, MSAA, or GPU pass speed | `core/render-gpu/src/{renderer,gbuffer_pass,render_settings,camera,oklab,mesh}.rs` + `core/render-gpu/src/*.wgsl` | `render-gpu` owns GPU visual execution and lookdev shaders. |
| Offline CPU path-traced / OpenPBR reference rendering | `core/render-cpu/src/cpu/` (wired via `core/scene-core/src/bridges/jolteon_bridge.rs`) | Single authoritative CPU visual oracle. |
| Post-render multi-shot transitions or compositor color/bloom grading | `core/scene-core/src/{sequencer,compositor}/` | Scene-level sequencing and RGBA compositor passes. |
| Blocky/rough silhouettes, bad topology, or seam artifacts | `core/geometry/src/` (geometry) & `core/conditioning/src/` (conditioning/UVs) | Do NOT try to hide bad geometry inside a shader hack. |
| Flat or muddy textures / wrong colors / missing AO | `core/material/src/` & `core/scene-core/assets/style_packs.json` | Textures & palettes belong to `core/material` / StylePacks. |
| Stretched joints / broken skinning in poses | `core/rigging/src/` | Deformation belongs to `core/rigging`. |
| Stiff motion or clipping cloth | `core/motion/src/core/{jolt_physics,xpbd_softbody,interpolation}.rs` | Physics & motion belong to `core/motion`. |

## 5. Implementation Reference (Current `main`)

- **Pure leaf crate:** `core/render-gpu/src/` — 7 Rust modules (`camera.rs`, `gbuffer_pass.rs`, `lib.rs`, `mesh.rs`, `oklab.rs`, `render_settings.rs`, `renderer.rs`) + 7 WGSL shaders.
- **CPU Oracle:** `core/render-cpu` via `core/scene-core/src/bridges/jolteon_bridge.rs`.
- **Video output:** `core/scene-core/src/video_export.rs` pipes rendered RGBA frames from `UnifiedScene` (`render_sequenced_frame_rgba` / `render_frame_with_backend`) + `core/audio` tracks directly into FFmpeg H.264/AAC MP4.
- **Tests:** `cargo test -p render-gpu` and `core/scene-core/tests/{unified_kernel_e2e,universal_pipeline_e2e}.rs` + `core/studio-host/tests/runtime_authority_and_character_benchmark_e2e.rs`.

## 6. Governing Rule

**`core/render-gpu` owns GPU visual execution, never upstream domain semantics.** Keep `core/render-gpu` a pure leaf crate with zero competing renderers.
