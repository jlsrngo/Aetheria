# Final Project — Dokumen Implementasi per Fase

Folder ini memecah target penuh di [`docs/architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md`](AETHERIA-FINAL-PROJECT-VISION.md) menjadi dokumen implementasi per fase agar bisa dieksekusi agen secara bertahap, terukur, dan aman tanpa merusak sistem produksi yang sudah berjalan.

- **Laporan Audit & Implementasi Fase 0–7:** [`FINAL-PROJECT-AUDIT-GAP.md`](FINAL-PROJECT-AUDIT-GAP.md) & [`FINAL-PROJECT-IMPLEMENTATION-REPORT.md`](FINAL-PROJECT-IMPLEMENTATION-REPORT.md).

Dokumen ini **bukan pengganti dokumen visi**. [`docs/architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md`](AETHERIA-FINAL-PROJECT-VISION.md) tetap menjadi spesifikasi utama; folder ini menjelaskan **urutan teknis, kontrak data, integrasi modul eksisting, deliverable, serta acceptance criteria** di arsitektur Aetheria saat ini.

---

## 1. Hubungan dengan `chickxel-extension` (Pilar 9–16)

Aetheria sudah memiliki rencana fondasi AI tooling & workspace orchestration di [`docs/architecture/chickxel-extension/README.md`](../chickxel-extension/README.md) (Pilar 9–16). Agar **tidak menduplikasi pekerjaan**, fase `final-project` menumpang di atas pilar tersebut dan berfokus pada **pipeline produksi film audiovisual utuh**:

| Kemampuan Fondasi (`chickxel-extension`) | Dipakai oleh `final-project` untuk |
|---|---|
| Pilar 9 — Project Context Engine (`chickxel-extension/FASE-1`) | Menyuplai konteks proyek film utuh ke AI Chat tanpa merakit ulang snapshot mentah |
| Pilar 10 & 12 — Skills & Tool Capability (`chickxel-extension/FASE-2`) | Menstandarkan skill produksi film & validasi kontrak tool film/audio/timeline |
| Pilar 11 — Agent Planner & Orchestrator (`chickxel-extension/FASE-3`) | Menjalankan task plan/DAG lintas pre-produksi, aset, scene, audio, dan render |
| Pilar 13 — Evaluasi Visual & Koreksi (`chickxel-extension/FASE-4`) | Menjalankan loop inspect → evaluate → correct pada level shot & compositing |
| Pilar 14 — Transaksi AI & Riwayat (`chickxel-extension/FASE-5`) | Menjamin undo/redo, checkpoint proyek film, dan rollback aman per edit |
| Pilar 15 — Pengetahuan Visual (`chickxel-extension/FASE-6`) | Mengunci konsistensi karakter, prop, lokasi, dan gaya visual lintas-scene |
| Pilar 16 — Benchmark AI End-to-End (`chickxel-extension/FASE-7`) | Menyediakan harness benchmark terukur untuk skenario film mini end-to-end |

---

## 2. Cara Memakai Dokumen Ini

1. **Mulai dari Fase 0.** Sesuai `§9` Vision, dilarang menulis fitur baru sebelum audit sumber (`audio engine`, `dual model pool`, `schema proyek/timeline`, `partial render`) tercatat faktual.
2. **Jangan membangun ulang subsistem yang sudah bekerja.** Gunakan kembali `core/voicebox/`, `core/aetheria-motion/`, `core/aetheria-rig/`, `tool/profiles.rs`, `tool/film_audio.rs`, dan AI Chat yang ada.
3. **Satu fase = batch terfokus (`AGENTS.md §2`).** Pecah implementasi per sub-topik yang bisa diuji per crate/spec, bukan refactor raksasa sekaligus.
4. **Selesaikan Checklist & Acceptance Criteria** dengan tes nyata (Rust + Vitest + Playwright/FFmpeg) sebelum menandai fase selesai.
5. **Lisensi tetap `GPL-3.0-or-later`.**

---

## 3. Urutan dan Ketergantungan Fase

```text
FASE 0  Audit Pipeline Produksi Film & Audio Engine (§9 Vision)
   │
   └──► FASE 1  Kontrak Data Proyek Film Terpisah & Terversi (§5, §8)
           │
           ├──► FASE 2  Pre-Produksi & Orkestrasi AI Chat + 2 Pool Model (§3A, §4)
           │
           ├──► FASE 3  Aset, Konstruksi Scene & Kontinuitas Lintas-Shot (§3B, §3C, §6)
           │       │
           │       └──► FASE 4  Produksi Animasi & Integrasi Penuh Audio Engine (§3D, §3E)
           │               │
           │               └──► FASE 5  Timeline Film Multi-Track & Editing Non-Destruktif (§3F, §8)
           │                       │
           │                       └──► FASE 6  Compositing, Partial Render Cache & Ekspor Final (§3G, §3H)
           │                               │
           │                               └──► FASE 7  QC Film Otomatis Multi-Level & Uji Film End-to-End (§7, §10)
```

