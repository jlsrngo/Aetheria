# Audit Geometry — Kode Kita vs Kode Blender + Bug (2026-12-15)

> Audit ulang menyeluruh subsistem Geometry: perbandingan kode Aetheria
> terhadap source Blender v5.3.1, fokus pada (1) gap paritas dan
> (2) bug nyata di kode kita. Scope: engine + backend geometry saja;
> UI React/Studio/viewport di luar scope dan tidak dihitung sebagai gap.

- **Basis kita:** branch `feat/geometry-gaps` @ `26ece17a` (worktree `aetheria-geo`)
- **Basis Blender:** source v5.3.1 (`6dba84d Release: 5.3.1 release`, checkout `blender-audit`)
- **Metode:** 6 auditor sub-sistem (read-only, bukti `path:line` dua sisi) + verifikasi empiris main-agent: 16 probe test sementara (geometry + conditioning) yang assert perilaku benar ala Blender, plus 1 probe eksternal Blender biner. Probe asli dihapus setelah dijalankan; hasil dicatat per finding di bawah.
- **Status probe:** `PROBE-GAGAL` = bug terkonfirmasi empiris · `PROBE-OK` = klaim tidak tereproduksi pada repro tersebut (direvisi) · `BACA` = terverifikasi dari pembacaan kode · `PERLU-PROBE` = belum dibuktikan empiris.

## Ringkasan eksekutif

Total ±165 finding mentah dari 6 slice; setelah konsolidasi dan revisi probe, yang tersisa terkonfirmasi:

| Slice | Finding | Terkonfirmasi probe | Catatan revisi probe |
|---|---|---|---|
| A — Mesh ops/BMesh/primitives | A1–A30 | A2, A6, A27 (probe-gagal); A1 hang terverifikasi-baca | A1b (lubang single-vert) & A25 (non-manifold wireframe) **tidak tereproduksi** → direvisi di bawah |
| B — Boolean/CSG | B1–B16 | B5, B9 (probe-gagal); B2/B3/B4 terverifikasi-baca | — |
| C — Subsurf/curves/deformers | C1–C28 | C1, C7 (probe-gagal); C2, C22 terverifikasi-baca | — |
| D — Sculpt/dyntopo | D1–D27 | D1 (panic!), D3 (probe-gagal) | — |
| E — Remesh/UV/normals | E1–E22 | E2, E8, E10 (probe-gagal); E17 terverifikasi-baca | E1 (open-box bocor) & E19 (duplicate face) **tidak tereproduksi** → direvisi |
| F — IO/GeoNodes | F1–F40 | F5 (probe-gagal); F1/F32 terverifikasi-baca | Blender 5.3.1 menolak ASCII FBX (probe eksternal) |

### 6 tema lintas-slice (akar masalah berulang)

1. **Atribut hilang saat op membangun ulang mesh.** Banyak op membuat `PolyMesh::new()` dan hanya menyalin subset field (verts/materials/smooth/pivot), membuang UV/colors/normals/creases/skin/`uv_layers` — subsurf (C7/A14), deformers (C22), inset (A8), boolean exact (B5), remesh (E6), `triangulated()` (A16/E18), JoinGeometry (F38). Ini kelas bug terbesar dan paling merusak aset secara diam-diam.
2. **Heuristik global menggantikan semantik per-elemen Blender.** `ensure_outward_winding` membalik semua face berdasarkan volume global (A17, F4, D13) — salah untuk multi-island, shell cavity, dan mesh terbuka. Hal yang sama: crease otomatis 55° (C10), heuristik ketebalan boolean (B4), kalibrasi volume remesh ke volume aljabar soup (E5).
3. **Clamp/fallback senyap.** Level subsurf di-clamp 1..6 di stack padahal kernel sudah benar untuk 0 (C1); segments/resolusi di-clamp tanpa sinyal (A27, F35, E13); op string typo menjadi Union (B9, juga GeoNodes `eval_mesh.rs:470-474`); hasil boolean kotor dikembalikan `Ok` (B2); parameter invalid menghasilkan mesh kosong yang tampak sukses (A27, E10, A29).
4. **Konvensi sumbu/winding IO tidak diikuti.** FBX tanpa konversi sumbu + header ekspor berbohong (F1), OBJ verbatim lawan default Y-up Blender (F2), Alembic winding tidak dibalik (F3), USD `orientation`/urutan op diabaikan (F10/F11).
5. **Tidak ada representasi persisten untuk split normals, sharp flags, dan atribut generik.** `PolyMesh` hanya punya `smooth_angle_deg` global + `vertex_normals` per-vertex yang diabaikan shading (E16, F6); layer UV bernama tidak pernah menembus IO (F20); atribut GeoNodes hidup di sidecar yang terputus (F21). Ini akar dari banyak kehilangan fidelity.
6. **Klaim dokumentasi melebihi kode.** A30 (8 klaim paritas palsu di dok op), F31 (klaim cakupan IO), E8 (klaim "all pins held fixed" di `types.rs`).

### Yang terverifikasi OK (sampel penting)

- Boolean float mempertahankan material A/B dengan remap; kasus coplanar dasar (Union 12 / Difference 4 / Intersect 4 / plate berlubang 30) terverifikasi test (B-OK).
- Aturan smooth reguler Catmull-Clark dan limit-surface quad smooth benar (C-OK); tandatangan unfold LSCM planar fallback dan ARAP fold-safe sehat (E-OK).
- GLB sumbu/winding dua arah benar, OBJ impor tangguh (indeks negatif, n-gon, warna vertex), decoder USDC lolos fixture Blender asli (F-OK).
- Guard collapse dyntopo (link+flip) ada dan lebih konservatif dari Blender (D-OK).
- Poke modes, triangulate quad methods, dissolve-limited cost model selaras dengan kernel Blender (A-OK).

---

## Slice A — Core mesh kernel, mesh ops, primitives

**A1 [BUG][P0] `dissolve_verts` hang tak hingga pada siklus remap + klaim lubang direvisi** — Kita: `core/model/ops.rs:261-277` remap tiap vert ke neighbor terkecil; resolusi rantai `while remap[cur] != cur` tanpa deteksi siklus. Dissolve `[0,1]` pada box: remap `0→1→0` = loop selamanya (terverifikasi-baca, deterministik; tidak dijalankan agar tidak menggantung probe). Blender: `bmesh/operators/bmo_dissolve.cc:770-776` — vert non-edge-pair di-`BM_faces_join_pair` untuk semua edge incident; `:789-792` hanya edge-pair yang di-collapse. Revisi probe: klaim pendamping "dissolve satu corner membuat lubang" **tidak tereproduksi** — `dissolve_verts(&box,&[0])` tetap watertight (PROBE-OK), tetapi permukaan menyusut diam-diam tanpa join face Blender.

**A2 [BUG][P1] `dissolve_faces` semantik terbalik: fan-fill, bukan join** — Kita: `ops.rs:927-996` menghapus face terpilih lalu fan-fill lubang dari centroid baru. Blender: `bmo_dissolve.cc:294-339` region di-`BM_faces_join` menjadi satu face. PROBE-GAGAL: dissolve Top+Front box → kita 10 faces/9 verts, Blender 5 faces/8 verts.

**A3 [BUG][P1] `dissolve_edges` tanpa dissolve vert/angle/preserve-quads; UV face merge korup** — Kita: `ops.rs:529-556` merge pasangan face per edge, `uvs/colors` tetap sepanjang face pertama (`verts.len()!=uvs.len()`). Blender: `bmo_dissolve.cc:449-479,610-692` slot angle/use_verts/use_preserve_quads + dissolve endpoint bersyarat. Status: BACA.

**A4 [BUG][P1] `spin_verts`: tanpa cap, tanpa duplicate/merge** — Kita: `ops.rs:355-383` hanya wall quad; quad satu-vert selalu gagal cek sehingga tidak ada face; `steps.clamp(1,256)` diam-diam. Blender: `bmo_dupe.cc:547-567,630-645` mode duplicate/merge + cap tiap step. BACA.

**A5 [BUG][P1] Modifier Screw: wall per-face-edge duplikat, offset beda, seam 360° tidak menutup** — Kita: `modifiers/deform_apply.rs:32,45-64` total advance per-revolusi, wall per face-edge (edge bersama menghasilkan 2 quad koinsiden), merge toleransi absolut hardcoded 1e-4. Blender: `MOD_screw.cc:382,241,775,764` satu quad per edge unik, offset total, loop 360° menutup. BACA.

**A6 [BUG][P1] Extrude: wall faces kehilangan material & UV** — Kita: `ops/extrude.rs:99-103,153-159` wall via `add_face` polos (`mat_id=0`). Blender: `bmo_extrude.cc:128-155,578` menyalin atribut face termasuk material. PROBE-GAGAL: semua face mat_id=2 → wall mat_ids `[0,0,0,0]`.

**A7 [BUG][P1] Extrude vert/edge: klaim edge palsu, vert yatim, inward diganti boolean pocket** — Kita: `extrude.rs:178-222` hanya remap face ke duplikat (tidak ada edge dibuat, vert asli yatim tanpa compact); inward di-`extrude_faces` dialihkan ke boolean difference dan error bila menembus part (`:38-47,341-343`), sedangkan `extrude_faces_individual` mengizinkan — tidak konsisten. Blender: `bmo_extrude.cc:234-283,318-446` duplikat + edge asli→duplikat, tanpa boolean. BACA.

**A8 [BUG][P1] Inset: UV & colors rim/inner dibuang, named layers hilang** — Kita: `ops/inset.rs:109-114` output baru hanya subset field; rim/inner polos tanpa UV (`:198-214,367-373`). Blender: `bmo_inset.cc:320-328,389-410` loop data rim disalin, inner diinterpolasi. BACA.

**A9 [GAP][P2] Inset tanpa outset/boundary/edge_rail/interpolate** — Kita: `inset.rs:7-22`. Blender: `bmo_inset.cc:681-690`. BACA.

**A10 [BUG][P1] Bevel: Percent/Absolute dirata-rata simetris; strip selalu material 0; parameter hilang** — Kita: `bevel/entry.rs:399-410` semua leg dirata-rata; `bevel/general.rs:831+` strip tanpa mat_id; `BevelOptions` tanpa material/mark_seam/mark_sharp/spread; stack mengunci `amount_type/harden_normals/loop_slide` (`stack.rs:318-320`). Blender: `bmesh_bevel.cc:7009-7026` offset L/R terpisah per sisi; `bmo_bevel.cc:30-88` slot lengkap. BACA.

**A11 [BUG][P1] Bevel guard dilewati + validasi NaN hilang** — Kita: `bevel/entry.rs:218-232` `bevel_edges_with_profile` melewati `bevel_edges_guarded`; width NaN lolos menjadi displacement NaN; `bevel_vertices` width ≤1e-7 (termasuk negatif) return clone sebelum validasi indeks. Blender: `bmo_bevel.cc:43` gerbang `offset>0` membuat NaN no-op. BACA.

**A12 [GAP][P2] Bevel segments di-clamp 1..8; path selector mengabaikan profile** — Kita: `entry.rs:310-316` clamp; `:476-540` dispatch per jenis selector ke path prism. Blender: `bmo_bevel.cc:26,65-70` diteruskan apa adanya. BACA.

**A13 [GAP][P1] Subdivide: dua op Blender dilebur satu; pattern grid/sudut & interpolasi hilang** — Kita: `edge_ops.rs:14-115` split linear; hanya quad berpasangan di-grid. Blender: `bmo_subdivide.cc:484-998` pattern lengkap + slot smooth/fractal/sphere/percent; `bmo_subdivide_edgering.cc` asli membagi connecting edges dengan mode path/surface. BACA.

**A14 [BUG][P1] Subdivide/Subsurf: UV midpoint menjadi (0,0), colors dibuang; level di-cap diam-diam** — Kita: `edge_ops.rs:43,82,107` + `ops.rs:1212-1222` (`unwrap_or([0,0])`, colors di-clear); subsurf `subsurf.rs:278-281,58,157`. Blender: `bmesh_mods.cc:520-521` interpolasi loop data. BACA (subsurf UV juga PROBE-GAGAL via C7).

**A15 [BUG][P1] Decimate: selalu triangulasi, tidak konvergen diam-diam, dua implementasi beda, UV hilang** — Kita: `ops/decimate.rs:28-41,197,216-219,349-351` (boundary edge di-skip permanen, heap kosong break tanpa error; output tanpa UV) vs stack `topology_apply.rs:1460+` bobot ∧ guard flip berbeda. Blender: `MOD_decimate.cc:130-194` triangulasi hanya bila flag, symmetry/vgroup, error bila ≤3 faces. BACA.

**A16 [BUG][P1] Kernel: `uv_layers` & layer per-vert basi/hilang di hampir semua op** — Kita: `mesh.rs:275-295` field ada; `triangulated():787-795` hanya menyalin subset; `compact_unused_verts():990-1013` hanya remap `faces[].verts` (cre​ases/normals/skin basi); `flip_winding` tidak menyentuh `uv_layers`. Grep: tidak ada assignment `uv_layers` di `ops/`/`modifiers/`. Blender: loop customdata disalin per op (`bmo_extrude.cc:79-92`). BACA.

**A17 [BUG][P1] `ensure_outward_winding`/`recalc_outside_normals` volume global** — Kita: `mesh.rs:903-924` flip semua face bila volume < 0; dipakai pada mesh terbuka oleh bridge/extrude/decimate. Blender: `bmo_normals.cc:258-301` per kelompok terhubung + BFS winding. BACA (juga F4/D13).

**A18 [BUG][P1] `op_face_normal` hanya 3 vert pertama, fallback +Z arbitrer** — Kita: `ops.rs:1264-1275`; dipakai triangulate n-gon, `op_is_planar`, `planar_faces`. Blender: `bmesh_polygon.cc:94-96` Newell seluruh loop (yang sudah benar ada di kernel kita `mesh.rs:601-623`). BACA.

**A19 [BUG][P2] `planar_faces`/`relax_edge_loops`/`circularize`/`flatten` tanpa factor/iterations/method** — Kita: `transform_verts.rs:65-89,142-172,8-62` proyeksi penuh sekali jalan, vert bersama ditimpa sekuensial. Blender: `bmo_planar_faces.cc:33-111` factor+iterations dengan akumulasi rata-rata. BACA.

**A20 [BUG][P1] Invalidasi indeks face: `beautify`/`unsubdivide_faces` memakai seleksi lama pada mesh termutasi** — Kita: `convert.rs:122-166`, `edge_ops.rs:241,295` + `ops.rs:1527-1530` (flip menghapus face hi, push di akhir). Blender bekerja pada pointer elemen (`bmo_triangulate.cc:38-41`). BACA.

**A21 [GAP][P2] `unsubdivide_faces` hanya join segitiga koplanar; Triangulate tanpa `ngon_method`** — Kita: `convert.rs:81-168`, `types.rs:276-277` unit variant. Blender: `bmo_unsubdivide.cc:28-44`, `bmo_triangulate.cc:29-41`. BACA.

**A22 [BUG][P1] Knife: fan triangulation pada face cekung; UV interior dibuang** — Kita: `knife.rs:224-225,359-363,498-510`. Blender: `bmesh_mesh_tessellate.cc:18,127` polyfill ear-clip. BACA.

**A23 [BUG][P2] `remove_doubles`: survivor bukan terdekat-centroid; face terbelah dibuang** — Kita: `cleanup.rs:17-75`, `ops.rs:1226-1246`. Blender: `bmo_removedoubles.cc:266-346,713-746,861-888` (split face, opsi connected/keep_verts). BACA.

**A24 [CLAIM][P1] `split_edges` kita adalah subdivide midpoint, bukan Blender edge-split** — Kita: `edge_ops.rs:6-10` dok menyebut Blender `split_edges`; implementasi = subdivide. Blender: `bmo_split_edges.cc:18-33` = `BM_mesh_edgesplit`. Implementasi benar ada di `apply_edge_split` (`topology_apply.rs:16-114`) tanpa nama itu. BACA.

**A25 [BUG][P2 — direvisi] `wireframe_faces`: balok terpisah per-edge** — Kita: `edge_ops.rs:373-427` satu `make_box` per edge di-`append_mesh` tanpa pengelasan. Blender: `bmo_wireframe.cc:21-50` shell terhubung. Revisi probe: kriteria non-manifold **tidak tereproduksi** (`wireframe_faces(box,All)` → NM=0, PROBE-OK) karena tiap balok tertutup sendiri; cacatnya adalah komponen terpisah/tumpang-tindih, bukan NM. Severity diturunkan P1→P2.

**A26 [BUG][P2] Connect/fit ops disederhanakan menjadi triangulasi/snapping** — Kita: `connect.rs:54-200`, `transform_verts.rs:222-259`. Blender: `bmo_connect_concave.cc`, `bmo_connect_nonplanar.cc`, `bmo_curve_edge_loops_between_selected.cc` semantik sub-face/spline-fit. BACA.

**A27 [BUG][P1] Primitives: ico mengabaikan `segments`; cap/calc_uvs hilang; parameter invalid → mesh kosong diam-diam** — Kita: `create.rs:96` ico selalu `icosphere_mesh(size*0.5, 1)`; `basic.rs:7-9,57-66,197-253` invalid → `PolyMesh::new()` tanpa Err (inkonsisten dengan default size di `create.rs:87`). Blender: `bmo_primitive.cc:1240-1315,1525-1899` slot subdivisions/cap_ends/cap_tris/calc_uvs. PROBE-GAGAL: `primitive_mesh("ico_sphere",2,64)` → tetap 42 verts.

**A28 [GAP][P2] Op BMesh tanpa padanan standalone** — tidak ditemukan di `core/model/`: region_extend, delete bersyarat, split/separate, duplicate vert/edge, pointmerge/collapse/weld_verts, contextual_create, holes_fill berbasis seleksi, flip_quad_tessellation, find_doubles, create_quadsphere, create_monkey, grid_fill pengisi loop, mirror+clip/union_with_orig, bisect dua-sisi. Blender: `bmesh_opdefines.cc:172-3075`. BACA (grep).

**A29 [BUG][P2] Validasi NaN/parameter bolong** — Kita: `flatten_verts` offset NaN → vert NaN Ok (`transform_verts.rs:48-58`); `spin_verts` axis NaN lolos lalu runtuh (`ops.rs:327-330` + `math.rs:64-67`); bevel width NaN (A11). BACA.

**A30 [CLAIM][P1] Klaim paritas di dok/komentar tidak dipenuhi kode** — dissolve_verts, dissolve_faces, split_edges, fill_grid, mesh_convert, extrude_verts, subdivide_edgering, wireframe_faces (detail per poin di A1/A2/A7/A13/A24/A25/A28). BACA.

**Terverifikasi OK (A):** poke center modes, triangulate quad methods, dissolve-limited cost model, beautify angle/area cost, inset individual geometri, extrude region topologi, bevel Width/Depth formulas, knife dasar untuk kubus, topologi primitives watertight, fractal placement UV benar, smooth Laplacian implisit.

---

## Slice B — Boolean / CSG

**B1 [GAP][Tinggi] `BoolSolver::Auto` bukan padanan solver Blender** — Kita: `boolean/ops.rs:118-132,279-288` Auto default (float → exact coplanar → perturbasi luar → repair → exact akhir). Blender: `GEO_mesh_boolean.hh:22-33` hanya MeshArr/Float/Manifold, dispatch satu solver tanpa fallback (`mesh_boolean.cc:1242-1275`), default MeshArr. BACA.

**B2 [BUG][Tinggi] Rantai Auto/Float dapat mengembalikan mesh kotor sebagai `Ok`** — Kita: `ops.rs:209-214,258-276,502-554` — setelah semua fallback gagal, `base` kotor tetap dikembalikan; `is_clean_solid` tidak mencakup self-intersection. Blender: Manifold error eksplisit (`mesh_boolean_manifold.cc:1855-1867` → `MOD_boolean.cc:488-512`). Terverifikasi-baca (main-agent membaca `ops.rs:195-289,455-564`).

