# Laporan Pemetaan Kode Blender → Roadmap Peningkatan Aetheria

- **Tanggal:** 10 Desember 2026
- **Dokumen yang dipetakan:** [`LAPORAN-ROADMAP-KEMAMPUAN-BLENDER-AETHERIA.md`](LAPORAN-ROADMAP-KEMAMPUAN-BLENDER-AETHERIA.md)
- **Referensi Blender (dipin):** `github.com/blender/blender` branch `main`, commit **`7946f97e8a802c8f24e322da956340a1ee17bafc`** (2026-12-09).
- **Tree SHA saat pengambilan daftar path:** `source/blender` = `6548373d`, `intern` = `c82bf92d`.
- **Sifat dokumen:** peta referensi belajar. Ini **bukan** instruksi untuk mem-port kode Blender, dan **bukan** izin membuat mesin paralel di Aetheria.

---

## 0. Cara Membaca Dokumen Ini

### 0.1 Singkatan path

| Singkatan | Arti |
|---|---|
| `SB/` | `source/blender/` di repo Blender |
| `IN/` | `intern/` di repo Blender |
| `core/...` | path relatif dari root repo Aetheria (`E:\JS\Aetheria`) |

Semua path Blender di bawah ini sudah dicocokkan dengan daftar blob tree pada commit yang dipin (bukan hasil tebakan). Beberapa item roadmap **tidak punya padanan langsung** di Blender; hal itu ditandai eksplisit di tabel dan di §6.

### 0.2 Kolom tabel pemetaan

- **Item roadmap** — kutipan ringkas dari laporan roadmap.
- **Referensi Blender** — file yang paling relevan untuk dipelajari.
- **Teknik yang dipelajari** — konsep/algoritma yang perlu diambil (bukan kode).
- **Owner Aetheria** — file/fungsi tempat implementasi wajib ditaruh (fix-at-the-owner).

### 0.3 Aturan lisensi (penting sebelum menyalin apa pun)

| Proyek / crate | Lisensi | Konsekuensi |
|---|---|---|
| Blender (`COPYING` → `doc/license/GPL-license.txt`) | **GPL-2.0-or-later** | Kode boleh dipelajari; penyalinan kode ke crate non-GPL tidak boleh. |
| Workspace Aetheria (`Cargo.toml`) | **GPL-3.0-or-later** | Kompatibel dengan GPL Blender; porting kode GPL ke sini secara lisensi dimungkinkan, tetapi tetap dilarang oleh aturan arsitektur (lihat §7). |
| `core/conditioning` | **MIT OR Apache-2.0** (vendored dari `hullyeah`) | **Jangan** menyalin kode GPL Blender ke crate ini. Ambil algoritma/paper-nya, tulis ulang. |
| `core/render-cpu` | **MIT** | Sama: **jangan** salin kode GPL ke sini; tulis ulang algoritma. |

Kesimpulan praktis: gunakan Blender sebagai **referensi perilaku, rumus, dan urutan pass**, lalu implementasikan ulang dalam Rust idiomatik di owner masing-masing.

---

## 1. Peta Nama Lama di Roadmap → Crate Nyata

Laporan roadmap masih memakai nama crate lama. Gunakan tabel ini saat mengeksekusi item:

| Nama di roadmap | Crate / lokasi nyata | Catatan |
|---|---|---|
| `core/forma-lang`, `forma-core`, `Forma` | `core/geometry` (`src/lang/`, `src/core/`) | Package = `geometry`. Pipeline/session ada di `src/lang/pipeline.rs`, `src/lang/session.rs`. |
| `core/hullyeah-core` | `core/conditioning` | Bridge lama: `core/scene-core/src/bridges/hullyeah_bridge.rs`. |
| `core/rig-core` | `core/rigging` (`src/core/`) | Termasuk `skinning.rs`, `constraints.rs`, `rig_scene.rs`, `skeleton.rs`. |
| `core/bonedry-*` | `core/rigging/src/{core,bind,solve,lint}/` | Bukan crate terpisah lagi. |
| `core/motion-core` | `core/motion` | `xpbd_softbody.rs`, `jolt_physics.rs`, `secondary_physics.rs`, `world.rs`, `motion_ir.rs`. |
| `core/material-core` | `core/material` | `ir.rs`, `procedural.rs`, `core/material/src/core/synthesis/generators.rs`, `filters.rs`, `bake.rs`, `maps.rs`, `paint.rs`. |
| `core/aetheria-render` | `core/render-gpu` | Pure leaf `wgpu`; tanpa dependency domain kernel. |
| `core/jolteon-cpu` | `core/render-cpu` | Bridge lama: `core/scene-core/src/bridges/jolteon_bridge.rs`. |
| `core/aetheria-engine/src/studio/` | `core/studio-host/src/studio/` | Binary tetap bernama `aetheria-engine`. |
| `core/voicebox` | `core/audio` | Berbasis Python (`voicebox_engine.py`), bukan crate Rust. |
| `UnifiedScene` | `core/scene-core/src/unified_scene.rs` | Tetap satu-satunya otoritas state scene. |

Koreksi routing tambahan yang ditemukan saat pemetaan:

- **Baking mesh-map** (Normal/AO/Curvature/Thickness/…) bukan di `bake.rs` saja, melainkan di **`core/material/src/core/baking/maps.rs`** (`MeshMapKind`, `bake_mesh_maps`, transfer high→low).
- **Shape keys sudah ada** di **`core/rigging/src/shapekeys/mod.rs`**, bukan di `skinning.rs`. Item roadmap 2A sebaiknya *memperluas* modul ini, bukan membuat sistem morph kedua.
- **Weight paint & texture paint viewport sudah punya jalur** di `core/scene-core/src/unified_scene.rs::apply_viewport_brush` (mode `sculpt` / `weight_paint` / `texture_paint`).
- **Undo/rollback transaksional** sudah ada di `core/geometry/src/lang/workflow.rs` (`tx_dispatch`: `checkpoint` | `rollback` | `undo` | `reset`) dan `src/lang/session.rs` (`SceneTransaction`).

---

## 2. Pilar 1 — Modeling, Sculpt & Retopology

### 2.A Operasi Organik & Hard-Surface

