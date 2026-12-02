# FASE 6 — Compositing, Partial Render Cache & Ekspor Final

> **Rujukan Visi:** [`docs/architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md` §3G (Compositing & Post-Production) & §3H (Rendering & Export)](AETHERIA-FINAL-PROJECT-VISION.md#g-compositing-and-post-production)
> **Ketergantungan:** Fase 4 (motion & 4-track audio), Fase 5 (timeline film & checkpoint non-destruktif).
> **Status awal:** ~40% — sudah tersedia [`renderer.rs`](../../../core/aetheria-engine/src/studio/renderer.rs), [`html_renderer.rs`](../../../core/aetheria-engine/src/studio/html_renderer.rs), [`ffmpeg_pipeline.rs`](../../../core/aetheria-engine/src/studio/ffmpeg_pipeline.rs), [`motion_blur.rs`](../../../core/aetheria-engine/src/studio/motion_blur.rs), [`subtitles.rs`](../../../core/aetheria-engine/src/studio/subtitles.rs), efek `aetheria-motion/src/effects.rs`, dan `aetheria-post.js`, namun rendering masih merender penuh `film.json` sekaligus tanpa **Shot-Level Partial Render Cache**, compositing lintas-layer film, color grading/lighting pass konsisten, maupun ekspor final berdasar `FilmTimelineSchema`.

---

## 1. Tujuan & Definisi Selesai

Menjadikan tahap compositing, post-production, dan ekspor final Aetheria **cepat diulang, dapat dirakit per shot, dan menghasilkan file audiovisual final yang utuh**:
1. **Compositing & Post-Production (`§3G`):** merakit layer visual (karakter rig, latar, efek komposabel, blur/depth, masks/clipping, motion blur, color correction/grading, subtitle, opening/end credits), transisi sinematik antar-shot/scene, serta final audio mixing tanpa membuang data edit sumber (`§3G`).
2. **Partial Render Cache & Export Pipeline (`§3H`):** setiap shot di-cache menggunakan *deterministic content hash* (input JSON shot, asset refs, camera, resolusi, fps, post-config). Saat 1 shot diubah, hanya shot itu (plus transisi berbatasan & final FFmpeg assembly) yang dirender ulang.

**Definisi selesai:** Mengubah Shot 2 pada film 3-scene lalu menekan *Export Final Film* hanya merender ulang Shot 2, memanfaatkan cache Shot lainnya, menggabungkan transisi, subtitle/credits, serta final 4-track audio mix menjadi MP4/WebM/ProRes valid dengan progres akurat di UI `RenderQueuePanel.tsx`.

---

## 2. Ruang Lingkup

### In scope
- **Shot-Level Partial Render Cache (`§3H`):**
  - Fungsi hasher deterministik di `core/aetheria-engine/src/studio/render_cache.rs` (menghitung hash konten `ShotSchema`, file aset yang dirujuk, `UniversalMotionDoc`/script, `RenderConfig` fps/resolusi/codec).
  - Penyimpanan artefak cache shot terisolasi di `<workspace>/projects/<slug>/.aetheria/render-cache/<shot_id>_<hash>.mp4` (atau lossless intermediate frame sequence/clip).
  - Kebijakan invalidasi & pembersihan cache lama agar disk tidak membengkak.
- **Compositing & Post-Production (`§3G`):**
  - Pipeline compositing lintas-sumber: overlay HTML/SVG/Text layer + hasil render 3D Rig + efek pasca-proses (color grading LUT/BCG, vignette/depth blur, motion blur, mask/clip, burned-in atau sidecar subtitle `subtitles.rs`, serta end-credits generator dari `StoryScreenplay` & `AssetBible`).
  - Final audio master mix (`ffmpeg_pipeline.rs` + `storyboard_mixer.py` 4 track: dialogue, music, ambient, SFX, plus loudnorm -14 LUFS / peak ceiling -1.0 dBTP opsional).
- **Render Queue, Presets & Recovery (`§3H`):**
  - Memperluas [`renderer.rs`](../../../core/aetheria-engine/src/studio/renderer.rs) + [`types.rs`](../../../core/aetheria-engine/src/studio/types.rs) untuk mode render: `Preview` (resolusi cepat), `Shot` (1 shot saja), `Scene` (1 scene), dan `FullFilm` (rakit semua shot + transisi + master audio).
  - Error recovery: jika render gagal di Shot 3 dari 5, Shot 1–2 tetap tersimpan di cache sehingga *retry* melanjutkan dari Shot 3.

### Out of scope
- Cloud farm / distributed remote rendering (tetap Windows-first lokal tanpa biaya cloud per `REPO-MAP-AND-BENCHMARKS.md`).

---

## 3. Peta File Aetheria yang Disentuh

| Modul | File Eksisting / Baru | Peran |
|---|---|---|
| Partial Render Cache | `core/aetheria-engine/src/studio/render_cache.rs` (baru) | Content-addressed cache key per shot + hit/miss check + eviction |
| Film Compositor & Assembler | `core/aetheria-engine/src/studio/film_assembler.rs` (baru), `ffmpeg_pipeline.rs`, `motion_blur.rs`, `subtitles.rs` | Transisi FFmpeg xfade/audio crossfade, color grading filtergraph, subtitle/credits burn-in, final audio master mix |
| Render Worker & Queue | `core/aetheria-engine/src/studio/{renderer,html_renderer,types}.rs`, `tool/{render,render_command}.rs` | Mode render `Preview`/`Shot`/`Scene`/`FullFilm`, pelaporan progres per shot ke SSE/API `/api/render-progress`, retry |
| Rig & Post Effects | `core/aetheria-motion/src/effects.rs`, `apps/public/script/aetheria-post.js`, `core/aetheria-rig/` | Konsistensi color/lighting grading & post-effects antara preview dan ekspor |
| UI Render Queue | `apps/src/components/studio/panels/RenderQueuePanel.tsx`, `apps/src/lib/studioRenderJob.ts` | Pilihan preset ekspor (`Preview`, `Full Film`, `Selected Shot`), tampilan status *cache hit vs render* |

---

## 4. Deliverable & Acceptance Criteria

### Deliverable
1. `render_cache.rs` & `film_assembler.rs` untuk partial render per shot dan perakitan film final dengan transisi + post-processing + audio master mix.
2. Render worker mendukung `Shot`, `Scene`, `Preview`, dan `FullFilm` dengan progres granular dan error recovery.
3. UI `RenderQueuePanel.tsx` & preset ekspor (`render.json`).

### Acceptance Criteria
1. **Partial Render Terukur:** Pada film 3-shot yang sudah pernah dirender penuh, mengubah 1 parameter di Shot 2 lalu mengekspor ulang menghasilkan `cache_hits >= 2` dan `rendered_shots == 1` dalam log/telemetry job, secara signifikan lebih cepat daripada full render.
2. **Sinkronisasi Audio-Video Final:** Output MP4/WebM hasil `FullFilm` memiliki stream video & audio stereo sinkron (durasi total video vs audio dalam toleransi ≤ 1 frame), transisi terpasang tanpa glitch hitam, dan tanpa clipping audio (`> 0 dBFS`).
3. **Recovery:** Simulasi error pada rendering Shot ke-2 menyimpan Shot ke-1 di cache; percobaan ulang berhasil merakit film utuh tanpa mengulang Shot ke-1.
4. **Editable Data Preserved:** Ekspor tidak pernah memodifikasi atau mem-flatten `scenes/*`, `shots/*`, maupun `timeline.json`.

---

## 5. Failure Cases & Pengujian

### Failure Cases
1. Asset gambar/audio yang dirujuk sebuah shot berubah di disk tanpa perubahan pada JSON shot -> hasher *wajib* menyertakan mtime/size/SHA asset agar cache tidak menyajikan hasil basi (*stale cache*).
2. Transisi `crossfade` durasinya melebihi setengah durasi salah satu shot tetangga -> validator `film_assembler` menjepit durasi transisi dengan peringatan terstruktur alih-alih gagal FFmpeg opaque error.
3. Path output atau file cache mencoba keluar folder proyek -> diblokir oleh `contains_path`.

### Rencana Pengujian
- Unit test Rust (`render_cache::tests`, `film_assembler::tests`) memverifikasi cache hit/miss, asset-change invalidation, dan FFmpeg filtergraph builder.
- Integrasi end-to-end dengan FFmpeg nyata + `ffprobe`: merakit minimal 2 scene (3 shot) dengan dialog + musik + transisi, verifikasi stream audio/video & `cache hit` saat edit 1 shot saja.
- Vitest/Playwright pada `studioRenderJob.ts` & `RenderQueuePanel.tsx`.

---

## 6. Checklist Eksekusi

- [ ] Implementasi `render_cache.rs` dengan hashing isi shot + aset eksternal terisolasi.
- [ ] Implementasi `film_assembler.rs` & perluas `ffmpeg_pipeline.rs` (xfade, color/grading, subtitle/credits, 4-track audio mix).
- [ ] Perbarui `studio/renderer.rs` untuk job `Preview` / `Shot` / `Scene` / `FullFilm` + retry/resume.
- [ ] Perbarui UI `RenderQueuePanel.tsx` & `studioRenderJob.ts` untuk memilih scope/preset render dan menampilkan status cache.
- [ ] Verifikasi dengan `cargo test -p aetheria-engine`, uji FFmpeg/ffprobe nyata, `vitest`, dan `typecheck`.
