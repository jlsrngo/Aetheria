# Laporan Roadmap — Paritas Kemampuan Animasi Blender di Aetheria

- **Tanggal:** 10 Desember 2026
- **Tujuan:** daftar kerja lengkap menuju **paritas kemampuan membuat animasi** dengan Blender — bukan meniru Blender secara keseluruhan (UI, Python API, dan kompatibilitas biner DNA di luar scope, lihat §5).
- **Referensi Blender:** `github.com/blender/blender` — pin laporan `7946f97e8a802c8f24e322da956340a1ee17bafc` (2026-12-09), terverifikasi langsung ke kode pada HEAD `ff479df` (clone blobless lokal). Semua path Blender di dokumen ini sudah dicek dengan `git ls-tree`/`git show` di commit tersebut.
- **Kondisi Aetheria saat dokumen dibuat:** HEAD `bfec53a` (refactor pengelompokan folder selesai & ter-push).
- **Status:** rencana kerja — belum ada modul di dokumen ini yang dikerjakan. Mengubah daftar modul/aturan di dokumen ini tunduk pada aturan approval-gated `AGENTS.md` §1.5.

---

## 0. Cara membaca & aturan main

- **44 modul baru** (bukan crate baru). Semua masuk ke crate pemilik yang sudah ada (fix-at-the-owner, `docs/ARCHITECTURE.md` §3). Tidak ada crate baru kecuali pemicu di §6 terpenuhi.
- Blender tidak memakai *crate* (basis C/C++, dibangun CMake sebagai *library* `bf_*`). Konversi hitungan: **33 modul level-atas `source/blender/`** (termasuk `editors/` dengan **51 submodul**) + **28 `intern/`** + **28 `extern/`** ≈ **139 direktori modul**. Aetheria menaungi modul-modul itu hanya dengan **12 workspace members** — granularitasnya memang lebih kasar, jadi "44 modul lagi" dihitung pada granularitas mekanisme/fitur, bukan direktori.
- Kolom **Owner** memakai konvensi folder yang berlaku sekarang: algoritma di `src/core/<group>/` (atau folder grup render/scene-core yang setara), deklaratif di `src/lang/`, path publik lama tetap valid via re-export. Detail pembuatan: `docs/ARCHITECTURE.md` §3.
- Kolom **Gate** = verifikasi minimal per modul sebelum dianggap selesai.

## 1. Distribusi 44 modul

| Crate pemilik | Jumlah | Modul |
|---|---|---|
| `core/motion` | 7 | M01, M02, M03, M04, M05, M10, M11 |
| `core/rigging` | 4 | M06, M07, M08, M09 |
| `core/geometry` | 8 | M15, M24, M25, M26, M27, M28, M29, M44 |
| `core/scene-core` | 6 | M12, M14, M17, M18, M19, M41 |
| `core/render-gpu` | 3 | M33, M34, M35 |
| `core/render-cpu` | 4 | M36, M38, M39, M40 |
| `core/material` | 1 | M37 |
| `core/conditioning` | 1 | M30 |
| `core/audio` | 2 | M42, M43 |
| `apps` (Studio) | 8 | M13, M16, M20, M21, M22, M23, M31, M32 |
| **Total** | **44** | |

Fase eksekusi: Fase 1 (M01–M02) → Fase 2 (M03–M04) → Fase 3 (M05–M09) → Fase 4 (M10–M13) → Fase 5 (M14–M16) → Fase 6 (M17–M23) → Fase 7 (M24–M32) → Fase 8 (M33–M41) → Fase 9 (M42–M43) → Fase 10 (M44). Fase 4–5 opsional tergantung jalur produksi (live-action / 2D).

## 2. Fondasi yang sudah ada — jangan dibangun ulang

