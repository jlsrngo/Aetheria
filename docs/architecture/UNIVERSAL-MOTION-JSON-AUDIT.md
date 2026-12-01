# AETHERIA — UNIVERSAL MOTION JSON ARCHITECTURE: Audit Codebase & Peta Jalan

- **Commit acuan:** `838c276` (`main`, 2026-12-01)
- **Lingkup tahap pertama:** **AUDIT ONLY** (tanpa perubahan kode sumber apa pun; selisih terukur dari codebase aktual).

---

## 1. Executive Summary

Aetheria pada `838c276` telah memiliki fondasi deklaratif JSON yang kuat di **dua domain animasi yang terpisah**:
1. **Domain 3D/2.5D Rig Character (`core/aetheria-rig` + `rig_bridge` + `rig_studio`):** dikontrakkan lewat `rig-film.json` (`RigFilmSpec`), `.motion.json` (`MotionClipDef`), `CharacterDef`, `PartSetSpec`, `ModelProfileSpec`, dan `GltfVariantSpec`, dieksekusi oleh mesin Rust deterministik (`wgpu` + 22-bone FK/IK + VRM MToon + 2.5D DQS Cutout + SpriteClip) dan didokumentasikan di `.aetheria/reference/RIG_API.md` (`6.575 B`).
2. **Domain Motion Graphics / Scene HTML5 & Story (`apps/public/script/*.js` + `core/aetheria-engine/src/studio/`):** memiliki dua gaya authoring yang berdampingan — skrip modular `window.AM` (`aetheria-motion.js` 3.258L + `aetheria-tracks.js` + `aetheria-stage.js` + `aetheria-shapes-text.js` + `aetheria-behaviors.js`) dan skema deklaratif `story.json` + `kit.json` (`story-core.js`, `story-camera.js`, divalidasi oleh `story_lint.rs`, `story_dialect.rs`, `story_camera_lint.rs`), dirender oleh headless Chrome CDP + FFmpeg (`html_renderer.rs`).

**Temuan inti arsitektur:**
- **[TERVERIFIKASI]** Belum ada satu **Universal Motion JSON** lintas domain, dan bahkan di dalam `aetheria-rig` sendiri masih terdapat **6 paradigma pose** yang bersaing (`marker_track_path`, `control_rig_keys`, `timeline[].motionClip`, `timeline[].bvh`/`clipId`, `procedural.rs`, `manualPoses`), **tidak bisa melakukan layer/crossfade antara `controlRigKeys` dan beat timeline** (`scene.rs:192` early-return), serta belum ada dukungan **kanal laju (`rate`), osilator aditif (`osc`), dan jeda antarkanal (`follow`)** (sasaran Prompt 22).
- **[TERVERIFIKASI]** Kontrak easing/interpolasi terpecah antara `fcurve.rs` / `motion_path.rs` (28+ kurva + Bézier), `MotionClipDef::validate` (hanya mengizinkan 10 nama preset), `ControlRigKeyframe` (tanpa `bezier`), `ManualPoseKeyframe` (`bezier` memakai outgoing key), dan `CameraBeat` (field `ease` di-parse tapi diabaikan).
- **[TERVERIFIKASI]** `story.json` (untuk video 2D/3D/collage/clay/keynote) dan `rig-film.json` (untuk karakter Rig/VRM) belum memiliki **Motion Interpreter** bersama maupun mekanisme **spatial constraint / interaksi antar-objek** (mis. `look_at`, `reach`, `grasp` lintas aktor-ke-prop secara umum di luar `targetProp` duduk/memegang statis).

---

## 2. Current Architecture

```text
[Apps React UI / Tauri Shell (apps/src/, src-tauri/src/)]
       │ HTTP + Basic Auth (:4196)
       ▼
[Axum Router: aetheria-engine (lib.rs / studio/mod.rs / desktop/mod.rs)]
  ├── Agent Harness (session/ + tool/rig_studio.rs + tool/preview_film.rs)
  ├── Jalur A — HTML/Canvas/Three/Story (CDP + FFmpeg)
  │     ├── Skrip film (index.html + script/*.js via AM_API.md) ──► film_static_server ──► Headless Chrome CDP + motion_blur.rs ──► ffmpeg_pipeline.rs ──► MP4
  │     └── Declarative story.json + kit.json ──► story_dialect / story_lint / collage_lint / keynote_lint ──► generated index.html + story-core.js + story-camera.js
  ├── Jalur B — 3D/2.5D Character Rig (Pure Rust wgpu)
  │     └── rig-film.json / *.motion.json ──► schema.rs ──► RigScene::new (scene_assets.rs) ──► wgpu RigRenderer ──► PNG (preview/qa) / FFmpeg (MP4)
  └── Jalur C — Microstock Export (studio/microstock/*)
        └── policy.rs + preflight.rs + loop_check.rs ──► html_renderer.rs (PNG lossless) ──► Rec.709 FFmpeg ──► MP4 + CSV
```