| Item roadmap | Referensi Blender | Teknik yang dipelajari | Owner Aetheria |
|---|---|---|---|
| Fillet SDF adaptif & *variable-radius blending* | `SB/nodes/geometry/nodes/node_geo_sdf_grid_fillet.cc`, `node_geo_sdf_grid_offset.cc`, `node_geo_sdf_grid_boolean.cc`, `node_geo_sdf_grid_mean_curvature.cc`, `node_geo_mesh_to_sdf_grid.cc`, `node_geo_volume_to_mesh.cc`; `SB/geometry/intern/mesh_to_volume.cc`; `SB/blenkernel/intern/volume_to_mesh.cc` | Jarak bertanda pada grid, offset/fillet berbasis gradien, *narrow-band* meshing, normalisasi SDF sebelum remesh | `core/geometry/src/core/csg/sdf.rs` (`sdf_smin`, `sdf_smax`, `sdf_smooth_subtract`), `core/geometry/src/core/shaping/remesh.rs` (`remesh_voxel`, `sdf_boolean_blend`) |
| Brush volume-preserving (clay strips, pinch lipatan, crease) | `SB/editors/sculpt_paint/mesh/brushes/clay.cc`, `clay_strips.cc`, `clay_thumb.cc`, `crease.cc`, `pinch.cc`, `multiplane_scrape.cc`, `elastic_deform.cc`, `layer.cc`; `SB/editors/sculpt_paint/mesh/sculpt_smooth.cc`; `SB/blenkernel/intern/brush.cc` | Kurva falloff per-brush, proyeksi bidang kuas, *area normal averaging*, *volume preservation* via koreksi normal | `core/geometry/src/core/shaping/deform.rs` (`SculptMode`, `deform_sculpt`, `wendland_c2_falloff`) |
| Symmetrize topologi | `SB/bmesh/operators/bmo_symmetrize.cc`; `SB/editors/mesh/editmesh_tools.cc` | Pemetaan vertex mirror + weld selektif + flip face winding | `core/geometry/src/core/model/ops.rs`, `core/conditioning/src/repair.rs` (`weld`, `fix_normals`) |
| Panel kain, seam/hem, solidify bertepi bevel | `SB/modifiers/intern/MOD_solidify.cc`, `MOD_solidify_nonmanifold.cc`; `SB/bmesh/operators/bmo_extrude.cc`; `SB/bmesh/tools/bmesh_bevel.cc` | Offset shell dua sisi, *rim fill*, penanganan non-manifold, ketebalan konstan | `core/geometry/src/core/shaping/deform.rs::solidify_mesh`, `core/geometry/src/core/shaping/surfaces.rs` (open sheet), `core/geometry/src/core/model/ops.rs::bevel_edges*` |
| Bevel variabel / chamfer multi-segmen | `SB/bmesh/tools/bmesh_bevel.cc`; `SB/editors/mesh/editmesh_bevel.cc`; `SB/editors/mesh/editmesh_loopcut.cc` | *Profile* bevel (superellipse), clamping lebar, penanganan valensi tinggi & sudut tajam | `core/geometry/src/core/model/ops.rs` (`bevel_edges`, `bevel_general_polyhedron`, `try_bevel_vertical_prism`) |
| Array / mirror / lattice / curve-deform presisi | `SB/modifiers/intern/MOD_array.cc`, `MOD_mirror.cc`, `MOD_lattice.cc`, `MOD_curve.cc`, `MOD_surfacedeform.cc`, `MOD_screw.cc`; `SB/blenkernel/intern/deform.cc` | Evaluasi deformasi kurva/lattice, *merge/weld threshold* mirror, spacing array relatif | `core/geometry/src/core/shaping/deform.rs` (`deform_simple`, `deform_curve`, `deform_lattice`), `core/geometry/src/modifiers/mod.rs` |
| Boolean berbasis `SoS` | `SB/blenlib/intern/mesh_boolean.cc`; `SB/bmesh/tools/bmesh_boolean.cc`; `SB/nodes/geometry/nodes/node_geo_boolean.cc`; `SB/editors/mesh/editmesh_knife.cc` | Klasifikasi *on-surface* (SoS), pemotongan segitiga, penanganan coplanar | `core/geometry/src/core/csg/boolean.rs` (`boolean_op`, `diagnose_boolean_pair`) |

**Status nyata di Aetheria (hasil pembacaan kode):**

- `ModifierKind` saat ini hanya `Mirror`, `Subsurf`, `Bevel`, `Solidify`, `DeformSimple`, `Repair`. **Belum ada** entri `Array`, `Lattice`, `Curve`, `SurfaceDeform`, `Screw` → gap yang jelas untuk item 2.A.
- `SculptMode` saat ini hanya `Inflate`, `Grab`, `Pinch`, `Flatten`, `Crease`, `Smooth`. **Belum ada** clay strips, cloth, multiplane scrape, layer → gap brush.
- `solidify_mesh` sudah ada, tetapi parameter bevel tepi belum diekspos sebagai satu operasi garment.
- Boolean sudah punya `boolean_op` + diagnosa, tetapi belum ada jalur khusus panel/coplanar kompleks.

### 2.B Modifier Stack Non-Destruktif

| Item roadmap | Referensi Blender | Teknik yang dipelajari | Owner Aetheria |
|---|---|---|---|
| Tumpukan modifier + parameter re-edit | `SB/modifiers/intern/MOD_util.cc` (entry evaluasi stack), `MOD_nodes.cc`, `MOD_bevel.cc`, `MOD_solidify.cc`; `SB/depsgraph/intern/eval/deg_eval.cc` | Evaluasi berurutan tanpa memutasi base, cache per-node, *skip* node yang tidak berubah | `core/geometry/src/modifiers/mod.rs` (`ModifierEntry`, `ModifierStack::evaluate`), `core/scene-core/src/depsgraph.rs` |
| Lineage `LineageId` + selector | `SB/nodes/geometry/nodes/node_geo_*`, `SB/blenkernel/intern/attribute.cc` (domain atribut), `SB/depsgraph/intern/builder/deg_builder_relations.cc` | Parameter disimpan terpisah dari hasil; selektor face/edge di-resolve saat evaluasi | `core/geometry/src/core/model/mesh.rs` (`LineageId`), `core/geometry/src/core/model/selector.rs` (`FaceSelector`, `EdgeSelector`), `core/geometry/src/lang/pipeline.rs` (`eval_pipe`) |
| Snapshot transaksional / rollback | Tidak ada padanan 1:1 (Blender memakai undo global, bukan IR transaksional) | — | **Sudah ada**: `core/geometry/src/core/model/scene.rs` (`SceneTransaction`), `core/geometry/src/lang/session.rs` (`begin/commit/abort_transaction`), `core/geometry/src/lang/workflow.rs` (`tx_dispatch`) |

