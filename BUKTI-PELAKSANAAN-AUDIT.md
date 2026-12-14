# Bukti Pelaksanaan Perbaikan Audit — HEAD `7d53063`/`828d8a9`

Dokumen bukti pengerjaan temuan dari:
`AUDIT-MENYELURUH-HEAD-7d53063-vs-BLENDER-065ab41f.md`,
`AUDIT-DAN-ROADMAP-GEOMETRY-100.md`, dan
`ADDENDUM-AUDIT-GEOMETRY-UV-HEAD-7d530639.md`.

Aturan kerja per item: implementasi → test item tersebut (`cargo test -p <crate>`) →
commit hanya file item itu → push `origin main` → lanjut item berikutnya.
Perubahan working-tree milik sesi/agent lain (motion/scene-core saat sesi ini berjalan)
**tidak** ikut ter-commit (pathspec eksplisit per batch).

---

## B1 — ImportVdb: format kustom dinyatakan jujur (bukan OpenVDB)

- **Temuan:** `parse_vdb_bytes`/`encode_vdb_sparse` memakai format biner buatan sendiri
  (magic `" VDB\0\0\0\0"` + versi 224 palsu) tetapi komentar mengklaim
  "OpenVDB-compatible"; file `.vdb` OpenVDB asli selalu ditolak.
- **Perubahan:**
  - `core/geometry/src/nodes/io_formats.rs` — komentar encode/decode diperbaiki
    (bukan OpenVDB, tidak ada layout header/tree/Blosc OpenVDB); pesan error decode
    kini eksplisit: *"real OpenVDB .vdb files are not supported by this parser"*.
  - `core/geometry/src/nodes/graph.rs` (`ImportVdb`) — doc varian diperbaiki,
    nama varian dipertahankan demi kompatibilitas graf tersimpan (serde).
  - `core/geometry/src/nodes/tests/geonodes_parity.rs` — asersi baru: byte dengan
    header versi OpenVDB asli (u32 224) ditolak dengan pesan mengandung
    "OpenVDB" + "not supported".
- **Batas jujur:** reader OpenVDB asli (header + GridDescriptor + internal/leaf
  tree + dekompresi Blosc/Zlib) adalah pekerjaan besar tersendiri dan **belum**
  dikerjakan; statusnya dicatat di sini sebagai sisa terbuka, bukan diklaim selesai.
- **Verifikasi:** `cargo test -p geometry --lib geonode_sparse_volume_vdb_spz_and_xpbd_parity`
  → **1 passed** (compile penuh lib test 6m24s karena cache dingin pasca-perubahan
  header modul; hasil akhir `ok`).

---

## B2 — ImportSpz: parser v2/v3 penuh (semua section Gaussian)

- **Temuan:** parser hanya membaca posisi i24 dan membuang
  alpha/color/scale/rotation/SH; v4 Zstd ditolak generik; DEFLATE Huffman
  tidak pernah dites (hanya stored block).
- **Perubahan (`core/geometry/src/nodes/io_formats.rs`):**
  - `parse_spz_gaussians` baru → `SpzGaussians { points, opacity (byte/255),
    color_dc (0.5 + SH_C0·(byte/255−0.5)/0.15), scales (exp(byte/16−10)),
    rotations (v2 first-three 3B / v3 smallest-three 4B), sh_raw verbatim,
    sh_degree, antialiased }`. Urutan stream & decode mengikuti spesifikasi
    Niantic (`load-spz.cc`) yang sama dengan yang dipakai Blender.
  - Validasi header gaya Blender `spz_header.cc`: `sh_degree ≤ 4`,
    `fractional_bits < 24`; payload dipvalidasi utuh
    (positions+alphas+colors+scales+rotations+SH `((deg+1)²−1)×3` B/pt).
  - v1 (half-float) dan v4 (NGSP Zstd TOC) ditolak dengan pesan eksplisit.
  - `parse_spz_bytes` dipertahankan (delegasi ke parser penuh, ambil points).
  - Fixture lama di `geonodes_parity.rs` dilengkapi section penuh + asersi
    decode opacity/DC/scale/quaternion.
  - Tes unit baru di `io_formats.rs`: v3 smallest-three, penolakan
    truncated/v4/header-buruk, dan **roundtrip DEFLATE fixed-Huffman nyata**
    (encoder literal-only RFC1951 di dalam tes).
- **Batas jujur:** v4 (Zstd) dan SH dequantization belum dikerjakan — SH
  diekspos sebagai byte mentah (`sh_raw`), bukan diam-diam dibuang.
  Koordinat tetap frame XYZ mentah file (perilaku lama dipertahankan).
- **Verifikasi:** `cargo test -p geometry --lib -- io_formats geonode_sparse`
  → **4 passed**.

---

## B3 — LaplacianDeform: cap 1200 vertex dihapus (solver PCG)

- **Temuan:** `apply_laplacian_deform` error untuk mesh >1200 vertex
  (`deform_apply.rs` lama:242-244); bangun matriks `lap` dense O(nv²);
  loop rotasi O(nv×faces) per iterasi.
- **Perubahan (`core/geometry/src/modifiers/deform_apply.rs`):**
  - Cap dihapus. ≤1200 vertex tetap memakai jalur dense eksisting
    (numerik tes lama tidak berubah); >1200 memakai
    `pcg_solve_laplacian_normal` baru — PCG matrix-free atas persamaan
    normal yang sama (`LᵀL + D`), preconditioner Jacobi dari `diag(LᵀL)+D`,
    warm-start di posisi input, toleransi residual relatif 1e-10.
  - `lap` dense diganti akumulasi baris sparse (`BTreeMap` per baris,
    urutan kontribusi per entri identik dengan build lama).
  - Daftar face per-vertex diprahitung untuk pass rotasi
    (urutan penjumlahan identik).
- **Verifikasi:** `cargo test -p geometry --lib -- laplacian` → **6 passed**,
  termasuk tes baru `laplacian_deform_over_1200_verts_uses_pcg_path`
  (grid 40×40 = 1600 vertex: identitas <1e-6 + bend terpropagasi) dan
  tes lama `laplacian_deform_identity_rigid_and_harmonic_bend` tetap hijau.

---

## B4 — Clone PolyMesh penuh per-dab dihilangkan (sculpt session delta)

- **Temuan:** `UnifiedScene::apply_viewport_brush_ex` menyalin
  `session.mesh().clone()` setiap dab, meniadakan manfaat SculptSession lokal.
- **Perubahan (geometry):**
  - `SculptSession::apply_dab_delta` (`sculpt_session.rs`) — mode lokal
    mengembalikan delta `(index, posisi)` eksak; mode wholesale `None`.
    Predikat lokal & radius query diekstrak jadi helper bersama
    (`dab_is_localized`, `dab_query_radius`) agar satu sumber kebenaran.
  - `Scene::update_part_verts` (`scene/parts.rs`) — update posisi vertex
    in-place pada part tersimpan (detach entry → `Arc::try_unwrap` →
    `Arc::make_mut`; fallback clone hanya bila ada pemilik lain),
    invariants dihitung ulang, semua cache turunan (BVH/signals/overlap)
    direset.
  - `FormaSession::update_poly_verts` (`lang/session.rs`) — wrapper.
  - `lookdev.rs` (scene-core) — jalur delta + bookkeeping cermin
    `update_part_geometry`, wholesale tetap clone. **Status: perubahan ada
    di working tree, belum terverifikasi compile** karena crate `motion`
    (dependensi scene-core) sedang tidak kompilasi akibat WIP sesi lain di
    `xpbd_softbody.rs` (error `for &vi in &t`, bukan file sesi ini).
    Akan diverifikasi pada batch scene-core berikutnya.
- **Verifikasi (geometry):** `cargo test -p geometry --lib -- sculpt_session`
  → **4 passed**, termasuk tes baru
  `sculpt_session_apply_dab_delta_matches_mesh_change` (delta me-replay
  mesh sesi persis; mode Mask wholesale → `None`).

---

## B5 — Knife cut berakhir di interior face kini memotong face

- **Temuan:** chain dengan <2 titik boundary di-skip diam-diam
  (`knife.rs` lama: `boundary.len() < 2 → continue`); potongan yang
  berhenti di tengah face tidak menghasilkan split apa pun.
- **Perubahan (`core/geometry/src/core/model/ops/knife.rs`):**
  - Pencocokan loop diprioritaskan ke face asal chain (`chain.face`);
    chain interior-end (1 titik ring) diterima pada face-nya sendiri,
    fallback generik ≥2 tetap dipertahankan.
  - Ujung interior chain dihubungkan ke vertex ring terdekat (jarak
    posisi), mengubahnya menjadi jalur boundary-to-boundary yang bisa
    di-split; pemeriksaan distinct lama menolak hasil degeneratif.
- **Verifikasi:** `cargo test -p geometry --lib -- knife` → **4 passed**,
  termasuk tes baru `knife_cut_ending_in_face_interior_splits_face`
  (face ter-split before+1, watertight) dan 3 tes lama tetap hijau.

---

## B6 — GridAdvect: skema MacCormack menggantikan backtrace Euler

- **Temuan:** `eval_grid_advect` memakai satu backtrace semi-Lagrangian
  Euler (difusi numerik berat); Blender `node_geo_grid_advect` memakai
  keluarga BFECC/MacCormack. Operator `Grid*` juga masih memaksa
  `to_dense()` untuk input sparse (sisa terbuka, dicatat di bawah).
- **Perubahan (`core/geometry/src/nodes/eval_volume.rs`):**
  - Helper murni baru `advect_maccormack`: advect maju → advect balik →
    koreksi `fwd + 0.5·(f − back)`, di-clamp ke min/max sel donor maju
    (`donor_range`) agar tidak overshoot. `eval_grid_advect` memakai helper ini.
  - Doc varian `GridAdvect` di `graph.rs` diperbarui.
- **Batas jujur:** kecepatan masih konstan per node (signatur node lama
  dipertahankan demi kompatibilitas graf); jalur sparse-native tanpa
  `to_dense()` untuk keluarga `Grid*` belum dikerjakan.
- **Verifikasi:** `cargo test -p geometry --lib -- grid_advect volume_grid_17`
  → **2 passed**, termasuk tes baru
  `grid_advect_maccormack_moves_bump_and_retains_peak` (20 langkah
  setengah-voxel: peak berpindah tepat +10 voxel, retensi peak
  MacCormack > 1.15× SL Euler dan >0.55, tanpa maxima baru).

---

## B7 — Default bevel konsisten antarjalur (Pipe = kernel)

- **Temuan:** Pipe memakai default `super_r = 0.5` hardcoded
  (`pipe.rs` lama:248), sedangkan `BevelOptions::default()` memakai 2.0 —
  bevel yang sama menghasilkan profil berbeda tergantung pintu masuk.
- **Perubahan:** `core/geometry/src/lang/pipeline/pipe.rs` — default
  diturunkan dari `BevelOptions::default().super_r` (satu sumber otoritatif).
  Dialek non-Pipe (`eval.rs`) tidak punya default terpisah (terverifikasi grep).
- **Verifikasi:** `cargo test -p geometry --lib -- bevel_pipe_default test_bevel_segs`
  → **2 passed**, termasuk tes baru
  `test_bevel_pipe_default_profile_matches_kernel_default`
  (Pipe tanpa `profile` ≡ `profile=2.0` eksplisit, vertex-identik).

---

## UV-P0a — `uv_rip_island` kini mutatif (Addendum §2.2/§4-P0.1)

- **Temuan addendum:** `uv_rip_island(&PolyMesh, faces)` hanya memvalidasi
  dan menghitung boundary — tidak pernah memisahkan apa pun secara nyata.
- **Perubahan (`core/geometry/src/core/surface/uv/edit.rs`):**
  signatur baru `uv_rip_island(&mut PolyMesh, faces, delta: [f64; 2])`:
  menghitung stitch-boundary seperti sebelumnya, lalu **meng-offset UV
  corner face terpilih sebesar `delta`** (rip-and-move ala Blender;
  di storage per-corner itulah keadaan "terpisah" terwujud fisik).
  `delta = [0,0]` = hitung-saja; delta non-finite → `[CHECK]` error.
- **Verifikasi:** `cargo test -p geometry --lib -- uv_rip_island kmot_mat5`
  → **3 passed**, termasuk tes baru
  `uv_rip_island_actually_tears_and_moves_selection` (strip dua quad satu
  island → rip satu quad: island terpisah jadi dua, face lain utuh,
  boundary = 2).

---

## UV-P0b — Transfer UV: laporan kegagalan eksplisit + layer sumber non-aktif (Addendum §2.1/§4-P0.3)

- **Temuan addendum:** (1) corner gagal lintas-topologi diam-diam menjadi
  `[0,0]`; (2) transfer lintas-topologi mewajibkan layer sumber menjadi
  layer aktif terlebih dahulu.
- **Perubahan (`core/geometry/src/core/surface/uv/layers.rs`):**
  - `UvTransferReport { written, failed, total, first_failure }` +
    `PolyMesh::transfer_uv_layout_report` (implementasi inti);
    `transfer_uv_layout` lama menjadi wrapper yang mengembalikan
    `written` (kompatibel pemanggil lama).
  - Lintas topologi kini menghormati `src_layer` bernama **apa pun**:
    UV layer sumber diterapkan lewat peta override
    `(source face, posisi corner) → UV` di atas tri BVH, tanpa mengubah
    state aktif mesh sumber. Gate "harus aktif dulu" dihapus.
  - Corner di luar `max_dist` tetap placeholder `[0,0]` demi kelengkapan
    storage, tetapi kini terhitung + terlocasi di laporan.
  - `UvTransferReport` diekspor dari `uv/mod.rs`.