*(Catatan: Terdapat juga jalur warisan `POST /api/studio/native-render` di `studio/native_renderer.rs` dan builder layer 12-track `NexusVideoProps` di `studio/timeline.rs` yang keduanya **tidak dipanggil** UI maupun skrip mana pun — lihat audit cleanup.)*

---

## 3. Existing Animation Systems

| Sistem | Lokasi & Baris | Input & Perilaku Aktual | Consumer Aktif | Keterbatasan Aktual |
|---|---|---|---|---|
| **Control Rig Semantik (22 tulang + IK)** | `core/aetheria-rig/src/control_rig.rs:1-554` | `ControlRigKeyframe` (`t`, `ease`, hand poses + 33 angka + 1 bool `ControlRigPose`), clamping di `sanitized()`, interpolasi linear + single `ease` per segmen -> `WorldSkeleton::solve` + 2-bone Foot IK | `scene.rs:193`, `motion_clip_def.rs:6`, `marker_solver.rs:8`, `rig_studio.rs` | Early-return di `scene.rs:198` (memutus blending/timeline beat); tanpa `rate`/`osc`/`follow`/per-kanal curve/bezier; tanpa `rootOffsetXZ` |
| **Klip Gerak Data (`*.motion.json`)** | `core/aetheria-rig/src/motion_clip_def.rs:1-277` | `MotionClipDef` (`durationSec`, `looping`, `keys: Vec<ControlRigKeyframe>`, `<= 64 KiB`) dievaluasi di `TimelineBeat.motionClip` | `scene.rs:117`, `scene_assets.rs:94`, `procedural.rs:93` (`joy_dance`) | Validator `VALID_EASES` hanya 10 dari 28+ kurva `fcurve.rs`; belum punya kanal numerik periodik/rate/lag; QA clip di `motion_qa.rs` terpisah dari `qa.rs` |
| **Motion Timeline Aktor** | `core/aetheria-rig/src/motion.rs:45-219`, `motion_path.rs` | `Vec<TimelineBeat>` (`t[2]`, `base`, `upper`, `moveTo`, `pathPoints` Catmull-Rom arc-length, `orientToPath`, `expr`, `speaking`, `handPose`) | `scene.rs:181` | Hanya transform root XZ + aksi nama + label ekspresi; `stand_then_turn_360` di-hardcode (`:123`); tidak menggerakkan prop |
| **Pose Prosedural & Locomotion** | `procedural.rs:1-471`, `procedural_locomotion.rs:1-444` | Match `base_action` (`idle`, `walk`, `run`, `sneak`, `jump`, `attack`, `hurt`, `sit_front`, `stand_up`, `turn*`) + `upper_action` (`wave`, `point`, `shrug`, `think_chin`, `hold_prop`, `talk_gesture`) | `scene.rs:127,143,149` | `joy_dance` sudah pindah ke data, aksi lain masih kode Rust; `sit_front`/`hold_prop` hanya membaca `seatHeight`/`targetProp` sederhana |
| **BVH Mocap Retargeter** | `bvh.rs:1-463`, `bvh_retarget.rs:1-705` | `.bvh` via `beat.bvh` atau `beat.clipId` (`motion_library.json`) -> FK + ground-pinning | `scene.rs:135`, `scene_assets.rs:100` | Terikat pada rig 22 tulang; butuh file `.bvh` eksternal/embedded |
| **Marker Optical-Flow Rig** | `marker_solver.rs:1-570`, `marker_tracker.py` | 13 titik 2D -> 3D `SkeletonPose` atau kompresi `extract_control_rig_keys` | `scene.rs:183`, `examples/vrm_360_turnaround.rs` | Memerlukan video referensi + tracker Python; menghentikan layer bawah (`scene.rs:190`) |
| **Pose Manual IK (Mannequin UI)** | `mannequin.rs:31-122`, `schema.rs:367-390` | `Vec<ManualPoseKeyframe>` (`pelvis`, `headEulerDeg`, `handL/R`, `footL/R`, `spineEulerDeg`, `ease`, `bezier`) | `scene.rs:214,242`, `rig_bridge/mannequin_handlers.rs` | Format keyframe ke-2 sejajar `ControlRigKeyframe`; overlay aditif tanpa konflik manajemen bobot |
| **Kamera 3D Rig** | `core/aetheria-rig/src/camera.rs:1-186` | `Vec<CameraBeat>` (`track`, `orbit`, `push`, `pull`, `crane`, `ots`, `static`) | `scene.rs:318` | **Mengabaikan `CameraBeat.ease`** (`smoothstep01` ter-hardcode di `:52,64`); tidak ada lintasan spline kamera |
| **Fisika Sekunder & Kain** | `spring.rs`, `angular_spring.rs`, `physics.rs`, `vrm_spring.rs`, `gltf_smoother.rs` | Spring posisi 3D (`evaluate_stateless_spring`), pendulum sudut (`apply_angular_springs`), Verlet scarf/cape, & VRM SpringBone (`stateful` / fallback `stateless`) | `scene.rs:358-420`, `gltf_actor.rs:454` | `gltf_smoother` & `vrm_spring` bertumpu pada cache berstatus (`stateful` bila `dt <= 0.25s`), membuat seek acak vs render sekuensial berbeda |
| **HTML5 Track/Stage/Behavior/Story** | `apps/public/script/aetheria-{motion,tracks,behaviors,shapes-text,stage,post}.js`, `story-{core,camera}.js` | Animasi 2D/WebGL2/Three.js deterministik di browser/CDP: AE speed-graph tracks, `wiggle`/`loopTrack`, text animators, path trim/morph, parent-child `Stage`, `StoryCore`/`StoryCamera` | `HtmlFilmStage.tsx`, `html_renderer.rs`, `builtin_runtime.rs`, Vitest suite | Terpisah total dari `aetheria-rig`; duplikasi interpolasi, easing, dan validasi dialek `story.json` (JS vs Rust) |

