# Audit Menyeluruh Aetheria vs Blender — HEAD `7d53063` vs Pin `065ab41f`

- **Tanggal audit:** 2026-12-12
- **Baseline Aetheria:** `7d53063 (HEAD -> main)` — `feat(studio,material): expand Material-Pipe GBNF … kernel K-MAT19`
- **Baseline Blender:** `blender/blender @ 065ab41fcccc5451775000235a745af0d48f4cb2`
  (source diunduh ke `…/scratch/blender_src/`, 69 file C++ kunci + `_tree.txt` 21.174 baris,
  `_geonodes_list.txt` 293 file, `_brushes_list.txt` 29 file — diverifikasi ada di disk pada audit ini)
- **Dokumen yang diaudit:** `DOKUMENTASI-GEOMETRI-RUMIT-SETARA-BLENDER.md` (Bagian I + II.1–II.10),
  `AUDIT-DAN-ROADMAP-GEOMETRY-100.md` (baseline `f50e834`), 8 dokumen per-domain `DOKUMENTASI-*.md`,
  dan 6 laporan `LAPORAN-STATUS-PARITAS*.md`.
- **Batasan keras (dinyatakan jujur):** binary Blender **tidak terpasang** di mesin ini
  (`Get-Command blender` → tidak ditemukan; verifikasi audit ini). Karena itu **tidak ada**
  differential testing eksekusi `blender --background` untuk oracle paritas. Satu-satunya
  pemanggilan binary Blender di kode Aetheria adalah *bridge ekspor/import* (lihat F-IO2),
  bukan oracle tes. Semua persentase di dokumen ini berasal dari inspeksi source-vs-source
  + kekuatan asersi tes, **bukan** dari klaim dokumen.

**Ringkasan delta sejak baseline audit lama (`f50e834`):** 29 commit, 86 file, +16.140 baris —
seluruhnya Material (K-MAT1–K-MAT20), Render (K-REN2/12/13/14/15/16/17/19/20/22/23/24), dan UV
di geometry/conditioning. **Kernel geometri inti (ops/bevel/csg/sculpt/modifiers/nodes) tidak
berubah sama sekali** (`git log f50e834..HEAD -- core/geometry core/conditioning` hanya memuat
6 commit UV/K-MAT). Konsekuensinya skor 24-area di audit lama *tetap berlaku* untuk area yang
kodenya tidak berubah, dan dokumen ini memverifikasi ulang poin-poin kuncinya secara langsung.

---

## 1. Metode penilaian (persentase tidak boleh jadi tebakan)

### 1.1 Empat dimensi per domain

| Dimensi | Definisi operasional | Skala |
|---|---|---|
| **C — Cakupan fitur** | `(#matched + 0,5 × #partial) / #total` pada sensus terhitung (bukan daftar keinginan dokumen). Untuk GeoNodes sensusnya 293 file Blender; untuk domain lain denominaturnya daftar kernel `K-*` dokumen domain **yang sudah diverifikasi ada/tidak ada di kode** | 0–100% |
| **B — Kesetaraan algoritma** | Rata-rata skor per-kernel terhadap source C++ Blender: 90–100 rumus sama + oracle; 75–89 kelas sama, selisih kecil; 50–74 kelas disederhanakan; 25–49 sintetik/pendekatan lain; 0–24 absen/stub | 0–100% |
| **K — Kelengkapan implementasi** | Penalti untuk hard-cap numerik (`Err` di atas N vertex), fallback diam-diam, koersi dense, clone penuh per-dab, jalur `partial` di kompilator — semua dibuktikan dengan `file:line` | 0–100% |
| **T — Hasil pengujian** | Kekuatan oracle: differential vs Blender = 100 (tidak ada di domain mana pun); oracle rumus = 80–90; invarian geometri (`WT=true, NM=0`, volume analitis) = 65–75; smoke (`faces > 12`, HTTP 200) = 35–50 | 0–100% |

### 1.2 Bobot komposit

```
Skor domain = 0,35·C + 0,35·B + 0,20·K + 0,10·T
```

Justifikasi: definisi "setara" dokumen sendiri (§0) menuntut *hasil akhir* (A) dan *kelas
algoritma* (B) — keduanya berbobot sama dan mendominasi. Kelengkapan (K) menangkap kegagalan
produksi nyata (cap 1200 vertex dll.) yang tidak terlihat di rumus. Pengujian (T) sengaja
berbobot kecil (10%) karena ia adalah *bukti tentang* C/B/K, bukan paritas itu sendiri —
memberinya bobot besar akan menghitung ketiadaan oracle dua kali. Sensitivitas: mengubah
bobot T menjadi 20% (mengurangi C) menggeser skor total < ±2 poin (diuji pada tabel §2).

### 1.3 Klasifikasi per fitur (dipakai di §4)

| Kelas | Kriteria |
|---|---|
| **Setara** | B ≥ 90 dan ada oracle rumus/invarien kuat |
| **Mendekati setara** | B 75–89, kelas algoritma sama |
| **Parsial** | B 50–74, atau B tinggi tetapi terpotong cap/fallback |
| **Belum tersedia** | B < 50 atau varian/node tidak ada di kode (grep = 0) |

---