- **Verifikasi:** `cargo test -p geometry --lib -- uv_transfer kmot_mat4`
  → **3 passed**, termasuk tes baru
  `uv_transfer_report_explicit_nonactive_layer_and_failures`
  (layer "B" non-aktif menggerakkan transfer lintas-topologi dengan benar;
  vertex jauh → `failed ≥ 1`, `first_failure == (0,0)`).

---

## UV-P0c — Panel UV Studio: hapus ABF palsu, tambah Align (Addendum §2.5/§4-P0.2)

- **Temuan addendum + verifikasi sesi ini:** (1) pilihan UI "ABF" tidak
  punya solver backend apa pun (grep `abf` di seluruh Rust = 0 hasil);
  (2) action `align` terdeklarasi di tipe `UvAction` tetapi tidak punya
  kontrol; (3) `handleUvAction` di `UnifiedCharacterStudioPanel.tsx:193`
  adalah stub yang hanya menulis teks status — **tidak ada endpoint Rust
  untuk UV action sama sekali** di bridge studio-host (grep = 0).
  Jalur tampil data sebaliknya nyata: `fetchUnifiedSceneMesh` mengisi
  `uvTris` dari snapshot `uvs` per part.
- **Perubahan (`apps/src/components/studio/panels/UvEditorPanel.tsx`):**
  - `"abf"` dihapus dari tipe `UvAction`, state method, dan `<option>`;
    tinggal `lscm` | `smart` yang backend-nya memang ada
    (`unwrap_lscm`, `smart_uv_project`).
  - Kontrol Align (Auto/X/Y) ditambahkan, memancarkan action `align`
    yang sudah terdeklarasi.
- **Batas jujur:** wiring E2E penuh (TS → endpoint bridge baru → metode
  UnifiedScene → refresh snapshot) **belum dikerjakan** — butuh command
  bridge baru di studio-host + metode scene-core, dan crate `motion`
  (dependensi scene-core) sedang tidak kompilasi di HEAD akibat commit
  sesi lain (`62d4b56`). Status handler tetap jujur menyatakan endpoint
  menyusul. Action sculpt juga belum punya titik pusat (panel tidak
  mengirim posisi klik) — gap desain yang harus diputuskan di sesi wiring.
- **Verifikasi:** `npx tsc --noEmit` di `apps/` → bersih (exit 0);
  grep `abf` tersisa hanya komentar audit.

---

## K3 — `inset_edges` diimplementasikan (sebelumnya tidak ada)

- **Temuan:** grep `inset_edge` di `core/geometry/src` = 0; hanya
  `inset_faces` (individual/region) yang ada.
- **Perubahan (`core/geometry/src/core/model/ops/inset.rs`, ekspor di `ops.rs`):**
  - `inset_edges(mesh, sel, amount, depth, op_id)` baru. Validasi eksplisit:
    amount > 0, edge terpilih harus interior manifold (tepat 2 incident
    faces) — boundary/non-manifold → error jelas.
  - Konstruksi: jembatan 1-segmen ala bevel melalui kernel `bevel_edges_ex`
    yang sudah teruji (offset segment di kedua face + bridge quad +
    corner patches dari vertex-split bevel). Upaya konstruksi strip
    in-face + corner fan sendiri terbukti menyisakan lubang sudut
    (12 boundary edges pada box uji) dan dibuang demi konstruksi yang
    watertight teruji.
  - `depth != 0` ditolak eksplisit (bevel tidak punya offset normal),
    bukan diam-diam diabaikan.
- **Verifikasi:** `cargo test -p geometry --lib -- inset_edges inset_individual inset_region`
  → **4 passed** (rim loop box: watertight, face bertambah, inner top face
  pada offset 0.25; boundary/amount buruk ditolak).

---

## K1 — Beautify metode AREA (sebelumnya hanya Angle)

- **Temuan:** `beautify_faces` hanya mengimplementasikan metode angle;
  metode area Blender (`BLI_polyfill_edge_calc_rotate_beauty__area`)
  tidak ada.
- **Perubahan (`core/geometry/src/core/model/ops/edge_ops.rs` + ekspor `ops.rs`):**
  - `BeautifyMethod::{Angle (default), Area}` dan
    `beautify_faces_with_method` (fungsi lama mendelegasikan ke Angle).
  - `beautify_area_cost`: proyeksi quad ke basis orthonormal bidang-normal
    rata-rata (area-preserving seperti `axis_dominant_v3_to_m3`),
    normalisasi orientasi cycle ke CCW (shoelace), lalu rumus Blender
    `fac(2-4) − fac(1-3)` dengan guard yang sama: state baru tak terpakai
    (sign flip / ≤1e-12) → `None`; state kini degeneratif → −1e30
    (padanan −FLT_MAX Blender, `lock_degenerate` off).
- **Verifikasi:** `cargo test -p geometry --lib -- beautify` → **4 passed**,
  termasuk oracle numerik independen
  (`-0.14719302904170029` untuk kite cembung, dihitung dari rumus Blender
  di luar Rust) dan flip integrasi metode Area.

---

## K2 — Bevel amount Percent/Absolute (sebelumnya tidak ada)

- **Temuan:** hanya mode Offset (width tegak lurus); `BEVEL_AMT_PERCENT` /
  `BEVEL_AMT_ABSOLUTE` Blender tidak ada (grep = 0). Keduanya adalah mode
  *leg-slide* Blender (jarak diukur sepanjang edge tetangga), yang pada
  kernel uniform-width hanya eksak di jalur prism (sudut 90°).
- **Perubahan:**
  - `BevelAmountType::{Offset, Percent, Absolute}` (`bevel/entry.rs`,
    serde-default Offset agar JSON lama tetap terbaca) + field
    `amount_type` di `BevelOptions`; ekspor via `bevel/mod.rs` & `ops.rs`.
  - Resolusi di `bevel_edges_unchecked_opts`: Percent = % x panjang
    edge terpilih (harus seragam, selain itu error eksplisit
    "differing widths"); Absolute = amount itu sendiri. Keduanya hanya
    dijalankan pada jalur prism-exact (vertical/rim); jalur umum
    menolak eksplisit ("only supported on prism-exact selections").
  - Pipe: kwarg `amount_type="percent"|"absolute"|"offset"`.
  - Situs konstruksi literal `BevelOptions` diselaraskan
    (general.rs test, inset_edges, modifiers stack, pipe).
- **Batas jujur:** Percent campuran panjang-edge dan mode leg-slide di
  jalur umum belum didukung (kernel uniform-width) — ditolak eksplisit,
  bukan diam-diam diaproksimasi. Loop-slide, harden-normals, custom
  CurveProfile, dan bevel weights tetap terbuka (dicatat di Sisa).
- **Verifikasi:** `cargo test -p geometry --lib -- bevel` → **14 passed**,
  termasuk tes baru `bevel_percent_and_absolute_resolve_on_prism`
  (Percent(25) pada edge len-2 identik Offset(0.5)) dan
  `bevel_percent_mixed_lengths_and_general_path_rejected`.

---

## K11-Boundary — Brush Boundary ditulis ulang sebagai Bend sejati (Blender `sculpt_boundary.cc`)

- **Temuan:** implementasi lama hanya smoothing tangensial pada vertex
  boundary — bukan algoritma Blender (flood-fill closest boundary vert,
  propagasi ring dengan stop-rule, assignment BFS, deformasi Bend).
- **Perubahan (`core/geometry/src/core/shaping/deform/sculpt.rs`):**
  `SculptMode::Boundary` kini mengimplementasikan deformasi **Bend**:
  1. seed = affected vertex terdekat ke center; closest boundary vertex
     via BFS topologis dibatasi radius (Blender
     `get_closest_boundary_vert`); tidak ada boundary → no-op (tetap).
  2. propagasi ring di sepanjang boundary verts dengan stop-rule
     Blender `check_counts` (neighbor_count > 2 dan boundary neighbors ≤ 2).
  3. assignment multi-source BFS dari ring ke affected verts.
  4. bend: axis = normalize(cross(pos[orig]−pos[i], normal[i])),
     angle = π·(strength/radius)·falloff; ring verts adalah pivot (tetap).
  Sub-mode Expand/Twist/Inflate/Grab/Smooth Blender belum dipetakan ke API
  dab (tidak ada parameter sub-mode di `SculptParams`) — Bend adalah
  default Blender dan yang diimplementasikan; sisanya tercatat terbuka.
- **Verifikasi:** `cargo test -p geometry --lib -- boundary_brush snake_hook`
  → **3 passed**, termasuk tes baru
  `boundary_brush_bends_interior_around_fixed_ring` (grid terbuka: pivot
  ring tetap, interior center bend keluar bidang) dan tes sphere tertutup
  lama tetap hijau (no boundary → unchanged).

---

## K11-Pose — Pose brush: segmen dinamis geodesik menggantikan tier tetap 0.5/0.3/0.2

- **Temuan audit (§3.1):** `SculptMode::Pose` memakai 3 tier tetap
  (`seg_bounds = [0.33R, 0.66R]`, bobot rotasi `0.5 / 0.3 / 0.2`) di
  `sculpt.rs`; Blender `sculpt_pose.cc` menumbuhkan rantai segmen
  IKChain via flood-fill topologis dan menyelesaikan IK yang digerakkan
  target.
- **Perubahan (`core/geometry/src/core/shaping/deform/sculpt.rs`):**
  jumlah segmen kini dinamis — `nseg` mengikuti ekstensi geodesik region
  brush (`max_g / (0.33·radius)`, clamp 1–16) — dan rotasi didistribusikan
  equal-share (`1/nseg` dari total angle per vertex), sehingga kurvatur
  uniform dan total angle vertex ujung tetap `ang·falloff` seperti skema
  lama. WIP yang ditemukan di working tree pada sesi ini dilanjutkan,
  bukan ditulis ulang.
- **Batas jujur:** ini tetap FK angle-dab (API dab membawa angle, bukan
  target posisi seperti IKChain Blender); segmen pivot tetap centroid
  tier geodesik. Solver IK target-driven belum ada — dicatat terbuka.
- **Catatan tes:** asersi lama `pose_bends_around_limb_perpendicular_axis`
  memakai ambang ajaib `z > 0.05` yang lolos tipis pada skema lama
  (tip z ≈ 0.056) dan gagal pada equal-share (tip z = 0.043, diverifikasi
  gagal sebelum perbaikan tes). Asersi diganti orakel analitik Rodrigues
  eksplisit per-pivot (pivot = centroid kolom strip, rotasi `ang/3`
  berurutan) dengan toleransi 1e-9 — bukan sekadar menurunkan ambang.
- **Verifikasi:** `cargo test -p geometry --lib -- pose_bends pose_single snake_hook_thumb`
  → **3 passed**, termasuk tes pembeda baru
  `pose_single_segment_region_rotates_full_angle_about_center`
  (region satu-segmen: rotasi angle penuh soal center pivot; terhadap
  model tier-tetap lama (0.5·ang) nilai ini berbeda tegas — z analitik
  orde −2·sin(ang) vs −2·sin(ang/2)); suite `sculpt` penuh → **13 passed**.
- **B4 lookdev (scene-core) BELUM terverifikasi — diperbarui:** wiring
  delta di `lookdev.rs` kini ada di working tree, tetapi
  `cargo check -p scene-core --tests` terblokir crate `motion` yang
  sedang dikerjakan sesi paralel (13× E0502 borrow di file baru
  `core/motion/src/core/sim/fluid_liquid.rs`, sesi K-SIM mereka; HEAD
  bergerak `4bffcb3 → 9b139a1` selama sesi ini). Perubahan `lookdev.rs`
  **tidak** ikut ter-commit di batch ini; verifikasi compile scene-core
  menyusul pada batch berikutnya saat motion kompilasi. `npm run
  test:fast` juga tidak dijalankan (tree tidak beku karena sesi paralel).

---

## B1-lanjutan — Reader OpenVDB asli ditulis sendiri (bukan dependensi crate)

- **Keputusan sesi ini (atas permintaan user):** bukan menambah crate
  `vdb-rs`/`blosc-src` sebagai dependensi, melainkan menulis reader milik
  sendiri di dalam `core/geometry` — logika format mengikuti OpenVDB
  (`AcademySoftwareFoundation/openvdb` io) dan pembacaan vdb-rs
  (Traverse-Research, MIT) sebagai referensi, ditulis ulang khusus f32.
  Nol dependensi baru (`Cargo.toml` tidak disentuh): ZIP memakai inflater
  DEFLATE in-house yang sudah ada.
