# FASE 1 — Kontrak Data Proyek Film Terpisah & Terversi

> **Rujukan Visi:** [`docs/architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md` §5 (Structured Production Data) & §8](AETHERIA-FINAL-PROJECT-VISION.md#5-structured-production-data)
> **Ketergantungan:** Fase 0 (hasil audit kontrak); selaras dengan `chickxel-extension/FASE-1` (Project Context Engine) & `chickxel-extension/FASE-5` (Transaksi & Checkpoint).
> **Status awal:** ~30% — sudah ada `film.json` (`FilmManifestJson`), `UniversalMotionDoc` (`aetheria.universal-motion/v1`), `RigFilmSpec`, `CompositionPreset`, dan `project_registry.rs`, namun belum ada pemisahan terversi untuk `Story/Screenplay`, `Scene`, `Shot`, `Asset/Character`, `AudioArrangement`, `FilmTimeline`, dan `RenderConfig`.

---

## 1. Tujuan & Definisi Selesai

Merancang dan mengimplementasikan paket kontrak data produksi film yang **terpisah per tanggung jawab, terversi (`schemaVersion`), dapat di-serialize deterministik ke disk dalam folder proyek terisolasi**, dan **tetap backward-compatible** dengan `film.json` / `UniversalMotionDoc` / `StudioComposition` yang sudah ada.

**Definisi selesai:**
- Seluruh kontrak data film punya definisi struct Rust (`core/aetheria-engine` / shared crate) + validator ketat + unit test serde round-trip + adapter pembaca ke proyek `film.json` existing tanpa merusak proyek lama.
- Tipe TypeScript di `apps/src/types/` cerminan 1:1 dengan DTO Rust (nol `any`).

---

## 2. Ruang Lingkup

### In scope
- Struktur direktori kanonik per proyek film di `<workspace>/projects/<slug>/`:
  - `project.json` — `FilmProjectSchema` (metadata, aspect ratio default, fps default, referensi dokumen aktif, versi schema).
  - `story/screenplay.json` — `StoryScreenplaySchema` (logline, premis, gaya visual/genre, daftar karakter, lokasi, scene outline, dialog).
  - `assets/bible.json` — `AssetBibleSchema` (registry karakter, variasi kostum/ekspresi, rig ref, environment, prop, audio motif, link referensi visual).
  - `scenes/<scene_id>/scene.json` — `SceneSchema` (urutan scene, lokasi, pencahayaan dasar, suasana audio/ambient, daftar `shotIds`).
  - `scenes/<scene_id>/shots/<shot_id>.json` — `ShotSchema` (durasi, kamera `CameraDirectionSchema`, referensi `UniversalMotionDoc` atau script/rig spec, cue dialog/SFX, status cache render).
  - `audio/arrangement.json` — `AudioArrangementSchema` (track dialog, VO, musik, SFX, ambient, klip time-range, volume keyframes, ducking rules, lip-sync link).
  - `timeline.json` — `FilmTimelineSchema` (multi-track video & audio clips, offset, in/out trim, transisi antar-shot/scene, global frame rate).
  - `render.json` — `RenderConfigSchema` (resolusi, fps, codec, preset kualitas, partial-render policy).
- Migrator/bridge read-only & non-destruktif dari proyek legacy (`film.json` + `index.html`) ke model virtual `FilmProject`.
- Enforcing `contains_path` & `resolve_isolated_path` untuk seluruh jalur I/O dokumen film.

### Out of scope
- Pembangunan UI timeline editor lengkap (dikerjakan di Fase 5).
- Eksekusi render MP4 partial (dikerjakan di Fase 6).
- Logika LLM story generation (dikerjakan di Fase 2).

---

## 3. Peta File Aetheria yang Disentuh

| Sisi | File Eksisting / Baru | Peran |
|---|---|---|
| Rust Kontrak Gerak | `core/aetheria-motion/src/contract.rs` | Tetap menjadi **satu-satunya kontrak gerak** (`UniversalMotionDoc` dirujuk oleh `ShotSchema`, bukan diduplikasi) |
| Rust Project Registry | `core/aetheria-engine/src/studio/project_registry.rs`, `studio/types.rs` | Membaca/menulis `<workspace>/projects/<slug>/` dengan path guard + mendaftarkan skema baru |
| Rust Modul Baru | `core/aetheria-engine/src/studio/film_project/` (`mod.rs`, `schema.rs`, `validator.rs`, `migration.rs`) | Definisi struct, semantic validation (ID unik, ref valid, zero-cycle, durasi > 0), migrator `film.json` |
| HTTP Endpoints | `core/aetheria-engine/src/studio/mod.rs`, `studio/compositions.rs` | Endpoint CRUD proyek/scene/shot terstruktur untuk UI & MCP |
| Frontend Types | `apps/src/types/studio.ts`, `apps/src/types/filmProject.ts` (baru) | Interface TypeScript strict selaras DTO Rust |

---

## 4. Prinsip Desain Kontrak (`§5` & `§8`)

1. **Dilarang Satu JSON Raksasa:** Setiap domain (story, asset bible, scene, shot, audio arrangement, timeline, render config) punya file & versi terpisah agar AI Chat maupun UI dapat memperbarui 1 shot atau 1 klip audio tanpa menulis ulang seluruh proyek.
2. **Pemisahan Tanggung Jawab Kontrak:**
   - **Apa yang bergerak di dalam shot:** `UniversalMotionDoc` (`aetheria.universal-motion/v1`, atau pointer ke rig/HTML scene script).
   - **Bunyi & sinkronisasi track:** `AudioArrangementSchema` (menyimpan ref WAV/asset, `words.json`, `levels.json`, `gainDb`, `fadeIn/Out`, `duckingTarget`).
   - **Susunan akhir film:** `FilmTimelineSchema` (menunjuk `shotId` + `sceneId` + klip audio dengan posisi trim `inFrame`/`outFrame`, bukan menduplikasi isi animasi).
3. **Traceable & Non-Destructive (`§8`):** Setiap dokumen menyimpan `revision: u64`, `updatedAt`, dan `sourceRevision` agar terintegrasi bersih dengan sistem checkpoint/rollback (`chickxel-extension/FASE-5`).

---

## 5. Deliverable & Acceptance Criteria

### Deliverable
1. Modul Rust `film_project` beserta migrator dari `film.json` eksisting.
2. JSON Schema / dokumen spesifikasi kontrak di kode + contoh fixture minimal 1 film 2-scene 4-shot di unit test crate.
3. Endpoint API `/api/studio/film-project/*` terproteksi auth & path isolation.
4. Tipe TypeScript `apps/src/types/filmProject.ts`.

### Acceptance Criteria
1. **Validasi Lintas Referensi:** `validator.rs` menolak `ShotSchema` yang menunjuk `characterId` tidak ada di `assets/bible.json`, `sceneId` tak terdaftar, atau `AudioClip` dengan `endSec <= startSec` atau overlapping tak sah di track dialog yang sama.
2. **Backward Compatibility:** Proyek `film.json` + `index.html` lama dapat dibaca menjadi `FilmProject` tanpa memodifikasi berkas aslinya secara destruktif.
3. **Path Security:** Upaya menulis `sceneId: "../escape"` atau path asset di luar folder proyek ditolak oleh `resolve_isolated_path`.
4. **Type & Test Clean:** `cargo test -p aetheria-engine` dan `npm run typecheck` lulus `0 failed`.

---

## 6. Failure Cases & Pengujian

### Failure Cases
1. JSON korup atau field versi tidak didukung (`schemaVersion: 99`) -> error terstruktur HTTP `400`, tidak menimpa file di disk.
2. Menulis parsial `shot_02.json` saat `timeline.json` masih merujuk `shot_02` yang terhapus -> terdeteksi validator referensial dengan pesan repair yang jelas.
3. Karakter/asset dihapus saat masih dipakai di `shot_01` -> validator mengembalikan daftar referensi aktif (cegah broken link diam-diam).

### Rencana Pengujian
- Unit test Rust (`studio::film_project::tests`) untuk validasi valid/invalid, round-trip, migrasi `film.json`, dan path-traversal negative cases.
- Integrasi HTTP endpoint (`engine_endpoints`) menguji auth + isolation.
- Vitest validasi helper TypeScript parser/normalizer bila ada di `apps/src/types/` atau `apps/src/lib/`.

---

## 7. Checklist Eksekusi

- [ ] Kunci spesifikasi field minimum tiap schema dari hasil audit Fase 0.
- [ ] Implementasi struct & serde di `core/aetheria-engine/src/studio/film_project/schema.rs`.
- [ ] Implementasi referential & domain validator di `validator.rs`.
- [ ] Implementasi bridge/migrator `film.json` -> `FilmProject` di `migration.rs`.
- [ ] Ekspos route API terisolasi + tambah tipe TS di `apps/src/types/filmProject.ts`.
- [ ] Jalankan `cargo check --workspace --tests`, `cargo test -p aetheria-engine`, dan `npm run typecheck`.
