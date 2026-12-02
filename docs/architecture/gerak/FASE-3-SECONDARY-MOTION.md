# Fase 3 — Secondary Motion dan Follow-Through

> **Dependensi:** Fase 0–2. Reuse rig/physics yang telah diaudit; jangan membuat runtime physics kedua.

## Tujuan

Tambahkan overlapping action/inertia pada hair, cloth, accessories, tails, ears, loose objects, atau bones yang ditandai. Secondary motion mengikuti primary motion dan constraint rig/objek.

## Desain minimum

- Konfigurasi per bone/object: intensity, stiffness/damping, limits, influence mask, deterministic/bake policy.
- Pilih spring/damped oscillator atau solver fisika yang sudah ada berdasarkan audit.
- Bounded timestep/substep, clamp energi, reset/recovery saat seek, pause, teleporter, atau target hilang.
- Deterministic playback dan bake bila engine mampu mempertahankannya; simpan versi konfigurasi/bake.
- Hindari alokasi per frame dan cache tak berbatas.

## Uji

Impulse/start-stop, perubahan arah, seek maju/mundur, frame rate berbeda, constraint limit, pause/resume, multiple characters. Bandingkan state pada waktu sama untuk determinisme; ukur overshoot, settling time, jitter, CPU/memory. Tinjau render aktual untuk follow-through dan oscillation.

## Acceptance

- [ ] Secondary motion bereaksi pada primary motion, tidak berjalan independen.
- [ ] Tidak ada oscillation tidak stabil/menembus batas pada test durasi panjang.
- [ ] Artist bisa mengatur intensity/damping per elemen.
- [ ] Scrub/playback dan bake menghasilkan hasil konsisten sesuai kontrak.
- [ ] Performa browser dan limitasi physics/baking dilaporkan.