---

## 4. JSON Input & Execution Pipeline (Terverifikasi)

| Pipeline | Kontrak Masukan | Validator Rust | Eksekutor / Evaluator | Output |
|---|---|---|---|---|
| **Rig Studio Film** | `RigFilmSpec` (`rig-film.json`) + `CharacterDef` + `PartSetSpec` + `PaintSpec` + `ModelProfileSpec` + `GltfVariantSpec` | `RigFilmSpec::validate`, `validate_stage_preset`, `CharacterDef::validate_against`, `validate_part_set`, `validate_paint_spec`, `ModelProfileSpec::validate`, `GltfVariantSpec::validate` | `RigScene::new` (`scene_assets.rs`) -> `eval_actor_pose_at` -> `WorldSkeleton::solve` -> `RigRenderer` (`wgpu`) | PNG (`preview`, `qa`, `design_preview`) / MP4 via FFmpeg (`render`) |
| **Rig Motion Clip** | `MotionClipDef` (`*.motion.json`) | `MotionClipDef::validate` | `TimelineBeat.motionClip` -> `RigScene::eval_raw_pose` | Pose `SkeletonPose` + `qa` / `motion_qa` |
| **Story Film (`story.json`)** | `story.json` (Dialect A/B) + `kit.json` | `story_dialect.rs`, `story_checks.rs`, `story_lint.rs`, `story_camera_lint.rs`, `collage_lint.rs`, `keynote_lint.rs` | `render_story_index_html_for_renderer` -> `story-core.js` + `story-camera.js` -> Chrome CDP -> FFmpeg | HTML live preview / MP4 / JPG preview frames |
| **Custom HTML/JS Motion** | `index.html` + `script/scene*.js` (`window.AM`) + `manifest.json` + `assets.json` | `motion_linter.rs`, `film_inspector.rs`, `asset_registry.rs`, `fidelity_guard.rs` | `film_static_server.rs` + `html_renderer.rs` / `HtmlFilmStage.tsx` | HTML preview / MP4 |
| **Microstock Package** | `adobe_profile` + HTML scene + `manifest.json` | `microstock/preflight.rs`, `policy.rs`, `loop_check.rs` | `microstock/render_pipeline.rs` (`html_renderer` PNG) + `packager.rs` | Lossless PNG -> Rec.709 MP4 + Adobe CSV |

---

## 5. Capability Matrix

