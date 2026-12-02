# Aetheria Module Dependency Audit & Legacy Consolidation (Area 7)

> **Baseline audited:** `a62886e` -> Stage 4 consolidation on branch `main`
> **Scope:** `core/aetheria-motion`, `core/aetheria-rig`, `core/aetheria-engine`, `src-tauri`, `apps`, `core/ref_extractor`, `benchmarks`

---

## 1. Crate & Application Dependency Graph

```mermaid
flowchart TD
  App["apps (React 19 + Vite + TanStack Query)"] -->|HTTP Basic Auth via lib/api.ts & lib/engine.ts| Engine["core/aetheria-engine (Axum HTTP + Agent Harness + Studio)"]
  Tauri["src-tauri (Tauri v2 Desktop Shell)"] -->|Spawns & IPC bridge| Engine
  App -->|tauri invoke / HTTP fallback via lib/desktopBridge.ts| Tauri
  App -->|Web Runtime /script/aetheria-motion.js & friends| PublicRuntime["apps/public/script/*.js"]
  Engine -->|Universal Motion runtime & contract| Motion["core/aetheria-motion (Pure Rust Contract, Graph, Splines, Overlay, Effects)"]
  Engine -->|3D Rig / Character / Cutout / NPR Renderer| Rig["core/aetheria-rig (wgpu + Character + FK/IK + Control Channels)"]
  Engine -->|AST & Visual Frame Diff / CI Metrics| RefExt["core/ref_extractor (Python)"]
  Rig -->|Canonical Penner easing, Catmull-Rom, ControlChannels, UniversalMotionDoc adapter| Motion
```

---

## 2. Source of Truth per System

| System | Canonical Source of Truth | Former Duplicate / Drift Resolved |
|---|---|---|
| Universal Motion JSON contract & validation | `core/aetheria-motion/src/contract.rs` | Eliminated dependency on `RigFilmSpec` as universal contract; v0 & `RigFilmSpec` migrate losslessly via `migrate_universal_motion_json`. |
| Penner easing & arc-length Catmull-Rom | `core/aetheria-motion/src/interpolation.rs` | `core/aetheria-rig/src/{fcurve.rs, motion_path.rs}` now delegate directly to `aetheria_motion`. |
| Rig & motion control channels (33+ canonical channels) | `core/aetheria-motion/src/registry.rs` + `core/aetheria-rig/control_channels.json` | Verified by `k4_control_channels_match_aetheria_motion_registry` unit parity test. |
| Prop & attachment world transforms | `core/aetheria-motion/src/interaction.rs` + `RigScene::resolve_prop_transforms_at` (`core/aetheria-rig/src/scene.rs`) | Single evaluation path consumed by Renderer, Camera3D, `precompute_union_fit_cameras`, `evaluate_projected_joints`, `focusTarget`, and `reachProp`. |
| Overlay blending & channel ownership | `core/aetheria-motion/src/overlay.rs` + `core/aetheria-rig/src/universal_motion.rs` | `RigScene` (`apply_vo_talk_overlay`, `apply_angular_springs`, `motion.rs`) honors active overlay/IK locks. |
| Cross-domain execution (`Rig`, `Object`, `Camera`, `Html2d`, `Svg`, `Text`, `Shape`, `Effects`) | `core/aetheria-engine/src/studio/universal_interpreter.rs` | Single HTTP & tool entry (`/api/studio/universal-motion/{validate,evaluate,compile}` + `universal_motion` tool). |
| HTML5 runtime (`window.AM`) | `apps/public/script/aetheria-motion.js` (+ modular split `aetheria-{post,tracks,behaviors,shapes-text,stage}.js`) | Removed stale unreferenced `apps/public/aetheria-motion.js` (v2.1). |
| Studio render job API envelope | `core/aetheria-engine/src/studio/renderer.rs` | Now returns `"data": { renderId, status, outputPath }` on `POST /api/render-media` and `"data": jobs` on `GET /api/render-progress`, matching `apps/src/lib/studioRenderJob.ts` and `apps/src/components/studio/panels/RenderQueuePanel.tsx`. |
| Desktop file open bridge | `core/aetheria-engine/src/desktop/mod.rs` (`/api/desktop/open-path`) + `apps/src/lib/desktopBridge.ts` | Removed 5 unimplemented `parse-*` / `write-excel` stubs; routed legacy `open{Excel,Word,Ppt}Native` aliases and `useWorkstationChat.ts` cleanly to `openPath`. |

---

## 3. Consolidated Module Classification (Area 7 Taxonomy)