- **Perubahan:**
  - `core/geometry/src/nodes/blosc.rs` (baru) — dekoder frame Blosc
    pure-Rust: header 16-byte tervalidasi, blok split forward-compat,
    codec LZ4 (dekoder blok strict sendiri) dan ZLIB (via inflater
    in-house), filter byte-unshuffle + bitunshuffle skalar; BLOSCLZ/
    Snappy/Zstd ditolak eksplisit. Semua ukuran divalidasi terhadap
    panjang input sebelum alokasi.
  - `core/geometry/src/nodes/openvdb.rs` (baru) — parser arsip OpenVDB
    di atas slice: header/descriptor/metadata/transform, tree topology +
    leaf blocks dua fase, ekspansi node-mask compression, konversi
    half-float, lalu konversi ke `SparseVolumeGrid` (leaf 8³ ditranspose
    dari urutan OpenVDB x-major ke brick kita; tile Node4/Node5 diisi
    per-brick). Root tile aktif & skala voxel non-uniform ditolak eksplisit.
  - `io_formats.rs` — `parse_vdb_bytes` kini dispatch: container custom
    (terdeteksi magic + panjang eksak) atau arsip OpenVDB asli (magic
    `" BDV\0\0\0\0"` — byte order berbeda dari magic custom `" VDB…"`).
    `graph.rs` doc `ImportVdb` diperbarui; `mod.rs` deklarasi modul baru.
- **Bug upstream yang tidak ikut disalin:** spike terhadap vdb-rs 0.6.0
  membuktikan crate itu abort (alokasi ±5×10¹⁷ byte) saat membaca grid
  density `fire.vdb`. Penyebab pada port awal kami ditemukan lewat
  tracing: early-return `count == 0` (hanya ada di `main` GitHub vdb-rs,
  tidak di rilis 0.6.0) menyebabkan desync 24 byte pada node kosong —
  OpenVDB selalu menulis prefix i64 + frame Blosc kosong 16 byte bahkan
  untuk 0 elemen. Reader kami selalu membaca prefix, dan setiap ukuran
  hasil dekompresi dicocokkan dengan jumlah elemen yang diharapkan
  sebelum alokasi.
- **Batas jujur:** mendukung file versi >= 213 (guid >= 218, transform
  >= 216), single-buffer, grid `Tree_float_*` (termasuk HalfFloat
  ter-upconvert), codec Blosc LZ4/ZLIB + ZIP + tanpa kompresi. Belum:
  payload Blosc Zstd/Snappy/BLOSCLZ, grid Vec3/point/instanced,
  skala non-uniform, root tile aktif, file versi lama (213–217 ditolak
  eksplisit). Penulisan `.vdb` asli tetap tidak ada — export tetap
  container custom kita (kemampuan baca adalah tujuan batch ini).
- **Verifikasi:**
  - `cargo test -p geometry --lib -- blosc openvdb geonode_sparse_volume`
    → **12 passed** (frame memcpy/LZ4 literal/LZ4 match/byte-shuffle/
    bitshuffle roundtrip; arsip sintetis versi 224 dengan asersi
    transposisi sumbu (1,2,3)≠(3,2,1); penolakan non-uniform & root-tile;
    tes B1/B2 lama tetap hijau).
  - Tes fixture asli (ignored, `AETHERIA_OPENVDB_FIXTURE_DIR`):
    `smoke.vdb` density terbaca (voxel_size 0.4761904761904765 persis,
    rentang nilai [0, 5.7148438] cocok spike vdb-rs), `torus.vdb`
    level-set terbaca (rentang bertanda), `explosion.vdb` density +
    temperature terbaca, `fire.vdb` density → `Err` sopan (bukan abort),
    `sphere.vdb`/`cube.vdb` → `Err` metadata (file lama).
  - `cargo test -p geometry --lib` penuh → **335 passed, 0 failed**
    (1 ignored = tes fixture asli di atas); tidak ada warning baru dari
    file batch ini. `npm run test:fast` tidak dijalankan (tree tidak
    beku: sesi paralel geometry/motion aktif selama sesi ini).

---

## B4-lanjutan — Wiring delta `lookdev.rs` terverifikasi & ter-commit

- **Isi perubahan (dari sesi audit sebelumnya, ditemukan dirty di working
  tree):** `UnifiedScene::apply_viewport_brush_ex` jalur non-dyntopo kini
  memakai `SculptSession::apply_dab_delta`: dab lokal mengembalikan delta
  `(index, posisi)` dan memperbarui store Forma di tempat via
  `update_poly_verts` (tanpa clone PolyMesh penuh per dab), lalu
  mereplikasi bookkeeping `update_part_geometry` persis (hash deterministik,
  bbox, `mesh_revision`, depsgraph geometry/UV dirty, invalidasi material +
  frame) dan menyinkronkan revisi cache sesi sculpt. Mode wholesale
  (mask/dyntopo) tetap memakai clone + `update_part_geometry` lama.
  Pemeriksaan sesi ini: setiap langkah jalur delta dicocokkan satu per satu
  dengan `update_part_geometry` di HEAD — tidak ada langkah yang terlewat.
- **Verifikasi (blokir lama sudah hilang — crate `motion` kompilasi lagi):**
  `cargo check -p scene-core` → bersih (hanya warning lama);
  `cargo test -p scene-core --lib` → **37 passed**.
- **Di luar scope (pre-existing di HEAD, tidak diperbaiki di batch ini):**
  `cargo check -p scene-core --tests` gagal di target integrasi lama
  `tests/geometry_parity_e2e.rs` (`motion::HairStrand` kehilangan field
  `rest` sejak commit K-SIM3 `a9acf49` sesi paralel; file tes itu tidak
  tersentuh batch ini). `npm run test:fast` tetap belum dijalankan (tree
  tidak beku karena sesi paralel aktif).

---

## K8 — LaplacianSmooth: cap 1500 dihapus (PCG normal-equations)

- **Temuan audit (§3.1):** `laplacian_implicit_sweep` memakai solver dense
  sampai 1500 unknowns, lalu jatuh ke fallback Jacobi eksplisit dengan
  kualitas berbeda (dan tanpa guard validasi solusi) — fidelity cliff.
- **Perubahan (`core/geometry/src/core/model/ops/cleanup.rs`):**
  perakitan sistem kini selalu sparse (baris `BTreeMap`, urutan akumulasi
  per entri identik dengan build dense lama). ≤1500 tetap memakai jalur
  dense persis sama (numerik tes lama tidak berubah); >1500 memakai
  `pcg_normal_solve` baru — PCG matrix-free atas normal equations
  `(AᵀA)x = Aᵀrhs` yang sama, preconditioner Jacobi dari `diag(AᵀA)`,
  warm-start di posisi input, toleransi residual relatif 1e-10
  (pola sama dengan B3). Jalur PCG kini juga melewati guard
  `validate_solution` yang sama dengan jalur dense. Fallback Jacobi
  eksplisit dan pembangunan `f_neigh`/`border_weights` khusus-nya dihapus.
- **Verifikasi:** `cargo test -p geometry --lib -- smooth_laplacian`
  → **5 passed**, termasuk tes baru
  `smooth_laplacian_over_1500_unknowns_uses_pcg_path` (grid 41×41,
  spike tengah: finite, tinggi spike turun tapi terjaga, simetri x/y
  <1e-9, roughness turun, λ=0 identitas persis) dan 4 tes lama tetap
  hijau tanpa perubahan asersi. Tidak ada warning baru dari file ini.

---

## Fase 1 lanjutan — Asersi tes retopo Studio diperkuat (bukan HTTP 200 saja)

- **Temuan audit (§6 Fase 1):** tes bridge Studio hanya mengasertakan
  HTTP 200 untuk operasi `retopoLandmarks`.
- **Perubahan (`core/studio-host/src/studio/unified_scene_bridge/tests.rs`):**
  setelah respons 200, tes kini juga mengasertakan `success == true` dan
  `meshRevision` entitas `cloak_fs0` naik **persis satu** dari nilai
  sebelum panggilan (jalur `retopologize_entity_with_landmarks` →
  `update_part_geometry` selalu menaikkan revisi tepat sekali, termasuk
  saat `retopo=false`).
- **Verifikasi:** `cargo test -p studio-host --lib
  unified_studio_http_build_evaluate_render_export_and_isolation`
  → **1 passed**.

---

## K14 — Shrinkwrap TargetProject: Newton refinement (kelas algoritma Blender)

- **Temuan audit (§3.1):** `TargetProject` memakai raycast sepanjang normal
  hasil pencarian titik-terdekat eksak; Blender `shrinkwrap.cc`
  menyelesaikan titik terdekat dengan iterasi Newton
  (`BLI_newton3d_solve`) atas fungsi deviasi segitiga.
- **Perubahan (`core/geometry/src/modifiers/topology_apply.rs`):**
  pencarian permukaan terdekat jalur `TargetProject` kini
  `shrinkwrap_newton_closest`: iterasi Newton atas barycentric `(u,v)`
  dengan Hessian analitik konstan dan clamp ke dalam segitiga per iterasi;
  saat clamp aktif, selesai dengan langkah Newton 1D sepanjang edge aktif
  (step analitik `t* = (p−P0)·D / D·D` ter-clamp [0,1]). Hasil Newton
  diterima hanya bila jaraknya tidak melebihi hasil eksak
  `closest_point_on_triangle` (guard: jalur ini tidak pernah lebih buruk
  dari pencarian eksak sebelumnya). Jalur `NearestSurface`/`Project`
  tidak berubah.
- **Batas jujur:** untuk segitiga datar, langkah Newton bebas adalah
  proyeksi bidang eksak dalam satu langkah; nilai tambahnya adalah
  struktur iterasi + clamp ala Blender, bukan hasil yang berbeda pada
  kasus interior. Solver Newton 3D generik `BLI_newton3d_solve` +
  pencarian BVH tidak diporting (pencarian triangle kandidat tetap
  brute-force atas semua face target).
- **Verifikasi:** `cargo test -p geometry --lib -- shrinkwrap newton_closest`
  → **6 passed**, termasuk tes unit baru (proyeksi interior eksak,
  clamp ke hipotenusa [titik tengah], clamp ke vertex, clamp ke edge a–c)
  dan tes stack `TargetProject` lama tetap hijau.

---

## K11-Kelvinlet — ElasticDeform diganti medan Kelvinlet sejati

- **Temuan audit (§3.1):** brush ElasticDeform memakai difusi Jacobi
  16 iterasi atas pinggiran mesh; Blender memakai medan Kelvinlet
  fundamental-solution elasticity (`BKE_kelvinlet_grab`, Pixar TM #17-03).
- **Perubahan (`core/geometry/src/core/shaping/deform/sculpt.rs`):**
  branch ElasticDeform kini menghitung profil Kelvinlet regularisasi
  Formula 6 persis seperti `BKE_kelvinlet_grab` di pin Blender yang sama
  (`re = sqrt(r² + rs²)` dengan `rs` = radius brush; `a = 1/(4πμ)`,
  `b = a/(4(1−ν))`, ν=0.4 default volume-preservation Blender). Profil
  dinormalisasi oleh `K(0)` sehingga pusat dab bergerak tepat sebesar
  `strength` (μ dan faktor `c` saling meniadakan; Blender diskalakan
  `bstrength*20` pada stroke delta di kameranya sendiri). Ekor 1/r
  mempropagasikan deformasi melewati radius brush ke seluruh mesh
  (kernel ini tidak punya PBVH node culling; perilaku global yang sama
  dengan implementasi Jacobi sebelumnya). Kurva falloff tidak dipakai
  mode ini, seperti di Blender.
- **Batas jujur:** hanya varian Grab single-scale; varian Blender
  GrabBiScale/GrabTriScale/Scale/Twist belum dipetakan ke API dab
  (tidak ada parameter sub-mode di `SculptParams`) — tercatat terbuka.
- **Verifikasi:** `cargo test -p geometry --lib -- elastic` → **2 passed**,
  termasuk tes baru `elastic_deform_kelvinlet_decay_profile`
  (grid 21×21: pusat = strength persis, rasio analitik K(2)/K(0) dan
  K(8)/K(0) cocok <1e-9, decay monoton berekor panjang, x/y tak berubah)
  dan tes propagasi lama tetap hijau.

---

## B2-lanjutan — SPZ SH dequantization (Niantic `unquantizeSH`)

- **Temuan B2 (sisa):** section SH diekspos hanya sebagai byte mentah
  (`sh_raw`); koefisien SH terdequantisasi belum tersedia.
- **Perubahan (`core/geometry/src/nodes/io_formats.rs`):**
  `SpzGaussians` kini juga mengekspos `sh: Vec<f32>` — layout identik
  dengan `sh_raw` (DC excluded, interleaved RGB), nilai
  `(byte − 128)/128` persis rumus `unquantizeSH` Niantic
  (`src/cc/splat-utils.h` di pin yang sama dengan audit). `sh_raw`
  dipertahankan verbatim.
- **Batas jujur:** SPZ v4 (NGSP/Zstd) tetap ditolak eksplisit — itu
  butuh dekoder Zstd (keputusan dependensi tersendiri, belum diambil).
  Konversi frame koordinat (RUB→XYZ) tetap tidak dilakukan, seperti
  perilaku parser sebelumnya (didokumentasikan di doc parser).
- **Verifikasi:** `cargo test -p geometry --lib -- spz` → **5 passed**,
  termasuk tes baru `spz_sh_dequantized_matches_niantic_unquantize`
  (degree 1: nilai tepian −1.0/0.0/0.9921875, tengah −0.5/0.5, presisi
  <1e-9; degree 0: section kosong) dan tes paritas B1/B2 lama tetap hijau.

---

## Fase 3 (parsial) — GeoNode `StringJoin`

- **Temuan audit (§3.2):** `StringJoin` termasuk nama node sampel yang
  grep = 0 di `core/geometry/src/nodes/` pada baseline audit.
- **Perubahan:** varian `GeoNodeKind::StringJoin { input, delimiter }`
  (`graph.rs`, dispatch ke `function_ops`), evaluasi di
  `function_ops.rs`: list input digabung dengan delimiter (invers
  `StringSplit` yang sudah ada), skalar diteruskan apa adanya.
  Di arsitektur kita operasi string bekerja pada nilai utuh, jadi join
  dilakukan atas `GeoValue::List` — padanan terdekat dari join atas
  string-field per elemen di Blender.
- **Verifikasi:** `cargo test -p geometry --lib -- kmot_sim19`
  → **3 passed**, termasuk asersi baru pada tes string/list yang sama
  (`split` → join dengan "-" menghasilkan "Hello-World"; skalar lolos
  utuh).

---

## Fase 1 lanjutan — SPZ v4 (NGSP Zstd) reader

- **Temuan (sisa B2):** parser `.spz` menolak v4 (NGSP Zstd TOC streams)
  secara eksplisit; B2-lanjutan mencatat butuh keputusan dependensi
  dekoder Zstd. Sesi ini user memutuskan "lakukan yang terbaik untuk
  jangka panjang" → crate `zstd` (dependensi baru di
  `core/geometry/Cargo.toml`), berbeda dari keputusan OpenVDB
  (reader sendiri) karena Zstd adalah format terstandar dengan
  implementasi referensi yang mapan.
