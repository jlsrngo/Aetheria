# Kebutuhan Geometri Rumit Setara Blender — Daftar Kerja dari Audit Section 1

- **Tanggal:** 11 Desember 2026
- **Acuan audit:** perbandingan langsung kode Blender `github.com/blender/blender` @ `065ab41fcccc5451775000235a745af0d48f4cb2` (HEAD `main`, 11 Des 2026) vs Aetheria HEAD `63bae50`.
- **Ruang lingkup:** Section 1 (3D Modeling & Sculpting) — khususnya bentuk rumit: rambut, wajah, organik kompleks. Section lain (rigging, animasi, render) di luar dokumen ini.
- **Sifat dokumen:** daftar kebutuhan (bukan laporan status). Status tiap item adalah gap yang **terbukti dari pembacaan kode kedua sisi**, bukan klaim dokumen lama.

---

## 0. Definisi "setara" yang dipakai dokumen ini

| Tingkat | Arti | Target |
|---|---|---|
| **A. Hasil akhir setara** | Untuk input yang sama, bentuk/topolologi hasil akhirnya setara Blender pada kasus umum yang diuji | Wajib untuk semua item di dokumen ini |
| **B. Algoritma setara** | Kelas algoritma sama (mis. aturan Catmull-Clark, rumus FFD trilinear) | Dikejar untuk item yang ditandai `[B]` |
| **C. Workflow interaktif setara** | Pengalaman brush/editor setara Blender desktop | Hanya bila ditandai `[C]`; default proyek tetap headless/LLM-driven (dab/stroke deklaratif), jadi `[C]` berarti *setara perilaku*, bukan identik UX |

Item yang sudah setara algoritma dan **tidak perlu disentuh** (baseline audit): aturan subdivisi Catmull-Clark termasuk crease DeRose (`ops/subsurf.rs`), rumus SimpleDeform bend/twist/taper, Lattice FFD trilinear, katalog 40 operator BMesh (semua punya padanan fungsi), operator kecil (poke fan, circularize, flatten, dissolve dasar, connect family).

---

## 1A. Kernel Matematika yang Diambil dari Blender â€” Arsitektur Tetap Milik Aetheria

Bagian ini adalah jalur eksekusi yang disahkan untuk menutup gap di Â§1â€“Â§9: **ambil rumus/perilaku kernel dari kode Blender sebagai spesifikasi, tulis ulang secara idiomatik di atas substrat Aetheria (PolyMesh f64, sistem atribut, IR) â€” substrat Blender tidak ikut diport.**

### Aturan main (berlaku untuk semua kernel di bawah)

1. **Sumber kebenaran rumus = kode Blender pada pin `065ab41f`.** Setiap kernel mencantumkan file/fungsi Blender asalnya; rumus tidak dikarang dari ingatan.
2. **Tulis ulang, jangan salin teks.** Implementasi Rust baru di owner Aetheria dengan tipe Aetheria (`Vec3` f64, `PolyMesh`), bukan transliterasi C++.
3. **Definisi input diselaraskan eksplisit.** Rumus yang sama dengan input berbeda (mis. vertex normal rata-rata-sudut vs rata-rata-area) menghasilkan keputusan berbeda â€” metode input dicatat per kernel.
4. **Presisi dipertahankan f64** (keputusan sadar; Blender f32). Pada kasus batas di mana f32/f64 dapat memilih cabang berbeda, perilaku Aetheria didokumentasikan di test, bukan dianggap otomatis identik.
5. **Kebijakan degeneratif mengikuti kernel asal** (contoh: cost tak-hingga berarti "jangan flip"), diterjemahkan ke idiom Rust (`Option`/skip dengan alasan yang sama).
6. **Bukti penyetaraan = oracle test**: input uji yang sama dimasukkan ke rumus referensi (dihitung dari spesifikasi Blender) dan ke implementasi Aetheria; hasil harus cocok dalam toleransi yang dinyatakan per test. Tanpa oracle, item tidak diklaim setara.

### Kernel yang diambil (Section 1)