| Kemampuan | Status | Modul / Struct | Input -> Output | Keterbatasan Aktual |
|---|---|---|---|---|
| **Transformasi Aktor Rig (`moveTo`, `pathPoints`)** | Sudah tersedia & berfungsi | `motion.rs`, `motion_path.rs` | `TimelineBeat` -> `ActorTimelineState { pos, yaw_deg }` | Hanya root XZ aktor (bukan prop/`Stage.props` statis!) |
| **Kontrol Pose Semantik Karakter** | Sudah tersedia & berfungsi | `control_rig.rs` (`ControlRigPose`) | `ControlRigKeyframe[]` -> `SkeletonPose` | Hanya `keys`; belum ada kanal periodik/rate/follow; early-return di `scene.rs` |
| **Klip Gerak Reusable Data** | Sudah tersedia & berfungsi | `motion_clip_def.rs` | `*.motion.json` -> `SkeletonPose` | Terbatas `keys` & 10 nama `ease`; tidak ada root XZ travel |
| **Look-At Kamera (`lookAtCamera`)** | Tersedia terbatas | `scene.rs:335`, `face_atlas.rs`, `gltf_retarget_ext.rs` | `bool` -> putar `Neck`/`Head` + mata ke kamera | Hanya menoleh ke kamera atau sudut statis `look_at: [u, v]`; **tidak bisa `look_at: "<object_id>"`** |
| **Pose Tangan & Ekspresi Wajah** | Sudah tersedia & berfungsi | `hand_rig.rs`, `face_atlas.rs`, `vrm_extensions.rs`, `lipsync.rs` | Nama pose/ekspresi + `.wav` -> jari/morph/viseme | Terbatas pada 8 pose tangan & 39 ekspresi |
| **Aksesori 3D Relasional & Decal** | Sudah tersedia & berfungsi | `part_spec.rs`, `part_attach.rs`, `decal_paint.rs`, `mesh_modifiers.rs` | `PartSetSpec` + `PaintSpec` -> `PreparedPartSet` (menempel ke tulang rig/VRM `0 cm`) | Aksesoris menempel statis ke bone; **tidak bisa dianimasikan per waktu di timeline** (mis. dilepas/dipegang) |
| **Kamera 3D & Story Camera** | Tersedia sebagian | `rig/src/camera.rs`, `story-camera.js` | `CameraBeat` / `story.json camera` -> view-proj / transform | `CameraBeat.ease` diabaikan; dua skema terpisah (3D rig vs `story.json`) |
| **Animasi Teks, Shape, Path, Layer 2D, Efek** | Sudah tersedia & berfungsi (di jalur HTML/Story) | `aetheria-{tracks,behaviors,shapes-text,stage,post}.js`, `story-core.js` | Objek JS / `story.json` -> Canvas/WebGL2 | Tidak tersedia sebagai skema JSON murni di jalur Rust `wgpu` |
| **Animasi Properti Statis / Prop Diorama** | **Belum tersedia** | `schema.rs::PropSpec`, `stage.rs` | `PropSpec` (`pos`, `yaw` statis) -> `DrawItem` | Prop panggung bersifat statis per scene (`RigScene`); tidak dapat digerakkan oleh timeline |
| **Interaksi Objek Dinamis (`reach`, `grasp`, constraint parent)** | **Belum tersedia** | `rig_bridge`, `scene.rs`, `ik.rs` | Hanya `hold_prop` prosedural statis / `ManualPoseKeyframe` koordinat manual | Belum ada constraint dinamis *hand-to-prop* atau *prop attachment swap* berbasis waktu |
| **Universal Action Interpreter & Blending Antar-Track** | **Belum tersedia** | — | — | Aksi tingkat tinggi hanya enum string (`walk`, `sit_front`) di `procedural.rs`; tidak ada interpreter terpadu |

---

## 6. Architecture Gap Analysis (Jawaban 10 Pertanyaan §4 Tahap 3)

1. **Apakah seluruh gerakan sudah dapat direpresentasikan melalui JSON?**
   **Belum sepenuhnya.** Pose periodik panjang, putaran `> 180°` mulus, osilator ber-envelope, dan lag antarkanal memaksa keyframe padat (Prompt 22); animasi **prop panggung 3D** dan **properti `PartSpec`** per waktu belum punya representasi JSON; beberapa aksi (`walk`, `run`, `sit_front`) masih bergantung pada logika prosedural Rust.
2. **Apakah JSON dapat diterima langsung dari LLM?**
   **Sudah terbukti di jalur Rig (`M3.5`):** `RigFilmSpec`, `CharacterDef`, `PartSetSpec`, `PaintSpec`, dan `MotionClipDef` diterima langsung dan tervalidasi `[PERIKSA]` lewat `rig_studio` & `rig_bridge` (lulus 5/5 tugas oleh `ComboMaut`). Jalur `story.json` juga diterima via penulisan file tervalidasi `story_lint`.
3. **Apakah satu format JSON dapat mengontrol berbagai jenis target?**
   **Belum.** Karakter/kamera 3D dikontrol oleh `rig-film.json`; adegan motion-graphics dikontrol `story.json` atau skrip JS `window.AM`; prosedural 3D rig memakai `PartSetSpec`; belum ada kontrak induk ber-kanal terketik per target.
