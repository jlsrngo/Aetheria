# Fase 10 — Evaluasi Motion dan Koreksi

> **Dependensi:** evaluator/render/runtime dan kapabilitas yang akan dievaluasi. Technical checks dan artistic review harus dipisahkan.

## 10.1 Technical evaluation

Deteksi position/rotation discontinuity, velocity/acceleration spikes, foot sliding, ground penetration/floating, joint-limit violations, collision violations, unstable physics, contact loss, dan invalid transitions. Setiap metric menetapkan unit, threshold, sampling rate, toleransi, dan evidence interval; threshold dikalibrasi terhadap fixtures, bukan dikarang.

## 10.2 Artistic evaluation

Nilai believable weight, naturalness, fluidity, timing/spacing, anticipation, follow-through, overlap, body mechanics, expressiveness, cinematic readability. Metrics tidak membuktikan kualitas artistik. Gabungkan deterministic checks, rendered regression, human-reviewed references, optional AI critique yang diberi label opini.

## 10.3 Correction

1. Identifikasi defect dan interval aktual.
2. Tentukan subsystem pemilik melalui evidence.
3. Pilih koreksi terkecil dengan constraints/transaction.
4. Evaluasi ulang interval terdampak dan regression boundaries.
5. Pastikan motion lain dan artistic intent tidak berubah.
6. Batas attempts/time; jika tak yakin/gagal, laporkan.

Setiap correction record memuat input state/revision, interval, metric/evidence, subsystem, perubahan, hasil before/after dan rollback status. Jangan regenerate seluruh animasi untuk defect lokal.

## Cross-system evaluation and regression

Every evaluated motion should carry provenance/revision for source clip, skeleton map, retarget settings, cleanup parameters, style profile, retime map, interaction constraints, rig/deformation setup and render config. Evaluation compares same interval and timebase; keep source/derived renders and technical reports linked. Multi-character checks are scene-level: per-actor scores do not replace shared contact, relative spacing, timing skew and collision checks.

For mocap refinement, compare before/after against protected landmarks (contacts, key poses, accents, trajectory); report drift and preserve original. For deformation, include fixed diagnostic poses and rendered animation, not only mesh/unit tests. For style, compare same action with profile variants and consistency across scenes. For retiming, inspect contact/transition/audio landmarks after time-map change. AI critique remains advisory and must cite frames/intervals; it cannot silently alter animation.


- [ ] Defect teknis terdeteksi pada seeded fixtures positif dan negatif.
- [ ] False positive/negative diukur; uncertainty dapat dilaporkan.
- [ ] Visual evidence tersimpan dan dapat ditinjau.
- [ ] Koreksi dibatasi, reversible, dan meminimalkan perubahan tidak terkait.
- [ ] Artistic evaluation menyebut reviewer/evidence; AI score bukan fakta objektif.
- [ ] Hasil teknis dan artistik dilaporkan terpisah.