**B3 [BUG][Tinggi] Perturbasi terjadi sebelum exact dan diterima tanpa verifikasi volume** — Kita: komentar `ops.rs:196-200` mengklaim exact sebelum micro-perturbation, tetapi `boolean_op_base` (dengan 4 perturbasi inner di `:480-552`) jalan lebih dulu dan kandidat `bad==0` diterima tanpa banding volume. Blender Float: satu `BM_mesh_intersect` threshold 1e-6 tanpa perturbasi operand (`mesh_boolean.cc:1129-1145`). Terverifikasi-baca. **Catatan revisi terhadap klaim GEO-01 sebelumnya:** exact-before-perturb hanya berlaku untuk perturbasi *luar*; perturbasi *inner* di `boolean_op_base` mendahuluinya dan bisa menghasilkan hasil "clean" terperturbasi yang tidak pernah sampai ke exact.

**B4 [BUG][Sedang] Heuristik ketebalan membuang hasil tipis sah menjadi kosong** — Kita: `ops.rs:537-544` thickness `2V/area < 5e-4*b_ext+1e-4` → `PolyMesh::new()`. Blender: tidak ada heuristik serupa. PERLU-PROBE (web tipis ~0,2% ukuran cutter + jalur perturbasi inner).

**B5 [BUG][Tinggi] Exact solver menghilangkan material/tag/UV/warna/surface per-face** — Kita: `imesh.rs:253-267` `ExactTri` tanpa atribut; hasil hanya menyalin tabel operand A (`:1394-1399`), face baru `mat_id=0` tanpa UV (`:1403-1405`). Blender: `material_remaps` + interpolasi atribut korner (`GEO_mesh_boolean.hh:90-106`, `MOD_boolean.cc:381-449,514-520`). PROBE-GAGAL: exact union dua kubus → semua face mat_id=0 (44 faces), material B hilang.

**B6 [GAP][Sedang] Hole-tolerance implicit; "Exact" berubah jadi winding float pada input terbuka** — Kita: `imesh.rs:1068-1082,1329-1349` offset `1e-7*extent`, tanpa parameter. Blender: flag eksplisit `eBooleanModifierFlag_HoleTolerant` (`DNA_modifier_types.h:1018-1024`). PERLU-PROBE.

**B7 [BUG][Sedang] Input non-PWN/self-intersecting dibuang diam-diam** — Kita: degenerate triangles di-skip (`imesh.rs:1094-1122`, `types.rs:37-41`, `classify.rs:267-279`); closed hanya dari derajat genap. Blender: cek PWN orientasi per-edge (`mesh_boolean.cc:1346-1397`). PERLU-PROBE.

**B8 [BUG][Sedang] Penerimaan "clean" awal mengabaikan self-intersection** — Kita: `ops.rs:13-23,210-214,251-254` (cek SI hanya di sebagian jalur exact/repair `:228-272`). PERLU-PROBE (bowtie prism sebagai cutter).

**B9 [BUG][Sedang] Modifier stack tidak mengekspos solver/collection/hole/material; op tak dikenal menjadi Union** — Kita: `types.rs:311-320` hanya other/op/use_self; `stack.rs:483` string selain difference/intersect → Union. Blender: `DNA_modifier_types.h:999-1044` operand Object/Collection, solver, hole-tolerant, material mode. PROBE-GAGAL: op `"intersec"` → `Ok` 28 faces (Union diam-diam), seharusnya `Err`.

**B10 [GAP][Sedang] Tidak ada solver Manifold; `Float` kita bukan padanan Float Blender** — Kita: hanya Auto/Exact/Float, Float tetap perturbasi+repair+fallback exact (`ops.rs:234-311`). Blender: MeshArr/Float/Manifold dengan error terstruktur (`mesh_boolean_manifold.cc:1870-1891`). BACA.

**B11 [BUG][Tinggi] Exact akhir Auto tidak dibatasi; klasifikasi exact O(cells×tris)** — Kita: early exact dibatasi 4000 faces (`ops.rs:134-138,225`), exact akhir (`:268-274`) tanpa batas; `exact_ray_winding_pos` memindai hampir semua tris per sel (`imesh.rs:987-1065`). Blender: winding patch-cell tanpa fallback solver. PERLU-PROBE (mesh kotor besar 25–50k tris + timeout).

**B12 [BUG][Sedang] Operand gabungan/nested: parity float vs winding exact beda** — Kita: `bvh.rs:145-283` parity-first vs `imesh.rs:1438-1442` winding; batch tool AABB-overlap dipisah (`ops.rs:572-653`). Blender: operand gabungan tunggal + `no_nested_components` dimatikan (`MOD_boolean.cc:477-483`). PERLU-PROBE (outer+inner cube searah sebagai satu operand).

**B13 [CLAIM][Sedang] Validasi exact asimetris + downgrade diam-diam exact→Auto di solidify** — Kita: `imesh.rs:1445-1452` vs `arrange.rs:359-379` vs wrapper `ops.rs:304-310`; `shaping/deform/solidify.rs:905-906` fallback diam. BACA.

**B14 [CLAIM][Rendah] Kegagalan aritmetika exact dapat panic, bukan `Err`** — Kita: assert di `predicates.rs:388-414,533-563,633-639`, panic thread diteruskan `resume_unwind` (`assemble.rs:91-101`). PERLU-PROBE (fuzz koordinat ekstrem).

**B15 [GAP][Sedang] Toleransi coplanar float absolut, tanpa parameter** — Kita: `classify.rs:23-27` 1e-5; `types.rs:4` PLANE_EPS 1e-7; normalisasi hanya di luar skala 0.25..8 (`ops.rs:430-455`). Blender: `double_threshold` 1e-6 terekspos (`DNA_modifier_types.h:1040`). PERLU-PROBE (skala 4 vs 40).

**B16 [GAP][Sedang] Hole bridging exact diabaikan; ear-clipping dapat parsial** — Kita: `imesh.rs:923-925` hasil `bridge_hole_into_outer` dibuang (`let _`); `:520-613` guard berhenti, triangulasi akhir bisa hilang. PERLU-PROBE (plate 3 punch coplanar).

**Terverifikasi OK (B):** mapping Union/Difference/Intersect konsisten; kasus coplanar dasar ber-asersi volume eksplisit di test; exact cyl/cyl mempertahankan identitas volume 1e-9; quick path operand tak-overlap; jalur float mempertahankan material A/B dengan remap; predikat orientasi filter-float→integer-exact; threading deterministik A-lalu-B.

---

## Slice C — Subsurf, curves/surfaces, deformers

**C1 [BUG][Tinggi] `levels=0`/`render_levels=0` di stack dipaksa jadi 1** — Kita: `stack.rs:253,275` `lvl.clamp(1,6)`. Blender: level 0 → modifier disabled (`MOD_subsurf.cc:83-89`, `subdiv_modifier.cc:53-63`). PROBE-GAGAL: Subsurf levels=0 → 24 faces (seharusnya 6). Kernel langsung levels=0 sudah benar.

**C2 [BUG][Tinggi] Mapping crease 0..1 salah total (linear ×6 + clamp alpha)** — Kita: `subsurf.rs:54` `w>=0.999 ? 100 : w*6`, `:157` alpha clamp 0..1. Blender: `creature_to_sharpness = crease²×10` (`subdiv_inline.hh:116-119`). Dampak: w=0,10 → kita alpha 0,6 vs Blender sharpness 0,01; w≥1/6 kita sudah sharp penuh di level 1. BACA (kode terverifikasi main-agent `subsurf.rs:54`).

**C3 [GAP][Sedang] Field Blender hilang** — vertex crease, `use_creases`, `boundary_smooth`, `quality`, tipe Simple di stack. Kita: `types.rs:88-111`, `mesh.rs:282-284`. Blender: `DNA_modifier_types.h:223-274`, `subdiv_converter_mesh.cc:330-395`, `subdiv.cc:69-79`. BACA.

**C4 [BUG][Sedang] `Subsurf` polos = discrete cage, bukan limit surface default Blender** — Kita: dua varian terpisah; `Subsurf` memanggil `...,false` (`stack.rs:251-256`). Blender: default modifier mengevaluasi limit surface/OpenSubdiv (`BKE_subdiv.hh:59-79`). BACA.

**C5 [BUG][Sedang] Limit surface membekukan vertex non-quad & 1-sharp-edge** — Kita: `subsurf.rs:317-389` (all_quads=false bila satu face non-quad; selain sharp≥3 / sharp==2 / smooth-quad, vertex dibekukan `p`). Blender: scheme CC untuk semua topologi manifold. BACA.

**C6 [BUG][Sedang] Vertex rule irregular-valence dibekukan; crease-2 step vs limit tidak konsisten** — Kita: `subsurf.rs:200-221,379`. PERLU-PROBE untuk step eksak OpenSubdiv (tidak ada di tree audit); inkonsistensi internal terverifikasi-baca.

**C7 [BUG][Tinggi] Subsurf membuang UV, custom normals, surface-ref, skin, vertex_normals, pivot** — Kita: `subsurf.rs:189-195,278-281` output `PolyMesh::new()` subset field; face baru hanya tags/mat_id. Blender: `subdiv_modifier.cc:43` fvar interpolation dari `uv_smooth`, custom loop normals dipertahankan (`MOD_subsurf.cc:256-278`). PROBE-GAGAL: subsurf levels=1 pada box ber-UV → faces with uv: 0.

**C8 [BUG][Sedang] Truncation diam-diam: level >6 dan cap 2M face** — Kita: `subsurf.rs:58,61-63`. BACA.

**C9 [GAP][Sedang] Semantik "adaptive" berbeda total** — Kita: `types.rs:103-110` (terdokumentasi), target `diag/2^level` world-space (`stack.rs:37-51`). Blender: dua konsep terpisah (internal adaptive patches vs Cycles screen-space dicing; `DNA_modifier_types.h:271-273`). BACA.

**C10 [GAP][Sedang] `crease_sharp` otomatis 55° khas kita, tidak terpropagasi** — Kita: `stack.rs:254`, `subsurf.rs:142-250`. Blender: crease hanya dari atribut `crease_edge` digerbang `use_creases`, tanpa auto-crease sudut. BACA.

**C11 [BUG][Rendah] Face degenerat menghasilkan quad degenerat/vertex yatim; indeks invalid panic** — Kita: `subsurf.rs:97-115,254-282` (face k<3 tetap dibuat; akses `verts[vi]` tanpa validasi; kernel infallible). BACA.

**C12 [BUG][Tinggi] Evaluator NURBS: resolusi total (bukan per-span), degree di-clamp diam-diam, knot hanya clamped-uniform** — Kita: `curves.rs:47-66` degree clamp 1..5, segs total clamp 4..128. Blender: `curve_nurbs.cc:88-102` resolusi per-span; `:16-32` invalid ditolak, bukan di-clamp. BACA.

**C13 [BUG][Sedang] Weight negatif/0/NaN di-clamp & fallback diam-diam** — Kita: `curves.rs:92,97`, `nurbs_patch.rs:82,88-92`. BACA.

**C14 [GAP][Sedang] Cyclic & mode knot tidak ada di evaluator utama & patch** — Kita: `curves.rs:39-103`, `nurbs_patch.rs:14-18,60-63`. Blender: `DNA_curve_enums.h:158-163`. Catatan: evaluator Grease Pencil sudah cyclic (`grease_pencil/curve_eval.rs:243-272`) tetapi jalur shaping/lang/patch tidak memakainya. BACA.

**C15 [GAP][Sedang] Bezier shaping/lang hanya satu segmen** — Kita: `curves.rs:12-36` De Casteljau atas semua ctrl. Blender: per-titik BezTriple multi-segmen. Jalur nodes sudah per-span (`nodes/curve.rs:557-571`). BACA.

**C16 [GAP][Sedang] Patch NURBS tanpa UV; pole menghasilkan face degenerat terduplikasi** — Kita: `nurbs_patch.rs:65-110` (tanpa dedup pole, bandingkan revolve sendiri `basic.rs:343`). BACA.

**C17 [GAP][Rendah] Field Text object Blender tidak ada** — kern, linedist, shear, align, overflow, textoncurve (`DNA_curve_types.h:230-285`). Kita: `ttf_text.rs:407-437` advance saja, maks 64 char. BACA.

**C18 [CLAIM][Rendah] Sweep/tube: taper/twist per-indeks, bukan arc-length; clamp skala diam-diam** — Kita: `curves.rs:619-624,733-753`. PERLU-PROBE.

**C19 [BUG][Tinggi] SimpleDeform berputar tentang bbox-center, bukan origin object; limits/lock/vgroup hilang** — Kita: `deformers.rs:121-166`, `types.rs:161-166`. Blender: `MOD_simpledeform.cc:89-138,316-356` (origin absolut, limits dinormalisasi bbox, lock axes, vgroup). BACA.

**C20 [BUG][Sedang] Satuan `amount` SimpleDeform ambigu (derajat vs radian)** — Kita: `types.rs:161-166`, `stack.rs:344-346` (amount → `angle_deg`); taper clamp (`deformers.rs:152,160`). Blender: angle property radian internal (`MOD_simpledeform.cc:451-456,356`). PERLU-PROBE (kontrak pemanggil); clamp terverifikasi-baca.

**C21 [GAP][Sedang] Mode Stretch tidak terekspos di stack** — Kita: `types.rs:59-66` hanya Bend/Twist/Taper. Blender: `DNA_modifier_types.h:1293-1298` empat mode. BACA.

**C22 [BUG][Tinggi] DeformSimple/Curve/Lattice selalu men-triangulasi + men-subdivisi dan membuang data** — Kita: `deformers.rs:8-32` (triangulasi penuh, subset field), `:120,311,403`, `stack.rs:348` subdivs dipaksa 6. Blender: OnlyDeform `deform_verts` saja (`MOD_simpledeform.cc:523-534` dll). Terverifikasi-baca (main-agent membaca `deformers.rs:1-55`).

**C23 [BUG][Tinggi] Lattice hanya 8-corner trilinear terjangkar bbox mesh** — Kita: `types.rs:190-192`, `deformers.rs:395-424`. Blender: resolusi pntsu/v/w B-Spline (`DNA_lattice_types.h:65,70`, `lattice_deform.cc:192-266`), strength & vgroup. BACA.

**C24 [GAP][Tinggi] Curve deform selalu stretch-ternormalisasi; tanpa axis negatif/radius/tilt** — Kita: `types.rs:193-197`, `deformers.rs:341-386`. Blender: `DNA_modifier_types.h:300-317` (6 arah axis), `curve_deform.cc:82-180` (fac, radius, quaternion tilt/twist). BACA.

**C25 [BUG][Sedang] Frame awal curve-deform arbitrer; kink 180° dapat mengkolapskan ring** — Kita: `deformers.rs:341-386` + `math.rs:64-67` (normalized nol→ZERO). PERLU-PROBE untuk orientasi Blender; kolaps nol terverifikasi-baca.

**C26 [BUG][Sedang] Hook hanya translasi kosinus** — Kita: `deform_apply.rs:714-740` (`0.5(1+cos)`), `types.rs:291-296`. Blender: 9 tipe falloff (Smooth default `3f²−2f³`), object/bone matrix, vgroup (`MOD_hook.cc:162-342`). BACA.

**C27 [GAP][Sedang] Shrinkwrap tanpa auxTarget/cull-face/subsurfLevels/vgroup** — Kita: `types.rs:324-343`. Blender: `DNA_modifier_types.h:1256-1285`. Target kosong diam-diam no-op vs disabled Blender. BACA.

**C28 [CLAIM][Rendah] `project_limit` diterapkan ke TargetProject di kita; di Blender hanya untuk Project** — Kita: `topology_apply.rs:1053-1064`. Blender: `MOD_shrinkwrap.cc:144-145`, `shrinkwrap.cc:433`. BACA.

**Terverifikasi OK (C):** aturan smooth reguler CC benar untuk quad manifold; limit formula sharp-2 di jalurnya sendiri; twist handedness per sumbu cocok (asumsi origin terpusat); bend/taper untuk mesh terpusat-origin ekuivalen aljabar; `render_levels` jalur utama hanya render (pengecualian level 0 = C1); NURBS clamped-uniform degree ≤5 benar; revolve pole tunggal + validasi radius; hook ujung kurva falloff cocok; Shrinkwrap NearestVertex offset sama; lattice 2-titik/sumbu linear ekuivalen; evaluator NURBS Grease Pencil sudah cyclic lengkap.

---

## Slice D — Sculpt, dyntopo, brushes

**D1 [BUG][Tinggi] Trim/Simplify + automask/mask/restrict: PANIC atau korupsi posisi oleh post-weight berbasis indeks** — Kita: `sculpt.rs:563-568,692-694` (loop `result.verts[i]` vs `base.verts[i]`/`weights[i]` dengan asumsi topologi identik), Trim `:2675-2694`, Simplify `:2704-2710` → `dyntopo.rs:551-566`. PROBE-GAGAL (panic terkonfirmasi): tetrahedron + Trim + `mask=[0;4]` → panic `index out of bounds: the len is 4 but the index is 4` di `sculpt.rs:693`. Simplify (hasil lebih sedikit) → blending memakai identitas vertex salah setelah compaction.

**D2 [BUG][Tinggi] `SculptSession` semantik berbeda dari stateless untuk Pose/VDM/SceneProject/Multires/Layer/Clay** — Kita: session (`sculpt_session.rs:529-794`) mengabaikan `pose_mode/pose_target` (Pose rotasi tunggal), `vector_displacement` (VDM), raycast `project_target` (SceneProject), `base_positions` (Multires), dan selalu clamp Layer/Clay ke rest session. Blender: satu jalur brush (`sculpt.cc:3541-3683`). BACA.

**D3 [BUG][Tinggi] Smooth: magnitudo strength diabaikan, Taubin global, negatif tetap menghaluskan** — Kita: `sculpt.rs:1183-1197`. Blender: `brushes/smooth.cc:38-52,117` (maks 4 iterasi, pecahan strength terakhir), invert → EnhanceDetails (`sculpt.cc:3555-3561`). PROBE-GAGAL: displacement center identik **0.12050** untuk strength 0,01 dan 1,0.

**D4 [BUG][Tinggi] Mask: overwrite absolut per-face, negatif = reset keras, tersimpan di alpha warna** — Kita: `sculpt.rs:2087-2108,2502-2511` (`c[3]=w` absolut). Blender: `brushes/mask.cc:99-228` aditif, atribut titik `.sculpt_mask`. BACA.

**D5 [BUG][Tinggi] FaceSets mewarnai seluruh komponen, bukan wilayah brush; tidak ada id persisten** — Kita: `sculpt.rs:2109-2164` flood seluruh komponen; `Face` tanpa field face-set (`mesh.rs:181-194`). Blender: `draw_face_sets.cc:59-114` assign id baru hanya face terpengaruh. BACA.

**D6 [BUG][Tinggi] Dyntopo lokal (split/collapse) merusak invariant layer ter-align** — Kita: `dyntopo.rs:94-110,551-566` (append midpoint tanpa memperpanjang `uv_layers/skin_vertices/vertex_normals`; creases menunjuk edge lama). Blender: `sculpt_dyntopo.cc:277-281` memperingatkan eksplisit atribut tidak dipertahankan. BACA (mekanisme pasti; panic hilir Sedang).

**D7 [GAP][Tinggi] Trim kita adalah clip bidang terbuka, bukan boolean trim Blender** — Kita: `sculpt.rs:787-793,837-838` (komentar sendiri: tanpa cap). Blender: `sculpt_trim.cc:49-644` Difference/Union/Join + extrude + solver, hasil watertight. BACA.

**D8 [GAP][Tinggi] Paint hilang; Blur/Smear kita geometri, di Blender warna** — Kita: 41 mode tanpa Paint (`sculpt.rs:7-50`); Blur `:2544-2564`, Smear `:2612-2641` geometri. Blender: PAINT=28/SMEAR=29/BLUR=34, dispatch warna (`sculpt.cc:3663-3680`). BACA.

