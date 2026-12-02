# AETHERIA-CURRENT-STATE.md — Hasil Audit Repository (Tahap 0)

**Tanggal Audit:** 2026-12-02  
**Branch:** `main`  
**HEAD Saat Audit:** `a62886e` (`feat(mcp,studio): implement Pilar 7A 256-bit visual search and Pilar 7B scoped /mcp & --mcp bridge`)  
**Scope Perubahan Sejak Baseline `645ec9f`:** 8 commit (`899d1a3..a62886e`), 73 file (`+10,912 / -87` baris) meliputi Pilar 1–7 Clean-Room Chickxel Blueprint (`oklab.rs`, `raster_vectorize.rs`, `StudioMarkupOverlay`, `NprV3` G-Buffer + Medoid SSAA, `camera_fit.rs`, `gltf_clip_retarget.rs`, `part_tree.rs`, `effects.rs`, `visual_hash.rs`, dan `mcp/`).

---

## 1. Status Gate Baseline yang Dijalankan Langsung

| Pemeriksaan | Hasil Terukur | Catatan |
|---|---|---|
| `cargo test -p aetheria-motion` | **PASS** (`8 passed; 0 failed`, 0 doc-test) | Semua unit test ada inline di `src/*.rs`; direktori `core/aetheria-motion/tests/` belum ada. |
| `(cd apps && npx vitest run)` | **PASS** (`40 files / 150 tests passed`, `8.64s`) | Menunjukkan ketidaksesuaian angka di `AGENTS.md` §3.1 yang masih tertulis `26 file / 103 tes`. |
| `.github/workflows/ci.yml` | **ADA & TER-TRACK GIT** (`.gitignore:68-69`) | Bertolak belakang dengan pernyataan `AGENTS.md` §3 bahwa repo tidak punya CI. Namun CI saat ini hanya menjalankan `2/24` spec Playwright dan belum menjalankan Node motion/visual benchmark atau Python tests. |

---

## 2. Skor Kematangan Aktual Berbasis Bukti (Recalculated vs Historical Baseline)

> Klaim persentase historis sebelumnya (`87.4%`) terlalu optimis karena menganggap keberadaan modul terisolasi di `core/aetheria-motion/` setara dengan integrasi runtime produksi. Berikut skor aktual pada `HEAD a62886e`:

| Area | Baseline Klaim | Skor Aktual (`a62886e`) | Ringkasan Alasan Penilaian |
|---|---:|---:|---|
| **1. JSON-Based Authoring** | 95% | **62%** | Schema v1 & validator dasar ada (`contract.rs`), tetapi validasi masih bolong (single `from_t`/`to_t` NaN, `offset` tak dicek, negative `effects.t`, broken `camera.target`/`action.target.id`, cycles tidak dicek di validator, zero docs/examples), migrasi v0 lossy, dan **6 kontrak JSON berbeda masih aktif paralel**. |
| **2. Data-Driven Controls** | 96% | **52%** | `ChannelRegistry` baru punya 18 channel dengan 1 fungsi stub `default_clamp_evaluator` untuk semua evaluator; `depends_on` tidak dipakai runtime; `aetheria-rig` & `window.AM` masih menyimpan definisi channel duplikat (`control_channels.json`, `control_rig.rs`, `custom_bone_channels.rs`, `ALLOWED_TRACK_NAMES`). |
| **3. Motion Interpolation** | 93% | **68%** | Time clamping, dedup key, bezier, SLERP, dan 5 Penner easing tersedia (`interpolation.rs`), namun masih kurang `quart`/`quint`/`circ`/`back`/`bounce`/`elastic`/`anime_hold`, guard zero-`Quat`, wrapped-angle, dan **duplikat interpolator masih tersebar** di `fcurve.rs`, `motion_path.rs`, `motion.rs`, `aetheria-tracks.js`, dll. |
| **4. Character Overlay** | 94% | **64%** | `overlay.rs` punya stack prioritas/additive, tetapi **tidak pernah dipanggil** oleh `RigScene` maupun `aetheria-engine`. `RigScene` hanya `Override` keras (`weight=1`), membuang group `root`/`squash`/`pelvis_offset`/`HandL,R`, dan terjadi clobbering `apply_vo_talk_overlay` / `lookAtCamera` / `Hand IK` vs spring. |
| **5. Object Interaction** | 90% | **48%** | **Ketidakkonsistenan transform terbukti nyata:** `RigScene` menghitung posisi prop di 5 titik terpisah; hanya renderer (`stage.rs`) memakai `attachTo`, sedangkan `camera`, `union_fit`, `ProjectedJoints`, `focusTarget`, dan `reachProp` memakai posisi statis tanpa `attachTo`. `Release` di `interaction.rs` & `resolve_scene_props_at` mental balik ke posisi rest awal. |
| **6. Cross-Domain Interpreter** | 78% | **30%** | `core/aetheria-engine/Cargo.toml` **tidak bergantung** pada `aetheria-motion`. Zero alur produksi memakai `UniversalMotionRuntime`. Evaluator `Html2d`/`Svg`/`Text`/`Shape`/`Effects` hanya mengeluarkan JSON map statis; `composite_effects_rgba` & restore `EffectPrefixCache` tidak terhubung. Plus ada kontrak putus UI ↔ Engine (`/api/render-media`, `/api/render-progress`). |
| **7. Legacy Cleanup** | 88% | **58%** | Ditemukan duplikat nyata (`apps/public/aetheria-motion.js` v2.1 stale vs `script/aetheria-motion.js`, duplikat easing/QA/renderers) dan *dead code* terkonfirmasi (`motion_adapter.rs` zero prod callers, `script_generator.rs`, file demo `apps/public/`, rute `/api/desktop/*` Excel/Word/PPT yang tidak ada). |
| **8. Visual Quality Regression** | 65% | **42%** | `m6_visual_regression.rs` hanya berisi 1 `#[test]` dengan stub CPU/JSON & 1 render self-equality `aria`, 0 baseline PNG/JSON tersimpan, belum mencakup animasi `HTML`/`SVG`/`Effects`/multi-frame smoothness/foot-drift/perf threshold/per-commit report/policy toleransi. |
| **Rata-Rata Aktual** | **87.4%** | **53.0%** | Fondasi modul individual sudah kuat, tetapi *wiring* lintas-crate, konsistensi transform, konsolidasi duplikat, dan benchmark visual produksi belum tersambung tuntas. |

---

## 3. Hasil Audit Rinci (Selesai, Parsial, Duplikat, Bug, Risiko)

### 3.1 Implementasi yang Sudah Selesai & Aktif
- Pipeline HTML5/JS Motion Studio (`film.json` + `script/scene*.js` + `window.AM` via `aetheria-stage.js`, `aetheria-tracks.js`, `aetheria-behaviors.js`, `aetheria-shapes-text.js`, `aetheria-post.js`) berjalan penuh dari agent tools (`film_scaffold`, `render_video`) ke Chromium CDP + FFmpeg (`html_renderer.rs`).
- `core/aetheria-rig` 3D/2.5D pipeline aktif melalui `/api/studio/rig/*` & `rig_studio` (`NprV2`, `NprV3` G-Buffer, `PartTree`/`SkinPreset`, `raster_vectorize`, `camera_fit`, `gltf_clip_retarget`).
- Foundation Pilar 6 (`StudioMarkupOverlay`), Pilar 7A (`visual_hash.rs` + `visual_search`), Pilar 7B (`/mcp` + `--mcp` stdio bridge), dan `oklab.rs` sudah mendarat di `HEAD`.