4. **Apakah transformasi karakter dan objek menggunakan sistem yang konsisten?**
   **Tidak konsisten antar jalur.** `aetheria-rig` memakai Y-up right-handed meter (`glam`), VRM 0.x/1.0 harus dikonjugasi di `gltf_actor.rs`, `CutoutRig` memakai billboard/DQS lokal, sedangkan HTML `AetheriaStage` memakai layar piksel 2D top-left Y-down dan Three.js Y-up terpisah.
5. **Apakah sistem mendukung deklarasi action tingkat tinggi?**
   **Parsial.** `TimelineBeat.base`/`upper` mendukung nama aksi (`walk`, `sit_front`, `wave`), dan `story.json` mendukung move kamera/shot, tetapi tanpa parameter target terstruktur (`look_at { target }`, `reach { target, hand }`, `orbit { focus }`) — di Rig, `look_at` hanya `[yaw_ratio, pitch_ratio]` atau `lookAtCamera: bool`.
6. **Apakah interpreter untuk menerjemahkan action menjadi gerakan sudah tersedia?**
   **Terpecah & implisit.** `RigScene::eval_actor_pose_at` mencampur resolusi timeline, overlay bicara, IK, dan pemilihan mode; `StoryCore` menerjemahkan dialek `story.json` secara terpisah di JS. Belum ada lapisan eksplisit *Action -> Motion Tracks / Procedural Primitives*.
7. **Apakah keyframe dan timeline dapat digunakan lintas sistem?**
   **Tidak.** Ada 4 implementasi keyframe/interpolasi yang tidak saling pakai: `TimelineBeat` (`motion.rs`), `ControlRigKeyframe` (`control_rig.rs`), `ManualPoseKeyframe` (`mannequin.rs`), dan `AetheriaTracks` (`aetheria-tracks.js`).
8. **Apakah terdapat konflik antar track animasi?**
   **Ya (`[TERVERIFIKASI]`):**
   - `actor.control_rig_keys` memutus total evaluasi `TimelineBeat` (`scene.rs:198`), sehingga transisi antar `walk` dan `control_rig_keys` **mustahil** saat ini.
   - `apply_vo_talk_overlay` dan `apply_manual_poses` menimpa tulang secara aditif/mutlak di belakang tanpa kontrol weight/blend-mask per grup tulang (`Head`, `ArmR`, `Legs`).
   - `apply_world_skeleton_retarget` pada VRM menyuntikkan `life_delta` dan filter temporal `GltfPoseSmoother` di atas hasil pose rig.
9. **Apakah objek dapat berinteraksi satu sama lain?**
   **Sangat terbatas (`[TERVERIFIKASI]`):** hanya dua kasus sempit: (a) `TimelineBeat.targetProp` mengambil `PropSpec.seat_height` untuk `sit_front`, dan (b) `CameraBeat.target` melacak `pose.root_pos` aktor lain. Tidak ada tracking ke bone/titik spesifik objek (`HandR`, `Head`, permukaan meja), constraint `attach/detach`, maupun solver koordinasi multi-aktor/multi-prop.
10. **Apakah renderer terlalu terikat pada format input tertentu?**
    - `RigRenderer` (`aetheria-rig/src/renderer.rs`) **bersih dan terpisah**: hanya menerima `Camera3D` + `&[DrawItem]` + `MeshData` + tekstur RGBA, bukan `RigFilmSpec`. Yang terikat kuat justru **`RigScene`** (mencampur asset loading, evaluasi pose, spring fisika, dan emiter `DrawItem` per cabang rendering).
    - Sebaliknya, `story_lint.rs` menghasilkan shell `index.html` khusus renderer (clay/collage/keynote) yang terikat langsung pada pola runtime `story-core.js`.

---

## 7. Potential Conflicts & Technical Risks

| Risiko | Lokasi Bukti | Dampak |
|---|---|---|
| **Memutus backward compatibility `rig-film.json` & `AM_API.md`** | `.aetheria/reference/RIG_API.md`, `AM_API.md`, `motionHarnessSpec.test.ts` | Skrip uji parity, skill Studio, dan film proyek yang ada gagal jika skema lama diubah/dihapus tanpa adaptor |
| **Inkonsistensi sumbu / satuan & arah easing** | `schema.rs` vs `camelCase`; `control_rig.rs:309` (incoming ease) vs `mannequin.rs:55` (outgoing ease); `CameraBeat.ease` diabaikan | Transisi melompat atau berlawanan bila dua evaluator memakai konvensi berbeda di satu timeline |
| **Determinisme rusak pada VRM `stateful` cache** | `scene.rs:50`, `gltf_smoother.rs`, `vrm_spring.rs:403` | Render random-seek (`preview` 3 timestamp) memberi pose VRM berbeda dengan render berurutan 30fps MP4 |
| **Celah validator `RigFilmSpec` vs ketat `MotionClipDef`** | `schema.rs:71-143` vs `motion_clip_def.rs:90` | `manual_poses`/`control_rig_keys`/`camera` di `rig-film.json` tidak dicek NaN/monotonicity seketat `MotionClipDef` |
| **Duplikasi dua mesin QA (`qa.rs` vs `motion_qa.rs`)** | `qa.rs:62`, `motion_qa.rs:213` | `qa.rs` buta terhadap geser kaki pada klip non-walk; perbaikan LLM mendapat metrik tidak lengkap |