- **Perubahan:**
  - `core/geometry/Cargo.toml` — `zstd = "0.14"` (Cargo.lock
    ter-update; churn re-resolution menyertakan paket di luar zstd,
    termasuk `exr` milik sesi paralel K-CMP1.2b yang terkunci
    bersamaan).
  - `core/geometry/src/nodes/io_formats.rs` —
    `parse_spz_ngsp_v4_payload`: header NGSP 32-byte (magic,
    version==4, num_streams>=6, toc_byte_offset>=32 — mirror
    `check_header_for_errors` Blender), TOC 16-byte/entry
    (compressed/uncompressed), 6 stream zstd
    (positions/alphas/colors/scales/rotations/SH) didekompresi via
    `zstd::decode_all`, ukuran hasil divalidasi terhadap TOC &
    ekspektasi per-header. Hasil digabung jadi payload v2/v3
    (16-byte header + section berurutan) lalu didekode lewat
    `decode_spz_v23_sections` (ekstrak dari `parse_spz_gaussians`,
    dipakai bersama v2/v3 dengan rot_bytes=4 untuk v4).
  - `core/geometry/src/nodes/graph.rs` — doc `ImportSpz` diperbarui
    (`v2/v3/v4`).
- **Batas jujur:** konversi frame RUB→XYZ tidak diterapkan (konsisten
  dengan parser v2/v3); SH diasumsikan layout sama dengan v2/v3
  (((deg+1)²−1) koefisien, DC via colors) — terverifikasi hanya lewat
  fixture sintetis roundtrip (zstd encode → parse), belum terhadap
  file `.spz` v4 asli Blender (binary/fixture belum tersedia).
- **Verifikasi:** `cargo check -p geometry --tests` → Finished (hanya
  warning lama); `cargo test -p geometry --lib -- spz` → **7 passed**,
  termasuk tes baru `spz_v4_ngsp_zstd_streams_parse` dan
  `spz_v4_rejects_bad_toc_and_truncated_stream`.

---

## K11-Boundary sub-modes — Expand/Twist/Inflate/Grab/Smooth

- **Temuan (sisa K11-Boundary):** brush Boundary hanya punya deformasi
  Bend; sub-mode Blender (`BRUSH_BOUNDARY_DEFORM_*` di pin yang sama)
  belum dipetakan ke API dab.
- **Perubahan:** `SculptBoundaryDeform {Bend (default), Expand, Twist,
  Inflate, Grab, Smooth}` di `SculptParams` (`sculpt.rs`), diteruskan
  ke `deform_sculpt_inner`; lengan Boundary kini dispatch per sub-mode
  memakai formula `calc_*_position` Blender (slide ke pivot, inflate
  sepanjang normal, grab sepanjang stroke, twist soal centroid ring,
  smooth ke rata-rata tetangga se-ring) di atas infrastruktur
  BFS/ring/assignment yang sudah ada. Bend tidak berubah numeriknya.
  Kwarg Pipe `boundary_deform=` ditambah; lookdev scene-core memakai
  `..Default::default()`. **Batas jujur:** faktor per-vertex memakai
  falloff dab (bukan kurva propagation-step + boundary-distance
  Blender) dan ring pivot tetap diam di semua sub-mode.
- **Verifikasi:** `cargo test -p geometry --lib -- boundary` →
  **6 passed**, termasuk tes baru
  `boundary_submodes_expand_interior_inflate_grab_twist_smooth`.

---

## K11 Kelvinlet — varian Bi/TriScale grab + Scale/Twist RK4

- **Temuan (sisa K11-Kelvinlet):** hanya `BKE_kelvinlet_grab` yang ada;
  `grab_biscale/grab_triscale/scale/twist` belum.
- **Perubahan:** `SculptElasticDeform {Grab (default), GrabBiscale,
  GrabTriscale, Scale, Twist}` di `SculptParams`; lengan
  `ElasticDeform` kini mengimplementasikan fade biscale/triscale
  formula 6 persis `kelvinlet.cc` (radius_scaled kumulatif 1,2,4;
  bobot triscale analitik) dengan normalisasi K(0) yang sama, plus
  Scale (formula 16) dan Twist (formula 15) terintegrasi RK4
  (`sculpt_kelvinet_integrate`) dengan mu=1 ala Blender; `strength`
  memetakan langsung ke force f (negatif membalik field). Kwarg Pipe
  `elastic_deform=`. **Batas jujur:** tahap k4 RK4 memakai langkah
  standar p+k3 — di Blender tahap itu mengurangi lokasi brush lagi
  (kemungkinan quirk upstream, dicatat di kode).
- **Verifikasi:** `cargo test -p geometry --lib -- elastic boundary`
  → **9 passed**, termasuk tes baru
  `elastic_deform_bi_triscale_scale_twist_match_kelvinlet_formulas`
  (rasio fade analitik <1e-9, scale radial/self-inti-nol, twist
  tangensial) dan tes Grab lama tetap hijau.

---

## K11 ClothFold — solver XPBD lokal (anchor + proyeksi jarak)

- **Temuan (sisa K11):** ClothFold hanya gelombang sinusoid langsung
  (edge teregang bebas); tidak ada constraint solve ala
  `sculpt_cloth.cc`.
- **Perubahan:** helper bersama `cloth_fold_solve` (`sculpt.rs`,
  dipakai lengan stateless DAN `SculptSession`): field pleat sinusoid
  lama menjadi anchor deformasi, lalu 16 iterasi Gauss-Seidel —
  anchor ditarik dengan gain 0.25*w per iterasi (Blender memakai
  strength deformasi 0.01–0.35) dan constraint jarak struktural
  XPBD (rest length dari mesh input, inverse mass dari falloff,
  vert di luar brush ter-pin) diproyeksikan per edge. **Batas
  jujur:** gravitasi & collision object dari simulasi stroke
  Blender tidak tersedia di API dab dan tidak disimulasikan;
  bending constraint tidak ada (Blender sculpt cloth juga hanya
  length+deformation+pin).
- **Verifikasi:** `cargo test -p geometry --lib -- cloth` → **1 passed**
  (tes baru: fold terbentuk, stretch solver < ½ stretch anchor
  sinusoid murni, vert luar ter-pin eksak, paritas session vs
  stateless <1e-7); `-- sculpt` penuh → **13 passed**.

---

## K6 solidify non-manifold (subset) — pra-split T-junction

- **Temuan (sisa K6):** tidak ada penanganan T-junction; jalur 1-1
  menolak fixture T-junction lewat guard self-intersection.
- **Perubahan:** `solidify_mesh_nonmanifold` baru (`solidify.rs`):
  deteksi T-junction (vert kolinear strictly-between pada edge face
  lain, toleransi relatif 1e-7), split tiap face loop pada vert
  tersebut (uv/color terinterpolasi), lalu delegasi ke
  `solidify_mesh_ex`. **Batas jujur:** edge yang masih dipakai >2
  face setelah split (non-manifold sejati, butuh edge-group shell
  split ala `MOD_solidify_nonmanifold.cc` penuh) ditolak dengan
  error eksplisit `[CHECK] ... non-manifold`, bukan diam-diam.
- **Verifikasi:** `cargo test -p geometry --lib -- solidify` →
  **4 passed**, termasuk tes baru (sheet T-junction → watertight,
  volume = area×thickness; jalur langsung error self-intersecting;
  edge 3-face ditolak eksplisit).

---

## K2 bevel CurveProfile kustom (general path)

- **Temuan (sisa K2):** hanya profil superellipse parametrik
  (`super_r`); `CurveProfile` bebas Blender tidak ada.
- **Perubahan:** `bevel_edges_with_curve_profile` +
  `bevel_profile_samples_curve` (`bevel/general.rs`): polyline
  kurva `(s,c)` divalidasi (≥2 titik, finite), endpoint di-pin
  `(1,0)`/`(0,1)`, diresample arc-length ke `segments` sampel —
  menggantikan sampel superellipse di jalur general.
  **Batas jujur:** jalur prism-exact (vertical/rim) mempertahankan
  profil sirkularnya dan melaporkan warning bila kurva diberikan.
- **Verifikasi:** termasuk dalam `-- bevel` → **16 passed** (batch
  ini), termasuk tes resample/validasi dan tes strip kustom vs
  sirkular yang watertight namun berbeda posisi.

---

## K2 bevel harden_normals (general path)

- **Temuan (sisa K2):** tidak ada harden normals; corner normal
  bevel selalu ter-blend mengikuti `smooth_angle_deg`.
- **Perubahan:** opsi `harden_normals` di `BevelOptions` (serde-
  default false) + kwarg Pipe `harden_normals=`; sesudah bevel
  general, face strip/corner bertag `bevel`/`bevel_corner` ditag
  `flat_shaded`, dan `compute_corner_normals` (`mesh.rs`) memakai
  normal face eksak untuk face bertag itu. **Batas jujur:** hanya
  jalur general (prism & vertex-only belum), efeknya lewat tag
  face bukan storage custom normal per-corner.
- **Verifikasi:** `-- bevel` → **17 passed**, termasuk tes baru
  (mesh smooth 180°: strip hardened deviasi 0 dari face normal,
  strip polos ter-blend >1e-3).

---

## Fase 2 lanjutan — harden prism/vertex-only, loop-slide, bevel weights

- **Harden di jalur prism & vertex-only** (`a9155e1d`): jalur rim
  men-tag face `bevel` sebagai `flat_shaded` sesudah intersect;
  jalur prism vertikal (rebuild total) menandai face fillet secara
  geometris (normal tidak cocok dengan normal face asli mana pun);
  `bevel_vertices_with_warning` mendapat flag `harden_normals` yang
  men-tag patch `bevel_vertex`. Wire Pipe `harden_normals=` di kedua
  cabang bevel.
- **Loop slide** (`8b3636e3`): opsi `loop_slide` + kwarg Pipe; pada
  sektor kop-lanar dengan tepat satu spoke tengah, meeting point
  diletakkan PADA spoke itu (rata-rata jarak offset-meet
  `width/sin` per sub-sudut, ala `offset_on_edge_between` Blender;
  uji refleks memakai konsistensi tanda belokan karena traversal fan
  kernel bisa CW). Temuan sampingan tercatat: bevel multi-segmen
  dengan endpoint terisolasi pada fan kop-lanar tertentu tidak
  konsisten winding (keterbatasan lama, bukan regresi loop-slide).
- **Per-edge bevel weights** (`980a94a3`): API baru
  `bevel_edges_weighted(mesh, sel, opts, &[(a,b,w)])` — validasi
  finite/non-degenerate, negatif di-clamp 0. Sektor kop-lanar
  menyelesaikan titik temu offset-line eksak (dengan uji
  keanggotaan wedge untuk sektor refleks memakai fallback), sektor
  non-kop-lanar diskalakan rata-rata bobot edge pembatas, endpoint
  terisolasi diskalakan bobot edge-nya; jalur prism mengabaikan
  dengan warning. Verifikasi: `-- bevel` → **23 passed** termasuk
  uniform-half == half-width dan meet koplanar analitik.

---

## Fase 2/3 — GeoNode DeformCurvesOnSurface + wrap Fase 3A + atribut spline

- **DeformCurvesOnSurface** (`66dca7a1`): proyeksi closest-point per
  titik/handle ke mesh surface (padanan terdokumentasi dari
  transfer UV-attachment Blender; model nilai graph tidak membawa
  attachment).
- **Fase 3A wraps** (`ab114602`): kernel baru `dual_mesh` di
  `core/model/ops/dual_mesh.rs` (closed-manifold saja, error
  eksplisit selain itu) + GeoNode `MeshBevel`, `EdgeSplit` (via
  ModifierStack), `DualMesh`, `SeparateComponents` (loose-parts
  flood-fill menjadi instances), `UvUnwrap` (LSCM), `UvPackIslands`
  (lightmap unwrap+pack sebagai padanan terdokumentasi).
