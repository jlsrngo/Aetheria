# AETHERIA — ARCHITECTURE CLEANUP: Audit Inventaris, Dependensi & Peta Refactor Aman

- **Commit acuan:** `838c276` (`main`, 2026-12-01)
- **Tahap:** **AUDIT ONLY** (0 baris kode atau file dipindahkan/dihapus).
- **Metode verifikasi:** pembacaan langsung `Cargo.toml`, `package.json`, `.rs`, `.ts`/`.tsx`, `.js`, dan pelacakan import/caller oleh 3 audit read-only pada `HEAD 838c276`.

---

## 1. Executive Summary

Codebase Aetheria bekerja aktif dan seluruh gerbang saat ini lulus (`typecheck`, `vite build`, Vitest `39/39` / `149`, `cargo test --workspace`, E2E), namun menyimpan **4 klaster kompleksitas berlebih** akibat evolusi cepat dari Electron/Bun/Remotion -> CDP HTML Motion -> Declarative Story -> Pure-Rust Rig/VRM:
1. **Sisa arsitektur web/electron lama yang masih hidup di pinggiran:** skrip launch/packaging lama (`scripts/start-prod.cjs`), salinan usang `apps/public/aetheria-motion.js` (1.231L), generator NLE 12-layer warisan (`NexusVideoProps` di `studio/timeline.rs` & `apps/src/types/video.ts`), `studio/script_generator.rs`, `studio/native_renderer.rs` + `native_canvas.rs`, dan `apps/src/components/studio/panels/htmlFilmInspectorUtils.ts`.
2. **Modul Rust yang dipastikan tidak memiliki pemanggil produksi di `core/aetheria-rig`:** `anime_base.rs` (450L, dead total), `silhouette_guide.rs` (304L, dead total), serta `motion_qa.rs` (295L, hanya dipakai di integration test karena `qa.rs` dipakai produksi).
3. **Duplikasi TS ↔ Rust & JS ↔ JS:** dua builder timeline layer (`timeline.rs` vs `video.ts`), dua normalizer dialek `story.json` (`story_dialect.rs` vs `story-core.js`), dua pembangun easing/spline/billboard/cel-shadow/hash di `aetheria-rig`, dua daftar SFX (`runtimeSfxPlayer.ts` vs `sfx_engine.py`), dan tiga endpoint render video (`/api/render-media`, `/api/video/render`, `/api/studio/native-render`).
4. **Satu skema pose terpecah (6 sumber pose + 2 skema attachment 2.5D):** `RigAttachmentSpec` vs `CutoutPartSpec` menduplikasi pipeline `skin25d` DQS + billboard.

---

## 2. Repository Snapshot

- **Root:** `package.json` (`aetheria-nexus`, npm workspaces `["apps"]`, Playwright `1.61.1`), `Cargo.toml` (workspace Rust 3 crate).
- **Status git saat audit:** `838c276`, working tree bersih kecuali dokumen M0/audit baru di `docs/`.
- **Build & Runtime target resmi:** Windows desktop `.exe`/`.msi` (Tauri v2 + Rust Axum engine `:4196` + React 19 Vite + headless Chromium CDP + FFmpeg + GPU `wgpu`).

---

## 3. Current Directory & Module Map

| Direktori / Crate | Peran Aktual | Ukuran / Isi Teramati |
|---|---|---|
| `apps/` (`aetheria-web`) | Frontend Studio IDE & halaman Workstation, Analytics, Schedule, StockVault, Settings + runtime JS `apps/public/script/*.js` | `apps/src/*` (~100+ file TS/TSX, 39 test file Vitest), `apps/public/script/` (8 runtime JS aktif + `scene1..6.js` demo lama) |
| `core/aetheria-engine/` | Engine HTTP Axum utama, agent harness, bridge OAuth/API provider LLM, knowledge store, studio CDP/FFmpeg renderer, microstock, dan pembungkus `rig_bridge` & `rig_studio` | `studio/` (~30 modul termasuk `microstock/` 8 modul & `rig_bridge/` 4 modul), `tool/` (`rig_studio.rs` 636L), `session/`, `provider/`, `bridge/`, `desktop/` |
| `core/aetheria-rig/` | Engine 3D/2.5D rigging, IK/FK, VRM MToon skinning, spring fisika, `tiny-skia` face/decal, dan renderer `wgpu` headless | 60 file `.rs` di `src/`, 4 shader `.wgsl`, 5 `examples/*.rs`, 5 `tests/*.rs`, `assets/` (`catalog.json`, `catalog_meta.json`, `clips/*.motion.json`, `profiles/`) |
| `src-tauri/` (`aetheria-desktop`) | Shell desktop Tauri v2 yang membungkus `apps/dist` & menjalankan/menyambungkan `aetheria-engine` | 9 file `.rs` (`lib.rs`, `studio_cmds.rs`, `cli_auth_cmds.rs`, `engine_bridge.rs`, `fs.rs`, dll.) |
| `core/ref_extractor/` | Ekstraktor AST/referensi visual Python (`ref_compare.py`, `marker_tracker.py`) | Dipanggil oleh `studio/reference_compare.rs` & CLI workflow |
| `scripts/` | Skrip dev/bundle/smoke/E2E/benchmark | 83 file top-level + `scripts/parity/*` |
| `e2e/` | Suite E2E Playwright (`23` `.spec.ts` + `live-stack.mjs`) | Aktif memverifikasi web + live engine |
| `.aetheria/` | Kontrak LLM (`reference/AM_API.md`, `RIG_API.md`), config, plugin, sample SFX WAV | Aktif dibaca `aetheria-engine` & `motionHarnessSpec.test.ts` |
| `benchmarks/` & `docs/` | Ground truth remake showreel & dokumentasi desain/QA/legal | Acuan offline & laporan |

