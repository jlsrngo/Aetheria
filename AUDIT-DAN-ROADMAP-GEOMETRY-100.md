# Audit Kuantitatif & Roadmap 100% Paritas Geometri vs Blender (`065ab41f`)

- **Tanggal audit:** 2026-12-12
- **Baseline Blender (GitHub source @ pin):** [`blender/blender` @ `065ab41fcccc5451775000235a745af0d48f4cb2`](https://github.com/blender/blender/tree/065ab41fcccc5451775000235a745af0d48f4cb2) (69 file C++ kunci diunduh & diinspeksi + listing pohon penuh 22.556 blob, 293 file `node_geo_*.cc`, 29 file `brushes/*.cc`)
- **Baseline Aetheria:** HEAD `f50e834` (pasca Batch 1–7: `6a34353`, `feea5ef`, `31c080c`, `5f01fb2`, `0f3b2a2`, `f22b970`, `be7ef2e`, `f50e834`)
- **Dokumen acuan:** [`DOKUMENTASI-GEOMETRI-RUMIT-SETARA-BLENDER.md`](DOKUMENTASI-GEOMETRI-RUMIT-SETARA-BLENDER.md)
- **Batasan verifikasi:** Blender desktop tidak terpasang di mesin ini, sehingga angka diukur dari **inspeksi langsung source C++ Blender vs source Rust Aetheria + pemeriksaan asersi tes** — belum melalui differential fuzzing eksekusi binary `blender --background`.

---

## 1. Skor Riil 3 Dimensi Audit (Terukur & Jujur)

| Dimensi Audit | Klaim Sebelumnya (Salah) | Skor Riil Terukur | Dasar Pengukuran Eksak |
|---|---|---|---|
| **1. Keberadaan & kualitas rumus kernel Rust (`K1–K18`, sub-kernel, `II.1`, `§1C`)** | "100%" | **`81.2%`** | Rata-rata aritmetika `B_score` dari 24 keluarga kernel di §2 di bawah (`sum / 24`). |
| **2. Kesesuaian penuh ke `DOKUMENTASI-GEOMETRI-RUMIT-SETARA-BLENDER.md`** | "100%" | **`~66%` (penuh dgn sensus §1C) / `~85%` (§1–§9 + II.1)** | §1–§9 + II.1 + wiring terpenuhi ~85% secara sub-bagian; namun pada sensus §1C (293 node Blender: 15 UI non-goal, 278 headless), baru **`123` Matched + `16` Partial + `139` Missing = `44.2%` strict (`47.1%` weighted)**. |
| **3. Paritas perilaku nyata vs Blender `065ab41f` & kekuatan bukti/oracle** | "100%" | **`76.7%` kekuatan tes/oracle; `~68%` paritas perilaku riil** | `Mean(T_score)` = `76.7%` (banyak tes masih smoke/geometri umum, bukan oracle rumus Blender). Ditambah kesenjangan algoritma pada 8+ brush sculpt, `TargetProject`, `Boolean` non-IMesh, `ImportVdb` non-OpenVDB, `ImportSpz` v2/v3 pos-only, `XpbdSolver` distance-only, dan `npm run test:fast` belum selesai. |

---

## 2. Diagnosis Detail Per Kernel & Sub-Sistem (24 Area)

Skala **B_score** (kesetaraan rumus/perilaku terhadap source C++ Blender `065ab41f`, mengabaikan perbedaan substrat `BMesh`/`f32` vs `PolyMesh`/`f64`) dan **T_score** (kekuatan oracle/verifikasi di test Aetheria):

| # | Area / Kernel | B_score | T_score | Source Acuan Blender (`065ab41f`) | Implementasi Aetheria | Yang Sudah Cocok | Gap Konkret vs Blender (Terbukti di Kode) |
|---|---|---:|---:|---|---|---|---|
| 1 | **K1 Beautify** | 88% | 85% | `bmesh_beautify.cc`, `polyfill_2d_beautify.cc` | [`edge_ops.rs#L205`](core/geometry/src/core/model/ops/edge_ops.rs#L205) | Heap steepest-descent, angle-cost, memori state anti-loop `EdRotState` | Belum ada metode `AREA` dari `polyfill_2d_beautify.cc`; flag delimiter bevel/sharp/UV/mat sebagian |
| 2 | **K2 + §1 Bevel Edge** | 80% | 80% | `bmesh_bevel.cc` (8.485 baris) | [`bevel/entry.rs`](core/geometry/src/core/model/ops/bevel/entry.rs), [`general.rs`](core/geometry/src/core/model/ops/bevel/general.rs), [`prism.rs`](core/geometry/src/core/model/ops/bevel/prism.rs) | Superellipse arc-length equalized, miter `Sharp`/`Patch`/`Average`, `clamp_overlap`, guard closed-solid di `bevel_edges_ex` | Tidak ada `BEVEL_AMT_PERCENT`/`BEVEL_AMT_ABSOLUTE`, custom `CurveProfile`, `loop_slide`, `harden_normals`, dan per-edge/vertex bevel weight |
| 3 | **K16 Bevel Vertex-Only (`vmesh`)** | 75% | 75% | `bmesh_bevel.cc` (`cubic_subdiv`, `vmesh_method`) | [`vertex_only.rs#L350-L450`](core/geometry/src/core/model/ops/bevel/vertex_only.rs#L350-L450) | BoundVert `slide_dist`, `M_POLY`/`M_NONE`, `find_profile_fullness`, vertex collide clamp, multi-ring quad + fan pusat | `VertexPatch::Grid` adalah blend radial kubik + fan segitiga di pusat, bukan konstruksi grid bicubic sejati `cubic_subdiv` milik Blender untuk 3+ edge general |
| 4 | **K3 + §3 Inset & Extrude** | 82% | 80% | `bmo_inset.cc`, `bmo_extrude.cc` | [`inset.rs`](core/geometry/src/core/model/ops/inset.rs), [`extrude.rs`](core/geometry/src/core/model/ops/extrude.rs) | `individual` vs `region`, `even` miter, `depth`, `extrude_verts`/`edges`/`faces`/`faces_individual` | Belum ada **inset edges** dan mode batas odd/even (`bmo_inset_individual_exec` vs boundary rail lengkap) |
| 5 | **K4 Poke** | 95% | 90% | `bmo_poke.cc` | [`ops.rs#L97-L105`](core/geometry/src/core/model/ops.rs#L97-L105) | `median`, `median_weighted`, `bounds` + `relative_offset` | Hanya selisih minor penanganan atribut custom corner/UV kompleks |
| 6 | **K6 + §8 Solidify** | 82% | 85% | `MOD_solidify_extrude.cc`, `MOD_solidify_nonmanifold.cc` | `core/geometry/src/core/shaping/deform/solidify.rs` | Koreksi `1/|cos|` berbobot sudut, `rim_crease`, Z-prism exact | Tidak ada algoritma `MOD_solidify_nonmanifold.cc` untuk T-junction / shell non-manifold dan mode `clamp_angle`/bevel weight |
| 7 | **K7 + §2 Boolean (Fase D)** | 68% | 85% | `blenlib/intern/mesh_boolean.cc`, `BLI_mesh_boolean.hh` | [`predicates.rs`](core/geometry/src/core/csg/boolean/predicates.rs), [`bvh.rs`](core/geometry/src/core/csg/boolean/bvh.rs), [`clip.rs`](core/geometry/src/core/csg/boolean/clip.rs) | `orient2d`/`orient3d` adaptif gaya Shewchuk + `BigInt` + `BigRat` SoS `+X` parity fallback di `TriBvh::point_inside` + fast-zero shortcuts | Orkestrasi masih BVH f64 + clip + repair; **bukan** IMesh exact arrangement + hole-tolerant self-intersection solver penuh (`use_self`) ala `mesh_boolean.cc` |
| 8 | **K8 Laplacian Smooth** | 88% | 80% | `bmo_smooth_laplacian.cc` | [`cleanup.rs#L375`](core/geometry/src/core/model/ops/cleanup.rs#L375) | Skema implisit cotangent + border/volume preserve | Dense solve dibatasi `>1500` unknowns dengan fallback iteratif eksplisit (Blender memakai sparse/Eigen) |
| 9 | **K9 Triangulate** | 92% | 85% | `bmesh_triangulate.cc` | [`convert.rs#L81-L92`](core/geometry/src/core/model/ops/convert.rs#L81-L92) | `Beauty`, `Fixed`, `FixedAlternate`, `ShortDiagonal`, `LongDiagonal` | Edge flip preference detail pada n-gon sangat cekung |
| 10 | **K10 Limited Dissolve** | 85% | 80% | `bmesh_decimate_dissolve.cc` | [`ops.rs#L718`](core/geometry/src/core/model/ops.rs#L718), `repair/coplanar.rs` | Heap dua fase + batas sudut dihedral + delimiter material/UV | Belum mencakup delimiter crease/seam/sharp penuh & normal flip corner case n-gon |
| 11 | **Sub-kernel: Join Tri / Bridge / Edgering** | 86% | 65% | `bmo_join_triangles.cc`, `bmo_bridge.cc`, `bmo_subdivide_edgering.cc` | [`ops.rs#L1039`](core/geometry/src/core/model/ops.rs#L1039), [`smooth_repair.rs#L244`](core/geometry/src/core/model/ops/smooth_repair.rs#L244), [`edge_ops.rs#L14`](core/geometry/src/core/model/ops/edge_ops.rs#L14) | `JoinDelimit`, error heap, `bridge_edge_loops` (`twist_offset`, `use_merge`, `profile`), multi-cut quad edgering | `bridge` corner blend & profile tension berbeda pada kurva melingkar ekstrem; tes `pipe.rs` untuk `bridge` baru cek `faces > 12` (`T_score` lemah) |
| 12 | **K18 Knife Cut** | 72% | 70% | `editmesh_knife.cc` (4.933 baris) | [`knife.rs#L111`](core/geometry/src/core/model/ops/knife.rs#L111) | Transversal + coplanar seg-tri, klasifikasi edge/vert/face, UV interpolation | Tidak memotong face jika chain berakhir di interior face (< 2 titik boundary); snap toleransi absolut `1e-9` |
| 13 | **K5 Sculpt Falloff/Automask/Stroke** | 85% | 80% | `blenkernel/intern/brush.cc`, `sculpt_automasking.cc` | [`sculpt.rs`](core/geometry/src/core/shaping/deform/sculpt.rs), [`sculpt_session.rs`](core/geometry/src/core/shaping/deform/sculpt_session.rs) | 7 kurva `SculptFalloff`, cavity automask + invert, mask & face-set restriction, stroke interpolation | Automasking belum punya topology flood-fill automask, view/area normal occlusion, dan curve editable bebas |
| 14 | **K11 Sculpt 29 Brushes** | **62%** | 65% | 29 file `brushes/*.cc` + `sculpt_pose.cc`, `sculpt_cloth.cc`, `sculpt_boundary.cc` | [`sculpt.rs#L580-L1585`](core/geometry/src/core/shaping/deform/sculpt.rs#L580-L1585) | ~10 brush dekat secara rumus, ~11 disederhanakan | **~8 brush masih aproksimasi jauh/sintetik** (lihat §4): `ElasticDeform` tidak pakai Kelvinlet (`BKE_kelvinlet_*`), `ClothFold` hanya gelombang sinusoid (bukan solver massa-pegas/collision `sculpt_cloth.cc`), `Pose` 3-tier rasio tetap `0.5/0.3/0.2` (bukan IKChain flood-fill `sculpt_pose.cc`), `Boundary` hanya smooth tangensial, `DrawVectorDisplacement`/`EnhanceDetails`/`Multires*`/`SceneProject` sintetik |
| 15 | **§4 Dyntopo Lokal + §9 `SculptSession`** | 78% | 65% | `pbvh_bmesh.cc`, `sculpt_dyntopo.cc` | `dyntopo.rs`, [`sculpt_session.rs`](core/geometry/src/core/shaping/deform/sculpt_session.rs), [`lookdev.rs`](core/scene-core/src/unified_scene/lookdev.rs) | Dyntopo tri-split murni (1/2/4-tri + centroid fan) + short-edge collapse; `SculptSession` spatial hash + 1-ring normal update (`1.012 ms` microbench di `525k` verts) | Dyntopo memindai edge intersection bola kuas per langkah (bukan EdgeQueue PBVH per-node asli `pbvh_bmesh.cc`); di `UnifiedScene::apply_viewport_brush_ex`, `session.mesh().clone()` masih menyalin `PolyMesh` penuh setiap dab ke `FormaSession` & belum dibenchmark ulang; tes E2E dyntopo hanya cek `verts >= prev` |
| 16 | **K12 Laplacian Deform** | 85% | 85% | `MOD_laplaciandeform.cc` | [`deform_apply.rs#L215-L306`](core/geometry/src/modifiers/deform_apply.rs#L215-L306) | Cotangent L + differential coords + rotasi implisit `unit_verts` + anchor least squares | Solver dense dibatasi keras **`nv <= 1200`** (return `Err` untuk mesh produksi >1200 vertex — Blender memakai sparse solver/Eigen tanpa batas 1200) |
| 17 | **K13 Corrective Smooth** | 90% | 90% | `MOD_correctivesmooth.cc` | [`deform_apply.rs#L487`](core/geometry/src/modifiers/deform_apply.rs#L487) | Mode `Simple`/`LengthWeighted`, tangent-frame delta cache per corner loop, `only_smooth`, rest source | Kurang `pin_mask` / vertex group smoothing filter & skala faktor berbeda di batas manifold |
| 18 | **K14 Shrinkwrap (`TargetProject`)** | 76% | 75% | `blenkernel/intern/shrinkwrap.cc`, `MOD_shrinkwrap.cc` | [`topology_apply.rs#L474-L499`](core/geometry/src/modifiers/topology_apply.rs#L474-L499) | `NearestSurface`, `NearestVertex`, `Project`, 5 snap modes (`snap_with_side`) | `TargetProject` melakukan raycast sepanjang `near_hit.smooth_normal`, **bukan** solver nonlinier `BLI_newton3d_solve(target_project_tri_deviation, ...)` (`shrinkwrap.cc:800`) yang menyusuri permukaan normal terinterpolasi antar segitiga |
| 19 | **K15 Array** | 88% | 85% | `MOD_array.cc` | `mirror_array.rs`, `modifiers/` | Fit-count, `fit_curve` arc-length, `relative_offset`, `radial` | Kurang object-offset transform penuh, merge vertex toleransi, UVs offset, start/end cap flags |
| 20 | **K17 Placement** | 85% | 75% | `transform_mode_vert_slide.cc`, `bmo_subdivide.cc` | [`placement.rs`](core/geometry/src/core/model/ops/placement.rs) | `slide_vert_along_edge`, `proportional_weights` Dijkstra (`Smooth`/`Sphere`), `subdivide_fractal` quad-preserving | Kurang semua tipe falloff proportional Blender (`Root`/`Sharp`/`Linear`/`Constant`/`Random`) dan loop-cut multi-edge sliding |
| 21 | **§5 Hair + §6 Face + §7 Curves** | 80% | 75% | `node_geo_interpolate_curves.cc`, `sculpt_face_set.cc`, `curve_bezier.cc`, `curve_nurbs.cc` | `nodes/hair.rs`, `nodes/curve.rs`, `sculpt.rs`, [`hullyeah_bridge.rs`](core/scene-core/src/bridges/hullyeah_bridge.rs) | Handles `Auto/Vector/Aligned/Free` + cyclic, Cox-de Boor uniform NURBS, `profile_curve`/`taper_curve`, `EndpointSelection`, hair scatter/curl/grooming, face-sets + landmark retopo E2E | §5: `braid` belum ada, `deform_curves_on_surface` deform-mesh skinning tidak ada, hair terpotong pada spline linear/Bezier tanpa NURBS curl; §7: `Curve` di node graph masih kekurangan clamping/order/weight UI-fields seperti `nurbs_order`/`nurbs_weight` |
| 22 | **II.1 Grease Pencil (`K-GP8`, `K-GP18`)** | 88% | 85% | `grease_pencil/interpolate.cc`, `MOD_grease_pencil_simplify.cc` | [`grease_pencil/interpolate.rs`](core/geometry/src/grease_pencil/interpolate.rs), [`grease_pencil/mod.rs`](core/geometry/src/grease_pencil/mod.rs) | `compute_auto_flip`, 11 famili easing × 3 arah, `sample_stroke_padded`, 4 mode simplify (`Fixed`/`Adaptive`/`Sample`/`Merge`) + `GpLayer::strokes_at_interpolated` | Hanya mencakup **2 dari 25 kernel GP** (sisanya: GPU render, pencahayaan 3D, Rig2D multi-bone, 25 modifier, 9 FX masuk kampanye Section 2 terpisah) |
| 23 | **§1C Batch 4 & 6 (VDB/SPZ/XPBD/Bundle/Grid)** | **52%** | **45%** | `node_geo_import_vdb.cc`, `io/spz/intern/*`, `node_geo_xpbd_solver.cc`, `node_geo_grid_advect.cc` | [`io_formats.rs`](core/geometry/src/nodes/io_formats.rs), [`eval_volume.rs`](core/geometry/src/nodes/eval_volume.rs), [`eval_sim.rs`](core/geometry/src/nodes/eval_sim.rs), `eval_bundle.rs` | `SparseVolumeGrid` `8×8×8`, `Bundle`/`List`/`Closure`, `SimulationZone`, `BakeGeometry`, `Import{Obj,Stl,Csv,Text,Ply}` | **Gap berat:** (1) `ImportVdb` membaca format biner **buatan sendiri** (`" VDB\0\0\0\0"`), gagal total pada `.vdb` asli OpenVDB; (2) `ImportSpz` hanya baca v2/v3 gzip + posisi i24 — membuang alphas/colors/scales/rotations/SH & v4 Zstd (`spz_header.cc`); (3) decompressor DEFLATE fixed/dynamic Huffman **tidak pernah dites** (hanya stored `0x01`); (4) `XpbdSolver` hanya distance constraint + `floor_z` (Blender punya 11 constraint incl. rod bend/twist, edge/face collision & friction); (5) semua operator `Grid*` langsung men-dekompresi ke dense `VolumeGrid` (max 128³); (6) `GridAdvect` Euler semi-Lagrangian dasar (bukan BFECC/MacCormack `node_geo_grid_advect.cc`) |
| 24 | **Wiring `Forma-Pipe` / `GBNF` / `UnifiedScene` / Studio** | 88% | 55% | `node_declare` + modifier RNA + interactive bridge | [`lang/mod.rs`](core/geometry/src/lang/mod.rs), [`pipe.rs`](core/geometry/src/lang/pipeline/pipe.rs), [`forma_pipe.gbnf`](grammar/forma_pipe.gbnf), [`lookdev.rs`](core/scene-core/src/unified_scene/lookdev.rs), [`edit.rs`](core/studio-host/src/studio/unified_scene_bridge/edit.rs) | Semua ops Batch 1–7 terkabel sampai HTTP Studio API & `Forma-Pipe` | Beberapa tes bridge/pipe berasersi lemah (mis. HTTP 200 saja di `retopoLandmarks` [`tests.rs`](core/studio-host/src/studio/unified_scene_bridge/tests.rs#L555-L577), `faces > 12` di `bridge`, belum memverifikasi perubahan topologi/output nilai); `SPEC_PIPE` `bevel` memakai default `super_r=0.5` saat `profile` tidak diisi sedangkan `BevelOptions::default()` memakai `2.0` |

**Ringkasan angka 24 area:**
- `Mean(B_score)` = `(88+80+75+82+95+82+68+88+92+85+86+72+85+62+78+85+90+76+88+85+80+88+52+88) / 24` = **`81.2%`**
- `Mean(T_score)` = `(85+80+75+80+90+85+85+80+85+80+65+70+80+65+65+85+90+75+85+75+75+85+45+55) / 24` = **`76.7%`**

---

## 3. Sensus Eksak 293 File Geometry Nodes Blender vs Aetheria (`§1C`)

Sumber Blender: `source/blender/nodes/geometry/nodes/node_geo_*.cc` = **293 file** (`065ab41f`).  
Implementasi Aetheria: **`125` varian `GeoNodeKind`** (`graph.rs`) + **`75` varian `FieldExpr`** (`field.rs`).

| Bucket | Jumlah Node Blender | % dari 278 Node Headless | Keterangan Konkret |
|---|---:|---:|---|
| **`UI_NON_GOAL`** | **15** | *(dikeluarkan)* | `gizmo_{dial,linear,transform}`, `tool_{3d_cursor,active_element,face_set,selection,set_face_set,set_selection}`, `viewer`, `viewport_transform`, `warning`, `is_viewport`, `mouse_position`, `input_active_camera` |
| **`MATCHED`** | **123** | **44.2%** | Padanan langsung dengan perilaku fungsional inti (primitives, curves, `Bundle`/`List`/`Closure`, `Grid*`, `SimulationZone`, `BakeGeometry`, `Import{Obj,Stl,Csv,Text,Ply}`, attributes, topology fields `CornersOf*`) |
| **`PARTIAL`** | **16** | **5.8%** | Subset perilaku / beda format / dense-coerced: `grid_advect`, `import_vdb`, `import_spz`, `xpbd_solver`, `mesh_to_sdf_grid`, `sdf_grid_boolean`, `sample_nearest`, `sample_nearest_surface`, `interpolate_curves`, `grease_pencil_{color,opacity,stroke_softness}`, `mesh_to_points`, `input_mesh_face_neighbors`, `input_tangent`, `set_curve_radius` |
| **`MISSING`** | **139** | **50.0%** | Belum ada varian `GeoNodeKind`/`FieldExpr` sama sekali (meski sebagian fungsi intinya ada di `core/ops` atau `modifiers`, belum jadi node di graf!) |
| **TOTAL** | **293** | **100% (dari 278 HL)** | Weighted coverage (`(123 + 0.5×16) / 278`) = **`47.1%`** |

### Keluarga Terbesar dari 139 Node yang Hilang (`MISSING`):
- **`input_*` (~21 node):** `input_collection`, `input_font`, `input_image`, `input_instance_{bounds,reference,rotation,scale,transform}`, `input_material`, `input_mesh_edge_{neighbors,vertices}`, `input_mesh_face_neighbors`*, `input_object`, `input_scene_time`, `input_shortest_edge_paths`, `input_sound`, `input_voxel_index`, `bone_info`, `camera_info`, `object_info`, `collection_info`, `collection_children`, `self_object`.
- **`set_*` / atribut & transform (~17 node):** `set_curve_{normal,tilt}`, `set_geometry_{bundle,name}`, `set_grid_{background,transform}`, `set_instance_transform`, `set_material_index`, `set_mesh_normal`, `set_nurbs_{order,weight}`, `set_point_radius`, `set_points_type`, `set_spline_{cyclic,resolution}`, `nurbs_order`, `nurbs_weight`, `store_bundle_item`, `store_named_grid`.
- **Node Mesh/Geometry penting yang ada di `ops/` tapi BELUM dibungkus jadi GeoNode (~20 node):** `mesh_bevel`, `dual_mesh`, `convex_hull`, `triangulate`, `merge_by_distance`, `flip_faces`, `edge_split`, `scale_elements`, `duplicate_elements`, `separate_components`, `separate_geometry`, `bounding_box`, `uv_unwrap`, `uv_pack_islands`, `uv_tangent`, `raycast`, `proximity`, `sample_uv_surface`, `split_to_instances`, `edges_to_face_groups`, `edge_paths_to_{curves,selection}`.
- **Looping, Evaluasi Lanjut, List & SDF Lanjut (~25 node):** `repeat` (Repeat Zone), `foreach_geometry_element` (For-Each Element Zone), `accumulate_field`, `attribute_capture`, `attribute_domain_size`, `attribute_statistic`, `closure_to_list`, `field_to_list`, `filter_list`, `list_length`, `sort_list`, `sort_elements`, `index_switch`, `menu_switch`, `index_of_nearest`, `sdf_grid_{fillet,laplacian,mean,mean_curvature,median,offset}`, `field_to_grid`, `grid_to_points`, `volume_cube`, `rasterize_points`.
- **String, Image, Sound, Grease Pencil & Misc (~35 node):** `string_{join,to_curves}`, `image`, `image_{info,texture}`, `sample_sound_frequencies`, `sound_info`, `grease_pencil_{draw_time,fill_id,material_info,stroke_visibility}`, `merge_layers`, `delaunay_triangulation`, `deform_curves_on_surface`, `construct_curves`, `cluster_by_{connected,distance}`.

---

## 4. Audit Spesifik 29 Brush Sculpt Blender (`brushes/*.cc`) vs `SculptMode`

Dari 29 file brush di `source/blender/editors/sculpt_paint/mesh/brushes/` (+ `sculpt_pose.cc`, `sculpt_boundary.cc`, `sculpt_cloth.cc`):

1. **Cocok Dekat Secara Rumus (10 brush):**
   - `draw` (normal displacement × falloff), `draw_sharp` (kuadratik tajam), `inflate`, `grab`, `rotate`, `smooth`, `smooth_mask` (blur corner mask alpha), `surface_smooth` (tangensial + normal-facing dot masking), `topology_slide` (slide sepanjang edge terdekat ke arah stroke), `topology_rake` (perataan tepi sepanjang stroke).
2. **Disederhanakan / Varian Parsial (11 brush):**
   - `clay`, `clay_strips`, `layer`, `fill`, `multiplane_scrape` (`plane.cc`/`multiplane_scrape.cc`), `crease`, `pinch`, `flatten`, `snake_hook`, `thumb`, `clay_thumb` (memakai proyeksi plane rata-rata lokal / radius sederhana; belum punya persistent base `calc_persistent`, sudut-sampel multi-plane lengkap Blender, atau topology rake sub-pass).
3. **Berbeda Kelas Algoritma / Pendekatan Sintetik (8 brush — gap utama K11):**
   - `pose` (`sculpt_pose.cc`): Blender memakai **`IKChain` + `IKChainSegment`** via flood-fill face/topology dengan mode IK / Roll / Scale / Translate. Aetheria memakai 3-tier geodesic tetap dengan rasio rotasi hardcode `(0.5, 0.3, 0.2)`.
   - `elastic_deform` (`elastic_deform.cc`): Blender memakai **Kelvinlet** (`BKE_kelvinlet_grab/twist/scale/triscale` — solusi analitik Navier-Cauchy elastis). Aetheria memakai Jacobi Laplacian relaxation sekitar radius dalam.
   - `cloth_fold` (`sculpt_cloth.cc`): Blender menjalankan **mass-spring / XPBD cloth simulation lokal** dengan bending, constraint panjang, dan plane collision. Aetheria hanya mengaplikasikan **gelombang sinusoid `sin(freq * dot)`**.
   - `boundary` (`sculpt_boundary.cc`): Blender membangun BFS ring dari boundary edge + deformasi Bend/Expand/Twist/Grab. Aetheria hanya melakukan smoothing tangensial pada vertex boundary.
   - `draw_face_sets` (`draw_face_sets.cc`): Aetheria menandai face-set ID terhubung, namun belum ada flood-fill boundary smooth/grow/relax interaktif.
   - `draw_vector_displacement`, `enhance_details`, `multires_displacement_eraser`, `multires_displacement_smear`, `scene_project`, `relax` (`SlideRelax`): Blender mengambil vektor VD / layer multires subdivision / raycast ke objek lain di scene; Aetheria melakukan operasi Laplacian lokal atau ray tunggal sintetis tanpa layer multires/VDM map.

---

## 5. Roadmap Kerja Konkret Menuju 100% Sesuai Data

Untuk mencapai **100% paritas sejati** (bukan klaim dokumen), sisa pekerjaan dipecah menjadi **4 Fase Berurutan** dengan definisi selesai (Definition of Done) & oracle tes yang keras:

### Fase 1 — Jujurkan Basis & Tutup Bug/Shortcut Batch 5–7 (Prioritas Kritis, 1–2 Batch)
1. **Format `.vdb` & `.spz` Nyata ([`io_formats.rs`](core/geometry/src/nodes/io_formats.rs)):**
   - Implementasi reader **OpenVDB asli** (header VDB, GridDescriptor, transform 4×4, Tree leaf/internal node bitmask & Blosc/Zlib/raw data, minimal membaca `tests/files/render/openvdb/cube.vdb` dari repo Blender atau fixture `.vdb` OpenVDB standar) — **atau** pisahkan `ImportCustomSparseVolume` dari `ImportVdb` agar tidak menipu kompatibilitas format.
   - Lengkapi parser `.spz` sesuai [`spz_header.cc`](C:/Users/AMD/.gemini/antigravity/brain/3e770663-f5c5-4467-b942-c32c25595fbf/scratch/blender_src/source__blender__io__spz__intern__spz_header.cc) & `spz_read_ngsp.cc`: baca **alphas, colors, scales, rotations, SH deg 0–3**, tambahkan dekompresi/test **v2/v3 fixed & dynamic Huffman DEFLATE** (tes wajib pakai payload terkompresi Huffman nyata, bukan `0x01` stored block!) + dukungan dasar `.spz` v4 atau tolakan eksplisit yang terdokumentasi.
2. **Perkuat Asersi Tes & Benchmark Ulang `SculptSession`:**
   - Perkuat [`geonodes_parity.rs`](core/geometry/src/nodes/tests/geonodes_parity.rs), [`lang/mod.rs`](core/geometry/src/lang/mod.rs) (`bridge` cek vertex count + edge manifoldness + watertight/bridge quads exact), [`geometry_parity_e2e.rs`](core/scene-core/tests/geometry_parity_e2e.rs) (dyntopo cek pengurangan edge panjang > `max_edge_length` & vertex baru di dalam bola kuas), dan [`tests.rs`](core/studio-host/src/studio/unified_scene_bridge/tests.rs) (cek vertex/quad berubah pasca-`retopoLandmarks`).
   - Hilangkan clone penuh `session.mesh().clone()` pada jalur cepat render preview atau ukur ulang latency riil `UnifiedScene::apply_viewport_brush_ex` (`ms/dab` pada 50k–500k tris) ke `benchmarks/sculpt-locality/results.md`.
   - Jalankan **`npm run test:fast`** penuh saat tree bebas dari perubahan agent lain (`core/render-gpu/*`).

### Fase 2 — Naikkan Fidelitas Rumus Kernel Inti K1–K18 (`81.2% → 96–100%`)
1. **Bevel `K2 + K16` ([`bevel/`](core/geometry/src/core/model/ops/bevel/)):**
   - Tambah `BEVEL_AMT_PERCENT`, `BEVEL_AMT_ABSOLUTE`, `loop_slide`, `harden_normals`, dan `CurveProfile` custom.
   - Upgrade `VertexPatch::Grid` pada [`vertex_only.rs`](core/geometry/src/core/model/ops/bevel/vertex_only.rs) memakai konstruksi grid bicubic kuad terstruktur (`cubic_subdiv` ala `bmesh_bevel.cc`) tanpa kipas segitiga di pusat untuk sudut n-genap.
2. **Shrinkwrap `K14` `TargetProject` ([`topology_apply.rs`](core/geometry/src/modifiers/topology_apply.rs)):**
   - Implementasi solver Newton 3D kecil (`BLI_newton3d_solve` 4–8 iterasi di atas barisentrik segitiga & normal terinterpolasi vertex) untuk `TargetProject`, dengan tes oracle yang membuktikan titik hasil mendarat pada normal smooth tepat di atas permukaan target (bukan planar triangle hit).
3. **Laplacian Deform `K12` & Smooth `K8` ([`deform_apply.rs`](core/geometry/src/modifiers/deform_apply.rs)):**
   - Ganti solver dense Gauss `O(V³)` (cap `1200`) dengan **Sparse Cholesky / Preconditioned Conjugate Gradient (PCG)** pure-Rust pada matriks CSR/CSC agar mesh wajah/karakter `10k–100k` vertex bisa diselesaikan tanpa error `[CHECK] dense solve cap is 1200`.
4. **Sculpt `K11` Brush Algoritma Sejati ([`sculpt.rs`](core/geometry/src/core/shaping/deform/sculpt.rs) & [`sculpt_session.rs`](core/geometry/src/core/shaping/deform/sculpt_session.rs)):**
   - **`ElasticDeform`:** Implementasikan regularized Navier-Cauchy **Kelvinlets** (`grab`, `scale`, `twist`, `biscale` — `elastic_deform.cc`) dengan parameter Poisson ratio $\nu \approx 0.4$.
   - **`Pose`:** Implementasikan `IKChain` flood-fill berbasis segmen & topology origins (`sculpt_pose.cc`) mendukung jumlah segmen dinamis + mode `Rotate`, `ScaleTwist`, `SquashStretch`.
   - **`ClothFold`:** Ganti gelombang sinusoid dengan solver **XPBD lokal berbobot massa + bending + plane collision** (`sculpt_cloth.cc`).
   - **`Boundary`:** Implementasikan BFS boundary propagation loop (`sculpt_boundary.cc`) dengan mode `Bend`/`Expand`/`Smooth`.
   - **`XpbdSolver` GeoNode (`eval_sim.rs`):** Tambah bending angle/dihedral constraint, vertex pin atribut, collision SDF/mesh face-edge, dan friction agar setara `node_geo_xpbd_solver.cc`.
5. **K1, K3, K18, & `GridAdvect`:**
   - Tambah `BeautifyMethod::Area` (`polyfill_2d_beautify.cc`) pada K1 [`edge_ops.rs`](core/geometry/src/core/model/ops/edge_ops.rs).
   - Tambah `inset_edges` di K3 [`inset.rs`](core/geometry/src/core/model/ops/inset.rs).
   - Tambah interior-endpoint partial-face splitting (vertex insert + triangulasi lokal ke edge keluar terdekat) pada K18 [`knife.rs`](core/geometry/src/core/model/ops/knife.rs).
   - Tambah skema adveksi BFECC / MacCormack + limiter (`node_geo_grid_advect.cc`) pada [`eval_volume.rs`](core/geometry/src/nodes/eval_volume.rs), plus operasi native sparse bricked tanpa paksaan `to_dense()`.

### Fase 3 — Tutup Gap Katalog 278 Node GeoNodes (`47.1% → 95–100%`)
1. **Tahap 3A — Bungkus Operasi `core/` yang Sudah Ada ke `GeoNodeKind` (~25 node cepat, dampak besar):**
   - `MeshBevel`, `Triangulate`, `MergeByDistance`, `FlipFaces`, `DualMesh`, `ConvexHull`, `BoundingBox`, `SeparateGeometry`, `SeparateComponents`, `DuplicateElements`, `ScaleElements`, `EdgeSplit`, `UvUnwrap`, `UvPackIslands`, `Raycast`, `GeometryProximity`, `SampleNearestSurface` (full cross-geometry distance+hit+attr), `SampleUvSurface`, `SplitToInstances`.
2. **Tahap 3B — Kontrol Alur, List, Field & Kurva (~35 node):**
   - `RepeatZone` (mirip `SimulationZone`), `ForEachGeometryElement`, `AccumulateField`, `CaptureAttribute`, `AttributeStatistic`, `DomainSize`, `FilterList`, `ListLength`, `SortElements`, `SortList`, `IndexSwitch`, `IndexOfNearest`, `CurveToGreasePencil`/`SetNurbsOrder`/`SetNurbsWeight`/`NurbsOrder`/`NurbsWeight`, `SetSplineCyclic`, `SetSplineResolution`, `SetCurveTilt`, `SetPointRadius`, `EdgesToFaceGroups`, `EdgePathsToCurves`.
3. **Tahap 3C — Sparse Grid & SDF Penuh + Utility Inputs (~40–60 node):**
   - `SdfGrid{Fillet,Laplacian,Mean,MeanCurvature,Median,Offset}`, `FieldToGrid`, `GridToPoints`, `SetGridTransform`/`SetGridBackground`, `InputSceneTime`, `InputShortestEdgePaths`, `InputMeshFaceNeighbors`, `InputMeshEdgeVertices`, `InputMeshEdgeNeighbors`, `StringJoin`, `StringToCurves`, `ImageInfo`/`ImageTexture`, `DeformCurvesOnSurface`.
   - *(Sisanya node interaktif `gizmo_*`/`tool_*`/`viewer` tetap non-goal per §1C).*

### Fase 4 — Oracle Differential Testing Terhadap Blender `065ab41f` (`76.7% → 95–100%`)
1. Pasang Blender build headless (`blender --background --python`) di pipeline benchmark/verifikasi (atau generate golden JSON/OBJ/GLB fixture terkompresi langsung dari `blender 065ab41f` pada mesh/kurva/grid kanonik).
2. Untuk setiap K1–K18, 29 brush kunci, dan node GeoNodes baru, bandingkan output Aetheria terhadap **golden oracle Blender `065ab41f`**:
   - Posisi vertex (`max |Δp| < tol`), jumlah topo (`V/E/F`), edge flip sequence (`K1`), titik profil bevel (`K2`/`K16`), ketebalan solidify (`K6`), parity boolean pada konfigurasi degenerate (`K7`), kurva easing & flip GP (`K-GP8`), dan jarak perpindahan Kelvinlet/IKChain (`K11`).

---

## 6. Kesimpulan Status Saat Ini

- **Bagian yang sudah sangat kuat (~85–95%):** Struktur dasar kernel geometri, Bevel prism & edge, Poke, Triangulate, Beautify, Smooth/CorrectiveSmooth, Curve Bezier handles & NURBS, Solidify even-thickness, Grease Pencil inbetweening/simplify, serta wiring lintas-layer ke `Forma-Pipe`, `UnifiedScene`, dan `studio-host`.
- **Bagian yang masih menahan paritas di ~66–81%:** 8 brush sculpt yang masih sintetik (`Pose`/`ElasticDeform`/`ClothFold`/`Boundary`), `LaplacianDeform` cap `nv <= 1200`, `Shrinkwrap::TargetProject` non-Newton, Boolean non-IMesh-arrangement, codec `.vdb`/`.spz` & `XpbdSolver` yang jauh disederhanakan, 139 dari 278 GeoNodes headless Blender yang belum ada di `GeoNodeKind`/`FieldExpr`, dan belum adanya differential oracle test terhadap binary Blender `065ab41f`.
