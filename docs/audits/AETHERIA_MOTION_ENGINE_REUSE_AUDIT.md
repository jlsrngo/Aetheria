# Aetheria Motion Engine Reuse Audit (`motion-engine` Fase 0)

> **Tanggal Audit:** 2026-12-03 | **Sumber Kode:** `core/aetheria-motion`, `core/aetheria-rig`, `core/aetheria-engine`, `core/ref_extractor`, `apps/public/script`  
> **Tujuan:** Memetakan komponen motion yang benar-benar ada di repo sebelum menambah fitur, memastikan zero duplicate runtime, dan mengunci batasan lisensi/kesiapan aktual (`docs/architecture/motion-engine/01-RESEARCH-AND-REFERENCES.md`–`03-IMPLEMENTATION-AND-GATES.md`).

---

## 1. Inventaris Komponen Nyata di Repository

| Area | Modul / File Aktual | Fungsi Nyata yang Sudah Berjalan | Status Integrasi |
| :--- | :--- | :--- | :--- |
| **Universal Contract & Runtime** | `core/aetheria-motion/src/contract.rs`, `runtime.rs`, `overlay.rs`, `interaction.rs`, `interpolation.rs`, `registry.rs`, `effects.rs` | `aetheria.universal-motion/v1`, `UniversalMotionRuntime` (`Rig`, `Object`, `Camera`, `Html2d`, `Svg`, `Text`, `Shape`, `Effects`), layer stack (`Base`/`Additive`/`Override`), handoff & `AttachmentGraph`, bezier/Catmull-Rom/SLERP. | **ProductionReady** (`universal_motion` tool + `universal_interpreter.rs`) |
| **Procedural Locomotion & Rig Pose** | `core/aetheria-rig/src/procedural_locomotion.rs`, `procedural.rs`, `motion.rs`, `control_rig.rs` | Gait `walk`/`run`/`sneak` dengan `shoe_ground_ankle_y`, stride coupling, flight phase pada `run`, `S-curve` spine wave. | **ProductionReady** (`rig_bridge` + `RigScene`) |
| **IK & Constraints** | `core/aetheria-rig/src/ik.rs`, `constraints.rs`, `limb_ik` via `character_limbs.rs` | Analytic 2-bone IK (`solve_two_bone_ik` + pole vector), constraint stack (`CopyLocation`, `CopyRotation`, `LimitLocation`, `LimitRotation`, `TrackTo`, `Floor`, `FollowPath`). | **ProductionReady** (`aetheria-rig`) |
| **Physics & Ballistics** | `core/aetheria-rig/src/rigid_body.rs`, `physics_intent.rs`, `bake.rs`, `core/aetheria-engine/src/studio/physics_bridge.rs` | Narrow declarative `physics_intent`, Rapier3D fixed-step bake cache, impulse, contact records, penolakan `[PERIKSA]` untuk field kurva/frame manual. | **ProductionReady** (`physics_intent` tool + `/api/studio/physics/*`) |
| **Mocap & Retargeting** | `core/aetheria-rig/src/bvh.rs`, `bvh_retarget.rs`, `gltf_clip_retarget.rs`, `marker_solver.rs`, `motion_qa.rs`, `core/ref_extractor/marker_tracker.py` | BVH XSens/100STYLE & CMU mapping, leg-proportion scaling, T-pose frame-0 skip, stance contact pin, pelvis grounding, Catmull-Rom sampling; glTF retarget; 13-marker pyramidal LK optical flow Python tracker. | **ImplementedLimited** (manual/marker-seeded; tanpa ML monocular 3D pose estimator terbundel) |
| **Secondary Motion & Cloth** | `core/aetheria-rig/src/vrm_spring.rs`, `angular_spring.rs`, `spring.rs`, `cloth_sim.rs` | VRM 0.x/1.0 SpringBone chains + sphere/capsule colliders, XPBD cloth (`distance`/`bending`, `self_collision`, gust wind). | **ImplementedLimited** (`cloth_sim` belum punya shear constraint eksplisit — ditangani di audit/refinement `mesh-avatar-chiffon`) |
| **Facial & Lip-Sync** | `core/aetheria-rig/src/lipsync.rs`, `face_atlas.rs`, `character_head.rs` | Deterministic RIFF/WAVE parser (8/16/24-bit PCM & 32-bit float) + Peterson-Barney formant/RMS viseme analyzer (`A/I/U/E/O/M/F`), blendshape/atlas expressions. | **ProductionReady** (audio-driven WAV, 0 external AI model) |
| **Browser Motion Graphics & Camera** | `apps/public/script/aetheria-motion.js`, `aetheria-tracks.js`, `aetheria-behaviors.js`, `aetheria-shapes-text.js`, `aetheria-stage.js`, `story-core.js`, `story-camera.js`, `core/aetheria-engine/src/studio/builtin_runtime.rs` | Runtime DOM/CSS/Canvas/SVG/Three.js deterministik di-inject otomatis lewat `studio/motion.rs` + `film_static_server.rs` ke headless Chromium CDP + FFmpeg export. | **ProductionReady** |
| **3D Video Pose Estimation (ML Sidecar)** | — (belum ada model terintegrasi; hanya konsep adapter di `docs/architecture/motion-engine/01-RESEARCH-AND-REFERENCES.md`) | Monocular 3D human mesh/pose recovery (WHAM/GVHMR/SMPL-X atau MediaPipe sidecar). | **Unavailable** (non-commercial weight license & VRAM gate; wajib opt-in adapter terpisah) |

---

## 2. Keputusan Reuse vs Build-New vs Reject

1. **Reuse Canonical Format (`aetheria.universal-motion/v1`)** — Tidak membuat format JSON motion baru. Kebutuhan schema `motion-engine` (`skeleton_profile`, `fps`, `duration`, `contacts`, provenance) dipenuhi dengan memperluas `aetheria-motion/src/contract.rs` secara backward-compatible melalui optional typed extensions.
2. **Reuse Pure-Rust Kinematic/Physics/LipSync Core** — Seluruh solver yang sudah teruji (`procedural_locomotion.rs`, `ik.rs`, `bvh_retarget.rs`, `physics_intent.rs`, `lipsync.rs`, `vrm_spring.rs`) diposisikan sebagai **Specialized Engines** yang didaftarkan di `core/aetheria-engine/src/studio/motion_registry.rs`.
3. **Quarantine External ML Video-to-Motion (`VideoPoseEstimation3d`)** — Ditandai jujur sebagai `EngineReadiness::Unavailable` di `motion_registry.rs` dengan catatan lisensi (GVHMR/SMPL-X non-commercial) sehingga LLM/Orchestrator tidak pernah mengklaim fitur itu aktif, dan secara default memakai jalur legal-safe `marker_tracker.py` + `bvh_retarget.rs` bila user mengunggah video/BVH.

---

## 3. Gap Tersisa Pasca Fase 0–1 `motion-engine`

- Eksekusi koordinasi antar-engine pada aktor yang sama (konflik keyframe vs IK vs physics vs mocap) memerlukan `MotionConflictCoordinator` (`unified-motion` Fase 2).
- Seleksi engine berbasis intent adegan (`Required`/`Optional`/`Irrelevant`/`Unavailable`) memerlukan `IntelligentFeatureSelector` (`unified-motion` Fase 3).
- Integrasi ke satu entrypoint eksekusi/cache/QC memerlukan `UnifiedMotionOrchestrator` (`unified-motion` Fase 4–6).
