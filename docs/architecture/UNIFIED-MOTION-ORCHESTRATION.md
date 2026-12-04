# Spesifikasi Arsitektur — Unified Motion Orchestration & Intelligent Feature Selection

> **Rujukan Audit Baseline:** [`UNIFIED-MOTION-ORCHESTRATION-AUDIT.md`](../audit/UNIFIED-MOTION-ORCHESTRATION-AUDIT.md)  
> **Indeks Eksekusi Bertahap:** [`docs/architecture/unified-motion/README.md`](unified-motion/README.md)  
> **Status Dokumen:** **Spesifikasi Target & Implementasi Bertahap** (Fase 1–6 terimplementasi pada `motion_registry.rs`, `feature_selector.rs`, `motion_orchestrator.rs`, `coordinator.rs`, dan `motion_adapter.rs`; lihat [`UNIFIED-MOTION-IMPLEMENTATION-REPORT.md`](../audit/UNIFIED-MOTION-IMPLEMENTATION-REPORT.md) & [`DOCS-IMPLEMENTATION-UPSTREAM-AUDIT-2026-12-04.md`](../audit/DOCS-IMPLEMENTATION-UPSTREAM-AUDIT-2026-12-04.md)).

---

## 1. Tujuan & Prinsip Utama

Membangun satu pusat orkestrasi di Aetheria agar LLM dapat memahami kebutuhan gerak setiap adegan, memilih hanya fitur/engine motion yang relevan secara cerdas, mengombinasikannya secara terkoordinasi melalui **satu Universal Motion Contract**, dan menyinkronkan hasilnya ke satu timeline, preview browser-first, evaluasi QC, dan export akhir.

**Prinsip arsitektur yang wajib dijaga:**
1. **LLM menentukan APA (`WHAT`), Aetheria menentukan ENGINE & CARA (`HOW`).**
2. **Satu pipeline orkestrasi utama:** `produce_video`, `rig_studio`, `physics_intent`, `universal_motion`, `ShotSchema`, dan `motion-capture` menjadi *specialized engines/adapters* di bawah orkestrator tunggal—bukan jalur independen yang saling bersaing.
3. **Satu kontrak gerak utama:** [`aetheria.universal-motion/v1`](gerak/UNIVERSAL-MOTION-SPEC.md) tetap menjadi satu-satunya kontrak inti, diperkaya dengan *typed domain extensions* tanpa memaksa seluruh state internal solver masuk ke satu JSON monolitik.
4. **Preserve & Extend:** Pertahankan sepenuhnya audio engine [`core/voicebox/`](../../core/voicebox/) + [`ffmpeg_pipeline.rs`](../../core/aetheria-engine/src/studio/ffmpeg_pipeline.rs), [`aetheria-motion`](../../core/aetheria-motion/), [`aetheria-rig`](../../core/aetheria-rig/), serta HTML5/`window.AM` browser-first engine (tanpa Remotion, tanpa motion runtime kedua).

---

## 2. Arsitektur Tingkat Tinggi

```text
Prompt / Deskripsi Adegan LLM (Action, Entities, Condition, Emotion, Camera, Physics)
   │
   ▼
[1. Unified Motion Orchestrator]  (satu entry utama di aetheria-engine + adapter tool AI)
   ├──► [2. Intelligent Feature Selector]
   │       └─ memilih minimal set fitur: Wajib | Opsional | Tidak Relevan | Tidak Tersedia
   ├──► [3. Specialized Engine Registry (Capability-Based)]
   │       └─ discovery engine nyata (`RigScene`, `Locomotion`, `IK`, `RapierPhysics`,
   │          `MocapRetarget`, `VrmSpring/Cloth`, `Facial/LipSync`, `Camera3D`, `Html2d/AM`)
   ├──► [4. Motion Conflict & Ownership Coordinator]
   │       └─ resolusi ownership joint/transform, blend priority, constraint DAG, physics vs IK
   │
   ▼
[5. Universal Motion Contract v1 + Typed Domain Extensions]
   │   (`Object`, `Camera`, `Rig`, `Html2d`, `Svg`, `Text`, `Shape`, `Effects` + extensions)
   ├──► Adapter Evaluasi -> UniversalMotionRuntime + RigScene (wgpu) + HtmlStage (window.AM)
   ├──► Sinkronisasi     -> FilmTimeline / ShotSchema / Scene Clock / Audio LipSync
   └──► Verifikasi       -> Film QC 4-Level + Partial Render Cache + FFmpeg Export
```