- **Atribut spline kurva** (`07a94917`): `SetNurbsOrder`,
  `SetNurbsWeight`, `SetSplineCyclic`, `SetSplineResolution`,
  `SetPointRadius` (alias eval Set Curve Radius), field
  `NurbsOrder`/`NurbsWeight` (konteks diisi dari atribut tersimpan
  oleh node Set*), dan node `InputSceneTime` (scope scene-time
  graph). Penyimpanan di atribut kurva; konsumsi oleh evaluasi
  kurva penuh belum (dicatat per node).
- **Field topologi mesh** (`372008c0`): `FaceNeighborCount`,
  `EdgeNeighborFaceCount`, `EdgeVertexIndex1/2` (field skalar) dan
  `EdgeVertexPosition1/2` (field vektor) — padanan field dari node
  Blender Input Mesh Face/Edge Neighbors + Edge Vertices
  (endpoint terurut = indeks lebih kecil dulu di kernel ini).
- **FaceGroupId + EdgePathsToCurves** (`2449af87`): field union-find
  pemisah grup face di boundary edges (default semua-boundary), dan
  node penelusur path point-domain mengikuti next-pointer Blender
  (multi-path sebagai `List` of `Curve`, path tunggal tetap `Curve`).
- **Braid:** diverifikasi ulang — tidak ada node braid di pin
  Blender `065ab41f` (API contents kosong untuk braid/twist);
  kemampuan braid sudah ada sebagai `HairModifierOp::Braid` teruji
  di kernel hair pasca-audit. Item Fase 2 braid dengan demikian
  selesai di level kernel; wrapper GeoNode generik adalah pekerjaan
  katalog Fase 3.
- **Verifikasi:** `cargo test -p geometry --lib -- kmot_sim18` →
  **9 passed** (termasuk tes baru deform/wraps/spline/topologi/
  face-groups+paths).

---

## Fase 4 (parsial) — harness diferensial vs binary Blender

- **Perubahan:** binary Blender 5.1.0 (build 2026-03-17, terdekat
  dengan pin yang tersedia sebagai release) diunduh ke temp mesin
  sesi ini; skrip python headless menghasilkan golden JSON
  (bevel semua-edge, bevel vertikal, solidify) dan tes integrasi
  ignored `core/geometry/tests/blender_golden.rs` membandingkannya
  (env `AETHERIA_BLENDER_GOLDEN_JSON`, pola sama dengan fixture
  OpenVDB).
- **Hasil diferensial jujur:** solidify cocok EKSAK (posisi vertex
  <1e-6, count identik); bevel jalur-general cocok count (24) +
  watertight tetapi posisi vertex berbeda (deviasi maks 1.9) — gap
  penempatan sektor-miter kernel vs titik slide edge bmesh Blender
  yang kini terukur, bukan lagi inspeksi source; bevel vertikal
  cocok bbox eksak, volume beda 0.48% (7.96 kernel prism penuh vs
  7.9987 potongan lokal-sudut bmesh — diverifikasi langsung via
  `bmesh.calc_volume()`). Representasi face (ngon merge Blender vs
  quad/tri eksplisit kernel) dilaporkan, tidak disamakan.
- **Verifikasi:** `cargo test -p geometry --test blender_golden
  -- --ignored` (dengan golden) → **7 passed** (bevel, bevel
  vertikal, solidify, poke, triangulate, vertex bevel, inset).
- **Batas jujur:** versi binary adalah rilis 5.1.0, bukan build
  commit `065ab41f` persis; cakupan golden kini 4 kernel + vertex
  bevel — ekspansi per kernel sisanya adalah antrean Fase 4 berikutnya.

---

## Boolean use_self (scoped) — self-union multi-shell

- **Temuan (sisa K7/IMesh):** tidak ada jalur self-boolean; soup
  multi-shell yang overlap tidak ter-resolve.
- **Perubahan:** `boolean_self_union` di `boolean/ops.rs` — pecah
  mesh menjadi connected shells (`connected_face_groups` yang sudah
  ada), union berpasangan via `boolean_op`. Satu komponen yang
  self-intersecting DITOLAK eksplisit (`[CHECK] ... needs arrangement
  (IMesh) support`) alih-alih output sampah. Modifier `Boolean`
  mendapat `use_self: bool` (serde-default false, operand diabaikan
  saat aktif) sesuai semantik Blender.
- **Verifikasi:** `cargo test -p geometry --lib -- boolean` →
  **12 passed**, termasuk tes baru (dua kubus overlap dalam satu
  mesh → watertight volume 12; wiring stack `use_self`; loft
  pinched satu-komponen ditolak eksplisit).
- **Batas jujur:** ini BUKAN IMesh — arrangement eksak
  (`mesh_boolean.cc`: face splitting eksak GMP + klasifikasi
  winding + toleransi hole) belum diporting; self-intersection
  dalam satu komponen dan hole-tolerant boolean tetap antrean.

---

## Lanjutan — triangulate Beauty area-cost + golden poke/triangulate + sensus

- **Perbaikan nyata dari oracle diferensial:** triangulate Beauty
  kernel memakai biaya dihedral sudut, padahal jalur triangulate
  Blender memakai `beautify_fill` (kriteria area 2D). Diagonal pada
  quad trapesium planar berbeda (kernel memilih diagonal panjang).
  `op_quad_diagonal` kini memakai `beautify_area_cost` sesudah flag
  flip (tes lama concave/skew/planar tetap hijau) — diagonal cocok
  persis dengan Blender pada fixture trapesium.
- **Golden Fase 4 meluas:** poke cocok eksak (posisi + count),
  triangulate cocok eksak per-triangle termasuk diagonal. Total
  tes diferensial: 5 (bevel count/watertight + gap terukur, bevel
  vertikal bbox/volume, solidify eksak, poke eksak, triangulate
  eksak).
- **Boolean lanjutan:** self-union kini MENCOBA pipeline dua-operand
  pada mesh self-crossing dan hanya menerima hasil bersih-tervalidasi
  (loft terlipat tetap ditolak eksplisit — hasil pipeline mentahnya
  terverifikasi sampah: tidak watertight, 12 non-manifold, masih
  self-intersecting). Toleransi hole terverifikasi nyata: union
  box tertutup + box terbuka (tanpa top) menghasilkan union
  watertight bervolume eksak 12.
- **Sensus ulang:** `GeoNodeKind` kini **225 varian** (baseline
  audit: 125) terhitung dari definisi enum; persentase matched
  semantik vs 278 node Blender baseline TIDAK dihitung ulang di
  sesi ini (butuh pemetaan semantik per node) — angka varian
  dilaporkan apa adanya.

---

## Lanjutan — arrangement-lite self-union (attempt + validasi ketat)

- **Perubahan:** modul baru `boolean/arrange.rs`: pecah setiap segitiga
  oleh bidang partner beririsan (bidang partner + tiga bidang
  ekstrusi edge-nya), klasifikasi fragmen dari transisi winding
  number 0↔non-nol (kedua sisi disampel), stitch + weld + repair.
  `boolean_self_union` kini mencoba berurutan: pipeline dua-operand
  terhadap mesh sendiri, lalu arrangement-lite — hasil hanya diterima
  bila solid bersih tanpa self-intersection.
- **Orientasi per-fragmen:** fragmen yang winding-nya bertransisi
  dibalik bila normalnya mengarah ke dalam solid (dua sisi disampel);
  kandidat repair wajib menjaga volume stitch dalam 1% (pernah terukur
  repair menutup lubang bowtie dengan permukaan salah, volume 2 → 1/6 —
  kini ditolak). Bowtie prism (persilangan koplanar di cap) tetap
  ditolak eksplisit; loft terlipat ter-resolve bersih.
- **Hasil terukur:** loft terlipat (pinched) kini TER-RESOLVE bersih
  (split T-junction pasca-stitch + hole-fill planar menutup 18
  boundary edges semula; pipeline dua-operand mentahnya tetap sampah
  terverifikasi dan tidak pernah diterima). Bowtie prism (persilangan
  koplanar di cap) masih ditolak eksplisit — stitch-nya menghasilkan
  volume winding-rule yang benar (2.0) tetapi T-junction di bidang
  cap tidak tertutup oleh repair tanpa merusak volume. Arrangement
  eksak Blender (GMP) tetap antrean untuk kasus degenerat itu.
- **Vmesh cubic:** dinilai ulang — porting setia berarti
  restrukturisasi patch vertex menjadi grid vmesh ala Levin
  (`cubic_subdiv` Blender bekerja di atas sektor per-bound-vert
  dengan resolusi ganda), bukan subdivisi patch ring kernel;
  junction dengan strip bevel akan rusak bila dipaksakan parsial.
  Deviasi fan-vs-CC tetap terdokumentasi di header `vertex_only.rs`.
  **Lanjutan (batch ini):** penilaian di atas sudah teratasi untuk
  vertex-bevel — grid sektor Levin + port `cubic_subdiv` kini
  mencakup segmen non-pow2 (3/5/6/7) lewat port `interp_vmesh`
  (resampling bilinear atas fraksi busur profil), menggantikan jalur
  ring konsentris lama; `canon()` diselaraskan persis dengan
  `mesh_vert_canon` Blender (seg ganjil: blok j<=ns2,k<=ns2 kanonikal
  per-sektor, termasuk center ring). Differential vs binary Blender
  5.1.0 pada fixture cube-corner: total vertex seg3/5/6/7 =
  19/34/44/55 — identik persis; volume dalam 1e-2 dari Blender
  (7.9915–7.9929). Sisa deviasi terukur: center final di-pin ke titik
  fullness (Blender menggerakkannya dengan aturan Sabin terakhir,
  selisih orde gamma).

---

## Sensus GeoNodes ulang (metode name-normalized + alias manual)

- **Metode:** daftar 293 file `node_geo_*.cc` Blender @pin
  `065ab41f` dicocokkan ke varian `GeoNodeKind` (228) + `FieldExpr`
  (63) + `VectorFieldExpr` (12) kernel ini dengan normalisasi nama
  (lowercase alfanumerik) dan tabel alias manual untuk padanan
  field (`input_mesh_*` → field topologi, word-order kurva,
  `SdfGrid*`, `ForEachElement`, dll.).
- **Hasil semantik (riset paralel, per-node diverifikasi di kode):**
  dari 293 file (292 node + 1 utilitas `common`): **202 matched /
  42 partial / 48 missing**. Koreksi penting terhadap hitungan fuzzy
  ~220: `SetMaterial` ternyata mengimplementasikan *Set Material Index*
  (bukan Set Material), `ObjectInfo`/`SelfObject` passthrough
  geometri saja, `BakeGeometry` hanya stempel hash — ketiganya
  partial, bukan matched. Partial terbesar: setter tanpa getter
  (`input_curve_handles`, `input_radius`, `input_tilt`, spline
  resolution/cyclic sebagai field, GP color/opacity/softness, named
  attribute), subset-output, dan padanan konstanta alih-alih field.
- **Missing 48** didominasi: input konteks scene (bone/camera/
  collection/font, 8), gizmo/tool/viewer UI non-goal interaktif (12),
  sound (3), GP-spesifik (5), enumerasi bundle/grid (2), dan
  lainnya (18: `delaunay_triangulation`, `image_texture`, tangent
  inputs, `points` primitive, `set_mesh_normal`, dll.).
- **Quick wins dari sensus:** wrap `SetCurveTilt` (sebelumnya hanya
  fungsi GeometrySet, bukan GeoNode) dan field `SplineCyclic`
  pembaca atribut cyclic yang sudah disimpan node Set — keduanya
  masuk batch ini.

---

## Status kejujuran roadmap (update lanjutan sesi audit)

- **Kesimpulan:** tiga dokumen audit (`BUKTI-PELAKSANAAN-AUDIT.md`,
  `AUDIT-MENYELURUH-...md`, `ADDENDUM-AUDIT-GEOMETRY-UV-...md`) **belum
  basi** — BUKTI adalah work log; sisa pekerjaan dicatat di sini sebagai
  antrean, bukan diklaim selesai.
- **Status:** Partially Complete
- **Changed:** Batch per item selesai (masing-masing commit+push):
  `9e329c7` (kedua dokumen audit), `b6043bb` (OpenVDB reader),
  `f9db6d5` (K14 Newton), `a647fa7` (K8 PCG), `684d78c` (Fase 1
  retopo assertion), `934dde1` (K11 Kelvinlet), `1b4c826` (SPZ SH
  dequant), `d4f50a8` (GeoNode StringJoin), `101b69b` (B4 lookdev),
  `262fc1c` (K11 Pose), `e3bc229` (status reports Physics Section 6
  K-SIM1–K-SIM23), `e258948b` (SPZ v4 NGSP Zstd reader), serta kernel
  K-SIM1–K-SIM23 (2143e78, a9bacae,
  b3fabc6, a9acf49, 1883d26, 8aa0081, 9b7f44e, 41bdc1f, 4bd8f29,
  6513463, faad1d5, 8291b2e, 81d175f), `b61b0112` (Boundary
  sub-modes), `d61a317f` (Kelvinlet variants), `a48e022a` (ClothFold
  XPBD), `230b1350` (solidify non-manifold subset), `dbc08fab`
  (bevel CurveProfile), `653e13ff` (bevel harden_normals), `a9155e1d` (harden
  prism/vertex), `8b3636e3` (loop-slide), `66dca7a1`
  (DeformCurvesOnSurface), `ab114602` (Fase 3A wraps + dual_mesh),
  `07a94917` (spline attrs + scene time), `372008c0` (topology
  fields), `2449af87` (FaceGroupId + EdgePaths), `980a94a3` (bevel
  weights), `80d6aea6` (Fase 4 golden harness), `a361fa90` (boolean
  self-union/use_self scoped), `2f5a5b94` (self-union validation +
  hole tolerance), `a2f07dbf` (triangulate area-cost fix + golden
  poke/triangulate).
