# FINAL-PROJECT-AUDIT-GAP — Audit Pipeline Produksi Film & Audio Engine

> **Baseline Commit:** `607e2af` (`HEAD` setelah `git pull --ff-only origin main`)
> **Rujukan:** [`FASE-0-AUDIT-PIPELINE-DAN-GAP.md`](FASE-0-AUDIT-PIPELINE-DAN-GAP.md) · [`AETHERIA-FINAL-PROJECT-VISION.md`](AETHERIA-FINAL-PROJECT-VISION.md)
> **Catatan Metode:** Setiap klaim menunjuk path berkas, simbol, nomor baris terverifikasi, serta hasil uji nyata di mesin lokal. Subsistem yang sudah matang dipertahankan (*preserve & extend*), tidak dibangun ulang.

---

## 1. Ringkasan Putusan Fase 0

1. **Audio Engine sudah fungsional pada level scene (`film_audio` / `voicebox` / `sfx_engine` / `ffmpeg_pipeline`), namun belum 4-bus penuh pada level film multi-shot:**
   - `storyboard_mixer.py` masih mencampur 2 bus (`vo` + `sfx`).
   - `ffmpeg_pipeline.rs` sudah mendukung 3 bus (`Vo`, `Bgm`, `Sfx`) dengan `atrim`, `adelay`, dan sidechain ducking/loudnorm opsional, tetapi belum memiliki bus `Ambient` terpisah, fade/crossfade klip audio pada `FilmTimeline`, maupun skema `audio/arrangement.json`.
   - Frontend `sceneAudioUtils.ts` / `SceneAudioSync.tsx` hanya memetakan track `"voice"` | `"sfx"` per `HtmlFilmScene`.
2. **Dual Model Pool & Orchestration sudah aktif di `provider/` dan `agent_turn/`, namun belum memiliki kebijakan fase produksi film:**
   - `runner.rs` memisahkan `GeneralChat` (tanpa tools pada sapaan) vs profil aktif (`Director` / `MotionDesigner` / `QaVerifier` / `AudioDirector`), dan `subagent_provider.rs` mengatur token/reasoning per role.
   - Belum ada kebijakan eksplisit *Direct-Response Pool* (eksplorasi ide, treatment, dialog kreatif) vs *Tool-Calling Pool* (mutasi schema tervalidasi ke `story/screenplay.json`, `assets/bible.json`, `scenes/*.json`, `shots/*.json`) serta jalur pre-produksi terstruktur lintas fase.
3. **Kontrak Proyek & Timeline saat ini terikat ke `film.json` flat / 1 `StudioComposition`:**
   - `film_scaffold.rs` (`FilmManifestJson` / `FilmManifestScene`), `project_registry.rs`, `types/studio.ts`, dan `Timeline.tsx` / `useStudioStore.ts` belum memisahkan `project.json`, `story/screenplay.json`, `assets/bible.json`, `scenes/<id>/scene.json`, `shots/<id>.json`, `audio/arrangement.json`, `timeline.json`, dan `render.json`.
4. **Renderer & Visual Eval sudah matang untuk HTML5 + Rig, tetapi belum memiliki Partial Render Cache per-shot & Unified 4-Level Film QC Loop:**
   - `html_renderer.rs`, `renderer.rs`, `motion_blur.rs`, `subtitles.rs`, `fidelity_guard.rs`, `motion_linter.rs`, `reference_compare.rs`, dan `visual_eval.rs` aktif.
   - Belum ada cache hash deterministik per shot (`render_cache.rs`) dan evaluator QC terpadu 4 level (`Animation`, `Visual`, `Audio/LipSync`, `Film Coherence`) yang mengembalikan ID target spesifik (`sceneId`/`shotId`/`audioClipId`).

---

## 2. Matriks Kapabilitas §3A–H (Bukti Kode Nyata)