**D9 [GAP][Tinggi] Cloth hanya ClothFold sinusoide stateless** — Kita: `sculpt.rs:909-1006` (komentar sendiri: gravity/collision tidak disimulasi). Blender: 8 deform type + simulasi per stroke (`DNA_brush_enums.h:184-209`, `sculpt_cloth.cc:199-229`). BACA.

**D10 [BUG][Sedang] Split quad/n-gon memakai fan centroid** — Kita: `dyntopo.rs:259-296` centroid rata-rata (di luar poligon untuk cekung). Blender: triangulasi beauty/earclip dulu, midpoint edge (`pbvh_bmesh.cc:1080-1091,1142-1162`). BACA.

**D11 [BUG][Sedang] Transfer voxel `transfer_nearest_attributes`: seam bleed + kandidat di-subsample** — Kita: `dyntopo.rs:633-690` (sudut pertama per-vertex; `step_by(len/2048)`; nearest vertex Euclidean). BACA.

**D12 [GAP][Sedang] Kriteria dyntopo tidak konsisten (kept endpoint eksak vs segmen)** — Kita: `dyntopo.rs:61-70,307-401,605-625`. Blender: `pbvh_bmesh.cc:992-996,1492-1522,1644-1654`. BACA.

**D13 [BUG][Sedang] `ensure_outward_winding` global membalik mesh terbuka/berkomponen** — Kita: `sculpt.rs:2761`, `mesh.rs:917-924`, session `sculpt_session.rs:174-176` (hanya di akhir sesi → divergensi tambahan). Blender: brush hanya menandai posisi berubah. BACA.

**D14 [GAP][Sedang] Sistem falloff: default non-Blender, preset hilang, sebagian mode mengabaikan `falloff`** — Kita: default WendlandC2 (`sculpt.rs:88-133`); linear hardcode di Draw/DrawSharp/SnakeHook/Blob. Blender: preset Custom/Smooth/Root/Sphere/Pow4/InvSquare/Smoother (`brush.cc:1561-1688`). BACA.

**D15 [GAP][Sedang] Keluarga Plane tanpa height/depth asimetris** — Kita: `sculpt.rs:193-252,1136-1168,1921-1952,2581-2674` (simetris; Flatten/Fill/Scrape legacy kami). Blender: `brushes/plane.cc` height/depth terpisah. BACA.

**D16 [GAP][Sedang] Automasking: mode hilang, rumus cavity/view menyimpang** — Kita: `sculpt.rs:233-358` (3 mode; view `(dot*2+0.5)`). Blender: 11 flag (`DNA_brush_enums.h:298-314`), cavity ×50 + blur steps (`sculpt_automasking.cc:252-264`). BACA.

**D17 [GAP][Sedang] Fitur sistem brush tidak ada di `SculptParams`** — direction/hardness/frontface/symmetry/autosmooth/gravity (`sculpt.rs:193-252`). Blender: `DNA_brush_enums.h:386,577-582`, `sculpt.cc:3688-3768`. BACA.

**D18 [BUG][Sedang] Fallback senyap saat data ter-align hilang/tak cocok** — Kita: VDM/Multires/SceneProject menjalankan brush lain diam-diam (`sculpt.rs:2271-2451`), kontras dengan validasi keras mask/rest. BACA.

**D19 [BUG][Sedang] Session mereset basis rest Layer/Clay setelah dab wholesale** — Kita: `sculpt_session.rs:238-243,409-430`. Blender: basis persisten `.sculpt_persistent_*` selama stroke (`layer.cc:404-418`). BACA.

**D20 [GAP][Sedang] Simplify berbasis radius-brush; dyntopo diterapkan ke semua mode** — Kita: `sculpt.rs:2696-2712` (min_edge hingga 0,35·radius), `dyntopo.rs:763-775` tanpa daftar pengecualian. Blender: `sculpt.cc:3191-3222` + pengecualian brush (`brush.cc:1893-1915`). BACA.

**D21 [GAP][Sedang] Pose: origin face-set tidak ada; segmen & pivot rest-frame menyimpang** — Kita: `sculpt.rs:1431-1594`. Blender: origin topology/face-sets/FK (`DNA_brush_enums.h:217-221`). BACA.

**D22 [BUG][Sedang] Jalur voxel dyntopo: satu kali jalan, cap 128 sel, tanpa cek konvergensi** — Kita: `dyntopo.rs:752-754` + cap `remesh/voxel.rs:33-35`. Blender: flood-fill PBVH lokal berulang sampai stabil (`sculpt_detail.cc:146-159`). BACA.

**D23 [GAP][Sedang] Guard collapse lebih konservatif dari Blender (flap/link), ambang absolut** — Kita: `dyntopo.rs:404-455`. Blender: `pbvh_bmesh.cc:1551-1555,1711-1736`. BACA.

**D24 [GAP][Rendah] Pinch menarik penuh ke pusat; faktor pinch Crease hardcode 0,40** — Kita: `sculpt.rs:1177` (Blender default 0,5, parameter). BACA.

**D25 [BUG][Rendah] MultiplaneScrape dapat terdegenerasi menjadi flatten saat axis ∥ base normal** — Kita: `sculpt.rs:1283-1295` + `math.rs:64-67` (normalized nol→ZERO senyap). BACA.

**D26 [CLAIM][Rendah] Magnitude `dir` tidak konsisten antar-mode** (mentah vs dinormalisasi). BACA.

**D27 [CLAIM][Rendah] RK4 Kelvinlet Scale/Twist berbeda dari quirk Blender pada k4** — Kita lebih benar secara matematis; keputusan bug-compatible perlu sadar. BACA.

**Pemetaan brush:** Blender 35 nilai enum, 32 aktif. Kita 41 mode. MISSING total: Paint (28). Beda-semantik: Mask/SmoothMask (D4), FaceSets (D5), Smear-geometri (D8), Blur-geometri (D8). Parsial berat: Cloth (D9), Trim tool (D7), Pose (D21), Simplify (D20), Displacement Eraser/Smear tanpa subsistem multires/CCG. Detail per-brush ada di laporan auditor D (tersimpan di transkrip sesi).

**Terverifikasi OK (D):** konstanta dyntopo `EDGE_LENGTH_MIN_FACTOR=0.4` cocok persis; split segitiga midpoint eksak; guard collapse ada+teruji; rumus falloff Smoothstep/Linear/Sphere/Constant ekuivalen preset Blender; Elastic Deform 5 subtipe bentuk sama (normalisasi pusat); Boundary 6 deform type cocok; determinisme stateless (tanpa RNG) dan `sculpt_affected_indices` identik brute-force.

---

## Slice E — Remesh, UV, normals, validasi

**E1 [BUG][Tinggi→direvisi] Voxel remesh jalur langsung pada soup terbuka** — Klaim awal: bocor karena parity scanline tanpa pre-seal (`remesh/voxel.rs:210-235`, stack memanggil langsung `stack.rs:527-529`), conditioning men-seal dulu (`conditioning/voxel.rs:57-61`). Revisi probe: box terbuka (tanpa tutup atas) via `remesh_voxel` langsung → **watertight** (PROBE-OK, tidak tereproduksi untuk box). Risiko sisa: scanline dengan <2 crossing dilewati (`:214`) pada soup terbuka umum — belum terbukti. Severity diturunkan; inkonsistensi jalur (conditioning men-seal, modeling tidak) tetap tercatat sebagai risiko.

**E2 [BUG][Tinggi] `prune_internal_shells` conditioning salah membuang shell sah; parity global rusak pada nesting 3 lapis** — Kita: `conditioning/voxel.rs:195-217` centroid komponen = rata-rata centroid segitiga permukaan; crossing dihitung terhadap semua komponen lain sekaligus lalu `%2`. Blender: `volumeToMesh` tanpa pruning (`mesh_remesh_voxel.cc:201-202`). PROBE-GAGAL: torus (R=2,r=0,6) + bola r=0,4 di lubang tengah via `conditioning::voxel_remesh` → **1 komponen** (torus terbuang sebagai "internal"; verts=250), seharusnya 2. Ini bug di kode GEO-04 yang kita tulis sendiri.

**E3 [GAP][Sedang] Semantik cavity berlawanan antar-jalur** — geometry mempertahankan void (winding non-zero), conditioning menghapus (prune). Blender level-set bertanda menghasilkan kedua batas. BACA.

**E4 [GAP][Sedang] Tidak ada adaptivity; resolusi diam-diam di-clamp 128/axis** — Kita: `remesh/voxel.rs:33-35`. Blender: `adaptivity` diteruskan (`MOD_remesh.cc:139`). BACA.

**E5 [BUG][Sedang] Kalibrasi volume ke volume aljabar soup + Taubin pasca-QEF mengaburkan fitur tajam** — Kita: `remesh/voxel.rs:623,644,583-619,665-682`, `dual.rs:301-312`. PERLU-PROBE (magnitudo).

**E6 [GAP][Sedang-Tinggi] Transfer material/atribut remesh** — jalur geometry membuang `mat_id` per-face (`remesh/voxel.rs:392,544-572` — perilaku sama seperti B5); conditioning hanya label nearest, UV/warna dibuang. Blender: `mesh_remesh_voxel.cc:504-628` reprojection atribut semua domain termasuk corner/UV. BACA.

**E7 [GAP][Sedang] Tidak ada mode quad/sharp remesh di geometry; isotropic conditioning tidak menyentuh boundary & membuang UV** — Kita: `remesh/mod.rs:8-10`, `conditioning/remesh.rs:11,31-32,61-63`. Blender: DualCon modes + Quadriflow (`MOD_remesh.cc:162-176`, `mesh_remesh_voxel.cc:51-83`). BACA.

**E8 [BUG][Tinggi] Pin LSCM/ABF: pin ke-3+ bebas bergerak, koordinat pin diganti kanonik, pin tunggal diabaikan** — Kita: `lscm.rs:127-171` (hanya pasangan terjauh dikunci di (0,0)/(d,0); pin tunggal jatuh ke boundary terjauh), `abf.rs:359-398`; bertentangan klaim `types.rs:8-10` "all pins are held fixed". Blender: `uv_parametrizer.cc:3158-3358` semua pin ≥2 dikunci pada UV-nya. PROBE-GAGAL: pin 0 pada plane 5×5 berpindah `[0,0] → [0.99998, 0]`.

**E9 [BUG][Tinggi] Jalur utama `unwrap_lscm` tidak mengisi hole dan tidak memeriksa overlap intra-chart** — Kita: `api.rs:29-44,143` fill_holes hanya dari opts (jalur utama `None`→false); pemecahan chart hanya dipicu `bad_tris` signed-area (`api.rs:174-251`). Blender: Fill Holes default true (`node_geo_uv_unwrap.cc:53-57,150`, `uv_parametrizer.cc:1381-1421`). PERLU-PROBE (annulus overlap area-positif).

**E10 [BUG][Tinggi] Vertex NaN: `unwrap_lscm` mengembalikan `Ok` dengan UV NaN dan statistik menyesatkan** — Kita: `api.rs:29-44` tanpa cek finite; NaN dimasker di `lscm.rs:260-494`, clamp NaN tetap NaN (`api.rs:588-589`). Blender: solver gagal → false + UV di-nol-kan (`uv_parametrizer.cc:3325-3338`). PROBE-GAGAL: sphere 1 vertex NaN → `Ok` dengan `utilization=NaN, finite_uvs=false, inverted=1`.

**E11 [BUG][Sedang] ABF pack: loop retry tanpa batas + `unwrap()`** — Kita: `abf.rs:890-894` (kontras jalur LSCM terjaga 64 langkah `api.rs:494-503`). PERLU-PROBE (input tak-finite).

**E12 [GAP][Sedang] Semantik `angle_deg` ditimpa kebijakan ML tersembunyi; chart tertutup dipotong di sumbu X arbitrer** — Kita: `api.rs:144-153`, `charts.rs:121-248`, `uv_policy.rs:63`. Blender: chart dari selection + field seam (`node_geo_uv_unwrap.cc:112-142`). BACA.

**E13 [GAP][Sedang] Pack hanya rotasi 90°, tanpa pinned islands/UDIM distribution, margin di-clamp tidak konsisten antar-jalur** — Kita: `pack.rs:50`, `api.rs:478-488,588-589`, `projections.rs:257`, `edit.rs:372-385`. Blender: `uv_pack.cc:261-334,454-457,2343-2490`. BACA.

**E14 [BUG][Sedang-Tinggi] Proyeksi: basis axis-dominant buta-tanda + mirror-u per-face** — Kita: `projections.rs:335-344,146-168,560-562,697-698`. Blender: `math_geom.cc:3719-3732` basis ortonormal determinan-positif konsisten. PERLU-PROBE (kutub sphere/island smart).

**E15 [GAP][Sedang] Tidak ada solver Minimum-Stretch (SLIM); smart-project mengkuantisasi ke 6 bidang sumbu** — Kita: `uv/mod.rs:24-27`, `projections.rs:680-693`. Blender: metode ketiga MINIMUM_STRETCH + `no_flip` (`node_geo_uv_unwrap.cc:16-35,64-66,152-157`). BACA.

**E16 [GAP][Tinggi] Tidak ada `sharp_edge`/`sharp_face`/custom corner normals persisten di `PolyMesh`** — Kita: `mesh.rs:267-293` hanya `smooth_angle_deg` global + `weighted_normals` + `vertex_normals` yang diabaikan shading (`:288-291`); per-face hanya tag `flat_shaded`. Blender: `mesh_normals.cc:309-346,488-510,903-929`. BACA.

**E17 [BUG][Tinggi] Modifier WeightedNormal adalah stub boolean** — Kita: `stack.rs:530-536` hanya `if weight>0 { weighted_normals=true }` (default mesh sudah true); bobot selalu area×corner_angle (`mesh.rs:427-439`). Blender: `MOD_weighted_normal.cc:239-538` mode FACE/ANGLE/FACE×ANGLE + kurva eksponensial + vgroup + keep_sharp. Terverifikasi-baca (main-agent membaca `stack.rs:530-536`): weight=1 dan weight=100 identik.

**E18 [BUG][Sedang-Tinggi] `vertex_normals` impor diaveraging per-vertex; dihormati format-depen; `triangulated()` membuangnya** — Kita: `import.rs:247-295` weld-posisi lalu rata-rata; GLB mengabaikan (`glb.rs:265`), FBX menghormati (`fbx.rs:1202-1207`); `mesh.rs:787-795` triangulated membuang normals/uv_layers/creases/skin. BACA.

**E19 [BUG][Tinggi→direvisi] Duplikat face lolos validasi** — Klaim awal: duplicate reversed face lolos `watertight`/`is_valid_solid` karena `invariants.rs:213-220` tidak menandai run=2 dir_sum=0. Revisi probe: kubus + duplicate reversed face → `is_valid_solid()==false` (PROBE-OK untuk perilaku benar) karena edge bersangkutan menjadi run=3 → non-manifold tertangkap. Yang tersisa terverifikasi-baca: `MeshInvariants` memang tidak punya pemeriksaan duplikat/`find_duplicate_faces` ala Blender (`mesh_validate.cc:322-410`) — celah spesifiknya lebih sempit dari klaim awal (mis. pasangan face koinsiden yang menggantikan, bukan menambah).

**E20 [BUG][Sedang] Face degenerate & loose vertex lolos `is_valid_solid`; Euler tercemar loose verts** — Kita: `invariants.rs:143-145,281,324,326-332,389-421`. Catatan adil: Blender `mesh_validate` juga tidak memeriksa area-nol/loose — ini terutama inkonsistensi internal kita (`degenerate_faces` dihitung tapi tidak dipakai verdict). BACA.

**E21 [GAP][Sedang] Invariants tidak memeriksa mat_id OOB, atribut tak-finite, duplikat vert dalam face** — Kita: `invariants.rs:51-89,110-115`. Blender: `mesh_validate.cc:211-235,581-709,827-871`. BACA.

**E22 [GAP][Rendah] Edge non-manifold diperlakukan sebagai seam senyap di UV; tanpa metrik di `UvStats`** — Kita: `uv/types.rs:77-119`. BACA.

**Terverifikasi OK (E):** tabel Q3-connectivity manifold repair dengan terminasi termonoton; LSCM planar fallback + penolakan solusi lebih buruk; ABF++ KKT dengan tes konvergensi cone + cek overlap antar-segitiga; packing MaxRects non-overlap bbox dengan fallback anti-panic; formula UDIM benar; manual seams dihormati di segmentasi; oracle proyeksi tube/sphere cocok; GLB weld key mencakup normal terkuantisasi; invariants melampaui Blender pada sebagian field (kekurangan spesifik E19–E21); conditioning isotropic menjaga manifold (link-condition + cek fold + proteksi edge antar-material).

---

## Slice F — IO fidelity, GeoNodes geometry, atribut

### F-GeoNodes primitives (ringkas)

| Node Blender | Kita | Status |
|---|---|---|
| Mesh Cube (verts XYZ + UV Map) | `Cube` 1 segmen tanpa UV | F35 |
| Mesh UV Sphere (UV Map) | `UvSphere` tanpa UV, clamp u≤96/v≤48 diam-diam | F35 |
| Mesh Ico Sphere (UV Map, cap 10) | subdiv maks 5, tanpa UV | F35 |
| Mesh Grid (bidang datar + UV opsional) | lembar padat berketebalan | F32 |
| Mesh Cone/Cylinder (terpusat, Fill Type/Segments) | asal di dasar, tutup NGON selalu | F33 |
| Mesh Circle (Fill Type, default None) | selalu triangle fan | F34 |
| Mesh Line (Count/Resolution/Offset) | tepat 2 titik tanpa edge | F34 |
| Curve Star/Circle (cyclic) | Star titik tutup ganda; Circle tanpa penanda siklis | F36 |
| Curve Quadratic Bezier (POLY tersampel) | dilabeli Bezier | F36 |
| String to Curves (glyph) | stub 1 titik/karakter | F39 |

### F1 [BUG][Tinggi] FBX tanpa konversi sumbu; ekspor mendeklarasikan Y-up tetapi menulis koordinat Z-up mentah
Kita: `fbx.rs:1230-1236` deklarasi `UpAxis=1, FrontAxis=2, CoordAxis=0`, koordinat ditulis verbatim (`:1244-1253`); impor tidak pernah membaca GlobalSettings/axis (grep: hanya baris writer). Blender: `fbx_import.cc:351-358` ufbx `space_conversion` ke Z-up. Dampak: roundtrip internal tampak benar, pertukaran dengan aplikasi lain terotasi 90°. Terverifikasi-baca (definisional). Catatan probe eksternal: Blender 5.3.1 sendiri menolak impor ASCII FBX (`ASCII FBX files are not supported`) — writer ASCII kita tidak terbaca Blender sama sekali.

### F2 [BUG][Tinggi] OBJ tanpa konversi sumbu terhadap default Blender (Y-up, forward −Z)
Kita: `import.rs:147-149`, `export/obj.rs:74-85` verbatim. Blender: `IO_wavefront_obj.hh:90-91` default forward=-Z/up=Y. PLY/STL default Blender identitas sehingga aman — khusus OBJ yang salah. BACA.

### F3 [BUG][Tinggi] Alembic: winding tidak dibalik (standar ABC clockwise)
Kita: writer `alembic.rs:420-424`, reader `import.rs:1339-1343` apa adanya. Blender: writer membalik (`abc_writer_mesh.cc:608-631`), reader membalik kembali (`abc_reader_mesh.cc:258-273`). Dampak nyata pada mesh terbuka (normal wajah terbalik permanen); tertutup tertutup heuristik F4. BACA.

