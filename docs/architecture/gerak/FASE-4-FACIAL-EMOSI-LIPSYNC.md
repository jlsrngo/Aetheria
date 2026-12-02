# Fase 4 — Facial, Emosi, Dialog, dan Lip Sync

> **Dependensi:** Fase 0; rig/pose foundation Fase 2; integrasi audio existing. Jangan membangun ulang audio engine.

## Kapabilitas sasaran

Facial rig controls/blendshapes, gaze/eye direction, blinking, brows, mouth/jaw, asymmetric expressions, facial pose blending. Semantic emotions: happy, sad, angry, afraid, surprised, confused, curious, nervous, calm, excited.

Emosi memengaruhi gabungan wajah, kepala, gaze, posture, gesture, speed, dan energy—bukan satu preset ekspresi. Dialogue memakai timing phoneme/viseme dari audio pipeline yang ada; sinkronkan jaw/mouth transitions, ekspresi, gesture, speaking/listening states, pauses.

## Integrasi

Audit audio clock, timeline timebase, event/phoneme availability, character rig schema dan serialization. Pakai common timebase dan kontrak versioned. Jika sumber hanya menyediakan waveform tanpa phoneme, tandai batas; jangan klaim lip sync fonemik. Pastikan facial curves dapat di-keyframe/diedit di timeline dan graph editor sesuai pola existing.

## Validasi

Test viseme boundaries/coarticulation, pause/silence, interruption, seek, overlapping emotion and speech, missing facial controls, asynchronous audio. Render dialogue sample dan tinjau manual; metrics timing tidak membuktikan ekspresi artistik.

## Acceptance

- [ ] Emotion berdampak pada beberapa channel performa dengan parameter validated.
- [ ] Facial controls opsional; rig tanpa wajah tetap dapat memutar motion lain.
- [ ] Audio/video timing tetap sinkron saat playback dan scrub.
- [ ] Speaking/listening/pauses diuji; missing phoneme data ditangani jujur.
- [ ] Project lama tetap valid; editor dapat menampilkan/mengedit data yang ditambahkan.