---

## 3. Komponen Inti yang Ditetapkan

### A. Unified Motion Orchestrator
Menjadi koordinator tunggal yang menerima `SceneMotionIntent` dari AI Chat / Pre-Production / Shot Editor, menjalankan Feature Selector, mengkueri Specialized Engine Registry, menyusun DAG eksekusi + dependensi (mis. `Mocap Cleanup -> Retarget -> Pose Blend -> Two-Bone/CCD IK -> Rapier Physics -> Secondary Spring -> Camera Tracking -> Timeline Sync`), dan memproduksi output terpadu ke Preview/Timeline/Render.

### B. Intelligent Feature Selection (Seleksi Kontekstual, Bukan All-In)
Sistem mengklasifikasikan setiap kapabilitas motion menjadi **4 status**: `Required`, `Optional`, `Irrelevant`, atau `Unavailable` agar tidak memanggil solver yang memicu beban atau konflik gerak:

| Kebutuhan Adegan (Intent) | Fitur Wajib (`Required`) | Fitur Opsional (`Optional`) | Fitur Dihindari (`Irrelevant`) |
|---|---|---|---|
| **Berjalan** | `locomotion`, `gait_blending`, `foot_ik`, `secondary_spring` | `camera_tracking`, `ground_contact` | `rigid_physics_ragdoll`, `facial_lipsync` |
| **Berlari lalu melompat & mendarat** | `locomotion`, `trajectory_prediction`, `ik`, `rigid_physics_ballistic`, `landing_recovery` | `cloth_sim`, `motion_blur` | `dialogue_lipsync`, `kinetic_typography` |
| **Dua karakter berinteraksi** | `multi_actor_choreography`, `interaction_graph`, `contact_ik`, `collision_avoidance` | `partner_handoff`, `gaze` | `single_actor_turntable` |
| **Dialog emosional** | `facial_expression`, `gaze`, `blinking`, `lipsync_levels`, `body_language_overlay` | `secondary_hair_spring`, `camera_closeup` | `locomotion_sprint`, `rigid_physics` |
| **Rambut & pakaian bergerak** | `secondary_spring`, `cloth_sim` (angin/drag), `mesh_deform` | `wind_particles` (`window.AM`) | `bvh_mocap` |
| **Kamera mengikuti karakter** | `camera_tracking`, `camera_3d_path`, `camera_fit_framing` | `depth_of_field`, `shake` | `static_locked_camera` |
| **Gerakan dari mocap** | `mocap_extract_or_bvh`, `skeleton_retarget`, `lr_swap_cleanup`, `hysteresis_foot_lock` | `additive_override_layer` | `procedural_walk_override` |
| **Motion graphics + karakter** | `html2d_svg_text_shape`, `path_or_easing`, `masking_effects`, `rig_actor_composite` | `beat_audio_sync` | `full_body_ragdoll` |

### C. Unified Motion Contract (`aetheria.universal-motion/v1` + Typed Extensions)
Kontrak dasar `UniversalMotionDoc` (`aetheria-motion/src/contract.rs`) dipertahankan sebagai inti lintasan timeline, transformasi, keyframe, path/arc-length, constraints, kamera, interaksi (`InteractionEvent`/`PartnerHandoffSpec`), retiming (`retime_monotonic_time`), dan blending. Kebutuhan spesifik domain ditempatkan pada **typed extension payload** (`extensions.*`) yang dirujuk oleh entitas/shot:
- `extensions.rigRef` / `actorProfile` (`aetheria-rig` skeleton, `controlRigKeys`, custom chains, skin preset)
- `extensions.physicsSpec` (`PhysicsIntentDoc` / body mass, shape, impulses, fixed joints, collision mask)
- `extensions.mocapSpec` (`bvhPath` / `markerTrackPath`, cleanup flags, foot-lock hysteresis params)
- `extensions.facialSpec` (`expression`, `gazeTarget`, `blinkConfig`, `lipsyncAudioClipId` -> `.levels.json`)
- `extensions.secondarySpec` (`vrmSpringConfig`, `clothWindVector`, `angularSpringParams`)
- `extensions.cameraTracking` (`targetEntityId`, `framing`, `axis180Deg`, `leadOffset`)