---

## 8. Recommended Universal Motion JSON Architecture

Jangan mengganti atau memaksa satu evaluator tunggal untuk 2D Canvas/Three.js dan 3D Skeletal Rig. Gunakan **Kontrak Induk Deklaratif Berlapis dengan Target Adapter** (*Universal Envelope + Typed Domain Tracks + Semantic Action Interpreter*):

```text
Universal Motion JSON (Envelope v1, backward-compatible via RigFilmSpec / Story adapter)
  ├── Metadata & Timebase (fps, duration, loop)
  ├── Targets (aktor 3D/VRM/Cutout, prop 3D, part 3D, camera, 2D/HTML layer)
  ├── Semantic Actions (opsional tinggi-level, mis. lookAt(target), reach(hand, prop), move(path))
  └── Typed Channels / Clips (Prompt 22: keys, rate, osc, follow, events — per target & layer)
         │
         ▼
   [Validation & Sanitization Layer] ──► [PERIKSA] + indeks track/kunci + rentang valid
         │
         ▼
   [Semantic Motion Interpreter] (hanya compile actions -> track/IK/timeline + deteksi konflik ruang/waktu)
         │
         ├──► Rig Domain Evaluator (`aetheria-rig`: LayerMixer + ChannelMotion + WorldSkeleton IK + Stateless Spring) ──► RigRenderer (`wgpu`)
         └──► Stage/Story Domain Evaluator (`story-core.js`/`aetheria-tracks.js` + `story_lint.rs`) ──► CDP + FFmpeg
```

---

## 9. Proposed Schema Design (Kompatibel Penuh dengan Aetheria Saat Ini)

Di lapis `aetheria-rig`, perluasan paling higienis tidak membuat skema asing, melainkan **menyatukan `TimelineBeat` + `MotionClipDef` + Prompt 22 `ChannelMotion` + `PropSpec` animatable**:

```json
{
  "version": 1,
  "id": "scene_interaction_demo",
  "duration": 4.0,
  "fps": 30,
  "targets": {
    "hero": { "kind": "actor", "preset": "aria" },
    "mug":  { "kind": "prop", "geom": "cup", "pos": [0.45, 0.58, 0.35] }
  },
  "actions": [
    { "t": [0.0, 1.4], "target": "hero", "do": "lookAt", "focus": "mug", "blendSec": 0.25 },
    { "t": [0.4, 2.2], "target": "hero", "do": "reach", "hand": "R", "focus": "mug", "ease": "in_out_cubic" },
    { "t": [1.8, 3.2], "target": "mug",  "do": "attachTo", "parent": "hero", "bone": "HandR" }
  ],
  "tracks": [
    { "target": "hero", "ch": "hipSway", "keys": [[0, 0]], "osc": [{ "amp": 0.25, "hz": 0.5 }] },
    { "target": "camera", "ch": "dist", "keys": [[0, 2.8], [2.5, 1.9, "in_out_cubic"]] }
  ]
}
```

- **Backward compatibility:** `rig-film.json` v1 dan `*.motion.json` tetap valid tanpa perubahan; `TimelineBeat.motionClip` dan `ActorSpec.channelMotionPath` menjadi jalur kanonik di `RigScene`.

---

## 10. Proposed Interpreter Design

1. **Resolusi Aksi -> Target Kanal/IK (Stateless Compile-Time Pass saat `Scene::new`):**
   - `lookAt(target, focus)` membaca posisi `focus` (world atau bone target lain pada waktu `t`), menghitung rel-yaw/pitch dalam batas anatomi (`headYaw ±65°`, `headPitch ±38°`), menuliskannya sebagai overlay kanal leher/kepala tanpa menyentuh tubuh bawah.
   - `reach(hand, focus)` mengisi `SkeletonPose.hand_ik_l/r` hanya selama rentang `[t0, t1]` + `blendSec`, sementara `WorldSkeleton::solve` (`ik.rs`) tetap menjadi satu-satunya solver IK 2-tulang.
   - `moveTo` / `pathPoints` tetap memakai `motion_path::sample_arc_length_path` yang sudah ada.
