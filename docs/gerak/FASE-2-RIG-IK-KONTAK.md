# Fase 2 — Rigging, IK, Grounding, dan Body Mechanics

> **Dependensi:** Fase 0–1. Gunakan evaluator/hierarchy rig yang sudah ada; jangan menambah solver duplikat.

## Audit kemampuan solver dahulu

Periksa existing IK/FK, constraints, coordinate spaces, bone limits, retargeting, collision queries dan pose evaluation. Pilih solusi berdasar rig dan workload nyata. Dua-bone IK untuk limbs bila cukup; evaluasi FABRIK/CCD untuk chain; full-body IK hanya bila batas solver dan use case memerlukannya.

## Kapabilitas sasaran

- Two-bone/FABRIK/CCD dan full-body solver sesuai kebutuhan tervalidasi.
- Foot/hand/look-at/spine IK, joint limits, blend weights.
- Foot planting/locking, ground probe, slope adaptation, penetration correction, contact persistence.
- Hand-object reach/grasp/contact dengan posisi dan orientasi sasaran.
- Center of mass/support estimation, weight shift, lean, reach, push/pull/lift/carry, fall/recovery.

## Integrasi dan safety

Solver bekerja pada pose graph/rig evaluation yang sama. Tetapkan urutan animator → IK/contact → physics/secondary hanya setelah audit mengidentifikasi urutan runtime saat ini. Hindari transform yang dievaluasi dua kali. Definisikan fallback jika target hilang, chain invalid, atau raycast/collision tidak tersedia. Batas iterasi/tolerance mencegah biaya tak terbatas. Mode deterministic harus mengunci timestep dan urutan operasi.

## Acceptance

- [ ] Kaki tertanam/menapak pada ground fixture dan slope yang diuji; foot sliding diukur.
- [ ] Hand target memenuhi positional dan orientation tolerance; target unreachable ditangani eksplisit.
- [ ] Joint limits dan singularity/zero-length chain diuji.
- [ ] Contact tetap stabil selama planted interval; release saat transisi dengan benar.
- [ ] Body balance diperiksa pada reach/lift/push fixtures, bukan diklaim dari IK saja.
- [ ] Runtime cost/iteration count dicatat untuk beberapa rig.
- [ ] Existing rig/project tetap kompatibel.
