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

## Benchmark tambahan dari perluasan profesional

Semua ini adalah acceptance targets, bukan hasil pengujian yang sudah dijalankan. Fixture/asset lisensi-cleared, hardware/browser, thresholds dan rendered references harus ditetapkan sebelum menjalankan benchmark.

| Skenario / kondisi awal | Hasil + kriteria sukses | Pemeriksaan / visual / perf | Batasan yang harus dicatat |
|---|---|---|---|
| Retarget satu BVH walk source ke dua rig dengan limb/torso proportions berbeda; rest pose + coordinate/root config diketahui | Required joints map valid; root path, foot contacts, pose continuity dalam fixture-specific tolerances | mapping/scale/unit/axis diagnostics, contact drift, rendered side-by-side; import+eval time/memory | supported BVH conventions, unmapped bones, no FBX unless importer exists |
| Cleanup noisy BVH: jitter, bounded frame gap, root drift, planted foot, marked accent | noise turun; planted contact stabil; marked accent/trajectory tidak terhapus; original tetap reversible | per-joint jitter/velocity, gap report, contact drift; before/after frames; cleanup time | long gaps ambiguous; filter thresholds and motion-specific artifacts |
| Same walk intent, two structured style profiles | profile changes measured cadence/stride/gesture/posture without broken locomotion; consistent across two scenes | profile/range validation, metrics and rendered blind review; per-actor eval cost | personality impression subjective; no diagnosis/guaranteed semantics |
| Arm raise + elbow bend + squat on reference skinned rigs | no invalid weights/missing joints; deform/corrective output within reviewed reference | weight sums, mesh artifacts, rendered pose sequence; GPU/CPU frame cost | mesh topology, rig convention, renderer/backend differences |
| Handshake and prop give/receive between two actors | shared phase/timebase, target/contact tolerance, ownership changes at defined event; no unreported collision | event skew, inter-actor/contact error, collision and rendered sequence; scene perf | contact/avoidance depends on verified physics/spatial query support |
| Retiming walk interval with planted contacts and speed ramp; include transition + optional audio cue | duration matches map; no planted-foot drift/snap; transitions and audio cue stay in declared tolerance | landmarks, root/foot trajectory, rendered before/after; retime/eval time | interpolation/simplification has clip-specific limits; reverse not assumed |
| Blend mocap + procedural layer + authored keys using same actor/rig | documented masks/precedence resolve; deterministic at same time; editable/reversible | layer/channel values, project save-reload, rendered blend; memory/eval budget | any source lacking common evaluator adapter is reported unsupported |
| Edit composition property in Graph Editor, select/seek key in Dope Sheet, edit Rig Studio manual pose; save/reopen and scrub | each documented editor path persists to its owning project data and matches its runtime output; do not claim rig authoring until graph curves drive rig pose | serialization diff, reload/scrub checks, rendered frames; UI latency and scene cost; separately test Dope Sheet drag only if feature is added | Graph/Dope currently author composition properties; Dope Sheet is selection/seek; Rig Studio edits limited manual pose spec; shared rig/Universal Motion persistence unverified |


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