- **Animasi inti:** keyframe + kurva easing/interpolasi custom, blending NLA/layer + koordinasi konflik, `UniversalMotionDoc` → IR, shape keys + lip-sync RMS (`core/motion`, `core/rigging`).
- **Rig & solver:** `RigSystem`, constraints + `DriverChannel`, IK FABRIK/SDLS/2-bone/cone-limited, binding GVB/CoR/heat, deformasi DQS/LBS, hygiene lint, `retarget_pose_from`.
- **Simulasi:** JoltPhysics (rigid body, ragdoll, character), XPBD cloth/strands, springs sekunder, particle emitter, volume smoke/fluid (`core/motion`).
- **Modeling:** primitives, boolean CSG, bevel/extrude/inset/solidify, sweep/loft/surfaces, sculpt 10 mode, modifiers (Mirror/Subsurf/Bevel/Solidify/Array/Lattice/Curve/dst.), Geometry Nodes DAG + field evaluator, repair/remesh/quadrification/UV (`core/geometry`, `core/conditioning`).
- **Material & render dasar:** MaterialGraph IR + baker 3D, renderer GPU toon/G-buffer, CPU path tracer (termasuk SSS & hair BSDF), denoiser, sequencer dasar + FFmpeg export.

## 3. Daftar modul per fase

### Fase 1 — Data animasi yang benar (`core/motion`)

| No | Modul baru | Owner | Referensi Blender (terverifikasi) | Gate |
|---|---|---|---|---|
| M01 | F-Curve modifiers + mode ekstrapolasi per-kurva/strip/action | `core/motion/src/core/timeline/fcurve_modifiers.rs` (+ `interpolation.rs`, `ir/contract.rs`) | `makesdna/DNA_anim_enums.h`: `eFModifier_Types` = Generator, FN Generator, Envelope, Cycles, Noise, Limits, Stepped, Smooth; `DNA_anim_types.h`: `ListBaseT<FModifier> modifiers` + field ekstrapolasi | `cargo test -p motion` (oracle kurva per tipe modifier) |
| M02 | Evaluasi driver | `core/motion/src/core/timeline/driver_eval.rs` | `animrig/intern/driver.cc`: `evaluate_driver_from_rna_pointer`, `evaluate_driver`; `blenkernel/intern/fcurve_driver.cc` | `cargo test -p motion` |

### Fase 2 — Determinisme simulasi (`core/motion`)

| No | Modul baru | Owner | Referensi Blender (terverifikasi) | Gate |
|---|---|---|---|---|
| M03 | Point cache / sim bake | `core/motion/src/core/sim/pointcache.rs` | `blenkernel/BKE_pointcache.h`, `makesdna/DNA_pointcache_types.h`, `blenkernel/intern/pointcache.cc` | `cargo test -p motion` (roundtrip cache per frame) |
| M04 | Sistem partikel rambut penuh (emisi dari mesh + dinamika) | `core/motion/src/core/sim/` (perluas `particles.rs`) | `blenkernel/intern/particle_system.cc`, `particle_distribute.cc`, `particle_child.cc`; `makesdna/DNA_particle_types.h`; `simulation/intern/hair_volume.cc` | `cargo test -p motion` |

### Fase 3 — Kualitas pose & input gerak

| No | Modul baru | Owner | Referensi Blender (terverifikasi) | Gate |
|---|---|---|---|---|
| M05 | Import mocap (BVH/FBX/USD → actions) | `core/motion/src/core/timeline/mocap_import.rs` | `source/blender/io/fbx/`, `io/usd/` (importer ada di kedua submodul) | `cargo test -p motion` |
| M06 | Whole-body IK (multi-constraint, gaya iTaSC) | `core/rigging/src/solve/whole_body_ik.rs` | `intern/itasc/`, `intern/iksolver/`, `source/blender/ikplugin/` | `cargo test -p rigging` (oracle) |
| M07 | IK/FK snap + space switching | `core/rigging/src/core/drivers/ikfk_snap.rs` | `animrig/intern/visualkey.cc` | `cargo test -p rigging` |
| M08 | Retarget clip antar-rig beda proporsi | `core/rigging/src/core/graph/clip_retarget.rs` | `editors/armature/` (retarget ops); fondasi `retarget_pose_from` sudah ada | `cargo test -p rigging` |
| M09 | Kelengkapan constraint (copy location/rotation/scale/transforms, limit loc/rot/scale, parent space/inverse) | `core/rigging/src/core/drivers/constraints.rs` (perluasan) | `blenkernel/intern/constraint.cc` | `cargo test -p rigging` |