### 3.2 Implementasi yang Masih Parsial / Terputus
1. **Isolasi `core/aetheria-motion`:** Sudah independen (tidak bergantung pada `aetheria-rig`), namun menjadi *pulau terpisah* karena `aetheria-engine` tidak mengimpornya dan `aetheria-rig` hanya memanggil `eval_cubic_bezier` di `fcurve.rs:57`.
2. **`UniversalMotionRuntime` Domain Evaluators (`runtime.rs`):** Belum ada evaluator `Scene`; `Html2d`/`Svg`/`Text`/`Shape`/`Effects` tidak menghasilkan render HTML/CSS/SVG/DOM maupun compositing aktual; `Object`/`Camera`/`Rig` tidak membaca `timeline.transform`/`path_points`, `weight`/`blend_mode`, atau `push_delta`.
3. **Skenario Overlay & Interaksi:** `Run + Gesture`, `Walk + Object Carry`, `Jump + Upper-Body Overlay`, dan `Release -> Keep Final Pose` belum teruji maupun terjamin end-to-end.
4. **Engine ↔ UI Envelope Disconnects:**
   - `studio/renderer.rs:175-180` mengembalikan `{ success, renderId, ... }`, sedangkan `apps/src/lib/studioRenderJob.ts:82-96` membaca `json.data?.renderId` (error UI).
   - `studio/renderer.rs:191-193` mengembalikan `{ jobs }`, sedangkan `RenderQueuePanel.tsx:94-101` mengharapkan `json.data` array.
   - `BoundHtmlFilmStage` mengabaikan `NexusVideoProps` meski `ClipEditModal`/`SelectedLayerOverlay` masih mengeditnya.

### 3.3 Bug Kritis yang Terdeteksi
1. **Transform Prop Tidak Konsisten di `RigScene` (`scene.rs` & `universal_motion.rs`):**
   - Hanya `stage.rs` yang memanggil `resolve_scene_props_at` (`attachTo`).
   - Kamera (`scene.rs:586-599`), `union_fit` (`scene.rs:201-206`), `evaluate_projected_joints` (`scene.rs:1037-1043`), `focusTarget` (`universal_motion.rs:381-384`), dan `reachProp` (`universal_motion.rs:409-413`) memanggil `evaluate_prop_transform` mentah — menyebabkan kamera & pandangan karakter menarget posisi lantai sementara gelasnya sedang dibawa di tangan aktor.
   - `resolve_scene_props_at` (`universal_motion.rs:259`) juga tidak mengalikan `att.offset` dengan `skel.scale`.
2. **Prop Snap-Back Saat `Release` / Setelah `to_t`:**
   - Di `aetheria-motion/src/interaction.rs:238-255`: setelah `t > grab.to_t`, `Grab` tidak lagi berlaku dan `Release` tanpa `target_pos` membiarkan prop jatuh kembali ke pose rest `t=0`.
   - Di `aetheria-rig/src/universal_motion.rs:254-263`: setelah `t > att.to_t`, prop kembali ke `evaluate_prop_transform(prop, t)`.
   - Di `interaction.rs:242-246`: `Grab` mengabaikan offset anchor objek (mis. `"handle"`).
3. **Konflik Overlay di `RigScene`:**
   - `apply_rig_pose_group_mask` (`universal_motion.rs:269-311`) mengabaikan `root`, `squash`, `pelvis_offset` pada `torso`, `HandL/R` pada lengan, dan slot `30..32` pada `control_rig_keys`.
   - `apply_vo_talk_overlay` (`scene.rs:496`) menimpa lengan & kepala yang sedang di-overlay `channel_motion`/`control_rig_keys`.
   - `lookAtCamera` (`scene.rs:619-637`) menimpa `focusTarget`/`headYaw`/`manual_poses`.
   - `WorldSkeleton::solve` Hand IK (`skeleton.rs:470`) menimpa angular spring `ForeArm`.
   - `motion.rs:72-74` membocorkan `expr` beat pertama ke waktu sebelum beat dimulai.
   - `qa.rs:209` memeriksa `contralateral_walk_ok` walau lengan sedang dikontrol oleh `channel_motion` overlay.
4. **Celah Validasi `contract.rs`:** `UniversalTarget.offset`, single `from_t`/`to_t`, `effects.t` negatif / nol-durasi, `cameras[].target`, `action.target.id`, `timeline[].id`, `channels` unknown/out-of-range/unsorted, attachment cycle sebelum runtime, dan kecocokan `domain` belum tervalidasi lengkap.
5. **Zero-Quat NaN & Missing Easing (`interpolation.rs`):** `slerp_shortest_path` bisa memproduksi `NaN` untuk `Quat::ZERO`; `eval_penner_ease` belum memiliki `quart`/`quint`/`circ`/`back`/`bounce`/`elastic`/`anime_hold`.

