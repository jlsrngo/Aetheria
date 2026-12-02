# FASE 7 — QC Film Otomatis Multi-Level & Uji End-to-End (§7, §10)

> **Rujukan Visi:** [`docs/architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md` §7 (Automatic Quality Control) & §10 (Final Definition of Done)](AETHERIA-FINAL-PROJECT-VISION.md#7-automatic-quality-control)
> **Ketergantungan:** Fase 0–6 selesai; terhubung langsung dengan `chickxel-extension/FASE-4` (Evaluasi Visual & Loop Koreksi) & `chickxel-extension/FASE-7` (Benchmark AI End-to-End).
> **Status awal:** ~35% — sudah ada `motion_linter.rs`, `fidelity_guard.rs`, `reference_compare.rs`, `story_checks.rs`, `tool/preview_film.rs`, QA kinematic di `aetheria-rig`, serta `benchmarks/universal-motion-suite/`, namun evaluasi lintas-level (animasi + visual + audio/lip-sync + koherensi narasi film) belum terpadu ke satu loop perbaikan terarah.

---

## 1. Tujuan & Definisi Selesai

Menyelesaikan loop kualitas otomatis `§7`:
`PLAN → EXECUTE → RENDER → INSPECT → EVALUATE → CORRECT → RENDER AGAIN`
sehingga Aetheria tidak menganggap "kode sukses tanpa crash" sama dengan "film sudah bagus", serta membuktikan seluruh **14 kriteria `§10 Final Definition of Done`** dalam satu suite uji film mini end-to-end yang reproducible.

**Definisi selesai:** Sistem QC menghasilkan laporan terstruktur di 4 level (*Animation, Visual, Audio, Film Coherence*), AI Chat mampu melakukan koreksi **spesifik pada shot/track yang bermasalah** (didukung partial render Fase 6), dan skenario uji film mini dari ide → screenplay → aset → scene → shot → animasi → audio/lip-sync → timeline → compositing → evaluasi/koreksi → render final MP4 lulus tanpa intervensi software eksternal (`§10`).

---

## 2. Ruang Lingkup

### In scope
- **4-Level Film QC Evaluator (`§7`):**
  1. **Animation Evaluation:** gerak, pose, timing, relasi spasial, interaksi karakter-objek (memakai ulang QA di `aetheria-rig` + `motion_linter.rs` + `film_continuity.rs`).
  2. **Visual Evaluation:** framing/komposisi, pencahayaan, konsistensi karakter/kostum antar-shot, error render/blank frame (menggunakan `preview_capture.rs`, `reference_compare.rs`, dan evaluasi visual terstruktur `chickxel-extension/FASE-4`).
  3. **Audio Evaluation (`§7` wajib):** cek sinkronisasi durasi audio-vs-shot, dialog overlap/truncation, **korelasi lip-sync** (`levels.json` RMS aktif vs gerak mulut rig/avatar), kelanjutan ambient/musik antar-scene, serta deteksi teknis FFmpeg/PCM (*clipping* > -0.1 dBFS, *dead silence* tak wajar, LUFS drift).
  4. **Film-Level Evaluation:** urutan scene, kontinuitas cerita, pacing antar-shot, transisi, koherensi audio-visual, dan verifikasi integritas file hasil akhir (`ffprobe` stream check).
- **Targeted Automatic Correction (`§7`):**
  - Laporan QC mengembalikan ID target spesifik (`sceneId`, `shotId`, atau `audioClipId` + `defectCode` + `suggestedFix`), sehingga agent hanya memperbaiki bagian yang bermasalah lalu memicu partial render (Fase 6), bukan meregenerasi seluruh film.
- **Suite Uji & Benchmark Final Vision (`§10` 1–14):**
  - Skenario end-to-end reproducible (1 film mini naratif 2+ scene, 2 karakter konsisten, dialog + lip-sync + musik + SFX, edit timeline + revisi spesifik lewat AI Chat, hingga ekspor MP4 final).

### Out of scope
- Menulis ulang modul dasar Fase 1–6; fase ini mengintegrasikan, mengevaluasi, dan menutup celah akhir pipeline.

---

## 3. Peta File Aetheria yang Disentuh

| Level QC / Area | File Eksisting / Baru | Peran |
|---|---|---|
| Animation & Continuity QC | `core/aetheria-rig/src/{qa,qa_channels,silhouette_qa}.rs`, `studio/{motion_linter,film_continuity}.rs` | Pemeriksaan pose/joint, foot-drift, kontrak gerak, dan kontinuitas lintas-shot |
| Visual QC | `core/aetheria-engine/src/studio/{preview_capture,reference_compare,fidelity_guard}.rs`, `tool/preview_film.rs` | Tangkap frame representatif per shot, deteksi blank/freeze, bandingkan ke `AssetBible` |
| Audio & Sync QC | `core/aetheria-engine/src/studio/audio_qc.rs` (baru), `ffmpeg_pipeline.rs` | Analisis PCM/FFmpeg (`volumedetect`/peak/silence), cek sinkronisasi VO/lip-sync & overlap |
| Film QC Coordinator | `core/aetheria-engine/src/studio/film_qc.rs` (baru), `tool/film_qc.rs` (baru) | Gabungkan skor & temuan 4 level → laporan terstruktur + daftar `targeted_fixes` untuk loop AI |
| End-to-End Validation | `e2e/` + `scripts/test-final-film-pipeline-e2e.mjs` (baru) + `benchmarks/` | Suite uji otomatis yang memvalidasi checklist 14 poin `§10` |

---

## 4. Deliverable & Acceptance Criteria

### Deliverable
1. Modul `audio_qc.rs` & `film_qc.rs` + tool `film_qc` terdaftar di `catalog.rs` & `profiles.rs`.
2. Loop evaluasi → koreksi terarah yang bekerja bersama partial render cache Fase 6.
3. Suite uji E2E & laporan benchmark verifikasi untuk seluruh 14 langkah `§10 Final Definition of Done`.

### Acceptance Criteria
1. **Deteksi Defect Nyata (Negative Tests):**
   - Audio track yang sengaja dibuat *clipping* (`>= 0 dBFS`), dialog terpotong durasi shot, atau frame render blank/statis *terdeteksi* oleh `film_qc` dengan kode defect & target `shotId`/`clipId` akurat.
2. **Targeted Correction Loop:**
   - Saat AI memperbaiki defect pada Shot 2 setelah QC, hanya Shot 2 (bukan Shot 1 & Shot 3) yang berubah revisi dan di-render ulang (`cache_hits >= 2`).
3. **14 Poin Definition of Done (`§10`):**
   - Terbukti 1 skenario lengkap dari membuka proyek, deskripsi ide di AI Chat, pengembangan story/screenplay, pembuatan karakter/aset konsisten, penyusunan scene/storyboard/shot, animasi + audio + lip-sync via audio engine, penyusunan di multi-track timeline, compositing/post-production, preview & evaluasi, permintaan revisi spesifik ke AI, hingga render MP4 final yang valid di `ffprobe`.

---

## 5. Failure Cases & Pengujian

### Failure Cases
1. Loop koreksi otomatis berputar tanpa henti (*doom loop*) saat defect tidak bisa selesai oleh prompt ulang -> dibatasi `maxCorrectionAttempts` (mis. 3 iterasi per shot) lalu eskalasi jelas ke user beserta artefak frame & temuan QC.
2. False positive pada adegan tenang (*intentional pause* / fade-to-black) -> threshold `audio_qc` & `visual_qc` menghormati metadata `shot.silenceAllowed` / transisi `dip-to-black`.
3. Kegagalan `ffprobe` / missing binary -> error diagnostik jelas sesuai `tooling error`, tidak meloloskan QC sebagai pass palsu.

### Rencana Pengujian
- Unit & integration test Rust untuk `audio_qc.rs` & `film_qc.rs` (kasus lolos + kasus injeksi clipping/overlap/blank-frame).
- Jalankan suite E2E baru (`scripts/test-final-film-pipeline-e2e.mjs`) dan seluruh gate CI (`npm run test:fast` + visual regression) dengan `0 failed`.

---

## 6. Checklist Eksekusi

- [ ] Implementasi `audio_qc.rs` (cek clipping, overlap, durasi VO-vs-shot, silence tak wajar, & korelasi lip-sync).
- [ ] Implementasi `film_qc.rs` & tool `film_qc` menggabungkan level Animation, Visual, Audio, dan Film Coherence.
- [ ] Sambungkan loop `evaluate -> targeted_fix -> partial_render -> re_evaluate` dengan batas iterasi anti-doom-loop.
- [ ] Buat suite uji E2E film mini end-to-end mencakup 14 poin `§10`.
- [ ] Jalankan seluruh gate statis, unit Rust, Vitest, Playwright, dan verifikasi MP4 output nyata via `ffprobe`.