---

## 4. Entry Points dan Execution Paths

1. **Web Studio UI (`apps/src/main.tsx` -> `App.tsx`):**
   - `StudioPreview.tsx` -> `HtmlMotionPlayer.tsx` -> `HtmlFilmStage.tsx` (memuat HTML via `/api/studio/film-bundle` + `htmlStageBridge.ts` + `SceneAudioSync.tsx`) atau `ProxyVideoStage.tsx` (`.aetheria/proxy_preview.mp4`), serta lazy-load `RigStudioPanel.tsx` & `RigMannequinModal.tsx` (`/api/studio/rig/*`).
   - `Panels`: `RenderQueuePanel` -> `POST /api/render-media`; `MicrostockPanel` -> `/api/studio/microstock/*`; `SchedulePage` -> `/api/studio/schedule-*`.
2. **Tauri Desktop (`src-tauri/src/main.rs` -> `lib.rs`):** mem-bootstrap `aetheria-engine` di `:4196`, menyediakan IPC `studio_cmds::render_nexus_video` -> `html_renderer::render_active_html_film`.
3. **Engine HTTP Server & Standalone GUI (`core/aetheria-engine/src/main.rs`):** Axum router di balik `cors_and_auth_middleware`; menampung `tool/rig_studio.rs` (dipanggil oleh loop agen LLM) serta `studio::router()` & `desktop::router()`.
4. **CLI / Benchmark / QA Offline (`core/aetheria-rig/examples/*`, `scripts/*`):** `part_spike.rs`, `vrm_360_turnaround.rs`, `motion_audit.rs`, `motion_m1_bench.rs`, `motion_m2_ab.rs`; `scripts/bench-m3-llm.mjs`, `scripts/test-m3-authoring-e2e.mjs`, `scripts/prepare-bundle.cjs`.

---

## 5. Animation & Rendering Pipeline Inventory

| Pipeline | Input -> Backend | Pemanggil | Status | Risiko bila dihapus |
|---|---|---|---|---|
| **1. HTML/JS Motion (`window.AM` + Three/Canvas2D)** | `index.html` + `script/*.js` -> CDP Chrome + `ffmpeg_pipeline` | `HtmlFilmStage`, `studio/renderer.rs`, `tool/render.rs`, `proxy_preview.rs`, `src-tauri` | **CORE_ACTIVE** (utama untuk motion graphics) | Tinggi — mematahkan seluruh proyek Studio utama |
| **2. Declarative `story.json` + `kit.json`** | `story.json` -> `story_lint.rs` + `story-core.js`/`story-camera.js` -> Jalur #1 | Agent skills (`mg-*`), `story_lint.rs` | **CORE_ACTIVE** | Tinggi — mematahkan authoring cerita/collage/clay |
| **3. Pure-Rust 3D/2.5D Rig & VRM (`aetheria-rig`)** | `rig-film.json` / `*.motion.json` / `.vrm` / `.bvh` -> `RigScene` -> `wgpu RigRenderer` -> PNG/FFmpeg | `rig_studio.rs`, `rig_bridge/*`, `RigStudioPanel`, `RigMannequinModal` | **CORE_ACTIVE** | Tinggi — mematahkan seluruh pipeline karakter 3D/VRM |
| **4. Microstock Lossless Pipeline** | HTML scene -> `microstock/*` -> CDP PNG -> Rec.709 FFmpeg + CSV | `MicrostockPanel.tsx` | **CORE_ACTIVE** | Sedang-tinggi — mematahkan fitur ekspor microstock |
| **5. Camera / Timeline UI (`NexusVideoProps`)** | Props NLE 12-track lama -> `buildCompositionLayers` + `ClipEditModal` | `StudioPreview.tsx` (fallback bila film HTML kosong), `useStudioStore.ts`, `Timeline.tsx` | **LEGACY_COMPATIBILITY** | Sedang — perlu migrasi editor UI sebelum dihapus |
| **6. Native Rust Canvas Renderer** | `POST /api/studio/native-render` -> `native_renderer.rs` + `native_canvas.rs` -> FFmpeg | **0 pemanggil** (hanya route Axum & tes unit internal) | **PROTOTYPE_CANDIDATE / DEAD_CODE** | Rendah — tidak dipakai UI/agen/skrip |
| **7. Auto-Scheduler Lokal** | Timer 30 dtk -> ubah status JSON lokal `scheduled` -> `published` | `SchedulePage.tsx` | **EXPERIMENTAL / BACKEND_ACTIVE (stub lokal)** | Sedang — UI halaman jadwal bergantung pada endpoint |

---

## 6. Dependency & Consumer Map (Temuan Kunci)

- **Frontend (`apps/src/`):**
  - `htmlFilmInspectorUtils.ts` (74L): hanya diimpor `htmlFilmInspectorUtils.test.ts` — **0 consumer produksi**.
  - `MotionContext.tsx::useMotionFrame()` (baris 49–56): **0 pemanggil** di `apps/src/`.