**Catatan desain:** Blender mencapai non-destruktif lewat DNA + depsgraph global. Aetheria tidak boleh meniru itu secara literal. Yang diambil adalah **kontrak**: setiap operasi menyimpan parameter + selektor, dan hasil dievaluasi ulang dari base yang sama.

### 2.C Auto-Retopo Quad

| Item roadmap | Referensi Blender | Teknik yang dipelajari | Owner Aetheria |
|---|---|---|---|
| Quad flow mengikuti kelengkungan | `IN/quadriflow/quadriflow_capi.cpp`; `SB/editors/mesh/editmesh_polybuild.cc`; `SB/nodes/geometry/nodes/node_geo_dual_mesh.cc` | Medan arah (cross field), singularitas, *quad extraction* dari field | `core/conditioning/src/quad.rs` (`QuadOptions`, `QuadFace`, `QuadReport`, `quadrify_mesh`, `quadrify_retopo`) |
| Kurangi pole valensi ekstrem | `IN/quadriflow/` (integrasi QuadriFlow); `IN/dualcon/intern/dualcon_c_api.cpp` | Penempatan singularitas, *valence regularization*, cleanup | `core/conditioning/src/quad.rs`, `core/conditioning/src/remesh.rs` (`remesh_isotropic`) |
| Pertahankan UV seam / material ID | `SB/geometry/intern/uv_pack.cc`, `uv_parametrizer.cc`; `SB/blenkernel/intern/pbvh_uv_islands.cc` | UV island detection, packing, seam-aware remesh | `core/conditioning/src/uv.rs` (`unwrap_and_pack_uvs`, `unwrap_with_config`), `core/conditioning/src/quad.rs::quad_uvs_continuous` |
| Remesh voxel sebagai fallback | `SB/blenkernel/intern/mesh_remesh_voxel.cc`; `SB/nodes/geometry/nodes/node_geo_mesh_to_volume.cc` | Voxel size adaptif, proyeksi balik ke permukaan | `core/geometry/src/core/shaping/remesh.rs::remesh_voxel`, `core/conditioning/src/voxel.rs::voxel_remesh` |

**Catatan:** `core/conditioning` berlisensi MIT/Apache. Jangan salin kode QuadriFlow (GPL) ke sana; implementasikan ulang algoritma cross-field/quad extraction.

---

## 3. Pilar 2 — Deformasi, Rigging & Animasi

### 3.A Shape Keys / Blendshapes

| Item roadmap | Referensi Blender | Teknik yang dipelajari | Owner Aetheria |
|---|---|---|---|
| Representasi morph target | `SB/blenkernel/intern/key.cc`; `SB/makesdna/DNA_key_types.h`; `SB/modifiers/intern/MOD_shapekey.cc` | Delta sparse per-vertex, urutan key, relative/absolute key, slider min/max | `core/rigging/src/shapekeys/mod.rs` (`ShapeKeyDelta`, `ShapeKeyTarget`, `ShapeKeyBank`) |
| Facial blendshapes ARKit/FACS + viseme | `SB/editors/object/object_shapekey.cc`; `SB/animrig/intern/keyframing.cc`; `SB/animrig/intern/evaluation.cc` | Koreksi basis, kunci ekspresi, evaluasi sebelum skinning | `core/rigging/src/shapekeys/mod.rs::apply_lipsync_rms`, `core/audio/voicebox_engine.py` |
| Pose-driven corrective shapes | `SB/blenkernel/intern/key.cc` (driver/key), `SB/animrig/intern/driver.cc` | Driver sudut tulang → bobot key, easing `start→full`, evaluasi setelah pose | `core/rigging/src/shapekeys/mod.rs` (`PoseCorrectiveDriver`, `evaluate_pose_drivers`) |
| Integrasi ke evaluasi rig | `SB/blenkernel/intern/deform.cc`, `armature_deform.cc` | Urutan: shape keys → armature deform → corrective | `core/rigging/src/core/graph/rig_scene.rs`, `core/rigging/src/core/deform/skinning.rs` |

**Status nyata:** modul `shapekeys` **sudah ada** dan sudah mencakup target sparse, driver korektif, serta lip-sync RMS. Gap yang tersisa: preset ARKit/FACS lengkap, korektif multi-tulang (bukan satu sudut), dan pemanggilan eksplisit dari `rig_scene.rs`. Roadmap menyebut `skinning.rs`/`rig_scene.rs`; sesuai *fix-at-the-owner*, perluas `shapekeys` yang sudah ada.

### 3.B Constraint Lengkap

| Item roadmap | Referensi Blender | Teknik yang dipelajari | Owner Aetheria |
|---|---|---|---|
| IK/FK seamless snap | `SB/animrig/intern/visualkey.cc` (visual keying), `SB/animrig/intern/evaluation.cc`; `SB/ikplugin/intern/iksolver_plugin.cc` | Bake hasil constraint ke transform FK, *visual key* per frame | `core/rigging/src/core/drivers/constraints.rs`, `core/rigging/src/core/graph/rig_scene.rs` |
| Pole target & Aim/Track-To | `SB/blenkernel/intern/constraint.cc` (tipe `IK`, `DAMPED_TRACK`, `LOCKED_TRACK`); `IN/itasc/ConstraintSet.cpp` | Bidang pole, *twist* pada sumbu, clamping sudut | **Sebagian sudah ada**: `RigConstraint::IkChain { pole }`, `AimAt` |
| Parent space switching & Copy Transforms | `SB/blenkernel/intern/constraint.cc` (`CHILD_OF`, `COPY_TRANSFORMS`, `PARENT`), `SB/editors/armature/armature_relations.cc` | Matriks offset ruang, *influence* blend, evaluasi parent-space | **Sebagian sudah ada**: `CopyRot`; gap: `ChildOf`/`ParentSpace`, `CopyTransforms` penuh |
| Limit Rotation / Location | `SB/blenkernel/intern/constraint.cc` (`LIMIT_ROTATION`, `LIMIT_LOCATION`) | Clamp Euler/quaternion, flag ruang lokal/dunia | `core/rigging/src/core/drivers/constraints.rs` — **belum ada** |
| Twist bone distribution | `SB/blenkernel/intern/armature_deform.cc`; `SB/blenlib/BLI_math_quaternion.hh` | Swing-twist decomposition, distribusi per segmen | **Sudah ada**: `core/rigging/src/bind/twist.rs::bake_twist_bones` |
| Solver IK majemuk | `IN/iksolver/intern/IK_Solver.cpp`, `IK_QJacobianSolver.cpp`; `IN/itasc/WDLSSolver.cpp`, `WSDLSSolver.cpp` | Jacobian damped least squares, FABRIK, multi-branch | `core/rigging/src/solve/{fabrik,ik_sdls,ik_2bone}.rs` |

