# FASE 2 — Unified Contract Extensions & Motion Conflict Coordinator

> **Status:** Implemented (`core/aetheria-motion/src/{contract.rs,coordinator.rs}` — `cargo test -p aetheria-motion`: 15 unit + 2 integration passed, 0 failed; `motion_adapter`: 2 passed, 0 failed)  
> **Ketergantungan:** Fase 1 (`motion_registry`)  
> **Target Crate:** `core/aetheria-motion` & `core/aetheria-rig`

## 1. Tujuan & Definisi Selesai

Memperkaya `UniversalMotionDoc` (`aetheria.universal-motion/v1`) dengan **typed extension payloads** yang tervalidasi ketat untuk kebutuhan khusus (`rig`, `physics`, `facial`, `mocap`, `secondary`, `cameraTracking`, `mographSync`) sambil membangun **Motion Conflict & Ownership Coordinator** yang menjamin tidak ada dua engine menimpa transform atau tulang yang sama secara serampangan.

## 2. Desain Kontrak Extension (Tetap Satu Kontrak Utama)

Pertahankan `core/aetheria-motion/src/contract.rs` sebagai root `UniversalMotionDoc` (dilarang membuat `v2` paralel terpisah yang memutus kompatibilitas). Tambahkan extension opsional terstruktur per entitas/adegan:
- `MotionExtensionsSpec`:
  - `rig_profile`: `Option<RigExtensionSpec>` (`actorRigRef`, `controlRigLayerMode`, `personality`)
  - `physics`: `Option<PhysicsExtensionSpec>` (`bodies`, `impulses`, `constraints`, `collisionLayer`, `mode: PropOnly | Ballistic | RagdollSegment`)
  - `mocap`: `Option<MocapExtensionSpec>` (`sourcePath`, `stabilizeLrSwaps`, `footLockHysteresis`, `additiveLayerWeight`)
  - `facial`: `Option<FacialExtensionSpec>` (`expression`, `blinkAuto`, `gazeTargetId`, `lipsyncClipId` / `.levels.json`)
  - `secondary`: `Option<SecondaryExtensionSpec>` (`vrmSpringScale`, `clothWind`, `angularSpringDamping`)
  - `camera_tracking`: `Option<CameraTrackingExtensionSpec>` (`followTargetId`, `framing`, `leadSec`, `axis180Deg`)

## 3. Aturan Koordinasi Konflik (`core/aetheria-motion/src/coordinator.rs` / `overlay.rs`)

Koordinator mengecek rencana eksekusi & kepemilikan sebelum runtime berjalan:
1. **Exclusive Base Kinematics Window:** pada rentang waktu yang sama dan joint group yang sama (mis. kaki/tulang belakang), `MocapRetarget`, `ProceduralLocomotion`, dan `KeyframeReplace` tidak boleh sama-sama mengklaim `Override` tanpa aturan blend (`Additive` weight atau `blendWindowSec`).
2. **IK vs Physics Arbitration:** jika objek bertipe `AttachmentGraph::Carry`, status `Carry` mendahului `RapierPhysics` hingga `Release` atau `Drop` terjadi; `FootIK` aktif menapak lantai hanya saat phase kaki bertumpu (`stance`), dilepas saat `Ballistic/Airborne`.
3. **Ordering Deterministik (DAG):**
   `BasePose (Mocap / Locomotion / Keys) -> AdditivePersonality/BodyLanguage -> PhysicsSim (free props / ballistic root) -> Attachment/ContactIK -> SecondarySpring/Cloth -> Facial/LipSync -> CameraTracking -> Html2d/EffectsComposite`.

## 4. Acceptance Criteria & Pengujian

- Konflik dua sumber `Override` tanpa aturan blend pada sendi sama ditolak deterministik dengan pesan `[PERIKSA]` dan rekomendasi resolusi.
- Prop yang di-`Grab` -> dibawa jalan -> di-`Release` ke simulasi `RapierPhysics` tidak mengalami teleportasi atau double-transform.
- `cargo test -p aetheria-motion` & `cargo test -p aetheria-rig` lulus `0 failed`.