| # | Kernel (asal Blender @ `065ab41f`) | Yang diambil | Kondisi Aetheria kini | Owner |
|---|---|---|---|---|
| K1 | **Beautify cost** â€” `bmesh_beautify.cc`: `bm_edge_calc_rotate_beauty__angle` (delta sudut dihedral kedua triangulasi) + metode area `BLI_polyfill_2d_beautify`, driver heap steepest-descent + memori state per-edge (`EdRotState`) anti-loop | Rumus biaya angle & area, urutan pemilihan heap, aturan terminasi berbasis state-memory | Kriteria Delaunay lokal (jumlah sudut berhadapan > Ï€), maks 10 pass sekuensial â€” kernel berbeda, hasil bisa berbeda pada kasus tertentu | `core/geometry/src/core/model/ops/edge_ops.rs` |
| K2 | **Bevel profile & miter** â€” `bmesh_bevel.cc`: kurva profil superellipse per segmen, matematika miter inner/outer, iterasi `limit_offset` (reduksi offset otomatis saat tabrakan) | Fungsi titik profil per segmen; rumus titik miter; strategi iterasi clamp | Profil exact hanya untuk Z-prism; umum sector-fan 1-segmen | `core/geometry/src/core/model/ops/bevel/` |
| K3 | **Inset corner/even-offset** â€” `bmo_inset.cc` (detail diekstrak saat implementasi dari file yang sama) | Penanganan sudut saat offset (miter per sudut), koreksi even-offset | Offset polygon uniform di bidang face | `core/geometry/src/core/model/ops/inset.rs` |
| K4 | **Poke center modes** â€” `bmo_poke.cc`: `BM_face_calc_center_median`, `_median_weighted`, `_bounds`, + relative offset (skala offset = rata-rata jarak centerâ†’vert) | Ketiga rumus center + aturan skala relative-offset | Centroid (median) saja, offset absolut | `core/geometry/src/core/model/ops.rs` (`poke_faces`) |
| K5 | **Sculpt falloff & displacement per brush** â€” `editors/sculpt_paint/brush.cc` (evaluasi kurva falloff) + `brushes/*.cc` per mode (mis. `clay.cc`: proyeksi closest-to-plane Ã— strength Ã— factor) | Keluarga kurva falloff sebagai parameter; rumus displacement per mode dari file brush masing-masing | Satu falloff Wendland C2 untuk semua mode; rumus mode disederhanakan | `core/geometry/src/core/shaping/deform/sculpt.rs` |
| K6 | **Solidify even-thickness** â€” `MOD_solidify.cc`: koreksi offset agar jarak tegak lurus antar-shell konstan | Rumus koreksi ketebalan (faktor sudut antara arah offset dan normal) | Miter-clamping pseudonormal; exact hanya jalur prism | `core/geometry/src/core/shaping/deform/solidify.rs` |
| K7 | **Boolean robust predicates** â€” `BLI_mesh_boolean.hh`/`mesh_boolean.cc`: tanda determinan eksak untuk klasifikasi interseksi/on-surface | *Perilaku tanda* predikat (adaptif presisi, gaya Shewchuk) untuk klasifikasi; **bukan** kernel IMesh/GMP utuh â€” orkestrasi tetap BVH+repair Aetheria (keputusan Fase D di Â§2 tetap berlaku) | Toleransi absolut f64 | `core/geometry/src/core/csg/boolean/` |
| K8 | **Laplacian smooth iteration** â€” `bmo_smooth_laplacian.cc`: skema iterasi Laplacian dengan bobot & opsi preserve | Skema pembobotan iterasi (detail diekstrak dari file yang sama saat implementasi) | `smooth_laplacian_verts` versi sendiri | `core/geometry/src/core/model/ops/cleanup.rs` |
| K9 | **Triangulate quad criterion** â€” `bmesh_triangulate.cc`: pemilihan diagonal quad (terpendek/seimbang) | Kriteria pemilihan diagonal | `triangulate_faces` kriteria sendiri | `core/geometry/src/core/model/ops/convert.rs` |
| K10 | **Limited-dissolve angle criterion** â€” `bmo_dissolve.cc` mode limited | Kriteria sudut untuk melarutkan tepi coplanar | `simplify_coplanar_mesh` berbasis sudut (sudah sekeluarga) â€” selaraskan ambang & parameterisasi | `core/geometry/src/core/csg/boolean/repair/coplanar.rs` |
| K11 | **Sculpt per-brush kernels** — `brushes/grab.cc` (elastic grab: propagasi displacement via Laplacian coupling), `brushes/pose.cc` (rotasi FK per segmen tulang), `brushes/smooth_mask.cc` (blur nilai mask), `brushes/surface_smooth.cc` (masking sudut), `brushes/topology_slide.cc` + `bmesh_topology_rake.cc` (displacement sepanjang tangent flow) | Rumus displacement per brush dari file masing-masing (dieksrak per brush saat implementasi) | Semua mode ada sebagai varian `SculptMode`, tetapi satu rumus generik Wendland untuk semuanya (K5 adalah payungnya; K11 adalah penyelarasan per mode) | `core/geometry/src/core/shaping/deform/sculpt.rs` |
| K12 | **Anchored Laplacian deform** — `MOD_laplaciandeform.cc`: selesaikan sistem Laplacian dengan vertex terpaku sebagai anchor (deformasi harmonik dari defleksi anchor) | Skema solver + aturan anchoring dari file asal | **Tidak ada** — Aetheria hanya punya smoothing bebas (`smooth_laplacian_verts`), bukan deformasi terpaku | `core/geometry/src/modifiers/` (aplikator baru + dispatch stack) |
| K13 | **CorrectiveSmooth alignment** — `MOD_correctivesmooth.cc`: smoothing diterapkan pada delta terhadap rest shape, lalu diblend kembali | Rumus delta-vs-rest + faktor blend | Varian ada tetapi ditandai "approximated" di kodenya sendiri (`types.rs`) | `core/geometry/src/modifiers/` |
| K14 | **Shrinkwrap projection modes** — `MOD_shrinkwrap.cc`: nearest surface point (vertex/face), target-normal project, projected 2D, dengan offset math per mode | Matematika proyeksi + offset per mode (detail diekstrak dari file yang sama saat implementasi) | Satu mode proyeksi (`apply_shrinkwrap`) | `core/geometry/src/modifiers/` |
| K15 | **Array fit-to-curve arc-length** — `MOD_array.cc`: parameterisasi panjang busur kurva untuk fit-to-curve-length, object offset | Parameterisasi panjang busur + penempatan instans | Constant offset & radial saja | `core/geometry/src/core/model/ops/mirror_array.rs` |
| K16 | **Bevel vertex-only (vmesh)** — `bmesh_bevel.cc` jalur `vmesh_method`: bevel vertex via irisan bidang-bidang face tetangga (mode Fan/Intersect) | Matematika irisan bidang per vertex + aturan batas | Tidak ada jalur vmesh (hanya edge/face bevel jalur prism + sector-fan umum) | `core/geometry/src/core/model/ops/bevel/` |
| K17 | **Modeling placement kernels** — slide edges/faces di sepanjang loop/face (`bmesh` edgeloop/inline tools), loop-cut placement, subdivide fractal placement (seeded), proportional-editing falloff berbasis jarak graf (hanya bila transform interaktif dikejar) | Matematika penempatan sepanjang loop/edge + kurva falloff jarak-graf | `space_edge_loops_evenly` ada (tetangga dekat); slide/loop-cut/fractal/proportional belum ada sebagai kernel | `core/geometry/src/core/model/ops/` |
| K18 | **Knife cut** â€” `editors/mesh/editmesh_knife.cc`: potong mesh mengikuti polyline pisau (interseksi segmen pisau dengan edges/faces, lalu split sepanjang hasil interseksi) | Matematika interseksi segmen-bidang + aturan split hasil potong (detail diekstrak dari file yang sama saat implementasi) | **Tidak ada** â€” tidak ada operasi knife di `core/geometry/src/core/model/ops/` | `core/geometry/src/core/model/ops/` |
### Pendalaman per-op Section 1 (sub-kernel hasil ekstraksi file Blender)