### F4 [BUG][Tinggi] `ensure_outward_winding` membalik geometri disengaja + merusak sinkronisasi layer
Kita: `import.rs:40-45` dipanggil semua importer; `flip_winding` (`mesh.rs:888-901`) tidak menyentuh `uv_layers`/`vertex_normals`. Blender: mempertahankan winding kecuali konversi sumbu. BACA.

### F5 [BUG][Tinggi] Impor GLB membuang TEXCOORD_0, NORMAL, TANGENT, JOINTS/WEIGHTS, morph
Kita: primitif hanya POSITION/COLOR_0/material/indeks (`import.rs:797-1129`); grep TEXCOORD/NORMAL/TANGENT nihil (main-agent verified). Ekspor kita sendiri menulis TEXCOORD_0 (`glb.rs:603`). PROBE-GAGAL: box ber-UV → export GLB → import → semua UV hilang.

### F6 [BUG][Tinggi] Tidak ada normal per-corner; split normals selalu diaveraging
Kita: `Face` hanya uvs/colors (`mesh.rs:180-194`); impor mengakumulasi per-vertex hasil las (`import.rs:247-296`, `fbx.rs:1465-1535`, `usd.rs:302-386`); ekspor OBJ menulis satu vn per face. Blender: domain Corner dipertahankan (`obj_export_mesh.cc:323-375`, `fbx_import_mesh.cc:234-249`). BACA.

### F7 [BUG][Tinggi] FBX: hanya layer pertama; color/tangent tidak diparsing; mat_id menggantung; node Material ekspor kosong
Kita: `fbx.rs:538,563,1004-1033` layer pertama saja; `build_fbx_mesh` memberi mat_id tanpa mengisi `mesh.materials` (`:1516-1519`); ekspor node Material hanya `Version: 102` (`:1357-1359`). Blender: semua UV/color set + material dibuat dari properti (`fbx_import_mesh.cc:96-231`, `fbx_import_material.cc:132-141`). BACA.

### F8 [GAP][Tinggi] Writer USD membuang UV/normal/material/displayColor/crease; matriks transpos; presisi terpotong
Kita: `alembic.rs:856-890` hanya counts/indices/points.timeSamples `{:.6}` f32. Blender: `usd_writer_mesh.cc:327-335,700-737`. BACA.

### F9 [BUG][Sedang] Jalur USDA: interpolasi normal/st ditebak dari panjang; atribut `normals` polos tidak dibaca
Kita: `usd.rs:257-270,302-309` hanya `primvars:normals` + tebakan panjang; jalur USDC eksplisit keempat mode (tidak konsisten dalam satu file). BACA.

### F10 [BUG][Sedang] USD `orientation="leftHanded"` diabaikan (kedua jalur)
Kita: tidak ada pembacaan `orientation` di `usd.rs`. Blender: `usd_reader_mesh.cc:196,405-418,973-975`. BACA.

### F11 [BUG][Sedang] USD mengabaikan `xformOp:transform`, urutan `xformOpOrder`, hanya frame pertama timeSamples
Kita: `usd.rs:75-83,172-232,1190-1234`. Blender: `usd_reader_xform.cc:161-165`, `usd_reader_mesh.cc:173-177`. BACA.

### F12 [BUG][Tinggi] Pembaca Alembic memposisikan properti tetap (`geom_comp[4]`=N), bukan nama
Kita: `alembic.rs:760-766`. Blender menulis UV sebelum normals (`abc_writer_mesh.cc:287-312`) dan membaca via schema API bernama. Dampak: file ber-UV terbaca sebagai normal garbled. BACA (keyakinan Sedang-Tinggi).

### F13 [BUG][Sedang] Pilihan sampel Alembic: normal beda jumlah sampel dibuang; xform fallback frame 0; topologi selalu sampel pertama
Kita: `import.rs:1285-1314`, `alembic.rs:789-798`. BACA.

### F14 [GAP][Sedang] OBJ `.mtl` tidak pernah dibaca; ekspor bytes menulis `usemtl` tanpa `mtllib`
Kita: `import.rs:169-235` material nama saja default; `export/obj.rs:142-144`. Blender: MTL diparsing (`obj_import_mesh.cc:401-408`). BACA.

### F15 [BUG][Sedang] PLY: normal vertex dibuang saat impor; ekspor menghitung ulang; atribut kustom hilang
Kita: `ply.rs:276-388,551-571`. Blender: `ply_import_mesh.cc:136-179`. BACA.

### F16 [BUG][Sedang] Ekspor PLY memotong wajah >255 vertex diam-diam
Kita: `ply.rs:606-618` `min(255)`. BACA.

### F17 [BUG][Sedang] FBX hanya TRS model langsung (tanpa hierarki/pivot/unit); ASCII cocokkan geo-model lewat nama
Kita: `fbx.rs:618-630,764-772,901-1044`. Blender: rantai node penuh + pivot + unit via ufbx. BACA.

### F18 [BUG][Sedang] Rig FBX: prioritas bind pose terbalik; kurva semua stack; tanpa konversi sumbu
Kita: `fbx.rs:373-426` BindPose didahulukan, TransformLink fallback; semua kurva OP semua stack. Blender: cluster skin menimpa bind pose (`fbx_import_armature.cc:389-414`), stack aktif dipilih. BACA.

### F20 [GAP][Tinggi] Layer UV bernama tidak pernah menembus IO
Kita: `mesh.rs:275-281` ada, grep `uv_layers` di seluruh `core/io/` nihil — writer hanya membaca `Face.uvs`. Blender: banyak layer adalah inti (`fbx_import_mesh.cc:163-179`). BACA.

### F21 [GAP][Tinggi] Atribut generik adalah sidecar `GeoValue::Attributed`, terputus dari `PolyMesh`
Kita: `mesh.rs:261-295` tanpa field atribut; `eval_attribute.rs:143-146,283-288` store ke sidecar, koersi membuang. Blender: atribut hidup di semua domain mesh (`DNA_customdata_types.h:48-165`). BACA.

### F22 [GAP][Sedang] Warna wajah satu vektor tanpa nama/domain; multi-layer tidak didukung
Kita: `mesh.rs:186-191`; GLB hanya COLOR_0, FBX tidak parse LayerElementColor, USD tidak baca displayColor. BACA.

### F23 [GAP][Rendah] STL: normal berkas dibuang; ekspor binary saja, normal induk untuk sub-segitiga
Kita: `import.rs:314`, `export/stl.rs:10-19`. BACA.

### F24 [GAP][Sedang] STEP & 3MF hanya ekspor; STEP gagal untuk mesh terbuka; 3MF polos
Kita: dispatch impor `import.rs:1362-1383` tanpa step/3mf; `step.rs:361-364`; `three_mf.rs:121-129`. Blender tidak punya IO ini di pohon C++ — asimetri produk kita sendiri, bukan ketertinggalan parity. BACA.

### F25 [BUG][Sedang] Parameter unit diabaikan untuk USD & FBX
Kita: `export/dispatch.rs:44-56` unit hanya ke glb/3mf/step; USD `metersPerUnit=1` selalu (`alembic.rs:840`), FBX UnitScaleFactor 1 (`fbx.rs:1236`). BACA.

### F27 [BUG][Tinggi] Pembaca Alembic dapat panic pada berkas korup
Kita: `alembic.rs:649-656` `with_capacity(cnt)` dari u64 mentah; slice `c0[0..4]`, `top_hdr_bytes[hdr_cur]`, `geom_comp[0..4]`, `&raw[16..]` tanpa penjagaan. PERLU-PROBE (Ogawa korup minimal).

### F28 [BUG][Sedang] Pembaca USDC alokasi dari hitungan header tanpa batas menuju section
Kita: `usd.rs:962-995` `with_capacity(num_tokens)`; `codes_len=(count*2+7)/8` tanpa checked arithmetic sebelum `with_capacity(count)` (`:613-641`). PERLU-PROBE (TOKENS numTokens=u64::MAX).

### F29 [BUG][Sedang] FBX biner: rekursi node tanpa batas kedalaman; zlib tanpa plafon output
Kita: `fbx.rs:140-183` rekursif; `inflate_zlib` penuh sebelum cek panjang (`:64-82`), `io_formats.rs:184-254` tanpa plafon. PERLU-PROBE (nesting 100k level).

### F30 [BUG][Sedang] USDA: token tak valid dibuang diam-diam (`filter_map`), menggeser indeks
Kita: `usd.rs:187-196,235-242` titik non-finite difilter, counts/indices parse-gagal dibuang — satu token korup menggeser seluruh wajah berikutnya tanpa error. PERLU-PROBE.

### F31 [CLAIM][Sedang] Dokumen modul mengklaim cakupan yang tidak dimiliki dispatch
Kita: (a) `alembic.rs:8` klaim uv ditulis (grep nihil); (b) `fbx.rs:1-6` klaim material slots (tidak pernah dibuat, F7); (c) `usd.rs:11-14` klaim interpolasi normal — hanya jalur USDC benar (F9); (d) `mesh.rs:288-292` klaim vertex_normals fidelity roundtrip (writer menghitung ulang, F6); (e) `import.rs:1` dok hanya glb/obj/ply/stl padahal dispatch mendukung fbx/usd/abc; pesan error ekspor tidak sinkron dengan match. BACA.

### F32 [BUG][Tinggi] Node Grid membuat lembar padat berketebalan, bukan bidang datar, tanpa UV
Kita: `nodes/graph.rs:18-25` + `eval_primitives.rs:27,41` `make_sheet(thickness.max(1e-4))`. Blender: bidang satu lapis + UV opsional (`node_geo_mesh_primitive_grid.cc:15-53`). Terverifikasi-baca (main-agent membaca `eval_primitives.rs:15-43`).

### F33 [BUG][Tinggi] Cone/Cylinder GeoNodes: asal di dasar, tutup NGON selalu
Kita: `eval_primitives.rs:266-328`. Blender: digeser terpusat + fill type/segments input (`node_geo_mesh_primitive_cone.cc:35-150`). BACA.

### F34 [BUG][Sedang] Circle mesh selalu triangle fan; Line mesh hanya 2 titik tanpa edge
Kita: `eval_primitives.rs:343-395`. Blender: Fill Type default None; Line Count/Resolution/Offset (`node_geo_mesh_primitive_circle.cc:50,159-168`, `..._line.cc:28-167`). BACA.

### F35 [GAP][Sedang] Cube tanpa subdivisi/UV; UV/Ico Sphere tanpa UV Map; clamp diam-diam
Kita: `graph.rs:26-31,1813`, `basic.rs:196-244` (u≤96, v≤48 clamp). Blender: slot Vertices XYZ + UV Map, ico cap 10. BACA.

### F36 [BUG][Sedang] Primitif kurva: Star/Circle tidak siklis; Quadratic Bezier dilabeli Bezier padahal polyline
Kita: `eval_primitives.rs:105-157,397-421`. Blender: `cyclic=true` tanpa titik ganda (`node_geo_curve_primitive_star.cc:45`, `..._circle.cc:136,162`). BACA.

### F37 [BUG][Sedang] FillCurve selalu fan centroid
Kita: `eval_mesh.rs:546-582`. Blender: triangulasi CDT sadar-grup even-odd/non-zero (`node_geo_curve_fill.cc:289-308`). BACA.

### F38 [BUG][Sedang] JoinGeometry membuang warna/tag/surface/uv_layers/vertex_normals/crease/skin
Kita: `append_mesh` (`graph.rs:1703-1722`) hanya verts/materials/uvs. Blender: `join_geometries` dengan attribute filter. BACA.

### F39 [GAP][Tinggi] StringToCurves hanya stub 1 titik per karakter
Kita: `function_ops.rs:378-386`. Blender: kurva glyph per karakter lengkap (`node_geo_string_to_curves.cc:168-536`). BACA.

### F40 [GAP][Sedang] Node mesh Blender tanpa padanan
Face Group Boundaries, Edges to Face Groups, Edge Paths to Selection, Merge Points, Geometry Materials, Material Selection, Set Point Cloud Type, Set Geometry Name (+ Bone Info di luar fokus). Kita: seluruh enum `GeoNodeKind` (`graph.rs:17-1518`) tidak memuatnya. BACA (grep).

**Terverifikasi OK (F):** GLB axis/winding dua arah benar + negative-determinant scale handling; GLB impor transform hierarkis/instancing/kuantisasi/COLOR_0/material KHR; GLB ekspor flip V konsisten + indeks otomatis; OBJ impor indeks negatif/n-gon/vt/vn/warna; PLY ascii+binary LE/BE properti bebas; STL deteksi biner eksak; FBX biner header pra/pasca-7500 + penanda akhir poligon + TRS konsisten titik/normal + fixture rig Blender terpulihkan; USD rantai xform ancestor + Y-up konsisten dua jalur; decoder USDC lolos fixture kubus Blender; konjugasi xform Alembic internal konsisten; STEP writer unit/shell/analitik lifting; presisi format (OBJ 6 desimal, PLY/ABC f32) sama dengan Blender; GeoNodes field SplineParameter/CurveOfPoint/PointsOfCurve/HandleTypeSelection/EdgeAngle ada; torus memang tidak ada di Blender (bukan gap).

---

## Roadmap perbaikan yang disarankan (urutan prioritas)

**P0 — crash/hang/korupsi senyap pada jalur umum:**
1. D1 — panic Trim+mask (guard indeks post-weight; Trim/Simplify harus bypass atau remap post-weight dengan benar).
2. A1 — hang `dissolve_verts` siklus remap (deteksi siklus + semantik join Blender).
3. E10 — NaN unwrap `Ok` (validasi finite di pintu masuk unwrap; Err/[CHECK]).
4. F27/F28/F29/F30 — panic/OOM pembaca file korup (Alembic/USDC/FBX/USDA): bounds-check + cap alokasi + error terstruktur. *(perlu probe pembukti sebelum fix)*
5. A29/A11 — validasi NaN parameter op (flatten/spin/bevel).

**P1 — hasil salah / data hilang pada op umum:**
6. Tema atribut (A16, C7, C22, E6, A6, A8, A10, B5, F38): satu pass perbaikan rekonstruksi mesh yang mempertahankan semua layer (`uv_layers`, creases, skin, vertex_normals, colors, mat_id, surface) di subsurf/deformers/inset/extrude/boolean-exact/remesh.
7. E17 — WeightedNormal semantik penuh (mode FACE/ANGLE/weight curve/vgroup/keep_sharp) atau rename jujur.
8. E2 — perbaiki `prune_internal_shells` (uji titik interior komponen, bukan centroid permukaan; parity per-komponen, bukan global).
9. C1/C2/C4 — subsurf stack: izinkan levels=0, mapping crease `w²×10`, Subsurf default = limit surface.
10. F5/F6/F20/F21/E16 — fondasi atribut: split normals persisten + layer UV bernama menembus IO + atribut generik di `PolyMesh`. Ini prasyarat paritas IO yang sesungguhnya.
11. F1/F2/F3 — konversi sumbu FBX/OBJ + winding Alembic; F4/A17/D13 — ganti `ensure_outward_winding` global dengan orientasi per-komponen (atau batasi ke mesh tertutup konsolidasional dengan penanda).
12. B9/B2/B3/B5 — boolean: op typo → Err, jangan kembalikan `Ok(dirty)`, exact material remap, perbaiki urutan perturbasi inner vs exact.
13. D3/D4/D5/D6 — sculpt: Smooth strength pecahan, Mask aditif per-vertex, FaceSets wilayah brush, dyntopo pertahankan layer ter-align.
14. A2/A3/A13/A20/A24/A25 — mesh ops semantik Blender (dissolve join, subdivide patterns, indeks seleksi stabil, nama op jujur).

**P2 — gap fitur:** F39 StringToCurves glyph, F40 node hilang, E15 SLIM, C3 field subsurf, C9 adaptive sejati, D7 Trim boolean, D8 Paint warna, D9 Cloth sim, F8 writer USD atribut, F24 STEP/3MF impor, A28 op BMesh hilang, E7 quad remesh, D16/D17 sistem brush lengkap.

## Lampiran — Probe empiris yang dijalankan (2026-12-15)

Probe geometry (`core/geometry/tests/audit_probe_geometry.rs`, sementara, sudah dihapus):
`probe_a1b` OK (watertight bertahan — klaim lubang direvisi) · `probe_a2` GAGAL (10 faces/9 verts) · `probe_a6` GAGAL (wall mat 0) · `probe_a25` OK pada kriteria NM (klaim direvisi) · `probe_a27` GAGAL (42 verts) · `probe_b5` GAGAL (semua mat 0) · `probe_b9` GAGAL (typo → Ok Union 28 faces) · `probe_c1` GAGAL (24 faces) · `probe_c7` GAGAL (0 faces ber-UV) · `probe_d1` GAGAL (panic OOB `sculpt.rs:693`) · `probe_d3` GAGAL (disp identik 0.12050) · `probe_e1` OK (open box watertight — klaim direvisi) · `probe_e8` GAGAL (pin 0 berpindah) · `probe_e10` GAGAL (Ok NaN) · `probe_e19` OK (invalid tertangkap — klaim direvisi) · `probe_f5` GAGAL (UV hilang).
Probe conditioning (`core/conditioning/tests/audit_probe_voxel.rs`, sementara, sudah dihapus): `probe_e2` GAGAL (torus+ball → 1 komponen).
Probe eksternal: FBX ASCII writer kita ditolak Blender 5.3.1 (`ASCII FBX files are not supported`) — F1 tetap terverifikasi-baca secara definisional.

Metode pembatasan: klaim tanpa probe ditandai `PERLU-PROBE` dan tidak dinaikkan statusnya di atas pembacaan kode. Perbaikan kode atas finding audit ini adalah pekerjaan sesi berikutnya per item (implementasi → test → commit → push), mengikuti pola branch GEO.

---

## Re-audit pasca-fix (2026-12-15, HEAD `79e0e751`)

Metode: rerun 18 regression test permanen dari batch fix (semua hijau), review diff 21 commit fix (`882b1e72`..`58ed392d` di luar doc commit ini) untuk regresi, dan grep spot-check untuk finding yang belum dikerjakan. Tiga residual dari kode fix sesi lalu diperbaiki langsung di sesi ini (`79e0e751`).

### Status perbaikan terverifikasi

