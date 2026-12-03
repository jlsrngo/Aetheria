# FASE 1 — Specialized Engine Registry Berbasis Capability

> **Status:** Implemented (`core/aetheria-engine/src/studio/motion_registry.rs` — `cargo test -p aetheria-engine --lib motion_registry`: 3 passed, 0 failed)  
> **Ketergantungan:** Fase 0 selesai  
> **Target Crate:** `core/aetheria-engine` (`src/studio/motion_registry.rs`) + metadata kontrak di `core/aetheria-motion`

## 1. Tujuan & Definisi Selesai

Menyediakan satu **Specialized Engine Registry** agar Orchestrator dan tool LLM dapat menemukan semua engine/solver motion nyata yang tersedia di Aetheria berdasarkan **capability**, dependensi, kompatibilitas domain, status implementasi aktual, serta aturan ownership joint/transform—bukan hardcoding `match` nama engine yang tersebar di banyak file.

## 2. File yang Disentuh

- Baru: `core/aetheria-engine/src/studio/motion_registry.rs`
- Terkait: `core/aetheria-engine/src/tool/capability.rs` (ekspose katalog engine ke LLM bila diminta via `get_project_context` / `universal_motion`)
- Terkait: `apps/src/types/universalMotion.ts` (jika perlu cerminan DTO readonly untuk inspector UI)

## 3. Desain Kontrak Registry

Setiap `SpecializedEngineDescriptor` minimal mencatat:
- `id`: ID unik (mis. `engine.locomotion`, `engine.ik`, `engine.physics_rapier`, `engine.mocap_retarget`, `engine.vrm_spring`, `engine.cloth_sim`, `engine.facial_lipsync`, `engine.interaction_graph`, `engine.camera_3d`, `engine.html_am`, `engine.effects_cpu`)
- `provides_capabilities: Vec<MotionCapabilityId>` (mis. `Locomotion`, `GaitBlending`, `TwoBoneIk`, `CcdIk`, `FootLock`, `RigidBodyPhysics`, `BallisticTrajectory`, `BvhRetarget`, `MocapCleanup`, `SpringSecondary`, `ClothDeform`, `FacialExpression`, `LipSync`, `AttachmentHandoff`, `CameraTracking`, `MotionGraphicsHtml`, `KineticTypography`, `ParticleWind`)
- `supported_domains: Vec<UniversalDomain>`
- `depends_on: Vec<MotionCapabilityId>` & `conflicts_with: Vec<MotionCapabilityId>`
- `ownership_targets: Vec<JointOrTransformTarget>`
- `readiness: EngineReadiness` (`ProductionReady` | `ImplementedLimited` | `Stub` | `Unavailable`)
- `adapter_entrypoint`: penanda deterministik modul eksekutor nyata (`rig_scene`, `physics_intent`, `universal_runtime`, `html_am_stage`, `ref_extractor`)

## 4. Acceptance Criteria & Pengujian

- Query capability (mis. `"locomotion"`, `"ballistic_physics"`, `"facial_lipsync"`) mengembalikan descriptor minimal beserta rantai dependensi terurut secara topologis.
- Engine berstatus `Stub`/`Unavailable` tidak pernah diklaim `ProductionReady` dan menghasilkan pesan penolakan terstruktur `[PERIKSA]`.
- Unit test `cargo test -p aetheria-engine --lib motion_registry` lulus `0 failed`.
