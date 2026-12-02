# Fase 5 — Interaksi Karakter dan Objek

> **Dependensi:** Fase 1–2. Ini membangun aksi semantic dan contact constraints di atas motion/IK yang sama.

## Kapabilitas

Grab/release/hold/carry, push/pull, sit/stand/lean/touch, give/receive, handshake, two-character contact dan environment-aware movement. Contoh pick-up harus mengoordinasikan anticipation, hand target/orientation, shoulder/arm, torso/head, balance, contact, lift, carry dan release.

## Kontrak aksi

Semua target harus memakai stable entity IDs dari project context. Action plan menyatakan preconditions, target/contact points, ownership state, timing phases, constraints dan recovery. Validasi target ada/reachable, collider/contact surface tersedia, dan permission; jangan tebak objek. Contact state berubah atomik pada grab/release dan dapat dibatalkan.

## Validasi

Fixture cup pick-up/carry/set-down, push/pull, sit/stand dan dua karakter. Ukur hand-target error, contact persistence, penetration, COM/balance, event timing. Render before/after; tinjau anticipation dan body compensation.

## Acceptance

- [ ] Tangan mencapai target dengan orientasi/contact yang ditetapkan.
- [ ] Attachment/ownership benar sebelum dan sesudah grab/release.
- [ ] Unreachable/missing target menghasilkan failure semantic, bukan pose rusak.
- [ ] Torso/shoulder/balance ikut berkontribusi pada aksi; bukan hand-only motion.
- [ ] Dua karakter tidak berbenturan/kehilangan contact pada fixture.
- [ ] Undo/cancel mempertahankan keadaan proyek konsisten.