### Fase 4 — Tracking / live-action mix (opsional)

| No | Modul baru | Owner | Referensi Blender (terverifikasi) | Gate |
|---|---|---|---|---|
| M10 | Tracking solver (deteksi & lacak fitur, autotrack) | `core/motion/src/core/timeline/tracking_solve.rs` | `intern/libmv/libmv/tracking/`, `autotrack/`, `simple_pipeline/` | `cargo test -p motion` |
| M11 | Camera solve (multiview / bundle adjustment) | `core/motion/src/core/timeline/camera_solve.rs` | `intern/libmv/libmv/multiview/`, `numeric/` | `cargo test -p motion` |
| M12 | Mask datablock (rotoscoping) | `core/scene-core/src/masks/` | `makesdna/DNA_mask_types.h`, `editors/mask/` | `cargo test -p scene-core` |
| M13 | Clip editor (marker tracking) | `apps` (Studio) | `editors/space_clip/` | `npm run typecheck` + vitest terkait |

### Fase 5 — Animasi 2D Grease Pencil (opsional)

| No | Modul baru | Owner | Referensi Blender (terverifikasi) | Gate |
|---|---|---|---|---|
| M14 | Datablock Grease Pencil (layers/frames/strokes) | `core/scene-core/src/grease_pencil/` | `makesdna/DNA_grease_pencil_types.h`; `blenkernel/intern/grease_pencil.cc` | `cargo test -p scene-core` |
| M15 | Operasi GP: strokes, fills, simplify, modifiers, vertex groups | `core/geometry/src/grease_pencil/` | `grease_pencil_attributes.cc`, `grease_pencil_fills.cc`, `grease_pencil_modifiers.cc`, `grease_pencil_vertex_groups.cc`, `grease_pencil_convert_legacy.cc` (semua di `blenkernel/intern/`) | `cargo test -p geometry` |
| M16 | Editor Grease Pencil (gambar 2D + timing/frames) | `apps` (Studio) | `editors/grease_pencil/`, `draw/engines/gpencil/` | `npm run typecheck` + vitest terkait |

### Fase 6 — Produksi & assembly animasi

| No | Modul baru | Owner | Referensi Blender (terverifikasi) | Gate |
|---|---|---|---|---|
| M17 | Asset library (katalog + library service) | `core/scene-core/src/asset_library.rs` | `asset_system/intern/asset_library.cc`, `asset_library_service.cc`, `asset_catalog_tree.cc` | `cargo test -p scene-core` |
| M18 | Linked datablocks / append antar-file | `core/scene-core` (`datablocks.rs`) | `source/blender/blenloader/`, `asset_system/` | `cargo test -p scene-core` |
| M19 | Sequencer strip penuh (meta/sound/movieclip/mask, transisi, strip modifiers) | `core/scene-core/src/sequencer/` | `makesdna/DNA_sequence_types.h`: `STRIP_TYPE_IMAGE/META/SCENE/MOVIE/SOUND/MOVIECLIP/MASK/CROSS/ADD/SUB…` | `cargo test -p scene-core` |
| M20 | Graph editor (F-Curve) | `apps` (Studio) | `editors/space_graph/` | `npm run typecheck` + vitest terkait |
| M21 | Dope sheet (action editor) | `apps` (Studio) | `editors/space_action/` | `npm run typecheck` + vitest terkait |
| M22 | NLA editor | `apps` (Studio) | `editors/space_nla/` | `npm run typecheck` + vitest terkait |
| M23 | Asset browser | `apps` (Studio) | `editors/asset/` | `npm run typecheck` + vitest terkait |

### Fase 7 — Kedalaman modeling (pendalaman di crate yang ada)