### D. Specialized Engine Registry (Capability-Based Discovery)
Registry deterministik di backend yang mendaftarkan setiap engine dengan metadata machine-readable:
- `engineId` (mis. `engine.locomotion`, `engine.ik_solver`, `engine.rapier_physics`, `engine.bvh_retarget`, `engine.vrm_spring`, `engine.cloth_sim`, `engine.facial_lipsync`, `engine.camera_3d`, `engine.html_am`, `engine.effects_cpu`)
- `capabilities[]`, `supportedDomains[]`, `requiredInputs[]`, `outputs[]`, `dependsOn[]`
- `implementationStatus`: `ProductionReady` | `ImplementedLimited` | `Stub` | `Unavailable` (dilarang menandai modul belum teruji sebagai `ProductionReady`)
- `jointOwnershipTags[]` & `invokeTarget` (tool/evaluator entry)

### E. Konflik Ownership & Koordinasi Gerakan
Setiap entity & joint wajib mematuhi tabel prioritas evaluasi deterministik pada satu timeline (`t`):
1. **Base Kinematics Source (eksklusif per window waktu pada 1 sendi):** `MocapRetarget` **atau** `ProceduralLocomotion` **atau** `Keyframe/ControlRig` (atau blend berbobot eksplisit `Base -> Additive Overlay`).
2. **Simulation Override:** `RapierPhysics` hanya menguasai *dynamic/free props* atau segmen ragdoll aktif; dilarang menimpa posisi kaki tertanam dari IK kecuali status ragdoll/ballistic aktif eksplisit.
3. **Contact & Target Pass:** `TwoBone/CCD IK` + `AttachmentGraph` (`grab`/`carry`/`handoff`) menyesuaikan ujung tangan/kaki di atas pose hasil step 1–2.
4. **Deformation & Secondary Pass:** `VRM SpringBone` / `AngularSpring` / `ClothSim` berjalan **setelah** pose tulang final terbentuk agar tidak memicu *feedback loop*.
5. **Facial & Lip-Sync Pass:** `FaceAtlas` + `Viseme/RMS LipSync` hanya menguasai blendshape/atlas wajah dan gaze bone.
6. **Camera & Composition Pass:** `Camera3D` / `camera_fit` membaca bounding box dunia karakter/objek final setelah step 1–5, lalu disinkronkan bersama layer HTML5/SVG/Text/Effects (`Html2d`).

### F. Workflow Adapters & 8 Skenario Uji Integrasi
Seluruh workflow (`AI Chat`, `produce_video`/HTML Motion, `rig_studio`, `universal_motion`, `mocap`, `camera/mograph`, `preview`, `timeline`, `render/export`) diarahkan ke adapter orkestrator yang sama. Penjelasan detail 8 skenario pengujian nyata disusun di [`FASE-6-INTEGRATION-TESTS-8-SKENARIO.md`](unified-motion/FASE-6-INTEGRATION-TESTS-8-SKENARIO.md).

---

## 4. Batasan Wajib

- **Browser-first tanpa Remotion**; visual HTML5/DOM/SVG tetap dieksekusi di Chromium (`window.AM`).
- **Dilarang membangun ulang Audio Engine** ([`core/voicebox/`](../../core/voicebox/) & [`ffmpeg_pipeline.rs`](../../core/aetheria-engine/src/studio/ffmpeg_pipeline.rs) tetap dipertahankan).
- **Dilarang membuat motion runtime kedua** atau skema alternatif paralel terhadap `aetheria.universal-motion/v1`.
- Fitur lama tetap berfungsi melalui **adapter**, tidak dihapus sebelum penggantinya terbukti setara dalam tes nyata.