- **Public static (`apps/public/`):**
  - `apps/public/aetheria-motion.js` (1.231L): v2.1 lama; `builtin_runtime.rs` dan seluruh tes hanya memuat `apps/public/script/aetheria-motion.js` (3.258L). **0 consumer.**
  - `apps/public/conspiracy_preview.html` (747L) & `tahukah_kamu_preview.html` (472L): prototipe statis mandiri **0 pemanggil**.
  - `apps/public/index.html` + `script/scene1..6.js`: film demo listrik lama; hanya dirujuk `scripts/generate_electricity_audio.py`.
  - `apps/public/mg-styles/` (15 folder): paket contoh gaya tanpa consumer runtime (hanya arsip referensi).
- **Engine HTTP (`core/aetheria-engine/src/studio/` & `desktop/`):**
  - `native_renderer.rs` (245L) & `native_canvas.rs` (139L): **0 consumer eksternal**.
  - `timeline.rs` (296L, `/api/studio/layers`): **0 consumer** di `apps/src/`, `e2e/`, `scripts/`.
  - `script_generator.rs` (65L, `/api/studio/generate-script`): **0 consumer** di `apps/src/`, `e2e/`, `scripts/`.
  - `subtitles.rs` (103L, `/api/studio/generate-subtitles`, `/api/studio/format-captions`): **0 consumer** di `apps/src/`.
  - `desktop/sys.rs::handle_video_render` (`/api/video/render`): **0 consumer** di `apps/src/`, `e2e/`, `scripts/`.
- **Rig Engine (`core/aetheria-rig/src/`):**
  - `anime_base.rs` (450L): **0 pemanggil di mana pun** (bahkan di `examples/` maupun `tests/`!).
  - `silhouette_guide.rs` (304L): **0 pemanggil di mana pun**!
  - `motion_qa.rs` (295L): **hanya dipanggil integration test `tests/m3_docs_and_scope.rs`**, tidak dipanggil `rig_studio.rs` maupun `qa_sprite_handlers.rs`.
  - Fungsi mati / test-only spesifik: `motion.rs:17 cubic_bezier_ease` (0 caller), `gltf_actor.rs:314 emit_gltf_actor_smooth` (0 caller), `gltf_actor.rs:339 emit_gltf_actor_with_hands` (0 caller), `gltf_actor.rs:685 hash_skinned_actor_vertices` (0 caller), `gltf_variant.rs:527 suggest_recolors_from_silhouette` (hanya unit test internal), `gltf_variant.rs:312 measure_proportion_scale_experiment` (hanya test `m2`).
- **Scripts (`scripts/`):**
  - `scripts/start-prod.cjs` (236L): mereferensikan `bun.exe`, `serve-only.ts`, `Electron` (`LEGACY_COMPATIBILITY` / usang).

---

## 7. Duplicate / Overlapping Implementations (Terverifikasi Kontrak & Consumer)

| Area | Implementasi 1 | Implementasi 2+ | Perbedaan Penting & Rekomendasi |
|---|---|---|---|
| **Builder Layer NLE 12-track** | `apps/src/types/video.ts:148` (`buildCompositionLayers`) | `core/aetheria-engine/src/studio/timeline.rs:10` (`build_composition_layers_rust`) | Duplikat 1:1 untuk `NexusVideoProps` lama. **Rekomendasi:** hapus `timeline.rs` setelah konfirmasi nol consumer eksternal. |
| **Bundle `aetheria-motion.js`** | `apps/public/script/aetheria-motion.js` (3.258L) | `apps/public/aetheria-motion.js` (1.231L, usang) | Versi root tertinggal 2.000 baris & tanpa API modul baru. **Rekomendasi:** hapus versi root. |
| **Dialek & Validasi `story.json`** | `core/aetheria-engine/src/studio/story_dialect.rs` + `story_lint.rs` | `apps/public/script/story-core.js` | Normalisasi Dialect B->A dan safe-zone dicek ganda di Rust dan JS. Pertahankan di JS untuk HTML mandiri, atau compile canonical A di Rust lalu kirim A ke JS. |
| **Matematika Easing JS (`window.AM`)** | `aetheria-motion.js` (`ease`, `bezier`, `evalCurve`) | `story-camera.js` (`evalCurve`), `aetheria-tracks.js` (`EASE_PRESETS`), `story-core.js`, `aetheria-shapes-text.js` | `story-camera.js::evalCurve` vs `AM.evalCurve` punya tanda tangan berbeda (string preset vs array). Konsolidasikan primitif math dasar saat modul JS disentuh. |
| **Render Endpoints HTTP** | `POST /api/render-media` (`studio/renderer.rs`, async job) | `POST /api/video/render` (`desktop/sys.rs`, sync) & `POST /api/studio/native-render` (`native_renderer.rs`) | UI memakai `/api/render-media`; `/api/video/render` & `native-render` menganggur. |
| **QA Gerak Rig (`aetheria-rig`)** | `qa.rs:62` (`evaluate_rig_motion_qa`, hidup di engine) | `motion_qa.rs:213` (`evaluate_motion_clip_qa`, test-only) | Kedua-duanya mengulang cek drift kaki, clamp IK, penetrasi tanah, namun `motion_qa` punya metrik sudut & `qa.rs` tidak cek drift non-walk. **Rekomendasi:** satukan di bawah Prompt 22 M3 (`qa_channels.rs` + `qa.rs`). |
| **Pipeline 2.5D Attachment & Billboard** | `mannequin.rs:156` (`RigAttachmentSpec`) | `cutout_rig.rs:405` (`CutoutPartSpec`), `sprite_actor.rs:41` | Keduanya memakai `skin25d` DQS + quad menghadap kamera (`camera.eye` math disalin 3×). Ekstrak 1 helper billboard + satukan renderer card 2.5D. |
| **Helper Matematika Kecil (`aetheria-rig`)** | `schema.rs:533` (`derive_cel_shadow`), `motion_path.rs` (`catmull_rom`), `marker_solver.rs` (`percentile`), `part_attach.rs` (`fnv1a_64`) | `part_attach.rs:70`, `bvh_retarget.rs:336` & `:164`, `gltf_actor.rs:715`, `smoothstep` di 5 file, `parse_hex_*` di 2 file | Faktor warna `derive_cel_shadow` sedikit beda (`0.68` vs `0.64`); FNV-1a & `smoothstep` identik -> aman dikonsolidasi. |