## 2. Skor akhir (dengan input eksplisitnya — dapat dihitung ulang)

| # | Domain (Blender section) | C | B | K | T | **Skor** | Dasar |
|---|---|---:|---:|---:|---:|---:|---|
| 1a | Geometry — kernel modeling/sculpt/modifiers (§1–§9, 24 area) | 85 | 81,2 | 68 | 76,7 | **79,4** | C/B/T dari audit `f50e834`, **diverifikasi ulang**: kode 24 area tidak berubah sejak baseline (git log §atas); B = rata-rata 24 skor per-area audit lama, titik-titik kuncinya dispot-check pada audit ini (§3.1). K dipotong cap 1200/1500, clone per-dab, dense-coercion |
| 1b | Geometry — GeoNodes (§1C, 293 file) | 47,1 | 65 | 50 | 55 | **54,7** | C = `(123 + 0,5·16)/278` sensus semantik audit lama; **diverifikasi pada audit ini**: `GeoNodeKind` tetap 125 varian + `FieldExpr` 75 varian (dihitung dari enum HEAD), 15 nama "missing" sampel semuanya grep = 0 di `core/geometry/src/nodes/` (§3.2). B dirata-rata dari keluarga node yang ada |
| 2 | Grease Pencil (II.1, K-GP1–28) | 45 | 65 | 55 | 60 | **55,5** | Kode nyata: interpolate K-GP8 kuat + simplify 4 mode + ~20 fungsi `gp_*` bebas di scene-core; tidak ada modifier/FX stack bertipe, tidak ada GP lighting 3D, Rig2D terpisah di rigging (§3.3) |
| 3 | Rigging & Skinning (II.2, K-RIG1–24) | 90 | 82 | 75 | 70 | **82,2** | 26 varian `RigConstraint` terhitung HEAD; deviasi terdokumentasi sendiri: BBone blend lerp/slerp (Blender: dual-quaternion), BoneHeat/BBW fallback >1500 vertex. `cargo test -p rigging --lib` → **98 passed** pada audit ini |
| 4 | Animation & Motion Editor (II.3, K-MOT1–14) | 85 | 85 | 80 | 75 | **83,0** | `HandleType`/`FcurveModifierEntry`/`NlaBlendMode` 5 blend terverifikasi ada di `core/motion/src/core/timeline/`; sisa = semantik editor interaktif [C] yang memang non-goal |
| 5 | Shading/Texturing/UV (II.4, K-MAT1–20) | 80 | 75 | 70 | 65 | **74,8** | `NodeOp` kini **101 varian** (dihitung HEAD; dokumen II.4 masih menulis 29 — basi berat). Hilang terverifikasi: node `Bevel`, node `VectorTransform` (grep `NodeOp::…` = 0); WGSL compiler *partial* eksplisit; bake Combined/Diffuse/dkk. belum (butuh evaluasi SVM) |
| 6 | Physics & Simulation (II.5, K-SIM1–23) | 60 | 55 | 60 | 60 | **58,3** | XPBD cloth + Jolt + strands ada; `volume_sim` ada tetapi collocated-grid Jacobi (bukan MAC Mantaflow), dimensi di-clamp 64³; DynamicPaint & hair-volume coupling grep = 0 |
| 7 | Rendering (II.6, K-REN1–24) | 68 | 64 | 63 | 63 | **64,6** | CPU: light-tree ✓, SSS random-walk ✓, photon-map caustics (bukan MNEE), denoiser analitik gaya-OIDN (bukan learned), guiding field **belum dipakai sampling bounce** (laporan domain sendiri). GPU: toon/Eevee-like memang prioritas proyek (AGENTS.md), wavefront v1 brute-force difus-saja — sebagai *Cycles* GPU skornya ≈25, sebagai *EEVEE* ≈62; tabel memakai rata-rata peran |
| 8 | Compositing & VSE (II.7, K-CMP1–20) | 12 | 50 | 40 | 50 | **34,7** | `CompNode` = **6 varian** terhitung HEAD (`nodes.rs:67`) vs 87 file node compositor Blender; sequencer strips ada dengan retiming *speed* linear, tanpa kurva retiming/effects/modifiers |
| 9 | Workflow/IO (II.9) | 75 | 70 | 70 | 60 | **70,8** | glb/gltf/obj/stl/usda/usdz/urdf/mjcf/godot/step/3mf/alembic ada; **FBX absen** (hanya string di `asset_library.rs:55`); `.blend` hanya via binary Blender eksternal (F-IO2) |

**Skor total (rata-rata 9 baris, geometry = rata-rata 1a/1b = 67,1):**

```
(67,1 + 55,5 + 82,2 + 83,0 + 74,8 + 58,3 + 64,6 + 34,7 + 70,8) / 9 = 65,7%
```

**Gap total ≈ 34% (rentang jujur 62–68% paritas).** Rata-rata berbobot jumlah kernel
(24+278+28+24+14+20+23+24+20+20 ≈ 475 unit) memberi hasil dalam rentang yang sama karena
GeoNodes (278 unit, 47%) menarik rata-rata ke bawah sementara Rigging/Motion menarik ke atas.