- **Inset** (`bmo_inset.cc`, 1.378 baris): dua jalur terpisah â€” `bmo_inset_individual_exec` dan `bmo_inset_region_exec` â€” masing-masing dengan slot `thickness`/`depth`, ditambah interpolasi data loop dari face asal (`bm_interp_face_store`) dan penolong panjang edge rata-rata. Kernel yang diselaraskan: penanganan sudut per jalur (individual vs region), bukan satu rumus offset seragam.
- **Join triangles** (`bmo_join_triangles.cc`, 1.151 baris): graf neighbor-info per edge (`JoinEdgesNeighborInfo`), kriteria delimit (`DelimitData`: material/crease/sharp/seam/UV per `bm_edge_is_delimit`), dan reprioritisasi face berdasarkan error (`reprioritize_face_neighbors`). Aetheria `join_triangles` ada; kernel delimit + prioritas error adalah yang diselaraskan.
- **Bridge** (`bmo_bridge.cc`): penyelarasan rotasi loop terbaik antar dua loop (`bm_bridge_best_rotation`) sebelum penghubungan; mode `use_cyclic`/`use_merge`. Kernel: pencarian rotasi loop optimal.
- **Knife** (`editors/mesh/editmesh_knife.cc`, 4.933 baris â€” K18): inti algoritmanya adalah raycast BVH atas polyline potong, pengurutan hit sepanjang garis potong (`linehit_compare`), resolusi face bersama antar segmen, dan split face mengikuti hasil interseksi. Lapisan interaksi di sekitarnya (drawing, angle snapping, ortho locking) adalah `[C]` dan tidak diambil; kernel yang diambil hanya interseksi + split-nya sebagai operasi deklaratif.
- **Subdivide edgering** (`bmo_subdivide_edgering.cc`, 40 KB): subdivisi ring dengan tipe sudut quad â€” kernel: aturan interpolasi ring + penanganan quad corner; detail diekstrak saat implementasi.
- **Dissolve** (`bmo_dissolve.cc`): mode limited memakai kriteria sudut yang sama keluarga dengan K10; mode verts/edges/faces terpisah â€” Aetheria sudah punya ketiganya, yang diselaraskan adalah ambang limited-nya.
- **Primitive census**: Blender `bmo_primitive.cc` (98 KB) memuat cube/circle/cylinder/cone/grid/ico-sphere/uv-sphere/monkey/torus. Aetheria memiliki 32 fungsi `make_*` (box, cylinder, cone, sphere, torus, capsule, loft/sheet/sweep/thread/pipe/tube, garment, text, gear, ribbon) â€” cakupan lebihnya justru di generator prosedural; yang tidak ada padanannya adalah mesh monkey/Suzanne sebagai primitif bawaan.
### Yang sengaja TIDAK diambil (substrat tetap milik Aetheria)

- Struktur BMesh: half-edge + radial navigation (`l->radial_next`), `BM_elem_index_*`, flag `BMO_*`, CustomData layer offsets.
- Infra blenlib: `BLI_heap`/`BLI_mempool` (diganti struktur std yang setara di Rust), `IMesh` arena + GMP (kecuali keputusan terpisah di Â§2 Fase D).
- PBVH (Mesh/Grids/BMesh nodes), depsgraph, dna/curveprofile types sebagai tipe data â€” kurva profil bevel diimplementasikan sebagai nilai Rust biasa, bukan DNA struct.
- Konvensi f32 Blender â€” semua kernel ditulis ulang dalam f64 Aetheria dengan kebijakan kasus batas yang dinyatakan per test (aturan main no. 4).

### Verifikasi per kernel

Setiap K-item hanya boleh diklaim "setara" bila lulus oracle test-nya: satu mesh uji yang sama menghasilkan keputusan/output yang sama (flip sequence untuk K1, titik profil untuk K2, posisi center untuk K4, field displacement untuk K5, ketebalan terukur untuk K6) dalam toleransi yang ditulis di test tersebut. Tanpa oracle, status item tetap "parsial" apa pun rumus yang dipakai.

## 1C. Sensus GeoNodes: 293 file Blender vs GeoNodeKind Aetheria

Blender `source/blender/nodes/geometry/nodes/` berisi **293 file** pada pin `065ab41f`. Aetheria mengimplementasikan node sebagai varian `GeoNodeKind` (**87 varian** terhitung di `nodes/graph.rs`) dengan `FieldExpr` **75 varian** â€” bukan file-per-node, jadi perbandingan jumlah bersifat indikatif, bukan 1:1. Kategori terbesar Blender (dari listing tree): input ~37, curve ~26, mesh ~24, set ~22, grid ~17, grease pencil 8, sample 7, sdf 7, import 7, tool 6, field 5.

**Sudah tercover kuat:** input fields dasar, curve primitives/ops + topology fields (CornersOfEdge/FaceOfCorner/VertexOfCorner ada sejak G31), set/delete, mesh primitives, distribute, instances, atribut (store/rename/remove/blur/transfer/evaluate-on-domain), volume/SDF conversion, UV inputs, switch, join/realize, field reductions (average/min-max/variance).

**Yang belum ada padanannya (kernel yang perlu diambil/diimplementasi):**
- Sistem **bundle/closure/list** baru Blender (`node_geo_*bundle*`, `closure`, `combine_list`, `join_bundle`, `separate_bundle`, `evaluate_closure`) â€” model data nilai komposit yang tidak punya padanan di `FieldExpr` skalar saat ini.
- **Separate/combine** vector/color/rotation/scale â€” butuh sistem vector field (lihat Â§7 untuk sisi kurva).
- **Grid-operator family** (`node_geo_grid_*`, 17 file: advect, clip, curl, divergence, gradient, laplacian, median, poisson, prune, dilate/erode, topology_boolean) â€” Aetheria punya volume/SDF primitives dan solver Poisson di tempat lain, tetapi bukan sebagai node grid yang dapat dirangkai.
- **Evaluate lintas-geometri** (`evaluate_at_index`, `evaluate_closure`) dan sample cross-geometry penuh â€” sample same-mesh sudah ada versi terbatasnya.
- **Simulation node** sebagai zona state di graf (point-cache M03 sudah ada di motion, tetapi bukan sebagai node), **XPBD solver node**, **bake node** viewport.
- **Import nodes** (`import_csv/obj/ply/spz/stl/text/vdb`) â€” loader formatnya ada di IO Aetheria, bentuk nodenya tidak.
- **Gizmo/tool/viewer nodes** â€” by design di luar scope headless (UI).
## 1. Bevel mesh umum `[A]`

