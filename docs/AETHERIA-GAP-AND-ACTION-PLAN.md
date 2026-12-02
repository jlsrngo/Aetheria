# Aetheria Gap Audit & Action Plan

**Tanggal Audit:** 2026-12-02  
**Baseline Commit:** `e344f5c` (`main`)  
**Rujukan Upstream:** [`1000Pro-1997/Chickxel`](https://github.com/1000Pro-1997/Chickxel) (`61eb636`) & `docs/CHICKXEL-CLEANROOM-BLUEPRINT.md`

> [!IMPORTANT]
> Dokumen ini merangkum seluruh bagian yang **bisa dan perlu dikerjakan** berdasarkan audit dua arah:
> 1. Celah aturan internal, keamanan path, race UI, dan kabel end-to-end Aetheria yang masih putus.
> 2. Celah implementasi parsial maupun fitur bernilai tinggi dari `1000Pro-1997/Chickxel` yang relevan untuk pipeline motion/rig/AI Studio Aetheria (tetap wajib **clean-room**, dilarang menyalin kode sumber Chickxel).
>
> **Cara eksekusi (`AGENTS.md §2`):** Kerjakan per **1 batch terfokus** (1–2 topik), verifikasi per crate + E2E relevan, lalu jalankan `npm run test:fast` 1× di akhir batch.

---

## Ringkasan Prioritas (**Total: 23 Tugas — `P0`, `P1`, & `P4` Selesai ✅; Tersisa `P2` & `P3`**)

| Prioritas | Fokus Batch | Status & Item | Dampak Utama |
|---|---|---|---|
| **P0** | Keamanan Path, Penghapusan Menu Microstock, & Aturan UI | ✅ **Selesai** (`P0-1..P0-4`) | Menutup bypass isolasi workspace desktop, menghapus menu/UI Microstock (dipindah ke skill nanti) sekaligus menuntaskan failure `studio-toolbar-layout`, menghapus CSS hijau/emerald & hardcode gelap |
| **P1** | Penyambungan Kabel End-to-End (Blender Parity + Studio Runtime) | ✅ **Selesai** (`P1-1..P1-4`) | Mengaktifkan `cloth_sim`, `constraints`, `physics_bridge`, `MotionEditorSuite` F-curve/NLA/Drivers, & `universal_interpreter` di render/playback nyata |
| **P2** | Penutupan Celah Adaptasi Chickxel (`Pilar 1–7B`) | ⬜ **Tersisa** (`P2-1..P2-7`) | Menyambungkan efek `aetheria-stage.js` + `effects.rs`, `NprV3` connected components & settings, `apply_temporal_majority`, `cutout_bind` PartTree/Skins, Markup 3D/Sketch, dan Reference/MCP tools |
| **P3** | Fitur Bernilai Tinggi Baru dari Chickxel (`Pilar 8` & Ekspansi) | ⬜ **Tersisa** (`P3-1..P3-4`) | Menambah `sdf_extrude.rs` (2D→3D GLB prop), katalog efek VFX komposabel, `AtlasPacker` cutout, dan per-frame layer pivots |
| **P4** | Kebersihan Dokumen, Async I/O, & Modularisasi | ✅ **Selesai** (`P4-1..P4-4`) | Menyelaraskan `apps/design.md`, `RIG_API.md`, `docs/agents/*`, mengganti `std::fs` di async handler; modularisasi lanjutan mengikuti disentuhnya file P2/P3 |

---

## P0 — Keamanan Path, Penghapusan Menu Microstock, & Pelanggaran Aturan UI

### P0-1. Tutup celah isolasi path di handler HTTP desktop & files (`AGENTS.md §1.4`)
- **Masalah:**
  - `core/aetheria-engine/src/desktop/fs.rs:119-140` (`handle_folder_tree`) langsung membaca tree folder dari `folderPath` tanpa memanggil `check_allowed_path`.
  - `core/aetheria-engine/src/desktop/fs.rs:144-195` (`handle_read_file`, `handle_write_file`) memanggil `set_active_workspace_root(dir)` **sebelum** validasi `check_allowed_path`, sehingga root isolasi dapat digeser oleh payload request.
  - `core/aetheria-engine/src/files.rs:56-71` (`resolve_base_dir`) menerima `directory`/`workspacePath`/`x-aetheria-directory` langsung dari request untuk menentukan `base_dir`.
- **Target:** Validasi `check_allowed_path` terhadap workspace aktif / daftar root terverifikasi sebelum membaca/menulis, dan hentikan override `set_active_workspace_root` sepihak dari payload tanpa izin eksplisit.
- **Verifikasi:** Unit test di `aetheria-engine` (`desktop::fs`, `files`) memastikan traversal / path di luar workspace ditolak HTTP error terstruktur.

### P0-2. Hapus Menu & Mode UI Microstock dari Studio (akan dijadikan Skill nanti)
- **Masalah & Keputusan:** Menu Adobe Stock Microstock sudah berbeda tujuan dari Studio utama, tidak terpakai lagi di UI, serta menjadi sumber bug sidebar `studio-toolbar-layout.spec.ts:194` (race `useMicrostockStore.ts` `toggleMode` vs `syncManifest`). Alih-alih memperbaiki race store-nya, menu UI Microstock dihapus dan nantinya dipaketkan sebagai Skill eksternal terpisah.
- **Target:**
  - Hapus menu/panel & state UI Microstock di frontend: `apps/src/components/studio/panels/MicrostockPanel.tsx`, tombol `activity-bar-microstock-btn` di `apps/src/components/workstation/activity/WorkstationActivityBar.tsx`, kontrol mode Microstock di `apps/src/components/studio/Timeline.tsx` & `apps/src/components/studio/timeline/TimelineHeaderToolbar.tsx`, state sidebar `"microstock"` di `apps/src/pages/UnifiedWorkstationPage.tsx`, integrasi antrean di `RenderQueuePanel.tsx`, `apps/src/hooks/useMicrostockStore.ts`, `apps/src/lib/microstockUtils.ts` (+ `.test.ts`), dan `apps/src/types/microstock.ts`.
  - Hapus/sesuaikan test E2E UI terkait (`e2e/microstock-lock.spec.ts`, `e2e/microstock-progress-and-notice.spec.ts`, `e2e/microstock-theme-metadata.spec.ts`, `e2e/studio-microstock-mode.spec.ts`, dan langkah assertion Microstock di `e2e/studio-toolbar-layout.spec.ts`).
  - Catat & ekstrak logika/prompt di `core/aetheria-engine/src/studio/microstock/*` (`adobe_stock_prompt.md`, dll.) serta `story-core.js` untuk disiapkan menjadi skill terpisah saat tahap pembuatan skill, dan bersihkan rute/referensi prompt yang sudah tidak relevan di engine bila diperlukan.
- **Verifikasi:** `npm run typecheck`, `vitest`, `npx playwright test e2e/studio-toolbar-layout.spec.ts`, dan `git grep` memastikan menu UI Microstock bersih tanpa reference rusak.

### P0-3. Hapus pelanggaran warna hijau/emerald & warna hex hardcoded (`UI-AND-SKILLS.md`)
- **Masalah:**
  - `apps/src/components/studio/RigStudioPanel.tsx:279` memakai `border-emerald-500/40 bg-emerald-500/10 text-emerald-300` (melanggar larangan hijau/emerald di `docs/agents/UI-AND-SKILLS.md:11`).
  - `apps/src/components/studio/HtmlFilmStage.tsx:332-347`, `apps/src/components/studio/HtmlMotionPlayer.tsx:45-54`, `apps/src/components/workstation/activity/WorkstationActivityBar.tsx:37-52`, dan `apps/src/components/studio/timeline/TimelineHeaderToolbar.tsx:213,433` memakai hex literal gelap hardcoded (`#0A0A0C`, `#121215`, `#cf6613`, `#CCFF00`, `#FF9F43`) alih-alih token CSS tema di `apps/src/index.css`.
- **Target:** Ganti ke token CSS tema (`--accent`, `--surface-*`, `--text-*`, atau semantic amber/blue non-green untuk banner sukses) agar konsisten di Dark, Light, dan Neobrutalism.
- **Verifikasi:** `npx playwright test e2e/no-green-ui-style.spec.ts` + cek visual/Vitest komponen Studio.

### P0-4. Lengkapi route `desktopBridge.ts` & selaraskan envelope `/api/render-progress`
- **Masalah:**
  - `apps/src/lib/desktopBridge.ts:62,69,85-86` memanggil `POST /api/desktop/minimize` dan `POST /api/desktop/maximize` yang tidak ada di `core/aetheria-engine/src/desktop/mod.rs:21-43`, dan `isMaximized`/`onMaximizedChange` masih stub tetap.
  - `core/aetheria-engine/src/studio/renderer.rs:202-203` mengembalikan objek datar pada `GET /api/render-progress?renderId=...`, sedangkan mode list (`lines 196-200`) membungkus respons dengan `{ "success": true, "data": ... }`.
- **Target:** Implementasikan route/state atau bersihkan fallback mati di `desktopBridge.ts`, dan seragamkan envelope `{ "success": true, "data": job }` dengan kompatibilitas klien.

---

## P1 — Penyambungan Kabel End-to-End Fitur Baru (Blender Parity & Motion)

### P1-1. Sambungkan `ClothMeshSim` & `ConstraintStack` ke `RigFilmSpec` / `RigScene`
- **Masalah:** `core/aetheria-rig/src/cloth_sim.rs` (`ClothMeshSim`) dan `core/aetheria-rig/src/constraints.rs` (`ConstraintStack`, `RigConstraintSpec`) baru di-re-export di `core/aetheria-rig/src/lib.rs:138,140`, belum memiliki pemanggil di `schema.rs`, `scene.rs`, maupun `aetheria-engine`.
- **Target:** Tambah field opsional `#[serde(default)]` `cloth_meshes` dan `constraints` di `ActorSpec`/`RigFilmSpec` (`schema.rs`), lalu evaluasi `ConstraintStack` (pasca-pose / pra-IK atau sesuai urutan stack) dan `ClothMeshSim` di `RigScene` (`scene.rs`).
- **Verifikasi:** Render tes deterministik di `aetheria-rig` + E2E render rig memakai constraint `TrackTo`/`FollowPath` & simulasi cloth mesh menghasilkan frame PNG berbeda dan deterministik.

### P1-2. Sambungkan `physics_bridge` & `PhysicsBake` ke pipeline render `RigScene`
- **Masalah:** `core/aetheria-engine/src/studio/physics_bridge.rs` dan `tool/physics_intent_tool.rs` sudah menghitung simulasi `rapier3d` + `PhysicsBake` JSON, tetapi objek fisika belum otomatis menggerakkan transformasi `Prop` / `Actor` di `RigScene` (`scene.rs`) saat render film 3D.
- **Target:** Tambah hook opsional `physics_bake` / `physics_bakes` di `RigFilmSpec` atau resolusi `PhysicsBake` key untuk mendorong posisi/rotasi aktor & prop kaku selama `eval_frame_scene`.
- **Verifikasi:** E2E render MP4/PNG menunjukkan bola/prop jatuh dan memantul secara visual di viewport `aetheria-rig`, bukan hanya di output JSON.

### P1-3. Teruskan `NexusVideoProps` & F-Curve/NLA/Drivers ke `BoundHtmlFilmStage` + Stage Playback
- **Masalah:**
  - `apps/src/components/studio/HtmlFilmStage.tsx:355-357` (`BoundHtmlFilmStage`) membuang prop `props` (`NexusVideoProps`) yang dikirim dari `StudioPreview.tsx:262-264`.
  - Data `fcurveChannels`, `nlaStrips`, dan `propertyDrivers` dari `MotionEditorSuite.tsx` disimpan di `Timeline.tsx:289-315` ke `activeComposition.props`, namun `BoundHtmlFilmStage` mengabaikannya sehingga pengeditan kurva/NLA/driver belum memengaruhi preview iframe maupun ekspor video.
- **Target:** Teruskan `props` / override `fcurveChannels`, `nlaStrips`, `propertyDrivers` ke `htmlStageBridge.ts` -> `window.__nexusProps` / host evaluator sebelum `renderAt(t)`, serta baca di `aetheria-engine` render export.
- **Verifikasi:** Playwright test mengedit F-curve / NLA strip di `MotionEditorSuite` dan membuktikan transformasi frame pada iframe stage ikut berubah.

### P1-4. Lengkapi `universal_interpreter.rs` agar memuat `aetheria-motion.js` & domain `Effects`
- **Masalah:** `core/aetheria-engine/src/studio/universal_interpreter.rs:119-312` menghasilkan `index.html` yang hanya memuat `script/scene1.js` tanpa `/script/aetheria-motion.js` (sehingga `evalEase` selalu fallback linear karena `window.AM` undefined) dan mengabaikan domain `Effects` (`_ => {}` di line 149) serta `pathPoints`.
- **Target:** Suntikkan `/script/aetheria-motion.js` (+ metadata ready) ke scaffold output dan teruskan item domain `Effects` / `pathPoints` ke generator HTML2D.
- **Verifikasi:** Uji integrasi di `aetheria-engine` memverifikasi compile Universal Motion dengan kurva non-linear & node `Effects` menghasilkan scene HTML yang valid dan berjalan dengan `window.AM`.

---

## P2 — Penutupan Celah Adaptasi Chickxel (`Pilar 1–7B`)

### P2-1. Eksekusi efek Pilar 5 nyata di `aetheria-stage.js` & lengkapi `apply_single_rgba_effect`
- **Masalah:**
  - `apps/public/script/aetheria-stage.js:577-700,892-1024`: `render()` hanya menggeser `x/y` memakai `moves.sum` dan mengembalikan array `deferredPasses`, tanpa mengeksekusi pixel/canvas filter (`glow`, `outline`, `drop_shadow`, `tint`, `afterimage`, `motion_blur`), tanpa Delta-Pixel `ClipToPrevious` mask di offscreen canvas, tanpa injeksi `effectivePivot` (`moves.shift`) ke anchor layer, dan tanpa memakai `createEffectPrefixCache` (`aetheria-motion.js:3262-3318`).
  - `core/aetheria-motion/src/effects.rs:389-458`: `apply_single_rgba_effect` belum menangani `"drop_shadow"` maupun `"motion_blur"` (jatuh ke `_ => {}`).
  - Belum ada tool AI untuk memodifikasi stack efek terstruktur & `expand_canvas_for_effects` (`PixelTools.Effects.cs` di Chickxel).
- **Target:** Implementasikan `drop_shadow` & `motion_blur` di `effects.rs`, aktifkan rendering efek 3-fase + `ClipToPrevious` offscreen canvas + prefix cache + `effectivePivot` di `aetheria-stage.js` / `aetheria-motion.js`, dan sinkronkan `.aetheria/reference/AM_API.md`.

### P2-2. Aktifkan Connected-Component `object_id`, `ContactShadow`, & setting `NprV3` (`Pilar 2`)
- **Masalah:**
  - `compute_connected_component_ids` di `core/aetheria-rig/src/gbuffer_pass.rs:91-150` belum dipanggil di `gltf_actor.rs` (`object_id` masih diisi `prim.material_idx`), sehingga sub-mesh terpisah dengan 1 material tidak punya outline Tier 3.
  - `OutlineUniform` (`gbuffer_pass.rs:561-564`) memakai nilai hardcoded (`dims`, `0.50`, `50deg`, `14`) dan `render_nprv3` (`L821-870`) melewatkan `DrawKind::ContactShadow`.
  - `schema.rs` belum menyediakan struct opsional `npr_v3_settings` (`outline_width_px`, `crease_deg`, `albedo_edge_thresh`, `outline_darken`, `shade_steps`).
- **Target:** Kirim per-vertex/per-component ID ke buffer G-Buffer, hitung `pixel_size` dari `camera.fov_deg` & jarak scene aktual, render `ContactShadow` pada `NprV3`, dan ekspos parameter `NprV3` di `schema.rs` (tetap menjaga `Legacy` dan `NprV2` identik 100%).

### P2-3. Sambungkan `TemporalMajority`, ink mask, estimator skala ke-3, & non-destructive remap (`Pilar 1`)
- **Masalah:**
  - `apply_temporal_majority` (`core/aetheria-rig/src/raster_vectorize.rs:1003`) belum dipanggil oleh `sprite_clip.rs` atau path multi-frame lain.
  - `dark_mask` (`L755-768`) dihitung tetapi tidak dimanfaatkan; `estimate_axis_scale` (`raster_vectorize_grid.rs:91-251`) baru memakai `BlockScale` + `ColorEdges` (belum ada estimator `OutlineThickness`); `PaletteEdits` di `cutout_handlers.rs` menjalankan ulang K-Means alih-alih remap non-destruktif berbasis cache `source_bins`.
- **Target:** Integrasikan `apply_temporal_majority` pada ingest multi-frame, tambah unit/E2E test multi-frame sprite sheet, dan dukung remap cache `PaletteEdits` cepat tanpa re-clustering.

### P2-4. Ekspos `partTree`, `skins`, & `skinPresets` ke `rig_studio` / `cutout_bind` (`Pilar 4`)
- **Masalah:** `core/aetheria-engine/src/tool/rig_studio.rs:105-125` (`cutout_bind`) dan `core/aetheria-engine/src/studio/rig_bridge/cutout_handlers.rs:44-54,199-234` hanya menerima `bindings`, belum mengekspos `partTree`, `skins`, maupun `skinPresets` meskipun runtime [part_tree.rs](file:///e:/JS/ArunakiNexus/core/aetheria-rig/src/part_tree.rs) dan [cutout_rig.rs](file:///e:/JS/ArunakiNexus/core/aetheria-rig/src/cutout_rig.rs) sudah siap.
- **Target:** Tambahkan opsi `partTree`, `skins`, `skinPresets` pada request/schema `cutout_bind` dan aksi baca/edit non-destruktif (`set_skin_preset`, `list_skins`) di `rig_studio`.

### P2-5. Perluas Studio Markup Loop untuk 3D Rig, multi-warna, & Sketch Pad (`Pilar 6`)
- **Masalah:**
  - `apps/src/components/studio/preview/StudioPreviewHeader.tsx:187` menyembunyikan tombol Markup ketika `rigMode === true`.
  - `apps/src/components/studio/preview/StudioMarkupOverlay.tsx:79-83,234,291` mengunci warna `#EF4444`, auto-send tanpa kolom catatan tambahan, dan belum punya tombol Save/Copy clean frame, pemilih warna, Sketch Pad kosong + preset rasio, maupun markup gambar dari thread chat.
- **Target:** Buka dukungan Markup untuk stage 3D (`rigMode`) lewat capture canvas/WebGL `preserveDrawingBuffer` aman, tambah pemilih warna + tombol Simpan Frame + mode Sketch Pad opsional.

### P2-6. Cache persisten & tool manajemen Visual Search (`Pilar 7A`)
- **Masalah:** `core/aetheria-engine/src/studio/visual_hash.rs:330-352` memindai & men-decode ulang PNG di `ref/extracted/frames/`, `img/`, dan `.aetheria/skills/*/assets/` setiap kali `visual_search` dipanggil. Tool manajemen referensi (`add_reference`, `get_reference`, `get_style_rules`) seperti di Chickxel `PixelTools.References.cs` belum tersedia.
- **Target:** Cache sidik jari `visual_hash_256` per path + `mtime` di workspace metadata (tetap mengecualikan `benchmarks/`), plus tambahkan aksi manajemen referensi dan rule gaya proyek.

### P2-7. Tambah panel/dialog koneksi MCP eksternal (`Pilar 7B`)
- **Masalah:** Server `/mcp` HTTP dan bridge `--mcp` stdio sudah ada (`core/aetheria-engine/src/mcp/`), namun UI Studio belum menampilkan status endpoint `/mcp`, pilihan `McpScope`, dan tombol salin konfigurasi JSON untuk Claude Code / Codex / Cursor (`ExternalAiDialog.cs` di Chickxel).
- **Target:** Tambah section ringkas di Settings / Studio untuk menampilkan command `--mcp` / URL `/mcp` + tombol Copy JSON config.

---

## P3 — Fitur Bernilai Tinggi Baru dari Chickxel (`Pilar 8` & Ekspansi Domain)

### P3-1. Pilar 8 — 2D-to-3D Smooth SDF + Naive Surface Nets + GLB Export (`core/aetheria-rig/src/sdf_extrude.rs`)
- Pipeline clean-room dari spesifikasi §10 [CHICKXEL-CLEANROOM-BLUEPRINT.md](file:///e:/JS/ArunakiNexus/docs/CHICKXEL-CLEANROOM-BLUEPRINT.md#L368-L378) untuk mengubah sketsa ortografis 2D + garis pemandu vektor menjadi mesh 3D mulus (CSG views / round lathe + Naive Surface Nets + normal gradien 8-sudut) dan menulis `.glb` prop siap pakai `StageSpec.props`.

### P3-2. Ekspansi Katalog Efek VFX Komposabel (`effects.rs` & JS Stage)
- Tambah secara clean-room efek gerak/anime VFX berprioritas tinggi dari kategori `OfficialEffects` Chickxel: `shockwave`, `hitflash`, `rimlight`, `innerglow`, `hologram`, `shine`, `squash`, `shake`, `bob`, `explode`, `melt`, `appear`/`fade`.

### P3-3. Atlas Packing Cutout & Sprite (`cutout_slice.rs` / `cutout_rig.rs`)
- Kemas `parts/part_XX.png` menjadi texture atlas opsional (skyline packing + UV rect metadata) guna mengurangi jumlah tekstur GPU saat cutout rig memiliki banyak part.

### P3-4. Per-Frame Layer/Part Pivots & Mode Kontrol Style Reference
- Dukung override pivot per beat/frame pada `cutout_rig.rs` dan opsi `style_reference_mode` (`auto | none | specific`) pada workflow generasi aset AI.

---

## P4 — Kebersihan Dokumentasi, Async I/O, & Modularisasi

### P4-1. Perbaiki kontradiksi `apps/design.md` & selaraskan `docs/agents/*`
- `apps/design.md:10-15,25,67-133` masih menyarankan warna hijau `oklch(62% 0.19 155)`, melarang permukaan terang, dan merujuk nama halaman usang (`ChatPage`, `WorkspacePage`), bertentangan langsung dengan `docs/agents/UI-AND-SKILLS.md`.
- Hapus/perbarui referensi file terhapus `docs/backlog-integrasi-sosial-dan-akun.md` (tertinggal di `docs/agents/REPO-MAP-AND-BENCHMARKS.md:20`, `docs/architecture/AETHERIA-100-PERCENT-READINESS.md:175`, `docs/architecture/MODULE-DEPENDENCY-AUDIT.md:53`) dan katalog usang `.aetheria/AETHERIA.md:11,27,36`.
- Perbarui klaim usang `±177 any` (saat ini `0` di `apps/src/`), `11 key={index}` (saat ini `3` di `LiveDocumentPreview.tsx:40`, `WorkstationLeftExplorer.tsx:194`, `CenterEditorView.tsx:165`), dan jumlah file test Vitest (`41` file) di `docs/agents/CODING-STANDARDS.md` & `DEFINITION-OF-DONE.md`.
- Evaluasi dan hapus/arsipkan `apps/public/script/scene1.js`..`scene6.js` jika memang demo lama.

### P4-2. Sinkronkan `.aetheria/reference/RIG_API.md` & pesan error `rig_studio.rs`
- Dokumentasikan `renderProfile: "npr_v3"`, `camera[].mode: "union_fit"`, `retargetClipPath`, `skinPreset`, `paletteSwap`, `stepOffset`, `noiseStrength`, parameter `vectorize`/`pinnedColors`/`excludedColors` pada `cutout_slice`, serta `physics_intent`.
- Perbarui pesan fallback error di `core/aetheria-engine/src/tool/rig_studio.rs:602` agar mencantumkan `"describe"` dan `"design_preview"`.

### P4-3. Pastikan guard `.aetheria/skills/` teruji di CI/dev & lengkapi `DEFINITION-OF-DONE.md`
- Tambahkan catatan `npm run skills:pull` / `npm run skills:test` di `DEFINITION-OF-DONE.md` / `UI-AND-SKILLS.md` agar `motionHarnessSpec.test.ts:32-43` dan `story_camera_lint.rs` tidak diam-diam mengembalikan hasil kosong (`[]`) ketika `.aetheria/skills/` absen.

### P4-4. Ganti `std::fs` di async handler & modularisasi bertahap (`CODING-STANDARDS.md`)
- Migrasikan pembacaan/penulisan file sinkron di handler `async` (`desktop/fs.rs`, `files.rs`, `studio/motion.rs`, `studio/renderer.rs`, `universal_interpreter.rs`) ke `tokio::fs` / `tokio::task::spawn_blocking`.
- Pecah file >500 baris (seperti `MotionEditorSuite.tsx`, `rigid_body.rs`, `gbuffer_pass.rs`, `raster_vectorize.rs`) menjadi submodul terfokus **hanya saat file tersebut disentuh** oleh batch perbaikan terkait (`AGENTS.md §1.2`).