**Gap ringkas:** `LimitRotation`, `LimitLocation`, `ChildOf`/parent-space switch, `CopyTransforms`, dan FK↔IK snap berbasis visual keying. Sisanya sudah punya fondasi.

### 3.C Loop Kualitas Kulit Otomatis

| Item roadmap | Referensi Blender | Teknik yang dipelajari | Owner Aetheria |
|---|---|---|---|
| Uji pose ekstrem & deteksi collapse | `SB/blenkernel/intern/armature_deform.cc` (LBS + *preserve volume* / dual quaternion) | Perbandingan LBS vs DQS, pengukuran distorsi | **Sudah ada**: `core/rigging/src/bind/skin_metrics.rs` (`SkinPoseConfig`, `sample_skin_poses`, `skin_quality`, `SurfaceMetrics`: ARAP, anisotropi Jacobian, log-area, edge strain p95) |
| Deteksi self-intersection | Tidak ada gate otomatis di Blender | Gunakan BVH + uji tri-tri | **Sudah ada**: `core/rigging/src/lint/{bvh,swept_ccd}.rs` (`SWEPT_INTERPENETRATION`), `solve/collision.rs` |
| Metrik terukur untuk auto-tuning GVB/CoR | Tidak ada padanan langsung | — | `core/rigging/src/bind/{gvb,cor,skin_metrics}.rs` |
| Root motion, multi-track blend, kontak kaki anti-slip | Blender tidak punya *root motion* game-style; kontak kaki bukan fitur built-in | Untuk kontak: analisis travel-cancelled; untuk blend: crossfade track | **Sebagian sudah ada**: `core/motion/src/core/ir/motion_ir.rs` (`Blend`/`layer`), `core/rigging/src/lint/organic.rs` (`FOOT_SLIDE`, `FLOOR_PENETRATION`); **gap**: ekstraksi root motion |
| Fisika Jolt + XPBD | `SB/blenkernel/intern/cloth.cc`, `softbody.cc`, `rigidbody.cc` (Bullet); `SB/geometry/xpbd/GEO_xpbd_constraint_*.hh` | Constraint XPBD, substep, damping, collision | `core/motion/src/core/{sim/jolt_physics,sim/xpbd_softbody,sim/secondary_physics,timeline/world}.rs` |

**Catatan:** sebagian besar item 2C sudah terimplementasi. Pekerjaan yang benar-benar tersisa adalah **menjadikan `skin_quality` sebagai gate otomatis pasca-binding** dan menutup loop tuning, bukan membangun metrik baru dari nol.

---

## 4. Pilar 3 — Lookdev, Material & Rendering

### 4.A Material Graph Prosedural

| Item roadmap | Referensi Blender | Teknik yang dipelajari | Owner Aetheria |
|---|---|---|---|
| Voronoi/Worley 3D | `SB/nodes/shader/nodes/node_shader_tex_voronoi.cc`; `IN/cycles/kernel/svm/voronoi.h` | Jarak F1/F2, cell ID, metric, randomness, skala | `core/material/src/core/graph/{ir,procedural}.rs` (`NoiseKind::Worley`, `CellMode::{F1,F2MinusF1,CellId}`) |
| Noise / multifractal (pengganti Musgrave) | `SB/nodes/shader/nodes/node_shader_tex_noise.cc`; `IN/cycles/kernel/svm/noise.h`, `fractal_noise.h` | fBm, multifractal, hetero terrain, ridged, lacunarity/gain | `core/material/src/core/graph/procedural.rs` (`NoiseKind::{Value,Perlin,Ridged}`) |
| Wave / Gabor / Brick | `SB/nodes/shader/nodes/node_shader_tex_wave.cc`, `node_shader_tex_gabor.cc`, `node_shader_tex_brick.cc`; `IN/cycles/kernel/svm/{wave,gabor,brick}.h` | Distorsi pita, banding, mortar, phase offset | `core/material/src/core/graph/procedural.rs`, `core/material/src/core/synthesis/generators.rs` |
| Triplanar projection | Tidak ada node triplanar khusus di Blender; dibangun dari `SB/nodes/shader/nodes/node_shader_tex_coord.cc` + Vector Math/Separate XYZ | Pilih bidang dari normal dominan, blend antar-sumbu | `core/material/src/core/graph/ir.rs` (`CoordSpace` baru: `Triplanar`), `procedural.rs` |
| Smart mask curvature/AO/thickness | `SB/nodes/shader/nodes/node_shader_ambient_occlusion.cc`; `SB/nodes/geometry/nodes/node_geo_sdf_grid_mean_curvature.cc` | Mask dari sinyal permukaan, bukan tekstur | **Sudah ada**: `core/material/src/core/graph/ir.rs` (`AttrKind::{Curvature,Ao,Thickness,EdgeWear,BentNormal}`), `geometry::core::surface_signals` |
| Preset bebas nama objek | (tidak ada konsep padanan; Blender node group bebas) | — | `core/material/src/core/graph/presets.rs` |

**Catatan penting:** node **Musgrave sudah tidak ada** di Blender `main` (dilebur ke Noise). Jangan mencari `node_shader_tex_musgrave.cc`; pelajari tipe multifractal di `node_shader_tex_noise.cc`.

### 4.B Baking Peta Material