| No | Modul baru | Owner | Referensi Blender (terverifikasi) | Gate |
|---|---|---|---|---|
| M24 | Text object (datablock + generator) | `core/geometry/src/core/model/text_object.rs` | `makesdna/DNA_text_types.h`, `source/blender/blenfont/`, `editors/space_text/` | `cargo test -p geometry` |
| M25 | Metaball object | `core/geometry/src/core/csg/metaball.rs` | `editors/metaball/` (padanan SDF sudah ada di `csg/sdf.rs`) | `cargo test -p geometry` |
| M26 | Lattice object + editing | `core/geometry/src/core/shaping/lattice.rs` | `editors/lattice/` (modifier Lattice sudah ada) | `cargo test -p geometry` |
| M27 | Pointcloud object | `core/geometry/src/core/model/pointcloud.rs` | `makesdna/DNA_pointcloud_types.h`, `editors/pointcloud/` | `cargo test -p geometry` |
| M28 | Sculpt dyntopo/trim (topologi dinamis) | `core/geometry/src/core/shaping/` (perluas sculpt) | `editors/sculpt_paint/` | `cargo test -p geometry` |
| M29 | Kedalaman curve object (bezier/NURBS, bevel/taper object) | `core/geometry/src/core/shaping/curves.rs` (perluasan) | `makesdna/DNA_curve_types.h`, `editors/curve/`, `editors/curves/` | `cargo test -p geometry` |
| M30 | Paritas quadriflow/dualcon (retopo otomatis) | `core/conditioning/src/quad.rs` (perluasan) | `intern/quadriflow/`, `intern/dualcon/` | `cargo test -p conditioning` |
| M31 | UV editor | `apps` (Studio) | `editors/uvedit/` | `npm run typecheck` + vitest terkait |
| M32 | Mask/image editors | `apps` (Studio) | `editors/space_image/`, `editors/mask/` | `npm run typecheck` + vitest terkait |

### Fase 8 — Paritas render untuk hasil animasi

| No | Modul baru | Owner | Referensi Blender (terverifikasi) | Gate |
|---|---|---|---|---|
| M33 | SSGI/SSR + ambient occlusion GPU | `core/render-gpu/src/pipeline/` | `draw/engines/eevee/eevee_ambient_occlusion.cc` (+ raytrace engine) | `cargo test -p render-gpu` |
| M34 | Light probes + planar reflection | `core/render-gpu/src/pipeline/` | `draw/engines/eevee/eevee_lightprobe.cc`, `eevee_lightprobe_planar.cc`, `eevee_lightprobe_sphere.cc` | `cargo test -p render-gpu` |
| M35 | Volumetrics GPU | `core/render-gpu/src/pipeline/` | `draw/engines/eevee/` (engine volumetrik) | `cargo test -p render-gpu` |
| M36 | OCIO (render-side config) | `core/render-cpu/src/cpu/post/ocio.rs` | `imbuf/intern/colormanagement.cc`: `#include "OCIO_api.hh"`, global `ocio::Config` | `cargo test -p render-cpu` |
| M37 | OCIO authoring (konversi & config) | `core/material/src/core/image/colorspace.rs` (perluasan) | Sama seperti M36 (sisi authoring material) | `cargo test -p material` |
| M38 | Light tree + path guiding | `core/render-cpu/src/cpu/path/` | `intern/cycles/` (kernel path tracing) | `cargo test -p render-cpu` |
| M39 | Volume VDB (baca/tulis OpenVDB) | `core/render-cpu/src/cpu/path/vdb_volume.rs` | `intern/openvdb/` (grid voxel Aetheria sudah ada; format VDB belum) | `cargo test -p render-cpu` |
| M40 | Caustics + denoise kualitas OIDN | `core/render-cpu/src/cpu/path/` + `cpu/post/` | `intern/cycles/` (denoiser terintegrasi) | `cargo test -p render-cpu` |
| M41 | Node library compositor | `core/scene-core/src/compositor/` | `source/blender/compositor/`, `draw/engines/compositor/` | `cargo test -p scene-core` |

### Fase 9 — Audio untuk animasi

