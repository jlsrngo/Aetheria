# Audit Jalur & Fitur Motion Engine (`UNIFIED-MOTION-ORCHESTRATION-AUDIT`)

> **Commit Baseline:** `d5fb992` (`HEAD`)  
> **Metode:** Inspeksi langsung source code (`core/aetheria-motion/`, `core/aetheria-rig/`, `core/aetheria-engine/`, `core/ref_extractor/`, `apps/public/script/`, `apps/src/`) tanpa mengasumsikan modul atau dokumentasi otomatis terintegrasi.  
> **Status Eksekusi:** **Audit Tahap 1 Selesai** (hanya dokumentasi di `docs/`; belum ada modifikasi kode runtime untuk Unified Orchestrator).

---

## 1. Inventaris Motion Engine & Runtime Aktual

| Engine / Runtime | Lokasi Kode Nyata | Kemampuan Terverifikasi | Jalur Eksekusi Saat Ini |
|---|---|---|---|
| **Universal Motion Engine (CPU)** | [`core/aetheria-motion/src/`](../../core/aetheria-motion/src/lib.rs) (`contract.rs`, `runtime.rs`, `interpolation.rs`, `overlay.rs`, `interaction.rs`, `effects.rs`, `visual_effects.rs`, `registry.rs`) | `UniversalMotionDoc` (`aetheria.universal-motion/v1`), `UniversalMotionRuntime::with_builtin_evaluators` (`DomainEvaluator` untuk `Object`, `Camera`, `Rig`, `Html2d`, `Svg`, `Text`, `Shape`, `Effects`), `AttachmentGraph`, `LayerStage` overlay, Penner/anime Bezier + `retime_monotonic_time`, `MotionPersonalitySpec`, `evaluate_partner_handoff` | Dipanggil oleh [`studio/universal_interpreter.rs`](../../core/aetheria-engine/src/studio/universal_interpreter.rs) & [`tool/universal_motion_tool.rs`](../../core/aetheria-engine/src/tool/universal_motion_tool.rs) |
| **3D/2.5D Rig, Kinematics & Physics (`aetheria-rig`)** | [`core/aetheria-rig/src/`](../../core/aetheria-rig/src/lib.rs) (`scene.rs`, `skeleton.rs`, `ik.rs`, `constraints.rs`, `procedural.rs`, `procedural_locomotion.rs`, `control_rig.rs`, `bvh.rs`, `bvh_retarget.rs`, `gltf_clip_retarget.rs`, `rigid_body.rs`, `physics_intent.rs`, `bake.rs`, `cloth_sim.rs`, `vrm_spring.rs`, `angular_spring.rs`, `face_atlas.rs`, `lipsync.rs`, `cutout_rig.rs`, `character_blueprint.rs`, `renderer.rs`) | `RigScene::new` + headless `wgpu` renderer (`RigRenderer`), 2-bone IK + CCD IK + ground lock, 7 constraints + cycle check, Rapier3D `PhysicsWorld`, VRM SpringBone, cloth drag/collision/wind, BVH & glTF CubicSpline retarget, Spine JSON importer (`--features spine-importer`), 39 ekspresi `face_atlas` + RMS `lipsync`, QA kinematik (`qa.rs`, `qa_channels.rs`, `motion_qa.rs`) | Dipanggil lewat [`tool/rig_studio.rs`](../../core/aetheria-engine/src/tool/rig_studio.rs), [`studio/rig_bridge/mod.rs`](../../core/aetheria-engine/src/studio/rig_bridge/mod.rs), [`tool/physics_intent_tool.rs`](../../core/aetheria-engine/src/tool/physics_intent_tool.rs), dan adapter [`motion_adapter.rs`](../../core/aetheria-rig/src/motion_adapter.rs) |
| **HTML5 / Canvas / DOM / SVG Motion Engine (`window.AM`)** | [`apps/public/script/`](../../apps/public/script/aetheria-motion.js) (`aetheria-motion.js`, `aetheria-tracks.js`, `aetheria-behaviors.js`, `aetheria-shapes-text.js`, `aetheria-stage.js`, `aetheria-post.js`, `story-core.js`, `story-camera.js`) | Deterministic `window.renderAt(t)`, particle/wind puppet (`drawWindPuppet`, `drawWindParticles`, `extractSubjectMatte`, `pixelateCanvas`), kinetic typography, shapes, vector/SVG paths, compositing & post-process | Dieksekusi di Chromium (`HtmlFilmStage.tsx` untuk preview; CDP + FFmpeg di [`html_renderer.rs`](../../core/aetheria-engine/src/studio/html_renderer.rs) untuk export) |
| **Video/Mocap Extractor (`ref_extractor`)** | [`core/ref_extractor/`](../../core/ref_extractor/marker_tracker.py) (`marker_tracker.py`, `video_to_bvh.py`, `ref_extractor.py`, `ref_camera_motion.py`, `ref_secondary_motion.py`, `ref_element_tracks.py`, `ref_motion_kinematics.py`) | Ekstraksi LK optical flow + anchor 2D, stabilisasi L/R swap (`stabilize_lr_swaps`), `video_to_bvh.py`, [`marker_solver.rs`](../../core/aetheria-rig/src/marker_solver.rs) | Dipanggil terpisah lewat tool `ref_extractor` dan jalur file marker/BVH pada `rig_studio` |
| **Audio Engine (Preserve)** | [`core/voicebox/`](../../core/voicebox/storyboard_mixer.py) (`voicebox_engine.py`, `sfx_engine.py`, `storyboard_mixer.py`) & [`tool/film_audio.rs`](../../core/aetheria-engine/src/tool/film_audio.rs) & [`studio/ffmpeg_pipeline.rs`](../../core/aetheria-engine/src/studio/ffmpeg_pipeline.rs) | TTS + `.words.json` + `.levels.json` RMS lip-sync + 4-bus mixer (`Dialogue`, `Music`, `Ambient`, `Sfx`) + auto-ducking & FFmpeg muxing | Sudah matang dan **wajib dipertahankan** tanpa dibangun ulang |