2. **Layer Mixer Deterministik:** menggantikan early-return `control_rig_keys` (`scene.rs:198`) dengan komposisi berurutan (`base` clip/locomotion -> masked channel tracks -> semantic action IK -> `manual_poses` / talk overlay) dengan aturan bobot per grup tulang (`root`, `torso`, `head`, `armL`, `armR`, `legL`, `legR`, `squash`).

---

## 11. Development Roadmap (Bertahap)

| Fase | Ruang Lingkup | Sumber Kebenaran | Dependensi |
|---|---|---|---|
| **Phase 1 — Foundation Audit (Selesai)** | Audit codebase `838c276` & praregistrasi Prompt 22 M0 | Laporan ini + `KANAL-INVENTORY.md` | — |
| **Phase 2 — Numeric Channel Space (Prompt 22 M1–M3)** | `control_channels.json`, `channel_motion.rs` (`keys`/`rate`/`osc`/`follow`), `qa_channels.rs`, gabung QA `qa.rs` + `motion_qa.rs` | Registry tunggal kanal rig | Disetujui di STOP-0 |
| **Phase 3 — Unifikasi Kurva, Kamera & Layering** | Satukan `VALID_EASES` dengan `fcurve.rs`, aktifkan `CameraBeat.ease`, hapus early-return `control_rig_keys` -> layer blending | `fcurve.rs` + `RigScene` mixer | Phase 2 |
| **Phase 4 — Konsolidasi Target & Prop Animatable** | Satukan `RigAttachmentSpec` & `CutoutPartSpec` di atas `skin25d`; dukung transformasi waktu pada `PropSpec` | `skin25d.rs`, `scene.rs` | Phase 3 |
| **Phase 5 — Semantic Action Interpreter (`look_at`, `reach`, `attachTo`)** | Compile aksi deklaratif lintas-objek ke IK/kanal rig & `CameraBeat`; perluas `RIG_API.md` & E2E | `RigInterpreter` tipis di atas `ik.rs` | Phase 4 |

---

## 12. Testing Strategy (Pemetaan 14 Test Case §7)

| # | Test Case | Status Sekarang | Kebutuhan untuk Mendukung |
|---|---|---|---|
| 1 | Objek pindah titik A -> B | **Aktor: Bisa (`moveTo`) · Prop/Part: Belum** | Adapter transform waktu pada `PropSpec` |
| 2 | Objek ikuti path dengan waypoint | **Aktor: Bisa (`pathPoints`) · Prop: Belum** | Reuse `motion_path::sample_arc_length_path` untuk prop |
| 3 | Kamera pan & rotation | **Bisa (`CameraBeat`), tapi `ease` diabaikan** | Hubungkan `CameraBeat.ease` ke `fcurve::eval_fcurve_ease` |
| 4 | Karakter menoleh ke objek lain | **Parsial (`lookAtCamera` / `lookAt` statis)** | Interpreter `look_at(focus_object)` ke kanal kepala/leher |
| 5 | Karakter angkat satu tangan | **Bisa (`armR.raise`, `wave`)** | Sudah didukung; lebih ringkas dengan Prompt 22 |
| 6 | Karakter berjalan sambil menoleh | **Bisa via `TimelineBeat(walk)` + `lookAt`/`manualPoses`; gagal via `controlRigKeys`** | Hapus early-return `control_rig_keys` -> layer mask |
| 7 | Karakter berjalan sambil angkat tangan | **Bisa (`walk` + `upper: "wave"`), gagal jika gerak kustom** | Layering base clip + upper channel mask |
| 8 | Mengambil benda dari meja | **Belum (hanya `hold_prop` pose beku)** | Interpreter `reach(HandR, prop)` + `handRPose: "grip"` + kontak meja |
| 9 | Mengangkat & memindahkan benda | **Belum** | State/interval constraint `attachTo(hero.HandR)` pada `PropSpec` |
| 10 | Beberapa objek bergerak bersamaan | **Aktor jamak: Bisa · Aktor+Prop: Belum** | Evaluasi multi-target serentak pada waktu `t` |
| 11 | Beberapa keyframe dengan easing berbeda | **Bisa (antar segmen), inkonsisten arah ease & `MotionClipDef` terbatas** | Seragamkan `eval_fcurve_ease` + dukung per-kanal `ChannelMotion` |
| 12 | JSON target tidak tersedia | **Sebagian gagal `[PERIKSA]`, sebagian diam (`targetProp` tak dikenal diabaikan di `motion.rs:70`)** | Validasi referensi `targetProp`, `actor`, `focus` di `RigFilmSpec::validate` |
| 13 | Nilai ekstrem / NaN / durasi invalid | **Lulus ketat di `MotionClipDef`/`PartSetSpec`; longgar di `manual_poses`/`control_rig_keys`** | Jalankan validator penuh di `RigFilmSpec::validate` |
| 14 | Transisi mulus ke gerakan baru | **Bisa di `TimelineBeat` (0.45s blend); putus di `control_rig_keys`** | Mixer segmen + `seamJumpRatio` QA |

