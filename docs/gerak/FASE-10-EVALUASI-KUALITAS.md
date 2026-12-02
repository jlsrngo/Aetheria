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

## Acceptance

- [ ] Defect teknis terdeteksi pada seeded fixtures positif dan negatif.
- [ ] False positive/negative diukur; uncertainty dapat dilaporkan.
- [ ] Visual evidence tersimpan dan dapat ditinjau.
- [ ] Koreksi dibatasi, reversible, dan meminimalkan perubahan tidak terkait.
- [ ] Artistic evaluation menyebut reviewer/evidence; AI score bukan fakta objektif.
- [ ] Hasil teknis dan artistik dilaporkan terpisah.
