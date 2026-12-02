# FASE 5 — Timeline Film Multi-Track & Editing Non-Destruktif

> **Rujukan Visi:** [`docs/architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md` §3F (Film Editing & Timeline) & §8 (Editable & Non-Destructive Workflow)](AETHERIA-FINAL-PROJECT-VISION.md#f-film-editing-and-timeline)
> **Ketergantungan:** Fase 1 (`FilmTimelineSchema`), Fase 4 (animasi & track audio per shot); memanfaatkan `chickxel-extension/FASE-5` (Transaksi AI & Riwayat/Checkpoint).
> **Status awal:** ~30% — Studio saat ini memiliki [`Timeline.tsx`](../../../apps/src/components/studio/Timeline.tsx), [`MotionEditorSuite.tsx`](../../../apps/src/components/studio/timeline/MotionEditorSuite.tsx) (F-Curve/NLA/Drivers), dan [`useStudioStore.ts`](../../../apps/src/hooks/useStudioStore.ts), tetapi masih berorientasi pada **1 komposisi tunggal (`activeComposition`)**, belum menjadi **Multi-Scene, Multi-Shot, Multi-Track Film Timeline** dengan trimming shot, transisi, version history, serta checkpoint/rollback menyeluruh.

---

## 1. Tujuan & Definisi Selesai

Menaikkan level Studio Timeline dari editor 1 komposisi animasi menjadi **editor film multi-scene & multi-track non-destruktif**:
1. Menyusun banyak **Scene**, dan banyak **Shot per Scene** (urutan, trimming durasi in/out, pemotongan/penambahan shot, transisi visual/audio).
2. Menyajikan track terpisah untuk **Video/Visual layers** dan **Audio tracks** (**Dialogue**, **Music**, **Sound Effects**, **Ambient**).
3. Setiap perubahan oleh user maupun AI Chat bersifat **non-destruktif**, bisa di-**Undo/Redo**, **Checkpoint**, dan **Rollback** (tidak merusak proyek atau meratakan data mentah terlalu dini).

**Definisi selesai:** User maupun AI tool dapat mengurutkan ulang shot, memangkas durasi shot, menggeser klip dialog/musik/SFX di track audio terpisah, mengubah FPS/resolusi, melihat preview lintas-shot secara kontinu di `StudioPreview`, serta melakukan undo/redo dan restore checkpoint tanpa kehilangan data proyek.

---

## 2. Ruang Lingkup

### In scope
- **Model State & Store Timeline Film (`apps/src/hooks/` & `core/aetheria-engine/src/studio/`):**
  - Sinkronisasi dua arah antara `FilmTimelineSchema` di backend (`/api/studio/film-project/timeline`) dan store frontend (mempertahankan mekanisme anti-clobber dirty edits `useStudioStore.ts` + migrasi aman untuk `HtmlMotionFilm` tunggal).
  - Operasi timeline deterministik (dipakai UI sekaligus tool agent): reorder scene/shot, trim `inFrame`/`outFrame`, split/insert shot, move/trim klip audio di track `dialogue`/`music`/`sfx`/`ambient`, set transisi antar-shot (`cut`, `crossfade`, `dip-to-black`, dll.), serta keyframe editing (`MotionEditorSuite`).
- **UI Multi-Track Studio Timeline (`apps/src/components/studio/`):**
  - Upgrade [`Timeline.tsx`](../../../apps/src/components/studio/Timeline.tsx), [`TimelineTrackSidebar.tsx`](../../../apps/src/components/studio/timeline/TimelineTrackSidebar.tsx), dan [`TimelineClipLanes.tsx`](../../../apps/src/components/studio/timeline/TimelineClipLanes.tsx) untuk menampilkan grup Scene → Shot clips + 4 jenis track audio dengan indikator mute/solo/volume, tanpa melanggar token desain CSS [`UI-AND-SKILLS.md`](../../agents/UI-AND-SKILLS.md).
  - Cross-shot continuous playback & scrubbing di [`StudioPreview.tsx`](../../../apps/src/components/studio/StudioPreview.tsx).
- **Non-Destructive Versioning & Rollback (`§8`):**
  - Snapshot/checkpoint proyek film (menggabungkan [`tool/snapshot.rs`](../../../core/aetheria-engine/src/tool/snapshot.rs) & desain `chickxel-extension/FASE-5`), undo/redo terstruktur untuk operasi timeline/scene/audio, serta dukungan *partial regeneration* per shot.

### Out of scope
- Final video rendering & partial render disk cache (Fase 6).
- Automated multi-level film critic (Fase 7).

---

## 3. Peta File Aetheria yang Disentuh

| Layer | File Kunci | Perubahan Terarah |
|---|---|---|
| Backend Timeline Ops | `core/aetheria-engine/src/studio/film_project/` + modul baru `timeline_ops.rs` | Operasi mutasi timeline tervalidasi (trim, reorder, split, overlap audio guard, versioning) |
| Backend Snapshot/History | `core/aetheria-engine/src/tool/snapshot.rs`, integrasi `chickxel-extension/FASE-5` | Checkpoint atomik pada `project.json`, `scenes/*`, `audio/arrangement.json`, `timeline.json` |
| Tool Agent Timeline | `core/aetheria-engine/src/tool/film_timeline.rs` (baru) + `tool/{catalog,profiles}.rs` | Tool AI untuk edit timeline film tanpa menulis JSON mentah manual |
| Frontend Store | `apps/src/hooks/{useStudioStore,studioStoreSync,studioStoreStorage}.ts` + `useFilmTimelineStore.ts` | State multi-scene/multi-shot/multi-track audio, dirty tracking, undo/redo sinkron backend |
| Frontend UI | `apps/src/components/studio/{Timeline.tsx,StudioPreview.tsx}` & `timeline/{TimelineTrackSidebar,TimelineClipLanes,TimelineHeaderToolbar}.tsx` | Render lane multi-shot & track audio (Dialogue/Music/SFX/Ambient), kontrol trim/drag/transition, tombol Checkpoint/Undo/Redo |

---

## 4. Deliverable & Acceptance Criteria

### Deliverable
1. Engine operasi timeline deterministik + validator tidak ada gap/overlap ilegal tak disengaja di video main track.
2. UI Multi-Track Film Timeline di Studio yang mempertahankan seluruh test E2E Studio existing (`studio-toolbar-layout`, `gelombang1-security-studio`, `no-green-ui-style`).
3. Mekanisme Checkpoint, Undo/Redo, & Rollback non-destruktif untuk edit user dan mutasi AI.

### Acceptance Criteria
1. Timeline menampilkan minimal 2 Scene × 2 Shot + track Dialogue, Music, SFX, dan Ambient secara jelas dan tetap menjaga layout/responsivitas toolbar (`studio-toolbar-layout.spec.ts` tetap lulus).
2. Menggeser urutan shot, memangkas durasi (`trim`), atau menggeser klip musik/SFX memperbarui `timeline.json` & `audio/arrangement.json` tanpa merusak animasi internal shot lain.
3. Undo mengembalikan posisi/durasi/transisi tepat ke state sebelum edit, dan Rollback ke Checkpoint mengembalikan proyek utuh bahkan setelah AI mengedit banyak file.
4. Perubahan FPS atau aspect ratio di UI tetap persist across `focus` dan `reload` sesuai jaminan P0-06/P0-07.

---

## 5. Failure Cases & Pengujian

### Failure Cases
1. Memangkas durasi shot menjadi lebih pendek dari durasi dialog VO-nya -> UI/validator memberi peringatan audio-clipping & opsi auto-trim atau geser transisi, bukan memotong suara diam-diam tanpa status.
2. Edit user di UI bersamaan dengan `focus` sync dari backend -> `dirty` flag mencegah penimpaan balik.
3. Gagal menulis checkpoint di tengah transaksi -> state di disk tidak terkorupsi setengah jalan.

### Rencana Pengujian
- Unit test Rust (`timeline_ops::tests`) untuk reorder, split, trim, boundary checks, dan rollback.
- Vitest untuk store & timeline lane geometry/trim math.
- Playwright E2E baru (`e2e/film-timeline-editing.spec.ts`) menguji susun multi-shot, trim, undo/redo, persistence across reload, plus regression test `e2e/gelombang1-security-studio.spec.ts` & `e2e/studio-toolbar-layout.spec.ts`.

---

## 6. Checklist Eksekusi

- [ ] Implementasi `timeline_ops.rs` & endpoint `/api/studio/film-project/timeline/*`.
- [ ] Tambah tool agent `film_timeline` ke `catalog.rs` & `profiles.rs`.
- [ ] Sambungkan multi-scene/multi-shot playback & scrubbing ke `StudioPreview.tsx` dan `SceneAudioSync.tsx`.
- [ ] Upgrade komponen `Timeline/` untuk lane multi-shot + 4 track audio + transition markers (patuh token CSS `UI-AND-SKILLS.md`).
- [ ] Sambungkan Checkpoint/Undo/Redo non-destruktif ke UI & AI transactions.
- [ ] Verifikasi dengan `cargo test`, `vitest`, `typecheck`, dan Playwright E2E.