---

## 8. Dead Code dan Prototype Candidates (Ringkas)

*(Detail klasifikasi lengkap per file ada di §11.)*
- **`DEAD_CODE_CONFIRMED` (kepercayaan tinggi setelah cek global):** `anime_base.rs`, `silhouette_guide.rs`, `htmlFilmInspectorUtils.ts` + `.test.ts`, `motion.rs::cubic_bezier_ease`, `gltf_actor.rs::emit_gltf_actor_smooth`, `gltf_actor.rs::emit_gltf_actor_with_hands`, `gltf_actor.rs::hash_skinned_actor_vertices`.
- **`PROTOTYPE_CANDIDATE`:** `native_renderer.rs`, `native_canvas.rs`, `apps/public/conspiracy_preview.html`, `tahukah_kamu_preview.html`, `apps/public/mg-styles/*`, `studio/scheduler.rs` (stub jadwal lokal).
- **`LEGACY_COMPATIBILITY`:** `apps/public/aetheria-motion.js`, `apps/public/index.html` + `script/scene1..6.js`, `studio/timeline.rs`, `studio/script_generator.rs`, `studio/subtitles.rs`, `studio/compositions.rs` + `composition_scanner.rs`, `desktop/sys.rs::handle_video_render`, `scripts/start-prod.cjs`, `apps/src/types/video.ts` + `ClipEditModal.tsx`.

---

## 9. Current Architecture vs Target Architecture

- **Yang sudah selaras:** pemisahan UI React -> Rust HTTP (`cors_and_auth_middleware`) -> izolasi workspace (`contains_path`/`resolve_isolated_path`) -> mesin deterministik (`RigScene`/`RigRenderer` dan `window.AM`/`story-core.js`) sudah bersih; `RigRenderer` sama sekali tidak mengenal format JSON film; kontrak `RIG_API.md` + `AM_API.md` + `describe` + `design_preview` sudah terbentuk.
- **Yang belum selaras:** belum ada satu kontrak Universal Motion JSON dengan layer mixer & semantic action interpreter (`look_at`, `reach`, prop beranimasi), sementara lapisan legacy Remotion (`NexusVideoProps` / `ClipEditModal`) dan jalur HTML/JS masih hidup berdampingan dengan kode eksperimen tak terpakai.

---

## 10. Source-of-Truth Responsibility Matrix

| Tanggung Jawab | Implementasi Saat Ini | Consumer | Target Sumber Kebenaran | Tindakan |
|---|---|---|---|---|
| **Motion Schema (Rig)** | `rig/src/schema.rs` + `motion_clip_def.rs` + `control_rig.rs` | Engine, Rig, Tests | `schema.rs` + `channel_motion.rs` (Prompt 22) berversi | Perluas seragam `camelCase`, validasi ketat di `validate()` |
| **Motion Schema (HTML Story)** | `story_dialect.rs` + `story_lint.rs` + `story-core.js` | Skills `mg-*`, CDP | Dialect A (`story.json` schema v1) di Rust + JS | Hentikan penerimaan Dialect B setelah periode migrasi |
| **Timeline** | `rig/src/motion.rs` (Rig) · `timelineLayerUtils.ts` (UI HTML) · `timeline.rs` & `video.ts` (NLE lama) | UI & Rig | `motion.rs` (Rig) + `timelineLayerUtils.ts` (UI HTML) | Hapus `studio/timeline.rs`; pensiunkan bertahap `NexusVideoProps` |
| **Interpolation & Easing** | `fcurve.rs` + `motion_path.rs` (Rig); `aetheria-{motion,tracks}.js` (JS) | Rig & JS Runtime | `fcurve.rs` (1 sumber di Rust) + `aetheria-tracks.js`/`motion.js` (JS) | Buka semua kurva `fcurve.rs` ke `MotionClipDef` & `CameraBeat`; hapus `cubic_bezier_ease` |
| **Character Rig** | `control_rig.rs` + `skeleton.rs` + `ik.rs` + `character_def.rs` | `RigScene`, `gltf_actor` | `control_channels.json` + `control_rig.rs` + `skeleton.rs` | Terapkan Prompt 22; hapus hardcode `RigProportions::for_preset("aria")` |
| **Object / Attachment 3D & 2.5D** | `part_spec.rs`/`part_attach.rs` (3D), `mannequin.rs` & `cutout_rig.rs` (2.5D) | `RigScene` | `part_attach.rs` (3D) + modul DQS/billboard tunggal (2.5D) | Satukan helper DQS/billboard; dukung prop transform per waktu |
| **Camera Animation** | `rig/src/camera.rs` (Rig) · `story-camera.js` (HTML) | `RigScene` · Story runtime | Terpisah per domain (`camera.rs` untuk 3D Rig; `story-camera.js` untuk HTML) | Aktifkan `CameraBeat.ease` melalui `fcurve.rs` |
| **Rendering** | `aetheria-rig::RigRenderer` (wgpu 3D/2.5D) · `html_renderer.rs` (CDP HTML) · `native_renderer.rs` (dead) | Engine, UI, CLI | `RigRenderer` (`wgpu`) + `html_renderer.rs` (CDP) | Arsipkan/hapus `native_renderer.rs` + `native_canvas.rs` |