| Item roadmap | Referensi Blender | Teknik yang dipelajari | Owner Aetheria |
|---|---|---|---|
| Bake Albedo/Normal/Roughness/Metallic/AO/Emissive | `IN/cycles/kernel/bake/bake.h`, `IN/cycles/scene/bake.cpp`; `SB/render/intern/bake.cc`, `multires_bake.cc`; `SB/editors/object/object_bake_api.cc` | Sampling per-texel, *cage/ray distance*, margin/dilation, UV overlap | **Sudah ada**: `core/material/src/core/baking/bake.rs` (`BakeParams`, `BakedMaterialMaps`, `bake_material`, `compute_mesh_tangents`, `choose_bake_resolution`) |
| Peta geometri (AO/curvature/thickness/height) | `SB/geometry/intern/points_to_volume.cc`; `SB/blenkernel/intern/volume_to_mesh.cc` | Transfer high→low, proyeksi sinar, normalisasi | **Sudah ada**: `core/material/src/core/baking/maps.rs` (`MeshMapKind`, hingga 10 map + high-poly transfer) |
| SDF Shadow / MatCap mask gaya anime | Tidak ada baker khusus di Blender; MatCap hanya viewport (`SB/draw/engines/workbench/shaders/workbench_matcap.bsl.hh`) | SDF 2D dari silhouette, mask arah cahaya, matcap sebagai lookup | `core/material/src/core/baking/{bake,maps}.rs` — **gap baru**, jangan tiru Workbench |
| Resolusi tinggi / UDIM / margin | `SB/render/intern/bake.cc` (tile, margin) | Tile per UV island, padding, resolusi adaptif | `core/material/src/core/baking/bake.rs`, `core/material/src/core/image/{tile,pack}.rs` |

**Status nyata:** baker sudah mencakup albedo, normal, ORM (AO/roughness/metallic), emissive, height, AO, opacity, thickness, bent normal, position, material ID. Gap utama: **SDF shadow & MatCap mask** serta kontrol margin/UDIM setara Blender.

### 4.C Texture Painting 3D

| Item roadmap | Referensi Blender | Teknik yang dipelajari | Owner Aetheria |
|---|---|---|---|
| Sapuan kuas proyeksi 3D | `SB/editors/sculpt_paint/mesh/paint_image_3d.cc`, `paint_image_proj.cc`, `paint_image_2d.cc` | Raycast BVH, *stroke spacing*, falloff, occlusion, symmetry | **Sudah ada**: `core/material/src/core/baking/paint.rs` (`PaintCanvas`, `BrushStamp`, `rasterize_uv_stamp`, `rasterize_3d_stamp`, `rasterize_3d_stroke_advanced`, `Symmetry`, `EyeDepth`, `StencilSpec`, `SmudgeState`) |
| Commit hasil ke peta | `SB/blenkernel/intern/paint.cc`, `paint_canvas.cc` | Komposit layer, mask, undo per-stroke | `core/material/src/core/baking/paint.rs::commit_paint_onto_maps`, `core/material/src/core/graph/layers.rs` |
| Mask wear / blush / detail | `SB/editors/sculpt_paint/mesh/paint_vertex*.cc` | Vertex color vs texture, blending mode | `core/material/src/core/baking/paint.rs`, `core/material/src/core/image/blend.rs` |

**Gap:** projection-paint falloff, layer/mask stack UI, dan undo per-stroke di level Studio.

### 4.D Lighting, Shadow, GI & Post — `render-gpu`

| Item roadmap | Referensi Blender | Teknik yang dipelajari | Owner Aetheria |
|---|---|---|---|
| Face SDF shadow & hair specular (anime) | `SB/draw/engines/eevee/eevee_{shadow,subsurface}.cc`; `SB/compositor/shaders/compositor_mask_to_sdf_compute_{boundary,distance}.glsl`; `SB/nodes/shader/nodes/node_shader_bsdf_hair_principled.cc`; `IN/cycles/kernel/closure/bsdf_principled_hair_huang.h` | SDF 2D untuk wajah, ribbon specular, shadow mask per karakter | `core/render-gpu/src/shaders/{toon,shadow_25d,gbuffer_outline}.wgsl`, `render_settings.rs` (`NprV3Settings`) |
| Garis tepi adaptif jarak kamera | `SB/modifiers/intern/MOD_lineart.cc`, `SB/modifiers/intern/lineart/lineart_cpu.cc`; `SB/freestyle/intern/stroke/*` | Klasifikasi kontur/silhouette/crease, ketebalan berbasis depth | **Sudah ada**: `core/render-gpu/src/shaders/outline.wgsl`, `gbuffer_outline.wgsl` (5-tier), `oklab.rs` |
| Shadow map / PCSS | `SB/draw/engines/eevee/eevee_shadow.cc` + `shaders/eevee_shadow*.bsl.hh` (virtual shadow tilemap, bukan CSM) | Page allocation, filtering, bias, *soft shadow* | `core/render-gpu/src/pipeline/renderer.rs` (2048 directional + 3x3 PCF) → gap PCSS/CSM |
| SSAO / SSGI ringan | `SB/draw/engines/eevee/eevee_raytrace.cc`, `eevee_ambient_occlusion.cc`, `shaders/eevee_fast_gi.bsl.hh`, `eevee_ray_denoise.bsl.hh` | Horizon scan, ray-traced GI, denoise temporal | `core/render-gpu/src/pipeline/renderer.rs` — **belum ada**; padanan CPU ada di `core/render-cpu/src/cpu/preview/realtime.rs` |
| Reflection probe / IBL | `SB/draw/engines/eevee/eevee_lightprobe*.cc` + `shaders/eevee_lightprobe_*.bsl.hh` | Spherical/planar/volume probe, *parallax correction* | `core/render-gpu/src/pipeline/renderer.rs` — **belum ada** |
| Bloom / DOF / Tonemap / Color grading | `SB/nodes/composite/nodes/node_composite_glare.cc`, `node_composite_tone_map.cc`; `SB/compositor/shaders/compositor_glare_*.glsl`, `compositor_bokeh_*.glsl`, `compositor_tone_map_*.glsl`; `SB/imbuf/intern/colormanagement.cc`, `SB/imbuf/opencolorio/` | Multi-pass glare, bokeh, AgX/Filmic, OCIO view transform | `core/render-gpu/src/color/oklab.rs`; padanan lengkap ada di `core/render-cpu/src/cpu/post/postfx.rs` |
| Shader FX stylized (rim/glow/outline) | `SB/shader_fx/intern/FX_shader_{rim,glow,blur,shadow}.cc` | Pass screen-space sederhana | `core/render-gpu/src/shaders/*.wgsl` (tetap leaf, tanpa dependency domain) |

