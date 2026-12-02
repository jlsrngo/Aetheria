# Fase 1 — Locomotion, Pose Blending, dan Motion Matching

> **Dependensi:** Fase 0. **Tujuan:** aksi locomotion dan transisi alami di atas runtime/kontrak motion yang telah diaudit.

## Ruang lingkup

Locomotion: idle, walk, run, sprint, start/stop, acceleration/deceleration, turn/pivot, direction changes, backward/strafe, jump/fall/land/recovery, crouch/stand, climb hanya bila runtime mendukung.

Motion transitions: cross-fade, multilayer, additive, pose-space/directional blending, inertialization bila layak, interruption/recovery, masks, bone weights. Evaluasi motion matching setelah data pose, evaluator, blending, dan runtime siap; authored dan procedural motion tetap sumber yang saling melengkapi.

## Motion Capture: input sampai runtime

**Yang sudah ditemukan di source (bukan klaim readiness):** BVH parser/retarget ada di `core/aetheria-rig/src/bvh.rs` (`BvhClip::parse`, `sample_pose`, `sample_pose_grounded`, `slice_frames`) dan `bvh_retarget.rs`; `scene_assets.rs::preload_scene_assets` memuat BVH, `scene.rs::eval_raw_pose` mengevaluasi clip. glTF/GLB animation retarget ada di `gltf_clip_retarget.rs::retarget_gltf_clip_to_target` dan juga dimuat lewat `preload_scene_assets`. FBX importer belum ditemukan pada audit source ini. Kualitas lintas-rig dan performa belum dibuktikan.

Target pipeline: `source file → validate/import → skeleton map → coordinate/unit normalization → retarget → cleanup/refinement → reusable rig motion clip → Universal Motion actor/timeline reference → shared rig evaluator → render`. Pertahankan source file dan import settings; hasil turunan harus punya provenance (source hash, importer/version, skeleton map, scale/orientation/root policy, cleanup parameters) supaya bisa di-reimport tanpa merusak authored edits. Motion library perlu metadata/search/reuse, bukan salinan clip format kedua.

- Ưu tiên importer hiện có: BVH; dùng glTF/GLB animation khi phù hợp model/clip hiện có. FBX chỉ là ứng viên tương lai sau spike về parser/license/maintenance/browser boundary; không ghi như capability hiện có.
- Skeleton map biểu diễn source joint → target `BoneId`/humanoid role, parent/hierarchy, rest pose, axis/forward/up, unit, root, optional/required joints, confidence và explicit unmapped joints. Validate cycles, duplicate mappings, missing required joints, invalid transforms, frame timing và finite samples trước retarget; cho phép sửa mapping bằng UI.
- Retarget tính theo rest-pose-relative rotation và proportion-aware segment/root scaling, không copy local transforms mù quáng. Root translation policy (in-place / root-motion / preserve source), floor, facing, handedness và coordinate conversion là lựa chọn lưu được; không hardcode assumption vào clip.
- Có thể mask/layer body, head, hands hoặc bone subsets qua masks/clip layers hiện có; không sinh “upper-body motion format” mới. Chứng minh blend và source precedence trong evaluator.
- Internal representation là asset/clip hiện có (ví dụ rig `MotionClipDef`) cùng actor/action/time reference trong `aetheria.universal-motion/v1`; Universal Motion là orchestration/authoring contract, không chứa bản sao toàn bộ frame stream mocap. Chỉ mở rộng contract qua backward-compatible migration nếu audit chứng minh reference hiện tại tidak memadai.

## Motion Capture cleanup dan retiming

Source BVH saat ini sudah memiliki stance-mask cleanup, quaternion smoothing, grounding/foot pinning di `bvh_retarget.rs` dan frame trimming di `BvhClip::slice_frames`; ini limited import path, bukan cleanup editor umum. Studio composition NLA memiliki strip scale/repeat metadata dan fungsi `evaluateNlaStripsAt`, tetapi audit call path menemukan `evaluateNexusMotionOverridesAt` tidak memakai phase/repeat/scale untuk mengevaluasi action; NLA strip integration karena itu partial. Retiming lokal clip rig belum terverifikasi. Jangan menulis seolah retiming tersebut sudah ada.

Refinement non-destructive harus menyimpan source + parameter + derived result dan preview before/after yang tersinkron. Tahap minimum: deteksi gap/non-finite/outlier; tandai confidence; pilih interpolation hanya untuk gap bounded; low-pass/adaptive quaternion smoothing dengan preserve-event/peak guard; stabilisasi root; contact/stance detection dan foot lock; ground/joint constraints; trajectory correction; continuity check pada posisi, orientasi, velocity/acceleration. Jangan mengisi gap panjang atau mengunci kontak tanpa user review. Semua filter dapat diubah/undo; threshold terkalibrasi dari fixtures dan tidak menghapus aksen/gestur.

