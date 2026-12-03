# CHARACTER-MOTION-ENGINE-AUDIT — Audit Mendalam Source Code (`gerak/FASE-0`)

> **Commit Baseline:** `607e2af` (+ perbaikan lokal K1/K2 pada `sculpt25d.rs` dan `character_blueprint.rs`)
> **Platform Target:** Windows-first (Rust Edition 2021, Rapier3D, wgpu, Axum + React 19 / HTML5 `window.AM`)
> **Metode:** Inspeksi langsung source code (`core/aetheria-motion`, `core/aetheria-rig`, `core/aetheria-engine`, `apps/src/`), penelusuran caller, serta eksekusi uji terarah. Sesuai Fase 0, rubrik kematangan teknis dan batas artistik dipisahkan secara eksplisit.

---

## 1. Ringkasan Arsitektur & Alur Data Aktual

```text
Universal Motion JSON / RigFilmSpec / StudioComposition
   ├── aetheria-motion (pure CPU, domain-agnostic)
   │     ├── contract.rs       -> validasi + migrasi v1 (Rig/Object/Camera/Html2d/Svg/Text/Shape/Effects)
   │     ├── runtime.rs        -> UniversalMotionRuntime::with_builtin_evaluators
   │     ├── interpolation.rs  -> Penner/anime Bezier, Catmull-Rom, arc-length, SLERP
   │     ├── overlay.rs        -> LayerStage (Base..SecondarySpring), Override/Additive
   │     ├── interaction.rs    -> AnchorKind, InteractionActionKind, acyclic AttachmentGraph
   │     └── effects.rs        -> 21 komposabel VFX + LRU PrefixCache
   ├── aetheria-engine/studio/universal_interpreter.rs
   │     ├── Rig / Object / Camera -> aetheria-rig (`RigScene`) -> headless `wgpu` + FFmpeg
   │     └── Html2d/Svg/Text/Shape/Effects -> `film.json` + `index.html` + `window.AM` (CDP + FFmpeg)
   └── apps/src/components/studio/
         ├── timeline/motionCurveMath.ts -> F-Curves, NLA, Property Drivers
         ├── Timeline.tsx / MotionEditorSuite.tsx -> editing NexusVideoProps (`useStudioStore.ts`)
         └── rigMannequinUtils.ts -> Rig Studio manual pose & attachment spec
```

---

## 2. Matriks Kapabilitas Per Domain (`gerak` Fase 1–11)

Klasifikasi: **Production-ready** · **Implemented but limited** · **Partial** · **Unverified** · **Missing**.