**Aturan:** `core/render-gpu` wajib tetap **pure leaf** (`glam`, `wgpu`, `bytemuck`, `serde`, `image`, `pollster`). Jangan pernah menambahkan dependency `geometry`/`rigging`/`motion`/`material`.

### 4.E Offline Path Tracing — `render-cpu`

| Item roadmap | Referensi Blender | Teknik yang dipelajari | Owner Aetheria |
|---|---|---|---|
| OpenPBR / Principled BSDF | `SB/nodes/shader/nodes/node_shader_bsdf_principled.cc`, `node_shader_bsdf_open_pbr.cc`; `IN/cycles/kernel/closure/{bsdf_microfacet,openpbr_util}.h` | Layer coat, sheen, transmission, dispersi, F82 | **Sudah ada**: `core/render-cpu/src/cpu/path/bsdf.rs` (OpenPBR v1.1.2, coat, sheen, transmission) |
| Subsurface scattering kulit/kain | `IN/cycles/kernel/integrator/subsurface_random_walk.h`, `IN/cycles/kernel/closure/bssrdf.h` | Random-walk SSS, radius RGB, anisotropy | **Gap**: `core/render-cpu/src/ir/material.rs` punya `sss_*` + `LOBE_SSS`, tetapi `path_cycles.rs`/`bsdf.rs` belum men-sampling lobe SSS |
| Transmisi / kaca | `IN/cycles/kernel/closure/bsdf_microfacet.h`; `node_shader_bsdf_principled.cc` | Fresnel dielektrik, Beer-Lambert, thin-walled | **Sudah ada**: `bsdf.rs` (`transmission_weight`, `transmission_depth`, `fresnel_dielectric`) |
| Hair BSDF | `SB/nodes/shader/nodes/node_shader_bsdf_hair_principled.cc`; `IN/cycles/kernel/closure/bsdf_principled_hair_huang.h`, `bsdf_principled_hair_chiang.h` | Longitudinal/azimuthal roughness, medulla, offset | **Gap**: belum ada di `bsdf.rs` |
| Importance sampling & MIS | `IN/cycles/integrator/path_trace.cpp`, `adaptive_sampling.cpp`; `IN/cycles/kernel/integrator/shade_surface.h` | Many-light, CDF, RIS, Veach MIS | **Sudah ada**: `path_cycles.rs` (many-light O(1) CDF, RIS M=4, HDRI CDF, MIS) |
| Denoising | `IN/cycles/integrator/denoiser_oidn.cpp`, `denoiser_gpu.cpp` | OIDN/NLM, albedo+normal guide | **Sebagian**: `core/render-cpu/src/cpu/post/postfx.rs::denoise_atrous` (belum OIDN-grade) |
| Tonemap & konsistensi warna | `SB/imbuf/intern/colormanagement.cc`; `release/datafiles/colormanagement/{config.ocio,filmic,luts}` | AgX/ACES/Filmic, view transform | **Sudah ada**: `ir/scene.rs` (`ToneMapper`), `postfx.rs` (`tonemap_agx`, `tonemap_aces_fitted`, `tonemap_pbr_neutral`), `filmic_lut.rs` |

**Gap utama render-cpu:** SSS random-walk, hair BSDF, denoiser kelas OIDN, volume shading. Transmisi, coat, sheen, bloom, DoF, tonemap, dan MIS sudah ada.

---

## 5. Pilar 4 — Direct Manipulation di Studio

### 5.A Gizmo Transformasi

| Item roadmap | Referensi Blender | Teknik yang dipelajari | Owner Aetheria |
|---|---|---|---|
| Gizmo translate/rotate/scale 3D | `SB/editors/transform/transform_gizmo_3d.cc`, `transform_gizmo_2d.cc`, `transform_gizmo_3d_cage.cc`, `transform_gizmo_3d_shear.cc`; `SB/editors/transform/transform_mode_{translate,rotate,resize}.cc` | Pemilihan sumbu, *highlight*, drag delta, mode lokal/global | `apps/src/components/studio/viewport_tools/TransformGizmoControls.tsx`, `viewportToolMath.ts` (`buildGizmoEditPayload`) |
| Snap grid/sudut | `SB/editors/transform/transform_snap.cc`, `transform_snap_object.cc` | Snap unit, increment, *snap to surface* | `apps/.../viewportToolMath.ts` — **gap** |
| Orientasi lokal/global/normal | `SB/editors/transform/transform_orientations.cc` | Basis orientasi, normal face | `apps/.../viewportToolMath.ts` — **gap** |
| Gizmo framework | `SB/windowmanager/gizmo/intern/{wm_gizmo,wm_gizmo_group,wm_gizmo_group_type,wm_gizmo_map,wm_gizmo_type,wm_gizmo_target_props}.cc` | Grup gizmo, *hit-test*, prioritas | `core/studio-host/src/studio/unified_scene_bridge.rs`, `apps/.../viewport_tools/` |
| Gizmo objek/bone | `SB/editors/space_view3d/view3d_gizmo_{armature,camera,light,navigate,tool_generic,preselect}.cc` | Gizmo per-tipe objek, bone envelope | `apps/.../RigMannequinModal.tsx`, `apps/.../mannequin/MannequinViewport.tsx` |
| Undo/redo transaksional | Blender: `SB/blenkernel/intern/undo_system.cc`, `SB/blenloader/intern/undofile.cc`, `SB/editors/undo/memfile_undo.cc` | Snapshot global vs command undo | **Sudah ada**: `core/geometry/src/core/model/scene.rs` (`SceneTransaction`), `core/geometry/src/lang/workflow.rs` (`tx_dispatch`), `core/geometry/src/lang/session.rs` — gap: wiring UI |

### 5.B Sculpt Brush Langsung di Viewport