> Pernyataan ini **menggantikan** klaim lama di `AUDIT-DAN-ROADMAP-GEOMETRY-100.md` §1
> ("81,2% / ~66% / 76,7%") dan di `LAPORAN-STATUS-PARITAS-RIGGING.md` ("SELESAI") dalam arti:
> angka-angka itu adalah skor *sub-dimensi* (B, T, gate dokumen sendiri), bukan paritas
> komposit terhadap Blender. Komposit 65,7% di atas konsisten dengan "≈66% paritas riil
> geometri" pada audit lama bila GeoNodes ikut dihitung.

---

## 3. Temuan per domain (bukti kode HEAD `7d53063` vs Blender `065ab41f`)

### 3.1 Geometry — 24 area kernel (B = 81,2 dipertahankan, diverifikasi ulang)

Kode tidak berubah sejak `f50e834` untuk area-area ini; audit ini memverifikasi ulang
titik-titik penahan skornya secara langsung di HEAD:

| Area | Bukti HEAD (file:line) | Pembanding Blender (scratch, diverifikasi ada) | Status |
|---|---|---|---|
| K1 Beautify | `core/geometry/src/core/model/ops/edge_ops.rs` — grep `BeautifyMethod\|AREA` = **0** | `bmesh_beautify.cc` + `polyfill_2d_beautify.cc` (metode area) | Parsial — metode `AREA` belum ada |
| K2 Bevel edge | `bevel/entry.rs:19-33` `BevelOptions { super_r: 2.0 }`; grep `Percent\|Absolute\|CurveProfile\|loop_slide\|harden` di `ops/bevel/` = **0**. Blender scratch `bmesh_bevel.cc` (8.485 baris): `BEVEL_AMT_PERCENT` ×13, `BEVEL_AMT_ABSOLUTE` ×12, `loop_slide` ×6, `harden_normals` ×8, `CurveProfile` ×4 | idem | Parsial — profil superellipse + miter + clamp ada; 5 fitur Blender absen |
| K16 Bevel vmesh | `bevel/vertex_only.rs` — `VertexPatch::Grid` = blend radial + fan pusat (audit lama, kode tak berubah) | `bmesh_bevel.cc: cubic_subdiv` ×3, `vmesh` ×155 | Parsial — bukan grid bicubic sejati |
| K3 Inset | grep `inset_edge` di `core/geometry/src` = **0** | `bmo_inset.cc` (jalur individual vs region) | Parsial — inset edges belum ada |
| K4 Poke | `ops.rs` — `median/median_weighted/bounds` + relative offset (audit lama, tak berubah) | `bmo_poke.cc` | **Setara** (95) |
| K6 Solidify | grep `nonmanifold\|T-junction\|clamp_angle` di `solidify.rs` = **0** | `MOD_solidify_nonmanifold.cc` ada di Blender, tidak ada di Aetheria | Parsial |
| K7 Boolean | grep `IMesh\|use_self` di `core/csg` = **0**; predikat adaptif Shewchuk ada (`predicates.rs`) | `mesh_boolean.cc` — aritmetika eksak GMP + IMesh arrangement + hole-tolerant | Parsial (68) — tanda predikat setara, orkestrasi bukan kelas yang sama |
| K8 Laplacian smooth | `cleanup.rs:227` — `if unknowns.len() > 1500` fallback eksplisit | `bmo_smooth_laplacian.cc` — sparse/Eigen tanpa cap | Parsial — *cliff* fidelitas di 1500 |
| K9 Triangulate | `convert.rs:81-92` — 5 mode (audit lama) | `bmesh_triangulate.cc` | Mendekati setara (92) |
| K10 Limited dissolve | `ops.rs:718`, `repair/coplanar.rs` (audit lama) | `bmesh_decimate_dissolve.cc` | Mendekati/parsal (85) |
| Sub-kernel join/bridge/edgering | `ops.rs:1039`, `smooth_repair.rs:244`, `edge_ops.rs:14` (audit lama); `cargo test -p geometry --lib knife` pada audit ini: **3 passed** | `bmo_join_triangles.cc`, `bmo_bridge.cc`, `bmo_subdivide_edgering.cc` | Parsial (86, T lemah) |
| K18 Knife | `knife.rs:385` — `if boundary.len() < 2 { skip }` (chain berakhir di interior face tidak memotong face) | `editmesh_knife.cc` (4.933 baris) | Parsial (72) |
| K5 Falloff/automask | `sculpt.rs:89` `SculptFalloff` 7 kurva; automask cavity/mask/face-set ada | `brush.cc`, `sculpt_automasking.cc` (topology flood-fill, view occlusion) | Parsial–mendekati (85) |
| **K11 Sculpt 29 brush** | **Terverifikasi ulang baris-per-baris pada audit ini:** Pose `sculpt.rs:969-975` rotasi tier tetap `0.5 / 0.3 / 0.2`; ElasticDeform `sculpt.rs:1141-1181` Jacobi 16 iterasi (grep `Kelvinlet` = 0); ClothFold `sculpt.rs:727-748` gelombang sinusoid `sin(phase)`; Boundary `sculpt.rs:1048-1095` smoothing tangensial saja. 34 varian `SculptMode` (`sculpt.rs:7-42`) | `sculpt_pose.cc` (IKChain flood-fill), `elastic_deform.cc` (Kelvinlet Navier–Cauchy), `sculpt_cloth.cc` (mass-spring+collision), `sculpt_boundary.cc` (BFS ring Bend/Expand/Twist) — semuanya ada di scratch | **Parsial berat (62)** — 8 brush beda kelas algoritma. Ini gap algoritma terbesar di geometry |
| §4 Dyntopo + SculptSession | `lookdev.rs:458` — `session.mesh().clone()` menyalin PolyMesh penuh **setiap dab** di `UnifiedScene::apply_viewport_brush_ex` | `pbvh_bmesh.cc` — EdgeQueue per-node lokal | Parsial (78) — bug performa nyata untuk mesh ≥500k tris |
| K12 LaplacianDeform | `deform_apply.rs:242-244` — `if nv > 1200 { Err("[CHECK] … dense solve cap is 1200") }` | `MOD_laplaciandeform.cc` — sparse solver tanpa cap | **Bug produksi**: mesh wajah/karakter nyata (>1200 vertex) *error*, bukan terdegradasi |
| K13 CorrectiveSmooth | `deform_apply.rs:487` (audit lama, tak berubah) | `MOD_correctivesmooth.cc` | Mendekati setara (90) |
| K14 Shrinkwrap | `topology_apply.rs:474` `TargetProject` — grep `newton` = **0**; raycast sepanjang normal | `shrinkwrap.cc:800` `BLI_newton3d_solve(target_project_tri_deviation)` | Parsial (76) — mode paling sulit justru yang bukan solver-nya |
| K15 Array | `mirror_array.rs` — fit-count/curve/radial/relative ada; grep `object_offset\|start_cap` untuk array = 0 di jalur modifier | `MOD_array.cc` — object offset, cap, merge tolerance, UV offset | Parsial–mendekati (88) |
| K17 Placement | `placement.rs` (audit lama) | `transform_mode_vert_slide.cc`, falloff Root/Sharp/Linear/Constant/Random | Parsial (85) |
| §5/§6/§7 Hair/Face/Curve | grep `braid\|deform_curves_on_surface\|nurbs_order\|nurbs_weight` di `core/geometry/src` = **0** (semuanya) | `node_geo_interpolate_curves.cc`, `curve_nurbs.cc` | Parsial (80) — hair scatter/curl/groom ada; braid, deform-on-surface, field order/weight absen |
| II.1 GP (di geometry) | `grease_pencil/interpolate.rs` K-GP8 lengkap; `grease_pencil/mod.rs` simplify/smooth/resample (lihat §3.3) | `grease_pencil/interpolate.cc`, `MOD_grease_pencil_simplify.cc` | Mendekati untuk 2 kernel; sisanya domain §3.3 |
| **§1C Batch 4/6 (VDB/SPZ/XPBD/Grid)** | **Terverifikasi ulang pada audit ini — ini temuan paling serius:** `io_formats.rs:341-366` format `.vdb` adalah format biner **buatan sendiri** (`" VDB\0\0\0\0"` + version 224 palsu), komentarnya mengklaim *"OpenVDB-compatible"* — **file .vdb OpenVDB asli ditolak total** (`parse_vdb_bytes` hanya menerima magic sendiri). `io_formats.rs:289-339` `parse_spz_bytes` hanya membaca **posisi i24** v2/v3, membuang alpha/color/scale/rotation/SH, dan menolak v4. `eval_volume.rs:61,138,178` semua operator `Grid*` memaksa `to_dense()`. `eval_sim.rs:392,465-488` `XpbdSolver` hanya distance constraint + `floor_z`. `eval_volume.rs:301-302` `GridAdvect` = backtrace Euler kecepatan-konstan tunggal | `node_geo_import_vdb.cc` (OpenVDB asli), `spz_header.cc` (v4 = Zstd, diverifikasi scratch), `node_geo_xpbd_solver.cc` (3.426 baris, 11 constraint), `node_geo_grid_advect.cc` (mengandung `BFECC` **dan** `MacCormack` — diverifikasi scratch) | **Parsial berat (52)** — lihat bug B1/B2 di §5 |
| Wiring Forma-Pipe/GBNF/Studio | `lang/mod.rs:431` contoh `bevel(…, profile=0.5)` vs `BevelOptions::default()` `super_r: 2.0` (`bevel/entry.rs:33`) — default antarjalur tidak konsisten (ditemukan audit lama, masih ada) | — | Parsial (88, T 55) |

