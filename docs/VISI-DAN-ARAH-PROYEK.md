# Visi & Arah Final Proyek — AetheriaNexus

Dokumen ini merangkum **tujuan produk akhir**, **pipeline 9 tahap studio animasi 3D**, **aturan arsitektur**, dan **status pembersihan modul** di AetheriaNexus.

---

## 1. Tujuan Produk Akhir

**AetheriaNexus** adalah **Animation Film Editor & Studio Pembuat Film Animasi 3D berbasis LLM** — aplikasi desktop terpadu (Tauri v2 + Rust + React) tempat manusia dan agen LLM membangun film animasi dari ide/naskah hingga video MP4 siap tayang.

Perbedaan fundamental terhadap Blender:
- **Blender** dirancang untuk *operator manusia* (klik/drag interaktif, ribuan menu/modifier).
- **AetheriaNexus** dirancang **LLM-native & deklaratif**: seluruh proses produksi dari modeling sampai export film dapat digerakkan secara deterministik oleh LLM melalui kontrak teks/JSON yang ringkas, sekaligus tetap bisa ditinjau dan disunting manusia di antarmuka studio.

---

## 2. Pipeline Inti 9 Tahap Studio Animasi 3D

Seluruh arsitektur AetheriaNexus diarahkan murni pada **9 tahap produksi film animasi 3D** berikut:

| # | Tahap Pipeline | Crate / Modul Inti |
|---|---|---|
| **1** | **Modeling** | `core/forma-core`, `core/forma-lang` |
| **2** | **Sculpting (Declarative / Field-Based)** | `core/forma-core` |
| **3** | **UV & Shading / Material** | `core/forma-core` (`uv`), `core/aetheria-render` (shader NPR/MToon/PBR) |
| **4** | **Rigging** | `core/aetheria-render` (`skeleton`, `auto_weight`, `gltf_skinning`, `ik`, `constraints`, `rigged_glb`) |
| **5** | **Animasi & Fisika** | `core/aetheria-render` (`fcurve`, `animation_state`, `motion_library`, `lipsync`, `physics`, `cloth_sim`, `soft_body`, `rigid_body`, `particle_3d`) |
| **6** | **Kamera & Render GPU** | `core/aetheria-render` (`renderer`, `gbuffer_pass`, `camera`, `scene`, `stage` — `wgpu` + WGSL) |
| **7** | **Compositing** | `core/aetheria-render` / `core/aetheria-engine` (post-process, color grading, bloom, DOF, overlay) |
| **8** | **Video Sequence Editor (Timeline) + Audio** | `apps/` (`Timeline`, `StudioPreview`, `RigStudioPanel`, `SceneAudioSync`), `core/aetheria-engine` (`film_timeline_ops`, `subtitles`, `sfx`, `voicebox`), `core/voicebox` |
| **9** | **Export MP4 via FFmpeg** | `core/aetheria-engine` (`ffmpeg_pipeline`, `media_stream`, `render_cache`) |

---

## 3. Aturan Keras Arsitektur

1. **Satu Geometry Kernel (`core/forma-core`).**
   Dilarang membuat geometry engine alternatif, sistem paralel, atau generator mesh terpisah di crate lain untuk menggantikan Forma. Rincian lengkap ada di [`ARAH-PENGERJAAN-FORMA.md`](ARAH-PENGERJAAN-FORMA.md).
2. **Kontrak Bahasa & Komunikasi Forma Tetap Utuh.**
   Cara komunikasi LLM ↔ Forma, dialek **Forma-Pipe**, **Forma-Lang**, **grammar GBNF**, dan eksekusi transaksional **tidak diubah**. Peningkatan kualitas dilakukan dengan memperkuat algoritma internal `forma-core`.
3. **Tanpa Menambah LLM Baru.**
   Kualitas objek dan film dinaikkan melalui kecerdasan algoritma deterministik di engine, bukan menambah rantai model AI baru.
4. **Render di GPU, Encode di FFmpeg.**
   Visual 3D di-render di GPU (`wgpu`); FFmpeg hanya digunakan di tahap akhir untuk membungkus frame RGBA + audio menjadi video MP4.

