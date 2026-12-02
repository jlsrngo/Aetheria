# FASE 0 — Audit Pipeline Produksi Film & Audio Engine

> **Rujukan Visi:** [`docs/architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md` §9 (Implementation Requirements)](AETHERIA-FINAL-PROJECT-VISION.md#9-implementation-requirements)
> **Ketergantungan:** Tidak ada (fase pembuka wajib; disarankan sinkron dengan hasil audit `chickxel-extension/FASE-0` bila sudah tersedia).
> **Catatan status:** `~20%` adalah perkiraan historis saat roadmap ditulis, bukan status `main` saat ini. Gunakan hanya setelah audit pada commit target; jangan laporkan sebagai maturity terkini.

---

## 1. Tujuan & Definisi Selesai

Menghasilkan audit faktual berbasis bukti sumber (file, baris, endpoint, dan test nyata) sebelum membangun pipeline produksi film penuh. Audit ini menjawab empat pertanyaan inti dari `§9`:

1. Kapabilitas apa saja pada **audio engine** (`core/voicebox/`, `film_audio.rs`, `sfx.rs`, `ffmpeg_pipeline.rs`, `SceneAudioSync.tsx`) yang sudah matang vs belum terhubung ke level film multi-scene/multi-track?
2. Bagaimana pembagian kerja nyata saat ini antara **tool-calling model pool** dan **direct-response model pool** di `provider/` dan `session/agent_turn/`?
3. Di mana batas kemampuan kontrak data & UI saat ini (`film.json`, `StudioComposition`, `project_registry.rs`, `UniversalMotionDoc`, `RigFilmSpec`) dibandingkan kebutuhan `Project → Story → Scene → Shot → Multi-track Timeline`?
4. Modul mana yang duplikat, usang, atau masih terputus antara AI Chat, Studio UI, Audio Engine, dan Renderer?

**Definisi selesai:** Tersedia dokumen `docs/architecture/final-project/FINAL-PROJECT-AUDIT-GAP.md` yang memetakan seluruh 8 domain `§3A–H` dan `§4–§8` ke bukti kode nyata + daftar modul *reuse / extend / retire*.

---

## 2. Ruang Lingkup

### In scope
- Audit mendalam **Audio Engine**:
  - Python engine (`core/voicebox/voicebox_engine.py`, `sfx_engine.py`, `storyboard_mixer.py`, `test_voicebox_sync_and_normalizer.py`).
  - Rust tool & pipeline (`tool/film_audio.rs`, `tool/sfx.rs`, `tool/voicebox.rs`, `studio/ffmpeg_pipeline.rs`).
  - Frontend playback & audio sync (`SceneAudioSync.tsx`, `sceneAudioUtils.ts`, `runtimeSfxPlayer.ts`).
- Audit **AI Chat & Dual Model Pool**:
  - Pool manajemen & rotasi key (`provider/cloud_manager.rs`, `provider/catalog.rs`, `provider/key_rotation.rs`, `provider/local_cli.rs`).
  - Turn orchestration & profil tool (`session/agent_turn/runner.rs`, `subagent.rs`, `tool/profiles.rs`, `tool/storyboard.rs`, `tool/storyboard_planner.rs`).
- Audit **Project, Scene, Timeline, & Render**:
  - `studio/project_registry.rs`, `studio/composition_scanner.rs`, `studio/compositions.rs`, `studio/film_inspector.rs`.
  - `studio/renderer.rs`, `studio/html_renderer.rs`, `studio/preview_capture.rs`, `studio/motion_blur.rs`.
  - `apps/src/types/studio.ts`, `apps/src/hooks/useStudioStore.ts`, `apps/src/components/studio/Timeline.tsx`, `StudioPreview.tsx`.

### Out of scope
- Menulis implementasi fitur atau mengubah kontrak schema/audio/UI pada fase ini.
- Menghapus modul legacy sebelum dicatat status callers-nya.

---

## 3. Peta File Aetheria yang Diaudit

| Area | File Kunci | Pertanyaan Verifikasi |
|---|---|---|
| Audio Synthesis & DSP | `core/voicebox/voicebox_engine.py`, `core/voicebox/sfx_engine.py`, `core/aetheria-engine/src/tool/voicebox.rs` | Format output WAV, `words.json`, `levels.json` RMS lip-sync, dukungan multi-voice/emosi tag, batasan concurrency |
| Audio Mixing & Muxing | `core/voicebox/storyboard_mixer.py`, `core/aetheria-engine/src/tool/film_audio.rs`, `studio/ffmpeg_pipeline.rs` | Berapa track terpisah yang didukung (VO, SFX, musik, ambient)? Apakah ducking, fade, dan audio offset per-shot tersedia? |
| Studio Audio Playback | `apps/src/components/studio/SceneAudioSync.tsx`, `sceneAudioUtils.ts`, `runtimeSfxPlayer.ts` | Sinkronisasi multi-track saat scrubbing/seek, drift tolerance, batas HTMLAudioElement vs Web Audio |
| Model Pools & Chat Turn | `provider/cloud_manager.rs`, `provider/config.rs`, `session/agent_turn/runner.rs`, `tool/profiles.rs` | Bagaimana routing otomatis antara pool tool-calling vs pool direct-response untuk dialog/ideation vs authoring JSON/tool? |
| Pre-Produksi & Planner | `tool/storyboard.rs`, `tool/storyboard_planner.rs`, `tool/film_scaffold.rs`, `tool/film_state.rs` | Apakah sudah mendukung pemisahan Story → Screenplay → Scene → Shot, atau masih 1 `film.json` flat? |
| Kontrak & Timeline UI | `apps/src/types/studio.ts`, `useStudioStore.ts`, `Timeline.tsx`, `StudioPreview.tsx` | Bisakah UI menyusun banyak scene + banyak track video/audio + transisi + trim per shot? |
| Render & Cache | `studio/renderer.rs`, `studio/html_renderer.rs`, `studio/film_static_server.rs`, `aetheria-rig` | Apakah cache render shot-level ada, atau selalu full re-render `0..total_frames`? |

---

## 4. Perintah Audit Minimum

```powershell
git rev-parse HEAD
cargo check --workspace --tests
python core/voicebox/test_voicebox_sync_and_normalizer.py
```

Audit fokus audio & studio pipeline:

```powershell
Select-String -Path "core/aetheria-engine/src/studio/*.rs" -Pattern "ffmpeg|audio|amix|adelay|loudnorm|render_id"
Select-String -Path "core/aetheria-engine/src/tool/*.rs" -Pattern "film_audio|storyboard|film_scaffold|voicebox|sfx"
Select-String -Path "core/aetheria-engine/src/provider/*.rs" -Pattern "pool|category|tool"
```

---

## 5. Deliverable

1. `docs/architecture/final-project/FINAL-PROJECT-AUDIT-GAP.md` berisi:
   - Matriks kapabilitas `§3A–H` (`Sudah Jalan`, `Parsial`, `Belum Ada`, `Duplikat/Legacy`).
   - Lampiran khusus **Audit Audio Engine** (kemampuan VO/SFX/mixer/FFmpeg/WebSync saat ini & gap multi-track film).
   - Lampiran **Audit Dual Pool LLM** (tanggung jawab pool tool-calling vs direct-response saat ini & rekomendasi routing per fase produksi).
   - Tabel kontrak data aktual vs yang dibutuhkan di **Fase 1**.

---

## 6. Acceptance Criteria & Failure Cases

### Acceptance Criteria
1. Setiap klaim kapabilitas pada `FINAL-PROJECT-AUDIT-GAP.md` menyertakan path file + nomor baris terverifikasi.
2. Seluruh test existing audio engine (`test_voicebox_sync_and_normalizer.py` dan unit test `film_audio`/`voicebox`/`ffmpeg_pipeline`) dicatat hasil run aslinya.
3. Terdapat keputusan jelas subsistem mana yang dipertahankan (*preserve & extend*) vs diganti/disambung.

### Failure Cases yang Wajib Dicek saat Audit
1. **Durasi audio melebihi durasi visual atau overlap antar-scene** pada `storyboard_mixer.py` vs `ffmpeg_pipeline.rs`.
2. **Keadaan kosong / proyek non-HTML** (mis. film 3D Rig murni tanpa `index.html`) saat `SceneAudioSync` dan `ffmpeg_pipeline` berjalan.
3. **Kegagalan model di salah satu pool** (rate-limit / CLI auth gagal) tanpa fallback antar-pool.

---

## 7. Checklist Eksekusi

- [ ] Jalankan perintah audit minimum & tes existing `core/voicebox/`.
- [ ] Audit `core/voicebox/` + `film_audio.rs` + `ffmpeg_pipeline.rs` + `SceneAudioSync.tsx`.
- [ ] Audit `provider/` & `session/agent_turn/` terkait dua pool model dan handoff ke tool.
- [ ] Audit `project_registry.rs`, `film_scaffold.rs`, `studio/renderer.rs`, dan `apps/src/components/studio/`.
- [ ] Petakan overlap dengan `docs/architecture/chickxel-extension/FASE-1..7`.
- [ ] Tulis `docs/architecture/final-project/FINAL-PROJECT-AUDIT-GAP.md` berbasis bukti.