| Domain (§3) | Status | Bukti Kode Nyata (`path:line`) | Subsistem Preserve & Extend | Gap Utama ke Final Vision |
|---|---|---|---|---|
| **§3A Pre-Production** | **Parsial** | `tool/storyboard.rs:145-190`, `tool/storyboard_planner.rs:111-268`, `tool/film_scaffold.rs:22-86` (`FilmManifestJson`), `studio/film_state.rs:18-52` | Pertahankan `storyboard_planner` & `film_scaffold` sebagai generator/kompatibilitas scene HTML5 | Belum memisahkan `Story/Screenplay`, `AssetBible`, `Scene`, dan `Shot` terversi maupun alur pre-produksi multi-dokumen |
| **§3B Asset & Bible** | **Parsial** | `tool/reference_management.rs:32-78` (v2 + SHA-256), `tool/reference_search.rs:15-100` (BM25 + visual hash), `rig/src/part_tree.rs`, `rig/src/character_blueprint.rs` | Pertahankan `reference_management`, `reference_search`, `BlueprintPartSpec`, `PartTree` | Belum ada `assets/bible.json` kanonik film + penegakan `reference` wajib saat membangun ulang karakter/lokasi |
| **§3C Scene & Kontinuitas** | **Parsial** | `studio/project_registry.rs:26-95`, `studio/story_checks.rs:19-80`, `studio/film_inspector.rs:7-36` | Pertahankan `project_registry` & `story_checks` | Belum ada hierarki `Scene -> Shot` dengan pewarisan environment/lighting/180°-axis dan continuity checker lintas-shot |
| **§3D Animasi & Motion** | **Sudah Jalan (per scene/spec)** | `core/aetheria-motion/src/runtime.rs`, `studio/universal_interpreter.rs:1-100`, `core/aetheria-rig/src/scene.rs:45-80`, `rig/src/lipsync.rs:7-32` | Pertahankan penuh `aetheria-motion` + `aetheria-rig` + `window.AM` | Perlu mengikat eksekusi animasi ke `ShotSchema` & lip-sync dari `AudioArrangementSchema` lintas shot |
| **§3E Audio Engine** | **Parsial** | `voicebox/voicebox_engine.py:1-100`, `sfx_engine.py:14-100`, `storyboard_mixer.py:41-99` (`vo`, `sfx`), `tool/film_audio.rs:27-100,545-596` (`levels.json`, `words.json`), `studio/ffmpeg_pipeline.rs:99-280` (`Vo`, `Bgm`, `Sfx`), `SceneAudioSync.tsx:37-190`, `sceneAudioUtils.ts:3-53` | Pertahankan seluruh engine TTS/SFX/DSP & FFmpeg muxer | Perluas mixer ke 4 track (`dialogue`, `music`, `ambient`, `sfx`), ducking/fade klip, & sync Frontend multi-track |
| **§3F Film Timeline UI** | **Parsial** | `apps/src/types/studio.ts:5-15`, `hooks/useStudioStore.ts:143-260`, `components/studio/Timeline.tsx:33-100`, `timeline/motionCurveMath.ts:204-226,344-406` | Pertahankan store `useSyncExternalStore`, `MotionEditorSuite`, NLA/F-Curve/Drivers | Upgrade dari 1 `StudioComposition` ke model multi-scene / multi-shot / 4 audio track non-destruktif + NLA strip consumption |
| **§3G–H Compositing & Cache Render** | **Parsial** | `studio/renderer.rs:20-100`, `html_renderer.rs:24-80`, `motion_blur.rs:26-80`, `subtitles.rs:7-103` | Pertahankan CDP pool + FFmpeg pipeline + `aetheria-post.js` | Belum ada disk cache per-shot berbasis content-hash (`render_cache.rs`), end-credits/LUT film, & mode render `Shot`/`Scene`/`FullFilm` |
| **§7 Unified Film QC Loop** | **Parsial** | `studio/visual_eval.rs`, `studio/fidelity_guard.rs:12-160`, `studio/motion_linter.rs:5-80`, `studio/reference_compare.rs:11-64`, `rig/src/qa.rs:21-80` | Pertahankan `visual_eval` & `qa` per-lapisan | Belum ada evaluator 4-level terpadu (`Animation` + `Visual` + `Audio/LipSync` + `Film`) dengan target ID & auto-correction partial render |

---