---

## 11. File/Module Classification

| Kategori | Daftar Modul / File (dengan bukti) |
|---|---|
| **`CORE_ACTIVE`** | **Frontend:** `main.tsx`, `App.tsx`, `UnifiedWorkstationPage.tsx`, `StudioPreview.tsx`, `HtmlMotionPlayer.tsx`, `HtmlFilmStage.tsx`, `htmlStageBridge.ts`, `htmlStageBundle.ts`, `SceneAudioSync.tsx`, `runtimeSfxPlayer.ts`, `ProxyVideoStage.tsx`, `Timeline.tsx`, `timelineLayerUtils.ts`, `RigStudioPanel.tsx`, `RigMannequinModal.tsx`, `RenderQueuePanel.tsx`, `MicrostockPanel.tsx`, `useStudioStore.ts`, `useMotionPlayback.ts`, `lib/{api,engine,studioRenderJob,studioProjects,studioProxyPreview}.ts`, 8 skrip `apps/public/script/*.js`. **Engine:** `main.rs`, `lib.rs`, `tool/rig_studio.rs`, `studio/{mod,renderer,html_renderer,cdp_pool,cdp_ws,ffmpeg_pipeline,film_static_server,motion_blur,builtin_runtime,preview_browser,preview_capture,reference_compare,motion,film_inspector,motion_linter,project_registry,proxy_preview,asset_registry,assets,media_stream,styles,gpu,types}.rs`, `studio/rig_bridge/*`, `studio/story_*` & `*_lint.rs`, `studio/microstock/*`. **Rig:** 54 dari 60 modul aktif (`schema`, `scene`, `scene_assets`, `control_rig`, `skeleton`, `ik`, `motion`, `fcurve`, `motion_path`, `motion_clip_def`, `motion_library`, `character*`, `face_atlas`, `lipsync`, `hand_rig`, `mannequin`, `skin25d`, `cutout_*`, `sprite_*`, `gltf_{model,actor,cloth,profile,retarget_ext,skinning,smoother,variant}`, `vrm_*`, `part_*`, `decal_paint`, `mesh*`, `camera`, `stage`, `catalog_meta`, `physics`, `spring`, `angular_spring`, `procedural*`, `bvh*`, `marker_solver`, `qa`, `renderer`, `demo_spec`). |
| **`BACKEND_ACTIVE`** | `studio/stage_extractor.rs`, `studio/fidelity_guard.rs`, `studio/presets.rs`, `studio/video_reference.rs`, `src-tauri/src/*`, `scripts/prepare-bundle.cjs`, `e2e/*`. |
| **`SUPPORT_ACTIVE`** | `scripts/dev-app.cjs` (perlu bersihkan sisa Bun/Electron), `scripts/test-*.mjs`, `scripts/bench-m3-llm.mjs`, `scripts/fetch-vrm-samples.mjs`, `scripts/parity/*`. |
| **`EXPERIMENTAL`** | `studio/scheduler.rs` (auto-poster lokal tanpa OAuth sosial nyata), `gltf_variant::measure_proportion_scale_experiment` (±10% eksperimen ukur). |
| **`LEGACY_COMPATIBILITY`** | `apps/src/types/video.ts` (`NexusVideoProps`), `ClipEditModal.tsx`, `studio/compositions.rs`, `studio/composition_scanner.rs`, `studio/timeline.rs`, `studio/script_generator.rs`, `studio/subtitles.rs`, `desktop/sys.rs::handle_video_render`, `scripts/start-prod.cjs`, `apps/public/index.html` + `script/scene1..6.js`. |
| **`PROTOTYPE_CANDIDATE`** | `studio/native_renderer.rs`, `studio/native_canvas.rs`, `apps/public/conspiracy_preview.html`, `apps/public/tahukah_kamu_preview.html`, `apps/public/mg-styles/*`. |
| **`DUPLICATE_CANDIDATE`** | `apps/public/aetheria-motion.js` (v2.1 usang), `motion_qa.rs` (test-only vs `qa.rs`), `part_attach::derive_cel_shadow`, inline `smoothstep`/`catmull_rom`/`percentile`/`fnv1a_64` di `aetheria-rig`. |
| **`DEAD_CODE_CONFIRMED`** | `core/aetheria-rig/src/anime_base.rs`, `core/aetheria-rig/src/silhouette_guide.rs`, `apps/src/components/studio/panels/htmlFilmInspectorUtils.ts` (+ `.test.ts`), `MotionContext.tsx::useMotionFrame`, `motion.rs::cubic_bezier_ease`, `gltf_actor.rs::{emit_gltf_actor_smooth, emit_gltf_actor_with_hands, hash_skinned_actor_vertices}`. |
| **`INVESTIGATION_REQUIRED`** | `scripts/dev-app.cjs` (periksa bagian mana yang masih dipakai developer vs warisan Electron), `apps/public/mg-styles/*` & `.aetheria/skills/` (pastikan tidak dirujuk skill eksternal yang di-pull runtime sebelum dihapus). |

---

## 12. Compatibility & Breaking Change Risks