---

## 4. Peta Kebersihan Repo (Disimpan vs Dihapus)

### Disimpan & Dikecualikan dari Penghapusan
- **Bawaan Forma (#5):** `core/forma-print`, `core/forma-wasm`, `core/forma-patches` — tetap disimpan sebagai bagian paket bawaan Forma.
- **Tool Pendukung yang Akan Dikembangkan Nanti (#6 — `[AKAN DIKEMBANGKAN]`):**
  - **Sosial media (`social_publisher.rs` + `scheduler.rs`):** ditandai `[AKAN DIKEMBANGKAN]` dan **di-skip dari build default** lewat feature flag `#[cfg(feature = "social")]` di `core/aetheria-engine/Cargo.toml` (aktifkan kembali dengan `--features social`).
  - **Lainnya:** `ai_benchmark.rs`, `tool/codemode.rs`, `tool/lsp.rs`, `tool/visual_search.rs`, `tool/fetch_web_image.rs` — disimpan untuk pengembangan lanjutan.

### Dipensiunkan & Dihapus (Di Luar Pipeline 9 Tahap)
1. **Kelompok #1 — Linter Motion Graphics HTML5/Keynote/Collage/Story (sudah dihapus):** `collage_lint.rs`, `generic_kit_lint.rs`, `keynote_lint.rs`, `story_camera_lint.rs`, `story_checks.rs`, `story_dialect.rs`, `story_lint.rs`, `story_characterization_tests.rs`. *(Catatan: crate Rust `core/aetheria-motion` adalah skema `UniversalMotionDoc` untuk Tahap 5/8 sehingga dipertahankan; shell UI `HtmlFilmStage`/`html_renderer` dibekukan sementara hingga Video Sequence Editor 3D Tahap 8 menggantikannya.)*
2. **Kelompok #2 — Video Reference Clone Python (`ref_extractor`, sudah dihapus):** `core/ref_extractor/`, `tool/ref_extractor.rs`, `tool/ref_probe.rs`, `tool/ref_filmstrip.rs`, `studio/reference_compare.rs`, `studio/video_reference.rs`, `aetheria-render/src/marker_solver.rs`.
3. **Kelompok #3 — Pipeline 2D / 2.5D Sprite & Spine (sudah dihapus):** `sprite_actor.rs`, `sprite_clip.rs`, `spine_importer.rs`, `warp25d.rs`, `raster_vectorize*.rs`, `sheet_split.rs`, `turnaround_bake.rs`. *(Catatan: `skin25d.rs` tetap dipertahankan karena menyimpan tipe 3D DQS `BoneInfluence`/`DualQuat` yang dipakai rigging 3D.)*
4. **Kelompok #4 — Generator Geometri 3D Paralel di `aetheria-engine` (sudah dihapus):** `artist_3d.rs`, `artist_3d_knowledge.rs`, `character_sculpt.rs`, `construction_ir.rs`, `image_contour.rs`, `image_to_3d_workflow.rs`, `visual_understanding.rs`, `tool/image_to_3d.rs`, `tool/mesh_process.rs`. *(Catatan: generator preset internal lama di `aetheria-render` dibekukan sementara sampai semua scene memakai aset `forma-core` penuh.)*

---

## 5. Urutan Pengerjaan

1. **Tahap 0 — Pembersihan Repo:** Menghapus kelompok #1–#4 secara bertahap (per batch teruji) agar repo ramping dan fokus 100% pada 9 tahap inti.
2. **Fase 1 — Penguatan Kernel `core/forma-core`:** Mengembangkan 7 pilar internal (organic modeling, advanced surface construction, Boolean presisi tinggi, declarative sculpting, deformation, procedural geometry, topology management).
3. **Fase 2 — Integrasi Rigging, Animasi & Render GPU (`core/aetheria-render`).**
4. **Fase 3 — Studio Film Editor, Compositing, Audio & Export MP4 (`apps/` + `core/aetheria-engine`).**