**Gap terverifikasi:** Blender `BM_mesh_bevel` (`source/blender/bmesh/tools/bmesh_bevel.cc`, 282 KB) adalah general offsetting engine: `_offset_type` (Amount/Percent/Width), `_profile_type` (Superellipse/Custom memakai `CurveProfile`), segments, miter inner/outer (Sharp/Patch/Average), spread, loop-slide, `clamp_overlap` iteratif dengan reduksi offset otomatis, harden normals, bobot per-vertex/edge, dan `vmesh_method`. Aetheria bevel sekarang: jalur exact (fillet melingkar/chamfer multi-segmen) hanya untuk Z-prism/box/cylinder; mesh umum memakai sector-fan 1 segmen dengan warning bila `segments > 1`.

**Kebutuhan:**
- Offset umum per-edge untuk manifold arbitrer: bangun profile ring per segmen (superellipse cukup untuk Fase A; custom `CurveProfile` sebagai Fase B bila dibutuhkan preset).
- Miter join inner/outer minimum: Sharp + Patch; Average menyusul.
- Clamp overlap: iterasi reduksi offset per-vertex/edge sebagaimana `limit_offset` Blender, bukan error total.
- Loop-slide dan harden-normals sebagai Fase B.

**Owner:** `core/geometry/src/core/model/ops/bevel/` (tambah jalur umum di samping jalur prism exact yang ada).
**Gate:** mesh arbitrer (bukan prism) dengan `segments = 3` menghasilkan ring profile yang watertight (`WT=true, NM=0`), simetris untuk input simetris, dan batas lebar tidak menembus permukaan tetangga.

## 2. Boolean robustnes `[A]`

**Gap terverifikasi:** Blender `mesh_boolean` memakai aritmetika **eksak GMP** (`BLI_mesh_boolean.hh`: "The boolean functions in `blenlib` use exact arithmetic, so require GMP"), mendukung hole-tolerant dan pemeriksaan self-intersection (`use_self`, multi-shape). Aetheria memakai f64 + BVH classify/assemble + pipeline repair ekstensif. Untuk manifold bersih hasilnya setara; untuk coplanar/degenerate/self-intersecting kelas robustnesnya berbeda.

**Kebutuhan (keputusan eksplisit diperlukan):**
- Opsi 1 (dianjurkan bertahap): perkuat jalur f64 — klasifikasi on-surface persis (toleransi terikat skala dari ukuran mesh, bukan konstanta absolut), penanganan coplanar via triangulasi konsisten + snap terverifikasi, dan diagnosa deterministik untuk kasus yang ditolak.
- Opsi 2: pertimbangkan kernel aritmetika eksak terbatas (rational terbatas pada klasifikasi interseksi) hanya bila kasus nyata menuntutnya — keputusan ini perubahan arsitektur dan butuh persetujuan terpisah.

**Owner:** `core/geometry/src/core/csg/boolean/`.
**Gate:** suite kasus delegatif (coplanar menumpuk, tangensial menyentuh, self-intersecting input) menghasilkan watertight atau error deterministik yang terdokumentasi — tidak pernah panic / hasil setengah jadi.

## 3. Inset & Extrude subset modes `[A]`

**Gap terverifikasi:** Blender `bmo_inset` (47 KB) mendukung inset faces/edges dengan `thickness`, `depth`, `individual`, mode boundary odd/even, `use_even_offset`; `bmo_extrude` mendukung extrude verts/edges/faces/region/mesh dengan `individual` dan opsi dissolve. Aetheria saat ini: `inset_faces` (polygon offset uniform + depth) dan `extrude_faces` (faces along normal/dir) saja.

**Kebutuhan:**
- Inset individual (tiap face offset sendiri, celah antar-face) dan inset edges.
- Extrude edges dan verts (region extrude untuk patch terhubung), opsi individual per pulau.
- Poke: tiga mode center Blender (median/median-weighted/bounds) + relative offset sepanjang normal.

**Owner:** `core/geometry/src/core/model/ops/` (`inset.rs`, `extrude.rs`, facade `ops.rs`).
**Gate:** tiap mode baru punya test geometri (mesh hasil watertight, volume/area terprediksi analitis untuk kasus kubus).

## 4. Fidelitas sculpt `[A]`, dyntopo lokal `[B]`

**Gap terverifikasi** (perbandingan `clay.cc` Blender vs `deform_sculpt` Aetheria):
- Blender: falloff **curve per-brush yang bisa diedit user**; faktor per-vertex dari `calc_factors_common_*` (termasuk automask: view-plane, barycentric, topology, face-set, mask, cavity); `clip_and_lock_translations` (symmetry/mask/face-set restrictions); plane kuas dari view/stroke; stroke dirangkai dengan spacing; dispatch per PBVH node (Mesh/Grids/BMesh) sehingga hanya node terdampak yang diproses.
- Aetheria: **satu** falloff Wendland C2 untuk semua 35 mode, loop whole-mesh per panggilan, rumus per-mode disederhanakan, tanpa automask/falloff-curve/stroke-spacing internal (pemanggil mengatur dab).

**Kebutuhan:**
- Falloff terparameter per mode (minimal: kurva ditentukan parameter `SculptParams` — smoothstep/Wendland/quadratic dapat dipilih, bukan hardcoded satu fungsi).
- Automask subset yang berdampak hasil: mask restriction (sculpt hanya di luar mask), face-set restriction, cavity orientation — memakai data yang sudah ada (mask attribute, face sets dari `SculptMode::FaceSets`).
- Stroke spacing: `deform_sculpt` menerima lajur stroke (daftar titik sepanjang path) dan menginterpolasi dab antar-titik, bukan satu titik.
- **Dyntopo lokal sejati**: retesselasi lokal saat stroke (split edge panjang + collapse edge pendek di region kuas saja, surface lama dipertahankan persis di luar region). `dyntopo_retessellate` saat ini melakukan remesh voxel **satu mesh penuh** sebagai fallback — itu mengubah topologi/distribusi vertex global dan tidak setara perilaku Blender. Perlu jalur lokal: `split_long_edges` yang sudah ada + collapse edge pendek lokal dengan guard normal/flip, dipole Python-free.