- **Endpoint HTTP lama dipakai tes/klien lokal:** `/api/get-compositions` & `/api/update-default-props` masih dipanggil oleh `useStudioStore.ts`; jangan hapus sebelum `useStudioStore` diputuskan keluar dari `NexusVideoProps`.
- **`benchmarks/` & `fidelity_guard.rs`:** dilindungi AGENTS §1 dan rule prompt — **dilarang disentuh**.
- **`RIG_API.md` & `AM_API.md`:** dijaga oleh `motionHarnessSpec.test.ts` (Vitest) & `m3_docs_and_scope.rs` (Cargo); setiap refactor simbol kontrak atau Runtime JS harus menjaga dua tes ini lulus.
- **Film proyek pengguna (`workspace/`):** terisolasi; film JSON lama tanpa field baru tetap harus berjalan identik (K1 / G8).

---

## 13. Proposed Folder / Package Structure (Minimal & Sesuai Konvensi Repo)

Jangan memecah ke banyak crate/package baru; struktur 3 crate Cargo (`aetheria-rig`, `aetheria-engine`, `aetheria-desktop`) + 1 app web (`apps/`) sudah cukup bersih tanpa dependency cycle (`apps` -> HTTP -> `aetheria-engine` -> `aetheria-rig`). Cukup lakukan perapian di tempat:
- Hapus file prototipe/dead di root `apps/public/` (`aetheria-motion.js`, `*_preview.html`) setelah verifikasi; pertahankan `apps/public/script/` sebagai satu-satunya lokasi runtime JS.
- Pecah file >600L hanya jika memang sedang diubah (`AGENTS §5.1.2`), atau rapikan sub-modul `aetheria-rig` sesuai domain (`control_*`, `qa*`, `part_*`, `gltf_*`, `story_*`).

---

## 14. Recommended Consolidation Plan (Prioritas P0–P3)

| Prioritas | Masalah & Rekomendasi | Bukti | File Terdampak | Risiko / Aman Sekarang? |
|---|---|---|---|---|
| **P0** | Celah QA klip non-walk (`ikFootDriftMaxM == 0`) & early-return `controlRigKeys` memutus blending timeline | `qa.rs:138`, `scene.rs:198` | `qa.rs`, `qa_channels.rs`, `motion_qa.rs`, `scene.rs` | Sedang — kerjakan lewat Prompt 22 M2–M3 dengan tes K1/K6 |
| **P1** | Satukan `qa.rs` + `motion_qa.rs`, buka semua kurva `fcurve.rs` ke `MotionClipDef`, aktifkan `CameraBeat.ease`, hapus hardcode `"aria"` di `skeleton.rs:228` | `motion_clip_def.rs:16`, `camera.rs:64`, `skeleton.rs:228` | `qa.rs`, `motion_clip_def.rs`, `camera.rs`, `skeleton.rs` | Rendah — perlu tes regresi K9 |
| **P1** | Satukan `RigAttachmentSpec` & `CutoutPartSpec` billboard/DQS helper di `skin25d.rs` | `mannequin.rs:156`, `cutout_rig.rs:405`, `sprite_actor.rs:96` | `skin25d.rs`, `mannequin.rs`, `cutout_rig.rs`, `sprite_actor.rs` | Rendah — murni refactor internal |
| **P2** | Hapus modul `DEAD_CODE_CONFIRMED` & file duplikat tanpa consumer: `anime_base.rs`, `silhouette_guide.rs`, `htmlFilmInspectorUtils.ts`, `apps/public/aetheria-motion.js`, `studio/{timeline,script_generator,native_renderer,native_canvas}.rs` | Consumer map §6 (0 caller produksi/eksternal) | 10 file + `lib.rs`/`studio/mod.rs` | **Butuh izin owner** untuk menghapus fitur/endpoint prototipe (`native-render`, `anime_base`, `silhouette_guide`) & konfirmasi `NexusVideoProps` |
| **P2** | Bersihkan `scripts/dev-app.cjs` & arsipkan/hapus `scripts/start-prod.cjs`, `conspiracy_preview.html`, `tahukah_kamu_preview.html`, `apps/public/mg-styles/*` | Referensi Bun/Electron usang, 0 caller | `scripts/*`, `apps/public/*` | Cek dahulu `mg-styles/*` vs `.aetheria/skills/` |
| **P3** | Konsolidasi util kecil (`derive_cel_shadow`, `smoothstep`, `catmull_rom`, `percentile`, `fnv1a_64`, `cubic_bezier_ease`) & sinkronkan `catalog_meta.json` `jumpHeight` `[0, 2]` | `part_attach.rs:70`, `catalog_meta.json:90`, `control_rig.rs:185` | Modul internal `aetheria-rig` & `catalog_meta.json` | **Aman & trivial** dilakukan kapan saja |

---

## 15. Test Coverage & Verification Gaps

- **Sudah kuat:** `aetheria-rig` (67 unit + 9 integrasi), `aetheria-engine` (390 unit + [1 ignored]), `aetheria-desktop-lib` (5), Vitest (39 file / 149 tes termasuk `AM_API` parity), Playwright (`23` spec), E2E live-engine (`test-m3-authoring-e2e.mjs`).
- **Gap teramati:**
  1. Tidak ada tes integrasi untuk `studio/native_renderer.rs`, `timeline.rs`, `script_generator.rs`, `subtitles.rs`, `desktop/sys.rs::handle_video_render`.
  2. `RigFilmSpec::validate` belum menguji NaN/monotonicity `manual_poses`/`control_rig_keys`/`camera` dan tidak memvalidasi `targetProp`.
  3. Belum ada tes kontrak yang menjaga nilai min/max di `assets/catalog_meta.json` identik dengan `control_rig.rs` (`jumpHeight` `[0,1]` vs `[0,2]` sudah drift!).