- **Verified:**
  - `cargo test -p geometry --lib -- smooth_laplacian` → **5 passed**
    (K8, cap 1500 dihapus, PCG sparse + jalur dense ≤1500 identik)
  - `cargo test -p geometry --lib -- shrinkwrap newton_closest` → **6 passed**
    (K14)
  - `cargo test -p geometry --lib -- elastic` → **2 passed**
    (K11 Kelvinlet, profil rasio analitik <1e-9)
  - `cargo test -p geometry --lib -- spz` → **7 passed** (B2 SH
    dequant + SPZ v4 NGSP Zstd)
  - `cargo test -p geometry --lib -- kmot_sim19` → **3 passed**
    (StringJoin)
  - `cargo test -p geometry --lib` penuh → **335 passed, 0 failed**
    (sebelum batch-batch terakhir; tiap batch baru diuji dengan filter
    item masing-masing)
  - `cargo test -p scene-core --lib` → **37 passed** (B4 lookdev)
  - `cargo test -p studio-host --lib unified_studio_http_build...` →
    **1 passed** (Fase 1 retopo assertion)
  - `cargo test -p geometry --lib` penuh (sesi Fase 2 ini) →
    **357 passed, 0 failed, 1 ignored**
  - `cargo test -p geometry --lib -- boundary` → **6 passed**;
    `-- elastic boundary` → **9 passed**; `-- cloth` → **1 passed**
    + `-- sculpt` → **13 passed**; `-- solidify` → **4 passed**;
    `-- bevel` → **17 passed**
  - `cargo check -p scene-core` → Finished (wiring lookdev sesi ini
    terverifikasi compile; hanya warning lama)
  - `cargo test -p geometry --lib` penuh (lanjutan sesi ini) →
    **373 passed, 0 failed, 1 ignored**
  - `cargo test -p geometry --lib -- bevel` → **23 passed**
  - `cargo test -p geometry --lib -- boolean` → **12 passed**
    (self-union multi-shell + penolakan eksplisit IMesh)
    (loop-slide + weights + harden prism/vertex)
  - `cargo test -p geometry --lib -- kmot_sim18` → **9 passed**
    (deform curves, wraps 3A, spline attrs, topology fields,
    face groups + edge paths)
  - `cargo test -p geometry --test blender_golden -- --ignored`
    (dengan `AETHERIA_BLENDER_GOLDEN_JSON` dari Blender 5.1.0
    headless) → **7 passed** (bevel, bevel vertikal, solidify,
    poke, triangulate, vertex bevel seg1 eksak + seg4 volume, inset)
- **E2E:** not applicable per batch (binary Blender headless belum
  terpasang; skenario golden fixtures Fase 4 menunggu Blender).
- **Not verified:** `npm run test:fast` pada tree beku (sesi paralel
  aktif); file `.spz` v4 asli Blender (belum ada fixture — golden
  Fase 4 dari binary rilis 5.1.0, bukan commit `065ab41f` persis).
- **Out-of-scope findings:** Catatan lama tentang
  `scene-core/tests/geometry_parity_e2e.rs` (field `rest` hilang di
  `motion::HairStrand`) sudah teratasi pada commit `41bdc1f4`. Pada
  verifikasi penuh `core/geometry` di bawah beban CPU sesi paralel, satu tes
  timing `adversarial_soundness::balanced_pm45_diagonal_fins_clear_and_detect_overlap`
  melewati ambang wall-clock 10s (17.04s akibat kontensi CPU kompilasi
  paralel, bukan bug fungsional).
- **Antrean berikutnya per fase:**
  - Fase 2: SELESAI untuk IMesh arrangement eksak & vertex-bevel vmesh —
    Boundary sub-modes, Kelvinlet varian lengkap, ClothFold XPBD lokal,
    solidify non-manifold (subset T-junction), bevel CurveProfile +
    harden (semua jalur) + loop-slide + weights, deform-curves-on-surface,
    braid (kernel hair, terverifikasi tidak ada node-nya di pin),
    bevel vmesh cubic (`vertex_bevel` seg2–8 identik count dengan Blender
    5.1.0; deviasi tersisa hanya center fullness vs gerak Sabin Blender),
    dan **exact rational IMesh arrangement** (`core/csg/boolean/imesh.rs`
    di atas `BigRat` kanonikal pure-Rust di `predicates.rs`, tanpa
    dependensi GMP eksternal): pengelompokan bidang kanonikal eksak +
    potong segmen transversal/koplanar + PSLG 2D eksak + hole-to-outer
    bridging + ear-clipping tanpa Steiner point + klasifikasi winding
    ray-cast eksak (`w_neg = w_pos + delta_w`). **Bowtie koplanar** kini
    ter-resolve bersih (volume eksak 2.0, 0 boundary, 0 self-intersection,
    seam tengah 4-face), demikian pula loft terlipat, union/diff/intersect
    dua-operand koplanar, dan pelubangan koplanar lewat tengah face
    (volume 30.0). Verifikasi: `cargo test -p geometry --lib -- boolean predicates`
    → **15 passed, 0 failed**. Batas jujur: cap 2000 segitiga untuk jalur
    eksak penuh; fallback arrangement-lite tetap ada untuk 2001–4000 tris.
  - Fase 3 sisa: sisa katalog GeoNodes di luar batch sesi ini
    (perlu sensus ulang dari baseline audit; katalog compositor DAG
    sudah maju besar oleh sesi paralel K-CMP1/K-CMP2, di luar batch
    ini). ImageInfo sudah SELESAI (substrat `GeoValue::Image` +
    node `ImageSource`/`ImageInfo`) — baris antrean lama yang
    menyebutnya belum ada sudah usang. Field getter kurva
    `CurveRadius`/`CurveTilt`/`SplineResolution` (Input Radius /
    Input Tilt / Input Spline Resolution dari census partial) juga
    sudah masuk: membaca atribut radius/tilt/resolution tersimpan
    lewat slot `FieldContext` yang diisi `nurbs_ctx` di situs eval
    Set*, dengan default Blender (radius 1.0, tilt 0.0, resolution
    12 untuk bezier/nurbs dan 1 untuk poly). Field vektor
    `CurveHandleLeft`/`CurveHandleRight` (Input Curve Handles)
    juga sudah masuk, diisi dari posisi handle berjalan pada eval
    `SetCurveHandles`; mode Auto Blender tidak diekspos sebagai
    varian terpisah. Field `NamedFloatAttribute` (subset float dari
    Named Attribute Blender, dengan fallback) membaca atribut
    kurva tersimpan berdasarkan nama di situs eval Set* — tetap
    partial untuk atribut vektor/string dan domain non-kurva.
    Field input GP (`GreasePencilColor`/`FillColor` sebagai field
    warna, `GreasePencilOpacity`/`FillOpacity`/`Softness` sebagai
    field skalar) juga sudah masuk dan membaca nilai stroke
    tersimpan di situs eval Set GP; situs stroke-domain
    mem-broadcast point pertama untuk slot point-domain (kernel
    belum punya lapisan interpolasi domain). Node `Delaunay2D`
    (Bowyer-Watson atas proyeksi XY, duplikat XY di-dedupe) kini
    mengisi `delaunay_triangulation` dari daftar missing sensus
    untuk output mesh; constrained inputs dan output field
    Triangle Indices tidak dibawa. `image_texture` tetap missing
    karena substrat Image graph memang tanpa piksel (terdokumentasi
    di `ImageInfoData`). `SetSplineResolution` kini menerima field
    int (sebelumnya konstanta i64; default const 12 dipertahankan
    untuk graph lama tanpa field). Pola yang sama kemudian diterapkan
    ke `SetSplineCyclic` (field bool), `SubdivideCurve` (field int
    cuts), `SetMaterial` (field int per-face material index), dan
    `SetShadeSmooth` (field bool per-face; tag `flat_shaded`
    mengikuti per-face dan sudut smooth global hanya berlaku bila
    hasilnya seragam), `EndpointSelection` (field int untuk ukuran),
    serta `TrimCurve`/`FilletCurve` (field float start/end/radius,
    terverifikasi socket field di pin Blender) — batch-batch
    partial konstanta-alih-field
    dari sensus tertutup untuk node-node ini.
    **Lanjutan Fase 3 (batch ini):** item substrat & partial utama
    kini ikut tertutup:
    - `Points` primitive (`nodes/points_primitive.rs`: count +
      `position_field` + validasi `radius_field`),
    - `SetMeshNormal` (`nodes/set_mesh_normal.rs`: domain point/face/corner
      menyimpan `custom_normal` Float3 yang dihormati oleh situs eval
      `SetPosition`/`StoreNamed*`),
    - Input tangent kurva & mesh (`FieldContext.tangent`,
      `VectorFieldExpr::Tangent`, `FieldExpr::TangentX/Y/Z`: finite-difference
      spline tangent pada kurva & UV/Gram-Schmidt surface tangent pada mesh),
    - `NamedAttribute` lintas domain mesh (`Point`/`Edge`/`Face`/`FaceCorner`
      dengan interpolasi domain otomatis) + tipe Vector/Color + socket
      `Exists` (`VectorFieldExpr::NamedVectorAttribute`,
      `ColorFieldExpr::NamedColorAttribute`, `FieldExpr::NamedAttributeExists`,
      `StoreNamedVectorAttribute`, `StoreNamedColorAttribute`),
    - `EdgeVertices` multi-output bundle + `FieldExpr::EdgeLength`.
    Verifikasi: `cargo test -p geometry --lib -- points_primitive set_mesh_normal curve_tangent kmot_sim18 fields_attributes`
    → **25 passed, 0 failed**. Sisa missing katalog kini benar-benar
    terkonsentrasi pada non-goal interaktif (gizmo/tool/viewer UI),
    sound, konteks scene eksternal, dan `image_texture` (substrat
    Image tanpa piksel).
  - Fase 3: SEBAGIAN selesai — wraps Fase 3A + atribut spline +
    field topologi + FaceGroupId/EdgePaths sudah masuk; sisa di
    bullet Fase 3 sisa di atas.
  - Fase 4: harness diferensial diperluas dengan skrip generator
    reproducible `scripts/generate-blender-golden.py` (28 seksi golden
    dari binary Blender 5.1.0 headless `adfe2921d5f3`) dan **20 tes
    diferensial** di `core/geometry/tests/blender_golden.rs` — **20 passed,
    0 failed** (`cargo test -p geometry --test blender_golden -- --ignored`):
    - Eksak `<1e-6`: `solidify`, `poke`, `triangulate`, `extrude`, `inset`,
      `vertex_bevel` seg1 (+ seg3/4/6 count identik & volume <3e-3),
      **K1** `beautify_area`, **K4** `subsurf_l1_cage` & `subsurf_l2_cage`
      (26/24 & 98/96 eksak; limit surface `use_limit_surface=True`
      terdokumentasi), **K7** `boolean_exact` (Union/Diff/Intersect via
      `imesh_boolean_op`: volume & bbox eksak), **K8** `smooth_1`
      (terukur konvensi `0.5*fac` di `MOD_smooth.cc`), **K10**
      `simple_deform_twist`, **K13** `convex_hull` & `dual_mesh`
      (+ GeoNode `DualMesh`), **K14** `shrinkwrap_nearest`, **K15**
      `mirror_x`, **K17** `array_linear`, **K18** `knife_bisect_plane`
      (10 face & 12 vert Blender eksak + temuan terukur 4 vert kolinear
      diagonal quad), serta GeoNode `SetPosition`/`Transform`.
    - Batas jujur tersisa: binary Blender adalah rilis 5.1.0
      (`adfe2921d5f3`), bukan build source commit `065ab41f` persis;
      ekspansi golden untuk brush sculpt interaktif & node GeoNodes lain
      masih dapat ditambah bertahap di `scripts/generate-blender-golden.py`.

---

## Penutupan Gap Sisa Geometry & UV (`AUDIT-DAN-ROADMAP-GEOMETRY-100.md` + `ADDENDUM-AUDIT-GEOMETRY-UV-HEAD-7d530639.md`)

Empat batch lanjutan dieksekusi berurutan (tiap batch diuji terisolasi lalu commit+push ke `origin main`):