| Item roadmap | Referensi Blender | Teknik yang dipelajari | Owner Aetheria |
|---|---|---|---|
| Raycast BVH → titik pahat | `SB/blenkernel/intern/{bvh,pbvh,pbvh_bmesh}.cc`; `SB/blenlib/BLI_kdopbvh.hh` | BVH traversal, *nearest surface*, normal interpolasi | **Sudah ada**: `core/geometry/src/core/queries/bvh.rs`, `core/render-cpu/src/bvh/*`; `unified_scene.rs::apply_viewport_brush` |
| Brush stroke & falloff | `SB/editors/sculpt_paint/mesh/sculpt.cc`, `sculpt_smooth.cc`, `paint_cursor.cc`; `SB/blenkernel/intern/brush.cc` | Spacing, pressure, rake, curve falloff | `apps/.../viewportToolMath.ts` (`computeBrushFalloff`, `clampBrushRadius`, `clampBrushStrength`), `deform.rs` |
| Mode sculpt deklaratif | `SB/editors/sculpt_paint/mesh/sculpt_{trim,dyntopo,face_set,gesture,mask_extract}.cc` | Mask, face set, trim, gesture lasso | `core/geometry/src/core/shaping/deform.rs` — **gap** (mode brush terbatas) |

### 5.C Weight & Material/Texture Paint

| Item roadmap | Referensi Blender | Teknik yang dipelajari | Owner Aetheria |
|---|---|---|---|
| Heatmap bobot & kuas weight | `SB/editors/sculpt_paint/mesh/paint_weight.cc`, `paint_vertex.cc`, `paint_vertex_weight_ops.cc`; `SB/blenkernel/intern/paint.cc` | Normalisasi bobot, add/subtract/smooth, *lock* | **Sudah ada**: `core/scene-core/src/unified_scene.rs::apply_viewport_brush` cabang `weight_paint` (mutasi `rig.bindings`), divalidasi `core/rigging/src/lint/` |
| Material/texture paint viewport | `SB/editors/sculpt_paint/mesh/paint_image_3d.cc`, `paint_image_proj.cc`; `SB/blenkernel/intern/paint_canvas.cc` | Proyeksi kuas, stencil, smudge | **Sudah ada**: `unified_scene.rs` cabang `texture_paint` → `core/material/src/core/baking/paint.rs` |
| Overlay heatmap di viewport | `SB/editors/sculpt_paint/paint_cursor.cc` (draw overlay) | Debug overlay vertex color | Gap UI; data sudah tersedia dari `unified_scene.rs` |

### 5.D Keyframe & F-Curve Editor

| Item roadmap | Referensi Blender | Teknik yang dipelajari | Owner Aetheria |
|---|---|---|---|
| Dope Sheet + Graph Editor | `SB/editors/animation/keyframes_edit.cc`, `keyframes_draw.cc`, `keyframes_general.cc`; `SB/editors/space_graph/graph_edit.cc`, `graph_draw.cc`, `graph_view.cc` | Handle Bezier, auto-clamp, easing, box select | `apps/src/components/studio/timeline/MotionEditorSuite.tsx` (mode `dope`/`graph`), `motionCurveMath.ts` |
| F-Curve & keyframe model | `SB/animrig/intern/fcurve.cc`, `keyframing.cc`, `keyframing_auto.cc`, `evaluation.cc` | Interpolasi, modifier kurva, cycle, extrapolation | `core/motion/src/core/timeline/interpolation.rs`, `core/motion/src/core/ir/motion_ir.rs` |
| NLA / track blending | `SB/animrig/intern/nla.cc`; `SB/editors/space_nla/nla_edit.cc`, `nla_tracks.cc` | Strip, blend mode, influence, action slot | `MotionEditorSuite.tsx` (mode `nla`), `core/motion/src/core/timeline/overlay.rs` |
| Drivers | `SB/animrig/intern/driver.cc`; `SB/animrig/intern/action.cc` | Ekspresi driver, dependency graph | `MotionEditorSuite.tsx` (mode `drivers`), `core/rigging/src/core/drivers/constraints.rs::Driver` |
| Motion path / ghost | `SB/editors/animation/anim_motion_paths.cc` | Sampling path, cache | `MotionEditorSuite.tsx` — gap |
| Sinkron audio | Tidak ada padanan langsung | — | `core/audio/voicebox_engine.py`, `core/audio/storyboard_mixer.py` |

---

## 6. Item Roadmap yang Tidak Punya Padanan Langsung di Blender

Jangan paksakan mencari file Blender untuk item ini; desain sendiri di owner Aetheria.

| Item | Kenapa tidak ada di Blender | Arah implementasi |
|---|---|---|
| Musgrave node | Dilebur ke Noise (multifractal) di `main` | Tambah varian multifractal di `core/material/src/core/graph/procedural.rs` |
| Triplanar projection node | Blender membangunnya dari node dasar | Tambah `CoordSpace::Triplanar` + blend sumbu di `core/material/src/core/graph/ir.rs` |
| SDF Shadow / MatCap bake | MatCap hanya viewport Workbench; tidak ada baker | Desain mask SDF 2D di `core/material/src/core/baking/{bake,maps}.rs` |
| CSM (cascaded shadow maps) | EEVEE memakai virtual shadow tilemap, bukan CSM | Adaptasi ide page/tilemap ke `render-gpu/src/pipeline/renderer.rs` |
| Root motion game-style | Blender animasi in-place | Ekstraksi dari clip di `core/motion` (bukan `render`/`apps`) |
| Auto skin-quality gate | Blender tidak punya gate otomatis | Rangkai `skin_quality` + `lint` menjadi gate pasca-bind |
| Face SDF shadow map anime | Tidak ada fitur khusus | Pass tambahan di `render-gpu` (data dari `geometry`, bukan dependency) |

---

## 7. Prioritas Eksekusi yang Disarankan

Diurutkan dari *leverage* tinggi dan risiko rendah:

1. **render-cpu:** sampling SSS random-walk + hair BSDF (Huang) di `bsdf.rs`/`path_cycles.rs` — gap terbesar untuk kulit/rambut.
2. **render-gpu:** pass SSAO/SSGI, bloom, DoF, tonemap, reflection probe; face SDF shadow; PCSS.
3. **material:** `CoordSpace::Triplanar`, multifractal noise, SDF Shadow/MatCap mask, margin/UDIM bake.
4. **rigging constraints:** `LimitRotation`, `LimitLocation`, `ChildOf`/parent-space, `CopyTransforms`, FK↔IK visual snap.
5. **geometry modifiers:** tambah `ModifierKind::{Array,Lattice,Curve,SurfaceDeform,Screw}` dan ekspos parameter bevel solidify.
6. **geometry brushes:** tambah mode clay strips/crease/cloth/multiplane scrape ke `SculptMode`.
7. **conditioning:** quad flow berbasis curvature + minimisasi pole, seam-aware.
8. **Studio:** snap grid/angle, orientasi lokal/global, wiring undo `tx_dispatch`, overlay weight heatmap.
9. **Quality loop:** jadikan `skin_quality` gate otomatis + loop tuning GVB/CoR.

Yang **jangan** dilakukan:

- Membuat `bmesh` kedua di `geometry`; `PolyMesh` + `core::ops` sudah otoritatif.
- Membuat depsgraph kedua di `apps/`/`studio-host`; gunakan `core/scene-core/src/depsgraph.rs`.
- Menambah dependency domain ke `render-gpu`.
- Menyalin kode GPL Blender ke `conditioning` (MIT/Apache) atau `render-cpu` (MIT).
- Membuat sistem morph/shape-key kedua di luar `core/rigging/src/shapekeys/`.

---

## 8. Lampiran A — Indeks Cepat Subsistem Blender

| Subsistem Blender | Direktori kunci |
|---|---|
| Modifier stack | `SB/modifiers/intern/` |
| BMesh operators/tools | `SB/bmesh/operators/`, `SB/bmesh/tools/` |
| Sculpt & paint | `SB/editors/sculpt_paint/` |
| Geometry nodes | `SB/nodes/geometry/nodes/` |
| Geometry algorithms | `SB/geometry/intern/` |
| Mesh kernel / BVH | `SB/blenlib/intern/`, `SB/blenkernel/intern/{bvh,pbvh}*` |
| Remesh / retopo | `IN/quadriflow/`, `IN/dualcon/`, `SB/blenkernel/intern/mesh_remesh_voxel.cc` |
| Animation & rig | `SB/animrig/intern/`, `SB/blenkernel/intern/{armature*,constraint,key}.cc` |
| IK | `IN/iksolver/intern/`, `IN/itasc/`, `SB/ikplugin/intern/` |
| Motion physics | `SB/geometry/xpbd/`, `SB/blenkernel/intern/{cloth,softbody,rigidbody}.cc` |
| Shader nodes | `SB/nodes/shader/nodes/` |
| Cycles runtime | `IN/cycles/kernel/`, `IN/cycles/integrator/`, `IN/cycles/scene/` |
| EEVEE | `SB/draw/engines/eevee/` |
| Compositor | `SB/compositor/`, `SB/nodes/composite/nodes/` |
| Color management | `SB/imbuf/intern/colormanagement.cc`, `SB/imbuf/opencolorio/`, `release/datafiles/colormanagement/` |
| Transform & gizmo | `SB/editors/transform/`, `SB/windowmanager/gizmo/`, `SB/editors/space_view3d/view3d_gizmo_*` |
| Undo | `SB/blenkernel/intern/undo_system.cc`, `SB/blenloader/intern/undofile.cc`, `SB/editors/undo/` |
| Timeline / NLA / drivers | `SB/editors/animation/`, `SB/editors/space_graph/`, `SB/editors/space_nla/`, `SB/animrig/intern/` |

---

## 9. Lampiran B — Item Roadmap yang Sudah Punya Fondasi

| Item roadmap | Bukti di Aetheria |
|---|---|
| Shape keys + pose corrective | `core/rigging/src/shapekeys/mod.rs` |
| Twist bone distribution | `core/rigging/src/bind/twist.rs` |
| Pole target & Aim | `core/rigging/src/core/drivers/constraints.rs` |
| Skin quality metrics | `core/rigging/src/bind/skin_metrics.rs` |
| Foot slide & floor penetration | `core/rigging/src/lint/organic.rs` |
| Self-intersection / swept CCD | `core/rigging/src/lint/{bvh,swept_ccd}.rs` |
| Jolt + XPBD | `core/motion/src/core/{sim/jolt_physics,sim/xpbd_softbody,sim/secondary_physics,timeline/world}.rs` |
| Material IR + surface signals | `core/material/src/core/graph/ir.rs`, `core/geometry/src/core/surface/surface_signals.rs` |
| Bake material + mesh maps | `core/material/src/core/baking/{bake,maps}.rs` |
| 3D texture paint | `core/material/src/core/baking/paint.rs` |
| OpenPBR BSDF + MIS | `core/render-cpu/src/cpu/{bsdf,path_cycles}.rs` |
| Denoise, bloom, tonemap | `core/render-cpu/src/cpu/post/postfx.rs`, `filmic_lut.rs` |
| Outline/gbuffer 5-tier | `core/render-gpu/src/shaders/{outline,gbuffer_outline}.wgsl` |
| Gizmo + brush math | `apps/src/components/studio/viewport_tools/` |
| Timeline dope/graph/nla/drivers | `apps/src/components/studio/timeline/MotionEditorSuite.tsx` |
| Undo/rollback transaksional | `core/geometry/src/lang/workflow.rs`, `session.rs` |
| Viewport brush backend | `core/scene-core/src/unified_scene.rs::apply_viewport_brush` |

---

## 10. Catatan Verifikasi

- Seluruh path `SB/...` dan `IN/...` di dokumen ini dicek terhadap daftar blob tree Blender `main` pada commit `7946f97e8a802c8f24e322da956340a1ee17bafc`.
- Path yang sengaja **tidak** dicantumkan karena tidak ada di tree: `node_shader_tex_musgrave.cc`, `blenlib/intern/mesh_bevel.cc`, `blenlib/intern/mesh_boolean_manifold.cc`, `geometry/intern/volume_to_mesh.cc`, `windowmanager/gizmo/intern/wm_gizmo_wmapi.cc`.
- Klaim "sudah ada" di Aetheria didasarkan pada pembacaan file/fungsi yang disebut, bukan asumsi dari nama crate.
- Nomor baris tidak dicantumkan karena kode Blender bergerak cepat; gunakan nama file + nama fungsi sebagai jangkar pencarian.