**Owner:** `core/geometry/src/core/shaping/deform/sculpt.rs` + `core/geometry/src/core/shaping/dyntopo.rs`.
**Gate:** sculpt stroke melengkung kontinu (bukan dab diskret) menghasilkan permukaan halus tanpa bekas dab; retesselasi lokal tidak mengubah geometri di luar radius kuas (hash vertex di luar region tetap).

## 5. Rambut: hair curves + grooming `[A]` (sebagian `[C]`)

**Gap terverifikasi:** pencarian `hair` di seluruh Geometry Nodes Aetheria = **nol hasil**. Yang sudah ada: simulasi (`particle_hair.rs`, XPBD strands di `core/motion`) dan render hair BSDF (`LOBE_HAIR`). Yang belum ada adalah rambut sebagai **objek kurva citizen geometri** ala Blender Curves:

**Kebutuhan:**
- Datablock kurva rambut: domain CurvePoint dengan atribut per-point yang terbukti sudah didukung kurva Aetheria sebagian (radius per-point sebagai atribut set sudah ada di nodes) — lengkapi dengan handle positions per-point sebagai data (bukan polylines polos), root reference ke scalp (guiding surfaces).
- Node/operasi kurva untuk rambut: interpolate curves (generate curls children dari guide), distribute points on faces sebagai akar, curve topology (endpoint/spline/handle — lihat §7).
- Operasi grooming deklaratif pengganti tool interaktif Blender (comb/smooth/straighten/length/shape/braid): minimum comb-direction, smooth, straighten, length scale/clamp — diimplementasikan sebagai operasi geometri atas kurva (bukan UI), konsisten headless-first.
- Integrasi simulasi: rambut hasil grooming/point-cache dapat masuk ke jalur strands/particle hair yang sudah ada tanpa konversi kehilangan radius.
- Render: helai kurva dengan radius → geometri tabung/BVH untuk render-gpu, atau kurva langsung di path tracer dengan hair BSDF yang sudah ada.

**Owner:** `core/geometry/src/nodes/` (kurva + node baru) + `core/scene-core` (datablock bila perlu) + `core/motion` (simulasi, sudah ada).
**Gate:** satu kepala uji dengan guide curves → interpolate → 2 gaya (lurus/keriting) → simulasi gerak kepala → render; panjang helai dan radius konsisten antar-frame, tanpa ledakan jumlah kurva yang tak terkendali.

## 6. Wajah: topologi animasi + kefasetakan `[A]` (sebagian `[C]`)

**Gap terverifikasi:** pemodelan wajah prosedural ada (primitif + sculpt + symmetrize + anchored visage), tetapi:
- Retopo umum (`quadrify`) adalah pairing berbasis cross-field umum; tidak ada penempatan edge-loop wajah sadar-landmark (kelopak, bibir, rahang) yang dibutuhkan deformasi ekspresi bersih. Blender tidak punya retopo wajah otomatis khusus — ini kebutuhan domain Aetheria, bukan porting.
- Tidak ada alur face-set extraction/masking lengkap sebagai data (mode sculpt FaceSets/Mask ada, tetapi extraction menjadi mesh terpisah + penguncian saat sculpt belum jadi satu workflow).
- Fitur wajah saat ini berat di material (baked visage). Geometri detail (mata/bibir/kelopak sebagai bentuk) bergantung pada sculpt prosedural manual per aset.

**Kebutuhan:**
- Landmark-guided retopo: `quadrify` menerima constraint loop/landmark opsional (kurva di permukaan) yang dihormati sebagai edge di hasil quad.
- Operasi face-set: extract connected face sets → mesh baru; restrict sculpt ke/di luar face set selain mask vertikal.
- Preset primitif wajah prosedural (bentuk mata/kelopak/bibir sebagai operasi SDF/deform berparameter) bila jalur produksi membutuhkannya — keputusan produk, bukan otomatis.

**Owner:** `core/conditioning/src/quad/` (retopo), `core/geometry/src/core/shaping/deform/sculpt.rs` (face sets), `core/geometry/src/core/csg/sdf.rs` (primitif wajah bila disetujui).
**Gate:** kepala uji dengan landmark loop → quad mesh mengikuti loop, deformasi ekspresi (shape keys) tanpa artefak lipatan di zona loop yang diberi constraint.

## 7. Curve editing data `[A]`

**Gap terverifikasi:** kurva Aetheria di level graf masih polylines; `GeoValue::Curve` belum membawa handle/radius per-point sebagai nilai graf penuh (PDF audit: "handle types & editor kurva belum"). Radius/tilt sebagai atribut set sudah berfungsi.

**Kebutuhan:**
- Tipe kurva berekstensi handle: posisi handle per point sebagai data domain kurva (bukan atribut longgar), dengan tipe handle (Auto/Free/Vector/Aligned) yang dihormati evaluasi.
- Node kurva: endpoint selection, spline type conversion, set handle type, curve topology (point neighbor indices sebagai field).
- Bevel/taper object references sebagai nilai graf (bukan hanya atribut radius).

**Owner:** `core/geometry/src/nodes/` (`value.rs`, `eval_curve.rs`, `geometry_set_ops.rs`).
**Gate:** kurva Bezier bertangkai yang diedit handle-nya menghasilkan evaluasi konsisten antar build serial/eksport GLB.

## 8. Solidify even-thickness + rim modes `[A]`

**Gap terverifikasi:** Blender `MOD_solidify` mendukung even thickness (koreksi offset agar ketebalan tegak lurus merata), rim fill modes (ngon/simple), dan crease pada rim. Aetheria solidify memakai pseudonormal berbobot sudut + miter-clamping, exact untuk Z-prism via trimmed caps; shell melengkung umum adalah aproksimasi.

**Kebutuhan:** mode ketebalan-merata (koreksi offset sepanjang contour normal) sebagai opsi di samping mode miter saat ini; rim crease sebagai atribut keluaran.

**Owner:** `core/geometry/src/core/shaping/deform/solidify.rs`.
**Gate:** pelat melengkung dengan ketebalan terukur konstan (deviasi < toleransi) di mode even-thickness.