| No | Modul baru | Owner | Referensi Blender (terverifikasi) | Gate |
|---|---|---|---|---|
| M42 | Mixing engine | `core/audio` | `extern/audaspace/` | test audio terkait |
| M43 | Preview/playback audio (+ sound strips di sequencer) | `core/audio` + `core/scene-core/src/sequencer/` | `extern/audaspace/`, `editors/sound/`, `STRIP_TYPE_SOUND` | test terkait |

### Fase 10 — Interchange animasi

| No | Modul baru | Owner | Referensi Blender (terverifikasi) | Gate |
|---|---|---|---|---|
| M44 | Export Alembic cache animasi (+ USD bila perlu) | `core/geometry/src/core/io/` | `io/alembic/` (5 file), `io/usd/` (8 file) — dari clone terverifikasi | `cargo test -p geometry` |

## 4. Pendalaman di modul yang sudah ada ("yang lain", bukan modul baru)

Pekerjaan berikut memperdalam modul existing dan tidak dihitung sebagai modul baru:

- **Geometry Nodes:** katalog node (Blender: ratusan node di `source/blender/nodes/geometry` + `functions/`) — fondasi DAG/field sudah ada di `core/geometry/src/nodes/`.
- **Compositor nodes** selain M41: realtime GPU compositor (`draw/engines/compositor/`).
- **Sculpt brush sisanya** dan **edit-ops parity** (spin/screw/loop-tools melengkapi knife/bisect yang sudah ada sebagian).
- **Modifier types sisanya** di luar yang sudah ada (Mirror/Subsurf/Bevel/Solidify/Array/Lattice/Curve/dst.).
- **Freestyle rules** yang lebih kaya di atas `stroke_fx` yang ada.
- **Sequencer effects** di luar strip taxonomy M19.
- **Blend versioning** (migrasi DNA antar versi file) — parsial by design; baca/tulis `.blend` sudah ada.

## 5. Eksplisit di luar scope (by design, bukan gap)

| Area Blender | Keputusan Aetheria |
|---|---|
| `python/` (bpy API) | Diganti Forma-Pipe/GBNF + tool `core/llm-runtime`. Tidak akan ditambahkan. |
| `windowmanager/` + `intern/ghost` | Diganti Tauri + React Studio (`apps/`, `core/studio-host`). |
| `makesdna` kompatibilitas biner penuh | Cukup baca/tulis `.blend` seperlunya untuk pipeline Aetheria sendiri. |
| `intern/embree`, `openimagedenoise`, `opensubdiv`, `openvdb` (sebagai dependensi eksternal) | Diganti implementasi sendiri (BVH4, denoiser À-Trous, Catmull-Clark, voxel grids); format VDB hanya bila M39 dikerjakan. |
| `editors/space_*` non-animasi (file browser, console, preferences, dst.) | Di luar target paritas animasi; hanya editor animasi (M13, M16, M20–M23, M31–M32) yang masuk daftar. |

## 6. Aturan eksekusi & pemicu crate baru

- **Urutan:** Fase 1 → 2 → 3 dulu (fondasi data & determinisme), Fase 6 menyusul (produksi), Fase 7–8 adalah pendalaman. Fase 4 (tracking) dan Fase 5 (Grease Pencil) berjalan hanya bila jalur produksinya dibutuhkan.
- **Per modul:** `cargo check -p <crate> --tests` → `cargo test -p <crate>` → bila path publik berubah, `cargo check --workspace --tests` → `npm run test:fast` 1× di akhir batch (bekukan tree, tanpa `--release`) — sesuai `AGENTS.md` §2.
- **Satu-satunya pemicu crate baru yang diakui:** Grease Pencil (M14–M16) hanya naik kelas menjadi crate `core/grease-pencil` bila API publiknya tumbuh mandiri (datablock + ops + modifiers + konversi sekaligus) — dan itu pun wajib mengikuti resep crate baru di `docs/ARCHITECTURE.md` §3 + persetujuan user (§1.5). Item lain tetap modul di crate pemiliknya.
- **Path publik tidak boleh putus:** setiap modul baru di bawah `src/core/<group>/` wajib di-re-export di `core/mod.rs` (dan root `lib.rs` bila API publik) pada perubahan yang sama.