Retiming perlu time map monotonik lokal `source_time = f(output_time)`, dengan global scale, interval, speed ramp, reverse policy (default reject bila event/contact semantics tidak reversible), serta preservation markers untuk contact, transition, key poses, accents dan audio cues. Evaluasi root motion, planted contacts, transition boundaries dan audio sync setelah retime. Interpolasi/simplification dipilih berdasar error bound dan render; tidak menjanjikan quality preservation otomatis.

## Authoring dan pencampuran sumber

Audit source menunjukkan Graph Editor/Dope Sheet/NLA/Drivers pada `MotionEditorSuite.tsx` mengedit F-curves/props composition `NexusVideoProps`; Dope Sheet memilih/seek key, bukan drag. Rig Studio `MannequinViewport` menulis subset `manual_poses` ke rig spec; `MotionClipDef` adalah asset path terpisah. NLA UI menyimpan scale/repeat, namun evaluator composition belum menggunakannya untuk action retiming/blending; belum terbukti NLA/Graph/Dope curves mengendalikan bone pose atau Universal Motion. Jangan klaim unified professional rig editor. Fase audit harus menetapkan satu data path dari Graph/Dope/pose-bone edits ke evaluated rig scene dan project serialization; reuse editor surfaces, bridge existing data instead of duplicating.

Workflow target non-destructive: import mocap, procedural generation, keyframes, motion matching dan correction layers dapat diinspeksi, di-mask, di-blend (Override/Additive bila kontrak mendukung), di-retime dan di-revert. Scrubbing harus evaluable pada waktu absolut, dengan preview terkontrol dan determinisme yang dinyatakan. AI memakai tool operasi terstruktur (asset/actor/interval/channel/parameters), menghasilkan preview/diff dan checkpoint; animator tetap pemilik final commit.

## Sebelum implementasi

Audit Fase 0 harus menunjukkan jalur Universal Motion dan batasnya. Tentukan apakah fitur dapat dimodelkan dengan kontrak saat ini. Hindari pipeline locomotion/solver paralel. Motion matching bukan prasyarat locomotion; ukur biaya database/search dan browser terlebih dulu.

## Kontrak dan perilaku

- Input semantic action, target speed/direction, duration/style/constraints jika kontrak mendukung.
- Batas validasi untuk speed, durasi, arah, dan transisi.
- Timing yang konsisten lintas kecepatan; blend/interruption tidak menyebabkan snap.
- Root motion hanya jika integrasi transform/timeline/runtime sudah jelas.
- Hasil dapat dievaluasi ulang deterministik pada waktu/seed sama jika mode deterministic.
- Simpan data authored lama; migrasi bersifat backward-compatible.

Motion matching, bila dibenarkan oleh audit, perlu pose features, trajectory samples, candidate search, transition cost, environment context, smooth transition, database versioning, cache bounded, dan fallback procedural/authored.

## Validasi

Test transition graph, edge cases speed/direction changes, interruption/resume, deterministic sampling, invalid input. Render benchmark: idle→walk, walk→stop, walk→run, run→turn, direction change, jump→landing. Periksa frame-by-frame continuity, foot timing/contact, body weight, visual snap dan browser cost.

## Acceptance

- [ ] Import BVH fixtures from supported skeleton conventions; validate malformed hierarchy, unknown required joints, invalid frame time and non-finite samples.
- [ ] Retarget same clip between rigs with materially different limb/torso proportions; inspect rest pose, root path, facing, contacts and rendered result.
- [ ] glTF/GLB clip path and BVH path produce documented reusable rig clip references; Universal Motion stays orchestration contract, not duplicate sample store.
- [ ] Cleanup fixture includes jitter, root drift, bounded missing frames and planted feet; preserve marked accents/contacts and allow original-vs-derived comparison/undo.
- [ ] Retiming global + local speed ramp preserves marked contacts/transitions within declared tolerances; audio cue sync measured where audio is present.
- [ ] Layered mocap + procedural + authored keys exercise documented precedence/masks in actual evaluator.
- [ ] FBX remains unsupported until a separate importer spike validates license, parser, format subset, maintenance and browser/runtime constraints.

- [ ] Semantic request dipetakan ke motion melalui Aetheria, bukan low-level pose generation LLM.
- [ ] Acceleration/deceleration dan direction changes kontinu di render.
- [ ] Tidak ada transition snapping pada skenario valid.
- [ ] Existing animation/project data tetap kompatibel.
- [ ] Motion matching hanya ditambah bila audit membuktikan fondasi dan benefit; memory/runtime budget terukur.
- [ ] Limitasi climb/root motion/procedural/authored dicatat.