## 9. Skala/performansi sculpt & retopo untuk mesh rumit `[B]`

**Gap terverifikasi:** `deform_sculpt` memindai seluruh vertex per panggilan (dengan adjacency dibangun ulang); quadrify adalah pipeline in-memory whole-mesh. Untuk mesh rumit (ratusan ribu–jutaan tris), pemanggil headless akan mendapati biaya per-dab dan per-retopo membengkak dibanding PBVH lokal Blender.

**Kebutuhan:** akselerasi lokal (BVH/grid lookup untuk vertex terdampak radius) di jalur sculpt; quadrify streaming/chunking hanya bila profil membuktikan perlu.

**Owner:** `core/geometry/src/core/shaping/deform/sculpt.rs`, `core/conditioning/src/quad/`.
**Gate:** benchmark geometri rumit (head ≥500k tris) dengan waktu per operasi yang terdokumentasi di `benchmarks/` (bukan klaim tanpa angka).

---

## 10. Urutan pengerjaan yang disarankan

| Fase | Isi | Nilai |
|---|---|---|
| **A — Hasil akhir** | §3 inset/extrude subsets, §1 bevel umum (profile+clamp), §8 solidify even-thickness | Menutup gap reproduksi model paling sering |
| **B — Fidelitas** | §4 falloff terparameter + automask subset + dyntopo lokal, §9 akselerasi sculpt | Kualitas sculpt rumit naik kelas |
| **C — Rambut & wajah** | §5 hair curves+grooming deklaratif, §6 landmark retopo + face-set workflow, §7 curve handles | Membuka kategori aset yang sekarang paling jauh dari Blender |
| **D — Keputusan besar** | §2 boolean robustnes (opsional kernel eksak terbatas) | Hanya bila kasus nyata menuntut; butuh persetujuan arsitektur terpisah |

## 11. Non-goals (sengaja tidak dikejar)

- Porting kode Blender (GPL) — semua implementasi ulang algoritmanya di owner crate masing-masing, sesuai aturan lisensi di `LAPORAN-MAPPING-KODE` lama dan `AGENTS.md`.
- Dyntopo/UI sculpting interaktif identik Blender desktop — targetnya perilaku setara lewat operasi deklaratif, bukan pengalaman pointer-for-pointer.
- Solver/physics domain final baru untuk Section 1 — simulasi rambut/bukan bagian dokumen ini selain integrasi kurva (§5).

## 12. Cara verifikasi berlaku untuk semua item

Per item: (1) test geometri dengan metrik (`WT=true, NM=0`, volume/area analitis, simetri), (2) bandingkan dengan referensi perilaku Blender pada commit yang sama (`065ab41f`) untuk kasus uji yang sama — hasil akhir dibandingkan, bukan kode, (3) `cargo check -p <crate> --tests` + `cargo test -p <crate>`, (4) commit per item (`feat(geometry): ... (parity G)`), (5) full gate `cargo check --workspace --tests` lalu `npm run test:fast` 1× di akhir rangkaian — sesuai `AGENTS.md` §2.

---

# Bagian II â€” Audit Sekali Jalan: Section 2â€“8 (pin Blender yang sama `065ab41f`)

Bagian I (Â§0â€“Â§12) mengaudit Section 1 secara mendalam. Bagian II ini adalah sensus untuk section tersisa dari daftar kemampuan produksi animasi (Grease Pencil, Rigging, Animation editors, Shading/UV, Physics, Rendering, Compositing/VSE) dengan kedalaman **inventarisasi terverifikasi + spot-read algoritma kunci per section** â€” bukan pembacaan baris-per-baris seluruh file (katalog Blender untuk section-section ini berjumlah ratusan file; kedalaman per file dinyatakan jujur per klaim di bawah). Prinsip yang sama berlaku: kernel diambil sebagai spesifikasi rumus, substrat tetap milik Aetheria, bukti penyetaraan = oracle test.

## II.1 Grease Pencil (Section 2) â€” backend setara besar, editor interaktif terbatas

- **Blender:** `editors/grease_pencil/` (GPv3: drawing, layers/frames, sculpt/paint tools, modifiers), `blenkernel` GP geometry, `editors/gpencil_legacy/` (beku). Inti datanya adalah stroke curves berekstensi atribut per-point (position, radius, opacity, color) per layer/frame.
- **Aetheria:** datablock GP di `core/scene-core/src/grease_pencil/`, operasi GP di `core/geometry/src/grease_pencil/`, GP geo-nodes teruji (`nodes/tests/grease_sdf.rs`).
- **Sudah ada (terverifikasi di kode):** `simplify_stroke`, `smooth_stroke`, `resample_stroke`, `offset_stroke_xy`, `triangulate_fill` (geometry), serta `gp_thickness`, `gp_tint`, `gp_tint_ramp` (scene-core).
- **Kernel yang masih perlu diselaraskan:**
  - Interpolasi antar-frame (inbetweening/tweening titik stroke antar keyframe) sebagai kernel tweening deklaratif â€” evaluasi frame saat ini masih hold (frame menampilkan stroke set ter-keyframe terakhir).
  - Penyelarasan semantik ambang simplifikasi yang sudah ada terhadap kriteria Blender (jarak + rasio) â€” kernel ada, parameterisasi yang diselaraskan.
  - Editor menggambar 2D interaktif penuh `[C]` â€” di luar target headless; yang dikejar hanya perilaku backend di atas.

## II.2 Rigging & Skinning (Section 3) â€” inti setara, dua kernel tersisa

- **Blender:** `animrig/intern/` (action, fcurve, keyframing, evaluation, pose, visualkey, bone_collections), `blenkernel` armature/constraint, `ikplugin/intern` (iTaSC + iksolver).
- **Aetheria:** `RigConstraint` sudah mencakup IkChain+pole, AimAt, CopyRot, **CopyTransforms, LimitRotation/LimitLocation**, ChildOf/space-switch (terverifikasi di `core/drivers/constraints.rs`), FABRIK/SDLS/2-bone di `solve/`, twist baking, shapekeys ARKit/viseme, whole-body IK (`solve/whole_body_ik.rs`).
- **Kernel yang masih perlu diselaraskan:**
  - Konvergensi iTaSC (Jacobian pseudo-inverse dengan posture task + joint-limit weighting sebagai kernel iterasi) vs solver whole-body Aetheria â€” selaraskan skema iterasi/bobot bila fidelitas pose kompleks dibutuhkan.
  - Mode inherit rotation/scale per-tulang dalam komposisi matriks pose (urutan evaluasi channel Blender di `animrig/evaluation.cc`).
  - Bone collections sebagai model data organisasi (tanpa matematika; nilai untuk workflow, bukan perilaku).