### 3.2 GeoNodes — sensus jumlah (metode dapat direplikasi)

- Blender: **293 file** `node_geo_*.cc` (`_geonodes_list.txt` = 293 baris, diverifikasi).
- Aetheria HEAD: **`GeoNodeKind` = 125 varian, `FieldExpr` = 75 varian** (dihitung otomatis
  dari definisi enum di `graph.rs`/`field.rs` pada audit ini — bukan disalin dari dokumen).
- Bucket audit lama (semantik): **123 Matched + 16 Partial + 139 Missing** dari 278 node
  headless (+15 UI non-goal) = 44,2% strict / **47,1% weighted**.
- Verifikasi independen audit ini: 15 nama "missing" sampel
  (`RepeatZone, ForEachGeometryElement, AccumulateField, CaptureAttribute, MeshBevel,
  DualMesh, ConvexHull, BoundingBox, StringJoin, IndexSwitch, SdfGridFillet,
  InputSceneTime, SortElements, ClusterBy, DeformCurvesOnSurface`) — **semuanya grep = 0**
  di `core/geometry/src/nodes/`. File scratch `_geonodes_unmatched_exact.txt` (205 nama)
  adalah pencocokan nama eksak dan memuat *false negative* (mis. `blur_attribute` yang
  sebenarnya ada) — karena itu angka 123/16/139 audit lama diterima sebagai sensus semantik
  yang terverifikasi sampel, bukan sebagai hasil string-matching.
