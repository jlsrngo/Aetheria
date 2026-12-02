# Fase 5 — Interaksi Karakter dan Objek

> **Dependensi:** Fase 1–2. Ini membangun aksi semantic dan contact constraints di atas motion/IK yang sama.

## Multi-character choreography

Source saat ini mendukung actor/timeline yang dievaluasi per actor (`motion.rs::evaluate_actor_timeline`, `scene.rs`) serta multi-actor entities pada Universal Motion. Ini belum membuktikan planner choreography, collision avoidance, partner-aware IK atau group synchronization. Jangan samakan beberapa actor dalam timeline dengan koordinasi multi-karakter.

Target orchestration memakai shared scene timebase dan stable actor IDs; schedule berbasis phase/events (anticipation, contact, exchange/release, recovery), relative transforms, role assignment, contact/interaction constraints, formation targets dan synchronized cues. Setiap actor tetap dievaluasi oleh rig/runtime yang sama; coordination layer hanya menghasilkan constraint/action references, bukan animation solver paralel. Collision/avoidance memakai physics/spatial queries existing setelah audit ownership; saat unsupported, fail/flag conflict alih-alih mengklaim avoidance.

Skenario: handshake; give/receive prop dengan ownership transfer atomic; two-person conversation with listening response; group walk/formation; avoidance; responsive combat beats. Uji urutan actor berbeda, missing actor/prop, unreachable partners, interruptions, seek dan cancellation. Ukur inter-actor distance, contact position/orientation error, event skew, collision/penetration, balance, recovery dan rendered continuity.

## Kapabilitas

Grab/release/hold/carry, push/pull, sit/stand/lean/touch, give/receive, handshake, two-character contact dan environment-aware movement. Contoh pick-up harus mengoordinasikan anticipation, hand target/orientation, shoulder/arm, torso/head, balance, contact, lift, carry dan release.

## Kontrak aksi

Semua target harus memakai stable entity IDs dari project context. Action plan menyatakan preconditions, target/contact points, ownership state, timing phases, constraints dan recovery. Validasi target ada/reachable, collider/contact surface tersedia, dan permission; jangan tebak objek. Contact state berubah atomik pada grab/release dan dapat dibatalkan.

## Validasi

Fixture cup pick-up/carry/set-down, push/pull, sit/stand dan dua karakter. Ukur hand-target error, contact persistence, penetration, COM/balance, event timing. Render before/after; tinjau anticipation dan body compensation.

## Acceptance

- [ ] Two-actor handshake and prop give/receive share timebase, explicit roles, contact phases and atomic ownership transfer.
- [ ] Group walk/formation/avoidance fixtures report relative position, timing skew, collision/contact and recovery metrics.
- [ ] Actor order changes and timeline scrub do not change deterministic result where deterministic mode is claimed.
- [ ] Unsupported partner-aware IK/collision capability is reported as blocked; no independent per-character pass is mislabeled choreography success.

- [ ] Tangan mencapai target dengan orientasi/contact yang ditetapkan.
- [ ] Attachment/ownership benar sebelum dan sesudah grab/release.
- [ ] Unreachable/missing target menghasilkan failure semantic, bukan pose rusak.
- [ ] Torso/shoulder/balance ikut berkontribusi pada aksi; bukan hand-only motion.
- [ ] Dua karakter tidak berbenturan/kehilangan contact pada fixture.
- [ ] Undo/cancel mempertahankan keadaan proyek konsisten.