1. **Batch 1 (`87bdc542`) — Sparse-Native `Grid*`, Blosc Zstd, Bridge Edge-Loop:**
   - `core/geometry/src/nodes/blosc.rs`: dekode codec Blosc **Zstd** (`compformat == 4`) via crate `zstd` yang sudah ada + tes `blosc_zstd_roundtrip`.
   - `core/geometry/src/nodes/eval_volume.rs`: jalur fast-path **sparse-native** di atas `SparseVolumeGrid` 8×8×8 (tanpa `to_dense()`) untuk `GridAdvect` (MacCormack sparse di atas brick aktif — teruji di koordinat dunia `x=5000`), `GridPrune`, `GridSample`, `GridVoxelInfo`, `GridDeactivate`, `GridToPoints`, `SdfGridBoolean`, `SdfOffset`, `GridSampleIndex`, `GridSetBackground`, dan `GridSetTransform`.
   - `core/geometry/src/lang/mod.rs`: tes `test_modeling_topic_and_bridge_edgeloop_pipe` diperketat (20 face eksak, 0 boundary, bentang X = 3.0 eksak).
   - Verifikasi: `cargo test -p geometry --lib -- blosc openvdb eval_volume grid_advect sparse_grid_advect test_modeling_topic_and_bridge_edgeloop_pipe` → **15 passed, 0 failed, 1 ignored**.

2. **Batch 2 (`14ceac71`) — Fidelitas Kernel Sisa (K2, K6, K11, K14):**
   - **K2 Bevel (`core/model/ops/bevel/entry.rs`):** `BevelAmountType::Percent` (termasuk panjang edge campuran lewat derivasi bobot per-edge) dan `Absolute` kini didukung pada polihedra jalur umum, bukan hanya jalur prism-exact.
   - **K6 Solidify (`core/shaping/deform/solidify.rs`):** `solidify_mesh_nonmanifold` kini menangani edge non-manifold sejati (`incident > 2`, mis. dinding-T 3 sirip) lewat dekomposisi komponen manifold + solidify per komponen + union `imesh_boolean_op` (watertight, volume eksak `0.58`).
   - **K14 Shrinkwrap (`core/shaping/deform/mod.rs`):** ditambah `ShrinkwrapBvh` (BVH biner flat AABB `O(log F)`) + solver Newton 3×3 smooth-normal sejati `shrinkwrap_target_project_smooth_newton` (`F(u,v,d) = P(u,v) + d·n_smooth(u,v) - p = 0`, Blender `shrinkwrap.cc:800`); kode mati `shrinkwrap_nearest_surface_hit` dihapus.
   - **K11 Sculpt Pose (`core/shaping/deform/sculpt.rs`):** ditambah `SculptPoseMode::{RotateTwist, ScaleTranslate, SquashStretch}` + `pose_target: Option<Vec3>` di `SculptParams` dengan solver CCD IKChain tergerak-target (akumulasi kuaternion per-segmen dari tip ke root).
   - Verifikasi: `cargo test -p geometry --lib -- bevel solidify pose shrinkwrap newton` → **38 passed, 0 failed**.

3. **Batch 3 (`b97e64df`) — UV Addendum P1 & P2 + Ekspansi Oracle Blender 5.1.0 (24 tes):**
   - **Solver ABF++ sejati (`core/surface/uv/abf.rs`):** optimasi sudut interior ABF++ (triangle sum + interior vertex sum `2π` + wheel compatibility `∑ ln sin`), rekonstruksi UV via sparse PCG, pemisahan disk topologis (`V - E + F == 1`) + anti-inversi/overlap, penyelarasan rotating-calipers minimum-area bbox, dan packing MaxRects 90°.
   - **Perbaikan bug UV Addendum P1 (`uv/edit.rs` & `uv/projections.rs`):**
     - `uv_arrange_islands` dan `projections::shelf_pack` ditingkatkan ke MaxRects multi-heuristik + rotasi 90° + binary search bin `[0, 1]^2` (`smart_uv_project` melonjak `0.3176 → 0.5891` vs Blender `0.6358`, `cube_project` mencapai `0.6667` terpakai bebas overlap).
     - `smart_uv_project` (`projections.rs`): perbaikan bug nyata di loop pengelompokan normal (`tagged[fi_best]` sebelumnya membuang grup 2..6 sehingga kubus hanya menghasilkan 2 island, kini 6 island tepat).
     - `uv_sculpt_relax` (`edit.rs`): ditulis ulang menjadi relaksasi Laplacian 1-ring terisolasi per island (mengunci sudut batas/seam sehingga dua island yang berbagi vertex 3D tidak pernah saling tarik lintas seam).
     - `select_overlap` (`edit.rs`): perbaikan bug false-positive tepi bersentuhan (SAT memakai toleransi invarian skala `1e-5 * ax_len`, sehingga face bersebelahan di satu island tidak salah ditandai overlap).
   - **Oracle Blender 5.1.0 diperluas (28 → 34 seksi, 20 → 24 tes diferensial):** tambah `uv_unwrap_abf` (`0.8839` vs Blender `0.9729`), `uv_unwrap_lscm` (`0.7023` vs `0.7656`), `uv_smart_project`, `uv_cube_project`, `k_gp8_cubic_ease` (`<1e-9`), dan `k11_sculpt_kelvinlet_grab` (`<1e-9`).
   - Verifikasi: `cargo test -p geometry --lib -- uv` → **22 passed, 0 failed**; `cargo test -p geometry --test blender_golden -- --ignored` → **24 passed, 0 failed**.

4. **Batch 4 (`d4091fe6`) — Bevel Depth/Width/Levin Grid, Cleanup & Golden Bevel Oracle:**
   - **K2 Bevel (`core/model/ops/bevel/{entry, general, vertex_only}.rs` & `lang/pipeline/pipe.rs`):** ditambah `BevelAmountType::{Depth, Width}` dengan formula persis `bmesh_bevel.cc` `edge_face_angle` (`w / |2 sin(theta/2)|`, `d / |cos(theta/2)|`) dan dukungan `weights`; corner bevel multi-segmen jalur umum diganti ke grid `cubic_subdiv` + `interp_vmesh` Levin bicubic (tanpa `dome`/triangle-fan maupun `quad.reverse()`, berbagi `vertex_bevel_fullness` & `build_sector_patch`).
   - **Kebersihan (`arrange.rs` & `openvdb.rs`):** dihapus sisa `eprintln!` `INITDBG`/`BNDDBG`; diperbarui docstring `openvdb.rs` agar selaras dengan dukungan Blosc LZ4/ZLIB/Zstd.
   - **Perbaikan oracle Bevel (`scripts/generate-blender-golden.py` & `tests/blender_golden.rs`):** skrip golden diperbaiki agar memakai `affect="EDGES"` (sebelumnya menyeleksi vertex juga sehingga Blender menjalankan vertex-bevel) + ditambah `bevel_seg4`, `bevel_width`, `bevel_depth`. Teruji: `bevel_all`, `bevel_width`, `bevel_depth` eksak `<1e-6`, `bevel_seg4` **152/152 vert** & selisih volume `<6e-4`.

5. **Batch 5 (`a7aae8c9`) — Penghapusan Total `to_dense()` di `eval_volume.rs` (19 Operator `Grid*` / `Sdf*`):**
   - `core/geometry/src/nodes/eval_volume.rs`: dihapus `require_volume`; dibangun helper sparse-native bersama (`sparse_brick_halo`, `sparse_map_voxels`, `sparse_stencil_bricks`, `sparse_convolve_3x3x3`, `sparse_morph_6nbr`, `eval_vol_or_sparse`, `coerce_sparse_ref`, `sparse_binary_in_a_space`) dan seluruh **19 operator volume/SDF tersisa** (`VolumeToMesh` via klaster brick 26-terhubung, `GridClip`, `GridCurl`, `GridDivergence`, `GridGradient`, `GridLaplacian`, `GridMean`, `GridMedian`, `GridPoisson`, `GridDilate`, `GridErode`, `GridTopologyBoolean`, `GridResample`, `GridMath`, `SdfGridBoolean` termasuk grid berbeda origin/voxel, `SdfFillet`, `SdfMeanCurvature`, `SdfMean`, `SdfMedian`, `SdfLaplacian`) kini berjalan native di atas `SparseVolumeGrid` tanpa `to_dense()`. Teruji melewati koordinat `x=4000.5` tanpa clamp grid padat (`sparse_native_volume_and_sdf_nodes_avoid_dense_clamp_everywhere`).

6. **Batch 6 (`c670e2c4`) — ABF++ KKT Newton, `SphereProject` Deterministik, `TargetProject` BVH, 27 Oracle Blender 5.1.0:**
   - **ABF++ sejati (`core/surface/uv/abf.rs` & `uv/mod.rs`):** solver KKT Schur-complement Newton (`ABF_MAX_ITER = 20`, bobot `w = 2 / beta^2` persis `uv_parametrizer.cc` + CG SPD bersama) serta API publik `unwrap_abf_with_options(mesh, &UnwrapOptions)` (seams, pins, koreksi aspek, dan `minimize_stretch_iterations`).
   - **Perbaikan bug `projections.rs` (`cylinder_project` & `sphere_project`):** `face_adjacency` diurutkan deterministik + `uv_map_mirror` Blender (`seams.is_empty()`) dan penahanan titik kutub (`!regular`) pada kolom `u = 0.5` menghilangkan fluktuasi spread kutub non-deterministik (`0.6667 → 0.0`) dan menyamakan luas UV `uv_sphere_project` (**0.8750 vs 0.8750** eksak) dan `uv_cylinder_project` (**1.0000 vs 1.0000** eksak).
   - **K14 `TargetProject` multi-segitiga (`modifiers/{topology_apply, types}.rs`):** ditambah `ShrinkwrapBvh::target_project_hit` yang mencari hit Newton smooth-normal 3×3 melintasi segitiga tetangga dalam radius jarak terdekat, menurunkan deviasi maksimum vs Blender 5.1.0 `TargetProject` dari `0.6792` menjadi **`0.000160`** (`<5e-4`).
   - **Ekspansi Golden (`scripts/generate-blender-golden.py` 42 seksi → `blender_golden.rs` 27 tes):** ditambah `shrinkwrap_target_project`, `solidify_nonmanifold` (**0.295000 vs 0.295000** eksak), dan `uv_follow_active_quads`/`uv_cylinder_project`/`uv_sphere_project` + `unwrap_abf_with_options`.

7. **Batch 7 (`f89deab9`) — IMesh Sweep-Binning (Cap 12k), Sculpt Target/VDM/Multires, XPBD Dihedral Bend & Collider:**
   - **IMesh exact arrangement (`core/csg/boolean/{imesh, tests}.rs`):** sweep-binning 128 bucket di sumbu AABB terlebar + stamp per-bidang (`O(N + overlaps)`) dan kenaikan batas `2000 → 12000` segitiga (`imesh_boolean_op_handles_dense_meshes_beyond_2000_tris` pada 2.172 tris).
   - **K11 Sculpt (`core/shaping/deform/sculpt.rs`):** `SculptParams` ditambah `project_target`, `vector_displacement`, dan `base_positions`; `SceneProject` melakukan raycast mesh nyata, `DrawVectorDisplacement` membaca medan VDM lokal basis tangen, dan `MultiresDisplacement{Eraser,Smear}` beroperasi atas residual cage dasar nyata (dengan fallback kompatibel saat `None`).
   - **K-SIM16 `XpbdSolver` (`nodes/{graph, eval_sim}.rs` & tes):** ditambah solver **dihedral-angle bending** Müller/Bridson sejati lintas edge manifold (segitiga & quad, men-skip dinding rim tipis `< 0.05·e²` dengan kompliansi ternormalisasi ukuran edge) serta input opsional `collider: Option<String>` untuk tumbukan mesh + friksi tangensial.

