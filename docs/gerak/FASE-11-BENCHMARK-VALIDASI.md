# Fase 11 — Benchmark dan Validasi

> **Dependensi:** Fase 0–10 bertahap. Benchmark tidak membuat naturalness terbukti dari unit tests atau successful render.

## Existing benchmark candidates (audit call sites sebelum mengandalkan)

- Scenes/baselines: `benchmarks/universal-motion-suite/scenes/`, `baselines/rig/`, `baselines/web/`, `tolerance.json`.
- Render regression: `core/aetheria-rig/tests/m6_visual_regression.rs` (`render_sequence_and_check`).
- Physics gate: `core/aetheria-rig/tests/physics_gate.rs`.
- Browser playback: `e2e/stage-playback-perf.spec.ts`.

Suite tersebut adalah reuse candidate; audit apakah mencakup acceptance scenario dan metrik pada dokumen ini. Jangan menduplikasi harness sebelum diverifikasi.

## Skenario wajib

1. Idle→walk. 2. Walk→stop. 3. Walk→run. 4. Run→turn. 5. Direction change. 6. Jump/landing. 7. Uneven ground. 8. Foot planting. 9. Reach/grab. 10. Pick-up. 11. Carry. 12. Sit/stand. 13. Push/pull. 14. Two-character interaction. 15. Emotional body performance. 16. Dialogue/lip sync. 17. Hair/cloth. 18. Impact response. 19. Interrupted/resumed animation. 20. Complex multilayer animation.

Mulai dengan subset yang kapabilitasnya sudah ada. Unsupported scenario berstatus `unsupported`/`blocked` dengan alasan; jangan hitung pass.

## Penilaian per skenario

Pose continuity, foot/hand contact, body balance, timing, weight, smoothness, rendered quality, deterministic reproducibility, browser runtime performance. Tentukan fixture, seeds, tolerances, ground truth, pass/fail criteria dan metode pengukuran sebelum run.

## Artefak wajib

Reference renders, before/after comparisons, frame-by-frame inspection, machine-readable technical reports, performance measurements, commit/build/browser/device/config metadata, known limitations. Subjective human review disimpan terpisah dari deterministic metrics.

## Browser profiling

Profil workload nyata: jumlah karakter/bones/constraints, frame rate, evaluation time, memory/allocation, cache hit, render/GPU usage dan scrubbing latency. Uji playback dengan multiple characters dan large scene; tetapkan target berdasarkan baseline hardware/browser, bukan angka tanpa bukti. Worker/cache hanya jika profiling menunjukkan bottleneck.

## Acceptance

- [ ] 20 skenario terdaftar dengan status dan acceptance criteria.
- [ ] Setiap executed scenario punya output report + render/frames + metadata.
- [ ] Re-run deterministik dibandingkan dengan tolerance yang tercatat.
- [ ] Performance dilaporkan per browser/workload; bottleneck dari profiler.
- [ ] Before/after tersedia untuk perubahan visual.
- [ ] Artist/human review mencatat kriteria dan batas.
- [ ] Tidak ada klaim maturity 100% karena daftar fitur lengkap.
