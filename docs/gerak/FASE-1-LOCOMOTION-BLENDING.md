# Fase 1 — Locomotion, Pose Blending, dan Motion Matching

> **Dependensi:** Fase 0. **Tujuan:** aksi locomotion dan transisi alami di atas runtime/kontrak motion yang telah diaudit.

## Ruang lingkup

Locomotion: idle, walk, run, sprint, start/stop, acceleration/deceleration, turn/pivot, direction changes, backward/strafe, jump/fall/land/recovery, crouch/stand, climb hanya bila runtime mendukung.

Motion transitions: cross-fade, multilayer, additive, pose-space/directional blending, inertialization bila layak, interruption/recovery, masks, bone weights. Evaluasi motion matching setelah data pose, evaluator, blending, dan runtime siap; authored dan procedural motion tetap sumber yang saling melengkapi.

## Sebelum implementasi

Audit Fase 0 harus menunjukkan jalur Universal Motion dan batasnya. Tentukan apakah fitur dapat dimodelkan dengan kontrak saat ini. Hindari pipeline locomotion/solver paralel. Motion matching bukan prasyarat locomotion; ukur biaya database/search dan browser terlebih dulu.

## Kontrak dan perilaku

- Input semantic action, target speed/direction, duration/style/constraints jika kontrak mendukung.
- Batas validasi untuk speed, durasi, arah, dan transisi.
- Timing yang konsisten lintas kecepatan; blend/interruption tidak menyebabkan snap.
- Root motion hanya jika integrasi transform/timeline/runtime sudah jelas.
- Hasil dapat dievaluasi ulang deterministik pada waktu/seed sama jika mode deterministic.
- Simpan data authored lama; migrasi bersifat backward-compatible.

Motion matching, bila dibenarkan oleh audit, perlu pose features, trajectory samples, candidate search, transition cost, environment context, smooth transition, database versioning, cache bounded, dan fallback procedural/authored.

## Validasi

Test transition graph, edge cases speed/direction changes, interruption/resume, deterministic sampling, invalid input. Render benchmark: idle→walk, walk→stop, walk→run, run→turn, direction change, jump→landing. Periksa frame-by-frame continuity, foot timing/contact, body weight, visual snap dan browser cost.

## Acceptance

- [ ] Semantic request dipetakan ke motion melalui Aetheria, bukan low-level pose generation LLM.
- [ ] Acceleration/deceleration dan direction changes kontinu di render.
- [ ] Tidak ada transition snapping pada skenario valid.
- [ ] Existing animation/project data tetap kompatibel.
- [ ] Motion matching hanya ditambah bila audit membuktikan fondasi dan benefit; memory/runtime budget terukur.
- [ ] Limitasi climb/root motion/procedural/authored dicatat.