Aturan praktis paralelisme:

- **Fase 0** wajib selesai pertama (dokumen audit + temuan duplikat/legacy).
- **Fase 1** mengunci schema terpisah (`Project`, `Story/Screenplay`, `Scene`, `Shot`, `Asset/Character`, `Camera`, `AudioArrangement`, `FilmTimeline`, `RenderConfig`).
- **Fase 2** & **Fase 3** dapat mulai segera setelah schema Fase 1 dikunci (atau sekuensial jika tim tunggal).
- **Fase 4** menyambungkan `Universal Motion JSON`, `aetheria-rig`, HTML5/JS Motion Engine, dan `core/voicebox/` ke kontrak `Shot` & `AudioArrangement`.
- **Fase 5** membangun timeline film multi-scene/multi-track & edit non-destruktif di Studio UI tanpa memutus workflow `HtmlMotionFilm` yang ada.
- **Fase 6** menambahkan compositing, final audio mix, dan shot-level partial render cache agar revisi 1 shot tidak me-render ulang seluruh film.
- **Fase 7** menyambungkan QC deterministik + critic AI (`PLAN → EXECUTE → RENDER → INSPECT → EVALUATE → CORRECT → RENDER AGAIN`) dan menguji 14 kriteria `§10`.

---

## 4. Baseline Perkiraan (Bukan Status Terkini)

Angka berikut adalah perkiraan awal saat roadmap disusun, bukan hasil audit `HEAD` saat ini dan bukan bukti implementasi. Verifikasi ulang di **Fase 0**; hapus atau perbarui angka hanya dengan audit baru yang mencantumkan commit, bukti call site, tes yang dijalankan, serta keterbatasannya:

| Fase | Area (`AETHERIA-FINAL-PROJECT-VISION.md`) | Perkiraan Status Awal | Bukti Utama yang Sudah Ada di Repo |
|---|---|---:|---|
| 0 | Audit Pipeline & Audio Engine (`§9`) | ~20% *(audit baru diperlukan)* | `core/voicebox/`, `studio/`, `provider/`, `apps/src/components/studio/` |
| 1 | Kontrak Data Proyek Film (`§5`, `§8`) | ~30% | `core/aetheria-motion/src/contract.rs`, `studio/project_registry.rs`, `studio/types.rs`, `apps/src/types/studio.ts` |
| 2 | Pre-Produksi & Orkestrasi Chat (`§3A`, `§4`) | ~35% | `tool/storyboard.rs`, `tool/storyboard_planner.rs`, `tool/profiles.rs`, `provider/cloud_manager.rs`, `session/agent_turn/` |
| 3 | Aset, Konstruksi Scene & Kontinuitas (`§3B`, `§3C`, `§6`) | ~45% | `aetheria-rig/src/part_tree.rs`, `tool/reference_management.rs`, `tool/visual_search.rs`, `tool/generate_image.rs` |
| 4 | Animasi & Integrasi Audio Engine (`§3D`, `§3E`) | ~55% | `core/voicebox/{voicebox_engine,sfx_engine,storyboard_mixer}.py`, `tool/film_audio.rs`, `tool/sfx.rs`, `tool/voicebox.rs`, `SceneAudioSync.tsx` |
| 5 | Timeline Film Multi-Track & Editing (`§3F`, `§8`) | ~30% | `apps/src/components/studio/Timeline.tsx`, `timeline/MotionEditorSuite.tsx`, `useStudioStore.ts` |
| 6 | Compositing, Partial Render & Ekspor (`§3G`, `§3H`) | ~40% | `studio/renderer.rs`, `studio/html_renderer.rs`, `studio/ffmpeg_pipeline.rs`, `studio/motion_blur.rs`, `apps/public/script/aetheria-post.js` |
| 7 | QC Otomatis & Uji End-to-End (`§7`, `§10`) | ~35% | `studio/motion_linter.rs`, `studio/fidelity_guard.rs`, `studio/reference_compare.rs`, `tool/preview_film.rs`, `benchmarks/universal-motion-suite/` |

---

## 5. Konvensi Setiap Dokumen Fase