---

## 2. Inventaris AI Tools, Prompt Routing, Preview, Timeline & Export

- **Katalog Tool AI ([`tool/catalog.rs`](../../core/aetheria-engine/src/tool/catalog.rs) & [`tool/mod.rs`](../../core/aetheria-engine/src/tool/mod.rs)):**
  - *Motion & Storyboard:* `universal_motion`, `produce_video` (`storyboard`), `film_scaffold`, `rig_studio`, `physics_intent`, `mesh_process`.
  - *Audio & Reference:* `film_audio`, `voicebox_speak`, `generate_smart_sfx`, `extract_video_reference`, `read_filmstrip`, `inspect_ref_frame`, `sample_ref_region`, `visual_search`, `search_references`, `reference_*`.
  - *Evaluasi & Render:* `capture_film_preview`, `render_video`, `get_project_context`, `snapshot`.
- **Skill Selection Saat Ini ([`tool/capability.rs`](../../core/aetheria-engine/src/tool/capability.rs)):**
  - `capability_catalog()` membungkus schema tool JSON + domain (`ToolDomain`) + `Permission`/`Precondition`/`SideEffect`.
  - `SkillDomain` (`Character`, `Object`, `Camera`, `MotionGraphics`, `Vfx`, `Composition`) melakukan pencocokan kata kunci (`domain_keywords`) terhadap skill markdown, **tetapi belum merupakan Intelligent Feature Selector lintas engine** untuk memilih kombinasi specialized solver (`Locomotion`, `IK`, `Physics`, `BVH Retarget`, `VRM Spring`, `Cloth`, `Face/LipSync`, `Html2d/Text/SVG`) berdasarkan kebutuhan semantik adegan.
- **Timeline, Preview, & Render/Export Saat Ini:**
  - *HTML Motion Preview & Export:* [`StudioPreview.tsx`](../../apps/src/components/studio/StudioPreview.tsx) + [`HtmlFilmStage.tsx`](../../apps/src/components/studio/HtmlFilmStage.tsx) + [`Timeline.tsx`](../../apps/src/components/studio/Timeline.tsx) (`motionCurveMath.ts`) + [`studio/renderer.rs`](../../core/aetheria-engine/src/studio/renderer.rs) -> [`html_renderer.rs`](../../core/aetheria-engine/src/studio/html_renderer.rs) -> [`ffmpeg_pipeline.rs`](../../core/aetheria-engine/src/studio/ffmpeg_pipeline.rs).
  - *Rig Studio Preview & Render:* [`RigStudioPanel.tsx`](../../apps/src/components/studio/panels/RigStudioPanel.tsx) -> [`studio/rig_bridge/mod.rs`](../../core/aetheria-engine/src/studio/rig_bridge/mod.rs) -> `RigScene` -> `wgpu` + FFmpeg.
  - *Film Pipeline Multi-Shot (Final Project):* [`film_project/`](../../core/aetheria-engine/src/studio/film_project/mod.rs), [`film_continuity.rs`](../../core/aetheria-engine/src/studio/film_continuity.rs), [`film_timeline_ops.rs`](../../core/aetheria-engine/src/studio/film_timeline_ops.rs), [`render_cache.rs`](../../core/aetheria-engine/src/studio/render_cache.rs), [`film_qc.rs`](../../core/aetheria-engine/src/studio/film_qc.rs).

---

## 3. Klasifikasi Fitur: Aktual & Tingkat Integrasi

Klasifikasi jujur terhadap **penyatuan orkestrasi** (modul individual bisa *Production-ready*, namun integrasi orkestrasinya masih terpecah):