| Classification | Action | Modules / Paths | Rationale |
|---|---|---|---|
| `CORE_ACTIVE` | Retain | `core/aetheria-motion/src/{lib,contract,registry,interpolation,interaction,overlay,runtime,effects}.rs` | Cross-domain motion runtime, contract, validator, graph scheduler, overlay stack, and effect compositor. |
| `CORE_ACTIVE` | Retain | `core/aetheria-rig/src/{lib,scene,motion,motion_adapter,universal_motion,control_channels,fcurve,motion_path,ik,procedural,procedural_locomotion,renderer,qa,qa_channels,silhouette_qa}.rs` | 3D/2.5D character rig backend, NPR renderer (`Legacy`, `NprV2`, `NprV3`), Rig adapter, and kinematic QA. |
| `CORE_ACTIVE` | Retain | `core/aetheria-engine/src/studio/{universal_interpreter,renderer,html_renderer,ffmpeg_pipeline,film_inspector,film_static_server,motion_linter,fidelity_guard,rig_bridge/*}.rs` | Cross-domain compiler/interpreter, headless Chromium CDP & FFmpeg renderer, studio endpoints, and anti-cheat guard. |
| `BACKEND_ACTIVE` | Retain | `core/aetheria-engine/src/{main,engine_endpoints,desktop/*,tool/*,session/*,provider/*,knowledge/*,paths.rs}` & `src-tauri/src/*` | Axum server, auth/path isolation (`resolve_isolated_path`), agent harness (`universal_motion` tool & role profiles), Tauri shell. |
| `SUPPORT_ACTIVE` | Retain | `apps/src/**`, `apps/public/script/{aetheria-motion,aetheria-post,aetheria-tracks,aetheria-behaviors,aetheria-shapes-text,aetheria-stage,story-camera,story-core}.js`, `core/ref_extractor/**`, `benchmarks/universal-motion-suite/**`, `e2e/**`, `scripts/**` | React 19 UI, sandboxed runtime modules, AST/visual comparison suite, CI/fast gate & Playwright specs. |
| `LEGACY_COMPATIBILITY` | Migrate / Isolate | `core/aetheria-rig/src/demo_spec.rs`, `core/aetheria-rig/src/schema.rs` (`RigFilmSpec` v0 converter), `RenderProfile::Legacy` / `NprV2`, `core/aetheria-engine/src/studio/script_generator.rs` (`/api/studio/generate-script`), `apps/src/lib/desktopBridge.ts` (`open{Excel,Word,Ppt}Native` aliases) | Required for backwards-compatible preset/test/migration paths (`engine_endpoints.rs` tests `/api/studio/generate-script`; `migrate_universal_motion_json` upgrades v0/`RigFilmSpec`). Office open aliases now delegate to `openPath`. |
| `EXPERIMENTAL` | Evaluate | `core/aetheria-rig/src/{sculpt25d,skin25d,warp25d,raster_vectorize,raster_vectorize_grid,decal_paint,decal_paint_brushes}.rs`, `core/aetheria-engine/src/studio/{motion_blur,proxy_preview}.rs` | Specialized 2.5D/raster/decal & proxy modules; keep behind explicit feature/module boundaries until dedicated Studio UI panels ship. |
| `DUPLICATE_CANDIDATE` | Consolidated | `core/aetheria-rig/src/{fcurve,motion_path}.rs` (before Stage 1), `core/aetheria-rig/src/scene.rs` prop evaluators (before Stage 2), `apps/public/aetheria-motion.js` (before Stage 4) | Easing/path math consolidated onto `aetheria-motion`; prop resolution consolidated onto `RigScene::resolve_prop_transforms_at`; top-level duplicate `apps/public/aetheria-motion.js` removed. |
| `DEAD_CODE_CONFIRMED` | Removed | `apps/public/aetheria-motion.js`, `apps/public/text-center.svg`, 5 unimplemented `parse-*`/`write-excel` stubs in `desktopBridge.ts` & `desktop/window.rs`, unreferenced demo preview media in `apps/public/` (`conspiracy_preview.html`, `tahukah_kamu_preview.html`, `person_photo.jpg`, `vintage_magnifying_glass.png`, `img_*.jpg`, `turing_*.wav`, `tesla_s1.*`, `vo_scene*.*`, `voiceover_scene*.*`, `scene1_hook.wav`..`scene6.wav`) | Verified 0 active references across `apps/`, `core/`, `src-tauri/`, `scripts/`, `e2e/` via `git grep`; removed so Vite/Tauri builds do not bundle dead demo bloat. |
| `INVESTIGATION_REQUIRED` | Resolved / Tracked | Status historis `±177 any` telah dituntaskan hingga `0 any` (`apps/src/**`); fitur sosial/credential vault sudah diimplementasikan dan item pengembangan lanjutan kini dipusatkan di `docs/AETHERIA-GAP-AND-ACTION-PLAN.md`. | Pembersihan legacy `any` diselesaikan di `8edae02`; integrasi sosial diselesaikan di `97753f2`; daftar gap & roadmap lanjutan tersentral di `docs/AETHERIA-GAP-AND-ACTION-PLAN.md`. |
