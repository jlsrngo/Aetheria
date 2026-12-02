# Fase 0 — Audit Mendalam Source Code

> **Lingkup:** fondasi wajib untuk seluruh fase. **Output wajib:** `docs/audit/CHARACTER-MOTION-ENGINE-AUDIT.md`.

## Tujuan

Petakan implementasi nyata, integrasi, kualitas bukti, keterbatasan, dan prioritas. Jangan mengedit sistem motion sebelum audit selesai.

## Area inspeksi

- **Motion runtime:** Universal Motion contract, interpreter/evaluator, keyframe/interpolation/easing, transform, layer/overlay/blend, scheduler, constraint, temporal consistency.
- **Rig:** hierarchy, transform, evaluator, skinning, joint constraint, IK/FK, pose, retargeting, integrasi animasi.
- **Physics:** rigid body, collision, joint, cloth, bake, sync animasi-fisika, deterministic playback.
- **Character:** locomotion, motion matching, root motion, pose blending/inertialization, procedural motion, foot plant/lock, full-body IK/FABRIK/CCD, look-at/gaze, facial/blendshape/lip sync, secondary motion/spring bones, retargeting.
- **Cinematic:** follow/track, dolly/orbit/crane/pan, inertia, focus/DOF, shake, composition.
- **Quality/performance:** discontinuity, jitter, foot slide, snap, velocity/acceleration, contact, smoothness, visual regression, profiling, allocations, cache, worker, GPU.
- **Editor/runtime:** timeline, graph editor, dope sheet, preview, renderer/compositor, audio, project serialization, browser workloads.

## Peta awal source untuk pemeriksaan

Daftar ini adalah titik awal audit, bukan bukti kematangan. Ikuti setiap fungsi ke caller produksi dan validasi perilaku.

| Area | Source awal yang ditemukan |
|---|---|
| Contract / migration / validation | `core/aetheria-motion/src/contract.rs`: `UniversalMotionDoc`, `migrate_universal_motion_json`, `validate_universal_motion_doc`; domains: Rig/Object/Camera/Html2d/Svg/Text/Shape/Effects |
| Motion runtime | `core/aetheria-motion/src/runtime.rs`: `UniversalMotionRuntime::with_builtin_evaluators`, `evaluate_frame`, `evaluate_frame_with_cache`; engine bridge: `core/aetheria-engine/src/studio/universal_interpreter.rs` |
| Interpolation / effects | `core/aetheria-motion/src/interpolation.rs`, `effects.rs`, `visual_effects.rs`, `overlay.rs` |
| Rig scene / rendering | `core/aetheria-rig/src/scene.rs`: `eval_actor_pose_public`, `eval_actor_pose_at`, render functions, `evaluate_projected_joints` |
| IK / constraints | `core/aetheria-rig/src/ik.rs`: `solve_two_bone_ik`, `solve_ccd_ik_chain`, `apply_ground_lock`; `skeleton.rs`; `constraints.rs` |
| Retargeting | `core/aetheria-rig/src/bvh.rs`, `bvh_retarget.rs` |
| Rigid physics / bake | `core/aetheria-rig/src/rigid_body.rs`, `bake.rs`, `scene_physics.rs`, `studio/physics_bridge.rs` |
| Cloth / springs | `core/aetheria-rig/src/cloth_sim.rs`, `angular_spring.rs`, `vrm_spring.rs` |
| Camera | `core/aetheria-rig/src/camera.rs`, `camera_fit.rs`, rig `scene.rs`; Universal camera evaluator in `aetheria-motion/src/runtime.rs` |
| Audio / face | `core/aetheria-rig/src/lipsync.rs`, `face_atlas.rs`, `gltf_skinning.rs`, rig `scene.rs`; browser audio components under `apps/src/components/studio/` |
| Browser authoring | `apps/src/components/studio/RigMannequinModal.tsx`, `rigMannequinUtils.ts`, `HtmlMotionPlayer.tsx`, `HtmlFilmStage.tsx`, `htmlStageBridge.ts` |
| Benchmarks | `benchmarks/universal-motion-suite/`; `core/aetheria-rig/tests/m6_visual_regression.rs`, `physics_gate.rs`; `e2e/stage-playback-perf.spec.ts` |

**Initial audit hypotheses to verify, not final classifications:** listed IK source shows two-bone/CCD; no dedicated full-body IK/FABRIK path was identified in initial inventory. `UniversalDomain` lacks explicit Audio/Facial domains while lip sync and face rendering exist in rig integration. Existing motion benchmark evidence does not by itself prove animator-reviewed naturalness or broad multi-character browser performance.

## Metode bukti

Untuk setiap kapabilitas ikuti definisi, caller produksi, data flow, konfigurasi, test, visual/runtime demonstration, dan profil bila relevan. Gunakan `rg`, `git grep`, test discovery, serta source inspection. Bedakan test fixture/mock dari runtime behavior. Catat commit dan keadaan worktree.

| Klasifikasi | Syarat bukti |
|---|---|
| Production-ready | terintegrasi, jalur produksi dipakai, perilaku dan failure divalidasi, batas diketahui |
| Implemented but limited | dipakai tetapi batas kapabilitas terukur |
| Partial | hanya sebagian jalur/fitur terhubung |
| Missing | tidak ada implementasi usable |
| Unverified | source ada, tetapi caller/runtime behavior belum dibuktikan |

Jangan klasifikasikan production-ready dari nama file, tipe, interface, atau unit test saja.

## Deliverable audit

Isi `docs/audit/CHARACTER-MOTION-ENGINE-AUDIT.md`:

1. Commit, status worktree, metode dan perintah verifikasi.
2. Arsitektur aktual + diagram alur data/runtime.
3. Matriks kapabilitas per domain: klasifikasi, bukti `path:function`, caller, test/runtime evidence, gap.
4. Sistem yang dipakai, duplikat/obsolete, masalah integrasi.
5. Batas teknis, artistik, performa, kompatibilitas.
6. Kematangan teknis (%) dan kualitas artistik (penilaian terpisah); definisikan rubrik dan evidence, atau tandai belum terukur.
7. Roadmap berprioritas dan dependensi, dipilih dari bukti.

## Acceptance

- [ ] Semua area inspeksi tercakup, termasuk hasil negatif.
- [ ] Setiap klaim fitur menunjuk fungsi dan caller atau menjelaskan caller belum ditemukan.
- [ ] Test yang hanya membuktikan unit/mock diberi label.
- [ ] Maturity score memakai rubrik transparan; kualitas artistik tidak disamakan dengan coverage teknis.
- [ ] Roadmap tidak menggandakan solver/runtime.
- [ ] Tidak ada perubahan kode fitur pada fase audit.

## Checklist

- [ ] Catat HEAD, status, target platform, gate baseline.
- [ ] Telusuri kontrak Universal Motion sampai runtime/render.
- [ ] Telusuri rig, physics, audio, camera, editor dan serialization.
- [ ] Cari implementasi dan caller untuk daftar character motion.
- [ ] Jalankan test relevan; catat perintah/output, jangan klaim yang tak dijalankan.
- [ ] Kumpulkan render/frame dan profiling yang memang tersedia.
- [ ] Tulis audit, bukti, gap, scoring rubric, prioritas.
- [ ] Review audit sebelum merancang Fase 1.