### 3.4 Sistem Duplikat & Dead Code Terkonfirmasi (Ringkasan Area 7)
- **Duplikat Kandidat Konsolidasi:**
  1. `apps/public/aetheria-motion.js` (v2.1, 38 KB, *stale*) vs `apps/public/script/aetheria-motion.js` (123 KB, kanonik).
  2. Interpolator ganda: `aetheria-motion/src/interpolation.rs` vs `aetheria-rig/src/{fcurve.rs, motion_path.rs}` vs `apps/public/script/aetheria-tracks.js`.
  3. Registry ganda: `aetheria-motion/src/registry.rs` vs `aetheria-rig/src/{control_channels.rs, control_rig.rs, custom_bone_channels.rs}`.
  4. QA/Linter berlipat: `aetheria-rig/src/{qa, qa_channels, motion_qa, silhouette_qa, universal_motion}.rs` dan `studio/renderer.rs` vs `studio_cmds.rs` vs `tool/render.rs`.
- **Dead Code Terkonfirmasi:**
  1. `core/aetheria-rig/src/motion_adapter.rs` (0 pemanggil produksi).
  2. `core/aetheria-engine/src/studio/script_generator.rs` (`CompositionPreset` mock tanpa caller produksi).
  3. Artefak demo lawas di `apps/public/` (`conspiracy_preview.html`, `tahukah_kamu_preview.html`, `script/scene1..6.js`, file audio/gambar demo tak tereferensi).
  4. Rute office `/api/desktop/*` (`desktopBridge.ts:135-175` & `desktop/window.rs:56-63`) yang tidak memiliki implementasi handler di `desktop/mod.rs` / `src-tauri`.

### 3.5 Risiko Perubahan & Prioritas Pengerjaan
- **Risiko:** Memecah kontrak yang dipakai `RigStudioPanel.tsx`, test regresi G1–G7/K7 (`Legacy`/`NprV2`), `AM_API.md` parity test (`motionHarnessSpec.test.ts`), atau `fast-gate.mjs` cache Cargo.
- **Prioritas Urutan Eksekusi (Tahap 1–6):**
  1. **Tahap 1 (Fondasi Area 1–3):** Perketat `contract.rs` & migrasi loss-free + dokumentasi/contoh JSON; konsolidasikan `registry.rs` (semua channel Rig + 2D/Obj/Cam + custom bone channels + domain evaluator); lengkapi `interpolation.rs` dan delegasikan `fcurve.rs`/`motion_path.rs` ke `aetheria-motion`.
  2. **Tahap 2 (Animasi Area 4–5):** Selesaikan overlay weighted/additive di `RigScene` & `RigDomainEvaluator`; satukan **1 Single Source of Truth `ResolvedSceneProps`** untuk renderer + kamera + `union_fit` + `ProjectedJoints` + `focusTarget` + `reachProp`; perbaiki `Release` pose persistence & anchor alignment di `interaction.rs`; uji seluruh 7 skenario Area 4 & 8 skenario Area 5.
  3. **Tahap 3 (Universal Runtime Area 6):** Hubungkan `core/aetheria-engine` -> `aetheria-motion`; bangun interpreter multi-domain (`RigScene` adapter + generator/bridge HTML5/`window.AM`/DOM/SVG/Text/Shape/Effects + CDP/GPU render + `EffectPrefixCache` & `composite_effects_rgba` aktif + scheduler dependensi lintas-domain).
  4. **Tahap 4 (Konsolidasi Area 7):** Hapus *dead code* terkonfirmasi (cek semua consumer dulu), perbaiki envelope mismatch `/api/render-media` & `/api/render-progress`, rapikan duplikat, dan mutakhirkan dokumen.
  5. **Tahap 5 (Visual Regression Area 8):** Lengkapi 11 scene benchmark permanen + baseline + metrik kontinuitas/smoothness/foot-drift/timing/determinism/perf + laporan per-commit + aturan toleransi + update `.github/workflows/ci.yml`.
  6. **Tahap 6 (Final Audit):** Verifikasi `npm run test:fast` penuh, Playwright/E2E tanpa regresi, hitung ulang skor seluruh 8 area, dan terbitkan `docs/architecture/AETHERIA-100-PERCENT-READINESS.md`.
