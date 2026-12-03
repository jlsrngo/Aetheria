# Spine Runtimes — Laporan Adopsi untuk Gerak Aetheria

> **Status:** riset / proposal. Tidak ada kode Spine yang diintegrasikan atau di-vendor ke repository ini.
>
> **Baseline audit kode Aetheria:** commit `64bb948` (`chore(rig): polish visual hull seam coherence & add turnaround/hull rig_studio tests`, 2026-12-03), dipakai sebagai acuan line number.
>
> **Fokus:** apa yang layak diadopsi dari Spine Runtimes untuk sistem gerak Aetheria, batas lisensi, gap implementasi, dan desain `AnimationState` yang kompatibel dengan Universal Motion.

**Daftar isi:** [Ringkasan](#1-ringkasan-eksekutif) · [Ruang lingkup](#2-ruang-lingkup-metode-dan-batas-bukti) · [Apa itu Spine](#3-apa-itu-spine-runtimes) · [Lisensi](#4-lisensi-dan-implikasi-untuk-aetheria) · [Konsep relevan](#5-konsep-spine-yang-relevan) · [Audit Aetheria](#6-audit-kondisi-aetheria) · [Gap](#7-analisis-gap) · [Desain usulan](#8-desain-usulan-aetheria-animation-state-v1) · [Rencana kerja](#9-rencana-kerja-dan-acceptance-criteria) · [Kaitan 360°](#10-kaitan-dengan-rotasi-360-raster) · [Risiko](#11-risiko-dan-keputusan-terbuka) · [Referensi](#12-referensi) · [Lampiran](#13-lampiran)

---

## 1. Ringkasan eksekutif

Spine Runtimes adalah runtime animasi **2D skeletal** yang matang: ia memuat data skeleton, memutar dan mencampur animasi, lalu mengirim attachment ke renderer. Yang paling berharga untuk Aetheria bukan kode C/C++/C#/TypeScript-nya, melainkan **pemisahan data–pose–playback–renderer** dan **semantik `AnimationState`**-nya.

Kesimpulan utama:

1. **Spine bukan generator gerak.** Spine memutar animasi yang sudah dibuat. Ia tidak menciptakan motion dari gambar diam, dan tidak menyelesaikan rotasi 360° raster.
2. **Spine bukan solusi 360°.** Spine menggerakkan potongan 2D/mesh. Untuk karakter raster yang berputar 360° tanpa pecah, tetap diperlukan multi-view atau 3D.
3. **Aetheria sudah punya fondasi gerak.** FK, 2-bone IK, ground lock, constraint stack, channel motion, skin/part tree, DQS 2.5D, physics bake, spring, turnaround atlas, dan visual hull sudah ada.
4. **Gap terbesar bukan skeleton, melainkan state playback.** Aetheria belum punya satu lapisan `AnimationState` yang menyatukan clip, track, mix duration, antrean, additive/hold, dan event lintas clip.
5. **Kode Spine tidak boleh di-vendor.** Lisensinya custom, bukan open source. Integrasi boleh, tetapi distribusi ke pengguna tanpa lisensi Spine memerlukan lisensi dari Esoteric.
6. **Rekomendasi:** adopsi konsepnya secara clean-room, buat `AnimationState` mini di `aetheria-rig`/`aetheria-motion`, pertahankan Universal Motion sebagai kontrak authoring, dan jangan menduplikasi format frame.

Prioritas yang disarankan:

| Prioritas | Pekerjaan | Alasan |
|---|---|---|
| **P0** | `AnimationState` multi-track, crossfade, queue, event timeline | Paling terasa untuk kualitas gerak dan transisi |
| **P1** | Slot/attachment/skin generik, draw order timeline, deform timeline, clipping attachment | Meningkatkan fleksibilitas 2.5D |
| **P2** | Transform/slider constraint, path constraint yang lebih lengkap | Pose reusable dan gerak prosedural |
| **P3** | Importer Spine opsional | Interop, tetapi perlu review lisensi dan bukan kebutuhan inti |

---

## 2. Ruang lingkup, metode, dan batas bukti

### 2.1 Ruang lingkup

Laporan ini menjawab pertanyaan:

- Apa yang bisa diambil dari Spine Runtimes untuk membuat gerak di Aetheria?
- Bagian mana yang sudah dimiliki Aetheria, dan bagian mana yang benar-benar gap?
- Apakah kode Spine bisa dipakai langsung?
- Bagaimana desain adopsi yang tidak menduplikasi runtime yang sudah ada?

Laporan **tidak**:

- mengintegrasikan Spine Runtime;
- menjalankan benchmark Spine;
- mengklaim kualitas artistik;
- memberi nasihat hukum final.

### 2.2 Metode

1. Membaca dokumentasi resmi Spine Runtimes: README, LICENSE, Runtime Architecture, Applying Animations, Runtime Skeletons, Runtime Skins, dan catatan rilis 4.3.
2. Membaca source code Aetheria di `core/aetheria-rig/` dan `core/aetheria-motion/` pada commit `64bb948`.
3. Memetakan konsep Spine ke tipe/fungsi Aetheria yang sudah ada.
4. Menyusun gap dan usulan desain yang menghormati aturan repo: jangan menambah pipeline/solver duplikat, pertahankan Universal Motion sebagai kontrak authoring.

### 2.3 Batas bukti

- Tidak ada model atau runtime Spine yang dijalankan.
- Klaim performa, kualitas blending, dan perilaku runtime Spine berasal dari dokumentasi, bukan benchmark lokal.
- Line number mengacu pada working tree commit `64bb948`; line number dapat bergeser setelah perubahan berikutnya.
- Laporan ini tidak mengubah kode runtime.

### 2.4 Istilah

| Istilah | Arti dalam laporan ini |
|---|---|
| **Skeleton** | Hierarki bone + slot + attachment + skin |
| **Slot** | Tempat logis pada skeleton; menentukan draw order dan attachment aktif |
| **Attachment** | Apa yang digambar pada slot (region, mesh, clipping, path, bounding box) |
| **Skin** | Kumpulan override slot → attachment |
| **Animation** | Kumpulan timeline (rotate, translate, attachment, deform, draw order, event, constraint) |
| **Track** | Lapisan playback yang memutar satu animation |
| **Mix** | Crossfade antar animation dalam satu track |
| **Additive** | Animation yang ditambahkan di atas pose dasar, bukan menggantikannya |
| **Hold** | Menahan pose terakhir ketika animation selesai |
| **Queue** | Antrean animation berikutnya pada track |

---

## 3. Apa itu Spine Runtimes

### 3.1 Posisi produk

Spine adalah ekosistem animasi 2D:

- **Spine Editor** (berbayar) untuk membuat skeleton, mesh, animation, dan event.
- **Spine Runtimes** (repo `spine-runtimes`) untuk memuat dan memainkan data tersebut di aplikasi.
- **Spine data** (JSON/binary) sebagai format pertukaran antara editor dan runtime.

Runtime-nya tersedia untuk banyak bahasa dan engine: C, C++, C#, TypeScript, Java, Dart, Godot, Unity, Unreal, dan lain-lain. Tidak ada runtime Rust resmi di repo; opsi C/C++ via FFI menambah kompleksitas build dan tetap terikat lisensi. Repo `spine-runtimes` adalah kumpulan runtime resmi, bukan editor.

### 3.2 Arsitektur konseptual

Dokumentasi Spine membagi runtime menjadi empat lapisan:

```text
SkeletonData (immutable)
    bones, slots, attachments, skins, animations, events
        ↓ instantiate
Skeleton (mutable instance)
    current pose, slot attachments, draw order
        ↓ drive
AnimationState (playback)
    tracks, mix, queue, events, listeners
        ↓ apply
Renderer
    menggambar attachment sesuai draw order
```

Pemisahan ini penting karena:

- `SkeletonData` bisa dipakai bersama oleh banyak aktor.
- `Skeleton` menyimpan pose instance tanpa mengubah data asli.
- `AnimationState` mengurus waktu, blending, dan event, terpisah dari evaluasi pose.
- Renderer tidak perlu tahu asal animasi.

Aetheria sebenarnya sudah memiliki pemisahan serupa secara longgar:

- `RigFilmSpec` / `CutoutRigSpec` / `MotionClipDef` sebagai data.
- `SkeletonPose` sebagai pose instance.
- `aetheria-motion` sebagai orkestrasi timeline/channel.
- `RigRenderer` sebagai renderer.

Yang belum tegas adalah lapisan playback seperti `AnimationState`.

### 3.3 Fitur runtime yang relevan

Berdasarkan dokumentasi Spine:

- **Bone transform**: rotate, translate, scale, shear.
- **Slot & attachment**: region, mesh, bounding box, path, point, clipping.
- **Skin**: set attachment per slot; bisa diganti saat runtime.
- **Draw order**: urutan gambar bisa dianimasikan.
- **Deform**: vertex mesh bisa dianimasikan per frame.
- **Event**: event keyed di timeline, dipakai untuk suara, VFX, footstep, dan sebagainya.
- **IK constraint**: target posisi bone.
- **Transform constraint**: menyalin/mencampur rotasi, translasi, scale, shear dari bone lain.
- **Path constraint**: bone mengikuti path.
- **Physics constraint**: spring/damping untuk bone tertentu (Spine 4.2+).
- **Slider constraint**: nilai slider yang bisa memicu/mencampur animation (Spine 4.3).
- **Clipping attachment**: masking, termasuk convex dan inverse clipping (Spine 4.3).

Fitur-fitur ini adalah **mekanisme playback dan deformasi**, bukan generator motion.

### 3.4 Yang bukan Spine

Penting untuk tidak salah ekspektasi:

- **Bukan 3D engine.** Spine menggerakkan 2D/mesh di bidang 2D; ia tidak merekonstruksi bentuk 3D.
- **Bukan image-to-3D.** Spine tidak mengubah satu raster menjadi model 3D.
- **Bukan motion generator.** Spine tidak menciptakan walk cycle dari teks atau gambar.
- **Bukan motion capture.** Spine tidak memproses BVH/video menjadi gerak.
- **Bukan pengganti Universal Motion.** Spine adalah runtime playback; Universal Motion adalah kontrak orkestrasi lintas domain.

---

## 4. Lisensi dan implikasi untuk Aetheria

### 4.1 Status lisensi

Repo `EsotericSoftware/spine-runtimes` **bukan open source**. GitHub menandainya `NOASSERTION`; lisensinya adalah **Spine Runtimes License Agreement** yang custom.

Poin utama dari README dan LICENSE:

1. Runtime boleh dievaluasi dan diintegrasikan, tetapi **pengguna software harus memiliki lisensi Spine**.
2. Untuk mendistribusikan software yang berisi runtime kepada pihak yang tidak punya lisensi Spine, **integrator memerlukan lisensi Spine** pada saat integrasi.
3. Redistribusi produk dalam bentuk apa pun **wajib menyertakan lisensi dan copyright notice**.
4. Pihak yang memodifikasi atau membuat software baru dari runtime tersebut kemungkinan memerlukan lisensi sendiri.

> “You can integrate the Spine Runtimes into your software free of charge, but users of your software must have their own Spine license.” — Spine Runtimes README

> **Bukan nasihat hukum.** Untuk penggunaan komersial atau distribusi open source, konsultasikan dengan pihak legal dan/atau Esoteric Software.

### 4.2 Konsekuensi untuk Aetheria

Jika Aetheria didistribusikan ke pengguna/developer lain, mengambil kode Spine langsung akan menimbulkan pertanyaan:

- Apakah setiap pengguna Aetheria harus punya lisensi Spine?
- Apakah Aetheria boleh mendistribusikan runtime dalam build aplikasi?
- Apakah modifikasi kode Spine untuk kebutuhan Aetheria diperbolehkan?
- Apakah importer file Spine termasuk "derivative work"?
- Bagaimana atribusi dan notice di produk akhir?

Karena itu, rekomendasi konservatif:

| Opsi | Risiko | Keputusan |
|---|---|---|
| Vendor kode Spine ke repo | Tinggi: lisensi, atribusi, distribusi | **Jangan** |
| Menjadikan Spine Runtime dependency inti | Tinggi: semua pengguna butuh lisensi | **Jangan** |
| Port Rust tidak resmi (`rusty_spine`, `spine-rs`, `spine2d`) | Kemungkinan derivative; maintenance risk | **Hindari untuk core** |
| Reimplementasi clean-room dari dokumentasi | Rendah–sedang; perlu kepatuhan | **Disarankan** |
| Importer opsional file Spine milik user | Sedang; perlu review lisensi | **Opsional, fase akhir** |
| Minta user export ke format netral (glTF/PNG sequence) | Rendah | **Disarankan untuk interop** |

### 4.3 Clean-room, bukan copy-paste

Yang dimaksud "mengadopsi Spine" dalam laporan ini:

- mempelajari **konsep** dan **semantik** dari dokumentasi publik;
- menulis implementasi baru dengan nama, tipe, dan kode Aetheria;
- tidak menyalin source code, komentar, atau struktur internal Spine secara verbatim;
- tidak mengambil file data Spine kecuali pengguna memilikinya dan lisensinya jelas.

Ini penting bukan hanya untuk lisensi, tetapi juga untuk arsitektur: Aetheria punya model data sendiri (`UniversalMotionDoc`, `RigFilmSpec`, `MotionClipDef`) yang tidak boleh dipaksa meniru Spine.

---

## 5. Konsep Spine yang relevan

Bagian ini memetakan konsep Spine ke kebutuhan Aetheria. Fokusnya bukan fitur yang "bagus di Spine", tetapi fitur yang **menutup gap nyata** di Aetheria.

### 5.1 `AnimationState` dan track stack

**Spine:** `AnimationState` memiliki beberapa track. Setiap track memutar satu animation, punya `time`, `alpha`, `mixDuration`, `timeScale`, `loop`, dan bisa antre (`queue`). Transisi antar animation memakai mix duration; additive animation menambahkan delta di atas pose dasar; animation non-looping menahan pose terakhir (`hold`).

**Aetheria saat ini:**

- `aetheria-motion/src/runtime.rs` sudah membangun layer berprioritas dengan `BlendMode::Override` dan `BlendMode::Additive` (line 198–232).
- `aetheria-motion/src/overlay.rs` sudah mengimplementasikan blending additive/override (line 123–169).
- `aetheria-rig/src/skeleton.rs` punya `blend_upper` (line 325) dan `blend_full` (line 348) untuk crossfade pose.
- `aetheria-rig/src/motion.rs` punya `ActorTimelineState` dan `evaluate_actor_timeline` (line 17, 43), tetapi ini berbasis beat/timeline, bukan clip track.

**Gap:** belum ada satu tipe `AnimationState`/`TrackEntry` yang menyatukan clip, antrean, mix duration, additive, hold, dan event lintas clip. Yang ada masih tersebar antara timeline beat, channel layer, dan pose blend.

**Nilai adopsi:** tinggi. Ini yang membuat gerak terasa hidup: transisi idle → walk → wave tidak snap, event kaki sinkron, dan animasi bisa di-queue.

### 5.2 Slot, attachment, dan skin

**Spine:** slot adalah tempat gambar; attachment adalah isi slot; skin adalah map slot → attachment. Skin bisa diganti saat runtime tanpa membangun ulang skeleton. Attachment bisa berupa region, mesh, clipping, path, atau bounding box.

**Aetheria saat ini:**

- `part_tree.rs` punya `PartTreeNodeSpec` dengan `slot` dan `z_order` (line 24–42).
- `CutoutSkinSpec` (line 64) dan `SkinPresetSpec` (line 114) sudah ada, tetapi khusus cutout/part tree.
- `cutout_rig.rs` punya `CutoutViewsSpec` dengan `front`, `three_quarter`, `side`, `back` (line 53–62).

**Gap:** model slot/attachment/skin belum generik. Belum ada attachment mesh/region/path yang bisa dipasang ke slot mana pun di luar cutout.

**Nilai adopsi:** tinggi untuk ekspresi, outfit, senjata, aksesori, dan variasi view.

### 5.3 Draw order timeline

**Spine:** draw order bisa dianimasikan; satu attachment bisa pindah depan/belakang selama animasi.

**Aetheria saat ini:** `z_order` statis di `PartTreeNodeSpec` dan `SkinSlotOverrideSpec`; `mask_layer` hanya menaikkan z-order relatif (cutout_rig.rs line 614–619).

**Gap:** belum ada timeline draw order.

**Nilai adopsi:** sedang. Berguna untuk rambut, lengan, mantel, dan interaksi objek di 2.5D.

### 5.4 Deform timeline

**Spine:** mesh attachment punya vertex deform yang bisa dianimasikan per frame. Ini berbeda dari skinning biasa: deform adalah offset vertex yang di-key.

**Aetheria saat ini:**

- `skin25d.rs` sudah punya DQS (dual quaternion skinning) untuk mesh 2.5D (line 1–20, 220+).
- Deformasi terjadi karena pose bone, bukan karena keyframe vertex.

**Gap:** belum ada timeline deform per-vertex.

**Nilai adopsi:** sedang. DQS sudah cukup untuk banyak kasus; deform timeline berguna untuk ekspresi kain, mulut, dan bentuk kartun yang tidak bisa dicapai skinning saja.

### 5.5 Clipping attachment

**Spine:** clipping attachment memotong gambar lain; 4.3 menambahkan convex dan inverse clipping.

**Aetheria saat ini:** `mask_layer` hanya mengatur z-order; tidak memotong geometri (cutout_rig.rs line 614–619).

**Gap:** belum ada clipping geometris untuk attachment cutout.

**Nilai adopsi:** sedang. Berguna untuk lengan di dalam lengan baju, rambut di belakang badan, dan aksesori yang harus terpotong rapi.

### 5.6 Event timeline

**Spine:** event keyed di animation; runtime memanggil listener saat waktu melewati event. Event bisa membawa data (string, int, float).

**Aetheria saat ini:**

- `channel_motion.rs` punya `ChannelEvent` dan `ChannelMotionDoc.events` (line 100–121).
- Event yang didukung masih terbatas pada kanal diskret seperti `lookAtCamera` dan pose tangan (line 464–494).

**Gap:** belum ada event timeline generik dengan payload untuk footstep, suara, VFX, atau marker.

**Nilai adopsi:** tinggi. Event adalah penghubung animation ke audio, efek, dan gameplay/film cues.

### 5.7 Constraint

**Spine:** IK, transform, path, physics, slider.

**Aetheria saat ini:**

- `constraints.rs` punya `CopyLocation`, `CopyRotation`, `LimitLocation`, `LimitRotation`, `TrackTo`, `Floor`, `FollowPath` (line 54–100).
- `skeleton.rs` punya 2-bone IK dan ground lock (line 272–296).
- `bake.rs` punya physics bake deterministik (line 74+).
- `spring.rs`, `vrm_spring.rs`, dan `cloth_sim.rs` sudah ada untuk secondary motion.

**Gap:** belum ada slider constraint, transform constraint yang mencakup scale/shear, dan path constraint yang selengkap Spine.

**Nilai adopsi:** sedang. Jangan menduplikasi physics/IK yang sudah ada; fokus pada slider dan transform mix.

### 5.8 Renderer dan draw data

**Spine:** renderer menerima slot, attachment, dan draw order; runtime tidak mengasumsikan renderer tertentu.

**Aetheria saat ini:** `RigRenderer` dan `DrawItem` sudah menjadi lapisan render; `cutout_rig.rs` membangun draw item per part; `turnaround_bake.rs` merender ke RGBA.

**Gap:** bukan gap besar. Yang perlu dijaga adalah agar `AnimationState` tidak bocor ke renderer dan tetap menghasilkan draw data yang sama.

---

## 6. Audit kondisi Aetheria

### 6.1 Universal Motion

`aetheria-motion/src/contract.rs` mendefinisikan `aetheria.universal-motion/v1`:

- `UniversalDomain`: `Rig`, `Object`, `Camera`, `Html2d`, `Svg`, `Text`, `Shape`, `Effects` (line 21–30).
- `UniversalChannelTrack`: `target_id`, `channel`, `weight`, `blend_mode`, `keys` (line 155–164).
- `UniversalMotionDoc`: `actors`, `objects`, `cameras`, `custom_channels`, `timeline`, `channels` (line 193–211).

`aetheria-motion/src/runtime.rs` membangun layer berprioritas dan menghormati `Override` vs `Additive` (line 198–232). `overlay.rs` mengevaluasi layer tersebut (line 123–169).

**Kesimpulan:** Aetheria sudah punya **layer stack channel**, tetapi belum punya **clip track stack**.

### 6.2 Rig dan pose

`aetheria-rig/src/skeleton.rs`:

- `SkeletonPose` menyimpan `root_pos`, `root_yaw_rad`, `pelvis_offset`, `squash_stretch`, `local_rot`, dan target IK kaki/tangan (line 286–297).
- `blend_upper` mencampur upper body (line 325).
- `blend_full` mencampur seluruh bone, pelvis, dan target IK (line 348).

`aetheria-rig/src/constraints.rs` menyediakan constraint stack (line 54–100).

`aetheria-rig/src/motion.rs` mengevaluasi timeline beat per aktor (line 17–48).

**Kesimpulan:** evaluasi pose dan blending sudah ada; yang belum adalah playback clip yang mengatur kapan dan bagaimana pose itu diputar.

### 6.3 Cutout dan multi-view

`aetheria-rig/src/cutout_rig.rs`:

- `CutoutViewsSpec` punya `front`, `three_quarter`, `side`, `back` (line 53–62).
- View swap memakai `cos_facing` dengan threshold (line 539–550):
  - `cos < -0.57` → `back` jika tersedia; jika tidak, jatuh ke `front`.
  - `|cos| < 0.38` → `side` jika tersedia.
  - `|cos| < 0.80` → `three_quarter` jika tersedia.
  - `|cos| < 0.57` → `side` jika `three_quarter` tidak tersedia.
  - selain itu → `front`.
- `mask_layer` hanya menaikkan z-order relatif (line 614–619).

**Kesimpulan:** cutout sudah punya multi-view dan skin, tetapi belum punya clipping dan draw order animation.

### 6.4 Skin dan part tree

`aetheria-rig/src/part_tree.rs`:

- `PartTreeNodeSpec` dengan `slot`, `bone`, `local_offset`, `z_order`, `visible` (line 24–42).
- `CutoutSkinSpec` dengan `overrides` (line 64–70).
- `SkinPresetSpec` dengan `skins` dan `palette_swap` (line 114–122).

**Kesimpulan:** konsep skin sudah ada, tetapi masih terikat pada cutout/part tree. Generalisasi ke attachment generik adalah pekerjaan P1.

### 6.5 Deformasi 2.5D

`aetheria-rig/src/skin25d.rs`:

- DQS untuk mesh 2.5D (line 1–20).
- `build_skinned_attachment_mesh_with_pivot` membangun mesh grid yang dideformasi oleh bone chain (line 220+).
- `warp25d.rs` punya MLS pin warp (`WarpPinSpec`, `apply_warp_override_to_mesh`) untuk deformasi prosedural berbasis pin, bukan keyframe vertex.

**Kesimpulan:** deformasi pose-driven dan pin warp sudah ada; deform timeline per-vertex belum.

### 6.6 Fisika dan secondary motion

- `aetheria-rig/src/bake.rs`: `PhysicsBake` deterministik (line 74+).
- `aetheria-rig/src/spring.rs`: `SpringParams` dan `evaluate_stateless_spring` (line 8–40).
- `aetheria-rig/src/vrm_spring.rs`: `VrmSpringChain`, `VrmSpringRuntime`, `apply_vrm_spring_bones` (line 30, 322, 330).
- `aetheria-rig/src/cloth_sim.rs`: cloth simulation.

**Kesimpulan:** jangan menambah physics constraint ala Spine kecuali ada gap yang terbukti. Fokus pada playback dan event.

### 6.7 Turnaround dan visual hull

- `aetheria-rig/src/turnaround_bake.rs`: `TurnaroundBakeConfig` (line 31), `bake_mesh_turnaround` (line 464), metadata `aetheria.turnaround-atlas/v1`, QA `pivotDriftPx`, `bboxHeightVarPct`, `missingFrames`, `adjacentSilhouetteIou` (line 5–6).
- `aetheria-rig/src/visual_hull.rs`: `reconstruct_visual_hull` (line 87), `reconstruct_visual_hull_glb` (line 390).
- `aetheria-engine/src/tool/rig_studio.rs`: action `visual_hull` dan `bake_turnaround` (line 27, 757–758).
- `aetheria-engine/src/tool/generate_image.rs`: preset `cutout_front`, `cutout_side`, `cutout_back`, `turnaround_sheet` (line 37–38, 65–70).
- `aetheria-engine/src/tool/image_to_3d.rs`: sidecar Image-to-3D (line 18+, 120–140, 254–259).

**Kesimpulan:** jalur 360° sudah punya alat; Spine bukan pengganti jalur ini.

### 6.8 Motion clip dan control rig

`aetheria-rig/src/motion_clip_def.rs`:

- `MotionClipDef` berisi `id`, `duration_sec`, `looping`, dan `keys: Vec<ControlRigKeyframe>` (line 21–29).
- Batas 64 KiB / 256 keys / 120 detik (line 13–15).
- `sample_pose` mengevaluasi pose dari keys (line 177).

`aetheria-rig/src/control_rig.rs`:

- `ControlRigPose` (line 141), `ControlRigKeyframe` (line 353), dan `evaluate_control_rig_pose` (line 396).

**Kesimpulan:** Aetheria sudah punya clip keyframe dan evaluator pose. Yang belum adalah track stack yang memutar beberapa clip dengan mix/queue/event. `AnimationClip` bisa dimulai dari `MotionClipDef` yang diperluas, bukan format baru.

---

## 7. Analisis gap

### 7.1 Tabel gap

| Konsep Spine | Kondisi Aetheria (`HEAD` pasca P0–P3) | Gap Sisa | Prioritas |
|---|---|---|---|
| `AnimationState` multi-track | `animation_state.rs` (`AnimationState`, mixDuration, queue, hold_last, additive delta) terpasang *(clean-room subset)* | Paritas penuh API runtime Spine C#/TS bukan target | **Implemented (Subset)** |
| Event timeline generik | `AnimationEventKey` + payload event lintas clip di `animation_state.rs` | — | **Implemented (Subset)** |
| Skin/attachment swap | `SlotAttachmentTimeline`, `CutoutSkinSpec`, `SkinPresetSpec` | Generalisasi 3D slot lanjutan | **Implemented (Subset)** |
| Draw order timeline | `DrawOrderKey` (`deltaZ` dinamis per slot) di `animation_state.rs` | — | **Implemented (Subset)** |
| Deform timeline | `DeformTimeline` + `apply_2d_vertex_deform` | — | **Implemented (Subset)** |
| Clipping attachment | Geometric & inverted clipping (`clip_mesh_by_convex_polygon_with_mode`) | — | **Implemented (Subset)** |
| Transform constraint | `RigConstraintKind::Transform` (rotation/translate/scale/shear mix) | — | **Implemented (Subset)** |
| Slider & PathChain constraint | `RigConstraintKind::Slider` + `RigConstraintKind::PathChain` di `constraints.rs` | — | **Implemented (Subset)** |
| Physics constraint | `PhysicsBake`, spring, VRM spring, cloth | Sudah ada | Tidak perlu |
| IK | 2-bone IK + ground lock | Sudah ada | Tidak perlu |
| Renderer abstraction | `RigRenderer`, `DrawItem` | Sudah ada | Tidak perlu |

### 7.2 Gap yang paling berdampak

**P0 — AnimationState dan event.**
Ini yang paling terasa karena menyentuh semua gerak: transisi, loop, queue, dan sinkronisasi event. Tanpa ini, penambahan fitur rig lain hanya menambah pose, bukan kualitas animasi.

**P1 — Slot/attachment/skin generik, draw order, deform, clipping.**
Ini memperluas vocabulary 2.5D: ekspresi, outfit, senjata, rambut, lengan, dan masking.

**P2 — Constraint tambahan.**
Berguna, tetapi Aetheria sudah punya constraint stack dan physics. Jangan menduplikasi.

**P3 — Importer Spine.**
Interop opsional; bukan kebutuhan untuk membuat gerak sendiri.

### 7.3 Gap yang bukan gap

- **IK:** sudah ada 2-bone IK dan ground lock. Jangan port IK Spine.
- **Physics:** sudah ada bake/spring/cloth. Jangan port physics constraint Spine.
- **Renderer:** sudah ada `RigRenderer`. Tidak perlu renderer Spine.
- **Format data:** Aetheria sudah punya Universal Motion, `RigFilmSpec`, dan `MotionClipDef`. Jangan membuat format baru hanya karena Spine punya format sendiri.

---

## 8. Desain usulan: Aetheria Animation State v1

### 8.1 Tujuan

Membuat lapisan playback yang:

- memutar satu atau lebih `AnimationClip`;
- mencampur track dengan `mixDuration`, `alpha`, additive, dan hold;
- mengantre clip berikutnya;
- memicu event deterministik;
- menghasilkan `SkeletonPose` dan draw data yang sudah ada;
- tidak menduplikasi Universal Motion atau format frame.

### 8.2 Non-goals

- Tidak membuat editor animasi baru.
- Tidak menggantikan `UniversalMotionDoc`.
- Tidak menyalin format Spine.
- Tidak menambahkan solver IK/physics baru.
- Tidak mengklaim 360° dari Spine.

### 8.3 Model data sketsa

> Sketsa ini bukan API final. Nama dan bentuk bisa berubah setelah audit.

```rust
pub struct AnimationClip {
    pub id: String,
    pub duration: f32,
    pub timelines: Vec<AnimationTimeline>,
    pub events: Vec<AnimationEventKey>,
}

pub enum AnimationTimeline {
    BoneRotation { bone: BoneId, keys: Vec<Key<Quat>> },
    BoneTranslation { bone: BoneId, keys: Vec<Key<Vec3>> },
    BoneScale { bone: BoneId, keys: Vec<Key<Vec3>> },
    SlotAttachment { slot: String, keys: Vec<Key<Option<String>>> },
    DrawOrder { keys: Vec<Key<Vec<String>>> },
    Deform { slot: String, keys: Vec<Key<Vec<[f32; 2]>>> },
}

pub struct Key<T> {
    pub t: f32,
    pub value: T,
    pub ease: Option<String>,
}

pub struct AnimationEventKey {
    pub t: f32,
    pub name: String,
    pub payload: serde_json::Value,
}

pub struct AnimationEvent {
    pub track: usize,
    pub time: f32,
    pub name: String,
    pub payload: serde_json::Value,
}

pub struct TrackState {
    pub clip: Option<AnimationClip>,
    pub time: f32,
    pub alpha: f32,
    pub mix_duration: f32,
    pub time_scale: f32,
    pub looped: bool,
    pub additive: bool,
    pub hold_last: bool,
}

pub struct QueuedClip {
    pub track: usize,
    pub clip: AnimationClip,
    pub delay: f32,
}

pub struct AnimationState {
    pub tracks: Vec<TrackState>,
    pub queue: VecDeque<QueuedClip>,
    pub events: Vec<AnimationEvent>,
}
```

Catatan:

- `AnimationClip` sebaiknya menjadi aset rig yang direferensikan oleh Universal Motion (mis. lewat `MotionClipDef` atau path), bukan array frame yang disimpan di `UniversalMotionDoc`.
- Jika `MotionClipDef` sudah cukup, perluas tipe itu; jangan membuat dua format clip paralel.
- `hold_last` menahan frame terakhir untuk clip non-looping.
- `SlotAttachment` dan `DrawOrder` membutuhkan generalisasi slot/attachment (P1).
- `Deform` membutuhkan mesh 2.5D yang sudah ada di `skin25d`.

### 8.4 Semantik runtime

**Update:**

```text
for each track:
    advance time by dt * time_scale
    if looped: wrap time
    if not looped and time >= duration: hold or finish
    if queued clip exists and current clip finished: start next with mix
```

**Apply:**

```text
pose = setup_pose
for each track in order:
    clip_pose = evaluate(clip, time)
    if additive:
        pose = pose + (clip_pose - setup_pose) * alpha
    else:
        pose = mix(pose, clip_pose, alpha)
```

**Event:**

```text
for each event key crossed between previous_time and current_time:
    emit event once
    if scrubbing backward: do not emit (or emit in reverse mode)
```

**Determinisme:**

- `update(dt)` harus deterministik untuk input yang sama.
- `scrub(t)` harus menghasilkan pose yang sama dengan playback pada waktu `t`.
- Event tidak boleh terpicu dua kali saat scrub bolak-balik.
- Tidak ada alokasi per frame yang tidak perlu; cache evaluasi clip.

### 8.5 Integrasi dengan Universal Motion

Prinsip:

1. **Universal Motion tetap kontrak authoring.** Ia mengatur aktor, objek, kamera, timeline, dan channel.
2. **AnimationState adalah runtime playback.** Ia memutar clip yang direferensikan, bukan menyimpan duplikat frame.
3. **Jangan menambah format frame baru ke Universal Motion.** Ini sejalan dengan `docs/architecture/gerak/README.md` yang melarang duplikasi frame array dan mendorong referensi ke `MotionClipDef`/rig asset.
4. **Mapping ke `SkeletonPose`.** Output `AnimationState` adalah pose dan draw data yang sudah dipakai `SkeletonPose`/`RigRenderer`.
5. **Event bridge.** Event `AnimationState` bisa diteruskan ke `ChannelEvent`/audio/VFX, tetapi payload-nya lebih kaya.

Contoh alur:

```text
UniversalMotionDoc
  actor -> clipRef "walk"
  timeline -> beat "walk" 0..2s
        ↓
AnimationState
  track 0: clip "walk", time 0..2s
  track 1: clip "wave", alpha 0.6, additive
        ↓
SkeletonPose + draw items
        ↓
RigRenderer
```

### 8.6 Failure behavior

Gunakan `[PERIKSA]` untuk:

- clip duration <= 0;
- key time di luar `[0, duration]` dan tidak di-clamp;
- bone/slot yang tidak dikenal;
- event time mundur;
- track index invalid;
- additive clip tanpa setup pose;
- queue yang melebihi batas;
- clip yang mereferensikan dirinya sendiri secara siklik.

### 8.7 QA yang disarankan

- **Determinisme:** dua run dengan input sama menghasilkan pose identik.
- **Crossfade:** transisi 0.25s tidak snap; alpha monoton.
- **Event:** event fired exactly once pada playback; tidak fired saat scrub mundur.
- **Queue:** clip berikutnya mulai setelah clip sebelumnya selesai.
- **Additive:** pose dasar tidak hilang.
- **Hold:** pose terakhir bertahan tanpa reset.
- **Performance:** 10 track, 60 fps, tanpa alokasi besar per frame.

---

## 9. Rencana kerja dan acceptance criteria

### 9.1 P0 — AnimationState mini (vertical slice)

**Lingkup:**

- `AnimationClip` sederhana: bone rotation + event.
- `TrackState` dengan `time`, `alpha`, `mix_duration`, `loop`, `additive`.
- `AnimationState::update(dt)` dan `apply(pose)`.
- Crossfade dua clip.
- Event firing.
- Test determinisme dan event.

**Acceptance:**

- Dua clip bisa crossfade dalam 0.25s.
- Event fired sekali pada playback.
- Scrub ke waktu yang sama menghasilkan pose yang sama.
- Tidak ada perubahan pada `UniversalMotionDoc` schema.

### 9.2 P1 — Slot/attachment/skin generik + draw order + deform + clipping

**Lingkup:**

- Generalisasi slot/attachment di luar cutout.
- `SlotAttachment` timeline.
- `DrawOrder` timeline.
- Deform timeline untuk mesh `skin25d`.
- Clipping attachment (mulai dari rectangular/convex; inverse clipping nanti).

**Acceptance:**

- Skin swap mengubah attachment tanpa rebuild skeleton.
- Draw order berubah selama animasi.
- Deform mesh mengikuti keyframe.
- Clipping memotong gambar, bukan hanya z-order.

### 9.3 P2 — Constraint tambahan

**Lingkup:**

- Slider constraint untuk pose reusable.
- Transform constraint dengan rotasi/translasi/scale/shear mix.
- Path constraint yang lebih lengkap.

**Acceptance:**

- Slider bisa memicu/mencampur animation.
- Transform constraint menghasilkan pose yang sama dengan perhitungan manual.
- Tidak menduplikasi IK/physics yang sudah ada.

### 9.4 P3 — Importer Spine opsional

**Lingkup:**

- Importer file Spine milik user, di balik feature flag.
- Tidak menyertakan runtime Spine.
- Dokumentasi lisensi dan atribusi.
- Review legal sebelum rilis.

**Acceptance:**

- File Spine valid bisa dibaca menjadi `AnimationClip` Aetheria.
- File invalid menghasilkan `[PERIKSA]` yang jelas.
- Tidak ada kode Spine yang di-vendor.

### 9.5 Urutan kerja yang disarankan

```text
P0: clip + track + mix + event
  → test determinisme
  → integrasi ke SkeletonPose
P1: slot/attachment/skin generik
  → draw order
  → deform
  → clipping
P2: slider/transform/path
P3: importer opsional
```

Jangan mulai dari P1/P2 sebelum P0 stabil, karena semua fitur lain bergantung pada playback yang benar.

---

## 10. Kaitan dengan rotasi 360° raster

Spine tidak menyelesaikan 360° raster. Ini perlu ditegaskan karena dua masalah berbeda:

1. **Gerak 2D:** karakter cutout bisa walk, wave, attack, dan ekspresi dengan skeleton + mesh deform. Spine-style `AnimationState` membantu di sini.
2. **Rotasi 360°:** karakter raster harus terlihat benar dari depan, samping, belakang, dan segala sudut. Satu raster tidak punya informasi untuk sisi belakang.

Jalur yang sudah ada di Aetheria:

- **Cutout multi-view:** `front`, `three_quarter`, `side`, `back` (cutout_rig.rs line 53–62).
- **Turnaround atlas:** `bake_mesh_turnaround` (turnaround_bake.rs line 464).
- **Visual hull:** `reconstruct_visual_hull` (visual_hull.rs line 87).
- **Image-to-3D sidecar:** `image_to_3d` (image_to_3d.rs line 18+).
- **Generate image presets:** `cutout_back`, `turnaround_sheet` (generate_image.rs line 37–38, 65–70).

Kombinasi yang jujur:

| Tujuan | Jalur |
|---|---|
| Gerak 2D dari cutout | Spine-style `AnimationState` + cutout rig |
| Rotasi terbatas 4/8 arah | Cutout multi-view + turnaround atlas |
| Rotasi 360° sejati | 3D/VRM atau image-to-3D + rig + bake atlas |
| 360° tanpa model generatif | Multi-view visual hull (jika ada 2–4 view) |

Jangan menjanjikan "Spine membuat raster 360°". Itu tidak benar secara teknis.

---

## 11. Risiko dan keputusan terbuka

### 11.1 Risiko

| Risiko | Dampak | Mitigasi |
|---|---|---|
| Lisensi Spine | Kontaminasi lisensi, distribusi | Clean-room; jangan vendor; review legal |
| Scope creep | P0 molor karena P1/P2 | Vertical slice; satu gap per batch |
| Duplikasi format | Universal Motion dan AnimationClip saling tumpang tindih | AnimationClip sebagai aset rig; Universal Motion tetap orkestrasi |
| Determinisme | Hasil render berbeda antar run | Test scrub/playback; cache evaluasi |
| Event ganda | Audio/VFX dobel | Deduplikasi event; reverse-scrub policy |
| Performance | Banyak track/alokasi | Cache, SoA, batas track |
| Authoring UI | Clip tidak bisa diedit | Mulai dari tool/API, UI belakangan |
| Importer Spine | Legal dan maintenance | Feature flag; review; jangan core |

### 11.2 Keputusan terbuka

1. **Apakah Aetheria benar-benar butuh importer Spine?**
   - Jika ya, untuk siapa? Pengguna yang sudah punya lisensi Spine?
   - Apakah cukup export ke glTF/PNG sequence?

2. **Apa aset clip kanonik?**
   - `MotionClipDef` yang sudah ada?
   - File glTF animation?
   - Format baru `AnimationClip`?

3. **Apakah draw order animation dibutuhkan untuk 2.5D?**
   - Jika ya, bagaimana interaksinya dengan `z_order` statis dan `mask_layer`?

4. **Apakah deform per-vertex dibutuhkan?**
   - DQS sudah cukup untuk banyak kasus.
   - Deform timeline menambah kompleksitas authoring.

5. **Apakah slider/transform constraint prioritas?**
   - Mungkin setelah P0/P1, bukan sekarang.

6. **Bagaimana kebijakan event saat scrub?**
   - Tidak fire saat scrub?
   - Fire sekali saat playback?
   - Fire saat reverse playback?

### 11.3 Rekomendasi keputusan

- **Tidak** menambahkan Spine Runtime sebagai dependency.
- **Ya** mengadopsi konsep `AnimationState`, slot/attachment/skin, draw order, event.
- **Tidak** membuat format frame baru di Universal Motion.
- **Ya** memakai `MotionClipDef`/rig asset sebagai referensi clip.
- **Tidak** menjanjikan 360° dari Spine.
- **Opsional** importer Spine setelah P0–P2 stabil dan legal review.

> **Ringkas:** ambil polanya, bukan kodenya. Yang paling layak diadopsi adalah `AnimationState` track stack, event timeline, dan slot/attachment/skin generik. Untuk 360° raster, tetap gunakan multi-view/3D, bukan Spine.

---

## 12. Referensi

### 12.1 Spine Runtimes

- Repo: <https://github.com/EsotericSoftware/spine-runtimes>
- README (lisensi & gambaran): <https://github.com/EsotericSoftware/spine-runtimes/blob/4.3/README.md>
- LICENSE: <https://github.com/EsotericSoftware/spine-runtimes/blob/4.3/LICENSE>
- Runtime Architecture: <https://esotericsoftware.com/spine-runtime-architecture>
- API Reference 4.3: <https://esotericsoftware.com/spine-api-reference>
- Applying Animations: <https://esotericsoftware.com/spine-applying-animations>
- Runtime Skeletons: <https://esotericsoftware.com/spine-runtime-skeletons>
- Runtime Skins: <https://esotericsoftware.com/spine-runtime-skins>
- Spine 4.3 release: <https://esotericsoftware.com/blog/Spine-4.3-released>
- CHANGELOG 4.3: <https://github.com/EsotericSoftware/spine-runtimes/blob/4.3/CHANGELOG.md>

### 12.2 Aetheria

- `core/aetheria-motion/src/contract.rs` — Universal Motion contract.
- `core/aetheria-motion/src/runtime.rs` — layer runtime.
- `core/aetheria-motion/src/overlay.rs` — additive/override blending.
- `core/aetheria-rig/src/skeleton.rs` — `SkeletonPose`, IK, `blend_upper`, `blend_full`.
- `core/aetheria-rig/src/motion_clip_def.rs` — `MotionClipDef` dan `sample_pose`.
- `core/aetheria-rig/src/control_rig.rs` — `ControlRigKeyframe`, `ControlRigPose`, evaluator.
- `core/aetheria-rig/src/constraints.rs` — constraint stack.
- `core/aetheria-rig/src/channel_motion.rs` — channel motion dan event.
- `core/aetheria-rig/src/part_tree.rs` — slot, skin, z-order.
- `core/aetheria-rig/src/cutout_rig.rs` — cutout multi-view dan mask.
- `core/aetheria-rig/src/skin25d.rs` — DQS 2.5D.
- `core/aetheria-rig/src/warp25d.rs` — MLS pin warp 2.5D.
- `core/aetheria-rig/src/bake.rs` — physics bake.
- `core/aetheria-rig/src/spring.rs`, `vrm_spring.rs`, `cloth_sim.rs` — secondary motion.
- `core/aetheria-rig/src/turnaround_bake.rs` — turnaround atlas.
- `core/aetheria-rig/src/visual_hull.rs` — visual hull.
- `core/aetheria-engine/src/tool/rig_studio.rs` — tool `visual_hull`, `bake_turnaround`.
- `core/aetheria-engine/src/tool/generate_image.rs` — preset cutout/turnaround.
- `core/aetheria-engine/src/tool/image_to_3d.rs` — sidecar Image-to-3D.
- `docs/architecture/gerak/README.md` — roadmap gerak.
- `docs/architecture/gerak/UNIVERSAL-MOTION-SPEC.md` — kontrak Universal Motion.
- `docs/architecture/raster-360/RASTER-TO-360-RESEARCH.md` — riset 360° raster.

### 12.3 Catatan akses

Dokumentasi Spine diakses pada 2026-12-03. Lisensi dapat berubah; periksa kembali sebelum implementasi.

---

## 13. Lampiran

### 13.1 Peta bukti kode

| Klaim | Bukti |
|---|---|
| Universal Motion punya domain dan channel track | `core/aetheria-motion/src/contract.rs` line 21–30, 155–164, 193–211 |
| Layer runtime menghormati additive/override | `core/aetheria-motion/src/runtime.rs` line 198–232; `overlay.rs` line 123–169 |
| Pose bisa crossfade upper/full | `core/aetheria-rig/src/skeleton.rs` line 325, 348 |
| Clip keyframe dan evaluator pose | `core/aetheria-rig/src/motion_clip_def.rs` line 21–29, 177; `control_rig.rs` line 141, 353, 396 |
| Constraint stack sudah ada | `core/aetheria-rig/src/constraints.rs` line 54–100 |
| Event channel terbatas | `core/aetheria-rig/src/channel_motion.rs` line 100–121, 464–494 |
| Slot/skin/z-order ada | `core/aetheria-rig/src/part_tree.rs` line 24–70, 114–122 |
| Cutout multi-view | `core/aetheria-rig/src/cutout_rig.rs` line 53–62, 539–550 |
| `mask_layer` hanya z-order | `core/aetheria-rig/src/cutout_rig.rs` line 614–619 |
| DQS 2.5D | `core/aetheria-rig/src/skin25d.rs` line 1–20, 220+ |
| MLS pin warp 2.5D | `core/aetheria-rig/src/warp25d.rs` line 15, 147 |
| Physics bake | `core/aetheria-rig/src/bake.rs` line 74+ |
| Turnaround atlas | `core/aetheria-rig/src/turnaround_bake.rs` line 31, 464 |
| Visual hull | `core/aetheria-rig/src/visual_hull.rs` line 87, 390 |
| Tool visual hull/bake | `core/aetheria-engine/src/tool/rig_studio.rs` line 27, 757–758 |
| Preset cutout back/turnaround | `core/aetheria-engine/src/tool/generate_image.rs` line 37–38, 65–70 |
| Image-to-3D sidecar | `core/aetheria-engine/src/tool/image_to_3d.rs` line 18+, 120–140, 254–259 |

### 13.2 Pseudocode event handling

```text
fn update_track(track, dt):
    prev = track.time
    track.time += dt * track.time_scale
    if track.looped:
        track.time = wrap(track.time, track.duration)
    else:
        track.time = min(track.time, track.duration)
    emit_events_between(track.clip, prev, track.time)
    if track.time >= track.duration and track.queue has next:
        start_next(track)
```

### 13.3 Checklist adopsi

- [x] Tetapkan apakah target utama 2D cutout, 2.5D, atau 3D/VRM.
- [x] Audit `MotionClipDef` dan `TimelineBeat` untuk memastikan clip source.
- [x] Tulis kontrak `AnimationState` sebelum implementasi.
- [x] Buat vertical slice P0 dengan dua clip dan satu event.
- [x] Ukur determinisme dan performance.
- [x] Review lisensi sebelum menyentuh file/data Spine (clean-room JSON converter di balik `--features spine-importer`).
- [x] Jangan menambahkan dependency Spine ke `Cargo.toml`/`package.json`.

### 13.4 Glosarium singkat

- **Additive:** animation yang menambahkan delta di atas pose dasar.
- **Attachment:** isi slot yang digambar.
- **Clip:** satu unit animation dengan duration dan timeline.
- **Crossfade:** peralihan bertahap antar clip.
- **Deform:** offset vertex yang dianimasikan.
- **Draw order:** urutan gambar.
- **Event:** penanda waktu yang memicu aksi.
- **Hold:** menahan pose terakhir.
- **Mix duration:** durasi crossfade.
- **Queue:** antrean clip berikutnya.
- **Skin:** set attachment per slot.
- **Slot:** tempat logis untuk attachment.
- **Track:** lapisan playback.

---

**Catatan implementasi:** P0–P3 clean-room (`AnimationState`, slot/drawOrder/deform, convex & inverse clipping, `Transform`/`Slider`/`PathChain`, dan importer `--features spine-importer`) telah diimplementasikan dan diverifikasi — lihat [`SPINE-ADOPTION-IMPLEMENTATION-REPORT.md`](SPINE-ADOPTION-IMPLEMENTATION-REPORT.md).
