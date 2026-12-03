# Aetheria Motion Engine Architecture (Reuse-First & Capability-Driven)

> **Status:** Fase 1 Implemented (`SpecializedEngineRegistry` di `core/aetheria-engine/src/studio/motion_registry.rs`)  
> **Posisi dalam Sistem:** Sub-arsitektur pelaksana dari `docs/architecture/UNIFIED-MOTION-ORCHESTRATION.md`. Tidak ada runtime kedua.

---

## 1. Batasan 3-Tier Runtime (Browser vs Rust/Sidecar Worker vs Optional Remote/Model)

| Tier | Eksekutor Nyata | Tanggung Jawab | Aturan Keamanan & Resource |
| :--- | :--- | :--- | :--- |
| **Tier 1 — Browser Runtime** | `aetheria-motion.js`, `aetheria-stage.js`, `aetheria-tracks.js`, `aetheria-shapes-text.js`, `story-camera.js` | Scrubbing timeline deterministik, DOM/CSS/SVG/Canvas/WebGL2 motion graphics, camera rig playback | Zero blocking main thread; zero external CDN wajib |
| **Tier 2 — Native Rust Engine & Local Worker** | `aetheria-motion` + `aetheria-rig` + `aetheria-engine` (`studio::*`) + `core/ref_extractor/marker_tracker.py` | Procedural locomotion, 2-bone IK, BVH/glTF retargeting, Rapier3D physics bake, WAV formant lip-sync, VRM SpringBone, XPBD cloth, headless CDP + FFmpeg | Workspace path isolation (`contains_path` / `resolve_isolated_path`); frame/particle bounds (`MAX_CLOTH_PARTICLES`, `MAX_DOC_ENTITIES`) |
| **Tier 3 — Optional Model / Remote Adapter** | Belum teraktifkannya `engine.video_pose_3d` (`EngineReadiness::Unavailable`) | Monocular ML 3D pose/mesh recovery (mis. MediaPipe/WHAM sidecar) | Dilarang mengunduh model tanpa persetujuan eksplisit; lisensi weight non-commercial terpisah dari core komersial |

---

## 2. Aliran Penemuan & Eksekusi Berbasis Capability

```text
LLM / Storyboard / Tool Intent
   │
   ▼
SpecializedEngineRegistry (`core/aetheria-engine/src/studio/motion_registry.rs`)
   ├─ query_capabilities([...]) -> cek Readiness (`ProductionReady` | `ImplementedLimited` | reject `Stub`/`Unavailable` via `[PERIKSA]`)
   ├─ resolve depends_on -> topological sort DAG (mis. BallisticTrajectory -> RigidBodyPhysics; TwoBoneIk -> Locomotion)
   └─ declare ownership_targets -> cegah tabrakan joint/transform antar engine
   │
   ▼
Canonical Contract (`aetheria.universal-motion/v1` — `core/aetheria-motion/src/contract.rs`)
   │
   ▼
Existing Specialized Solvers (`aetheria-rig` / `aetheria-motion` / `apps/public/script`)
```

---

## 3. Daftar Engine Terdaftar (`motion_registry.rs`)

1. `engine.locomotion` (`Locomotion`, `GaitBlending`) -> `aetheria_rig::procedural_locomotion` (`ProductionReady`)
2. `engine.ik` (`TwoBoneIk`, `FootLock`, `CcdIk`) -> `aetheria_rig::{ik, constraints}` (`ProductionReady`)
3. `engine.physics_rapier` (`RigidBodyPhysics`, `BallisticTrajectory`) -> `studio::physics_bridge` + `aetheria_rig::physics_intent` (`ProductionReady`)
4. `engine.mocap_retarget` (`BvhRetarget`, `GltfRetarget`, `MocapCleanup`) -> `aetheria_rig::{bvh_retarget, gltf_clip_retarget, motion_qa}` + `marker_tracker.py` (`ImplementedLimited`)
5. `engine.vrm_spring` (`SpringSecondary`) -> `aetheria_rig::{vrm_spring, angular_spring}` (`ImplementedLimited`)
6. `engine.cloth_sim` (`ClothDeform`) -> `aetheria_rig::cloth_sim` (`ImplementedLimited`)
7. `engine.facial_lipsync` (`FacialExpression`, `LipSync`) -> `aetheria_rig::{lipsync, face_atlas, character_head}` (`ProductionReady`)
8. `engine.interaction_graph` (`AttachmentHandoff`) -> `aetheria_motion::interaction` (`ProductionReady`)
9. `engine.camera_3d` (`CameraTracking`) -> `aetheria_motion::runtime::CameraDomainEvaluator` + `aetheria_rig::camera_fit` (`ProductionReady`)
10. `engine.html_am` (`MotionGraphicsHtml`, `KineticTypography`) -> `aetheria_motion::runtime::Motion2dDomainEvaluator` + `apps/public/script/aetheria-*` (`ProductionReady`)
11. `engine.effects_cpu` (`ParticleWind`) -> `aetheria_motion::{effects, visual_effects}` (`ProductionReady`)
12. `engine.video_pose_3d` (`VideoPoseEstimation3d`) -> adapter sidecar opsional (`Unavailable` — ditolak dengan `[PERIKSA]`)