## II.3 Animation & Motion Editor (Section 4) â€” backend setara, editor ada dalam bentuk ringkas

- **Blender:** `animrig/intern/fcurve.cc` (evaluasi keyframe + auto-clamped handles), `fcurve_driver.cc` (driver), `keyframing*.cc`, `nla.cc`; editor di `editors/animation/`, `space_graph/`, `space_action/`, `space_nla/`.
- **Aetheria:** `core/motion/src/core/timeline/` lengkap (interpolation + F-Curve modifiers, driver_eval, coordinator NLA, mocap_import, tracking_solve, camera_solve); Studio `MotionEditorSuite` punya mode graph/dope/nla/drivers yang hidup.
- **Kernel yang masih perlu diselaraskan:**
  - Tipe handle Bezier sebagai data kurva (Auto/AutoClamped/Vector/Aligned/Free) dan perhitungan auto-clamped handles dari tetangga (Blender `fcurve.cc`): evaluator cubic-Bezier per-keyframe sudah ada di Aetheria (`eval_cubic_bezier`), tetapi konsep tipe handle belum ada padanannya — kernel yang diambil adalah aturan panjang handle, bukan evaluatornya.
  - Rumus per-tipe F-Curve modifier (Generator/Envelope/Cycles/Noise/Limits/Stepped/Smooth per `DNA_anim_enums.h`) dan urutan evaluasinya terhadap extrapolasi.
  - Blend-mode NLA (Replace/Add/Subtract/Multiply + influence + extrapolasi strip) sebagai rumus pencampuran nilai.
  - Aturan auto-keyframing (`keyframing_auto.cc`: channel mana ter-key saat transform) â€” spesifikasi perilaku, bukan kernel berat.
  - Kedalaman editor interaktif (seleksi keyframe, drag handle semantics) `[C]` â€” terbatas by design.

## II.4 Shading, Texturing & UV (Section 5) â€” backend setara, katalog node adalah ekor panjangnya

- **Blender:** `nodes/shader/nodes/` (~seratus file node), `render/intern/bake.cc` + multires bake, `editors/uvedit/`, paint image 3D di sculpt_paint.
- **Aetheria:** MaterialGraph IR + procedural (termasuk Worley/triplanar/multifractal), bake semua channel + mesh maps, paint canvas, LSCM unwrap + pack.
- **Kernel yang masih perlu diselaraskan:**
  - Katalog node shader per node (rumus node per file; sensus per node saat implementasi â€” yang sudah sekeluarga: noise families, fresnel, math nodes).
  - Margin/dilation bake (grow margin Blender vs `DilationMap` Aetheria â€” selaraskan semantik radius dan mode).
  - Tangent-space normal dari bake: konvensi glTF Y+ sudah dipakai kedua sisi; yang tersisa adalah kesetaraan basis pantul pada seam UV (dibuktikan oracle bake_gates yang sudah ada).
  - Shader Editor GUI `[C]` â€” minimal by design; kontraknya adalah IR DAG, bukan graf visual.
  - Sensus katalog: Blender memiliki **101 file** node shader pada pin ini; Aetheria memiliki **29 varian `NodeOp`**. Kategori yang belum ada padanannya antara lain: BSDF per-jenis sebagai node (glass/glossy/metallic/refraction/sheen/toon/translucent â€” di Aetheria tertampung sebagai parameter material/preset, bukan node), keluarga light nodes baru (light accumulation/evaluation/falloff/info, ray portal, IES), node raycast/shadow-raycast, vector displacement, wavelength/blackbody/bevel, keluarga volume (absorption/scatter/principled/coefficients), dan node kurva warna (color curves).

## II.5 Physics & Simulation (Section 6) â€” solver beda kelas yang disengaja, fluid penuh belum ada

- **Blender:** `simulation/intern/` (implicit mass-spring legacy `SIM_mass_spring.cc` + `hair_volume.cc` dengan Eigen/constrained-CG), cloth/softbody/particle_system/dynamicpaint di blenkernel, rigidbody (Bullet), `intern/mantaflow` (fluida).
- **Aetheria:** XPBD cloth + self-collision, strands + particle hair, Jolt rigid/ragdoll/character, partikel terintegrasi render, `volume_sim` + VDB.
- **Kernel yang masih perlu diselaraskan:**
  - Volumetric hair interaction (`simulation/intern/hair_volume.cc`, terverifikasi dari kode): grid kontinuum density/velocity (resampling titik helai ke grid, blend PIC/FLIP) dengan pressure-Poisson solve (Eigen CG) ala Petrovic/McAdams — kernel yang bisa diambil adalah transfer density/velocity + solve tekanannya bila kopling rambut-tebal dibutuhkan; Aetheria saat ini bertumpu pada strand XPBD per-helai tanpa kopling volumetrik.
  - Dynamic paint (transfer berat permukaan via kuas proksimitas) â€” belum ada.
  - Mantaflow: solver grid fluida penuh (advection semi-Lagrangian + pressure projection) â€” **belum ada dan bukan kernel kecil**; keputusan produk terpisah (sudah dicatat opsional sejak roadmap awal).
  - Catatan kelas: XPBD (position-based) vs implicit Euler Blender (mass-spring) menghasilkan perilaku numerik berbeda pada simulasi kaku â€” keduanya benar secara fungsional untuk targetnya; penyetaraan yang dikejar adalah perilaku (rest-shape, bent resistance), bukan kesamaan langkah solver.

## II.6 Rendering (Section 7) â€” kedua engine ada dengan padanan peran