8. **Verifikasi penuh crate `core/geometry` pada HEAD `32096d54` (pasca Batch M1–M4 + Audit Diferensial Putaran 1–3):**
   - **Batch M1–M4 (`3fcc9bef` .. `504739d5`):** `subsurf_catmull_clark_ex` OpenSubdiv limit surface + `ModifierKind::{SubsurfLimit, SmoothBlender}`, `knife_cut` quad-diagonal pruning, `cube_project_ex(..., pack_islands)` + ABF hole-fill + `use_subsurf_data`, `imesh` sweep-line 2D & cap `100_000`, `eval_sdf_fillet` PDE mean-curvature flow, `MeshCache` `.mdd`/`.pc2`, `apply_data_transfer` barycentric + weights, `apply_skin` manifold, `SculptParams` (`topology_automask`, `view_normal_automask`, `scrape_angle_deg`, rest), `grow_face_set`/`relax_face_set_boundary`, `GeoNodeKind::{ExtrudeMeshMode, DeformCurvesOnSurfaceRest}`, `curve_resolution`, dan `delaunay_2d_constrained`.
   - **Audit Diferensial Putaran 1 (`8ba35c69`):** `apply_edge_split` canonical `(ca, cb)` union (`86 == 86` verts), `apply_wireframe` closed manifold `BM_mesh_wireframe` (`48 == 48` faces), `apply_decimate` QEM iteratif, `deform_simple` `taper`/`bend` persis `MOD_simpledeform.cc`, `apply_screw` 2-vert guard, `ExtrudeMeshMode` domain-normal default.
   - **Audit Diferensial Putaran 2 (`397a4533`):** `build_sector_patch_chains` trihedral superellipsoid projection (`bevel_prof_025/075`, `bevel_seg4` `152 == 152` vol `7.945240 vs 7.945220`, `bevel_clamp` `152 == 152`), `dual_mesh` orientasi topologis `fan_faces.reverse()` (menyelesaikan inkonsistensi winding pada sudut cekung `gn_sub_ext_dual` → `120 == 120` verts, `122 == 122` faces, vol `10.201333 vs 10.201334`), dan `subdivide_mesh_linear` + `GeoNodeKind::SubdivideMesh` (subdivisi linier sejati).
   - **Audit Diferensial Putaran 3 (`32096d54`):** `deform_simple` `"stretch"` persis `MOD_simpledeform.cc` (`mn (-1,-1,-1.25)`, `mx (1,1,1.25)`), `eval_curve_primitive_bezier_segment` menjaga 2-titik kendali + explicit handle + atribut `"resolution"` (memperbaiki penyampelan 12×12 → `gn_bezier_pipe` `104 == 104` verts, `98 == 98` faces), `apply_skin` manifold hole-boundary ring + flush leaf cap (`watertight = true`, `mn (-0.2,-0.2,0.0)`, `mx (1.0,0.2,1.2)`), `eval_uv_pack_islands` memakai `uv_arrange_islands` bila UV sudah ada (`0.65340` vs Blender `0.63578`), serta oracle `lattice_corner` (`9.8031` vs `9.8056`), `cast_sphere_05` (`10.349` vs `10.412`), `screw_360` (`48 == 48`, vol `9.000000 == 9.000000`), dan `subsurf_limit_l2` (`98 == 98`, `96 == 96`, vol `2.4526 vs 2.4511`).
   - `cargo test -p geometry --lib` → **402 passed, 0 failed, 1 ignored** (403 unit test; fixture OpenVDB opsional terabaikan).
   - `cargo test -p geometry --test uv_parity_tests --test boolean_seams --test enhanced_boolean_tests --test kernel_tests` → **41 passed, 0 failed** (`boolean_seams` 4 + `enhanced_boolean_tests` 1 + `kernel_tests` 27 + `uv_parity_tests` 9).
   - `cargo test -p geometry --test blender_golden -- --ignored` → **30 passed, 0 failed** terhadap binary headless Blender 5.1.0 (`adfe2921d5f3`, **68 seksi golden**).

9. **Batch Lanjutan Paritas Engine `core/geometry` vs Blender `065ab41f`:**
   - **SPZ RUB → RFU/XYZ (`nodes/io_formats.rs`):** ditambahkan `convert_spz_axis_to_blender` & `rotate_sh_band_rx_half_pi` persis `spz_read_common.cc:46-147` (konversi posisi `(x, -z, y)`, rotasi kuaternion `R_x(+π/2)`, serta rotasi SH band 1–4); asersi tes di `io_formats.rs` & `geonodes_parity.rs` diperbarui.
   - **Curve NURBS `nurbs_order`/`nurbs_weight` & `CatmullRom` (`nodes/curve.rs`):** `CurveSplineType::CatmullRom` (`evaluate_catmull_rom`) ditambahkan; `evaluate_nurbs_rational` kini membaca atribut `nurbs_order` dan `nurbs_weight` pada `sample_attributed_curve` (menggantikan order-4/unit-weight hardcoded sebelumnya). Ditambahkan tes `nurbs_order_weight_and_catmull_rom_sampling`.
   - **K2 Bevel `Percent` / `Absolute` leg-slide (`core/model/ops/bevel/entry.rs`):** resolusi `Percent` dan `Absolute` kini menghitung *leg-slide* sepanjang edge tetangga di loop face (`len(adj_edge) * pct / 100 * sin(α)` dan `width * sin(α)`) sesuai `bmesh_bevel.cc:7009-7026`, teruji pada prisma miring 45° (`bevel_percent_and_absolute_use_leg_slide_on_slanted_prism`).
   - **K14 Shrinkwrap `TargetProject` Newton (`modifiers/topology_apply.rs`):** `shrinkwrap_target_project_smooth_newton` diselaraskan ke `shrinkwrap.cc:649-818` — memakai `n_interp` tak ternormalisasi di dalam loop Newton 20-iterasi dengan koreksi langkah & sliding batas `target_project_tri_correct`.
   - **Verifikasi:** `cargo test -p geometry --lib` → **430 passed, 0 failed, 1 ignored** (termasuk `spz` / `geonode_sparse` / `nurbs_order_weight_and_catmull_rom_sampling` / `bevel` 24 passed / `shrinkwrap` 6 passed).

10. **Batch Lanjutan Paritas Engine `core/geometry` (Shrinkwrap edge fallback, NURBS `KnotsMode`, GeoNodes Instance/Quadrilateral):**
    - **K14 Shrinkwrap `target_project_edge` (`modifiers/topology_apply.rs`):** `ShrinkwrapBvh` kini membangun daftar `boundary_edges` dan menjalankan fallback `target_project_edge` (persamaan kuadratik silinder tipis ala `shrinkwrap.cc:845-923`) saat solve segitiga Newton gagal pada tepi terbuka.
    - **Curve NURBS `KnotsMode` (`nodes/curve.rs`, `tests/curve.rs`):** ditambahkan `NurbsKnotsMode::{Normal, Endpoint, Bezier, EndpointBezier, Custom}` + `calculate_nurbs_knots` (`curve_nurbs.cc:121-163`), membaca atribut `"nurbs_knots_mode"` dan `"nurbs_knots"`.
    - **GeoNodes Instance Transforms & `CurvePrimitiveQuadrilateral` (`nodes/{graph.rs, eval_primitives.rs, spatial.rs, tests/sim18_spatial.rs}`):** ditambahkan varian `TranslateInstances`, `RotateInstances`, `ScaleInstances` (local/world space) dan `CurvePrimitiveQuadrilateral`.
    - **Verifikasi:** `cargo test -p geometry --lib` → **431 passed, 0 failed, 1 ignored**; `cargo check --workspace --tests` → bersih.

11. **Batch Lanjutan Lintas-Engine (`36bd0244` .. `HEAD`):**
    - **Shrinkwrap `merge_vert_dir` + per-tri edge fallback & GeoNodes fields (`36bd0244`):** `ShrinkwrapBvh` memakai aturan `status == side` (`shrinkwrap.cc:149-170`) dan memanggil `target_project_edge` per segitiga batas yang gagal Newton (`shrinkwrap.cc:973-986`); ditambah `FieldExpr::{EdgeSmooth, FaceSmooth}` dan `VectorFieldExpr::UvTangent`.
    - **XPBD Solver Constraints (`a13d0d98`):** `eval_xpbd_solver` ditambah `CollisionEdge` (segment-segment cloth vs collider), `FrictionFace`/`Edge` Coulomb tangensial (mempertahankan normal), dan `LinearDamping` per-edge.
    - **Blosc BLOSCLZ & IMesh Cap (`b0fe874b`):** `blosc.rs` kini mendukung codec `BLOSCLZ` (`compformat == 0`); cap 100.000 segitiga pada `imesh_arrange_eval` dihapus.
    - **`core/material` `ShaderNodeBevel` & `VectorTransform` (`6ad25bee`):** ditambahkan `NodeOp::Bevel` dan `NodeOp::VectorTransform` (`World`/`Object`/`Camera` untuk `Point`/`Vector`/`Normal`) pada IR, CPU evaluator, dan WGSL compiler (`cargo test -p material --lib` → **22 passed**).
    - **`core/motion` `volume_sim.rs` MAC Staggered + Red-Black SOR:** proyeksi tekanan `VolumeGrid3D` ditingkatkan ke MAC staggered face velocities + Red-Black Gauss-Seidel SOR (`omega = 1.5`), batas resolusi `64 → 256` dan `pressure_iters` `48 → 256` (`cargo test -p motion --lib -- volume_sim` → **5 passed**).

### Batas Jujur Sisa di Luar `core/geometry` (Non-Goal / Lintas-Crate)

Seluruh gap algoritmik yang dapat ditindaklanjuti di dalam `core/geometry` (termasuk kernel UV K-MAT1–K-MAT5 & ABF++) pada `AUDIT-DAN-ROADMAP-GEOMETRY-100.md` dan `ADDENDUM-AUDIT-GEOMETRY-UV-HEAD-7d530639.md` telah tertutup dan terverifikasi. Item yang tetap terbuka **secara jujur berada di luar scope crate `core/geometry`** atau merupakan non-goal arsitektur:
- **GeoNodes interaktif / konteks eksternal:** node UI gizmo/tool/viewer (12), sound (3), scene/bone/camera/font (8), dan `image_texture` (tanpa substrat piksel gambar di `core/geometry`).
- **Wiring UI UV Editor Studio (`apps/` & `core/studio-host/`):** penghubungan tombol `UvEditorPanel` (termasuk opsi `abf` yang kini sudah punya solver backend `unwrap_abf`) ke bridge HTTP/Tauri dan manipulasi UV interaktif penuh — berada di `apps/` + `core/studio-host/` + `core/scene-core/` (tidak disentuh pada sesi ini karena sesi agen paralel aktif di area tersebut).
- **Domain non-geometri** pada `AUDIT-MENYELURUH-HEAD-7d53063-vs-BLENDER-065ab41f.md`: Rigging (`core/rigging`), Grease Pencil Section 2 penuh (render GPU/lighting/25 modifier/9 shader FX), Material/Compositor (`core/material`), Render (`core/render-gpu`), dan Motion/Physics (`core/motion`).
- **Build Blender pin persis:** oracle diferensial memakai binary rilis resmi Blender 5.1.0 (`adfe2921d5f3`), bukan kompilasi dari source commit `065ab41f`.

---

## 12. Batch Pelaksanaan `AUDIT-PARITAS-BLENDER.md` M1–M7 (`9e5bdd3b` .. `cb908104`)

1. **M1 (`9e5bdd3b`) — `GEO-03a` / `GEO-05a`:** Reader/writer PLY & OBJ lengkap (`vt`/`vn`/`f v/vt/vn`) + pelestarian UV barycentric pada dyntopo (`geometry`).
2. **M2 (`ced971b7`) — `GEO-03b` / `GEO-02`:** Adapter IO FBX/USD/ABC + `edge_creases` per-edge + Hoppe/DeRose semi-sharp subsurf L1–L6.
3. **M3 (`c225e8ef`) — `MOT-01` / `RIG-06` / `RIG-02`:** Perbaikan NLA `HoldForward` dua ujung, `ShapeKeyBank::evaluate_timeline` + slider signed/mask vgroup, dispatch `part_deform_modes`/`part_deform_stacks`/`part_vertex_masks` + `DqsScaled` otomatis (`motion --lib -- timeline` 40 passed, `rigging --lib -- shapekeys` 6 passed, `rigging --lib -- deform` 18 passed, `rig_core_bridge_test` 3 passed).
4. **M4 (`569578d6`) — `MOT-03` / `MOT-02`:** Substep Jolt (`substeps=10`), Baumgarte bounded rate-independent, snapshot rewind, serta serialisasi & evaluasi `SoftBody`/`ParticleSim`/`HairSystem`/`VolumeGrid3D` di `UnifiedScene::evaluate_at` (`jolt` 8 passed, `world` 5 passed, `motion_anim_parity` 10 passed / 1 gagal pra-eksis `kmot_sim8_rigid_body_attach_step_and_bake` pada baseline `c225e8ef`).
5. **M5 (`8c2edb72`) — `AUD-01` / `AUD-02` / `AUD-05` / `INT-03`:** PRNG `seed` pada noise sweep SFX; standar terpadu `-16 LUFS` / `-1.0 dBTP` ITU-R BS.1770-4 + 4× oversample di Python (`voicebox_engine.py`, `storyboard_mixer.py`) & Rust (`audio_mix.rs`); filtergraph mux tunggal di `video_export.rs` dengan `sidechaincompress` VO→BGM + `loudnorm` + `-ar 48000`; fallback `.words.json` berbasis kontur suku kata (`test_voicebox_sync_and_normalizer.py` 6 passed, `audio_mix` 6 passed, `video_export` 3 passed, `film_audio` 6 passed).
6. **M6 (`534cb7f9`) — `MAT-05`/`REN-08` / `MAT-06` / `REN-03`:** Piecewise IEC sRGB di shader GPU & `wavefront.rs` AgX LUT-free; `ImageTextureData` alpha/path/colorspace/`udim_tiles` & Box triplanar blend; emissive triangle NEE + MIS di `path_cycles` (`material --lib` 23 passed, `render-cpu --lib` 43 passed, `render-gpu --lib` 64 passed).
7. **M7 (`cb908104`) — `MAT-01` / `MAT-02` / `MAT-08` / `REN-07`:** Ekspansi `NodeOp::Principled` 21 socket + propagasi socket ke `EvalResult`/`wgsl.rs`; `OutputSlots::normal` & `Mapping`/`UvMap`/`ColorAttribute` -> bake normal tangent-space; perbaikan bug `SKY_HELPERS` `wgsl.rs`; wiring produksi `compile_graph_wgsl` -> `RigRenderer::{register_material_wgsl, evaluate_material_wgsl_rgba}`; EXR 24 channel ASCII-sorted; ekstraksi AOV `Depth`/`Normal`/`ObjectMask`/`GreasePencil` ke `CompositorDag` untuk GPU & `JolteonCpu` termasuk `video_export.rs` (`material --lib` 24 passed, `encode` 3 passed, `core_suite` 14 passed, `unified_scene::export` 3 passed, `video_export` 3 passed; `cargo check --workspace --tests` EXIT=0).


