# Fase 6 — Integrasi Physics dan Animation

> **Dependensi:** audit physics Fase 0, motion/rig, dan interaksi bila diperlukan. Gunakan physics runtime existing.

## Kapabilitas sasaran

Animation-driven physics, physics-driven secondary motion, active ragdoll bila use case membenarkan, impact response, collision-aware pose, cloth/body interaction, stable joints, physics pose blending, bake, deterministic playback.

## Desain/integrasi

Fase 0 harus mengidentifikasi physics ownership, timestep, scheduler, collision worlds, serialization, worker/GPU constraints. Definisikan satu urutan evaluasi dan satu sumber transform. Tentukan blend weight animation↔physics, reset/seek behavior, joint limits, penetration policy, recovery dari invalid simulation, dan bake invalidation. Jangan sinkronkan dua loop render/physics terpisah tanpa kontrak.

## Pengujian

Resting stationary character, animated contact, impact, joint stress, pause/resume, frame-rate variability, seek, deterministic replay, bake/playback dan collision/cloth fixtures. Ukur jitter, penetration, energy drift, convergence, CPU/memory. Bandingkan frame playback dengan hasil bake.

## Acceptance

- [ ] Physics tidak menggerakkan karakter saat pose harus stationary.
- [ ] Tidak ada jitter/penetration berlebih pada fixture dan tolerance terdokumentasi.
- [ ] Animation/physics blending kontinu dan dapat dikontrol.
- [ ] Seek/playback/render konsisten sesuai mode deterministic.
- [ ] Instability dibatasi dan menghasilkan diagnostik/recovery, bukan freeze.
- [ ] Performa terukur untuk jumlah karakter/body yang disebutkan.