| Kemampuan | Implementasi Modul | Integrasi ke Orkestrator Tunggal | Catatan Fakta |
|---|---|---|---|
| **Universal Motion Contract v1** | **Production-ready** | **Partial** | Mendukung `Object/Camera/Rig/Html2d/Svg/Text/Shape/Effects` & `InteractionEvent`, namun belum memuat typed extension standar untuk `PhysicsIntent`, `BVH/MocapCleanup`, `Facial/LipSync`, dan `VRM Spring/Cloth` |
| **Locomotion + Gait Blending + Secondary Motion** | **Production-ready** (`procedural_locomotion.rs`, `animation_state.rs`, `vrm_spring.rs`, `cloth_sim.rs`) | **Partial** | Jalan penuh di `RigScene`, belum otomatis terpilih dari deskripsi adegan LLM |
| **IK (2-Bone + CCD) & Foot-Lock** | **Production-ready** (`ik.rs`, `bvh_retarget.rs`) | **Partial** | Dipakai di `RigScene` / BVH retarget, belum dikoordinasikan aturan ownership bersama keyframe & physics secara deklaratif |
| **Rigid-Body Physics (`Rapier3D`)** | **Implemented** (`rigid_body.rs`, `physics_intent.rs`, `bake.rs`) | **Terpisah (Isolated)** | `tool/physics_intent_tool.rs` mengembalikan JSON sampel mentah, belum otomatis tersambung ke `UniversalMotionDoc` / `ShotSchema` / timeline preview |
| **Facial Expression (39 preset) & Lip-Sync** | **Implemented** (`face_atlas.rs`, `lipsync.rs`, `scene.rs`) | **Partial** | Berjalan di `RigScene::apply_vo_talk_overlay`, belum terikat oleh Feature Selector adegan dialog emosional lintas jalur |
| **Mocap Extraction & Retargeting** | **Implemented** (`marker_tracker.py`, `video_to_bvh.py`, `bvh_retarget.rs`, `gltf_clip_retarget.rs`) | **Terpisah** | Memerlukan panggilan tool terpisah secara manual oleh LLM (`extract_video_reference` -> `rig_studio`), belum ada jalur orkestrasi otomatis |
| **Storyboard / HTML5 (`produce_video`, `window.AM`)** | **Production-ready** | **Jalur Paralel** | Membuat `film.json` + `index.html` langsung tanpa melewati `UniversalMotionRuntime` kecuali lewat `universal_motion` |
| **Motion Graphics + Rig dalam 1 Adegan** | **Implemented** (`universal_interpreter.rs`) | **Partial** | Sudah mem-compile `Rig` (`rig-film.json`) + HTML5 (`index.html`/`script/scene1.js`), namun compositing visual gabungan ke satu stage preview/render film utuh masih terbatas |
| **Multi-Track Film Timeline & Partial Cache** | **Implemented** (`film_timeline_ops.rs`, `render_cache.rs`, `film_qc.rs`) | **Siap Disambung** | Siap menerima `ShotSchema.universal_motion` dan mengeksekusi partial render / QC |

---

## 4. Konflik Arsitektur yang Ditemukan (Gap Utama)

1. **Empat Jalur Eksekusi Terpisah bagi LLM:** LLM dihadapkan pada tool yang tumpang tindih tanggung jawabnya (`produce_video`, `film_scaffold`, `rig_studio`, `universal_motion`, `physics_intent`) tanpa *single entry orchestrator* maupun *capability-based engine selection*. Akibatnya LLM sering memilih 1 jalur saja (misalnya hanya HTML5 `produce_video` meski butuh karakter 3D + IK + physics, atau memanggil `physics_intent` terpisah tanpa pernah masuk ke timeline scene).
2. **Absennya Specialized Engine Registry Berbasis Capability:** Belum ada registry tunggal yang mendaftarkan kapabilitas setiap solver (`requires`, `provides`, `compatibleDomains`, `jointOwnership`, `implStatus`) sehingga orkestrator belum bisa memilih minimal engine yang dibutuhkan atau menolak kombinasi tidak tersedia secara deterministik.
3. **Konflik Ownership Transform & Joint:** Saat keyframe (`controlRigKeys`/`AnimationState`), `procedural_locomotion`, `IK`, `BVH mocap`, dan `Rapier physics` menyentuh tulang/objek yang sama, aturan prioritas & koordinasi hanya tertanam sebagian secara implisit di `aetheria-motion::overlay` (`LayerStage`) dan urutan kode internal `RigScene::evaluate`, bukan kontrak resolusi konflik eksplisit lintas engine.
4. **Ketidakseragaman Preview / Render Lintas Jalur:** Preview browser membaca `HtmlFilmStage` (HTML5 `film.json`) atau PNG snapshot `rig_studio`, sedangkan `physics_intent` tidak punya adapter preview/timeline sendiri.