---

## 13. Files and Modules That May Need Changes (Untuk Phase Berikutnya — Belum Diedit Sekarang)

- **Kontrak & Validator:** `core/aetheria-rig/src/schema.rs`, `motion_clip_def.rs`, `fcurve.rs`, `RIG_API.md`, `assets/catalog_meta.json`
- **Rig Evaluation & Interpreter (baru + bedah):** `core/aetheria-rig/src/control_channels.rs` (baru), `channel_motion.rs` (baru), `control_rig.rs` (bedah kecil), `scene.rs`, `camera.rs`, `stage.rs`
- **QA & Tooling:** `core/aetheria-rig/src/qa.rs`, `motion_qa.rs`, `qa_channels.rs` (baru), `core/aetheria-engine/src/tool/rig_studio.rs`

---

## 14. Final Recommendation

1. **Pertahankan prinsip arsitektur ganda yang sudah sehat:** jangan menulis ulang `aetheria-motion.js`/`story-core.js` ke Rust atau membuang `WorldSkeleton` 22 tulang; fokuskan integrasi lewat kontrak JSON yang rapi.
2. **Mulai eksekusi teknis berurutan dari Prompt 22 M1–M3** terlebih dahulu: registry kanal tunggal + dokumen kanal numerik (`keys`/`rate`/`osc`/`follow`) + QA terpadu (`qa.rs` & `qa_channels.rs`) secara langsung menjawab gap animasi karakter tanpa menambah duplikasi.
3. **Setelah Prompt 22 stabil, tutup 3 celah nyata yang paling membatasi Universal Motion JSON:** (a) hentikan early-return `control_rig_keys` agar bisa berlapis dengan `walk`/timeline lain, (b) sambungkan `CameraBeat.ease` & validator penuh di `RigFilmSpec::validate`, dan (c) tambahkan transform/attachment berbasis waktu pada `PropSpec` + aksi `look_at`/`reach`.

---

## 15. Status Implementasi Terverifikasi (Phase 1–5)

Seluruh bagian Roadmap Phase 1–5 di atas telah terimplementasi pada jalur `aetheria-rig` (dengan tetap menjaga arsitektur ganda Rust Rig + HTML/Story runtime sesuai §14 #1):
- **Phase 1 & 2 (Numeric Channels + Unified Foot Kinematics QA):** `control_channels.json` + `channel_motion.rs` + `custom_bone_channels.rs` + `qa_channels.rs`, serta ekstraksi helper bersama `step_foot_ik_kinematics` di `qa.rs` untuk `qa.rs`, `qa_channels.rs`, dan `motion_qa.rs`.
- **Phase 3 (Unifikasi Easing, Kamera & Layering):** `is_valid_fcurve_ease_name` tunggal di `fcurve.rs` dipakai `MotionClipDef`, `ChannelMotionDoc`, dan `PropTransformKey`; `CameraBeat.ease` & dynamic prop target aktif di `camera.rs`; `channelMotion.layerMode: "overlay"` & `actors[].controlRigLayerMode: "overlay"` berbagi helper `apply_rig_pose_group_mask` tanpa memutus beat locomotion/clip.
- **Phase 4 (Konsolidasi Billboard 2.5D & Prop Animatable):** helper `camera_facing_billboard_rot` & `make_25d_card_draw_item` tunggal di `skin25d.rs` dipakai seragam oleh `mannequin.rs`, `cutout_rig.rs`, dan `sprite_actor.rs`; `PropSpec.keys` (`pos`, `pathPoints`, `yaw`, `scale`, `ease`) & `attachTo` aktif di `stage.rs` / `universal_motion.rs`.
- **Phase 5 (Semantic Targets & Validasi Penuh):** `TimelineBeat.{focusTarget, reachProp, reachHand}` aktif di `controlRigKeys`, `channelMotion`, dan timeline procedural/BVH; seluruh cross-reference & NaN dicek `[PERIKSA]` oleh `validate_universal_spec`; `RIG_API.md` dan E2E `scripts/test-universal-motion-e2e.mjs` lulus penuh.