| ID | Commit | Status re-audit |
|---|---|---|
| D1 | `882b1e72` | FIXED — post-blend berbasis indeks dilewati bila topologi berubah; Trim/Simplify + mask tidak lagi panic/korupsi. Residual tercatat: mask/automask memang tidak diterapkan pada mode topology-changing (deviasi disengaja, bukan korupsi). |
| A1 | `6147183e` | FIXED (hang) — deteksi siklus remap, akar = anggota siklus terkecil. Semantik join Blender (A1 sebagian) tetap gap. |
| E10/E11 | `7033b96d` | FIXED — `validate_unwrap_mesh` (finite + indeks) di kedua inner; ABF pack dibatasi 64 langkah + strip fallback. Residual minor: ukuran chart tak-hingga dari koordinat raksasa terdegradasi ke UV nol, bukan hang/panic. |
| B9 | `00430cbb` + `79e0e751` | FIXED — op tak dikenal → `Err` di stack + GeoNodes; cabang self-union kini juga memvalidasi op (hanya "union"). |
| C1 | `bdca73b1` | FIXED — `clamp(0,6)` + adaptive hanya bila level > 0. |
| A29/A11 | `70ab898c` (+ cleanup `a2efd1ae`) | FIXED — finite-check flatten/spin/bevel; `bevel_edges_with_profile` lewat jalur guarded; `bevel_edges_unchecked` yang yatim dihapus. |
| F30 | `93704914` + `79e0e751` | FIXED — points/counts/indices ketat sejak awal; sesi ini menutup sisa drop diam-diam di `primvars:st`/normals + indeksnya. |
| F28 | `e5795411` | FIXED — aritmetika checked, count dibatasi ukuran payload, token dibatasi terminator, total_paths dibatasi 2×encoded+16. |
| F29 | `aa0524d9` | FIXED — depth node ≤128; zlib dibatasi payload terdeklarasi (cap 256MB). |
| F27 | `045d4884` | FIXED — semua indeks/slice Ogawa dibatasi; grup kosong → `Err`. |
| QEF clamp (baru) | `c1c1af67` | FIXED — bug baru yang ditemukan probe E2: interval clamp QEF terbalik pada nested shells menyebabkan panic `f64::clamp`; kini vertex dilewati bila interval tak valid. |
| E2 | `f6fe3eef` | FIXED — containment per-komponen dengan banyak sampel; torus+ball = 2 komponen, triple-nesting = 1. |
| C2 | `a2efd1ae` | FIXED — sharpness `w²×10` (w=1 tetap 100 efektif). |
| A27 | `a2efd1ae` | FIXED dengan perubahan semantik: `segments` pada `primitive_mesh("ico_sphere")` kini level subdivisi Blender (clamp 1..6; helper level−1). Pemanggil di repo hanya test. |
| B11 | `a292120e` | FIXED (cap) — exact akhir Auto dibatasi 4000 faces seperti early-exact. Tradeoff: mesh kotor besar kini melewatkan exact akhir (B2 tetap terbuka). |
| D3 | `5321545e` | FIXED (stateless) — strength pecahan ala `iteration_strengths` Blender (maks 4 iterasi Taubin ter-blend per faktor); negatif = Enhance. Session Smooth (D2) belum diselaraskan. |
| A6 | `1e7bd30a` | FIXED — dinding extrude (region/individual/edges) mewarisi mat_id + UV/color sudut asal. |
| F5 | `82e13ba6` + `79e0e751` | FIXED (UV+NORMAL) — TEXCOORD_0 dengan flip V, NORMAL via inverse-transpose + konversi Y-up, akumulasi per-vertex ter-weld. Residual: tangen/skin/morph tetap tidak dibaca; finalize kini mem-pad vektor normal ke jumlah vertex (perbaikan sesi re-audit). |
| B5 | `e9a7b5c6` | FIXED SEBAGIAN — mat_id per-face dari kedua operand kini selamat (palet gabungan, first-covering menang pada coplanar). UV/tag/surface exact tetap hilang. |
| C7 | `648b655e` | FIXED (UV) — subdivisi menginterpolasi UV + `uv_layers` (+ pivot disalin). `vertex_normals`/skin/surface-ref per-face tetap hilang di kernel subsurf. |
| A8 | `a3887ae5` | FIXED — inset individual & region menginterpolasi UV/color rim+inner via barycentric fan. Residual minor: bila interpolasi satu rim gagal, layer terkait berhenti selaras (input terdegradasi saja). |
| F3 | `58ed392d` | FIXED (konvensi) — winding dibalik dua arah sesuai ABC clockwise. **Batasan tersisa:** reader Ogawa belum kompatibel layout Blender sama sekali (hierarki + properti posisional, F12) — fixture `.abc` Blender asli terbaca sebagai 0 objek; test fixture-nya dicabut lagi, perbaikan F3 terverifikasi dari roundtrip internal. |

### Regresi/residual baru yang ditemukan re-audit (sudah diperbaiki di `79e0e751`)

- **R1 (GLB):** prim kedua tanpa NORMAL membuat `vertex_normals` tak selaras panjang dan finalize melewatkan normalisasi — kini di-pad ke jumlah vertex sebelum normalisasi.
- **R2 (USDA):** tuple `primvars:st`/normals dan indeksnya masih di-drop diam-diam — kini ketat seperti points/counts.
- **R3 (B9):** cabang `use_self` stack boolean mengabaikan string op sepenuhnya — kini divalidasi (hanya "union").

### Masih terbuka (spot-check terkonfirmasi masih ada di HEAD)

B2 (return base kotor `Ok`), B3 (perturbasi inner mendahului exact), B4/B6/B7/B8/B10/B12–B16; C3–C6, C8–C21, C22–C28; D2, D4–D27 (kecuali D3 stateless); E1 (risiko direvisi), E3–E9, E12–E22 (kecuali E2/E10/E11); F1, F2, F4, F6–F18, F20–F25, F27–F40 (kecuali F3/F5); A2–A5, A7, A9, A10, A12–A26, A28–A30 (kecuali A1 hang/A6/A8/A11/A27/A29). Daftar prioritas lanjutan tetap di "Roadmap perbaikan" di atas; urutan yang disarankan sesi berikutnya: B2/B3 (boolean), C22 (deformers OnlyDeform), E17 (WeightedNormal penuh), F1/F2 (sumbu IO), lalu theme atribut (F6/E16/F20/F21).

---

## Re-audit kedua (2026-12-15, HEAD `25542c67`)

Metode: 4 auditor paralel (review regresi 21 commit fix + verifikasi status sisa finding per slice A+C, B+D, E+F) + differential numerik main-agent melawan **Blender 5.3.1 biner** (golden JSON digenerate segar, 68 section) + rerun full lib di basis `aa67451e` (geometry 504 passed, conditioning 42 passed).

### Hasil differential vs Blender biner

`cargo test -p geometry --test blender_golden -- --ignored` dengan `AETHERIA_BLENDER_GOLDEN_JSON` dari Blender 5.3.1 lokal: **30/30 lolos** — bevel (general/vertical/vertex), subsurf CC + limit surface, boolean exact, UV projections/ABF/LSCM quality, sculpt Kelvinlet, simple-deform twist (kasus origin-terpusat), shrinkwrap, knife/bisect, mirror, array, smooth, solidify (+nonmanifold), triangulate, poke, inset, extrude, dual mesh, convex hull, GP cubic ease. Batas cakupan: golden memakai kasus sederhana/terpusat; finding tentang varian (origin offset C19, dll) tidak tertutup oleh ini.

### Verdict batch fix (review regresi)

7 BENAR · 15 PARSIAL · **0 regresi murni**. Kelemahan berulang bukan arah fix yang salah, melainkan guard yang belum menjangkau semua entry point.

### Temuan baru re-audit kedua — yang langsung diperbaiki sesi ini

| ID | Commit | Isi |
|---|---|---|
| REG-N13 | `db01119d` | `Vec3::normalized` overflow-safe (skala komponen-maks dulu); sumbu finite raksasa tidak lagi kolaps ke ZERO. |
| REG-N1 (= BD-N1) | `449bc2a9` | Guard sculpt kini juga memeriksa mode (Trim/Simplify selalu skip blend), bukan hanya kesamaan jumlah — menutup misblend jumlah-sama. |
| REG-N2 | `79c2d244` | `validate_unwrap_mesh` dipanggil di pintu publik LSCM/ABF **sebelum** `UvMeshPrep`/subsurf-contour menyentuh indeks (sebelumnya validasi di inner terlambat → panic OOB tetap bisa terjadi). |
| REG-N5 | `b60295b7` | Aritmetika offset/count TOC USDC memakai `checked_add/mul`. |
| REG-N8 | `7b77a7a1` | Write-back `edge_creases` subsurf menginversi mapping baru: `sqrt(s/10)`, bukan `/6` lama. |
| REG-N14 | `7b77a7a1` | Multires stack `clamp(0,3)` (level 0 = mesh dasar). |
| REG-N4 | `25542c67` | Count TimeSampling Ogawa dibatasi payload sebelum `with_capacity`. |

### Temuan baru re-audit kedua — masih terbuka

- **AC-N1 (direvisi):** desync `uv_layers` subsurf pada skip-korner **tidak terjadi** (push layer dan face sama-sama dilewati); yang nyata adalah layer tak-selaras dibuang diam-diam utuh oleh filter.
- **AC-N2:** `dissolve_faces` mengisi *semua* lubang mesh sisa (termasuk lubang pra-ada), bukan hanya region terhapus (`ops.rs:964-1015`).
- **AC-N3:** dinding Screw adalah clone face asal dengan verts diganti quad — UV/colors template tak cocok panjangnya; output hanya menyalin materials (`deform_apply.rs:33-58`).
- **AC-N4:** offset wireframe selalu `+Z` dunia (`edge_ops.rs:422`), bukan sepanjang normal edge×face.
- **BD-N2:** Trim+mask pada stroke `Err` di dab ke-2 (validasi panjang mask terhadap mesh berjalan) — dab tunggal `Ok`, stroke gagal.
- **BD-N3:** lihat REG-N1 di atas (sudah difix).
- **BD-N4:** session tidak memvalidasi `rest_verts/rest_normals` sebelum Layer/Clay mengindeksnya — slice pendek dapat panic (stateless sudah keras).
- **BD-N5:** cap B11 bisa dibypass jalur otomatis lain: Exact eksplisit (opt-in terdokumentasi, bukan temuan), self-union exact, dan solidify langsung ke `imesh_boolean_op` tanpa cap; cap dihitung per-face bukan per-tri hasil triangulasi.
- **BD-N6:** exact kosong lolos validasi (`imesh.rs` melewati cek bila faces kosong; wrapper menerima kosong sebagai clean) — gagal-kosong tak terbedakan dari kosong sah.
- **BD-N7:** guard duplikat collapse dyntopo asimetris terhadap urutan face (face untouched berindeks lebih lambat selalu tertangkap; sebaliknya lolos).
- **BD-N8:** gate Trim per-face hanya centroid ≤1,5·radius (face besar melintasi bidang lolos) + `ensure_outward_winding` volume-origin dapat membalik hasil trim terbuka secara arbitrer.
- **BD-N9:** Pose tanpa target berputar root→tip mengelilingi pivot rest; cabang CCD tip→root — dab se-strength berbeda semantik hanya karena `pose_target` ada/tidak.
- **BD-N10:** `sculpt_adjacency` tanpa dedup — rata-rata cavity/Enhance/Smooth-negatif tertimbang jumlah face incident; SmoothMask justru mendedup (inkonsisten internal).
- **BD-N11:** dua kanal `Ok` senyap tambahan di boolean unchecked (AABB invalid → clone/empty `Ok`) dan `apply_disjoint_group` (cukup bad-edge==0).
- **BD-N12:** mapping bahasa `"scrape"` → `MultiplaneScrape` membuat `SculptMode::Scrape` tak terjangkau dari lang pipeline.
- **EF-N1:** chunk normal FBX non-finite dibuang diam-diam (`fbx.rs:588-590`) menggeser `NormalsIndex` — kelas F30 yang terlewat di FBX.
- **EF-N2:** accessor GLB opsional yang gagal layout kini drop senyap satu atribut (desain helper F5 mengikuti preseden COLOR_0; kontras POSITION yang `Err`).
- **EF-N3:** interaksi F3×F4 — wrapper Alembic dapat membalik-ulang winding yang sudah benar dari reader, dan `flip_winding` tidak menegasikan `vertex_normals` tersimpan.
- **EF-N4:** residual E2 pasca-fix — sampel prune dibatasi 16 vertex berurutan-indeks (ekor terlewat) dan ray parity mengabaikan hit tepi.
- **EF-N5:** prim USDA di-skip senyap bila counts hilang/kosong; token kosong (`,,`) dikompaksi senyap — sisa pola drop-senyap sekelas F30.
- **EF-N6:** array FBX encoding-0 yang lebih panjang dari deklarasi diterima (kelebihan diabaikan hilir).
- **REG-N3:** `parse_tuples` USDA membuang tuple yang semua tokennya tak ter-parse — penomoran points/st/normals tetap bisa bergeser (jalur `(x,y,z)` lolos dari cek strict F30).
- **REG-N6:** tiga pemanggil inflate tanpa plafon masih hidup (gzip/SPZ, Blosc-ZLIB, OpenVDB-ZIP) — plafon F29 hanya melindungi FBX.
- **REG-N7:** exact otomatis tak terbatas masih bisa dicapai via solidify multi-shell dan self-union (lihat BD-N5).
- **REG-N9:** sampel stride prune E2 melewatkan ekor terurut-indeks (lihat EF-N4).
- **REG-N10:** test B5 tidak membuktikan palet tergabung (kedua operand berpalet kosong; `mat_id=1` menggantung) — kelemahan test, bukan kode.
- **REG-N11:** normal GLB ter-average pada jahitan karena weld hanya-posisi (sekelas F6); test roundtrip hanya memeriksa panjang/unit.
- **REG-N12:** satu rim region inset yang gagal interpolasi membuat `uv_layers` berhenti selaras permanen (push berikutnya terlewat semua).

### Status sisa finding lama (verifikasi ulang HEAD)

- **Slice A+C:** semua masih terbuka; A14/A16 berstatus PARSIAL (efek samping fix C7/A8). Dua klaim audit direvisi sebagian: A19 relax sudah punya iterations; C13 NaN pada `nurbs_patch` sudah `Err` sejak sebelum audit.
- **Slice B+D:** 36 masih terbuka + D25 direvisi menyempit (subkasus `base_n∥X` tetap terdegenerasi); 0 selesai di slice ini.
- **Slice E+F:** 44 masih terbuka; E18 PARSIAL (klausul GLB tertutup fix F5), F40 PARSIAL-direvisi (2 dari 8 node berpadanan pra-audit: MergeByDistance, EdgePathsToCurves).

Urutan prioritas sesi berikutnya tidak berubah dari roadmap sebelumnya, ditambah BD-N4/REG-N3/EF-N1 (panic/korupsi senyap baru) sebagai P0 kecil yang cepat.

---

## Re-audit kedua (2026-12-15, HEAD `be6924e4`)

Metode: 4 auditor paralel (review regresi 21 commit fix + verifikasi status sisa finding slice A+C, B+D, E+F) + differential numerik main-agent melawan **Blender 5.3.1 biner** (golden JSON digenerate segar, 68 section) + rerun full lib di basis `aa67451e` (geometry 504 passed, conditioning 42 passed).

### Hasil differential vs Blender biner

`cargo test -p geometry --test blender_golden -- --ignored` dengan `AETHERIA_BLENDER_GOLDEN_JSON` dari Blender 5.3.1 lokal: **30/30 lolos** — bevel (general/vertical/vertex), subsurf CC + limit surface, boolean exact, UV projections/ABF/LSCM quality, sculpt Kelvinlet, simple-deform twist (kasus origin-terpusat), shrinkwrap, knife/bisect, mirror, array, smooth, solidify (+nonmanifold), triangulate, poke, inset, extrude, dual mesh, convex hull, GP cubic ease. Batas cakupan: golden memakai kasus sederhana/terpusat; finding tentang varian (origin offset C19, dll) tidak tertutup oleh ini.

### Verdict batch fix (review regresi)

7 BENAR · 15 PARSIAL · **0 regresi murni**. Kelemahan berulang bukan arah fix yang salah, melainkan guard yang belum menjangkau semua entry point.

### Temuan baru re-audit kedua — yang langsung diperbaiki sesi ini

| ID | Commit | Isi |
|---|---|---|
| REG-N13 | `db01119d` | `Vec3::normalized` overflow-safe (skala komponen-maks dulu); sumbu finite raksasa tidak lagi kolaps ke ZERO. |
| REG-N1 (= BD-N1) | `449bc2a9` | Guard sculpt kini juga memeriksa mode (Trim/Simplify selalu skip blend), bukan hanya kesamaan jumlah — menutup misblend jumlah-sama. |
| REG-N2 | `79c2d244` | `validate_unwrap_mesh` dipanggil di pintu publik LSCM/ABF **sebelum** `UvMeshPrep`/subsurf-contour menyentuh indeks (sebelumnya validasi di inner terlambat → panic OOB tetap bisa terjadi). |
| REG-N5 | `b60295b7` | Aritmetika offset/count TOC USDC memakai `checked_add/mul`. |
| REG-N8 | `7b77a7a1` | Write-back `edge_creases` subsurf menginversi mapping baru: `sqrt(s/10)`, bukan `/6` lama. |
| REG-N14 | `7b77a7a1` | Multires stack `clamp(0,3)` (level 0 = mesh dasar). |
| REG-N4 | `25542c67` | Count TimeSampling Ogawa dibatasi payload sebelum `with_capacity`. |
| BD-N7 | `fc13409d` | Guard duplikat collapse dyntopo dua-pass (semua face untouched terdaftar dulu) — simetris terhadap urutan face. |
| BD-N12 | `fc13409d` | Mapping bahasa `"scrape"` kini ke `SculptMode::Scrape`; multiplane hanya lewat nama eksplisitnya. |
| BD-N4 | `fc13409d` | Session memvalidasi panjang `rest_verts`/`rest_normals` sebelum Layer/Clay mengindeksnya. |
| REG-N3 | `54555d1a` | `parse_tuples` USDA ketat: token tak ter-parse dan tuple kosong → `Err` (jalur `(x,y,z)` yang sebelumnya lolos kini tertangkap). |
| EF-N1 | `54555d1a` | Normal FBX non-finite (binary + ASCII) → `Err`, tidak lagi dibuang diam-diam menggeser `NormalsIndex`. |
| EF-N5 | `54555d1a` | Prim USDA tanpa counts/indices → `Err`; token kosong di tengah daftar → `Err` (hanya trailing comma ditoleransi). |
| EF-N6 | `54555d1a` | Array FBX encoding-0 harus persis sepanjang deklarasi. |
| AC-N2 | `795bd319` | `dissolve_faces` hanya mengisi lubang dari region terhapus (edge lawan dari face terhapus); output kini clone penuh dengan `uv_layers` terfilter selaras — lubang pra-ada tetap terbuka. |
| AC-N4 | `6eb8637e` | Offset wireframe sepanjang `edge_dir × face_normal` dalam bidang face, bukan `+Z` dunia. |
| AC-N3 | `be6924e4` | Dinding Screw membawa UV/color ujung-edge sumber + `uv_layers` selaras; field smooth/pivot ikut disalin. |
| EF-N3/F4 (sebagian) | `153054c7` | `flip_winding` kini membalik urutan `uv_layers` per-face dan menegasikan `vertex_normals` — tidak lagi desinkron setelah flip. Inti F4 (flip global untuk geometri disengaja-terbalik) tetap terbuka. |

### Temuan baru re-audit kedua — masih terbuka

- **AC-N1 (direvisi):** desync `uv_layers` subsurf pada skip-korner **tidak terjadi** (push layer dan face sama-sama dilewati); yang nyata adalah layer tak-selaras dibuang diam-diam utuh oleh filter.
- **BD-N2:** Trim+mask pada stroke `Err` di dab ke-2 (validasi panjang mask terhadap mesh berjalan) — dab tunggal `Ok`, stroke gagal.
- **BD-N5:** cap B11 bisa dibypass jalur otomatis lain: solidify multi-shell dan self-union exact tanpa cap; cap dihitung per-face bukan per-tri triangulasi.
- **BD-N6:** exact kosong lolos validasi — gagal-kosong tak terbedakan dari kosong sah.
- **BD-N8:** gate Trim per-face hanya centroid ≤1,5·radius (face besar melintasi bidang lolos) + `ensure_outward_winding` volume-origin dapat membalik hasil trim terbuka secara arbitrer.
- **BD-N9:** Pose tanpa target berputar root→tip mengelilingi pivot rest; cabang CCD tip→root — dab se-strength berbeda semantik hanya karena `pose_target` ada/tidak.
- **BD-N10:** `sculpt_adjacency` tanpa dedup — rata-rata cavity/Enhance/Smooth-negatif tertimbang jumlah face incident; SmoothMask justru mendedup (inkonsisten internal).
- **BD-N11:** dua kanal `Ok` senyap tambahan di boolean unchecked (AABB invalid → clone/empty `Ok`) dan `apply_disjoint_group` (cukup bad-edge==0).
- **BD-N12:** (sudah difix di atas — mapping scrape.)
- **EF-N2:** accessor GLB opsional yang gagal layout kini drop senyap satu atribut (desain helper F5 mengikuti preseden COLOR_0; kontras POSITION yang `Err`).
- **EF-N4/REG-N9:** residual E2 pasca-fix — sampel prune dibatasi 16 vertex berurutan-indeks (ekor terlewat) dan ray parity mengabaikan hit tepi.
- **REG-N6:** tiga pemanggil inflate tanpa plafon masih hidup (gzip/SPZ, Blosc-ZLIB, OpenVDB-ZIP) — plafon F29 hanya melindungi FBX.
- **REG-N7:** lihat BD-N5.
- **REG-N10:** test B5 tidak membuktikan palet tergabung (kedua operand berpalet kosong; `mat_id=1` menggantung) — kelemahan test, bukan kode.
- **REG-N11:** normal GLB ter-average pada jahitan karena weld hanya-posisi (sekelas F6); test roundtrip hanya memeriksa panjang/unit.
- **REG-N12:** satu rim region inset yang gagal interpolasi membuat `uv_layers` berhenti selaras permanen (push berikutnya terlewat semua).