| Area | Status | Bukti File & Simbol Terverifikasi | Test / Runtime Evidence | Gap Konkret |
|---|---|---|---|---|
| **Contract & Runtime Universal** | Production-ready | `aetheria-motion/src/contract.rs`, `runtime.rs`, `studio/universal_interpreter.rs:97` | `cargo test -p aetheria-motion`: **15/15 passed** (`13` unit + `2` integration) | `UniversalDomain` belum punya domain Audio/Facial mandiri (ditangani di `aetheria-rig` + `film_audio.rs`) |
| **Locomotion & Pose Blending** | Implemented but limited | `procedural_locomotion.rs:26` (`apply_locomotion_pose`), `procedural.rs:16`, `animation_state.rs:93` (`AnimationState`), `overlay.rs:49` (`MotionLayer`) | `p24_character_pipeline` & `aetheria-rig --lib` lulus | Motion matching / retime time-map lokal `f(output_time)` & profil kepribadian gerak (`MotionPersonalitySpec`) belum terpadu |
| **Mocap / Clip Retargeting** | Implemented but limited | `bvh.rs:40`, `bvh_retarget.rs:42,135` (CMU/Mixamo + XSens), `gltf_clip_retarget.rs:19`, `marker_solver.rs:24`, `spine_importer.rs` (feature `spine-importer`) | `cargo test -p aetheria-rig --features spine-importer` (`22/22` termasuk BVH, glTF CubicSpline, Spine JSON) | **Tidak ada importer FBX**; belum ada cleanup UI umum |
| **IK, Constraints & Deformasi** | Production-ready | `ik.rs:42` (`solve_two_bone_ik`), `ik.rs:92` (`apply_ground_lock`), `ik.rs:130` (`solve_ccd_ik_chain`), `constraints.rs:73` (7 constraint + cycle guard), `gltf_skinning.rs`, `sculpt25d.rs:149`, `character_blueprint.rs` | Unit tests `ik`, `sculpt25d`, `character_blueprint` (`6/6`), `m5_creative_blueprint` (`2/2`), `p24_character_pipeline` (`3/3`) lulus | **Tidak ada solver FABRIK khusus** (memakai analytic 2-bone IK + multi-bone CCD IK) |
| **Secondary Motion & Spring** | Production-ready | `angular_spring.rs:19` (stateless Backward Euler), `vrm_spring.rs:30` (VRM 0/1 SpringBone), `cloth_sim.rs:24` | `p24_character_pipeline`, `m5_creative_blueprint` lulus | Bake playback browser skala multi-karakter belum diprofilkan pada beban tinggi di laporan terpisah |
| **Rigid Physics & Bake** | Production-ready | `rigid_body.rs:23-66` (Rapier3D), `bake.rs:46` (`PhysicsBake`), `physics_intent.rs:33` | `physics_intent` & Rapier deterministic tests | Integrasi penuh active-ragdoll interaktif tetap dibatasi agar tidak memindahkan karakter diam |
| **Facial, Emotion & Lip-Sync** | Implemented but limited | `face_atlas.rs:12-42` (39 ekspresi + 8 `Viseme`), `lipsync.rs:7-31` (RMS/formant WAV), `gltf_retarg_ext.rs:15`, `scene.rs:340` (`apply_vo_talk_overlay`) | `film_audio` emits `.levels.json`/`.words.json`; `p24_character_pipeline` verifikasi 8 ekspresi | Lip-sync mengandalkan energi RMS/`levels.json` & heuristic formant WAV, bukan pengenal fonem penuh untuk semua bahasa |
| **Kamera Sinematik** | Production-ready | `camera.rs:9-69` (`Camera3D`, ease fcurve), `camera_fit.rs:12` (`WorldAabb` 8-corner fit) | `camera_fit` unit test + `m5` + `p24` render lulus | Fokus artistik/tasteful framing tetap memerlukan tinjauan visual render |
| **Authoring & Retiming UI** | **Partial** | `motionCurveMath.ts:143,204,231,344`, `MotionEditorSuite.tsx:40`, `Timeline.tsx:33`, `rigMannequinUtils.ts:26` | Vitest suite (`motionCurveMath.test.ts` + frontend) | `evaluateNexusMotionOverridesAt` (`motionCurveMath.ts:394-403`) mengabaikan `evaluateNlaStripsAt` (`scale`/`repeat`/`weight`/`phase`); kurva Composition Editor terpisah dari pose tulang `RigScene` |
| **Interaksi Multi-Karakter** | **Partial** | `aetheria-motion/src/interaction.rs:48` (`InteractionEvent`, `AttachmentEdge`), `scene.rs` (eval per actor) | Unit test acyclic attachment & transfer | Belum ada helper koreografi/validasi sinkronisasi multi-aktor (handshake / give-receive antar aktor + toleransi jangkauan) |
| **QA Teknis Motion** | Production-ready | `qa.rs:21-80` (`RigQaReport`), `motion_qa.rs:21-80` (`MotionKinematicsQa`), `mesh_deform_qa.rs:20-74` | Teruji di `p24_character_pipeline` | Evaluasi artistik (naturalness, timing weight) tetap berlabel tinjauan visual/human review |

---

## 3. Rubrik Kematangan & Prioritas Penutupan Gap (Fase 1–11)

- **Teknis vs Artistik:** Kelulusan unit/integration test membuktikan konsistensi matematis, pencegahan NaN/escape/siklus, determinisme bit-exact, dan ikatan kontrak. Kualitas artistik dinilai secara terpisah dari hasil render aktual (turntable / sequence review), bukan disamakan dengan lulusnya tes.
- **Prioritas Pekerjaan Kecil Terukur (Langkah Berikutnya):**
  1. **G1 — Sinkronisasi Retiming & NLA Authoring:** Sambungkan `evaluateNlaStripsAt` ke `evaluateNexusMotionOverridesAt` (`apps/src/components/studio/timeline/motionCurveMath.ts`) agar `scale`, `repeat`, `weight`, `blendMode`, dan `phase` NLA Strip aktif di Stage preview, serta tambahkan helper `retime_monotonic_time` di `core/aetheria-motion` + tes deterministik.
  2. **G2 — Motion Personality & Multi-Actor Interaction Validator:** Tambahkan `MotionPersonalitySpec` terstruktur (`cadenceScale`, `strideScale`, `posturePitchDeg`, `gestureAmplitude`, `secondaryIntensity`) + helper `evaluate_partner_handoff` di `aetheria-motion` / `aetheria-rig` agar aksi yang sama dengan 2 profil kepribadian maupun transfer prop 2 aktor tervalidasi deterministik tanpa menduplikasi solver.
  3. **G3 — Laporan Implementasi & Verifikasi:** Rangkum bukti verifikasi ke [`docs/audit/CHARACTER-MOTION-ENGINE-IMPLEMENTATION-REPORT.md`](CHARACTER-MOTION-ENGINE-IMPLEMENTATION-REPORT.md).