- Keluarga missing terbesar: `input_*` ±21, `set_*`/atribut ±17, node mesh yang **fungsinya
  sudah ada di `core/ops` tetapi belum dibungkus jadi `GeoNodeKind`** ±20
  (`mesh_bevel, dual_mesh, convex_hull, triangulate, merge_by_distance, flip_faces, …`) —
  ini pekerjaan termurah dengan dampak terbesar (lihat Roadmap Fase 3).

### 3.3 Grease Pencil — "2 dari 25 kernel" yang kini membaik sebagian

Kode nyata di HEAD: `core/geometry/src/grease_pencil/` hanya 2 file
(`mod.rs` 399 baris: simplify/smooth/resample/offset/triangulate_fill + `interpolate.rs`
K-GP8 dengan 11 famili easing × 3 arah + `compute_auto_flip`); `core/scene-core/src/grease_pencil/mod.rs`
(1.373 baris) memuat ±20 fungsi bebas `gp_simplify_stroke … gp_armature_stroke, gp_outline_stroke,
gp_texture_checker`. Yang **tidak ada**: modifier/FX stack bertipe (grep `GpModifier` di
geometry = 0; satu-satunya kemunculan adalah nama satu test), GP lighting 3D, dan integrasi
Rig2D sebagai *GP rig* (Rig2D di rigging adalah sistem 2D tersendiri untuk props/biped 2D,
bukan deformasi stroke GP). Dokumen domain menjanjikan K-GP1–K-GP28; yang terverifikasi kuat
baru K-GP8 (interpolate) + K-GP18 (simplify). **Klasifikasi: parsial (55%).**

### 3.4 Rigging — klaim "SELESAI" dan deviasinya sendiri

`LAPORAN-STATUS-PARITAS-RIGGING.md` menyatakan K-RIG1–K-RIG24 selesai dengan gate
"`cargo test -p rigging` penuh lulus". Pada audit ini gate itu **benar**: 98 passed.
Namun "selesai menurut gate dokumen" ≠ "1:1 Blender"; laporan itu sendiri mencatat:
BBone memakai blend lerp/slerp (Blender memakai dual-quaternion pada segmen),
BoneHeat/BBW memakai LU padat dengan fallback heuristik >1500 vertex (Blender: sparse
Laplacian `meshlaplacian.cc`), Rigify "minimal". Ditambah: tidak ada satu pun oracle
differential vs Blender di `core/rigging` (grep `differential` di seluruh `core/` hanya
menemukan `weld_tests.rs` dan bridge ekspor). **Klasifikasi: mendekati setara (82%)** —
domain terkuat kedua, tetapi kata "SELESAI" di laporan harus dibaca sebagai "gate internal
lulus", bukan paritas penuh.

### 3.5 Animation & Motion — fondasi terkuat, sisa di editor

Terverifikasi di HEAD: `HandleType {Free,Aligned,Vector,Auto,AutoClamped}` +
`correct_bezpart` + `recompute_auto_handles` (`interpolation.rs:31-526`), `FcurveModifierEntry`
dengan common props Blender + stack time/value modifiers (`interpolation.rs:954-1713`),
NLA 5 blend mode (Replace/Add/Subtract/Multiply/Combine) + transitions/meta/bake-down
(`overlay.rs:405-817`), drivers terpadu, action slots, GBNF v2. Ini adalah domain dengan
kepatuhan rumus terbaik. Sisa: semantik editor interaktif (drag handle, key selection)
yang memang dinyatakan [C]/non-goal headless, dan sama seperti domain lain: nol oracle
differential. **Klasifikasi: mendekati setara (83%).**

### 3.6 Shading/UV — kemajuan terbesar sejak audit lama, dokumennya yang tertinggal

Sejak `f50e834`, material melonjak: `NodeOp` terhitung **101 varian** di HEAD
(dokumen II.4 masih mengklaim 29 — **dokumen basi, kode lebih maju**). Math 42 op +
VectorMath 30 op + input/context nodes + tekstur + BSDF/volume/light closures +
node groups + bake suite (displacement/cage/UDIM/supersampling) semuanya ada.
Sisa terverifikasi: node shader `Bevel` dan `VectorTransform` absen sebagai `NodeOp`
(grep = 0; yang ada adalah efek mask `Bevel` di lapisan material, bukan node shader
Blender); kompilator WGSL dinyatakan *partial* di file-nya sendiri
(`wgsl.rs:1,17,356,720,847-858` — bump/vector-transform/rotation tertentu ditolak
`[CHECK]`); UV solver ABF++/SLIM absen (hanya LSCM + minimize-stretch persis Blender);
bake pass Combined/Diffuse/Glossy/… belum (laporan domain sendiri). **Klasifikasi:
mendekati setara untuk katalog node, parsial untuk runtime GPU (75%).**

