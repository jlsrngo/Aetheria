# Fase 7 — Kamera Sinematik

> **Dependensi:** audit camera/runtime Fase 0. Interoperable dengan karakter, tetapi kamera tetap independen.

## Kapabilitas

Follow/track, dolly, orbit, pan/tilt, crane, tracking shots, focus tracking, inertia/easing, controlled shake, DOF dan composition-aware framing. Reuse camera, renderer dan compositor yang sudah ada.

## Desain

Kamera punya semantic shot intent/target IDs, framing constraints, duration, easing, focus/DOF limits dan interruption behavior. Character motion dan camera motion berkoordinasi melalui scene/time context tanpa satu subsistem menguasai subsistem lain. Komposisi harus menjaga subject visibility; no-target/no-camera errors eksplisit.

## Validasi

Track/follow, orbit, shot transitions, occlusion, target motion, interruption, multiple subjects dan timeline scrub. Evaluasi framing/subject visibility deterministik bila mungkin; cinematic taste tetap human-reviewed. Periksa camera inertia dan shake tidak mengganggu readability.

## Acceptance

- [ ] Subject tetap terlihat/framed pada fixtures yang ditentukan.
- [ ] Camera transitions tidak snap dan bisa di-scrub deterministik.
- [ ] Shake dibatasi dan dapat dimatikan; focus target invalid ditangani.
- [ ] Shot continuity ditinjau dari rendered sequence, bukan hanya transform curves.
- [ ] Integrasi editor/timeline dan kompatibilitas data lama teruji.