Setiap dokumen `FASE-*.md` memuat bagian seragam:
1. Tujuan dan definisi selesai.
2. Ruang lingkup (*In scope* / *Out of scope*).
3. Peta file Aetheria yang sudah ada & yang disentuh.
4. Integrasi dengan kontrak/subsistem Aetheria & `chickxel-extension`.
5. Desain kontrak data & arsitektur yang diusulkan.
6. Deliverable.
7. Acceptance criteria.
8. Failure cases.
9. Rencana pengujian (Rust unit/integration + Vitest + E2E/FFmpeg).
10. Checklist eksekusi.
11. Risiko dan catatan integrasi.

---

## 6. Aturan Kerja Batch Dokumentasi & Implementasi

- **Batch pembuatan folder ini hanya berisi dokumentasi.** Tidak mengubah logika runtime/engine.
- **Jangan membangun paralel di worktree kotor yang sama.** Ikuti [`docs/agents/MULTI-AGENT-COLLABORATION.md`](../../agents/MULTI-AGENT-COLLABORATION.md) bila membagi fase ke beberapa agen.
- **Isolasi workspace wajib (`AGENTS.md §1.4`).** Semua berkas proyek film pengguna (`story.json`, `timeline.json`, audio, cache render per shot) wajib berada di `<workspace>/projects/<slug>/` dan selalu melewati `contains_path` & `resolve_isolated_path`.
- **Definisi Selesai Tingkat Fase:** deliverable lengkap, acceptance criteria + failure case teruji nyata (bukan mock pada lapisan yang diubah), dan gate terkait lulus (`cargo check --workspace --tests`, test crate terkait, `vitest`/`typecheck`, dan `npm run test:changed` / E2E relevan).

---

## 7. Indeks Fase

| Fase | Dokumen | Bagian Visi | Deliverable Utama |
|---|---|---|---|
| 0 | [FASE-0-AUDIT-PIPELINE-DAN-GAP.md](FASE-0-AUDIT-PIPELINE-DAN-GAP.md) | `§9` | Laporan `docs/architecture/final-project/FINAL-PROJECT-AUDIT-GAP.md` — belum dibuat; deliverable Fase 0 wajib mencantumkan baseline commit (audio, chat pools, kontrak, render) |
| 1 | [FASE-1-KONTRAK-DATA-PROYEK-FILM.md](FASE-1-KONTRAK-DATA-PROYEK-FILM.md) | `§5`, `§8` | Schema terpisah `project/story/scene/shot/asset/audio/timeline/render` + migrasi kompatibel |
| 2 | [FASE-2-PRA-PRODUKSI-DAN-ORKESTRASI-CHAT.md](FASE-2-PRA-PRODUKSI-DAN-ORKESTRASI-CHAT.md) | `§3A`, `§4` | Alur Chat → Project Context → Pre-Production Planner + pemisahan 2 pool model |
| 3 | [FASE-3-ASET-KONSTRUKSI-SCENE-DAN-KONTINUITAS.md](FASE-3-ASET-KONSTRUKSI-SCENE-DAN-KONTINUITAS.md) | `§3B`, `§3C`, `§6` | Character/Asset Bible, konstruksi scene/shot editable, penjaga kontinuitas lintas-shot |
| 4 | [FASE-4-ANIMASI-DAN-PRODUKSI-AUDIO.md](FASE-4-ANIMASI-DAN-PRODUKSI-AUDIO.md) | `§3D`, `§3E` | Sinkronisasi `Universal Motion` + `Rig` + HTML5 + audio multi-track & lip-sync dari `core/voicebox` |
| 5 | [FASE-5-TIMELINE-FILM-DAN-EDITING-NON-DESTRUKTIF.md](FASE-5-TIMELINE-FILM-DAN-EDITING-NON-DESTRUKTIF.md) | `§3F`, `§8` | Multi-scene/shot/audio-track Studio Timeline + undo/redo/checkpoint non-destruktif |
| 6 | [FASE-6-COMPOSITING-PARTIAL-RENDER-DAN-EKSPOR.md](FASE-6-COMPOSITING-PARTIAL-RENDER-DAN-EKSPOR.md) | `§3G`, `§3H` | Compositing, color/lighting post-pass, final mix, shot-level partial render cache & MP4 export |
| 7 | [FASE-7-QC-FILM-OTOMATIS-DAN-E2E.md](FASE-7-QC-FILM-OTOMATIS-DAN-E2E.md) | `§7`, `§10` | QC otomatis multi-level + loop koreksi terarah + uji end-to-end film mini lengkap |
