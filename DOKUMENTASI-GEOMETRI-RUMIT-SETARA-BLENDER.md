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
### Yang sengaja TIDAK diambil (substrat tetap milik Aetheria)

- Struktur BMesh: half-edge + radial navigation (`l->radial_next`), `BM_elem_index_*`, flag `BMO_*`, CustomData layer offsets.
- Infra blenlib: `BLI_heap`/`BLI_mempool` (diganti struktur std yang setara di Rust), `IMesh` arena + GMP (kecuali keputusan terpisah di Â§2 Fase D).
- PBVH (Mesh/Grids/BMesh nodes), depsgraph, dna/curveprofile types sebagai tipe data â€” kurva profil bevel diimplementasikan sebagai nilai Rust biasa, bukan DNA struct.
- Konvensi f32 Blender â€” semua kernel ditulis ulang dalam f64 Aetheria dengan kebijakan kasus batas yang dinyatakan per test (aturan main no. 4).

### Verifikasi per kernel

Setiap K-item hanya boleh diklaim "setara" bila lulus oracle test-nya: satu mesh uji yang sama menghasilkan keputusan/output yang sama (flip sequence untuk K1, titik profil untuk K2, posisi center untuk K4, field displacement untuk K5, ketebalan terukur untuk K6) dalam toleransi yang ditulis di test tersebut. Tanpa oracle, status item tetap "parsial" apa pun rumus yang dipakai.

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