---

## 16. Prioritized Refactoring Roadmap

1. **Phase 0 (Selesai):** Baseline `838c276`, seluruh build & tes hijau.
2. **Phase 1 (Selesai):** Audit menyeluruh (dokumen ini + `UNIVERSAL-MOTION-JSON-AUDIT.md` + `KANAL-INVENTORY.md`).
3. **Phase 2:** Eksekusi **Prompt 22 M1–M3** (memperluas ekosistem `MotionClipDef` + `qa.rs`, menutup bug `ikFootDriftMaxM`, memperbaiki drift `catalog_meta.json`).
4. **Phase 3:** Safe cleanup **kode mati terkonfirmasi & util ganda P2/P3** setelah persetujuan owner (`anime_base.rs`, `silhouette_guide.rs`, `htmlFilmInspectorUtils.ts`, `apps/public/aetheria-motion.js`, `native_renderer.rs`, `timeline.rs`, `script_generator.rs`, plus helper matematika ganda).
5. **Phase 4:** Pensiun bertahap `NexusVideoProps` (`ClipEditModal` / `compositions.rs` / `apps/src/types/video.ts`) setelah inspektor UI dirombak ke scene/story/rig.
6. **Phase 5:** Universal Motion JSON integration (`RigScene` layer mixer + `CameraBeat.ease` + `PropSpec` transformasi + aksi semantik `look_at`/`reach`).

---

## 17. Files/Modules Potentially Affected

- Cleanup terkonfirmasi: `core/aetheria-rig/src/{anime_base,silhouette_guide,lib,motion,gltf_actor,gltf_skinning,gltf_variant}.rs`, `apps/src/components/studio/panels/htmlFilmInspectorUtils.ts*`, `apps/public/aetheria-motion.js`, `core/aetheria-engine/src/studio/{native_renderer,native_canvas,timeline,script_generator,subtitles,mod}.rs`.
- Refactor & konsolidasi: `core/aetheria-rig/src/{qa,motion_qa,control_rig,motion_clip_def,camera,scene,schema,skeleton,mannequin,cutout_rig,sprite_actor,skin25d,part_attach}.rs`, `core/aetheria-rig/assets/catalog_meta.json`.

---

## 18. Decisions Required from Project Owner (Menunggu Keputusan Sebelum Edit/Hapus)

1. **Prompt 22 STOP-0:** menyetujui 6 gerak uji, angka `(*)` di `KANAL-GERBANG.md`, dan apakah **Tier 2** (kanal tulang bebas di M1) ditawarkan?
2. **Hapus `anime_base.rs` & `silhouette_guide.rs`:** apakah kedua modul ini boleh dihapus permanen (keduanya 0 pemanggil saat ini; catatan: Prompt 20 pernah menyebut `silhouette_guide`, namun kini sudah tergantikan oleh `suggest_recolors_from_silhouette` di `gltf_variant.rs`), atau sengaja disimpan sebagai arsip?
3. **Hapus endpoint/prototipe Studio menganggur:** bolehkah menghapus `native_renderer.rs`, `native_canvas.rs`, `timeline.rs`, `script_generator.rs`, `subtitles.rs`, `/api/video/render`, `htmlFilmInspectorUtils.ts`, `apps/public/aetheria-motion.js`, serta `conspiracy_preview.html` / `tahukah_kamu_preview.html`?
4. **Nasib `apps/public/mg-styles/*` & `scripts/start-prod.cjs`:** apakah boleh diarsip/hapus setelah dicek terhadap paket `.aetheria/skills/` eksternal?
5. **Nasib NLE layer lama (`NexusVideoProps` & `ClipEditModal`):** apakah tetap dipertahankan sementara untuk fallback editor, atau siap dimigrasikan dan dihapus?

---

## 19. Final Recommendation & Jawaban Tegas (§18)

1. **Bagian Aetheria yang sudah benar dan wajib dipertahankan:**
   - Isolasi workspace (`contains_path`/`resolve_isolated_path`), middleware auth + CORS, dan pemisahan UI React -> Rust Engine.
   - Arsitektur `core/aetheria-rig` (`WorldSkeleton` 22 tulang, `RigRenderer` `wgpu` yang agnostik terhadap JSON, `CharacterDef`/`MotionClipDef`/`PartSetSpec` yang ringkas dan ber-`[PERIKSA]`, serta `gltf_actor` VRM MToon generik berbasis profil).
   - Pipeline **HTML/JS CDP + `ffmpeg_pipeline.rs`** (`apps/public/script/*.js`, `story_lint.rs`, `fidelity_guard.rs`, `microstock/*`).
2. **Yang tumpang tindih dan perlu dikonsolidasikan:**
   - `qa.rs` vs `motion_qa.rs`; 4 implementasi easing/keyframe; `RigAttachmentSpec` vs `CutoutPartSpec` (2.5D DQS + billboard); `timeline.rs` (Rust) vs `video.ts` (TS); `apps/public/aetheria-motion.js` vs `apps/public/script/aetheria-motion.js`; endpoint render video ganda; helper matematika duplikat di `aetheria-rig`.