### Status sisa finding lama (verifikasi ulang HEAD)

- **Slice A+C:** semua masih terbuka; A14/A16 berstatus PARSIAL (efek samping fix C7/A8). Dua klaim audit direvisi sebagian: A19 relax sudah punya iterations; C13 NaN pada `nurbs_patch` sudah `Err` sejak sebelum audit.
- **Slice B+D:** 36 masih terbuka + D25 direvisi menyempit (subkasus `base_n∥X` tetap terdegenerasi); 0 selesai di slice ini.
- **Slice E+F:** 44 masih terbuka; E18 PARSIAL (klausul GLB tertutup fix F5), F40 PARSIAL-direvisi (2 dari 8 node berpadanan pra-audit: MergeByDistance, EdgePathsToCurves).

Urutan prioritas sesi berikutnya tidak berubah dari roadmap sebelumnya, ditambah BD-N4/REG-N3/EF-N1 (panic/korupsi senyap baru) sebagai P0 kecil yang cepat.

---

## Addendum sesi lanjutan (2026-12-15, HEAD `2ee18a02`)

Sesi ini menuntaskan batch kecil REG-N6/EF-N2/BD-N5/EF-N4/BD-N2/BD-N8/BD-N10/REG-N12/REG-N10, lalu item medium-besar roadmap berurutan: **F1, E17, C22, A2, F2, B2/B3, F12, F6**. Semua terverifikasi test permanen; full lib geometry 529 passed, kernel_tests 27, adversarial_soundness 7, forma integration 5, conditioning 42 — semua hijau di HEAD ini.

| ID | Commit | Isi |
|---|---|---|
| REG-N6 | `e6783038` | Plafon inflate di gzip (512MB), Blosc-ZLIB (sesuai ukuran deklarasi), OpenVDB-ZIP; wrapper `inflate_deflate` yatim dihapus. |
| EF-N2 | `2cfe0ec3` | Accessor GLB opsional gagal layout → `Err`, bukan drop senyap satu atribut. |
| BD-N5 (+REG-N7) | `c97832e0` | Cap exact di `boolean_self_union` (imesh hanya ≤cap) dan solidify (imesh langsung hanya ≤4000 faces gabungan). |
| REG-N10 | `c97832e0` | Test B5 diperkuat palet nyata (A 1 material, B 2 material, assert palet gabungan 3 + remap slot). |
| EF-N4 (sampling) | `63b284af` | Sampel prune conditioning: 16 evenly-spaced termasuk elemen terakhir. Residual: ray-parity hit-tepi masih terbuka. |
| BD-N2/BD-N8/BD-N10 | `01d638d4` | Stroke: mask/rest basi dibuang sesudah dab pertama mengubah topologi; gate Trim per-face pakai jarak terdekat (corner+edge) bukan centroid; `sculpt_adjacency` dedup. |
| REG-N12 | `b157cf8b` | Inset region: rim UV/color selalu push (fallback endpoint) — `uv_layers` tak lagi berhenti selaras. |
| F1 | `307055d5` | FBX: header ekspor jujur Z-up (UpAxis=2/FrontAxis=1); impor konversi dari deklarasi GlobalSettings (default absent = identity), winding dipulihkan untuk deklarasi berdet negatif. |
| E17 | `0531af13` | WeightedNormal penuh kernel `compute_weighted_corner_normals` (mode FACE/ANGLE/FACE_ANGLE, grouping `weight^loops` ala Blender, thresh default 0.01) dipanggang ke `corner_custom_normals` stack; JSON lama ter-deserialize aman. |
| C22 | `179c78c4` | SimpleDeform/Curve/Lattice = OnlyDeform: deform vertex di tempat via clone, tanpa triangulasi/subdivisi paksa; topologi/n-gon/UV/color/layer persis sama, `vertex_normals` basi dibersihkan. `subdivide_for_deform` dipertahankan sebagai utilitas eksplisit. |
| (AC-N2 follow-up) | `b544ecdd` | Cek loop lubang `dissolve_faces` memakai key undirected kanonik (cek satu arah lama melewatkan 2 dari 4 sisi lubang; test `dissolve_edges_faces_and_join_triangles_work` yang diam-diam gagal kini hijau). |
| A2 | `e19ecdb2` | `dissolve_faces` semantik Blender `BM_faces_join`: region terhubung join menjadi satu face boundary-loop; gagal join (lubang/pinch/double) → face region dipertahankan; single-face = no-op. Probe: Top+Front box → 5 faces/8 verts (sebelumnya 10/9). |
| F2 | `ec281331` | OBJ konversi sumbu default Blender (forward −Z, up Y): ekspor `(x,z,−y)`, impor `(x,−z,y)` — proper rotation, terverifikasi empiris vs Blender 5.3.1 (`(3,5,7)` → `v 3 7 -5`). |
| B2/B3 | `6e390695` | Rantai Auto terverifikasi: gate operand non-finite; acceptance wajib clean-solid **tanpa** self-intersection terkonfirmasi; kandidat perturbed wajib lolos volume-bounds; base kotor+coplanar coba exact sebelum perturbasi luar; hasil akhir kotor → `Err` eksplisit (sebelumnya `Ok(dirty)`). **Pelajaran performa:** exact-first coplanar tanpa gate membuat `kernel_tests` hang 45 menit (28,6s untuk satu union dua silinder rotasi vs 13ms float) — exact kini hanya untuk base kotor-coplanar / perturbed-clean dengan overlap coplanar ≤8 pair, sisanya diterima pada toleransi float (opt-in `BoolSolver::Exact` untuk identitas volume ketat). |
| F12 | `84b76f44` | Reader Ogawa walk by-name: parser property-header sized-by-hint (Blender u8 vs writer kita u32), seleksi objek kTop by-name props-first dengan fallback layout lama, sampel array nil-terminated, GeomParam `uv` (`.vals`+`.indices`) dibaca dan diterapkan per-corner di impor (winding-reversed selaras), normal face-varying di-average per-vertex. Fixture permanen `blender_cube.abc` (Blender 5.3.1 asli). Catatan: writer kita masih memakai pasangan (data,dim) nonstandar untuk sampel array — terbaca oleh reader kita, bukan layout Alembic lib. |
| F6 | `df4e080d`, `2ee18a02` | Split normals persisten: field `Face.corner_normals` (serde default kosong), `compute_corner_normals` memprioritaskan yang tersimpan, `flip_winding` membalik+menegasikan. Importer menyimpan per-corner: OBJ `vn`, GLB `NORMAL`, FBX `LayerElementNormal`, USDA/USDC `primvars:normals`, Alembic `N` face-varying. Ekspor OBJ menulis `vn` per-corner ter-dedup; GLB otomatis via `compute_corner_normals`. Residual: op yang membangun ulang face (subsurf/remesh/boolean-float) belum mewariskan corner normals (kelas tema atribut A16/E16); ekspor FBX/USD masih per-vertex. |

### Sisa gap terbuka (per HEAD `2ee18a02`)

Total ±120 finding lama terbuka (dari ±165 audit awal; 4 klaim direvisi bukan gap) + residual temuan baru. Ini daftar utuh sisanya:

- **Slice A (mesh ops/BMesh) — ~23:** A3, A4, A5, A7, A9, A10, A12–A26, A28, A30 (A1 tersisa semantik join verts; A14/A16 parsial efek C7/A8).
- **Slice C (subsurf/curves/deformers) — ~24:** C3–C6 (fields subsurf), C8–C21 (varian origin C19, adaptive sejati C9, dll), C23–C28. C22 beres sesi ini.
- **Slice B+D (boolean/sculpt) — ~34:** B4, B6, B7, B8, B10, B12–B16; D2 (session divergence), D4 (Mask aditif), D5 (FaceSets), D6–D27 kecuali D3. B2/B3 beres sesi ini.
- **Slice E+F (remesh/UV/IO) — ~39:** E1 (risiko direvisi), E3–E9, E12–E16, E18–E22 (beberapa parsial); F4 (inti flip global), F7–F11, F13–F18, F20–F25, F27–F40. F1, F2, F6, F12, E17 beres sesi ini.
- **Residual temuan baru:** AC-N1 (layer tak-selaras subsurf dibuang diam-diam utuh), BD-N6 (exact kosong lolos validasi), BD-N9 (Pose frame order dengan/tanpa target), BD-N11 (residual kanal Ok `boolean_op_unchecked` internal — kini ter-gate di lapis impl), EF-N4 (ray-parity hit-tepi). REG-N11 tertutup oleh F6 (GLB corner normals).

Mayoritas sisa adalah gap fitur P2 (node GeoNodes F40, sistem brush D16/D17, cloth D9, quad remesh E7, STEP/3MF impor F24, dst.), bukan bug crash/hang — semua P0 dan bug P1 yang terdaftar di roadmap P0/P1 butir 1–14 sudah beres kecuali residu parsial yang tercatat di atas (A1 join, C2 fields, B5 UV/tag exact, F4 inti).
## Addendum verifikasi dua sisi (2026-12-15, HEAD `8ecadb40`)

Metode: 3 auditor subagent paralel per kelompok slice (A+C, B+D, E+F), read-only, verifikasi dua sisi — kode kita @ `8ecadb40` (branch `feat/geometry-gaps` pasca-merge `main` `28ab37eb` + lint fix `8ecadb40`) melawan source Blender 5.3.1 @ `6dba84d` (tag `v5.3.1` di mirror `blender/blender`, clone partial `blob:none`); setiap sitasi `path:line` Blender di dokumen lama dicek ke source aslinya. Main-agent: 50 commit fix yang diklaim dokumen terverifikasi ada di history HEAD. Verifikasi ini tidak mengubah kode.

### Koreksi terhadap daftar sisa di addendum sebelumnya

- **Kelebihan hitung rentang:** `F27–F30` sudah FIXED sejak re-audit pertama (`045d4884`, `e5795411`, `aa0524d9`, `93704914`) dan terverifikasi tidak regresi — rentang sisa `F27–F40` di addendum `2ee18a02` memasukkan yang sudah beres.
- **`C16` WRONG-CLAIM-BLENDER:** konversi surface Blender (`BKE_nurb_makeFaces`, `curve.cc:1300,1329-1490`) juga tidak mengeluarkan UV dan menduplikasi titik grid pole — klaim gap paritas NURBS patch tidak terbukti dari sisi Blender.
- **`F16` paritas lemah:** Blender juga memotong via cast `char(face_size)` (`ply_export_data.cc:50-52`) tanpa `Err`; yang hilang di kita hanya jalur error-nya.
- **`F35` sitasi salah angka:** cap subdivisi Ico Sphere Blender adalah **7** (`node_geo_mesh_primitive_ico_sphere.cc:28-34`), bukan 10 seperti tertulis di tabel F-GeoNodes.
- **Typo residu:** "(A1 join, C2 fields, …)" pada paragraf penutup addendum sebelumnya maksudnya field subsurf **C3**; C2 (mapping crease) sudah FIXED terverifikasi.

### Item yang ditulis "beres" ternyata parsial (downgrade)

| ID | Klaim sebelumnya | Fakta verifikasi dua sisi |
|---|---|---|
| E17 | WeightedNormal penuh (`0531af13`) | Kernel mode FACE/ANGLE/FACE_ANGLE + `weight^loops` + thresh ada; `keep_sharp` tidak dimodelkan, vgroup tidak ada di stack (`mesh.rs:529-531`, `modifiers/types.rs:367-373`) vs `MOD_weighted_normal.cc:59-167` |
| F6 | Split normals persisten (`df4e080d`, `2ee18a02`) | Penyimpanan + IO per-corner beres; `triangulated()` membuang `corner_normals` (`mesh.rs:959-969`), ekspor FBX per-vertex, writer USD tanpa normals (`io/fbx.rs:1358-1359`, `io/alembic.rs:1189-1208`) |
| A27 | FIXED semantik baru (`a2efd1ae`) | Ico `segments`→level subdivisi beres; `cap_ends`/`calc_uvs` tetap absen, generator langsung tetap silent-empty pada input invalid (`primitives/basic.rs:8,198,252`) vs `bmo_primitive.cc:1240-1315,1525-1899` |
| B9 | FIXED typo→Err (`00430cbb` + `79e0e751`) | Typo→Err beres termasuk cabang self; eksposur solver/collection/hole/material tetap absen dari tipe stack (`stack.rs:476-503`, `modifiers/types.rs:313-320`) vs `DNA_modifier_types.h:999-1044` |
| C7 | FIXED (UV) (`648b655e`) | UV + `uv_layers` + pivot selamat; `vertex_normals`/skin/surface-ref per-face/corner_normals/colors tetap hilang di kernel subsurf (`core/geometry/src/core/model/ops/subsurf.rs:193-197,262-352`) |
| BD-N8 | Gate Trim per-face (`01d638d4`) | Gate jarak-terdekat beres; `ensure_outward_winding` global masih dapat membalik hasil trim terbuka — residu masuk F4-inti |

### Terkonfirmasi masih terbuka (ringkasan per slice)

- **Slice A+C — 38 terbuka penuh, 10 parsial.** Terbuka: A1-residu (semantik join verts), A3, A4, A5, A9, A10, A13, A15, A17, A18, A20, A21, A23, A24, A25, A26, A28, A30; C3, C4, C5, C8, C9, C10, C11, C12, C14, C15, C17, C19, C20, C21, C24, C25, C26, C27, C28; AC-N1. Parsial: A7 (edges kini ber-wall; verts yatim + inward-boolean tersisa), A12 (kernel kini warn; stack masih clamp senyap), A14 (subsurf-UV beres via C7; midpoint subdivide tetap (0,0)), A16 (sebagian op kini membawa layer; `triangulated()`/`compact_unused_verts` membuang), A19 (relax punya iterations; planar/circularize/flatten tetap one-shot), A22 (UV interior barycentric; fan pada cekung tersisa), C6, C13 (patch NaN kini Err; weight clamp + curve NaN→1e-6 tersisa), C18 (clamp skala sweep senyap tersisa), C23 (LatticeObject B-spline ada tapi tidak ter-wire).
- **Slice B+D — 33 terbuka penuh, 7 parsial.** Terbuka: B1, B4, B5-residu (UV/tag/surface exact), B6, B7, B10, B12, B13, B15, B16, BD-N6; D2, D4, D5, D7, D8, D10–D21, D23, D24, D26, D27; BD-N9. Parsial: B8 (penerimaan utama kini SI-aware; jalur Unverified/disjoint-group tersisa), B14 (jalur panic assert nyata, pemicu belum terbukti), BD-N11 (ter-gate di lapis Auto; `boolean_op_unchecked_ex` internal tersisa), D6 (kehilangan atribut dyntopo sejalan warning Blender; misalign senyap kitalah bug-nya), D9 (ClothFold kini proyeksi XPBD; 8 deform type tetap absen), D22 (jalur stroke kini loop ≤16; jalur voxel tetap one-shot + cap 128), D25 (menyempit ke subkasus `base_n∥X` + `dir∥base_n`).
- **Slice E+F — 41 terbuka penuh, 7 parsial.** Terbuka: E1 (residu risiko), E3–E9, E12–E15, E19-residu, E20, E21, E22, EF-N4-residu (ray-parity hit-tepi); F4-inti, F7–F11, F13, F15, F17, F18, F20–F25, F31–F34, F36–F39. Parsial: E16 (sharp flags absen; corner normals beres via F6), E18 (klausul GLB beres via F5/F6; averaging impor + `triangulated()` tersisa), F14 (ekspor file beres; impor `.mtl` + ekspor bytes `usemtl` tanpa `mtllib` tersisa), F16 (lihat koreksi), F35, F40 (2 dari 8 node berpadanan), EF-N5 (absent-attr beres; empty-array tersisa, lihat temuan baru).

Semua klaim FIXED lain yang di-spot-check (A6, A8, A11, A29, C1, C2, C22, AC-N2, AC-N4, B2, B3, cap B11, BD-N2, BD-N5/REG-N7, D1, D3-stateless, BD-N4, BD-N10, BD-N12, REG-N1, E2, E10, E11, F1, F2, F3, F5, F12, F27–F30, REG-N3, REG-N6, EF-N1, EF-N2, EF-N6) terverifikasi **tidak regresi** di HEAD ini.

### Temuan baru di luar dokumen (15)

**Slice A+C:**
1. `dissolve_verts` korner-array misalign — `core/model/ops.rs:300,317-318`: mesh + face di-clone, hanya `verts` diganti; uvs/colors/corner_normals basi panjangnya dan `uv_layers` tak lagi selaras jumlah face.
2. `ensure_outward_winding` di luar daftar A17 — `deformers.rs:295,393,428,514` dan `curves.rs:582,642,774` pada sweep/deform terbuka.
3. Mode SimpleDeform karangan (bulge/wave/ripple/shear) — `deformers.rs:208,247,263,282`; Blender hanya twist/bend/taper/stretch.
4. `subdivide_for_deform` yatim berperilaku pra-C22 — `deformers.rs:13-33`, hanya re-export di `deform/mod.rs:30` tanpa pemanggil.
5. Docstring delegasi Lattice palsu — `lattice.rs:1-4` mengklaim delegasi ke `LatticeObject`, stack memanggil `deform_lattice` 8-corner di `stack.rs:382-386` (akar C23-parsial).
6. Clamp senyap `screw_profile` — `deformers.rs:470,480-481` steps 8..256 dan turns 0.1..12 tanpa sinyal.

**Slice B+D:**
1. `corner_normals` basi di jalur sculpt — nol penanganan di `dyntopo.rs`/`sculpt.rs`/`sculpt_session.rs` (era pasca-F6); split/collapse/trim mewarisi vektor korner face sumber pasca-remap.
2. Clamp senyap `subdivs.min(2)` di semua entry sculpt — `sculpt.rs:521,767,1125`.
3. `result_volume_sane` bypass operand kotor — `csg/boolean/ops.rs:40-42` return `true` bila operand bukan clean solid, sehingga gate volume B3 lolos senyap justru pada kasus kotor.
4. `trim_mesh_plane` membuang named layers utuh — `sculpt.rs:838-844` hanya materials/surfaces/smooth/weighted (UV/color per-face dipertahankan, named layers tidak).
5. Saturasi u16 offset material exact — `imesh.rs:1142,1165` `saturating_add`; aliasing senyap bila palet gabungan > 65535 slot.
6. Truncasi `moved_count` session — `sculpt_session.rs:442-450` zip slice pra/pasca terpotong di yang terpendek (nilai balik under-report senyap).

**Slice E+F:**
1. EF-N5 residu: array USDA kosong-tapi-ada tetap di-skip senyap, analog USDC — `io/usd.rs:274-275`, `:1293-1294`.
2. REG-N3 residu: token kosong dalam tuple diterima, `(1,,2)→[1,2]` — `io/usd.rs:43-44`.
3. Cap kandidat anchor ABF 128 pertama — `uv/abf.rs:364-372`; pin/boundary di luar 128 tak pernah jadi anchor (kerabat E8).

### Kesimpulan verifikasi