- **Blender:** `intern/cycles/kernel` (path tracing, light tree, SSS random-walk, hair, OIDN denoiser), `draw/engines/eevee` (raytraced shadows/reflections, volumetrics, light probes, motion blur), `render/intern` (pipeline, bake).
- **Aetheria:** `core/render-gpu` (toon G-buffer, multi-light point/spot, CSM/PCSS, SSAO, DoF, bloom, AgX, volumetric & light-probe modules), `core/render-cpu` (path_cycles OpenPBR/SSS/hair/transmisi/MIS/light-tree, caustics, volume/VDB).
- **Kernel yang masih perlu diselaraskan:**
  - Denoiser: Aetheria sudah memiliki denoiser gaya-OIDN multi-skala Rust murni (`oidn_denoise.rs`: prefilter cross-bilateral + pyramid Laplacian 3-level + poles a-trous) di samping a-trous polos — beda kelas dari OIDN learned-kernel Intel tetap ada (analitik vs terlatih), jadi targetnya adalah anggaran kualitas visual yang dinyatakan jujur sebagai gap fidelitas, bukan ketiadaan fitur.
  - EEVEE raytrace/shadow tracing steps & reflection math vs pass SSGI/SSR Aetheria â€” selaraskan langkah tracing dan sampling pada pass yang setara.
  - Integrasi volumetrik GPU (raymarch froxel density) vs jalur volume CPU/VDB Aetheria â€” selaraskan intergrasi langkah pada jalur GPU bila dipakai.
  - Motion blur & depth-of-field sample weighting â€” samakan semantik waktu buka rana bila diaktifkan di jalur produksi.

## II.7 Compositing & Video Editing (Section 8) â€” backend ada, katalog node adalah ekor panjangnya

- **Blender:** `compositor/nodes/` (~seratus node), `sequencer/intern/` (`render.cc` 84 KB, `strip_retiming.cc`, efek & modifier strip, proxy/prefetch/cache).
- **Aetheria:** `CompositorGraph`/`CompNode` di scene-core, sequencer strips, AOV channels, mux FFmpeg; render per-frame + encode PNG/EXR tersedia (image sequence bisa dihasilkan, jalur utama tetap direct-to-video).
- **Kernel yang masih perlu diselaraskan:**
  - Katalog node compositor per node (glare, lens distortion, defocus, color balance, mask â€” rumus per node umumnya sederhana; sensus per node saat implementasi).
  - Strip retiming: kurva remap waktu strip (evaluasi waktu berskala) dari `strip_retiming.cc`.
  - Effects strip & strip modifiers:formula pencampuran antar-strip per tipe efek (cross dissolve family).
  - Proxy/prefetch/cache sequencer adalah infra performa, bukan kernel â€” tidak dikejar (render headless langsung).
  - Sensus katalog: Blender memiliki **87 file** node compositor pada pin ini; Aetheria memiliki **6 varian `CompNode`** (Blur, DilateErode, ColorBalance, BrightContrast, MixWith, MaskMultiply). Keluarga yang belum ada: keying (chroma/color/difference/luminance/distance/double-edge), distorsi (lens distortion, movie distortion, displace, corner-pin, plane-track deform, stabilize), matte/mask (box/ellipse/mask/ID/cryptomatte/double-edge), filter lanjutan (bilateral blur, bokeh blur/image, convolve, glare, kuwahara, inpaint, despeckle), dan operasi utilitas (crop, flip, rotate, scale, translate, pixelate, posterize, levels, normalize, viewer). Rumus per node umumnya sederhana (operasi citra per-piksel/uar) â€” yang mahal adalah luasnya katalog, bukan kedalaman tiap rumus.

## II.8 Kesimpulan Bagian II

Dengan Bagian I, peta kebutuhan setara-Blender kini lengkap dalam dua lapis: **Â§1Aâ€“Â§9** untuk geometri rumit (Section 1), dan **Â§II.1â€“Â§II.7** untuk tujuh section sisanya. Pola yang berulang di semua section sama: **katalog fungsinya sudah ada dan terbukti jalan; yang tersisa adalah (a) fidelitas kernel per algoritma, (b) ekor panjang katalog (node/shader/compositor/operator), (c) dua keputusan kelas-sistem (boolean eksak, fluida mantaflow), dan (d) permukaan interaktif yang memang sengaja tidak dikejar** oleh desain headless/LLM-driven. Tidak ada section yang tertinggal di nol â€” dan tidak ada section yang sudah 1:1 setara dengan Blender desktop.

## II.9 Domain tetangga yang ikut tercatat (di luar delapan section)

- **Format IO**: Blender `source/blender/io/` (usd, alembic, fbx, obj, ply, stl) vs Aetheria: conditioning io (obj/stl/glb/gltf/usda/usdz/urdf/mjcf/godot), geometry io (export glb/obj/stl/3mf/step/blend, import, alembic), render-cpu loaders. Gap utama: **FBX** (sengaja di-skip sebagai format lisensi/kompleksitas), PLY/SPZ hanya di sisi node import Blender (loader Aetheria sebagian ada). Alembic cache animasi sudah ada (M44 terverifikasi file-nya).
- **Vertex groups sebagai substrat**: mesh Aetheria **tidak memiliki vertex groups** (pencarian `vertex_group` di `core/geometry/src` = nol hasil); bobot skin hidup di rigging bindings. Dampaknya: modifier Blender berbasis vertex group (WeightVG edit/mix penuh, bevel weights, vertex-group-driven deform) hanya bisa didekati via atribut warna â€” keputusan substrat yang harus diambil sadar bila paritas itu dikejar, bukan gap kernel lepas.
- **Text objects**: sudah ada (`text_object.rs` + `make_text_3d`) â€” bukan gap.
- **Pointcloud**: sudah ada (`pointcloud.rs`, M27 terverifikasi) â€” bukan gap.

## II.10 Kesimpulan sensus lengkap

Dengan Bagian I + Â§1A/Â§1B/Â§1C + Bagian II ini, dokumen kini memuat sensus kebutuhan per section pada pin `065ab41f`: Section 1 pada kedalaman sub-kernel per op, Section 2â€“8 pada kedalaman inventaris + kernel kunci, ditambah domain tetangga di II.9. Yang tersisa adalah eksekusi per item (dengan oracle per kernel) dan refresh sensus ini setiap kali pin Blender bergeser â€” bukan pemetaan ulang dari nol.
