# Aetheria Render — GPU Rendering & Lookdev Execution Contract

**Document type:** Stable subsystem architecture contract  
**Status:** Foundational  
**Owner:** Aetheria Render (`core/aetheria-render`) + Jolteon Offline CPU Oracle (`core/jolteon-cpu`)

## 1. Purpose

Aetheria Render is Aetheria’s sole GPU rendering engine (`wgpu` + WGSL). It is a **pure leaf GPU execution crate** that accepts render-ready `MeshData`, baked textures, `Camera3D`, and `NprV3Settings` and produces final RGBA frames across Aetheria’s target visual styles:
1. **Priority #1:** Smooth Anime Film (Genshin-grade cel/toon shading, clean outlines, hair specular, soft rim lighting).
2. **Priority #2:** Stylized 3D.
3. **Priority #3:** Semi-Realistic PBR.

For offline CPU ground-truth rendering and visual oracle comparison, `core/jolteon-cpu` (OpenPBR) is invoked via `engine/bridges/jolteon_bridge.rs`.

## 2. Stable Responsibilities

Aetheria Render is the sole authoritative owner within Aetheria for:
- `wgpu` GPU device/pipeline/buffer/texture lifecycle;
- G-Buffer, NPR/MToon/PBR shading, shadow, outline, bloom/post-process, and compositing WGSL passes;
- camera projection, lighting execution, and OKLab color-space math (`oklab.rs`);
- headless RGBA frame readback for Studio previews and native FFmpeg MP4 export (`engine/video_export.rs`).

## 3. Explicit Non-Responsibilities (Zero Domain-Kernel Dependencies)

`core/aetheria-render` holds **ZERO** Cargo dependencies on internal domain kernels (`forma-*`, `hullyeah-core`, `bonedry-*`, `rig-*`, `motion-core`, `material-core`, `jolteon-*`, `gltf`). It must NEVER own:
- geometry construction, mesh repair, or procedural asset generators;
- skeleton/IK/skinning/deformation math;
- animation timelines, motion blending, or physics/cloth simulation;
- material graph evaluation or CPU texture baking;
- asset catalogs, VRM/glTF loaders, or Studio UI workflows.

## 4. Where to Implement Rendering & Visual Quality Improvements (Never Build a Tandingan)

**Hard rule:** Never add a second GPU renderer (no Three.js, no browser WebGL2 authoring replacement, no Chrome/Edge CDP screen capture). Route visual fixes strictly by root cause:

| Visual Issue / Improvement Needed | Exact Place to Implement | Why |
|---|---|---|
| Shading, cel-ramp smoothness, shadow bias, outline thickness/artifacts, rim light, bloom, tone-mapping, MSAA, or GPU pass speed | `core/aetheria-render/src/{renderer,gbuffer_pass,render_settings,camera,oklab,mesh}.rs` + `core/aetheria-render/src/*.wgsl` | Render owns GPU visual execution and lookdev shaders. |
| Offline CPU path-traced / OpenPBR reference rendering | `core/jolteon-cpu/src/` (wired via `engine/bridges/jolteon_bridge.rs`) | Single authoritative CPU visual oracle. |
| Blocky/rough silhouettes, bad topology, or seam artifacts | `core/forma-core/src/enhanced/*` (geometry) & `core/hullyeah-core/src/` (conditioning/UVs) | Do NOT try to hide bad geometry inside a shader hack. |
| Flat or muddy textures / wrong colors / missing AO | `core/material-core/src/` & `core/aetheria-engine/assets/style_packs.json` | Textures & palettes belong to Material Core / StylePacks. |
| Stretched joints / broken skinning in poses | `core/bonedry-bind/src/` & `core/rig-core/src/` | Deformation belongs to Rig Core / BoneDry. |
| Stiff motion or clipping cloth | `core/motion-core/src/{jolt_physics,xpbd_softbody,interpolation}.rs` | Physics & motion belong to Motion Core. |

## 5. Implementation Reference (Current `main`)

- **Pure leaf crate:** `core/aetheria-render/src/` — exactly 7 Rust modules (`camera.rs`, `gbuffer_pass.rs`, `lib.rs`, `mesh.rs`, `oklab.rs`, `render_settings.rs`, `renderer.rs`) + 7 WGSL shaders.
- **CPU Oracle:** `core/jolteon-cpu` (`138fa41`) via `core/aetheria-engine/src/engine/bridges/jolteon_bridge.rs`.
- **Video output:** `core/aetheria-engine/src/engine/video_export.rs` pipes rendered RGBA frames from `UnifiedScene::render_frame_with_backend` + Voicebox audio directly into FFmpeg H.264/AAC MP4.
- **Tests:** `cargo test -p aetheria-render` and `core/aetheria-engine/tests/{unified_kernel_e2e,universal_pipeline_e2e,runtime_authority_and_character_benchmark_e2e}.rs`.

## 6. Governing Rule

**Aetheria Render owns GPU visual execution, never upstream domain semantics.** Keep `aetheria-render` a pure leaf crate with zero competing renderers.