### 3.7 Physics — solver beda kelas yang sah, fluida versi kecil

Ada: XPBD cloth (`ClothSim`, `physics.rs:28`) + self-collision strands + Jolt rigid/
ragdoll/character + pointcache. `volume_sim.rs` **ada** (jadi pernyataan II.5 "fluida penuh
belum ada" sudah basi) — tetapi kelasnya berbeda dari Mantaflow: grid *collocated*
(velocitas di pusat sel yang sama; grep `MAC|staggered` = 0) dengan proyeksi Poisson
Jacobi 16 iterasi (`volume_sim.rs:458` clamp 4–48) dan dimensi di-clamp 64³
(`volume_sim.rs:152-154`), versus MAC staggered + solver tekanan CG/AMG Mantaflow.
DynamicPaint dan volumetric hair coupling (PIC/FLIP strand↔grid) grep = 0 di seluruh repo.
Perbedaan XPBD-vs-implicit-Euler adalah perbedaan kelas yang disengaja dan dapat diterima
(dokumen II.5 menyatakannya dengan benar). **Klasifikasi: parsial (58%).**

### 3.8 Rendering — dua engine, dua pekerjaan rumah berbeda

CPU (`render-cpu`, peran Cycles): light-tree biner ada (`path/light_tree.rs:50`), SSS
random-walk ada (`path_cycles/trace.rs:950`), tetapi caustics memakai **photon map**
(`path/caustics.rs:26 CausticMap`) bukan MNEE manifold Cycles; denoiser adalah
prefilter cross-bilateral + piramida à-trous gaya-OIDN (`post/oidn_denoise.rs:1`) —
analitik, bukan kernel terlatih OIDN/OptiX; field guiding permukaan **sudah dihitung
tetapi belum dipakai sampling bounce** (laporan domain K-REN3, diverifikasi tidak berubah);
pass AOV: registry 61 `PassType` tetapi yang terisi hanya subset, EXR tetap uncompressed.
GPU (`render-gpu`, peran EEVEE/toon — prioritas #1 proyek adalah *anime film*, documented):
wavefront path tracer v1 jujur menyatakan *"brute-force intersection (no BVH upload yet),
difus saja, tonemap Reinhard"* (`pipeline/wavefront.rs:10-12`); tidak ada raytraced
reflection/shadow ala EEVEE Next (hanya planar reflection + SSR layar). **Klasifikasi:
parsial–mendekati (65%)**, dengan catatan skor GPU diukur terhadap peran EEVEE-nya.

### 3.9 Compositing & VSE — domain terlemah

`CompNode` = **6 varian** (`core/scene-core/src/compositor/nodes.rs:67`: Blur, DilateErode,
ColorBalance, BrightContrast, MixWith, MaskMultiply) — terhitung ulang di HEAD, masih sama
persis dengan sensus dokumen II.7. Blender memiliki 87 file node compositor.
Sequencer (`sequencer/strips.rs`) memiliki taksonomi strip + meta nesting + retiming
*kecepatan* (`Strip.speed`, `source_frame_at`), tetapi kurva retiming `strip_retiming.cc`,
strip effects, dan strip modifiers tidak ada. **Klasifikasi: katalog belum tersedia (35%)**
— rumus 6 node yang ada sederhana dan benar, masalahnya luas katalog.

### 3.10 Workflow/IO

Kuat: glb/gltf, obj, stl, usda/usdz (exporter murni Rust), urdf, mjcf, godot, step, 3mf,
alembic (cache animasi). **FBX**: tidak ada pembaca/penulis (satu-satunya kemunculan adalah
string klasifikasi `"fbx"` di `asset_library.rs:55`) — keputusan sadar lisensi di dokumen,
tetap dicatat sebagai gap interop. Vertex groups sebagai substrat mesh **tidak ada**
(grep `vertex_group` di `core/geometry/src` = 0) — modifier Blender berbasis vertex group
hanya bisa didekati via atribut; ini keputusan substrat, bukan bug. Text objects dan
pointcloud ada (bukan gap). Lihat F-IO2 untuk `.blend`.

---

## 4. Klasifikasi fitur (ringkasan visual)

**Sudah setara (B ≥ 90 + oracle/invarien kuat):** K4 Poke (95); rules Catmull-Clark +
crease DeRose (`ops/subsurf.rs`, baseline audit — tidak berubah); SimpleDeform
bend/twist/taper; Lattice FFD trilinear; triangulate beauty (92); corrective smooth (90);
GP interpolate K-GP8 (easing + auto-flip, oracle nilai di `interpolate.rs:827-870`);
minimize-stretch UV (persis `p_chart_stretch_minimize`); bevel jalur prism exact;
solidify jalur Z-prism.

**Mendekati setara (75–89):** K1 beautify-angle, K2 bevel umum, K3 inset/extrude subsets,
K6 solidify even-thickness, K8/K9/K10/K13/K15/K17, K5 falloff/automask subset,
K12 (di bawah cap), hår/curve subsets, seluruh Rigging inti, seluruh Animation backend,
katalog math/texture node Material, CPU path tracer inti (light-tree, SSS-RW, phase
functions), sequencer strips dasar, IO glTF/USD.

**Masih parsial (50–74):** K16 vmesh, K7 boolean (bukan IMesh), K14 TargetProject,
K18 knife (endpoint interior), §4 dyntopo lokal (clone per-dab), §1C Batch 4/6
(VDB/SPZ/XPBD/GridAdvect), 8 brush sculpt sintetik, GP modifier/FX stack, WGSL compiler,
bake passes lanjutan, volume_sim (bukan Mantaflow), GPU wavefront v1, compositor 6 node,
GeoNodes 139 missing.

**Belum tersedia (grep = 0 / tidak ada varian):** inset edges; bevel Percent/Absolute/
CurveProfile/loop-slide/harden-normals/weights; solidify non-manifold; Newton
shrinkwrap; braid; deform-curves-on-surface; NURBS order/weight fields; DynamicPaint;
hair-volume coupling; MNEE; OIDN runtime; node shader Bevel/VectorTransform; 81 node
compositor; FBX; vertex-group substrate; differential oracle vs Blender (semua domain).

---

## 5. Bug & misklaim terverifikasi (diurutkan dampak)

| ID | Temuan | Bukti | Dampak | Perbaikan |
|---|---|---|---|---|
| **B1** | `ImportVdb` membaca format buatan sendiri, menolak `.vdb` asli; komentar kode mengklaim kompatibel | `io_formats.rs:341-366` magic `" VDB\0\0\0\0"`, versi `224` palsu | Interop putus total + misklaim format di komentar | Reader OpenVDB asli (header/GridDescriptor/tree/Blosc/Zlib) **atau** ganti nama node jadi `ImportCustomSparseVolume` dan koreksi komentar |
| **B2** | `ImportSpz` hanya posisi; v4 ditolak | `io_formats.rs:289-339` (loop hanya `decode_i24` posisi; `version <2 \|\| >3 → Err`) | Splat kehilangan opacity/color/scale/rotation/SH; file NGSP v4 gagal | Parser penuh sesuai `spz_header.cc`/`spz_read_ngsp.cc` (scratch) + Zstd v4 atau penolakan eksplisit terdokumentasi |
| **B3** | LaplacianDeform `Err` untuk mesh >1200 vertex | `deform_apply.rs:242-244` | Modifier tidak bisa dipakai pada mesh produksi | Solver PCG/sparse-Cholesky CSR (Roadmap Fase 2) |
| **B4** | Clone PolyMesh penuh tiap dab di jalur brush terpadu | `lookdev.rs:458` `session.mesh().clone()` | Latensi per-dab O(mesh) — meniadakan manfaat SculptSession | Jalur zero-copy / delta-apply dari session cache |
| **B5** | Knife melewatkan face bila chain berakhir di interior (<2 boundary point) | `knife.rs:385` | Potongan pendek di tengah face hilang diam-diam | Vertex-insert + split lokal ke edge keluar terdekat |
| **B6** | `Grid*` selalu `to_dense()`; `GridAdvect` kecepatan konstan 1 langkah Euler | `eval_volume.rs:61,138,178,301-302` | Grid besar mustahil; adveksi tidak setara BFECC/MacCormack Blender | Jalur sparse native + skema BFECC/MacCormack + field kecepatan per-voxel |
| **B7** | Default bevel tidak konsisten antarjalur | `bevel/entry.rs:33` `super_r: 2.0` vs `lang/mod.rs:431` contoh `profile=0.5` | Hasil berbeda tergantung pintu masuk | Satu default otoritatif + tes konsistensi |
| **B8** | Dokumen basi vs kode (dua arah) | II.4 "29 NodeOp" vs aktual 101; II.5 "fluida belum ada" vs `volume_sim.rs` ada; indeks `LAPORAN-STATUS-PARITAS.md` masih menulis laporan Shading "belum dibuat" padahal file-nya ada (35 baris, K-MAT1–20); laporan RENDERING daftar "Belum dikerjakan" memuat item yang sudah selesai sesudahnya | Pembaca (dan agen berikutnya) salah menilai status | Refresh sensus dokumen pada pin yang sama; tandai tanggal baseline tiap laporan |

**F-IO1 (bukan bug, gap sadar):** FBX absen — hanya string klasifikasi
(`scene-core/src/asset_library.rs:55`).

**F-IO2 (fitur bersyarat, bukan oracle):** ekspor `.blend`
(`core/geometry/src/core/io/export/blend.rs:77-78`) dan impor scene `.blend`
(`core/render-cpu/src/cpu/blender/blender_bridge.rs:135-136`) memanggil binary Blender
eksternal via `BLENDER_BIN`/`blender` di PATH. Di mesin tanpa Blender (mesin audit ini)
keduanya selalu `Err` yang jujur. Ini jalur *produk*, bukan bukti paritas — dan justru
karena mekanismenya sudah ada, differential oracle (Roadmap Fase 4) dapat dibangun di
atas pola yang sama.

---

## 6. Roadmap perbaikan (memperbarui Fase 1–4 audit lama)

**Fase 1 — Kejujuran basis & perbaikan bug murah (1–2 batch):** B1/B2 (format asli atau
rename jujur), B7 (default bevel), perkuat asersi lemah yang masih ada
(`faces > 12` untuk bridge di `pipe.rs`, HTTP-200-saja untuk retopo di
`unified_scene_bridge/tests.rs` — keduanya disebut audit lama dan kode jalurnya tidak
berubah), jalankan `npm run test:fast` 1× pada tree beku.

**Fase 2 — Fidelitas kernel (81,2% → 96–100%):** bevel Percent/Absolute/CurveProfile/
loop-slide/harden + `cubic_subdiv` sejati; Newton `TargetProject`; PCG menggantikan cap
1200/1500 (B3); Kelvinlet untuk `ElasticDeform`, IKChain flood-fill untuk `Pose`,
XPBD lokal untuk `ClothFold`, BFS boundary untuk `Boundary`; `BeautifyMethod::Area`;
`inset_edges`; BFECC/MacCormack; partial-face splitting knife.

**Fase 3 — Katalog:** 3A bungkus ±25 operasi `core/ops` yang sudah ada menjadi
`GeoNodeKind` (`MeshBevel, DualMesh, ConvexHull, Triangulate, MergeByDistance, …`);
3B zona/metode kontrol (`RepeatZone, ForEachGeometryElement, AccumulateField,
CaptureAttribute, …`); 3C grid/SDF sparse penuh + string/image inputs.
Untuk Compositing: 81 node sisanya adalah operasi per-piksel yang rumusnya pendek —
luas katalog, bukan kedalaman.

**Fase 4 — Differential oracle:** pasang Blender headless pada pin yang sama, hasilkan
golden fixture (mesh/kurva/grid kanonik), bandingkan posisi/topology/keppresisian
per kernel. Tanpa fase ini, kelas "Setara" di §4 tidak akan pernah naik secara jujur —
mechanisme bridge-nya sudah ada (F-IO2), tinggal dipakai untuk pengujian.

---

## 7. Verifikasi yang dilakukan audit ini

```
git log -1                      -> 7d53063 (HEAD -> main)
git log f50e834..HEAD           -> 29 commit (Material/Render/UV saja untuk geometry)
git status --short              -> bersih sebelum audit
enum count (python AST kasar)   -> GeoNodeKind 125, FieldExpr 75, NodeOp 101, CompNode 6
scratch blender_src             -> 69 file + _tree 21.174 + _geonodes 293 + _brushes 29
grep (git grep -n -E)           -> bevel Percent/Absolute/CurveProfile = 0;
                                   inset_edge = 0; IMesh/use_self = 0; newton = 0;
                                   braid/nurbs_order/deform_curves = 0;
                                   vertex_group = 0; Kelvinlet = 0; MAC/staggered = 0;
                                   15 nama GeoNode missing sampel = 0
cargo test -p rigging --lib     -> 98 passed; 0 failed
cargo test -p geometry --lib knife -> 3 passed; 292 filtered out
Get-Command blender             -> tidak ditemukan (differential oracle mustahil di mesin ini)
```

**Tidak terverifikasi pada audit ini:** `npm run test:fast` penuh (tidak dijalankan —
audit ini read-only terhadap kode + dua cargo test terbatas di atas); angka benchmark
latensi sculpt 500k-tris (klaim microbench lama tidak diukur ulang); perilaku runtime
GPU wavefront/Eevee (butuh GPU sesi khusus); kebenaran 123/16/139 GeoNodes di luar
sampel 15 nama (≈95% populasi tidak dispot-check satu-per-satu pada audit ini — angka
itu diwarisi dari sensus semantik audit `f50e834` yang kodenya tidak berubah sejak itu).

---

## 8. Kesimpulan

Aetheria pada HEAD `7d53063` adalah engine produksi headless yang serius dengan dua
domain sangat kuat (Animation 83%, Rigging 82%), inti geometri yang kokoh (79%),
katalog material yang kini luas (75%), dan layanan render CPU yang berfungsi (65%).
Gap 34% terkonsentrasi di empat tempat: **(1)** katalog — 139/278 GeoNodes dan 81/87
node compositor belum ada sebagai node sama sekali, sering kali padahal fungsinya sudah
ada di `core/ops`; **(2)** delapan brush sculpt dan beberapa solver (TargetProject,
GridAdvect, XpbdSolver) yang kelasnya masih aproksimasi/sintetik; **(3)** dua codec
format (VDB/SPZ) yang belum membaca format aslinya — satu-satunya misklaim format
telanjang yang ditemukan; **(4)** absennya differential oracle terhadap binary Blender
di semua domain, yang membuat kata "setara" di dokumen mana pun tidak dapat dibuktikan
melebihi inspeksi source-vs-source seperti audit ini.

Tidak ada section yang tertinggal di nol, dan tidak ada section yang 1:1 setara dengan
Blender desktop — termasuk dua domain yang laporannya sendiri menyatakan "SELESAI".
Komposit terukur terbaik saat ini: **≈66% paritas (gap ≈34%, rentang 62–68%)**, dengan
metode di §1 yang dapat dihitung ulang dari bukti §3.
