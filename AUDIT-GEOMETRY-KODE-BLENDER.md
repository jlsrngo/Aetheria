# Audit Forensik Geometry (`core/geometry` & `core/conditioning`) vs Blender 5.3.1

> **Branch:** `feat/geometry-zero-gap-b5` (Batch 1–3 merged: PR #29, #31, #33; Batch 4: PR #35; Batch 5: `feat/geometry-zero-gap-b5`)
> **Referensi Blender:** Blender v5.3.1 binary (`hash 6dba84d904e6`) & [`scripts/generate-blender-golden.py`]
> **Tanggal Pembaruan:** 2026-12-18
> **Status Umum:** **SELESAI UNTUK BATCH 1–5 (Semua Test Lulus; Batasan Arsitektur & Eksternal Dicatat Eksplisit)** — Seluruh blocker CI (`G-CI-01`) serta seluruh target parity Batch 1–5 (`G-A-*`, `G-B-*`, `G-C-*`, `G-D-*`, `G-E-*`, `G-F-IO-*`, `G-F-GN-*`, pengetatan `G-TEST-01`) telah dikerjakan dan diverifikasi. Perbedaan algoritma eksternal/lintas-crate (mis. pustaka C++ `Manifold` eksternal vs solver exact/imesh bawaan, `Bone Info` milik `core/rigging`, writer biner `.usdc`/rigging full-scene lintas `scene-core`, serta test OpenVDB real-fixture yang membutuhkan dir `.vdb` eksternal) tetap didokumentasikan secara jujur tanpa melebih-lebihkan klaim.

---

## 1. Status Penutupan Batch 1–5 & Verifikasi Teramati

| Batch | PR / Branch | Scope Utama | Status Verifikasi |
|---|---|---|---|
| **Batch 1** | PR #29 (`feat/geometry-zero-gap-b1`, **MERGED**) | `G-CI-01` (`enhanced_remesh_tests`), `G-F-IO-01` (`.abc` `.arbGeomParams`/metadata & `.ply` per-vertex `s`/`t`), `G-E-02` (`follow_active_quads`, `smart_uv_project`, `cube_project`) | Merged ke `main` — `BLENDER_IMPORT abc`/`ply` terbaca Blender 5.3.1 (`uvs=1 cols=1`) |
| **Batch 2** | PR #31 (`feat/geometry-zero-gap-b2`, **MERGED**) | `G-A-01` (`color_layers` & remap atribut `ops/`+`modifiers/`), `G-B-02` (`ExactTri` `color_layers` & `FaceCorner`), `G-C-01` (`Subsurf` `uv_smooth` 4 mode, `color_layers`, `loose_edges`, `Point`/`Edge`/`FaceCorner` attrs), `G-D-03` (`dyntopo` mask/layer sync) | Merged ke `main` |
| **Batch 3** | PR #33 (`feat/geometry-zero-gap-b3`, **MERGED**) | `G-A-02` (`subdivide_edges` Path/StraightCut + Hermite), `G-A-03` (`bevel` attr + `mark_seam`/`spread`), `G-A-04` (`spin` cap & `extrude` wall attrs), `G-A-05` (`apply_wireframe` delegasi, `connect_concave`, `decimate` seam), `G-B-03` (`ExactTriBvh` & `use_self` exact) | Merged ke `main` |
| **Batch 4** | PR #35 (`feat/geometry-zero-gap-b4`, `605a84f9`) | `G-C-02` (NURBS cyclic custom knots, NurbsPatch Bezier + col pole dedup, TTF format-12/`kern`/composite), `G-C-03` (`SimpleDeform` `bend`/`stretch` limits + watertight winding guard + stale `corner_normals`, `Hook::InverseSquare`, `ShrinkwrapBvh` `NearestVertex`/`Project`), `G-D-01/02/03` (Sculpt negative direction, hardness, Taubin lokal `Smooth`, `color_layers` sync, shared symmetry `FaceSets` ID, island-aware `automask_flags.face_sets`, `SculptSession` parity, `extract_face_sets` attrs) | Terverifikasi `--lib` 690 passed + live Blender 5.3.1 `33/33` |
| **Batch 5** | PR #36 (`feat/geometry-zero-gap-b5`, **MERGED**) | `G-E-01` (`octree_depth` Remesh, `dual.rs` grid sparse `512³`, ridge-protected smoothing, `conditioning::voxel` `16..=512`), `G-E-03` (`WeightedNormal` `keep_sharp=true` saat `smooth_angle_deg=None`), `G-F-IO-02` (`write_scene_obj_with_mtl_bytes`, smoothing group `s`, `loose_edges` `l`, FBX `LayerElementSmoothing`), `G-F-GN-01/02` (`MapRangeMode` stepped/smooth/smootherstep, `NoiseTexture` 3D/4D FBM, multi-spline `AttributedCurve`, `CurveToMesh` per-point `radius`/`tilt`, `RotateInstances` XYZ, `DeleteGeometry` full attr+`loose_edges`, `StringToCurves` justify, Volume `256³`), `G-TEST-01` (pengetatan asersi `blender_golden.rs`) | Merged ke `main` |
| **Blender Exactness** | `feat/geometry-blender-exact` | Penyelarasan eksak vs live Blender 5.3.1: `apply_skin` (mitered valence-2 elbow + subdivisi segmen `~2*r`, `skin_l_elbow` `28v/26f vol=0.304379` identik), `remesh_with_mode` (`octree_depth` `scale=0.9`, `296v/294f` identik pada `Blocks`/`Smooth`/`Sharp`), `StringToCurves` skala cap-height Bfont (`0.691 em`, area `0.33831` vs `0.33810`), serta pengetatan asersi `blender_golden.rs` (`skin_l_elbow`, `decimate_05` tri budget `112==112`, `extrude` 10-face manifold, `remesh_*_d3`, `gn_string_to_curves_fill`) | Terverifikasi `cargo check --workspace --tests`, full `geometry` suite (`0 failed`), + live Blender 5.3.1 `blender_golden` `33/33` |

### Catatan Batasan Arsitektur & Eksternal yang Tetap Berlaku (Jujur & Eksplisit)
- **Solver Boolean (`G-B-01`) & Remesh `Quad`:** `BoolSolver::Manifold` tidak mengikat pustaka C++ `Manifold` eksternal (menggunakan kernel Exact/iMesh internal); `RemeshMode::Quad` memakai quad Surface Nets + QEF (sedangkan pipeline retopo `quadrify` berada di `core/conditioning/src/quad/`).
- **IO & Rigging Lintas-Crate (`G-F-IO-02`, `F40`):** `Bone Info` berada di domain `core/rigging` (`docs/RIG.md`); writer biner `.usdc` penuh dan rig/skinned GLB multi-asset tetap ditangani pada boundary `core/scene-core`/`conditioning` (while importer `.usdc` + `.abc`/`.usda`/`.fbx`/`.obj`/`.glb`/`.ply`/`.stl` tetap terverifikasi dua arah terhadap Blender 5.3.1).
- **Lingkungan Test Eksternal (`G-TEST-01`/`G-TEST-02`):** `blender_golden.rs` (33 test) memakai `#[ignore]` karena memerlukan binary Blender 5.3.1 (`AETHERIA_BLENDER_EXE`) dan fixture JSON (`AETHERIA_BLENDER_GOLDEN_JSON`); `openvdb_real_fixtures_parse` memakai `#[ignore]` karena memerlukan `.vdb` eksternal (`AETHERIA_OPENVDB_FIXTURE_DIR`, dan `fire.vdb` dari OpenVDB sample dataset tetap dapat mengembalikan `Err` terkontrol tanpa panic/abort).

---

## 2. Rincian Temuan Audit Baseline (2026-12-17, Referensi Historis) & Akar Masalah Awal

| ID | Lokasi | Fakta Teramati | Akar Penyebab |
|---|---|---|---|
| **G-CI-01** | `core/geometry/tests/enhanced_remesh_tests.rs:68` | CI run `49951689969` job `Rust Workspace Tests` **FAILED**: `e3b_e3c_cylinder_and_sphere_volume_and_determinism` panic `silinder vol_rel_err=0.548% > 0.5%`. Akibatnya `CI Final Gate` failed dan PR #26 berstatus `BLOCKED`. | Verifikasi lokal sebelumnya hanya menjalankan `--lib`, `--test obj_comments`, dan `--test blender_golden`, tidak menjalankan seluruh target test `-p geometry`. Error volume voxel remesh silinder melebihi ambang `0.5%`. |

---

## 3. Anomali Live E2E Blender 5.3.1 (Terukur di `blender_golden`)

Nilai berikut tercatat langsung pada output `cargo test -p geometry --test blender_golden -- --ignored --nocapture` melawan `scripts/generate-blender-golden.py` (Blender v5.3.1):

| Kasus E2E | Hasil Aetheria | Hasil Blender 5.3.1 | Akar Masalah di Kode |
|---|---|---|---|
| `BLENDER_IMPORT abc` | `verts=8 faces=6 uvs=0 cols=0` | Sumber punya `uvs=24 cols=24` | `write_alembic_ogawa_bytes` (`alembic.rs:402-645`) tidak menulis `.arbGeomParams` untuk warna, menulis metadata `""` di `.vals` (`alembic.rs:609`), serta memakai header compound yang tidak cocok dengan `AbcCoreOgawa`. |
| `BLENDER_IMPORT ply` | `verts=8 faces=6 uvs=0 cols=1` | Importer PLY Blender expect `s`/`t` per-vertex | `write_ply_bytes` (`ply.rs:734-763`) hanya menulis `property list uchar float texcoord` per face; importer Blender 5.3.1 mengabaikannya. Warna corner juga ditimpa per-vertex (`ply.rs:668-676`). |
| `uv_follow_active_quads` | `area=0.21755` (+12.4%) | `area=0.19355` | `projections.rs:894-908` membuang `anchor` (`let _ = anchor;`) dan merata-ratakan sisi dengan **diagonal** quad; seluruh langkah juga dipaksa persegi panjang ortogonal (`:933-945`). |
| `uv_smart_project` | `area=0.5891` | `area=0.6358` | `projections.rs:694-712` memaksa normal ke 6 sumbu kardinal (`signed_projection_basis`) dan `shelf_pack` mengurangi margin luar penuh. |
| `uv_cube_project` (default) | `area=0.6667` (packed) | `area=6.0000` (overlapped) | `cube_project()` (`projections.rs:372-379`) mengaktifkan `pack_islands = true` secara default, berbeda dari default Blender. |
| `remesh_blocks_d3` / `remesh_smooth_d3` | `v=386 f=384` | `v=296` | Tidak ada octree `dualcon` (`octree_depth`); test memakai `voxel_size: 0.25` (grid `8×8×8` -> `9³-7³=386` vs octree `7×7×7` -> `8³-6³=296`), serta asersi volume hanya mengecek selisih `< 1.25` terhadap `8.0`. |
| `decimate_05` | `faces=112` | `faces=90` | QEM + face chart di `decimate.rs:450-465` berbeda stop-condition/triangulasi & di-assert longgar (`<= 25` selisih face). |
| `skin_l_elbow` | `v=16 f=14 vol=0.2832` | `v=28 f=26 vol=0.3044` | Topologi skin joint/branching berbeda signifikan; golden hanya memeriksa `watertight && |vol - golden| < 0.05`. |
| `extrude` (`blender_golden_extrude_matches`) | `faces=10` | `faces=11` | Selisih jumlah face pada skenario extrude (test hanya memeriksa posisi vertex top-face tertentu / AABB pada kasus tertentu). |

---

## 4. Daftar Temuan Kode per Slice

### A. Slice A — Mesh Ops & Modifiers (`core/geometry/src/core/model/`, `core/geometry/src/modifiers/`)

1. **`G-A-01` (`color_layers` & remap atribut sistemik hilang):**
   - Pencarian di `core/geometry/src/core/model/ops/` dan `core/geometry/src/modifiers/` menemukan **0 referensi `color_layers`**.
   - `dissolve_limited` (`ops.rs:1547-1557, 1643-1658`) menggabungkan face via vertex-keyed map (merusak UV seam, menghapus `colors`) dan tidak me-remap `vertex_normals`, `skin_vertices`, `edge_creases`, `sharp_edges`, `uv_seams`, `vertex_creases`, `sculpt_mask`, maupun `named_attributes` saat collapse vertex.
   - `triangulate_faces_ex` (`convert.rs:115-148`) membangun ulang `faces` tanpa memperbarui `uv_layers`, `color_layers`, `sharp_faces`, atau `named_attributes`.
   - `split_edges_core` (`edge_ops.rs:145-199`), `remove_doubles` (`cleanup.rs:172-205`), dan `weld_verts` (`merge_ops.rs:170-182`) menyisakan indeks basi atau memotong baris `uv_layers` secara salah (`row[..new_len]`).
2. **`G-A-02` (`subdivide_edges_ex` bug `Path`/`StraightCut` & `smooth` stub):**
   - `subdivide_edges.rs:495-540`: pada quad dengan 2 edge bertetangga terpotong (`k == 1`), `a1 = c_in[segs]` dan `b1 = c_out[0]` menunjuk vertex sudut yang sama -> menghasilkan quad degenerasi `[a0, corner, corner, b0]`; untuk `cuts > 1`, `527-531` melompati vertex tengah sehingga quad tumpang tindih.
   - `subdivide_edges.rs:254-270`: menghitung `h_off` lalu dibuang (`let _ = h_off;`); `use_sphere` dan `use_single_edge` belum ada.
3. **`G-A-03` (`bevel` & `ModifierKind::Bevel`):**
   - `bevel/general.rs:739-743` & `bevel/entry.rs:605-623`: jika `uv_layers` kosong, mesh yang hanya punya `Face::uvs`/`Face::colors`/`corner_normals` kehilangan semuanya.
   - `bevel/entry.rs:495-538` & `general.rs:552-562`: mode `Percent`/`Absolute` dirata-ratakan per edge (`mean_side`), `spread` hanya menskalakan miter vector seragam, dan `ModifierKind::Bevel` (`modifiers/types.rs:174-207`, `stack.rs:445-446`) tidak mengekspos `mark_seam` / `spread` (dipaksa `false` / `0.0`).
4. **`G-A-04` (`spin_verts_ex` sekat internal & `extrude_faces` inward/UV desync):**
   - `ops.rs:832-872`: mode extrude `spin_verts_ex` menduplikasi semua face sumber pada setiap step `1..steps-1`, menciptakan dinding partisi internal di dalam volume hasil spin.
   - `extrude.rs:64-66, 131, 190`: `offset.dot(own_normal) < 0` masih dialihkan ke `extrude_inward_pocket` (boolean difference), dan face dinding baru tidak menambah entri `uv_layers`/`color_layers`/Face attributes.
5. **`G-A-05` (`apply_wireframe` duplikat & `decimate` & `connect_concave` & `make_monkey`):**
   - `modifiers/topology_apply.rs:1187-1340` (`apply_wireframe`) masih menjadi implementasi terpisah dari `edge_ops::wireframe_faces`, menghasilkan strut terputus pada mesh non-manifold, serta membuang UV/color/atribut; `ModifierKind::Wireframe` kehilangan opsi `boundary`/`replace`/`even_offset`/`relative_offset`/`crease`/`material_offset`/`vgroup`.
   - `decimate.rs:450-465` mengambil `.first()` pada `chart_cols`/`chart_cns` (smearing seam), tanpa `symmetry`/`delimit`/`vgroup`; `ModifierKind::Decimate` membuang parameter `DissolveLimited`/`Unsubdivide`.
   - `connect.rs:55-96` (`connect_concave`) hanya triangulasi tanpa convex merge (`BM_face_convex_dissolve` tidak ada); `grid_fill_loop` (`fill_ops.rs:121-196`) mengisi `[0.0, 0.0]` di `uv_layers` tanpa blending kurvatur; `make_monkey` (`primitives/extra.rs:45-79`) bukan topologi Suzanne 500-quad Blender.

### B. Slice B — Boolean / CSG (`core/geometry/src/core/csg/boolean/`)

1. **`G-B-01` (Substitusi Solver `Manifold` / `Float` / `Auto`):**
   - `BoolSolver::Manifold` (`ops.rs:842-871`) tidak memakai solver Manifold Blender — hanya memvalidasi operand lalu mendelegasikan ke `imesh_boolean_op` (triangulated `BigRat` arrangement).
   - `BoolSolver::Float` (`ops.rs:604-672, 803-813`) masih menjalankan multi-stage inner/outer micro-perturbation + `repair_topology`, berbeda dari single-pass Blender Float.
   - `BoolSolver::Auto` (`ops.rs:581-589`) melewati Exact jika `faces > 4000` atau `coplanar_overlap_pair_count > 16`.
2. **`G-B-02` (`color_layers` & `FaceCorner` `named_attributes` hilang di Exact Boolean):**
   - `ExactTri` (`imesh.rs:270-282`) tidak memiliki field `color_layers`, dan `imesh_boolean_op` (`imesh.rs:1754-1760`) memanggil `transfer_attributes_with_policy(&combined, false, false)` (`transfer_face_corner = false`), membuang seluruh `color_layers` dan `FaceCorner` attributes. Proyeksi barycentric UV memakai `f64` 2D yang bisa gagal pada proyeksi degenerasi.
3. **`G-B-03` (`hole_tolerant`, `use_self`, `double_threshold`, & performa `O(N*M)`):**
   - `hole_tolerant = true` pada mesh terbuka menurunkan klasifikasi Exact ke `f64` `winding_number` (`imesh.rs:1581-1608`).
   - Segitiga degenerasi/kolinear diam-diam di-skip (`imesh.rs:1207-1255`); `clean_and_sound` (`ops.rs:29-32`) menerima `OverlapCheck::Unverified`.
   - `ModifierKind::Boolean` (`stack.rs:764-770`) menolak `use_self` pada solver selain `auto`; `double_threshold` (`ops.rs:814-872, 1034-1039`) diabaikan `Exact`/`Manifold`; `exact_ray_winding_pos` (`imesh.rs:1091-1177`) masih brute-force `O(cells * tris)` tanpa BVH.

### C. Slice C — Subsurf, Curves, Text & Deformers

1. **`G-C-01` (Subsurf stub options & korupsi `NamedAttribute`):**
   - `subsurf.rs:645`: `let _uv_smooth = opts.uv_smooth;` — seluruh 4 mode `SubsurfUvSmooth` menghasilkan interpolasi sudut yang identik.
   - `subsurf.rs:179-184`: `opts.quality` divalidasi `1..=10` lalu tidak pernah dipakai.
   - `subsurf.rs:764-798`: interpolasi `NamedAttribute` domain `Point` pada quad/n-gon (`m != 3`) menyalin `f.verts[0]` alih-alih merata-ratakan vertex polygon; domain `Edge` dan `FaceCorner` diabaikan (`_ => {}`); `color_layers`, `active_color_layer`, dan `loose_edges` dibuang (`:415-420`).
   - `apply_catmull_clark_limit_surface` (`subsurf.rs:891, 905`) memakai threshold diskontinu `edge_alpha > 0.25` dan meng-freeze vertex batas terbuka ketika `v_sharp_cnt != 2`. `ModifierKind::SubsurfLimit` (`stack.rs:348-370`) masih meng-clamp level `0..6` dan mengabaikan opsi crease/UV/boundary.
2. **`G-C-02` (Curves, NURBS Patch & Text):**
   - `curves.rs:109-112`: saat `opts.cyclic == true`, `nurbs_build_knots` mengabaikan `knot_mode` & `custom_knots` dan memaksa uniform knots; `lang/pipeline/eval.rs:152-168, 238-240` masih mengarahkan `bezier`/`nurbs` default ke path single-segment lama.
   - `nurbs_patch.rs:37-54, 122-123, 174-191`: `knot_mode` `Bezier`/`Custom` jatuh kembali ke `ClampedUniform`, degree di-clamp diam-diam, dan dedup pole hanya menangani baris (`v`), bukan kolom (`u`).
   - `ttf_text.rs:67, 84, 122, 281-283, 720`: menerima magic OTF CFF lalu gagal tanpa `glyf`, tanpa `kern`/`GPOS`, tanpa non-BMP (`> 0xFFFF`), menolak composite point-matching, dan masih memanggil `ensure_outward_winding()`.
3. **`G-C-03` (Deformers — `SimpleDeform`, `Lattice`, `Curve`, `Hook`, `Shrinkwrap`):**
   - `deformers.rs:189-225, 251-277`: `SimpleDeform` `bend` mengabaikan `opts.limits` sepenuhnya; `stretch` menerapkan axis ke `raw_rel` alih-alih clamping `limits`; `origin: None` memakai `bb.center()` bukan `Vec3::ZERO`.
   - `deformers.rs:109, 415, 602`: `deform_simple_opts`, `deform_curve_ex`, dan `deform_lattice` masih memanggil `ensure_outward_winding()` (berpotensi membalik sheet terbuka) dan meninggalkan `corner_normals` basi.
   - `deformers.rs:512-516`: `deform_curve_ex` (`stretch=false`) mengurangi `path[0]`, menggeser mesh oleh `-path[0]`; `deform_lattice` ketika fallback `resolution=[1,1,1]` memakai AABB mesh, bukan `corners`.
   - `deform_apply.rs:863-864`: `HookFalloff::InverseSquare` sama persis dengan `Sharp` (`f * f`); `topology_apply.rs:738-812`: `Shrinkwrap` `Project` & `NearestVertex` belum memakai `ShrinkwrapBvh`.

### D. Slice D — Sculpt, Dyntopo, Brushes & Multires (`core/shaping/deform/`, `topology_apply.rs`)

1. **`G-D-01` (`direction < 0` menjadi NO-OP & `hardness` terabaikan):**
   - `sculpt.rs:1124` membalik `eff_strength = -strength` untuk `direction < 0`, namun ~15 mode (`Flatten`, `Plane`, `Scrape`, `Blur`, `EnhanceDetails`, `SlideRelax`, `TopologyRake`, `TopologySlide`, `SmoothMask`, `SurfaceSmooth`, `Paint`, `MultiresDisplacement*`, `SceneProject`) melakukan `.clamp(0.0, 1.0)` sehingga menjadi `0.0` (no-op).
   - `params.hardness` hanya dibaca ~12 dari 43 mode (`evaluate_hardness`), sisanya memakai `evaluate(...)`; `SculptFalloff::Custom` adalah alias `Smooth`, dan default masih `WendlandC2`.
2. **`G-D-02` (`Smooth`, `Pose`, `FaceSets`, `Paint`, `Automasking`, `Trim`, `Cloth`):**
   - `Smooth` (`sculpt.rs:2743-2771`) memanggil `taubin_smooth_in_place` ke seluruh mesh alih-alih Laplacian lokal radius kuas.
   - `Pose` (`sculpt.rs:1985-2318`) membatasi rantai IK/FK di dalam `d < radius` (tidak menjalar ke ujung limb/face-set seperti Blender).
   - `FaceSets` (`sculpt.rs:3434-3456`) menimpa `face.colors` dan memberi ID berbeda tiap sisi simetri; `extract_face_sets` (`face_sets.rs:112-134`) membuang sebagian besar layer mesh; `Paint` tidak menyinkronkan `color_layers`.
   - `Automasking` & `sculpt_mask` terlewati di mode non-posisional (`Mask`, `SmoothMask`, `Paint`, `FaceSets`, `Trim`, `Simplify`, `sculpt.rs:1204-1218`); `automask_flags.face_sets` menyatukan semua face `0` antar-pulau; `Trim` (`Join`) hanya `append_mesh`.
3. **`G-D-03` (`Dyntopo`, `SculptSession` & `Multires`):**
   - `dyntopo.rs:145-451, 747-921`: `split_long_edges` dan `collapse_short_edges` tidak memperbarui `sculpt_mask`, `color_layers`, `sharp_faces`, `sharp_edges`, `uv_seams`, `vertex_creases`, dan `named_attributes`, menyebabkan `sculpt_mask.len() != verts.len()` dan mematikan mask setelah operasi dyntopo.
   - `sculpt_session.rs:195-200, 480-498`: `dab_is_localized` mengecualikan 14 mode (memicu full-mesh clone + `rebuild_caches` per dab).
   - `topology_apply.rs:1051-1079`: `Multires` di-clamp pada level `3`, menyimpan offset world-space (bukan tangent-grid Subsurf), dan tidak terhubung ke base position `MultiresDisplacementEraser`/`Smear`.

### E. Slice E — Remesh, UV & Normals

1. **`G-E-01` (Remesh Octree, `Quad`, `Sharp` & Conditioning):**
   - `ModifierKind::Remesh` (`stack.rs:880-891`) tidak punya `octree_depth` solver (`MOD_remesh.cc` dualcon).
   - `RemeshMode::Quad` (`voxel.rs:1000-1002`) bukan Quadriflow (`core/conditioning/src/quad/` belum terhubung ke sini); `RemeshMode::Sharp` via `remesh_with_mode` kehilangan perlindungan ridge dihedral; `dual.rs:97-99` membatasi QEF hash ke `160³` sedangkan voxelizer hingga `512³`.
   - `core/conditioning/src/voxel.rs:16-98` mengabaikan `project`, membatasi resolusi `16..=160`, dan menghapus UV/color; `attribute_transfer.rs:490-706` dapat menyebrangi seam UV pada remesh kasar.
2. **`G-E-02` (UV Projections, Unwrap & Packing):**
   - `follow_active_quads` (`projections.rs:894-945`) bug panjang diagonal (`let _ = anchor;`) dan paksa ortogonal.
   - `smart_uv_project` (`projections.rs:694-712`) memaksa sumbu kardinal dan `shelf_pack` margin penuh; `cube_project()` (`:372-379`) default `pack_islands = true`.
   - `UnwrapOptions::no_flip` (`uv/types.rs:44`) tidak pernah dibaca; `unwrap_lscm` memanggil heuristic policy splitting walau seam eksplisit sudah ada; pin memaksa proyeksi planar alih-alih mempertahankan UV eksisting; LSCM 1-pin hanya memakai regularisasi `1e-9`; packer UDIM membatalkan multi-tile bila ada island ber-pin (`pack.rs:576`).
3. **`G-E-03` (Weighted Normals):**
   - `mesh.rs:820-842`: `WeightedNormal` dengan `keep_sharp = true` memecah seluruh edge halus sebagai sharp bila `smooth_angle_deg == None`.

### F. Slice F — IO (`F1–F31`), GeoNodes (`F32–F40`) & OpenVDB

1. **`G-F-IO-01` (Export `.abc` & `.ply` gagal verifikasi UV/Color di Blender 5.3.1):**
   - `alembic.rs:402-645` gagal menulis `.arbGeomParams` & metadata GeomParam pada `uv/.vals` (`uvs=0 cols=0` di Blender); `dispatch.rs` juga mengabaikan `Unit` scale pada Alembic & STL, dan importer Alembic hanya membalik winding `uv_indices`/`color_layers` pada `si == 0`.
   - `ply.rs:734-763` menulis `texcoord` per-face (ditolak Blender -> `uvs=0`), menimpa color per-vertex, dan membatasi ukuran face `<= 255` (`<= 127` dengan UV).
2. **`G-F-IO-02` (Skema Lanjut USD / FBX / GLB / OBJ / STL di `core/geometry/src/core/io/`):**
   - **USD**: tidak ada exporter `.usdc` biner (`dispatch.rs:53-59`); import/export USD mengabaikan `Materials`/tekstur lengkap, `edge_creases`, `sharp_edges`, `SkelRoot`/skin/blendshapes, dan curves.
   - **FBX**: exporter biner 7.4 hanya static single mesh (tanpa `LimbNode`, `Skin`/`Cluster`, `AnimationStack`, `LayerElementTangent`, `LayerElementSmoothing`, maupun `Texture`); `import_mesh_bytes_with_options` membuang skeleton/animation/morph shapes.
   - **GLB (di `core/geometry/src/core/io/`)**: tanpa `images`/`textures`/`samplers`, `skins`, `animations`, `edge_creases`, `mode != 4` (curves/points); aset tekstur+rig ditangani terpisah di `scene-core`/`conditioning`.
   - **OBJ**: `write_scene_obj_bytes` membuang `mtllib`/`usemtl` & vertex colors (`export/obj.rs:192-277`); single-mesh OBJ/MTL belum mendukung `map_*` textures, smoothing group penuh, `sharp_faces`, atau `l`/`curv`.
3. **`G-F-GN-01` (Keterputusan `lang/` & `Bone Info` / Node yang Hilang):**
   - `lang/mod.rs:15` hanya me-re-export `GeometryNodeGraph`; `lang/pipeline/` tidak memiliki parser maupun evaluator untuk GeoNodes.
   - **`Bone Info` (`F40`) tidak ada** (`0` kecocokan di `core/`). Juga belum ada `Collection Info`, `Volume to Points`, `Noise` FBM/Simplex/4D, maupun `MapRange` non-linear.
4. **`G-F-GN-02` (Kurva Multi-Spline, `StringToCurves`, `CurveToMesh`, `Instances`, `Points`, `Volume`):**
   - `curve_points_of` / `sample_attributed_curve` (`graph.rs:2255-2276`, `curve.rs:497-585`) dan operator `SetCurveHandleType`/`SetCurveHandles`/`SetCurveSplineType`/`FillCurve` (non-Poly) mengabaikan `"spline_offsets"`, sehingga kurva multi-spline/glyph digabung menjadi 1 spline; `Resample`/`Fillet`/`Trim`/`Subdivide` membuang metadata `AttributedCurve`.
   - `eval_curve_to_mesh` (`eval_mesh.rs:391-454`) mengabaikan atribut per-point `"radius"` dan `"tilt"` dari `SetCurveRadius`/`SetCurveTilt`.
   - `StringToCurves` (`function_ops.rs:16-202, 566-651`) memakai stroke garis ASCII hardcoded (bukan outline TTF dari `ttf_text.rs`), mengabaikan `Justify`, dan mengeluarkan 1 curve alih-alih per-glyph `Instances`.
   - `PointSample` (`value.rs:10-14`) tidak memiliki field `radius` / `GeometryAttributes` (`Points` membuang `radius`); `RotateInstances` (`spatial.rs:1001-1024`) mengabaikan sumbu X & Y (`rotation_deg[2]` saja); `DeleteGeometry` hanya menghapus Face dan membuang `named_attributes`/`loose_edges`; `ExtrudeMeshMode` Vertex/Edge membuat face 2-vertex alih-alih `loose_edges`.
   - Volume/SDF (`eval_volume.rs:27-29, 2086-2101`, `geometry_set.rs:277-279`): resolusi diam-diam di-clamp `64³` (`128³` di `to_dense`), `PointsToSdfGrid` bertanda unsigned (`>= 0`), dan `encode_vdb_sparse` (`io_formats.rs:740-759`) bukan format header resmi OpenVDB (`" BDV\0\0\0\0"`).

---

## 5. Kelemahan Test Suite (`blender_golden.rs` & `openvdb.rs`)

1. **`G-TEST-01` (`blender_golden.rs` ter-`#[ignore]` dan berasersi longgar):**
   - Seluruh 33 test memakai `#[ignore]` sehingga CI reguler tidak mengeksekusinya secara otomatis.
   - Asersi belum mengunci posisi vertex/topologi/atribut pada: `simple_deform_*` (AABB only), `bevel_vertical` (tol `0.08`), `decimate_05` (`<= 25` faces diff), `skin_l_elbow` (`< 0.05` vol only), `remesh_*_d3` (`< 1.25` vol vs `8.0`, tidak cek `v=296`), `edgesplit_sphere` (`<= 16` verts), `gn_bezier_pipe` / `screw_360` / `sculpt_inflate_015` / `gn_string_to_curves_fill` / `vertex_bevel` (nilai golden di-print tanpa di-assert), serta IO Blender roundtrip tidak meng-assert `uvs > 0 && cols > 0` pada sisi Python.
   - Belum ada test golden Blender untuk: `Subsurf` dengan crease/`uv_smooth`/`boundary_smooth`/n-gon, NURBS curves/patch, `SimpleDeform Bend` dengan `limits`, `Curve` deform, `Hook`, `Multires`, `BoolSolver::{Exact,Manifold,Float}` + `use_self` + coplanar, dan seluruh brush Sculpt selain `Inflate`/`Smooth(mask=1)`.
2. **`G-TEST-02` (`openvdb_real_fixtures_parse` di `openvdb.rs:1031-1076`):**
   - Test `#[ignore]` menelan `Err(e) => eprintln!(...)` pada `explosion.vdb`, `fire.vdb`, `sphere.vdb`, dan `cube.vdb` sehingga kegagalan parser tetap lulus.

---

## 6. Bagian yang Sudah Terverifikasi Kuat vs Blender 5.3.1

Untuk menjaga regresi tetap nol saat memperbaiki gap di atas, fitur berikut sudah teruji solid terhadap Blender 5.3.1 / unit test:
- **Mesh Ops:** `extrude_faces` top-face outward, `poke_faces_with_mode`, 1-segment `bevel` `Width`/`Depth` pada kubus, `dissolve_verts` cycle fix, `dissolve_limited` urutan cost dihedral, `ensure_outward_winding` per-komponen.
- **Boolean:** Volume & AABB non-coplanar box CSG `imesh_boolean_op`.
- **Subsurf / Curves / Deformers:** `ModifierKind::Subsurf` (`levels=0`, mapping `w²×10`, regular-quad limit surface & level 1–2 kubus, 1-crease dart), `eval_nurbs_3d_opts` non-cyclic, `make_nurbs_patch_ex` UV & row-pole dedup, `SimpleDeform` `Twist`/`Taper`/`Stretch`/`Bend` kubus terpusat, `LatticeObject` `2x2x2` golden, `Shrinkwrap` `TargetProject` & `NearestSurface`.
- **Sculpt:** `Smooth` fractional iterations, `ElasticDeform` Kelvinlet Grab (`blender_golden`), `dyntopo` edge-ratio / link collapse guards, `sculpt_affected_indices` grid lookup.
- **IO Roundtrip terkonfirmasi penuh di Blender 5.3.1:** Export+Import dua arah `.obj`, `.glb` (mesh+UV+color dasar), `.fbx` Binary 7.4 (`verts=8 faces=6 uvs=1 cols=1`), `.usda` (`uvs=1 cols=1`), dan `.stl`, serta Import Blender->Aetheria `.usdc` dan `.abc` (`uvs=24 cols=24`).

---

## 7. Rencana Antrean Perbaikan (Urutan Disarankan)

1. **Batch Fix 1 — Blocker CI & Quick-Win E2E (`G-CI-01`, `G-E-02` `follow_active_quads`/`cube_project`, `G-F-IO-01` `.abc` & `.ply`):**
   - Perbaiki akurasi volume remesh silinder (`enhanced_remesh_tests.rs:68`) sampai semua test `-p geometry` lulus (`cargo test -p geometry`).
   - Perbaiki `alembic.rs` (`.arbGeomParams` colors + `.vals` GeomParam metadata agar Blender membaca `uvs=1 cols=1`) dan `ply.rs` (per-vertex `s`/`t` dengan seam-split agar Blender membaca `uvs=1`).
   - Perbaiki bug diagonal `follow_active_quads` (`projections.rs:894-908`) dan `cube_project()` default `pack_islands = false` serta `smart_uv_project` proyeksi basis sejati.
2. **Batch Fix 2 — Propagasi Atribut Sistemik (`G-A-01`, `G-B-02`, `G-C-01`, `G-D-03`):**
   - Tambahkan dukungan `color_layers` & remap atribut konsisten di `ops/`, `modifiers/`, `ExactTri` (`imesh.rs`), `Subsurf` (perbaiki `Point` quad/ngon average + `Edge`/`FaceCorner` + `uv_smooth`/`quality`), dan `dyntopo` (`sculpt_mask`/layer sync).
3. **Batch Fix 3 — Slice A & B Core Algorithms (`G-A-02..05`, `G-B-01..03`):**
   - Perbaiki `subdivide_edges_ex` `Path`/`StraightCut` + `smooth`, `spin_verts_ex` cap semantics, `apply_wireframe` delegasi ke owner, `connect_concave`, serta klarifikasi/perbaikan `BoolSolver` (`use_self`, `hole_tolerant`, `double_threshold`, BVH ray exact, opsi `Float` single-pass).
4. **Batch Fix 4 — Slice C & D Modes/Flags (`G-C-02..03`, `G-D-01..02`):**
   - Perbaiki `SimpleDeform bend limits` + `origin` + hilangkan `ensure_outward_winding` dari deformers, `Hook InverseSquare`, `NURBS cyclic knots`, serta perbaiki `direction < 0` + `hardness` + localized `Smooth` + `FaceSets`/`Paint`/`Pose`/`Automasking` di `sculpt.rs`.
5. **Batch Fix 5 — Slice E Remesh + Slice F GeoNodes/IO & Pengketatan Test (`G-E-01/03`, `G-F-IO-02`, `G-F-GN-01/02`, `G-TEST-01/02`):**
   - Tambahkan octree `dualcon` (`octree_depth`) & integrasi `Quadriflow`, perbaiki `WeightedNormal(keep_sharp=true)`, selesaikan multi-spline `AttributedCurve`, `CurveToMesh` radius/tilt, TTF-backed `StringToCurves`, `RotateInstances` XYZ, `Points` radius, Volume clamps/signed SDF, `.usdc`/rig-anim IO gap (sesuai batas crate `geometry`), serta perketat seluruh asersi di `blender_golden.rs` & `openvdb.rs`.
