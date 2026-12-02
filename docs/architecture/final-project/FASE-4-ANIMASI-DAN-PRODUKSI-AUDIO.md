# FASE 4 — Produksi Animasi & Integrasi Penuh Audio Engine

> **Rujukan Visi:** [`docs/architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md` §3D (Animation & Motion) & §3E (Audio Production & Integration)](AETHERIA-FINAL-PROJECT-VISION.md#3d-animation-and-motion-production)
> **Ketergantungan:** Fase 1 (kontrak `Shot` & `AudioArrangement`), Fase 3 (aset karakter & scene).
> **Status awal:** ~55% — `Universal Motion JSON` (`core/aetheria-motion`), `aetheria-rig` (IK/FK/locomotion/physics/constraints), HTML5/JS `window.AM` (`apps/public/script/`), serta audio engine (`core/voicebox/`, `film_audio.rs`, `sfx.rs`, `SceneAudioSync.tsx`, `ffmpeg_pipeline.rs`) sudah aktif, tetapi masih berjalan per `film.json` / 1 scene komposisi dan belum menyatukan multi-track audio film + lip-sync lintas-shot secara terpadu.

---

## 1. Tujuan & Definisi Selesai

1. Menjalankan produksi animasi per shot dengan **memisahkan kontrak gerak semantik (`Universal Motion JSON`) dari evaluator domainnya** (`aetheria-rig` untuk 3D/cutout karakter + fisika + IK/FK + interaksi objek; `universal_interpreter.rs` / `window.AM` untuk motion graphics HTML/SVG/teks/efek).
2. **Mengintegrasikan audio engine yang sudah ada** (bukan membangun ulang) ke dalam pipeline produksi film penuh: dialog multi-karakter, voice-over, musik latar, SFX, ambient, otomasi volume/ducking, transisi audio antar-scene, dan **sinkronisasi lip-sync** akurat per shot.

**Definisi selesai:** Setiap `Shot` punya motion spec yang tereksekusi mulus di renderer domainnya dan audio arrangement sinkron (dialog/VO + musik + ambient + SFX + lip-sync mouth cue + event timing kata dari `words.json`/`levels.json`) siap dirangkai ke Timeline Fase 5.

---

## 2. Ruang Lingkup

### In scope
- **Motion Production (`§3D`):**
  - Menghubungkan `ShotSchema` ke `UniversalMotionDoc` (`aetheria-motion`), preset perilaku `aetheria-rig` (ekspresi wajah, gerak tubuh, IK/FK, interaksi karakter-objek, constraints/fisika), dan layer motion graphics HTML5 (`window.AM`).
  - Mempertahankan prinsip: **jangan paksakan semua jenis animasi ke 1 implementasi tunggal** — tiap domain memakai evaluator terbaiknya lewat kontrak bersama.
- **Audio Production & Engine Integration (`§3E` — Preserve & Extend):**
  - **Voiceover & Character Dialogue (`core/voicebox/voicebox_engine.py`, `tool/voicebox.rs`, `tool/film_audio.rs`):** dukungan multi-suara karakter dari `AssetBible` (`voiceId`, `style`, inline tag ekspresi `[excited]`, `[whispers]`, dll.), output WAV + `words.json` + RMS envelope `levels.json`.
  - **Music, Ambient & SFX Tracks (`core/voicebox/sfx_engine.py`, `storyboard_mixer.py`, `tool/sfx.rs`):** perluas mixer dari 2 bus (`vo` + `sfx`) menjadi 4 track logis (`dialogue/vo`, `music`, `ambient`, `sfx`) dengan gain curve, fade-in/fade-out, crossfade antar-scene, dan **auto-ducking** musik/ambient saat dialog aktif.
  - **Lip-Sync & Visual Event Sync (`§3E` contoh):** hubungkan `levels.json` & `words.json` ke mouth/viseme driver pada `aetheria-rig` (`apply_vo_talk_overlay` / `control_rig`) dan beat trigger di `window.AM` serta preview browser (`SceneAudioSync.tsx`, `sceneAudioUtils.ts`, `runtimeSfxPlayer.ts`).

### Out of scope
- Mengganti Voicebox TTS / Pedalboard DSP atau mengganti FFmpeg dengan library audio pihak ketiga berat baru tanpa alasan.
- Editing timeline UI visual drag-and-drop (Fase 5).

---

## 3. Peta File Aetheria yang Disentuh

| Subsistem | File Eksisting / Baru | Peran |
|---|---|---|
| Universal Motion & Rig | `core/aetheria-motion/src/{contract,runtime,overlay,interaction,effects}.rs`, `core/aetheria-rig/src/{scene,motion,ik,cloth_sim,constraints}.rs` | Evaluator gerak, karakter, interaksi prop, fisika/constraints |
| Motion Interpreter | `core/aetheria-engine/src/studio/universal_interpreter.rs`, `tool/universal_motion_tool.rs` | Kompilasi `ShotSchema` → Rig/HTML5 motion tanpa duplikasi |
| Audio Engine Python | `core/voicebox/{voicebox_engine,sfx_engine,storyboard_mixer}.py`, `test_voicebox_sync_and_normalizer.py` | Perluasan `storyboard_mixer.py` untuk 4 bus audio + ducking + transisi crossfade |
| Audio Tools & Muxing Rust | `core/aetheria-engine/src/tool/{film_audio,voicebox,sfx}.rs`, `studio/ffmpeg_pipeline.rs` | Konsumsi `AudioArrangementSchema`, derivasi durasi shot dari WAV + buffer, tanpa overlap dialog |
| Frontend Audio Sync | `apps/src/components/studio/{SceneAudioSync.tsx,sceneAudioUtils.ts,runtimeSfxPlayer.ts}` | Playback & scrubbing multi-track (`dialogue`, `music`, `ambient`, `sfx`) sinkron dengan jam motion |

---

## 4. Deliverable & Acceptance Criteria

### Deliverable
1. Adapter `ShotSchema` → eksekutor motion domain (`UniversalMotionDoc` / `Rig` / HTML5) + driver lip-sync dari `levels.json` / `words.json`.
2. Mixer & pipeline audio film terintegrasi (`dialogue/vo`, `music`, `ambient`, `sfx`) dengan auto-ducking, volume automation, dan crossfade transisi scene di atas `core/voicebox/` & `ffmpeg_pipeline.rs`.
3. Sinkronisasi `SceneAudioSync.tsx` mendukung track audio berlapis saat preview maupun seek di browser.

### Acceptance Criteria
1. Dialog karakter 1 dan karakter 2 pada shot berurutan memakai profil suara sesuai `AssetBible`, menghasilkan WAV + `words.json` + `levels.json` tanpa overlap waktu.
2. Pergerakan mulut/lip-sync karakter 3D/cutout mengikuti timing aktif `levels.json` dan diam di sela jeda.
3. Saat dialog aktif, musik latar otomatis turun (*ducking*) sesuai konfigurasi dB dan kembali naik mulus di akhir kalimat; transisi antar-scene menjaga kelanjutan ambient/musik tanpa *audio pop/click*.
4. Perubahan animasi satu shot tidak mengacak timing audio shot lain yang tidak terkait.

---

## 5. Failure Cases & Pengujian

### Failure Cases
1. Durasi dialog WAV ternyata lebih panjang dari target durasi awal shot -> sistem menyesuaikan durasi shot atau melaporkan konflik timeline secara deterministik (pola `film_audio.rs`).
2. File audio eksternal / `voPath` memiliki sample rate berbeda (mis. 44.1kHz vs 48kHz) atau mono vs stereo -> di-resample/normalisasi aman tanpa desync waktu.
3. Karakter tidak punya audio dialog (shot hening / action only) -> track dialog sunyi sementara SFX, ambient, & musik tetap berjalan sesuai timeline.

### Rencana Pengujian
- Jalankan & perluas `python core/voicebox/test_voicebox_sync_and_normalizer.py` untuk 4-track mixing, auto-ducking, crossfade, dan resampling.
- Unit/integration test Rust di `film_audio`, `ffmpeg_pipeline`, dan `aetheria-rig` (lip-sync overlay timing).
- Vitest di `sceneAudioUtils.test.ts` & `runtimeSfxPlayer.test.ts` untuk multi-track volume/seek math.

---

## 6. Checklist Eksekusi

- [ ] Sambungkan `ShotSchema.motion` ke evaluator `aetheria-motion` / `aetheria-rig` / HTML5 sesuai domain.
- [ ] Sambungkan `AudioArrangementSchema` ke `film_audio.rs` + `core/voicebox/storyboard_mixer.py` (4 track + ducking + fade).
- [ ] Hubungkan `levels.json`/`words.json` ke mouth animation driver di `aetheria-rig` & HTML cue triggers.
- [ ] Perbarui `SceneAudioSync.tsx` & `sceneAudioUtils.ts` untuk preview multi-track sinkron.
- [ ] Verifikasi dengan `test_voicebox_sync_and_normalizer.py`, `cargo test`, dan `vitest`.