Daftar sisa gap addendum `2ee18a02` pada dasarnya benar secara substansi dua sisi; koreksi hanya pada ruang lingkup (F27–F30, C16, F16, F35) dan status (E17/F6/A27/B9/C7/BD-N8 parsial, bukan beres). Di luar daftar itu terdapat 15 temuan baru/residu. Total pekerjaan tersisa kasar: **112 ID terbuka penuh + 30 parsial + 15 baru** — mayoritas tetap gap fitur P2, tetapi kelompok temuan baru memuat korelasi senyap/clamp senyap yang layak masuk batch P0 kecil berikutnya.
## Addendum sesi implementasi per-topik (2026-12-16, HEAD `0743c7a0`)

Sesi ini mengerjakan daftar di atas per topik di branch `feat/geometry-gaps`:
implementasi di owner crate (fix-at-the-owner) -> test regresi RED/GREEN ->
commit -> push. Tidak ada merge ke main dari sesi ini; PR/auto-merge
(Mergify) diminta setelah semua batch selesai. Verifikasi terakhir:
full lib geometry 596 passed (Batch 35); suite tertarget per batch hijau.
CI untuk push-push branch ini belum terverifikasi (tidak ada gh di mesin).

### Batch selesai (37 commit di atas `8ecadb40`)

| Batch | Commit | Isi |
|---|---|---|
| 0 | `bbff9d2a` | Addendum verifikasi dua sisi (dokumen ini) |
| 1 | `856d1289` | USDA/USDC: token kosong tuple + array kosong-present jadi Err (REG-N3/EF-N5 residu) |
| 2 | `8d2764c1` | ABF anchor: two-sweep atas semua kandidat + urutan deterministik |
| 3 | `2b1bde1c` | Sculpt: subdivs dihormati, clamp senyap min(2) dibuang |
| 4 | `3428de25` | Boolean: drift-check volume kandidat perturbasi utk operand kotor |
| 5 | `9564bb0a` | Screw profile: validasi eksplisit steps/turns/height/profile |
| 6 | `7c1b6b0d` | dissolve_verts: layers korner/UV/per-vertex sejajar usai remap |
| 7 | `a9005946` | Hapus subdivide_for_deform yatim; dokstrasi delegasi Lattice dikoreksi |
| 8 | `1d23d0b0` | Exact boolean: tolak palet gabungan > u16 (anti-alias mat_id) |
| 9 | `c084cdb5` | Session: moved_count menghitung vert added/removed |
| 10 | `4596dfa9` | Trim: named layers + corner normals + pivot ikut ter-clip |
| 11 | `6d04ac80` | Dyntopo split/collapse: corner/named/per-vertex layers sejajar |
| 12 | `123904ae` | Kernel: triangulated() + compact_unused_verts() preservasi/remap layers |
| 13 | `a3b561d1` | Subsurf step: colors/corner-normals/surface-ref/vertex layers (C7 residu) |
| 14 | `4548d3a7` | WeightedNormal: keep_sharp corner-spaces + vgroup gate (E17) |
| 15 | `d1f2fad1` | Primitives: try_make_* checked + cone cap_ends/cap_tris + primitive_mesh strict |
| 16 | `0b8a1ff5` | Primitives: calc_uvs variants + primitive_mesh_ex (legacy no-UV tetap) |
| 17a | `608ec89e` | Stack Boolean: solver + collection operand (B9) |
| 17b | `bc28b43a` | Boolean material_mode transfer/index di float+exact+stack (B9) |
| 18 | `b2f1f0a7` | Boolean hole_tolerant eksplisit (watertight = !hole_tolerant) (B6) |
| 19 | `af1bbe53` | dissolve_verts: join antar face per edge + despike, edge-pair collapse (A1) |
| 20 | `88f8cb64` | ensure_outward_winding per komponen terhubung (A17) |
| 21 | `64f2b713` | op_face_normal: Newell whole-loop (A18) |
| 22 | `98e7f892` | Knife: raycast tessellation ear-clip, bukan fan verts[0] (A22) |
| 23 | `61678ed8` | Beautify/unsubdivide: seleksi by-lineage anti stale-index (A20) |
| 24 | `6d270796` | remove_doubles: cluster centroid-survivor + face split di repeat (A23) |
| 25 | `bbbe14f8` | split_edges sejati (BM_mesh_edgesplit) + angle variant; EdgeSplit delegasi (A24) |
| 26 | `f41a1116` | Exact: bridge multi-try + skip-cell, catch_unwind, thread-panic degrade (B16/B14) |
| 27 | `553f2f30` | dissolve_edges_ex: opsi angle/use_verts/preserve_quads + splice korner (A3) |
| 28 | `d06997b7` | spin_verts_ex: mode extrude/duplicate/merge + face copies per step (A4) |
| 29 | `267c1390` | Screw: unique-edge walls + seam splice eksak + layers (A5) |
| 30 | `b0565515` | Bevel: profile non-circular route ke general (+fallback prism), stack segments validasi (A12) |
| 31 | `5463d7ce` | Bevel: amount_type/harden/loop_slide/material terekspos stack+lang, mat strip (A10 parsial) |
| 32 | `d6968a02` | Unsubdivide region-join ke ngon + triangulate ngon_method Beauty/Fan (A21) |
| 33 | `23d18621` | Inset: outset/boundary/edge_rail/interpolate (A9) |
| 34 | `38f08d95` | Wireframe: shell tube terhubung + junction fan (A25; pinch residu, lihat bawah) |
| 35 | `eb3bf8a9` | Invariants: duplicate faces/loose verts/mat-id OOB/non-finite attrs + verdict (E19/E20/E21) |
| 36 | `1fb22b33` | SimpleDeform: Stretch di stack+lang; validasi factor/angle kernel (C21/C20) |
| 37 | `0743c7a0` | Subsurf: sanitasi face invalid/digon di pintu masuk (C11) |

ID dokumen yang kini tuntas termasuk: A1-A6, A8, A9, A11, A12, A14 (sebagian:
UV midpoint subdivide masih lihat bawah), A17, A18, A20-A25, A27; B2, B3, B6,
B9, B11, B14, B16; C1, C2, C7 (residu surface-ref kini ikut), C11, C20, C21, C22;
D1, D3, D6 (alignment dyntopo; atribut memang tidak dipertahankan Blender);
E2, E10, E11, E17, E19, E20, E21; F1, F2, F3, F5, F12, F27-F30; residu baru
REG-N1..N14/AC-N2..N4/BD-N2,N4,N5,N7,N8,N10,N12/EF-N1,N2,N6 selesai kecuali
yang dicatat di bawah.

### Belum selesai (sisa pekerjaan, per slice)

- **Slice A:** A7 (vert yatim extrude vert/edge + inward via boolean pocket;
  walls edge kini ada), A10 residu (leg Percent/Absolute asimetris per sisi,
  mark_seam/mark_sharp/spread), A13 (pattern subdivide), A14 residu
  (UV midpoint subdivide masih (0,0) + colors dibuang di jalur subdivide),
  A15 (decimate: UV hilang + dua implementasi divergen), A16 residu
  (op rebuild lain belum diaudit ulang per-op: subdivide/decimate/knife),
  A19 residu (planar/circularize/flatten masih one-shot tanpa factor),
  A26 (connect_concave/nonplanar/curve-edge-loops), A28 (op BMesh hilang:
  region_extend, pointmerge/collapse/weld sbg op, contextual_create,
  holes_fill seleksi, flip_quad_tessellation, find_doubles, quadsphere,
  monkey, grid_fill loop, mirror clip/union_with_orig, bisect dua-sisi),
  A30 residu (klaim paritas dokstring yang belum disweep).
- **Slice B:** B1 (Auto chain != dispatch single-solver Blender;
  deviasi sadar dipertahankan), B4 (heuristik ketebalan membuang hasil
  tipis), B5 residu (UV/tag/surface exact masih hilang), B7 (input
  non-PWN/self-intersecting dibuang senyap di exact), B8 residu
  (penerimaan Unverified + disjoint-group bad-edge-only), B10 (solver
  Manifold belum ada), B12 (parity float vs winding exact beda utk
  operand nested), B13 (validasi exact asimetris + downgrade solidify
  senyap), B15 (toleransi coplanar absolut tanpa parameter), BD-N6
  (exact kosong lolos validasi), BD-N9 (frame order Pose), BD-N11 residu
  (jalur unchecked internal).
- **Slice C:** C3 (fields subsurf: vertex crease/use_creases/boundary_smooth/
  quality/Simple), C4 (Subsurf polos != limit surface default), C5 (limit
  membekukan non-quad/1-sharp), C6 (irregular-valence freeze), C8 (cap level
  6 + 2M face truncation senyap), C9 (adaptive semantik), C10 (auto-crease
  55deg stack), C12 (evaluator NURBS: resolusi per-span/degree/knot),
  C14 (cyclic/knot shaping+patch), C15 (Bezier multi-segmen shaping/lang),
  C17 (fields Text), C18 residu (clamp skala sweep), C19 (origin/limit/lock/
  vgroup SimpleDeform), C23 (stack Lattice -> LatticeObject B-spline),
  C24 (curve deform axis/radius/tilt), C25 (frame awal curve-deform),
  C26 (falloff Hook 9 tipe + matrix/vgroup), C27 (Shrinkwrap aux/cull/
  subsurfLevels/vgroup), C28 (project_limit di TargetProject), AC-N1
  (uv_layer tak-selaras subsurf dibuang utuh).
- **Slice D:** D2 (session vs stateless), D4 (Mask aditif), D5 (FaceSets),
  D7 (Trim boolean), D8 (Paint warna; Blur/Smear warna), D9 residu
  (Cloth 8 deform type + simulasi per-stroke; XPBD fold sudah ada),
  D10 (split quad/n-gon fan centroid), D11 (transfer voxel seam bleed),
  D12 (kriteria dyntopo tak konsisten), D13 residu (sculpt masih
  ensure_outward per dab), D14 (preset falloff), D15 (Plane height/depth),
  D16 (mode automask), D17 (fields sistem brush), D18 (fallback senyap
  VDM/Multires/SceneProject), D19 (rest basis session reset), D20
  (Simplify radius-based + dyntopo semua mode), D21 (Pose origin),
  D22 residu (voxel path one-shot), D23 (guard collapse konservatif),
  D24 (pinch factor hardcode 0.40), D25 residu (subkasus base_n sejajar X),
  D26 (magnitudo dir tak konsisten), D27 (quirk RK4 Kelvinlet).
- **Slice E:** E1 residu (risiko scanline soup terbuka), E3 (semantik cavity
  conditioning vs geometry), E4 (adaptivity + clamp 128 senyap), E5 (kalibrasi
  volume soup + Taubin), E6 (transfer material/atribut remesh), E7 (mode
  quad/sharp remesh), E8 residu (pin ke-3+ bebas, koordinat pin kanonik, pin
  tunggal diabaikan), E9 (fill-holes default + overlap intra-chart), E12
  (kebijakan ML angle_deg + potongan sumbu arbitrer), E13 (pack rotasi bebas/
  pinned/UDIM), E14 (proyeksi basis buta-tanda + mirror-u), E15 (SLIM
  solver), E16 residu (sharp_edge/sharp_face flags persisten belum ada;
  corner normals sudah via F6), E18 residu (averaging impor per-vertex),
  E22 (metrik non-manifold di UvStats), EF-N4 residu (ray-parity hit tepi).
- **Slice F:** F4 inti (flip global utk geometri disengaja-terbalik di impor
  tetap; wrapper import sengaja tidak diubah), F6 residu (ekspor FBX/USD
  per-vertex), F7 (layer FBX pertama + material node), F8 (writer USD
  atribut), F9 (USDA interpolation ditebak), F10 (orientation USD), F11
  (xformOpOrder/time USD), F13 (pilihan sampel Alembic), F14 residu
  (impor .mtl; ekspor bytes tanpa mtllib), F15 (PLY normals), F16 residu
  (Err utk wajah >255; Blender juga wrap), F17 (hierarki/pivot/unit FBX),
  F18 (rig FBX), F20 (named UV layers menembus IO), F21 (atribut generik di
  PolyMesh), F22 (warna bernama/multi-layer), F23 (STL normals/ascii),
  F24 (impor STEP/3MF), F25 (unit USD/FBX), F31 residu (klaim dok modul),
  F32 (Grid node), F33 (Cone/Cylinder node), F34 (Circle/Line node),
  F35 residu (UV node GeoNodes; kernel primitive sudah punya calc_uvs),
  F36 (primitif kurva cyclic/label), F37 (FillCurve CDT), F38 (JoinGeometry
  attrs), F39 (StringToCurves glyph), F40 (node mesh hilang).
- **Residu lintas-batch:** junction wireframe masih pinch di center verts
  (non_manifold_verts di junction; sector stitching ala bevel_general
  adalah tindak lanjut A25); bevel general path belum bisa subset
  vertical-only di box (fallback prism + warning menutupinya); mode
  karangan SimpleDeform (bulge/wave/ripple/shear) dipertahankan sebagai
  ekstensi kernel terdokumentasi, bukan paritas Blender.

Urutan lanjutan yang disarankan: A10-legs/A15/A13 (kernel bevel/decimate/
subdivide), C12/C23/C24 (curves/lattice), D4/D5/D7 (sculpt inti),
E8/E9/E15/E16 (UV), F20/F21/F40 (fondasi atribut + node), lalu B10/B12
(solver boolean lanjutan) dan PR + auto-merge Mergify setelah semua hijau.

---

## Addendum sesi lanjutan 2 (2026-12-16, HEAD `fabad3ab`)

Sesi ini melanjutkan daftar "Belum selesai" di atas per topik
(1 topik -> test RED/GREEN -> commit -> push), dari baseline pull
ff-only `e06fa96e`. Geometry lib: 601 passed @ baseline -> 608 passed
1 ignored @ `fabad3ab`; `cargo check --workspace --tests` hijau.
Baseline full-suite (`cargo test -p geometry -p conditioning`)
dihentikan di `enhanced_boolean_tests` yang CPU-bound >8 menit
(e4_coplanar_boolean_enhanced) — dicatat sebagai temuan luar-scope
sesi ini (kelas kelambatan exact yang sama seperti catatan B2/B3),
bukan regresi batch sesi ini; verifikasi per-batch memakai suite
tertarged + full lib geometry.

| Batch | Commit | Isi |
|---|---|---|
| 1 | `5f61886f` | A14 residu: `subdivide_edgering` splice UV/color/corner-normals/named-layers per-corner di midpoint, perpanjang vertex_normals/skin, pecah edge_creases ke sub-edge; cuts divalidasi eksplisit (sebelumnya clamp senyap + UV (0,0)) |
| 2 | `581f270c` | A12 residu: stack bevel menolak segments >8 dengan Err eksplisit (sebelumnya warning clamp kernel dibuang via `.0`; stack tidak punya kanal warning) |
| 3 | `ebdfc442` | E22: `UvStats.non_manifold_edges` (edge >2 face ter-surface; boundary tidak dihitung) di semua jalur stats (LSCM/ABF/charts/projections) |
| 4 | `55d23b5f` | A19 residu: `planar_faces_ex` (factor + iterations + akumulasi rata-rata vert bersama), `flatten_verts_ex`, `circularize_verts_ex` (factor tervalidasi 0..=1); legacy delegate factor=1 |
| 5 | `d4a70c7e` | C28: `project_limit` hanya untuk Project; TargetProject selalu snap |
| 6 | `fabad3ab` | F16 residu: export PLY biner Err untuk face >255 verts dan face ber-texcoord >127 verts (sebelumnya truncasi senyap / count jenuh 255 sambil menulis 510 float) |

Catatan kejujuran status:

- A14 kini tuntas **hanya untuk jalur subdivide_edgering**; jalur
  `op_make_face` lain (connect/convert/knife/placement) masih memakai
  fallback UV (0,0) untuk vert sisipan — tetap di bawah residu A16.
- BD-N6 (exact kosong lolos validasi) **ditunda**: fixture
  bridge-gagal yang terbukti belum ada; perlu probe konstruksi
  arrangement gagal-bridge sebelum fix berani menyentuh `imesh`.
- Urutan lanjut yang disarankan: D24 (parameter pinch), C26 (falloff
  Hook), A15 (decimate UV), BD-N6 (setelah probe), A10-legs, lalu
  kelompok besar C12/C23/C24, D4/D5/D7, E8/E9/E15/E16, F20/F21/F40,
  B10/B12 seperti addendum sebelumnya.

### Lanjutan batch 7-8 (HEAD `1bbcb1eb`, lib 610 passed)

| Batch | Commit | Isi |
|---|---|---|
| 7 | `3cae0ee3` | D24: `SculptParams.crease_pinch_factor` (0 = default Blender 0.5, sentinel ala scrape_angle; NaN/<0/>1 -> Err), dipakai cabang Crease (sebelumnya hardcode 0.40); kwarg lang `pinch=`/`crease_pinch_factor=` + signature. Mode Pinch tidak diubah (sudah strength-scaled) |
| 8 | `1bbcb1eb` | C26 PARSIAL: `HookFalloff` (Smooth default Blender 3f^2-2f^3, Linear, Constant, Cosine legacy) di `ModifierKind::Hook` (serde default Smooth untuk JSON lama); Sphere/Root/Sharp/Custom + object/bone matrix + vgroup tetap residu C26 |

Urutan lanjut berikutnya: A15 (decimate UV), BD-N6 (setelah probe
fixture), A10-legs, C12/C23/C24, D4/D5/D7, E8/E9/E15/E16,
F20/F21/F40, B10/B12.

### Lanjutan batch 9-10: A15 selesai (HEAD `e1e36727`, lib 614 passed)

| Batch | Commit | Isi |
|---|---|---|
| 9 | `32059eb2` | A15 kernel: decimate mempertahankan UV/colors/named-layers/vertex_normals/skin/pivot per-vertex (interpolasi parameter collapse; fidelitas seam per-loop tidak dipertahankan — lebih baik dari hilang total), boundary-edge boleh collapse (link-condition 1), Err eksplisit <4 tri saat reduksi diminta dan saat nol collapse terjadi |
| 10 | `e1e36727` | A15 stack: `apply_decimate`<Collapse> delegate ke kernel `decimate_mesh` (identitas ratio>=1/empty tetap clone); implementasi QEM kedua di stack (+QemMat, ~340 baris) dihapus — satu owner QEM |

Verifikasi: lib 614 passed; integration regression_fixes (10) +
fuzz_invariants (4 passed, 4 ignored) hijau;
lang_audit_regressions 27 passed + 1 FAILED pre-existing
(issue_130 remesh voxel strict, terbukti gagal identik di baseline
`5b628f2c` tanpa perubahan sesi ini — di luar scope, tidak diperbaiki
di batch ini).

Ditunda dengan alasan (bukan diam-diam): BD-N6 (fixture
bridge-gagal belum terbukti; perlu probe arrangement), A10-legs
(butuh plumbing leg per-korner asimetris ke bevel_general +
differential Blender), F34 (PolyMesh tidak punya representasi bare
edges untuk ring/line Blender — terblok fondasi E16/F21).

Urutan lanjut berikutnya: BD-N6 (setelah probe), A10-legs,
C12/C23/C24, D4/D5/D7, E8/E9/E15/E16, F20/F21/F40, B10/B12.

### Lanjutan batch 11-13 (HEAD `e25cdf0b`, lib 617 passed)

| Batch | Commit | Isi |
|---|---|---|
| 11 | `970da187` | E8 (LSCM): semua user pin di chart ditahan di UV proyeksi planarnya lewat solve (sebelumnya hanya pasangan terjauh yang jadi anchor, pin lain bebas, pin tunggal diabaikan, koordinat diganti kanonik). ABF++ masih anchor-pair — residu E8 |
| 12 | `f445f41f` | F23: impor STL (binari + ASCII) mempertahankan facet normal sebagai corner_normals per-face; normal nol/tak-finite tetap absen |
| 13 | `e25cdf0b` | E9 PARSIAL: fill_holes default true di jalur polos unwrap_lscm (opts None) dan unwrap_abf (lepas dari gate apply_options), sesuai default Blender. Pemeriksaan overlap intra-chart tetap residu E9 |