## 3. Lampiran Khusus: Audit Audio Engine & Hasil Uji Aktual

- **Test Aktual Dijalankan (`python e:\AetheriaNexus\core\voicebox\test_voicebox_sync_and_normalizer.py`):**
  - Hasil: **4/4 tests OK (`0.177s`)**:
    - `test_indonesian_normalizer_coverage_and_known_gaps`
    - `test_inline_audio_expression_tags_and_subtitle_stripping`
    - `test_synthetic_wav_remap_within_10ms` (`onset1 err=9.00ms`, `onset2 err=9.00ms`)
    - `test_workspace_lexicon_isolation`
- **Kemampuan terverifikasi:**
  - `sfx_engine.compute_wav_rms_levels` & `align_words_from_wav` sudah dipanggil oleh `film_audio.rs:547-596` untuk menghasilkan `.levels.json` dan `.words.json`.
  - `ffmpeg_pipeline.rs:99-280` mem-filter per scene dengan `atrim`, `asetpts`, `aresample=48000`, `adelay`, `volume`, serta sidechain ducking VO->BGM dan `loudnorm`.
- **Risiko Failure Case yang Wajib Ditangani Fase 4–7:**
  1. **Audio clip overlap / overrun antar-scene:** `film_audio.rs` mengecek overlap `duration = max(minScene, wavDuration + buffer)`, tetapi `storyboard_mixer.py` memotong sampel di `num_samples = int(SAMPLE_RATE * total_sec)` secara diam-diam dan belum melaporkan clip-level overflow atau clipping peak `> -0.1 dBFS`.
  2. **Proyek non-HTML (pure Rig/FilmTimeline tanpa `index.html`):** `SceneAudioSync.tsx` & `ffmpeg_pipeline.rs` bergantung pada `HtmlFilmScene` (`index.html`/`film.json`). Fase 1 & 4 wajib mendukung sumber audio/shot langsung dari `audio/arrangement.json` & `timeline.json`.
  3. **Model Pool / Provider Rate-Limit:** `provider/key_rotation.rs` melakukan rotasi API key untuk cloud pool yang sama, sementara `runner.rs` belum melakukan fallback kebijakan antar-pool saat creative direct-response vs tool-calling gagal.

---

## 4. Kontrak Data Target untuk Implementasi Bertahap (Fase 1 → Fase 7)

Direktori proyek kanonik per film di `<workspace>/projects/<slug>/` (tetap backward-compatible read-only dengan `film.json` + `index.html` legacy melalui path guard `contains_path` & `resolve_isolated_path`):
1. `project.json` — `FilmProjectSchema` (`schemaVersion: 1`, `id`, `title`, `fps`, `width`, `height`, `activeStory`, `activeTimeline`)
2. `story/screenplay.json` — `StoryScreenplaySchema` (`logline`, `premise`, `genre`, `visualStyle`, `characters`, `locations`, `scenes[]` outline + dialog cues)
3. `assets/bible.json` — `AssetBibleSchema` (`characters[]`, `environments[]`, `props[]`, `audioMotifs[]`, `referenceIds[]`)
4. `scenes/<scene_id>/scene.json` — `SceneSchema` (`id`, `order`, `title`, `locationId`, `lighting`, `ambientMood`, `cameraAxisDeg`, `shotIds[]`)
5. `scenes/<scene_id>/shots/<shot_id>.json` — `ShotSchema` (`id`, `sceneId`, `durationSec`, `camera`, `motionRef`, `dialogueCues[]`, `sfxCues[]`, `renderHash`)
6. `audio/arrangement.json` — `AudioArrangementSchema` (`tracks[]` untuk `dialogue`, `music`, `ambient`, `sfx`, `duckingRules[]`, `lipsyncLinks[]`)
7. `timeline.json` — `FilmTimelineSchema` (`fps`, `scenes[]`, `videoClips[]`, `audioClips[]`, `transitions[]`, `inFrame`, `outFrame`)
8. `render.json` — `RenderConfigSchema` (`width`, `height`, `fps`, `codec`, `qualityPreset`, `partialRenderCache`, `colorGrade`)