3. **Yang merupakan prototype/artefak lama:**
   - `studio/native_renderer.rs` + `native_canvas.rs`, `studio/script_generator.rs`, `studio/timeline.rs`, `studio/subtitles.rs`, `apps/public/{conspiracy_preview.html, tahukah_kamu_preview.html, index.html + scene1..6.js, mg-styles/*}`, `scripts/start-prod.cjs`, sisa Electron/Bun di `scripts/dev-app.cjs`, serta `NexusVideoProps`/`ClipEditModal`.
4. **Yang benar-benar aman dihapus berdasarkan bukti (0 consumer produksi & tidak terhubung UI/skrip):**
   - **Paling aman langsung dihapus (0 consumer di mana pun kecuali tesnya sendiri):** `anime_base.rs`, `silhouette_guide.rs`, `htmlFilmInspectorUtils.ts` + `.test.ts`, `apps/public/aetheria-motion.js`, `motion.rs::cubic_bezier_ease`, `gltf_actor.rs::emit_gltf_actor_smooth` / `emit_gltf_actor_with_hands` / `hash_skinned_actor_vertices`, serta `MotionContext.tsx::useMotionFrame`.
   - **Aman dihapus setelah konfirmasi tak dipakai klien eksternal:** `studio/timeline.rs`, `studio/script_generator.rs`, `studio/native_renderer.rs`, `studio/native_canvas.rs`, `studio/subtitles.rs`, `/api/video/render`, `conspiracy_preview.html`, `tahukah_kamu_preview.html`.
5. **Yang harus dibangun/diintegrasikan agar Universal Motion JSON tercapai:**
   - Ruang kanal numerik stateless (Prompt 22: `keys`/`rate`/`osc`/`follow` + QA terpadu); penghapusan early-return `control_rig_keys` -> layer blending; pengaktifan `CameraBeat.ease` & validasi penuh `RigFilmSpec`; transformasi berwaktu pada `PropSpec` + interpreter aksi semantik (`look_at`, `reach`, `attachTo`) di atas `ik.rs` dan `motion_path.rs`.
6. **Urutan refactoring paling aman dengan risiko paling kecil:**
   - **Langkah 1:** Eksekusi **Prompt 22 M1–M3** + perbaiki drift `catalog_meta.json` & celah QA `ikFootDriftMaxM`.
   - **Langkah 2:** Hapus dead code & duplikasi internal P2/P3 yang 0 consumer (setelah persetujuan owner di §18).
   - **Langkah 3:** Konsolidasikan kurva `fcurve.rs`, `CameraBeat.ease`, dan helper DQS/billboard `skin25d.rs`.
   - **Langkah 4:** Bangun layer mixer `RigScene`, animasi `PropSpec`, dan semantic action interpreter tanpa memutus `rig-film.json` / `story.json` lama.

---

## 20. Status Eksekusi Cleanup & Konsolidasi

Seluruh item bersih-bersih aman dan konsolidasi teknis telah diselesaikan lintas commit `aee497d`, `030c0dc`, `8b4c0c9`, `2b35011`, dan eksekusi cleanup akhir:
- **Dihapus permanen (`DEAD_CODE_CONFIRMED` & prototipe/endpoint 0-consumer):**
  - Rig: `core/aetheria-rig/src/anime_base.rs`, `core/aetheria-rig/src/silhouette_guide.rs`, `motion.rs::cubic_bezier_ease`, `gltf_actor.rs::{emit_gltf_actor_smooth, emit_gltf_actor_with_hands, hash_skinned_actor_vertices}`.
  - Frontend & Scripts: `apps/src/components/studio/panels/htmlFilmInspectorUtils.ts` (+ `.test.ts`), `MotionContext.tsx::useMotionFrame`, `scripts/start-prod.cjs`.
  - Engine menganggur: `core/aetheria-engine/src/studio/native_renderer.rs`, `native_canvas.rs` (`/api/studio/native-render`), `timeline.rs` (`/api/studio/layers` + `RustVideoLayerSpec`/`ComputeLayersPayload`), dan `desktop/sys.rs::handle_video_render` (`/api/video/render`).
- **Dikonsolidasikan (`P1`–`P3`):** validator `fcurve.rs`, billboard 2.5D & builder `DrawItem` di `skin25d.rs` (`mannequin.rs`, `cutout_rig.rs`, `sprite_actor.rs`), helper kaki QA `step_foot_ik_kinematics` di `qa.rs` (`qa_channels.rs`, `motion_qa.rs`), layer overlay bersama di `universal_motion.rs`, serta util matematika `smoothstep01`/`smoothstep_range`/`catmull_rom` di `motion_path.rs` (`camera.rs`, `procedural.rs`, `procedural_locomotion.rs`, `bvh_retarget.rs`).
- **Sengaja dipertahankan karena masih memiliki kontrak/tes/UI aktif:**
  - `studio/script_generator.rs` (`/api/studio/generate-script`) dan `studio/subtitles.rs` (`/api/studio/generate-subtitles`): terhubung langsung dan diuji oleh `core/aetheria-engine/src/engine_endpoints.rs:158-190`.
  - `NexusVideoProps` (`apps/src/types/video.ts`) & `ClipEditModal.tsx`: fallback editor Studio yang aktif dipakai UI dan diuji Playwright `e2e/studio-editor-reliability.spec.ts`.
  - `scripts/dev-app.cjs` bertanda `skip-worktree` lokal serta artefak untracked lokal di `apps/public/` (`conspiracy_preview.html`, `tahukah_kamu_preview.html`, `mg-styles/*`) dibiarkan utuh tanpa sentuh.