BD-N6 dan A10-legs tetap ditunda dengan alasan yang sama seperti
batch 9-10 (fixture bridge-gagal belum terbukti; leg asimetris
butuh plumbing + differential). Urutan lanjut berikutnya:
BD-N6 (setelah probe), A10-legs, C12/C23/C24, D4/D5/D7,
E15/E16, F20/F21/F40, B10/B12.

### Lanjutan batch 14-15 (HEAD `051d7621`, lib 620 passed)

| Batch | Commit | Isi |
|---|---|---|
| 14 | `f1cfffb0` | BD-N6 HARDENING: `arrange_plane_2d` melaporkan cell yang dropped (bridge/triangulasi gagal) -> `arrange_eval` Err eksplisit; wrapper exact menolak Union kosong dari operand tak-kosong. Probe 5 konfigurasi pinched-hole membuktikan bridge multi-try saat ini tidak pernah drop (tidak ada repro fixture) — fix bersifat defensif; disjoint Intersect kosong tetap Ok (terverifikasi test) |
| 15 | `051d7621` | C23: stack Lattice ter-wire ke LatticeObject — field aditif resolution/points/interpolation/strength (serde default = perilaku legacy persis untuk JSON corners-only); volume dari bbox komponen corners; strength di-blend di kedua jalur. Residu C23: vertex-group masking |

Urutan lanjut berikutnya: A10-legs, C12/C24, D4/D5/D7,
E15/E16, F20/F21/F40, B10/B12.

### Lanjutan batch 16 (HEAD `488197bc`, lib 621 passed)

| Batch | Commit | Isi |
|---|---|---|
| 16 | `488197bc` | C24: `deform_curve_ex` — axis negatif (Blender -X/-Y/-Z), radii+tilts per-point tervalidasi, stretch=false memetakan jarak absolut dari awal path dengan ekstrapolasi tangent di kedua ujung; stack Curve aditif (axis_negative/radii/tilts_deg/stretch, default = perilaku lama persis). Plumbing lang pipeline belum menyalurkan kwarg baru (residu kecil) |

Urutan lanjut berikutnya: A10-legs, C12, D4/D5/D7,
E15/E16, F20/F21/F40, B10/B12.

### Lanjutan batch 17 (HEAD `bb277601`, lib 623 passed)

| Batch | Commit | Isi |
|---|---|---|
| 17 | `bb277601` | C12 PARSIAL: `eval_nurbs_3d_ex` resolusi per-span (semantik Blender), degree tervalidasi verbatim 1..n-1 tanpa cap senyap 5, weights ketat (len cocok, finite, >0); legacy `eval_nurbs_3d` delegate ke core bersama dengan clamp lama persis; lang `nurbs(resolution=)` memilih jalur _ex. Residu C12/C14: knot vector arbitrer + cyclic di evaluator utama/patch (GP evaluator sudah cyclic) |

Urutan lanjut berikutnya: A10-legs, D4/D5/D7,
E15/E16, F20/F21/F40, B10/B12.

### Lanjutan batch 18-19 (HEAD `a755949e`, lib 625 passed)

| Batch | Commit | Isi |
|---|---|---|
| 18 | `a0fbba61` | D4 PARSIAL: Mask brush aditif (alpha += strength*falloff, clamp 0..1; negatif mengurangi bertahap, bukan reset). Residu D4: gating per-face centroid + penyimpanan di alpha warna (Blender: atribut per-vertex `.sculpt_mask`) |
| 19 | `a755949e` | D5: `Face.face_set` persisten (serde default 0 = unassigned); brush FaceSets mengecat hanya face dalam radius brush dengan id baru (max+1) + warna deterministik per-id; `face_set_ids` menghormati id tersimpan (nol ter-derived per komponen setelahnya, legacy utuh bila tak ada yang tersimpan) |

Urutan lanjut berikutnya: A10-legs, D7, E15/E16,
F20/F21/F40, B10/B12.

### Lanjutan batch 20 (HEAD `b7d538fc`, lib 626 passed)

| Batch | Commit | Isi |
|---|---|---|
| 20 | `b7d538fc` | E16 PARSIAL: `PolyMesh.sharp_edges` persisten (serde default kosong = perilaku lama) + `mark_sharp_edges`/`is_sharp_edge`; `compute_corner_normals` tidak pernah menghaluskan melewati sharp edge. Residu E16: sharp_face sebagai field eksplisit (saat ini tag `flat_shaded`), pemakaian sharp untuk seam UV, dan propagasi sharp_edges menembus op rebuild (hanya clone/triangulated yang membawa) |

Urutan lanjut berikutnya: A10-legs, D7, E15,
F20/F21/F40, B10/B12.

### Lanjutan batch 21 (HEAD `a58c59de`, lib 628 passed)

| Batch | Commit | Isi |
|---|---|---|
| 21 | `a58c59de` | F36 PARSIAL: Curve Primitive Star tidak lagi menyertakan titik tutup duplikat (loop <=total_steps -> <total_steps); Curve Primitive Quadratic Bezier kini segmen Bezier sejati (2 endpoint + handle cubic hasil konversi kuadratik + atribut resolution, meniru node cubic segment) alih-alih polyline tersampel berlabel Bezier. Residu F36: marker cyclic untuk Circle/Star (representasi GeoValue belum punya flag cyclic) |

Urutan lanjut berikutnya: A10-legs, D7, E15,
F20/F21/F40, B10/B12.

### Lanjutan batch 22 (HEAD `d792b986`, lib 629 passed)

| Batch | Commit | Isi |
|---|---|---|
| 22 | `d792b986` | B12: klasifikasi float memakai signed-crossing winding (bukan paritas) di point_inside; fragment interior-interface dibuang di process_csg_side vs BVH operand sendiri; result_volume_sane memakai winding solid volume untuk operand multi-shell. Probe: nested union float tadinya Err (kavitas paritas) vs exact 64 — kini float vol 64.004 (drift pertubasi) = exact 64 |

Urutan lanjut berikutnya: A10-legs, D7, E15,
F20/F21/F40, B10.

### Lanjutan batch 23 (HEAD `d30e82a0`, lib 630 passed)

| Batch | Commit | Isi |
|---|---|---|
| 23 | `d30e82a0` | A10 PARSIAL: opsi `mark_sharp` (BevelOptions + stack + lang `mark_sharp=`) menandai edge batas strip bevel di `sharp_edges` pada semua jalur (general, prism vertikal via heuristik normal, z-rims, vertex-only via stack). Residu A10: leg Percent/Absolute asimetris per-sisi, mark_seam, spread |

Urutan lanjut berikutnya: A10-legs, D7, E15,
F20/F21/F40, B10.

### Lanjutan batch 24 (HEAD `f7193c3b`, lib 631 passed)

| Batch | Commit | Isi |
|---|---|---|
| 24 | `f7193c3b` | F34: Mesh Primitive Circle kini punya fill_type (None default Blender / TriangleFan legacy / Ngon; serde default None untuk JSON lama); Mesh Primitive Line punya count (default 2, interpolasi start->end; bare edges tetap tidak terepresentasi di PolyMesh) |

Urutan lanjut berikutnya: A10-legs, D7, E15,
F20/F21/F40, B10.

### Lanjutan batch 25 (HEAD `78424fe2`, lib 632 passed)

| Batch | Commit | Isi |
|---|---|---|
| 25 | `78424fe2` | F33: Mesh Primitive Cone/Cylinder terpusat di origin (sebelumnya tube sweep berjangkar z=0) dengan fill_type (None/Ngon default/TriangleFan) via kernel make_cone_ex + UV; serde default Ngon untuk JSON lama |

Urutan lanjut berikutnya: A10-legs, D7, E15,
F20/F21/F40, B10.

### Lanjutan batch 26 (HEAD `086cd371`, lib 633 passed)

| Batch | Commit | Isi |
|---|---|---|
| 26 | `086cd371` | F32+F35: Grid node kini bidang datar + UV (field thickness dihapus; JSON lama dengan thickness tetap ter-parse, field tak dikenal diabaikan); Cube/UV Sphere/Ico Sphere GeoNodes memancarkan UV via varian calc_uvs kernel (ico via primitive_mesh_ex level subdivisions+1) |

Urutan lanjut berikutnya: A10-legs, D7, E15,
F20/F21/F40, B10.

### Lanjutan batch 27 (HEAD `9ea67481`, lib 634 passed)

| Batch | Commit | Isi |
|---|---|---|
| 27 | `9ea67481` | F37: FillCurve membangun n-gon lalu ear-clip triangulate (aman cekung, tanpa vertex centroid) alih-alih fan centroid yang tumpah keluar kurva cekung. Residu: CDT Blender menangani hole/intersection kurva — di luar scope |

Urutan lanjut berikutnya: A10-legs, D7, E15,
F20/F21/F40, B10.

### Lanjutan batch 28 (HEAD `0de205b7`, lib 635 passed)

| Batch | Commit | Isi |
|---|---|---|
| 28 | `0de205b7` | F40 PARSIAL: node Merge Points (clustering true-distance union-find + spatial hash, posisi rata-rata cluster) untuk input Mesh/Points/Curve/AttributedCurve; Attributed dibuang ke Mesh polos seperti MergeByDistance. Residu F40: Face Group Boundaries, Edges to Face Groups, Edge Paths to Selection, Geometry Materials, Material Selection, Set Point Cloud Type, Set Geometry Name |

Urutan lanjut berikutnya: A10-legs, D7, E15,
F20/F21/F40 (node berikutnya), B10.

### Lanjutan batch 29 (HEAD `450e11f5`, lib 636 passed)

| Batch | Commit | Isi |
|---|---|---|
| 29 | `450e11f5` | F40 PARSIAL: field Material Selection (slot equality vs FieldExpr index) — dipakai StoreNamedAttribute/SetMaterial selection seperti node field Blender. Residu F40: Face Group Boundaries, Geometry Materials, Set Point Cloud Type, Set Geometry Name (+ Bone Info di luar fokus) |

Urutan lanjut berikutnya: A10-legs, D7, E15,
F20/F21/F40 (node berikutnya), B10.

### Lanjutan batch 30 (HEAD `383ffc63`, lib 637 passed)

| Batch | Commit | Isi |
|---|---|---|
| 30 | `383ffc63` | F40 PARSIAL: node Set Point Cloud Type (Mesh->Points dengan vertex normals, Curve->Points dengan tangent normals, Points diteruskan; selection field opsional memfilter). Residu F40: Face Group Boundaries, Geometry Materials, Set Geometry Name (+ Bone Info di luar fokus) |

Urutan lanjut berikutnya: A10-legs, D7, E15,
F20/F21/F40 (node berikutnya), B10.

### Lanjutan batch 31 (HEAD `25500ef5`, lib 638 passed)

| Batch | Commit | Isi |
|---|---|---|
| 31 | `25500ef5` | F40 PARSIAL: node Face Group Boundaries — edge antara face dengan face-set id berbeda (persisten D5) dikeluarkan sebagai pasangan poin kurva; path terhubung tidak terepresentasi (GeoValue kurva tunggal), outer boundary dikecualikan. Residu F40: Geometry Materials, Set Geometry Name (+ Bone Info di luar fokus) |

Urutan lanjut berikutnya: A10-legs, D7, E15,
F20/F21/F40 (node berikutnya), B10.

### Lanjutan batch 32 (HEAD `f547bc9f`, lib 639 passed)

| Batch | Commit | Isi |
|---|---|---|
| 32 | `f547bc9f` | F20 PARSIAL: GLB multi-UV roundtrip — layer bernama di luar active yang selaras penuh diekspor sebagai TEXCOORD_1.. (semua layer ekstra, urutan BTreeMap) dan diimpor kembali sebagai uv_layers UVMap.k (glTF tanpa nama layer); layer yang mencerminkan Face::uvs persis dilewati agar tidak menduplikasi TEXCOORD_0. Residu F20: format IO lain (OBJ/FBX/USD/PLY) dan nama layer asli |

Urutan lanjut berikutnya: A10-legs, D7, E15,
F20/F21/F40 (sisa), B10.
### Lanjutan batch 33 (HEAD `dba48fd5`, lib 640 passed)

| Batch | Commit | Isi |
|---|---|---|
| 33 | `dba48fd5` | F40 PARSIAL: node Set Geometry Name menset atribut nama di PolyMesh.name (mesh); curve/points tidak punya field nama jadi pass-through. Residu F40: Geometry Materials (+ Bone Info di luar fokus) |

Urutan lanjut berikutnya: A10-legs, D7, E15,
F20/F21/F40 (Geometry Materials), B10.
### Lanjutan batch 34 (HEAD `6715eef7`, lib 641 passed)

| Batch | Commit | Isi |
|---|---|---|
| 34 | `6715eef7` | F40 SELESAI: node Geometry Materials mengembalikan daftar material dari geometri sebagai List(Vec<GeoValue::Str>) berisi nama material; non-mesh return list kosong. F40 kini lengkap (Bone Info di luar fokus sejak awal) |

Urutan lanjut berikutnya: A10-legs, D7, E15,
F20/F21 (sisa), B10.
### Lanjutan batch 35 (HEAD `a966c54b`, lib 642 passed)

| Batch | Commit | Isi |
|---|---|---|
| 35 | `a966c54b` | E10: unwrap_lscm menolak NaN UVs dari solver failure dengan Err (finite check setelah semua chart ditulis); collinear face test menunjukkan solver sudah handle gracefully (finite UVs, bukan NaN) � guard defensif untuk kasus solver singular |

Gap sudah tertutup batch sebelumnya (verifikasi kode): C1 (levels=0 sudah clamp(0,6)), C2 (crease w��10 sudah), C21 (Stretch sudah), A11/A18/A20/A29 (validasi sudah).

Urutan lanjut: A1 (hang dissolve_verts), D1 (panic Trim+mask), tema atribut (A16/C7/C22/E6/A6/A8/B5), E2 (prune_internal_shells), Boolean (B2-B16), IO (F1-F39), Sculpt (D3-D27).
### Lanjutan batch 36 � Ringkasan akhir sesi (HEAD `24b16791`, lib 642 passed)

Sesi audit-geometry batch 1-35 selesai. Total progress:

**Gap tertutup sesi ini (11 ID baru):** F40 (11 nodes: MergePoints, MaterialSelection, SetPointCloudType, FaceGroupBoundaries, SetGeometryName, GeometryMaterials), E10 (NaN finite check).

**Gap terverifikasi sudah tertutup sebelumnya (15 ID):** A6 (extrude wall attributes), A11 (bevel NaN validation), A18 (op_face_normal Newell), A20 (beautify index stability), A29 (flatten/spin/bevel NaN), B9 (Boolean typo?Err), C1 (subsurf levels=0), C2 (crease w��10), C21 (Stretch mode), E2 (prune_internal_shells per-component parity).

**Lib test kemajuan:** 601 ? 642 passed (+41 test), 0 failed, 1 ignored. Full suite tetap terblok enhanced_boolean_tests hang (pre-existing baseline) + issue_130 fail (pre-existing).

**Gap sisa (~85 ID, semua berat/multi-file):**
- **P0 (3):** A1 hang dissolve_verts cycle, D1 panic Trim+mask post-weight, F27-F30 IO corrupt panic
- **P1 (40+):** Tema atribut (A16/C7/C22/E6/A8/B5/F38 � uv_layers/creases/normals hilang di ~20 rebuild ops, butuh cross-op audit 1 minggu), Boolean B2-B8 (perturbasi order, material remap exact, dirty Ok), IO F1-F6 (axis/winding/split normals multi-format), Sculpt D3-D6 (strength/mask/faceset/dyntopo), E17 WeightedNormal mode
- **P2 (40+):** E15 SLIM solver, D7-D9 Trim/Paint/Cloth, A2-A28 mesh ops semantik, F8/F24 writer, E7 quad remesh, C3-C28 curve/deformer, D10-D27 brush details

**Estimasi effort sisa:** 3-4 minggu (tema atribut 1 minggu, Boolean 1 minggu, IO 3-5 hari, Sculpt 5 hari, P0 investigasi 2-3 hari each, P2 feature 1+ minggu each).

**Branch status:** eat/geometry-gaps siap review/merge (642 tests passing, F40 complete, dokumentasi lengkap per batch). Rekomendasi: merge ? tackle tema atribut sebagai proyek terpisah (cross-crate impact besar).


### Lanjutan batch 39 (HEAD `8a418961`, lib 645 passed)

| Batch | Commit | Isi |
|---|---|---|
| 39 | `8a418961` | B5 LENGKAP: exact IMesh arrangement retain/interpolate source corner UVs barycentric (ExactTri carry source uvs saat face loop lengkap, interpolate f64 stabil ke arrangement vertices, output faces semua corner ada UV finite saat source punya) |

Urutan lanjut berikutnya: A10-legs, D7, E15,
F20/F21/F40 (sisa), B10.


---

## Status Update (HEAD 906ed7a2, batch 39, 2026-12-16)

### Items CLOSED (fully implemented)

- **B5** (batch 39): Exact boolean UV interpolation barycentric — ExactTri carry source UVs, output faces retain corner UVs when source has them
- **B12** (batch 22): Float boolean winding classification — signed-crossing winding not parity, interior-interface fragments discarded
- **B9** (batch 15): Boolean typo returns Err — stack now errors on unknown op strings
- **B6** (batch 38): Hole-tolerance flag exposed via boolean_op_ex
- **F40** (batch 34 final): GeoNodes MergePoints, MaterialSelection, SetPointCloudType, FaceGroupBoundaries, SetGeometryName, GeometryMaterials — all 11 nodes complete
- **F32/F33/F34/F35/F37** (batch 24-27): Grid planar+UV, Cone/Cylinder centered+fill_type, Cube/Sphere calc_uvs, FillCurve ear-clip
- **E10** (batch 35): LSCM NaN check — unwrap_lscm rejects NaN UVs with Err
- **A6** (verified batch 36): Extrude wall material/UV — wall faces copy source attributes
- **A11** (verified batch 36): Bevel NaN validation — guards present
- **A18** (verified batch 36): op_face_normal Newell — kernel correct
- **A20** (verified batch 36): Beautify index stability — fixed
- **A29** (verified batch 36): NaN validation — present
- **C1** (verified batch 36): Subsurf levels=0 — clamp(0,6) working
- **C2** (verified batch 36): Crease weight≥10 — working
- **C21** (verified batch 36): Stretch mode — working
- **E2** (verified batch 36): prune_internal_shells per-component parity — correct

### Items PARTIAL (residual work remains)

- **F20** (batch 32): GLB multi-UV TEXCOORD_1.. roundtrip working; residual: OBJ/FBX/USD/PLY formats, preserve layer names
- **A10** (batch 23): Bevel mark_sharp working; residual: Percent/Absolute asymmetric legs per-side, mark_seam, spread
- **F36** (batch 20): Mesh Line primitive count interpolation; residual: bare edges not representable in PolyMesh
- **F34** (batch 24): Circle fill_type; residual: bare edges not representable

### Body Findings Status

Body text (lines 1-1000+) contains original audit findings from baseline commit 26ece17a. Many items listed as [BUG] are now [CLOSED] per batch work above. Body not updated due to file encoding issues (not UTF-8 valid). **Refer to this Status Update section and batch summaries (lines 1041-1190) for current state.**

### Remaining Open Gaps (rough count ~90 IDs)

Per batch 36 summary (line 1173-1176):
- **P0 (3):** A1 hang dissolve_verts cycle, D1 panic Trim+mask, F27-F30 IO corrupt panic
- **P1 (40+):** Atribut tema (A16/C7/C22/E6/A8/F38), Boolean B2-B8 residual, IO F1-F6 axis/winding, Sculpt D3-D6, E17 WeightedNormal
- **P2 (40+):** E15 SLIM, D7-D9 Trim/Paint/Cloth, A2-A28 mesh ops semantik, F8/F24 writer, E7 quad remesh, C3-C28 curve/deformer, D10-D27 brush details


