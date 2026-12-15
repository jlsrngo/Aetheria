# Dokumentasi Gap Paritas Blender — Audit Detail per Kategori

- **Tanggal audit:** 15 Desember 2026
- **Baseline code Aetheria:** committed HEAD `6bd6e8d2` pada branch `chore/merge-queue-setup` (product code identik `a18b2189`) — semua verdict code di dokumen ini merujuk ke committed tree tersebut (`git grep/show HEAD:`), **bukan** working tree yang kotor.
- **Acuan Blender:** v5.3.1 tag stabil, commit `6dba84d9` (binary lokal ter-pin di `.cache/blender/blender-5.3.1-windows-x64/`, source dikutip dari sparse checkout audit sebelumnya yang dicatat di `AUDIT-PARITAS-BLENDER.md`).
- **Dokumen yang diaudit:** seluruh `DOKUMENTASI-*.md` di root (8 dokumen spesifikasi), `LAPORAN-STATUS-PARITAS*.md` (indeks + 8 domain), `TABEL-PERSENTASE-PARITAS-GREASE-PENCIL.md`, `AUDIT-PARITAS-BLENDER.md`, `AUDIT-MENYELURUH-HEAD-7d53063-vs-BLENDER-065ab41f.md`, `BUKTI-PELAKSANAAN-AUDIT.md`, dan `benchmarks/gp_parity/README.md`.
- **Scope:** **engine + backend saja** — core crates, jalur evaluasi/render/export di `core/scene-core`, pipeline GPU/CPU, kontrak tool LLM dan GBNF. UI React/Studio (panel, viewport, editor TS) **di luar scope** sesuai keputusan pemilik dan tidak dihitung sebagai gap; wiring Rust di balik UI tetap dihitung.

**Label bukti yang dipakai di dokumen ini:**

- `[terukur]` — digrep/diprobe/dieksekusi pada sesi audit ini (HEAD `6bd6e8d2`, binary Blender 5.3.1 lokal, atau clean worktree).
- `[dibaca]` — dibaca langsung kodenya oleh auditor/sub-agent pada sesi ini.
- `[audit]` — dari `AUDIT-PARITAS-BLENDER.md` (audit 14 Des 2026 + re-audit §9 + log eksekusi M1–M7 §9.8), tidak di-grep ulang sesi ini; kode domain terkait tidak berubah sejak itu kecuali yang disebut lain.

**Verdict:** `FIXED` = perilaku setara sudah ada di jalur produksi · `PARTIAL` = sebagian jalan, sebagian belum · `STILL OPEN` = belum ada/tidak ter-wire · `CLAIM SALAH` = klaim dokumen bertabrakan dengan bukti kode/probe · `TIDAK TERVERIFIKASI` = tidak bisa dibuktikan dari eksekusi yang tersedia.

**Catatan WIP (penting):** working tree saat audit punya 17–18 file GP yang belum ter-commit (`+2617/−413` menurut sub-agent GP). Perubahan itu **dinilai terpisah** di Kategori 10.3 dan tidak mengubah verdict committed di kategori mana pun. Compile WIP belum terverifikasi (cargo dilarang selama audit sub-agent).

---

## Ringkasan eksekutif

1. **Set dokumennya sendiri adalah gap pertama.** Satu domain (Geometry) dokumen sumbernya sudah dihapus tetapi indeks masih menautkannya; semua header masih ber-pin Blender lama `065ab41f` padahal acuan aktual adalah v5.3.1; dan ada tiga generasi audit yang menumpuk tanpa penanda superseded.
2. **Pola gap dominan bukan “fitur belum dibuat”, melainkan “kernel selesai di level crate, belum ter-wire ke jalur produksi”** — pola yang sama di Rigging (B-Bone/envelope), Motion (partikel/softbody/hair/volume), Physics (DynamicPaint/Ocean), Workflow (depsgraph/CoW/sequence-job), dan GP (LineArt di stack, easing, flood/Potrace).
3. **Sebagian temuan audit Dec 14 sudah ditutup milestone M1–M7 dan terverifikasi lagi di HEAD sesi ini:** MOT-01 (NLA HoldForward), substep rigid MOT-03 jalur utama, MAT-02 wiring WGSL, filtergraph audio + loudnorm, GEO-02/03 sebagian besar, guiding REN-02 inti, GP pool 128 + SMAA + FX wiring.
4. **Gap terberat yang masih terbuka:** material GP committed (6 field vs 45 properti Blender), bukti pixel-parity GP yang belum pernah hijau end-to-end, point-cache semua subsistem (K-SIM20/MOT-02), roll FK (RIG-01), heat >1500 vertex (RIG-05), boolean exact GEO-01, bake pass-filter MAT-04, MNEE REN-01.

---

## Kategori 0 — Integritas set dokumen root

### 0.1 Dokumen Geometry hilang, indeks masih menautkannya

- **Klaim:** `LAPORAN-STATUS-PARITAS.md:15` merujuk `LAPORAN-STATUS-PARITAS-GEOMETRY.md` + `AUDIT-DAN-ROADMAP-GEOMETRY-100.md`, dan `:5` merujuk `DOKUMENTASI-GEOMETRI-RUMIT-SETARA-BLENDER.md` sebagai dokumen induk Bagian I. `[terukur]`
- **Fakta:** ketiga file (plus `ADDENDUM-AUDIT-GEOMETRY-UV-HEAD-7d530639.md`) dihapus dalam satu commit `ae03034c` (“docs: remove completed root geometry audit/parity docs”, 14 Des). Indeks terakhir diubah 15 Des (`807ff1c6`) — *setelah* penghapusan — tanpa memperbarui baris itu. Rujukan telanjang ke file terhapus juga masih ada di `LAPORAN-STATUS-PARITAS-GREASE-PENCIL.md:24,33`, `AUDIT-MENYELURUH...md:8,9,87`, `BUKTI-PELAKSANAAN-AUDIT.md:5,6,1173,1250`.
- **Akibat:** persentase Geometry di indeks (81,2% kernel, ~85% §1–§9+II.1, 47,1% sensus GeoNodes, 76,7% kekuatan tes) **tidak dapat diverifikasi dari repo**. Audit Dec 14 sudah menandainya tidak terverifikasi; keadaan hari ini identik.
- **Verdict:** `CLAIM SALAH` (tautan mati + angka tanpa sumber). **Perbaikan:** pulihkan file dari git history, atau ganti baris indeks menjadi penunjuk ke `AUDIT-PARITAS-BLENDER.md` §Geometry dengan catatan “dihapus di `ae03034c`, tersedia di git history”.

### 0.2 Pin Blender tidak seragam di seluruh set

- **Fakta:** hanya `AUDIT-PARITAS-BLENDER.md` yang beracuan v5.3.1 (`6dba84d9`, tag stabil 7 Des). Kedelapan `DOKUMENTASI-*`, kedelapan `LAPORAN-*`, indeks, TABEL GP, `benchmarks/gp_parity/README.md`, `AUDIT-MENYELURUH`, dan `BUKTI-PELAKSANAAN-AUDIT` (implisit) masih ber-pin `065ab41f` — main 11 Des, yang **33 commit di atas v5.3.1** dan divergen (bukan lebih tua). `[terukur]`
- **Besar dampak:** audit Dec 14 melakukan census antar-pin dan menemukan hanya satu perubahan GP (fix Time Offset), jadi risiko salah-acuan kecil — tetapi pembaca tidak bisa tahu pin mana yang berlaku untuk klaim mana tanpa membaca tiga dokumen audit.
- **Perbaikan:** tetapkan dua peran eksplisit di header tiap dokumen: v5.3.1 `6dba84d9` = acuan audit stabil; `065ab41f` = acuan spec warisan 11 Des.

### 0.3 Link absolut per-mesin

- **Fakta:** 147 kemunculan link `file:///e:/JS/Aetheria/…` di 5 dokumen `DOKUMENTASI-*` (Animation 11, Compositing 20, Physics 35, Rendering 16, Shading 17, Workflow 48). 144 targetnya ada di HEAD; 1 target unik hilang — `DOKUMENTASI-GEOMETRI-RUMIT-SETARA-BLENDER.md` (3 kemunculan di dokumen Workflow). Semua 147 mati di clone/GitHub mana pun selain mesin asal (`e:`). `[terukur]`
- **Perbaikan:** konversi ke link relatif repo.

### 0.4 Coverage ID kernel: spec vs laporan vs indeks

| Domain | Di spec | Di laporan | Temuan |
|---|---|---|---|
| GP | 28 (K-GP1–28) | 30 (28 + subdivisi `K-GP20.1/20.2`) | Tidak punya baris di tabel indeks — hanya catatan kaki. 0 baris “parsial”, padahal TABEL GP mengakui 9 kernel “Minor deviasi 0,85”. |
| Rigging | 24 | 24 | Konsisten tekstual; masalahnya ada di isi (Kategori 3). |
| Animation | 14 | 14 | 1 baris parsial tanpa ID (Aligned, `LAPORAN-ANIMATION:36`) vs indeks “SELESAI (Engine)”. |
| Shading | 20 | 20 | **13 baris berlabel “(sebagian)”** vs indeks “SELESAI (Engine/Bake) K-MAT1–K-MAT20”. |
| Physics | 23 | 23 | Label parsial + daftar tertunda (`LAPORAN-PHYSICS:59`) vs indeks “K-SIM1–K-SIM23 selesai”. |
| Rendering | 24 | 23 | **K-REN11 (EEVEE VSM/Contact/Jittered Shadows) ada di spec (`spec:65,186`), 0 kemunculan di laporan** — indeks tetap mengklaim K-REN1–24. Hampir semua kernel lain berlabel parsial/sebagian. |
| Compositing | 20 level-1 | 58 (20 + 38 sub-ID `K-CMPx.y`) | Sub-ID adalah subdivisi sah; pola “selesai **dengan deviasi**” dinyatakan eksplisit per kernel — transparan, tapi label SELESAI di indeks menelan deviasi itu. |
| Workflow | 20 | 20 | Konsisten tekstual; gapnya di wiring (Kategori 8). |

### 0.5 Angka jumlah test — akurat secara aritmetika, bukan bukti lulus

Hitungan ulang sesi ini (`git grep '#\[(tokio::)?test\]'` di committed tree, dikurangi `#[ignore]`) **cocok persis** dengan klaim indeks untuk ketujuh crate: geometry 458 (459−1), rigging 100, motion 112, material 25, render-cpu 46, render-gpu 64, scene-core 220 — dan identik juga di `dc3ff858` yang dikutip indeks. `[terukur]` Batasnya: atribut membuktikan keberadaan, bukan kelulusan (tidak ada cargo yang dijalankan selama audit sub-agent); integration test di `tests/` (geometry 344 atribut) memang tidak masuk klaim `--lib`.

### 0.6 Kutipan basi yang masih hidup

- Persentase Geometry lama (0.1) hanya tersisa di indeks aktif.
- Skor komposit 65,7% dan skor per-area di `AUDIT-MENYELURUH` (baseline `7d53063`) tidak ditandai superseded, padahal sebagian sudah ditutup M1–M7.
- `AUDIT-PARITAS-BLENDER.md` sendiri berlapis tiga zaman (§1–8 di `255189e6`, re-audit §9 di `2efee03b`, penutupan M1–M7 di §9.8) tanpa penanda mana yang terkini di tiap baris.
- `BUKTI-PELAKSANAAN-AUDIT.md`: sampling 18 item oleh sub-agent integritas semuanya terbukti (hash commit + simbol ada di HEAD); kelemahannya hanya atribusi commit per item yang tidak dicantumkan dan subseksi awal B1/B2/B4 yang sudah tersupersede seksi lanjutannya sendiri.

---

## Pembaruan pasca-audit — branch `feat/geometry-gaps` (GEO-01…09)

> Ditambahkan setelah pengerjaan branch `feat/geometry-gaps` atas audit ini (HEAD `2adfa47a`). Kategori 1 di bawah tetap teks baseline audit terhadap code `a18b2189`; status terkini GEO-01…09 adalah sebagai berikut (masing-masing terverifikasi test fokus per item pada commitnya):

| Item | Status setelah branch | Commit | Sisa gap yang masih terbuka |
|---|---|---|---|
| GEO-01 | FIXED (opt-in) | `14378d99` | Jalur Auto tetap drift ~5e-5 pada corpus E4 (terukur); solver Exact adalah opt-in eksplisit `BoolSolver::Exact`. Blanket exact-first ditolak karena terukur 100–1000× lebih lambat pada koordinat generik. |
| GEO-02 | FIXED (deviasi terdokumentasi) | `95e400dc`, `c241f125` | Authoring creases per-edge + `render_levels` selesai; adaptive subdivision adalah retessellation dyntopo di jalur render saja (deviasi dari adaptive screen-space Blender, dicatat di kode). |
| GEO-03 | FIXED | `a5410cea`, `01e335a2`, `d4935f2d`, `b1241dda`, `87292075`, `c568a011`, `5c65b583` | USDC decoder (crate ≥0.4) + FBX deformer/skeleton/bind-pose/animation (API `read_fbx_rigged_bytes_with_limits`) selesai. Sisa tercatat: nilai attribute USDC time-sampled tidak didecode; FBX blendshape deformer tidak diinterpretasi; crate USDC <0.4 ditolak eksplisit. |
| GEO-04 | FIXED | `8cf72f6c`, `2adfa47a` | Dedup penuh per keputusan pemilik: conditioning mendelegasikan voxel remesh + UV unwrap/pack ke implementasi kanonik geometry (vendored SDF/Freudenthal + ARAP packer + `uv_policy` conditioning dihapus, −722/−1948 baris). Conditioning mempertahankan repair/decimate/quadrify/print adapter sebagai domain print-prep. Deviasi tercatat di `conditioning/src/voxel.rs`/`uv.rs` (parameter `project`, cap grid geometry 128/axis). |
| GEO-05 | FIXED | `4f953a2e`, `bbb89b55`, `8fd32d1a` | Mode Blur/Blob/Plane/Smear/Scrape/Trim/Simplify selesai; Trim kini clip topologi per-face, Simplify collapse edge lokal via dyntopo, dan jalur global voxel dyntopo mentransfer UV/warna/skin. |
| GEO-06 | FIXED | `823792a8` | — |
| GEO-07 | FIXED (dengan simplifikasi terdokumentasi) | `269a76d7` | Skin memakai rata-rata radius root/tip per vertex; urutan reveal Build dari jarak centroid ke pusat AABB. |
| GEO-08 | FIXED (API caller-supplied) | `e425fcb0`, `ae027875` | Patch NURBS U×V rasional selesai; teks outline TTF selesai lewat `make_text_3d_from_ttf` dengan font bytes dari caller — tidak ada aset font bawaan (keputusan isolasi workspace). |
| GEO-09 | FIXED | `ea4aa5a0` | — |

Verifikasi di HEAD branch (`2adfa47a`): `cargo test -p geometry --lib usd::` 6 passed (termasuk fixture USDC Blender asli); `cargo test -p geometry --lib fbx::` 7 passed (termasuk fixture FBX rigged Blender asli + ASCII rigged); `cargo test -p conditioning --lib` 40 passed (termasuk jaminan voxel soup: watertight, 1 komponen, 0 self-intersection, 2 material); `cargo check --workspace --tests` Finished (exit code laporan shell adalah artefak pipeline PowerShell); `cargo check -p scene-core --tests` Finished. Tidak ada `Cargo.toml` root/`docs/` routing yang tersentuh di luar sinkronisasi mekanis GEO-04 yang disetujui pemilik di `docs/GEOMETRY.md`.

## Kategori 1 — Geometry (Section 1)

Sumber dokumen: spec Section 1 (`DOKUMENTASI-GEOMETRI-RUMIT-SETARA-BLENDER.md`) **tidak ada di repo** (lihat 0.1); verdict di bawah dari `AUDIT-PARITAS-BLENDER.md` §5.5/§8.1 yang diverifikasi ulang ke HEAD oleh sub-agent Geometry+Physics. Catatan penting: verdict GEO-01…09 di audit §9 bertanggal *sebelum* commit M1 (`9e5bdd3b`) dan M2 (`ced971b7`) pada 14 Des — keduanya ancestor HEAD, jadi untuk GEO-02/03/05a verdict audit lama **basi** dan tabel di bawah memakai keadaan HEAD hari ini.

### 1.1 GEO-01 — Boolean: float + perturbasi dulu, exact hanya fallback — `STILL OPEN` `[terukur]`

- **Kode HEAD:** `core/geometry/src/core/csg/boolean/ops.rs:120-174` — urutannya base float BVH → bila hasil clean langsung return → **5 set perturbasi** (`PERTURBS:142-149`, geser/skala operand-B ~1e-6 … 1,3e-4×skala) → repair → exact `imesh_boolean_op:174` hanya sesudahnya. Jalur unchecked punya perturbasi kedua (`:347-376`).
- **Blender:** solver EXACT MeshArr tidak mengubah koordinat input pada jalur utama (`GEO_mesh_boolean.hh:23`); probe headless audit: boolean difference coplanar menghasilkan volume **tepat 4,0** dan 0 tepi non-manifold.
- **Besar gap:** pada kasus coplanar (kasus rakitan paling umum) volume bisa meleset ~1e-4 relatif tanpa peringatan; exact hanya tercapai bila base kotor *dan* semua perturbasi gagal. Tidak ada mode solver eksplisit per-operator.
- **Dampak:** presisi rakitan aset berubah senyap. **Prioritas: P1.** Arah: arrangement/exact sebagai fallback pertama atau mode eksplisit + gate uji coplanar volume-eksak.

### 1.2 GEO-02 — Subsurf: level & crease sudah diperbaiki, sisanya belum — `PARTIAL` `[terukur]`

- **Sudah tertutup:** storage per-edge `edge_creases: BTreeMap<(usize,usize),f32>` (`core/model/mesh.rs:269` + setter/getter `:309-318`); stack clamp naik ke `(1,6)` (`modifiers/stack.rs:100,110`); kernel `levels.min(6)` (`subsurf.rs:58`), baca crease (`:51`), blend semi-sharp (`:213-221`), propagasi bobot ke anak (`:234-248`).
- **Masih gap:** tidak ada `renderLevels` terpisah dari level viewport dan tidak ada adaptive subdivision (grep di `modifiers/` = 0); jalur authoring stack tetap memakai bool global `crease_sharp.then_some(55.0)` (`stack.rs:101,111`), bukan bobot per-edge.
- **Blender:** `levels/renderLevels` s.d. 6, crease per-edge 0..1, adaptive (`DNA_modifier_types.h:260-274`).
- **Prioritas: P2.** Arah: field crease per-edge di jalur stack + level render terpisah.

### 1.3 GEO-03 — IO aset: nama format sudah setara, kedalaman belum — `PARTIAL` `[terukur]`

- **Sudah tertutup:** dispatch impor kini 9 ekstensi (`io/import.rs:1305-1325`); cap naik ke **256 MiB / 5.000.000 faces** (`:15-16`) dan bisa dikonfigurasi (`ImportOptions:19-35`); OBJ kini mem-parse `vt/vn/usemtl/o/g` dan indeks negatif, ekspor `vt` + `vn` per-face (`export/obj.rs:89-131` — vn adalah face-normal hitung, bukan normal halus asal); PLY ascii+binary LE/BE dengan properti arbitrer (`ply.rs:181-237`), ekspor binary-LE.
- **Masih gap (kedalaman):**
  - **FBX:** binary + ASCII scrape hanya mengambil Vertices/PolygonVertexIndex/**UV layer pertama**/material-index; dari Model hanya `Lcl Translation` — **Rotation/Scaling tidak pernah dibaca** (header `fbx.rs:5` mengklaim TRS, grep membantahnya); tanpa normal, deformer, skeleton, animasi.
  - **USD:** hanya `.usda` teks `def Mesh` (points/counts/indices/`primvars:st`, time-sample pertama); **`.usdc` selalu `Err`** (`usd.rs:297`); normals/material/transform/composition tidak didukung.
  - **Alembic:** parser Ogawa ada, tetapi wrapper impor hanya mengambil sample titik **pertama**; normal/UV dibuang.
  - **Ekspor:** dispatch hanya glb/obj/ply/stl/3mf/step (+blend via path eksternal) — format FBX/USD/ABC ada sebagai writer terpisah tetapi tidak masuk dispatch ekspor utama.
- **Blender:** importer PLY/FBX/USD/Alembic/OBJ lengkap. **Prioritas: P1 (kedalaman FBX/USD), sisanya P2.**

### 1.4 GEO-04 — Remesh/UV terduplikasi geometry ↔ conditioning — `STILL OPEN` `[terukur]`

- **Fakta:** dua remesher voxel hidup berdampingan — geometry Surface-Nets scanline (`core/shaping/remesh/voxel.rs:11`) dan conditioning SDF+FloodFill+Freudenthal (`core/conditioning/src/voxel.rs:48`); dua jalur UV — LSCM/MaxRects geometry dan ARAP/MaxRects conditioning. **Keduanya ter-wire ke produksi** (`scene-core/forma_bridge.rs:412-431` memakai geometry; `hullyeah_bridge.rs:145,188,201` memakai conditioning; satu file bahkan memakai keduanya, `hullyeah_bridge.rs:372`).
- **Blender:** satu jalur kanonik OpenVDB. Kontrak owner repo sendiri (`docs/GEOMETRY.md` §4) menempatkan repair/remesh/UV hanya di conditioning.
- **Dampak:** hasil bisa berbeda antar-pintu untuk fitur bernama sama; setiap fix harus dua kali. **Prioritas: P1.** Arah: satu remesher + satu jalur UV kanonik di conditioning, geometry jadi adapter tipis.

### 1.5 GEO-05 — Sculpt: UV dyntopo sudah diperbaiki, 6 brush masih hilang — `PARTIAL` `[terukur]`

- **Sudah tertutup:** split dyntopo kini menginterpolasi UV/warna secara barycentric (midpoint = rata-rata edge `dyntopo.rs:166-194`, centroid fan `:274,283`; `clear()` hanya bila lookup kosong `:124-138`) — klaim M1 terverifikasi.
- **Masih gap:** `SculptMode` tetap 34 varian tanpa padanan Trim / Scrape polos / Simplify / Blob / Smear umum / Plane / Blur (padanan dekat hanya `MultiplaneScrape`, `MultiresDisplacementSmear`, `Flatten`); interpolasi UV per-**vertex** menimpa UV seam (vertex sama, corner berbeda); jalur global `dyntopo_retessellate` fallback ke voxel remesh yang membuang atribut.
- **Blender:** seri brush `DNA_brush_enums.h` 1–35 + Trim; dyntopo menginterpolasi custom-data PBVH. **Prioritas: P2** (seam UV per-corner adalah bagian dari ini).

### 1.6 GEO-06 — Decimate 1 mode + modifier stack tidak lengkap — `STILL OPEN` `[terukur]`

- **Fakta:** decimate hanya Collapse-QEM (`decimate.rs:5-23`, lantai `ratio.clamp(0.05,1.0)`), dan ada impl kedua di stack dengan lantai **berbeda** `clamp(0.0,1.0)` (`topology_apply.rs:1449ff`) — inkonsistensi internal yang ditemukan sub-agent. Grep Dissolve/Unsubdivide = 0. `ModifierKind` = 42 varian.
- **Blender:** 3 mode decimate (Collapse/Unsubdiv/Dissolve, `MOD_decimate.cc:173-192`) dan ±62 modifier mesh.
- **Besar gap:** mode decimate 1/3; ±16 tipe sim/volume (cloth/fluid/ocean/dynamicpaint/lineart/meshdeform/volume_*) bukan varian stack melainkan sistem terpisah di motion. **Prioritas: P2.**

### 1.7 GEO-07 — Modifier Build & Skin salah semantik total — `STILL OPEN` `[dibaca]`

- **Build Aetheria** (`stack.rs:356-366`): menskalakan semua vertex dari centroid ×factor. **Blender** (`MOD_build.cc:80-94`): fraksi face/edge terungkap = `(ctime−start)/length`. Pada factor 0,5: Blender menampilkan 50% face pada ukuran penuh; Aetheria menampilkan 100% face pada ukuran 50% — selisih cakupan tampil 50 poin persentase, semantik salah total.
- **Skin Aetheria** mengambil semua edge mesh sebagai skeleton dengan radius skalar tunggal; Blender memakai layer skin root/branch + radius per-vertex.
- **Prioritas: P1** (Build adalah alat animasi reveal harian).

### 1.8 GEO-08 — Tanpa NURBS surface patch; teks bitmap — `STILL OPEN` `[terukur]`

- **Fakta:** tidak ada evaluator patch NURBS U×V (grep `pntsu/pntsv` = 0); kurva NURBS hanya 1D (`curves.rs:1-50`). Teks dibangun dari font bitmap 5×7 bawaan, tiap piksel satu box `unit*0.92` terpisah, lowercase dipaksa uppercase, karakter tak dikenal error.
- **Blender:** `Nurb{pntsu/pntsv,resolu/resolv,orderu/orderv,knots}` surface penuh; teks dari outline VFont.
- **Prioritas: P2** (patch bisa dibangun dari evaluator Cox-de Boor yang sudah ada).

### 1.9 GEO-09 — “icosphere” di jalur ops dipetakan ke UV sphere — `PARTIAL` `[terukur]`

- **Fakta:** doc di `create.rs:75` mengakuinya, dan `:94` tetap `"ico_sphere"|"icosphere" => make_sphere(…,12,8)`. Icosphere sejati **ada** di GeoNodes (`nodes/graph.rs:1788`, midpoint normalization) tetapi hanya ter-wire ke node primitive GeoNodes; jalur ops tidak memakainya.
- **Blender:** icosphere subdiv 1/2/3 = 12/42/162 vertex tri-seragam (probe audit) — topologi pole UV tidak bisa mereproduksinya.
- **Quick win (S):** wire `icosphere_mesh` yang sudah ada ke `primitive_mesh` di `create.rs:94`. **Prioritas: P2.**

---

## Kategori 2 — Physics, Simulation & Geometry Nodes

Pola umum domain ini (sub-agent Geometry+Physics): **kernel motion/geometry umumnya terbukti ada; klaim berlebih terkonsentrasi pada wiring produksi** — persis pola MOT-02. Laporan sendiri tidak sepenuhnya jujur di level ringkasan: baris “seluruh kernel K-SIM1–K-SIM23 telah diimplementasikan” (`LAPORAN-PHYSICS:54`) bertabrakan dengan daftar “Belum:”/deviasi di `LAP:9,14,15,19,22,24,26,36-48` dan diringkas jujur di `LAP:59`.

### 2.1 K-SIM20 + MOT-02 — Point cache & konsumsi simulasi di `evaluate_at` — gap produksi terbesar Section 6 — `CLAIM BERLEBIH` `[terukur]`

- **Kernel ada:** `CacheExtrapolation` Clip/Extend/PingPong/Repeat (`pointcache.rs:183-195`), `sample_series_extrapolated:201`, `PointCacheSet:278`.
- **Konsumen produksinya tidak ada:** ekstrapolasi cache punya **0 konsumen** di scene-core/studio/apps. `evaluate_at` hanya memakai cache **cloth** (`sample_cloth_cache` `physics.rs:1201-1216`, polos tanpa ekstrapolasi). Particle/softbody/hair/volume dibaca dari **live state** (`samples()`, strand points, grid kini) — bukan point cache terindeks waktu, sehingga scrub mundur tidak deterministik untuk keempatnya. Satu-satunya stepping otomatis di jalur ekspor adalah jolt+cloth (`video_export.rs:735-738`).
- **Blender:** depsgraph mengevaluasi sim + point cache per frame.
- **Besar gap:** subsistem yang time-scrubbable **1 dari 5** (cloth saja).
- **Prioritas: P0.** Arah: `evaluate_at` membaca cache terindeks waktu untuk semua subsistem (pakai ekstrapolasi yang sudah ada) + step otomatis per frame di jalur ekspor.

### 2.2 K-SIM1 Cloth — kernel lengkap, produksi tak-berbobot — `KERNEL TERBUKTI / PRODUKSI SEBAGIAN` `[terukur]`

- Kernel: `ClothWeights` 10 field (`xpbd_softbody.rs:116-128`) dipakai (`:614-721,991`), `time_scale`, `air_viscosity`, sewing, tearing, `collide_mesh_triangles:515` — semua ada.
- Produksi: `attach_cloth_entity` (`scene-core/physics.rs:204-236`) memakai bentuk **tanpa bobot**, pin = fraksi-Z atas saja, config default (`time_scale` tak ter-expose ke pengguna akhir). Grep `ClothWeights` di scene-core = 0.
- **Prioritas: P1.** Arah: attach menerima `ClothWeights` (vertex group) + `time_scale`/`Cvi`.

### 2.3 K-SIM2 Soft Body — `TERBUKTI` `[dibaca]`

Solver nyata (`sim/softbody.rs`: goal snap/friction, springs, stiff-quad, bend), scene `attach/step_softbody_entity`, hasilnya diterapkan `evaluate_at` ke mesh. Sisa kecil: state live bukan cache terindeks waktu (lihat 2.1), aproksimasi aero-edge diakui header.

### 2.4 K-SIM3/K-SIM4 Hair — kernel terbukti, grooming tak ter-wire — `PARTIAL` `[terukur]`

12 fungsi brush groom (`nodes/hair.rs:601-907`) + 21 varian `HairModifierOp` + hair XPBD + scene attach/step + sampling strand live di `evaluate_at` — semua ada. Caller brush/modifier di scene-core/apps/studio = **0**. Volume hair memakai aproksimasi gradien, bukan Poisson (diakui `LAP:32`).

### 2.5 K-SIM8/K-SIM9 Rigid — `SEBAGIAN BESAR` `[terukur]`

9 varian `JoltShape`, sleeping nyata (threshold + skip integrasi + wake-by-contact, tidur 0,5 dtk), **12 constraint** terenumerasi (Fixed/Point/Distance/Hinge/SwingTwist/Spring/Universal/Slider/Piston/Motor/Generic6Dof/Generic6DofSpring) — hitungan klaim akurat. Gap tersisa: narrowphase hull↔box/capsule belum (hull↔sphere dan cylinder/cone↔sphere khusus saja), deforming base/final mesh belum.

### 2.6 K-SIM10 Particles — `KERNEL+API TERBUKTI, auto-step belum` `[dibaca]`

Emitter 3 bentuk, `ParticleSim::step` Newtonian + sub-emitter, scene attach/step/sample dan sampling di `evaluate_at` — semua ada. Tetapi step produksi otomatis tidak ada: partikel hanya bergerak bila caller manual me-step (jalur ekspor hanya step jolt+cloth).

### 2.7 K-SIM12 Force Fields — `TERBUKTI 13/13` `[terukur]`

`ForceFieldKind` tepat 13 varian (`force_fields.rs:17-31`), eval mencakup semua (`:382-489`). Deviasi terdokumentasi: Texture prosedural (bukan gambar), CurveGuide ter-sederhanakan.

### 2.8 K-SIM13 Dynamic Paint & K-SIM14 Ocean — `KERNEL-ONLY` `[terukur]`

Kernel keduanya nyata (4 kind dynpaint + slot/step; 4 spektrum ocean + bake in-memory + displace), **caller scene-core = 0 untuk keduanya**. Laporan sendiri mengakui wiring DynamicPaint ditunda (`LAP:24`) dan Ocean belum punya EXR disk cache/buoyancy/spray (`LAP:22`). **Prioritas: P1** (pola kernel yatim yang sama dengan MOT-07).

### 2.9 K-SIM5 FLIP/APIC, K-SIM6 Secondary, K-SIM7 Gas — `SEBAGIAN` `[dibaca]`

- FLIP/APIC: `flip_ratio` default 0,95, mode Flip/Apic, transfer hibrida, CFL adaptive `ceil(vmax·dt/(h·cfl))` — akurat. Gap: meshing **surface-nets** di atas phi (bukan marching cubes/tetrahedra Mantaflow Improved/Union) dan **tidak ada ekspor `.vdb` dari jalur fluid** (writer VDB generik ada di render-cpu tetapi tidak dipakai fluid).
- Secondary particles: 4 kind Spray/Foam/Bubble/Tracer terbukti di kernel; diagnostik berbasis partikel, bukan sel grid Mantaflow.
- Gas: CFL + dissolve logaritmik + wavelet upres **aproksimasi**; `.vdb` export ditunda (diakui).

### 2.10 K-SIM15 GeoNodes → UnifiedScene — `WIRING SCENE TERBUKTI, authoring belum` `[dibaca]`

Stack per entitas (`geo_node_graphs`), `attach/evaluate_geo_node_stack` diterapkan di `evaluate_at` sebelum skinning — nyata. Caller attach di luar scene-core = 0 (hanya test): tidak ada endpoint/UI pemanggil produksi (UI di luar scope audit ini; endpoint backend-nya yang belum ada).

### 2.11 K-SIM11/16/17/18/19/21/22/23 — campuran jujur — `CAMPURAN` `[dibaca]`

Boids 8 rule ada; zones (Simulation/Repeat/ForEachElement/BakeGeometry/XpbdSolver) ada di graph + dispatch; tetapi laporan sendiri mengakui: IR `UniversalMotionDoc` belum menerima physics ops per-op (GBNF), dispatch UI ke Rust ditunda, upload GPU Texture3D belum, konteks viewport GeoNodes belum lengkap. Label parsial di laporan ini jujur — yang berlebih adalah ringkasan indeksnya.

---

## Kategori 3 — Rigging & Skinning

Konteks penting: commit M3 (`c225e8ef`) dan M4 (`569578d6`) adalah ancestor HEAD, jadi verdict di bawah adalah keadaan hari ini — **bukan** kondisi re-audit §9.2 audit lama (pra-M3). Headline sub-agent: klaim “SELESAI K-RIG1–24” di `LAPORAN-RIGGING:4` hanya berarti *kernel + test per dokumen induk selesai*; deviasi yang diakui laporan itu sendiri (roll belum dilipat, B-Bone belum masuk stack, fallback 1500 vert, iTaSC abaikan pole) meniadakan bacaan “setara Blender”.

### 3.1 RIG-01 — Roll tidak dilipat ke FK utama — `STILL OPEN` `[dibaca]`

- **Code HEAD:** `skeleton.rs:312-318` komentarnya sendiri mengakui roll *“not yet folded into `evaluate_world_poses`”*; `rest_orientation():522-524` ada tetapi FK utama (`:1640-1651`) hanya `(pw.world_rot * local_r)` dan `skin_mat:1661-1668` dibangun dari `lin` tanpa roll. Pemakai produksi `rest_orientation` hanya di B-Bone (`bbone.rs:278`) dan widget.
- **Blender:** `arm_mat` dibangun dari `vec_roll_to_mat3` untuk setiap bone pada FK (`armature.cc:2266-2273`).
- **Besar gap:** twist kulit meleset sebesar sudut roll itu sendiri (0–360°) mengelilingi sumbu tulang untuk setiap rig impor dengan roll ≠ 0.
- **Prioritas: P0.** Arah (L): refactor FK ke frame `arm_mat` per-bone; uji oracle roll→`skin_mat`.

### 3.2 RIG-02 — Dispatch deform produksi kini nyata, tapi sumber datanya yatim — `PARTIAL` `[terukur]`

- **Yang sudah fix:** hardcode DQS `true` sudah mati. Caller produksi `evaluation.rs:1448-1453` → `build_skinned_mesh_data_for_rig_part` (`rig_core_bridge.rs:53-87`): stack dari `rig.part_deform_stacks`, else mode dari `rig.part_deform_modes`, else auto-`DqsScaled` bila ada pose ber-sumbu non-unit; dispatch Lbs/Dqs/DqsScaled/Cor (`:104-113`). Caller produksi `evaluate_deform_stack` dan `evaluate_dqs_skinning_scaled` masing-masing 1 (di bridge).
- **Sisa gap:** `part_deform_modes`/`part_deform_stacks` (`rig_scene.rs:31,34`) punya **0 penulis produksi** — hanya ditulis test; `DeformStackKind` hanya 4 varian (tanpa B-Bone/Envelope); `deform_point_bbone` dan `compute_envelope_*` tetap **0 caller** di scene-core.
- **Blender:** modifier Armature memilih mode per-modifier termasuk B-Bone/envelope.
- **Prioritas: P1.** Arah: writer lang/Studio untuk mode+stack (S–M), varian B-Bone/Envelope di stack (M).

### 3.3 RIG-03 — Metadata constraint stack: kini selamat, interleave tetap mustahil — `PARTIAL` `[terukur]`

- **Yang sudah fix:** field otoritatif `constraint_entries: Vec<RigConstraintEntry>` (`rig_scene.rs:38-40`); entri mempertahankan `name/kind/enabled/influence/owner_space/target_space/constinv` (`constraints_stack.rs:228-242`) dan dievaluasi sekuensial.
- **Sisa gap:** jalur legacy `evaluate_with_shape_keys:152` merekonstruksi entri dari `self.constraints` dengan default (`enabled=true, influence=1, World/World, constinv=None`) lalu *menambahkan* authored entries di akhir — interleave asli (IK→Copy→Limit) tidak bisa direpresentasikan; penulis produksi entries = 0 (jalur lang `generate` membuang metadata, hanya push `entry.kind`).
- **Besar gap:** influence otor 0,5 yang dulu menjadi 1,0 kini selamat untuk jalur JSON/programmatic, tetapi satu stack campuran tetap 0% terwakili.
- **Prioritas: P1.** Arah: `constraint_entries` sebagai satu-satunya penyimpanan otoritatif + writer lang.

### 3.4 RIG-04 — Drivers: hasil kini mencapai render, ekspresi tetap 0 — `PARTIAL` `[dibaca]`

- **Yang sudah fix (Batch-A):** banks hasil driver tidak lagi dibuang — `rig_scene.rs:177-188` me-return `banks_out`, `evaluation.rs:1246-1254` meng-insert ke `rig.shape_keys` lalu driver motion di-reapply di atasnya. Dulu efek driver→shapekey hilang 100%; sekarang mencapai render.
- **Sisa gap:** `DriverInstance` (`driver_system.rs:128-138`) tetap tanpa field ekspresi; evaluasi satu snapshot (`:259`) tanpa iterasi konvergen — driver berantai membaca poses basi; dua sistem driver (rigging tanpa ekspresi + motion dengan ekspresi `driver_eval.rs`) jalan **berurutan**, bukan satu sistem.
- **Blender:** `BLI_expr_pylike_eval` atas variabel driver (`fcurve_driver.cc:1149-1156`).
- **Prioritas: P1.** Arah: pakai evaluator ekspresi `core/motion` yang sudah ada untuk driver rigging + loop konvergen.

### 3.5 RIG-05 — Bone Heat/BBW turun kelas di atas 1500 vertex — `STILL OPEN` `[dibaca]`

- **Fakta:** `skinning.rs:319` `if n > 1500` → heuristik jarak/normal; BBW juga fallback di ambang yang sama (`:590-591`). Jalur produksi nyata lewat lang `bind_heat/bind_bbw` — jadi mesh produksi >1500 vertex memang lewat fallback.
- **Blender:** solver sparse Eigen segala ukuran (`meshlaplacian.cc:335`) + sumber multi-segment B-Bone.
- **Besar gap:** praktis 100% mesh karakter produksi kehilangan fidelitas heat equilibrium; lekukan siku/jari salah bobot. Laporan rigging sendiri mengakui fallback ini (`:76-85`) di bawah klaim SELESAI.
- **Prioritas: P0.** Arah: PCG preconditioned tanpa dense `LᵀL`.

### 3.6 RIG-06 — Shape keys: timeline & negatif kini ter-wire, sumber mask belum — `PARTIAL` `[terukur]`

- **Yang sudah fix:** clamp per-key dari `slider_min/slider_max` target; filter `clamped_weight().abs() > 1e-6` (negatif lolos bila `slider_min < 0`); `apply_in_place_masked` dengan mask dari `rig.part_vertex_masks`; `evaluate_timeline` punya caller produksi (`evaluation.rs:1231`); urutan morph→skin benar.
- **Sisa gap:** `part_vertex_masks` tidak punya penulis lang/scene (hanya field + pembacaan) — tanpa data authored manual, faktor mask = 1.0, jadi morph per-vertex-group tetap tidak terjadi end-to-end dari authoring.
- **Prioritas: P1** (writer mask vgroup; sisanya sudah jalan).

### 3.7 RIG-07 — iTaSC abaikan pole; orientasi ke pose pra-solve — `STILL OPEN` `[dibaca]`

- **Fakta:** `solve_ik_chain` (`constraints.rs:916-953`) — cabang FABRIK menerima `pole`, cabang iTaSC **tidak meneruskan pole sama sekali** (config solver tidak punya field pole); task orientasi iTaSC menarget rotasi pra-solve (`orig_tip_rot`, `ik_itasc_skeleton.rs:103,126`); stiffness FABRIK tetap follow-factor Euler pasca-solve.
- **Blender:** `poletar/polesubtarget/poleangle/orientweight` per constraint (`DNA_constraint_types.h:758-766`).
- **Besar gap:** pole diteruskan 0 (argumennya sudah tersedia di `IkChain`, tinggal wiring task); orientasi tip meleset sebesar perubahan pose selama solve.
- **Prioritas: P1** (pole task adalah perubahan kecil dengan dampak langsung).

### 3.8 RIG-08 — PoseLibrary yatim; weight-paint produksi duplikat inline — `STILL OPEN` `[terukur]`

- **Fakta:** `PoseLibrary` berdiri di luar `RigSystem` (tidak ada field pose di `RigSystem`); `apply_pose_asset` men-clamp blend ke `0.0..1.0`; grep pemanggil di scene-core = 0. Weight-paint produksi di `lookdev.rs:118-204` adalah implementasi inline aditif-saja, terpisah dari kernel `weight_paint_stroke` (Mix/Add/Sub/Blur/Smear, backface, mask) yang punya 0 caller scene-core.
- **Blender:** pose library = asset Action, blend −1..1 (negatif = subtract pose) (`pose_lib_2.cc:679-688`).
- **Besar gap:** setengah rentang blend hilang; mode brush selain Mix tak terjangkau jalur Studio (UI di luar scope — yang engine di sini adalah kernel `weight_paint_stroke` yang tidak dipanggil jalur produksi mana pun).
- **Prioritas: P2** (quick win: blend −1..1 + field `RigSystem`, delegasikan lookdev ke kernel).

---

## Kategori 4 — Animation & Motion

### 4.1 MOT-01 — NLA HoldForward — `FIXED` (terverifikasi penuh) `[dibaca]`

Pra-strip: `HoldForward => None` (`overlay.rs:640`), `Hold` hanya bila `hold_before` pada strip Clip pertama. Pasca-strip: `Hold|HoldForward => played = total` (`:672`) lalu tepi `pos = cycle` — tidak ada lagi loop tak berujung. Sesuai `anim_sys.cc:845-872`. Gap tersisa ~0 untuk semantik clamp kedua ujung.

### 4.2 MOT-02 — Konsumsi simulasi di `evaluate_at` — `PARTIAL` `[terukur]`

- **Yang sudah fix:** sampling kini lengkap — softbody deform, cloth cache, rigid `snapshot_at_time`, dan field frame soft/particle/hair/volume semuanya terisi (`evaluation.rs:1414-1761`); volume diteruskan ke render.
- **Sisa gap (inti temuan):** `evaluate_at` sendiri **0 panggilan `step_*`**; satu-satunya stepping otomatis di jalur produksi adalah jolt+cloth di `video_export.rs:732-740`. `step_particle/softbody/hair/volume` caller produksinya = 0 (volume hanya test). Particle/hair masuk `EvaluatedSceneFrame` tetapi **0 konsumen render** di scene-core.
- **Artinya:** tanpa step manual oleh pemanggil, partikel/softbody/hair/volume tidak beranimasi otomatis sama sekali. Ini sisi produksi dari K-SIM20 (Kategori 2.1).
- **Prioritas: P0** (bersama K-SIM20).

### 4.3 MOT-03 — Rigid body: substep fixed di jalur utama, clamp character tersisa — `PARTIAL` `[dibaca]`

- **Yang sudah fix:** `step.rs:15-26` `update()` kini loop substep `n = max(substeps=10, ceil(dt·60))` (cap 240) dan `sim_time += dt` penuh; snapshot memungkinkan scrub deterministik.
- **Sisa gap:** `character.rs:57` masih `dt.clamp(1e-4, 0.05)` dan dipanggil sekali per `step_jolt_physics`, bukan per-substep — character pada 12 fps tetap berjalan 60% kecepatan (40% waktu hilang).
- **Prioritas: P2 (quick win S).**

### 4.4 MOT-04 — Kosakata FModifier tidak kompatibel — `PARTIAL` `[dibaca]`

- **Fakta:** `FnGeneratorKind` = `Sine/Cosine/Square/Triangle/Sawtooth` (`interpolation.rs:899-905`). Cosine memang sudah ada (koreksi atas audit awal); sisanya: TAN/SQRT/LN/SINC tidak terwakili, Square/Triangle/Sawtooth tidak punya padanan Blender; Cycles hanya satu mode untuk kedua sisi (tanpa Mirror per-sisi); Stepped tanpa flag `NO_BEFORE/NO_AFTER`.
- **Blender:** SIN/COS/TAN/SQRT/LN/SINC (`DNA_anim_enums.h:77-84`), Cycles per-sisi + Mirror, Generator terfaktorisasi.
- **Besar gap:** overlap kosakata 2/6 (33%); kurva hasil impor Blender tak dapat direproduksi untuk 4 fungsi sisanya.
- **Prioritas: P1** (quick win S–M untuk TAN/SQRT/LN/SINC; Cycles per-sisi M).

### 4.5 MOT-05 — Handle tunggal per keyframe — `STILL OPEN` `[dibaca]`

- **Fakta:** satu `handle_type` per keyframe (5 tipe: Free/Aligned/Vector/Auto/AutoClamped), posisi handle kiri/kanan disimpan terpisah tetapi tipenya tidak. Aligned diselesaikan dari arah chord per-segmen (komentar kode mengakuinya), bukan kolinearitas sejati per-keyframe; `HD_ALIGN_DOUBLESIDE` tidak ada.
- **Blender:** `h1/h2` independen, 6 tipe → hingga 36 kombinasi sisi.
- **Besar gap:** kombinasi terwakili ~5/36 (14%); kombinasi asimetris (mis. kiri Free, kanan Auto) 0% — dan berubah bentuk saat round-trip. Laporan animation sendiri mengakui ini (`:36-37`) di bawah tabel “Sudah selesai”.
- **Prioritas: P1** (pisah left/right type dengan serde-default).

### 4.6 MOT-06 — Layered Action belum setara — `STILL OPEN` `[dibaca]`

- **Fakta:** `ActionClip` (`action.rs:71-84`) = satu `frame_range` + `slots: BTreeMap<String, bag>`; slot kosong diam-diam menjadi `"default"`; `AnimData.slot_id` berupa `String`; bobot sampling hardcode 1.0. Blend runtime `MotionLayer`/NLA ada di overlay, tetapi itu bukan model Action-layer.
- **Blender 5.x:** Action → Layer (influence + mixmode) → Strip → Channelbag per `slot_handle` bertipe dengan `identifier` + `idtype` (`DNA_action_types.h:1217-1302`). Satu strip multi-ID (Object+Material+Camera sekaligus) adalah fitur inti 5.x yang tidak terwakili (0%).
- **Prioritas: P1** (slot bertipe + Layer; atau dokumentasikan penggantian NLA secara eksplisit).

### 4.7 MOT-07 — Mocap/camera-solve/retarget: kernel yatim — `STILL OPEN` `[terukur]`

- **Fakta:** definisi lengkap (`parse_bvh`, `solve_camera_pnp`, `bundle_adjust`, `track_sequence`, `retarget_clip_from`), tetapi grep pemanggil di scene-core/studio-host/llm-runtime/apps = **0 untuk semuanya**. Kernel hanya hidup di test internal motion/rigging.
- **Catatan sisi Blender:** Blender core sendiri tidak punya retarget (grep audit = 0 hit `[terukur]` di sparse); importer BVH dan space_clip di luar sparse sehingga tidak terverifikasi — klaim header `mocap_import.rs` tentang jalur importer Blender tidak terbukti dari sparse.
- **Prioritas: P1** — dinilai nilai/gap terbaik per usaha: murni wiring satu endpoint/tool per jalur.

### 4.8 MOT-08 — Fluid: surface-nets, tanpa cache `.vdb` dari jalur fluid — `PARTIAL` `[dibaca]`

Header `fluid_liquid.rs:14-22` mengakuinya sendiri (*“naive surface nets instead of marching cubes/tetrahedra … OpenVDB `.vdb` cache export deferred”*). Writer VDB generik **ada** di render-cpu (`vdb_volume.rs`) tetapi grep pemakai dari fluid/scene-core = 0. Topologi meshing berbeda pada resolusi sama; tanpa cache persisten, render ulang sequence cairan = re-simulasi penuh.
- **Prioritas: P2.**

### 4.9 Klaim “telah mendarat” di laporan Animation

`LAPORAN-ANIMATION:47` menyatakan MOT-01/02/03 telah mendarat — di HEAD hanya MOT-01 yang penuh; MOT-02 berhenti di sampling tanpa auto-stepping, MOT-03 menyisakan clamp character. Ini pola yang sama dengan label SELESAI di domain lain (Kategori 0.4).

---

## Kategori 5 — Shading, Texturing & UV

### 5.1 MAT-01 — Principled: 21 dari 34 socket, dan sebagian tetap dibuang senyap — `PARTIAL` `[dibaca]`

- **Sudah maju (klaim M7 terverifikasi):** `NodeOp::Principled` di `ir.rs:1243-1285` kini **21 field** — base_color, metallic, roughness, ior, alpha, normal, tangent, subsurface_weight/radius/scale, specular_ior_level, anisotropic, transmission_weight, coat_weight/roughness/ior, sheen_weight/roughness/tint, emission, emission_strength. Evaluator meneruskan 10 di antaranya (metallic, roughness, ior, alpha, normal, subsurface_weight, transmission_weight, coat_weight, coat_roughness, sheen_weight) ke `PrincipledSocketBindings` → `EvalResult`.
- **Masih gap:** **8 field dibuang dengan `_`** oleh evaluator (`evaluator.rs:2717-2760`): tangent, subsurface_radius, subsurface_scale, specular_ior_level, anisotropic, coat_ior, sheen_roughness, sheen_tint. Di jalur WGSL lebih jauh lagi: lowering hanya base+emission (`wgsl.rs:682`), output resolve hanya metallic/roughness/alpha/normal (`wgsl.rs:1055`) — ior dan semua bobot lobe tidak pernah sampai ke graf GPU.
- **Blender:** 34 socket (`node_shader_bsdf_principled.cc:node_declare`) — SSS×5, Coat×5, Transmission×3, Sheen×3, ThinFilm×2, Thin Wall, Diffuse Roughness, Coat Normal/Tint/Color, Specular Tint, Anisotropic Rotation, Transmission Color/Roughness/Dispersion.
- **Besar gap:** hilang 13/34 socket (≈38%); dari 21 field yang ada, 8 dibuang evaluator dan 15 tidak mencapai WGSL.
- **Jalur glTF terpisah:** `OpenPbrParams` 192B di render-cpu lengkap (coat/fuzz/transmission/dispersion/SSS/thin-film), tetapi jembatan dari graf material hanya membawa **6 bobot ringkasan** (`SurfaceLobeSummary`) — radius SSS, aniso, coat IOR, sheen rough/tint, thin-film, dispersion tidak menyeberang dari graf.
- **Prioritas: P1.** Arah: propagasikan semua socket terhubung ke `EvalResult`/`GraphOut` + `[CHECK]` untuk field yang memang belum didukung (jangan buang senyap).

### 5.2 MAT-02 — WGSL graf material: kini ter-wire, tapi op inti ditolak senyap — `PARTIAL` `[terukur]`

- **Yang sudah fix (klaim M7 terverifikasi):** caller produksi nyata ada — `evaluation.rs:273` `bake_materials` → `material_painter.rs:190-205` → `compile_graph_wgsl`, dan `export.rs:1229-1231` memanggil `register_material_wgsl`. Bantahan lama “0 pemanggil produksi” sudah tidak berlaku.
- **Sisa gap:** daftar penolakan di header `wgsl.rs:14-17` masih panjang (Noise/Cells/Warp/patterns/Sdf/WearMask/ImageTexture/Raycast/LightInfo/IesLight/WhiteNoise/Magic/Noise4d/VectorCurves/tangent/geometry-context), ditambah `vector_rotate`/`bump` (`wgsl.rs:1016,1019`) dan default `other → Err`. Yang lebih buruk: `compile_part` memakai `.ok()` sehingga graf berisi op tersebut **terbuang senyap** (`evaluation.rs:282-284` remove tanpa penanda). `evaluate_material_wgsl_rgba` sendiri hanya dipanggil test.
- **Artinya:** graf prosedural campuran (yang normal di Blender) kehilangan node tanpa error di jalur produksi.
- **Prioritas: P0 untuk penanda `[CHECK]`** (murah: jangan `.ok()` senyap), P1 untuk cakupan op WGSL.

### 5.3 MAT-03 — Brick/Checker/Wave/Gabor/Environment — `PARTIAL` `[terukur]`

- **Yang sudah fix:** NodeOp khusus kini ada dan dikonsumsi penuh evaluator CPU — `BrickTexture` (color1/2, mortar, scale, mortar_size/smooth, bias, brick_width, row_height, offset/squash ±freq, seed), `CheckerTexture`, `WaveTexture` (type/direction/profile/scale/distortion/detail/phase), `GaborTexture` (type/scale/frequency/anisotropy/orientation). Legacy `NoiseKind::{Wave,Gabor,Brick}` masih hardcoded (`wave_3d(…,2.5,…)`, `gabor_2d(…,0.45,1.2,…)`, `brick_2d(…,0.08,…)`) hanya untuk node Noise lama.
- **Sisa gap:** WGSL hanya Checker + Brick **parsial** (6 field Brick dibuang: mortar_smooth, bias, offset/squash freq, seed); Wave/Gabor ditolak WGSL; **`EnvironmentTexture` sama sekali tidak ada** (grep = 0; yang ada `SkyTexture`, node berbeda).
- **Prioritas: P1** (WGSL Wave/Gabor), P2 (Environment).

### 5.4 MAT-04 — Bake pass-filter Cycles tidak ada — `STILL OPEN` `[terukur]`

Grep `PASS_FILTER/pass_filter/PassFilter` di `core/material` + `render-cpu` = **0**. Baker yang ada hanya peta geometri/transfer (`MeshMapKind` 15 varian: Normal/AO/Curvature/dst.). Blender punya 8 flag `R_BAKE_PASS_FILTER_{EMIT,DIFFUSE,GLOSSY,TRANSM,SUBSURFACE,DIRECT,INDIRECT,COLOR}` (`DNA_scene_types.h:580-592`) — Combined/Diffuse/Glossy/Transmission/SSS tidak dapat dihasilkan karena itu butuh evaluasi shader path-traced.
- **Prioritas: P1.** Arah: di owner `render-cpu` (SVM) dengan `material` sebagai pemanggil.

### 5.5 MAT-05 / REN-08 — Color management: gamma fix, tonemap tetap divergen — `PARTIAL` `[terukur]`

- **Yang sudah fix (klaim M6 terverifikasi):** `pow(…,2.2)` di shader toon/wavefront = **0**; piecewise IEC 61966-2-1 kini di `toon.wgsl:149-160`, `toon_gbuffer.wgsl:164-175`, `shadow_25d.wgsl:64`, `wavefront.rs:254`.
- **Sisa gap:** empat jalur tonemap masih hidup berdampingan — (1) CPU AgX EaryChow + OCIO, (2) `anime_filmic_tonemap` kustom di toon WGSL, (3) AgX medoid **opt-in default `false`** (`render_settings.rs:274`), (4) AgX wavefront tanpa syarat. Sisa gamma-2.2 produksi masih di config default `ocio.rs:111,134` dan sequencer. Blender: satu jalur OCIO, default `"AgX"` (`scene.cc:260`).
- **Besar gap:** 4 jalur vs 1; preview GPU ≠ render final CPU tetap mungkin.
- **Prioritas: P1** (satu otoritas kurva AgX + test paritas CPU↔GPU; kerjakan sekali untuk MAT-05 dan REN-08).

### 5.6 MAT-06 — ImageTexture: alpha/UDIM field ada, loader file belum — `PARTIAL` `[dibaca]`

- **Yang sudah fix:** `ImageTextureData` kini punya `alpha: Vec<f32>`, `source_path`, `colorspace`, `udim_tiles`, projection/extension/interpolation — dan dikonsumsi evaluator (pilih tile UDIM, decode colorspace, alpha).
- **Sisa gap:** `source_path` hanya metadata tersimpan — tidak ada loader berkas/sequence (`$F`)/mipmap di jalur node; node hanya bisa bekerja dari buffer tertanam.
- **Prioritas: P2** (alpha+path sudah jalan; loading eksternal menyusul).

### 5.7 MAT-07 — Node konteks = aproksimasi mentah tanpa penanda — `STILL OPEN` `[dibaca]`

`evaluator.rs:1489-1494`: Generated ≡ Object = `position_obj` mentah (komentar kode mengakui tanpa normalisasi bbox), Window ≡ UV, Camera = `position_world`. LightPath (`:1442-1450`): IsCameraRay=1, semua lainnya & RayDepth = 0. Wireframe (`:1538-1541`): konstanta 0, size diabaikan. Semantik Blender: Generated 0..1 bbox, LightPath per-jenis ray, Wireframe barycentric. Pola meleset sebesar skala bbox (objek 10 m → pola 10× terlalu besar) **tanpa error runtime**.
- **Prioritas: P2.** Arah: bawa bbox+barycentric ke `SurfaceSample`; tandai output aproksimasi di metadata.

### 5.8 MAT-08 — Katalog node: yang frekuensi-tinggi sudah masuk, sisa ±12 absen — `PARTIAL` `[terukur]`

- **Yang sudah fix:** slot `OutputSlots.normal` ada dan terpakai; node baru Mapping, UvMap, ColorAttribute (→ tangent normal bake), TangentRadial, HairInfo, Attribute.
- **Masih absen (grep `ir.rs` = 0):** ParticleInfo, PointInfo, Tangent penuh, Squeeze, RadialTiling, LightAccumulation, LightEvaluation, ShadowRaycast, UVAlongStroke, OutputLight, Linestyle, Script, EeveeSpecular, SubsurfaceScattering mandiri. HairInfo tetap mengembalikan 0 tanpa strand.
- **Prioritas: P2** per frekuensi pakai (Mapping/UVMap yang paling sering sudah masuk).

### 5.9 UV — dua unwrapper, fitur library maju, produksi tertinggal — `PARTIAL` `[dibaca]`

- **Jalur geometry kini kaya:** LSCM (sparse-CG + ARAP + MaxRects), **ABF++ kini ada** (KKT Newton, `abf.rs`), minimize-stretch ala Blender `p_chart_stretch_minimize` (**bukan** SLIM — grep `SLIM` repo = 0), dan ketujuh proyeksi Blender (Cube/Cylinder/Sphere/Smart/ProjectFromView/FollowActiveQuads/LightmapPack) plus manual seams/pins.
- **Jalur conditioning:** ARAP + OBB hollow-chart + MaxRects, controller memilih 2 terbaik dari 12 config, PackRule termasuk ExactShape raster 256².
- **Produksi:** `evaluation.rs:124-145` mencoba conditioning dulu, fallback LSCM geometry. ABF++/proyeksi/minimize punya **0 caller** di scene-core/studio-host. Artinya dokumen spec yang bilang “belum ada ABF++/7 proyeksi” sudah **usang di level library** tetapi benar di level produksi — dan duplikasi dua unwrapper (GEO-04) belum dikonsolidasikan, diakui laporan shading sendiri.

---

## Kategori 6 — Rendering (Cycles + EEVEE)

### 6.1 REN-01 — MNEE caustics tidak ada — `STILL OPEN` `[terukur]`

Grep MNEE/manifold di `core/render-cpu` = **0**. Satu-satunya caustics adalah forward photon map (6.144 photon/pasangan, query hanya di bounce difus). Blender memakai Manifold Next Event Estimation — solver Newton maks 64 iterasi (`mnee.h`). Caustics kaca/air tetap estimator kepadatan yang bising pada SPP produksi. **Prioritas: P1.**

### 6.2 REN-02 — Path guiding kini ter-sample (inti fixed) — `PARTIAL` `[dibaca]`

Berbeda dengan verdict audit Dec 14, integrator kini benar-benar meng-sample guiding: `trace.rs:1061-1100` — bila front-facing, roughness>0,25, transmission<0,05, bukan hair, peluang `g_w` mengambil sampel dari `dist.sample(u)` dengan koreksi pdf campuran dan koreksi timbal-balik di cabang BSDF; field dilatih pre-pass (`render.rs:15-31,190-206`, hanya bila `guiding_enabled && spp>=4`). Klaim laporan rendering terverifikasi akurat. Sisa gap: hanya bounce difus-kasar yang ter-guiding (glossy/transmission/hair tidak), grid uniform 8³ terpisah (bukan OpenPGL), dan header `guiding.rs:13-15` masih tertulis “follow-up” yang sudah basi.

### 6.3 REN-03 — Mesh emissive kini sumber NEE; LightTree tetap yatim — `PARTIAL` `[terukur]`

Triangle-light NEE sudah produksi: indeks BVH tris emissive → CDF area×luminance → `sample_emissive_tri`, MIS di trace, caller `build_for_scene` di render. Klaim M6 terverifikasi. Sisa: `LightTree::build` hanya muncul di test — sampling adaptif banyak-lampu tetap 0 caller produksi. **Prioritas: P2.**

### 6.4 REN-04 — Denoise tiruan OIDN, aux specular tidak dihasilkan — `STILL OPEN` `[dibaca]`

Header `oidn_denoise.rs:1-9` menyatakan sendiri *“Matches Intel OpenImageDenoise's structural recipe in pure dependency-free Rust”* — bukan OIDN. Aux yang benar-benar dihasilkan integrator hanya albedo+normal untuk denoise; `specular_albedo` hanya nama di registry pass, tidak ada buffernya. Blender: OIDN asli (+OptiX) dengan 7 denoising passes. **Prioritas: P1.**

### 6.5 REN-05 — EEVEE raytrace tanpa Hi-Z & temporal denoise — `STILL OPEN` `[terukur]`

Grep Hi-Z di `core/render-gpu` = 0. GPU SSR linear 16 langkah (`medoid_resolve.wgsl:328`); CPU maks 14 langkah lurus. Refleksi off-screen = 0 secara konstruksi; tidak ada piramida Hi-Z maupun history reprojection.
- **Prioritas: P1.**

### 6.6 REN-06 — Batas keras GPU tidak berubah — `STILL OPEN` `[terukur]`

`extra_lights: array<_, 8>`, `MAX_EXTRA_SHADOW_LIGHTS=5`, `CSM_CASCADE_COUNT=3`, `SHADOW_ARRAY_SIZE=1024`, point shadow satu viewport 110° (bukan cube 6 wajah). Lampu ekstra ke-9 dan seterusnya terpotong 100%; cahaya omni kehilangan 5/6 arah bayangan. Pool 128 hanya milik GP dan tidak menaikkan batas GBuffer umum. Blender: virtual shadow paging per-tile + clustered lights.
- **Prioritas: P1** (cube shadow point dulu).

### 6.7 REN-07 — Registry 56 pass, populasi nyata jauh di bawahnya — `PARTIAL` `[terukur]`

`PassType` committed tepat **56** (klaim lama “61/66” di dokumen keliru). EXR kini 24 channel komponen (klaim M7 benar sebagai hitungan channel: RGBA+albedo+normal.XYZ+Position+UV+Mist+MaterialID+Roughness+Variance+CryptoObject×4+Z), tetapi tetap single-part uncompressed, dan 24 komponen ≠ 24 pass terisi. GPU readback hanya 3 tekstur (normal/albedo/object-id; normalized-Z diturunkan dari normal.w). Direct/indirect splits, motion, cryptomatte penuh, lightgroup belum terisi.
- **Prioritas: P1.**

### 6.8 REN-08 — Divergensi color management (akar yang sama dengan MAT-05)

Lihat 5.5: gamma-2.2 shader sudah fixed, tetapi 4 jalur tonemap masih hidup dan AgX GPU default-nya opt-in `false` di jalur toon/medoid. Satu jalur OCIO Blender (`scene.cc:260`, default `"AgX"`) belum punya padanan otoritas tunggal di Aetheria.
- **Prioritas: P1** (kerjakan sekali untuk MAT-05 + REN-08).

---

## Kategori 7 — Compositing & Video Editing

### 7.1 Sensus node: hitungan cocok, eksekusi GPU hanya 5% — `PARTIAL` `[terukur]`

`DagNodeKind` tepat **111 varian** (terhitung dari blok enum, `dag.rs:327`) — lebih banyak dari 89 node composite Blender karena termasuk varian struktural Aetheria (GroupInstance, RepeatZone, Bundle, AovImageInput, ValueInput). Tetapi backend GPU (`compositor_pass.rs:158-173`) hanya mengeksekusi **6 op** (Blur, DilateErode, ColorBalance, BrightContrast, Mix, MaskMultiply); orkestrasi DAG selalu CPU (grep `CPU only` = 67 penolakan eksplisit), jalur kabel produksi memakai `evaluate() = Cpu` (`dag.rs:2105`), dan pemanggil GPU di luar `dag.rs` = 0. Viewport compositor real-time 60 FPS yang ditargetkan spec belum ada di jalur kabel mana pun.
- **Prioritas: P1.**

### 7.2 Node absen & deviasi exactness — `STILL OPEN` (terdokumentasi jujur) `[terukur]`

- `StringToImage` dan node `MovieClip`: grep di `compositor/` = **0** (yang ada hanya `StripKind::MovieClip` di VSE — bukan node kompositor).
- Denoise: bilateral v1, OIDN asli ditunda; AntiAliasing: SMAA stand-in tanpa area table/subpixel search — algoritma exact = 0%.
- Cryptomatte: hash MurmurHash3 x64→float yang di-repack, dapat berbeda pada kasus tepi eksponen EXR engine lain (deviasi dicatat di kode).
- Rendering strip teks: **0%** (`StripKind::Text => continue`, `strips.rs:1111`); ekspor SRT ada (`export_srt`).

### 7.3 Retiming & WSOLA — engine ada, jalur produksi putus — `PARTIAL` `[terukur]`

`RetimingKey`, `effective_speed_at`, `set_segment_speed`, `freeze_frame`, `set_pitch_correction`, dan `pitch_correct_time_stretch` (WSOLA) semuanya ada dan berantai sampai `audio_mix.rs:158`. Tetapi `mixdown_stereo` — satu-satunya konsumen rantai itu — **hanya dipanggil test-nya sendiri**. Pitch correction tidak pernah mencapai MP4 final: 0%.
- **Prioritas: P1** (bersama konsolidasi audio 9.1).

### 7.4 Proxy, cache, scopes — struktur ada, produksi nol — `PARTIAL` `[terukur]`

- Proxy: enum skala + `TimecodeMode` + konversi ada; **tidak ada berkas proxy di disk** (doc kode mengakuinya).
- Cache: `PreviewCache` CPU-memory dengan kapasitas `[16,32,64,128,256]` + `spawn_prefetch` ada; residensi GPU = 0 dan caller produksi `evaluate_frame_cached`/`spawn_prefetch` di luar filenya = **0**.
- Scopes: fungsi murni waveform/parade/vectorscope/safe-areas ada; histogram hanya bin internal; skin-tone/alpha-only/checkerboard tidak ada. (Jembatan UI-nya di luar scope audit ini; yang engine di sini adalah ketiadaan caller produksi di jalur Rust.)

### 7.5 VSE → master yang tersambung

Hitungan tipe terpenuhi: `StripKind` 27 varian (26 Blender + legacy `Transition`), `StripBlend` 26 persis, `StripModifier` 12 varian (+`None` implisit = vec kosong). Gap produksinya ada di hilir: `StripStack::evaluate_frame` tidak dipanggil jalur ekspor mana pun, dan `assemble_master_video` mem-bypass VSE (hanya DAG per-frame + mux) menurut sub-agent CMP/WF — VSE yang diedit tidak otomatis menjadi master final.
- **Prioritas: P1.**

---

## Kategori 8 — Workflow & Scene Assembly (9-Stage)

Pola domain ini (sub-agent CMP/WF): **library lengkap, pemanggil produksi nol**, berulang di hampir semua kernel.

### 8.1 K-WF10 Lip-sync — modul yatim total (`STILL OPEN`, INT-02) `[terukur]`

`lipsync_bake` hanya muncul sebagai deklarasi `pub mod` + berkasnya sendiri. `viseme_track_from_words_json`, `BakeLock`, `blink_times` = 0 pemanggil produksi; jalur yang hidup adalah `lipsync_rms_track` di `video_export.rs`. Klaim K-WF10 “selesai” di laporan workflow tidak terbukti di jalur produksi.
- **Prioritas: P1** (hubungkan atau tandai deprecated — lihat juga 9.5).

### 8.2 K-WF13 Stamp — hitungan cocok, burn-in piksel 0% — `PARTIAL` `[terukur]`

`StampFlag` tepat **17 varian** sesuai `R_STAMP_*` Blender. Tetapi `build_stamp_lines` hanya menyusun teks metadata; “burn-in pixel” belum digambar (hanya chunk `tEXt` PNG via `embed_png_text`), dan caller produksi `stamp_png_file` di luar `stamp.rs` = 0.

### 8.3 K-WF15 Headless CLI — parser ada, eksekusi tidak — `PARTIAL` `[terukur]`

`cli_render.rs` mem-parse subset flag Blender (`-b/-S/-s/-e/-j/-f/-a/-o/-E/-F/-x/-t` + `--no-overwrite/--placeholders/--disable-liboverride-auto-resync`, `--flag=value`, unknown → `[CHECK]`). Tetapi binary-nya (`studio-host/main.rs`) hanya mengumpulkan argumen → `parse_render_cli` → **cetak plan JSONL**; tidak ada flag non-render Blender (`--disable-depsgraph-on-file-load` yang disebut sensus spec pun tidak ada), dan `-x` hanya bisa set-true. Eksekusi frame di biner = 0.

### 8.4 K-WF12 Sequence job crash-safe — engine lengkap, tak ter-wire — `PARTIAL` `[terukur]`

Manifest atomik (`.tmp`→rename), no-overwrite + header check, placeholder touch per frame, resume — semua ada di `sequence_job.rs`. Caller produksi di luar berkas+test = **0**: resume crash-safe tidak terjadi di jalur biner mana pun.
- **Prioritas: P1** (bersama 8.3: sambungkan plan CLI ke sequence job).

### 8.5 K-WF16 Interchange OTIO — subset sempit terkonfirmasi — `PARTIAL` `[terukur]`

`interchange.rs` hanya mengenal `Clip.2`, `Track.1` (semua `kind:"Video"`), `Timeline.1`; impor melewati node non-Clip dan menjadikan semua clip `StripKind::Image`. Schema Transition/Marker/Gap/Effect = **0** — tukar-edit antar-editor (tujuan OTIO) tidak tercapai untuk elemen-elemen itu.
- **Prioritas: P2.**

### 8.6 K-WF6 Depsgraph DAG + CoW — struktur ada, evaluasi produksi tidak memakainya — `PARTIAL` `[terukur]`

`DepsGraph` (Kahn `evaluation_order`, `parallel_batches` hitungan saja, 10 `DepsComponent`) dan `CowSnapshot` ada di `depsgraph.rs`. Tetapi `UnifiedScene` tetap memakai `SceneDepsgraph` counter lama, dan caller `DepsGraph::build`/`CowSnapshot`/`parallel_batches` di luar filenya = **0**. CoW/driver/writeback di jalur evaluasi = 0%.
- **Prioritas: P1.**

### 8.7 K-WF3/K-WF4 Link & Library Overrides — resync yatim — `PARTIAL` `[terukur]`

`resync_override` dan flag `auto_resync` ada; caller produksi di luar `lib_override.rs` = **0** (hanya badge baca di outliner dan parsing flag CLI yang tidak pernah meng-gate pemanggilan). Auto-resync saat sumber berubah = 0%.

### 8.8 K-WF18 Outliner (sisi engine) — `PARTIAL` `[terukur]`

Model 7 mode cocok hitungan di Rust maupun TS (override digabung 1 mode, Blender memisahkannya Hierarchies/Properties). Di sisi engine: `build_outliner` caller di luar `outliner.rs` = **0** — model tidak pernah dibangun dari scene hidup oleh jalur produksi mana pun. (Presentasi panelnya di luar scope.)

---

## Kategori 9 — Audio (lintas Compositing/Workflow)

### 9.1 AUD-01 — Ducking + loudnorm di mux MP4 kini hidup — `FIXED (single-pass)` `[dibaca]`

Berbeda dengan audit awal: `video_export.rs` kini punya field `duck`/`loudnorm` (`:35-40`), filter `sidechaincompress=threshold=0.03:ratio=4:attack=40:release=280` (`:125`, aktif bila VO+BGM terklasifikasi), `loudnorm=I=-16:TP=-1.0:LRA=11` (`:149`) dan `-ar 48000`. `amix` tersisa hanya sebagai pre-sum, bukan final tunggal. Duplikasi filtergraph (INT-03) juga hilang: `assembly.rs:199` memanggil helper yang sama `configure_ffmpeg_audio_args`.
- **Sisa gap:** loudnorm adalah **single-pass dinamis**, bukan dua-pass terukur (`measured_I/TP/LRA` = 0). Klaim laporan compositing “mux −16 LUFS BS.1770-4 terukur” untuk jalur ffmpeg berlebih. Klasifikasi role VO/BGM heuristik dari nama berkas bila `kind` kosong.

### 9.2 AUD-02 — Meter LUFS Rust ada tapi yatim; target dokumen ganda — `PARTIAL` `[terukur]`

- `audio_mix.rs` kini punya meter BS.1770-4 sungguhan: K-weighting dua tahap + gated 400 ms (`:391-511`), `measure_true_peak_4x` oversampled, `TARGET_LOUDNESS_LUFS = -16.0` (`:388`). Tetapi caller di luar `audio_mix.rs` = **0** (hanya test internal) — meter Rust tidak pernah mencapai produksi; yang mengukur di MP4 adalah loudnorm ffmpeg itu sendiri.
- **Mismatch dokumen:** kode = **−16** (`video_export.rs:149`, `audio_mix.rs:388`, `docs/RUNTIME-AUTHORITY.md:31` selaras), tetapi `docs/ARCHITECTURE.md:33` dan `docs/STUDIO.md:17` masih menulis **−14 LUFS**. Ambiguitas target legacy = 2 LU di dua dokumen kanonis.
- **Prioritas: P0** (pilih satu target, perbaiki dua dokumen itu; putuskan loudnorm satu-pass vs dua-pass terukur lalu sesuaikan klaim).

### 9.3 AUD-03 — Tiga mesin mixdown belum dikonsolidasikan — `STILL OPEN` `[terukur]`

`mixdown_stereo` dkk. (Rust sequencer: pitch-keys, 3D gain, loudness) hanya dipanggil test-nya sendiri; WSOLA di dalamnya tidak mencapai MP4 (7.3). Python `storyboard_mixer.py` punya aturan ducking sendiri (musik −9 dB) yang juga **0 caller produksi** — ducking yang hidup kini hanya sidechain ffmpeg. Dua mesin ducking, satu mati; tiga jalur mixdown, yang Rust mati.
- **Prioritas: P0** (satu owner mixdown; hapus/tandai yatim).

### 9.4 AUD-04 — Dependensi audio tak terpin — `STILL OPEN` `[audit]`

`requirements-ci.txt` hanya mem-pin numpy+opencv; impor audio (soundfile/kokoro_onnx/edge_tts/uvicorn/gradio_client) tidak terpin di mana pun; binary dipanggil hardcoded `"python"`; VoxCPM remote dengan timeout 180 s. Tidak berubah sejak audit awal; di luar verifikasi grep sesi ini selain konfirmasi loudnorm di 9.1.

### 9.5 AUD-05 — Lip-sync: inti RMS nyata, fallback fabrikasi — `STILL OPEN` `[audit]`

Inti RMS per-frame dari WAV asli terverifikasi nyata. Jalur fallback `.words.json` mengarang envelope konstan 0,25/0,82/0,05 (mulut membuka 0,82 saat jeda); dua aligner dengan ambang berbeda masih hidup berdampingan; `generate_noise_sweep` memakai `random.random()` global tak ter-seed. Arah perbaikan S (seed-kan, satu aligner kanonis, tandai fallback sebagai estimasi) belum dikerjakan.

### 9.6 Playback realtime — `STILL OPEN` `[terukur]`

Grep `cpal` di semua `Cargo.toml` HEAD = **0**. Yang hidup adalah mixdown offline; tidak ada backend playback realtime.

---

## Kategori 10 — Grease Pencil (audit terdalam)

Metode khusus: probe API langsung ke binary Blender 5.3.1 ter-pin (`blender -b -P` tanpa render, skrip di `%TEMP%\opencode\probe_gp*.py`) `[terukur]`, ditambah pembacaan enum committed via `git show HEAD:`.

### 10.1 Hasil probe Blender 5.3.1 (acuan kebenaran sisi Blender)

- **Modifier GP:** 26 tipe GP termasuk LineArt yang diterima `ObjectModifiers.new`: `GREASE_PENCIL_{SIMPLIFY, SUBDIV, SMOOTH, THICKNESS, OPACITY, OFFSET, NOISE, DASH, ARRAY, MIRROR, MULTIPLY, OUTLINE, BUILD, LENGTH, ENVELOPE, HOOK, LATTICE, SHRINKWRAP, COLOR, TINT, TEXTURE, TIME, ARMATURE, VERTEX_WEIGHT_ANGLE, VERTEX_WEIGHT_PROXIMITY}` + `LINEART`. (`GREASE_PENCIL_SUBDIVIDE` dan `GREASE_PENCIL_WEIGHT_*` **ditolak** — nama benarnya `SUBDIV` dan `VERTEX_WEIGHT_*`.)
- **Shader FX:** tepat 9 — `FX_BLUR, FX_COLORIZE, FX_FLIP, FX_GLOW, FX_PIXEL, FX_RIM, FX_SHADOW, FX_SWIRL, FX_WAVE`.
- **Material GP:** `mat.grease_pencil` punya **45 properti RNA** — antara lain `stroke_style/fill_style` (SOLID/TEXTURE/GRADIENT), `gradient(_type)`, `mix_color/mix_factor/mix_stroke_factor`, `texture_angle/scale/offset/clamp`, `pixel_size`, `placement_mode/count/radius_spacing/density`, `alignment_mode/rotation`, `use_randomization` + 7 faktor `random_*`, `use_overlap_strokes`, `pass_index`, `mode` (LINE/DOTS/BOX), `stroke_image/fill_image`.
- **GeoNodes GP:** **13** `bl_idname` aktual (`CurvesToGreasePencil, GreasePencilToCurves, GreasePencilColor, GreasePencilOpacity, GreasePencilStrokeSoftness, GreasePencilStrokeVisibility, GreasePencilDrawTime, GreasePencilFillID, SetGreasePencilColor, SetGreasePencilSoftness, SetGreasePencilDepth, InputNamedLayerSelection, MergeLayers`). **Tidak ada** di Blender: `SetGreasePencilOpacity/StrokeVisibility/FillId/DrawTime` dan `GreasePencilMaterialInfo`.

### 10.2 Verdict per baris TABEL GP (committed code)

| Baris TABEL | Klaim | Verdict + bukti |
|---|---|---|
| #1 Kernel K-GP1–28 | 95% semantik | **`CLAIM SALAH` (persentase optimistis).** Pemetaan kernel ada, tetapi deviasi minor riil lebih dari 9 yang diakui; angka 95% tidak reproducible dari kode. |
| #2 Modifier 26/26 | 96% | **`PARTIAL`.** Enum committed memang 26 varian, tetapi `LineArt` passthrough di stack dan di-skip di `apply_with_poses` — ditangani side-channel yang meng-append stroke, bukan transformasi stroke sumber; `Armature` hanya jalan via `apply_with_poses`, passthrough di `apply` biasa (jalur tool `evaluate`). Chaining semantik untuk keduanya hilang; shadow lines tidak ada. `Texture` di stack adalah checker prosedural, bukan modifier tekstur Blender. |
| #3 Shader FX 9/9 | 95% | **`PARTIAL` (minor).** Nama 9/9 cocok persis dengan probe Blender; GPU image-space ter-wire produksi, tetapi CPU tetap stroke-space (diakui TABEL sendiri) — semantik CPU ≠ image-space. |
| #4 GeoNodes 14/14 | 90% | **`CLAIM SALAH` hitung & nama.** Kita punya 12 varian dengan **5 nama fiktif** (di atas); getter sebagai FieldExpr tanpa varian Color/FillColor; `GreasePencilToCurves.all_strokes` meratakan titik dan hilang topologi/radius/handle. |
| #5 LayerGroup/durasi/sharing | 97% | **`PARTIAL`.** Struktur ada, tetapi bug API langsung: `strokes_at_interpolated_f64` pada exact-frame mengabaikan `drawing_id` + `duration` — jalur interpolasi memakai `frame.strokes` langsung; jalur eval produksi tertambal hanya bila map `drawings` tak kosong. Cascade tidak seragam. |
| #6 Atribut point/stroke | 98% | **`PARTIAL` (klaim 98% salah).** Field kaya, tetapi `point_fill_id` **stored-only** (grouping fill memakai `stroke.fill_id`, field per-point tidak pernah dikonsumsi); knot NURBS selalu dibangkitkan dari mode — tidak ada knot vector arbitrer user; weights di level stroke, bukan field point. |
| #7 Operator editor 94% | 92% | **`CLAIM SALAH` untuk 4 op; `STILL OPEN`.** `extrude`, `join_fills`, `separate_fills`, `texture_gradient`: grep HEAD = **0** (laporan GP sendiri mengakuinya di `:59`). |
| #8 Sculpt/paint/trace tools | 96% | **`PARTIAL`.** 9 sculpt + weight/vertex paint + erase ada; tetapi Potrace dan `gp_flood_fill_loop_ex` (holes) **tanpa caller produksi** (scene memakai marching-squares lama / outer-loop saja); flag guides `automerge/paint_on_back/create_weights` = 0. |
| #9 Render GPU | 97% | **`PARTIAL` (kecil).** Pool 128 dan SMAA 3-pass dispatch nyata terverifikasi. Sisa: mode placement material COUNT/RADIUS/DENSITY untuk dots/squares tidak ada di style committed. |
| #10 Render CPU | 94% | **`PARTIAL`.** Fungsi rasterizer penuh ada, tetapi metrik CPU-vs-Blender **tidak pernah menjadi gate** — test parity hanya memblokir jalur GPU. Klaim “paritas CPU” tanpa gerbang bukti pixel. |
| #11 Rig2D-in-3D | 94% | **`PARTIAL`.** Bridge FK+IK dua solver nyata; tetapi tidak ada field Rig2D di `EvaluatedSceneFrame`, export GPU memakai `clip_time` statis (animasi membeku, bukan `time_s` scene), jalur JolteonCpu tidak menyentuh Rig2D, cloth XPBD dan DrawOrderEvent tidak terimpor bridge. |
| #12 IO | 97% | **`FIXED` (scope committed)** — SVG (termasuk kamera+Bézier teruji), PDF multipage + `/ExtGState`, GLB fills/materials/cyclic terbukti. Sisa minor: PDF tanpa kompresi stream, lebar stroke SVG dari radius rata-rata. |
| #13 Tool LLM + GBNF | 96% | **`PARTIAL`.** 18 aksi nyata terdaftar dan teruji; tetapi GBNF **0 konsumen runtime** (hanya konstanta + test sinkronisasi) — constrained decoding tidak terjadi; eksekusi atas berkas `.gp.json`, bukan scene hidup; `gp_create` hanya memvalidasi datablock yang sudah terbentuk; `gp_interpolate` read-only tanpa write-back; `gp_set_material` dan `gp_bake_object` tidak ada sebagai action. |

### 10.3 Bukti pixel-parity vs Blender — status sebenarnya

- Katalog committed: **57 skenario**; `gap_reason` hanya pada 2 skenario (`36_gap_material_gradient_texture`, `37_gap_gp_geometry_nodes`, keduanya `check_pixels=false`); `check_geometry=false` pada 11 skenario (blend-mode 08 + seluruh FX 34a–h + 2 gap).
- Golden committed: **57/57 PNG Blender ada** di repo, manifest menulis versi 5.3.1 hash `6dba84d9`. Tidak ada skenario manifest tanpa golden.
- Test `gp_blender_parity.rs` **benar-benar membandingkan ke PNG Blender** (bukan hanya GPU-vs-CPU internal): gate geometri `pos>0,02m, rad>0,01, opacity>0,02, color>0,05`; pixel SSIM<0,85 / fgΔE>8,0; **14 skenario di whitelist** `KNOWN_PARTIAL_BASELINES`; dapat dimatikan total via `GP_PARITY_REPORT_ONLY=1` dan diperketat via `GP_PARITY_STRICT=1`. Metrik CPU dihitung tetapi tidak pernah memblokir.
- Harness lama `gp_parity_harness.rs` adalah oracle internal GPU-vs-CPU — angka “4 passed” di TABEL §4 adalah itu, **bukan** bukti pixel Blender.
- **Status lulus test parity di HEAD tidak terverifikasi pada audit ini** (sub-agent dilarang cargo; di CI, job GP belum pernah selesai hijau — generation crash headless, lihat perbaikan skip-render di PR yang sedang berjalan). Jadi klaim TABEL §3 (“binary tidak tersedia sehingga pixel belum terverifikasi”) sudah basi secara fakta (binary + golden sudah ada), tetapi kesimpulan “belum terverifikasi end-to-end” masih berlaku sampai ada run hijau yang dipublikasikan.

### 10.4 WIP yang belum ter-commit (dinilai terpisah, bukan verdict committed)

`git diff HEAD --stat` sesi audit: 18 file code+bench, +2617/−413.

- **Menutup gap (statik, compile belum terverifikasi):** material gradient/texture/placement (`stroke_style/fill_style/gradient_type/mix_color/mix_factor/texture_*/placement_*` + `GpTextureImage`, konstanta WGSL, `CpuGpFillStyle`/`CpuGpTexture`); GeoNodes pada datablock GP (`GpModifier::GeometryNodes`, node `ExternalGreasePencil`/`GreasePencilToAttributedCurves`); mode Blender untuk Envelope/Smooth (`spread/blender_mode/smooth_falloff/bspline`); skenario 36 dipecah 36a/b/c dan 37 diganti — katalog WIP 59 skenario, 0 `gap_reason`.
- **Konsistensi internal WIP:** konsisten secara statik (field yang dipakai test WIP didefinisikan di file WIP pasangannya; konstanta WGSL selaras `1<<8` ↔ `256u`).
- **Tidak disentuh WIP:** extrude/join_fills/separate_fills/texture_gradient (grep disk tetap 0), easing produksi tetap `default()`, caller produksi flood/Potrace tetap tidak ada, flag guides tetap 0, chaining LineArt, konsumsi `point_fill_id`, knot NURBS arbitrer, Rig2D eval-frame/CPU.
- **Risiko serah-terima:** golden lama `36_*/37_*` terhapus (D) dan file baru `36a–c/37` masih **untracked (??)** — commit tanpa `git add` file baru itu akan mematahkan manifest.

### 10.5 Dua klaim LAPORAN GP yang sudah kedaluwarsa terhadap HEAD

- “SMAA tidak diporting” (LAPORAN:75) dan “LineArt brute-force tanpa BVH” (LAPORAN:67) — keduanya **sudah teratasi** di HEAD (dispatch SMAA nyata + BVH analitik). Laporan kernel bersifat historis per commit; pembaca yang mengambilnya sebagai status kini akan salah nilai di dua titik ini.

---

## Kategori 11 — Internal / kualitas kode lintas domain

Sumber: `AUDIT-PARITAS-BLENDER.md` §6/§8.7, diverifikasi ulang sebagian sesi ini. Status INT-02/03 sudah tercakup di Kategori 8/9.

- **INT-01 — File raksasa melanggar norma satu-fitur-satu-berkas: `PARTIAL`.** GP sudah di-split nyata (`grease_pencil/mod.rs` menyusut 6052→5100 baris ke `modifiers.rs`/`io.rs`/`lineart.rs`/`fx.rs`). Tetapi `compositor/dag.rs` justru tumbuh (8507→8536 baris, satu fungsi ±2467 baris), dan `algos.rs`/`skinning.rs`/`strips.rs`/`sculpt.rs`/`ir.rs`/`interpolation.rs` tetap ribuan baris. Norma `AGENTS.md` §3 belum pulih di file terbesar.
- **INT-05 — Tujuh implementasi BVH tumpang-tindih: `REGRESSED` secara hitungan.** Enam sistem lama (geometry queries/print/boolean, conditioning, render-cpu BVH4, rigging lint) ditambah `GpLineArtBvh` baru — di crate geometry yang sama ada dua BVH segitiga f64 tanpa API bersama.
- **INT-06 — Test vakum: 2 dari 1782** (smoke test tanpa assert di `kiro.rs` dan furnace eprintln-only di render-cpu). Bukan masalah sistemik; dua test itu tidak akan pernah gagal kecuali panic. `[audit]`
- **INT-07 — Nondeterminisme: Rust bersih.** `thread_rng`/seed-waktu/`par_iter` = 0 di seluruh `core/**/*.rs` `[audit]`. Risiko tersisa dua: `random.random()` tak ter-seed di `sfx_engine.py:44` (AUD-05) dan partisi chunk paralel di conditioning yang bergantung `available_parallelism` (hasil tidak bit-identik lintas mesin).
- **INT-08 — Dokumentasi ≠ kode:** sudah didetailkan di Kategori 0 (label SELESAI vs deviasi sendiri, klaim −14 LUFS, instruksi wasm `--release` + path mati di header `core/geometry/wasm/src/lib.rs`, tautan GEOMETRY hilang, pin lama). Statusnya hari ini: **masih terbuka** kecuali loudnorm-nya sendiri sudah hidup (9.1) — yang tersisa adalah dokumennya.

---

## Prioritas penutupan gap (urut nilai × usaha, engine/backend saja)

**P0 — sebelum klaim paritas apa pun diulang:**
1. **GP material committed + bukti pixel:** putuskan nasib WIP material (verifikasi compile, tambahkan golden untracked), lalu jalankan `gp_blender_parity` sampai hijau tanpa `REPORT_ONLY` dan publikasikan hasilnya.
2. **K-SIM20/MOT-02:** point cache terindeks waktu untuk semua subsistem + auto-stepping di jalur ekspor; konsumen render untuk particle/hair.
3. **RIG-01 roll→FK** dan **RIG-05 sparse heat/BBW** (dampak produksi terluas di rigging).
4. **Audio satu jalur:** tetapkan target LUFS tunggal (−16 di kode vs −14 di dua dokumen), putuskan loudnorm satu-pass vs dua-pass terukur, konsolidasi tiga mesin mixdown (AUD-03).
5. **MAT-02 penanda senyap:** kegagalan op WGSL tidak boleh hilang senyap — `[CHECK]` di jalur produksi (perubahan kecil, dampak kejujuran besar).

**P1 — gap produksi utama berikutnya:**
6. GEO-01 boolean exact-first; GEO-04 dedup remesh/UV ke conditioning; GEO-07 Build/Skin semantik.
7. MAT-01 sisa 13 socket + propagasi evaluator/WGSL; MAT-04 bake pass-filter (owner render-cpu).
8. REN-01 MNEE; REN-05 Hi-Z; REN-06cube shadow point; REN-07 populasi pass; MAT-05/REN-08 satu otoritas color management.
9. RIG-02 writer mode/stack + varian B-Bone/Envelope; RIG-07 pole iTaSC; RIG-04 ekspresi driver + konvergensi.
10. MOT-07 endpoint mocap (nilai/gap terbaik per usaha); MOT-04 TAN/SQRT/LN/SINC + Cycles per-sisi (quick win).
11. GP: semantik stack LineArt/Armature, easing produksi dari datablock (bukan `default()`), himpunan GeoNodes diselaraskan ke 13 nama Blender, Rig2D masuk `EvaluatedSceneFrame` dengan `time_s`.
12. CMP/WF wiring: VSE→master nyata, sequence-job terhubung ke CLI, DepsGraph/CoW sebagai jalur evaluasi, resync terpicu.

**P2 — model data & exactness:**
13. MOT-05 handle per-sisi, MOT-06 layered action bertipe, GEO-08 patch NURBS + teks outline, GEO-06 Dissolve/Unsubdivide, GEO-05 enam brush sisanya, GEO-09 wire icosphere (quick win 1 baris).
14. Exactness: OIDN/SMAA-exact kompositor, Cryptomatte Psyop, StringToImage/MovieClip, OTIO Transition/Marker, proxy disk + cache GPU, `cpal` bila playback realtime diklaim.
15. Perapihan dokumen (Kategori 0): seragamkan pin dengan peran eksplisit, perbaiki link mati + konversi 147 link absolut, turunkan label SELESAI MAT/REN/SIM atau daftar kernel parsialnya di indeks, tambah baris GP di indeks, putuskan K-REN11, tandai dokumen superseded, tambahkan hash commit per item di BUKTI.

---

## Lampiran A — Metode & batas verifikasi

- Audit ini dibaca dari: 6 sub-agent paralel per klaster (GP; Geometry+Physics; Rigging+Animation; Shading+Rendering; Compositing+Workflow+Audio; integritas dokumen) + pemeriksaan utama sesi ini, semuanya read-only terhadap committed HEAD `6bd6e8d2` (`git grep/show HEAD:`), ditambah probe API Blender 5.3.1 lokal dan satu run lokal `cargo test -p geometry --test fuzz_invariants` di clean worktree (4 test non-soak lolos 15,69s; test soak 10.000 operasi lolos sendirian 829,24s).
- **Tidak dijalankan selama audit:** suite cargo penuh per crate (klaim “passed” di dokumen hanya diverifikasi konsistensi aritmetika atributnya, Kategori 0.5), render GPU/CPU end-to-end, dan differential execution Aetheria-vs-Blender pada input yang sama selain golden committed. Perilaku runtime (loudness akhir MP4, determinisme WSOLA, crash-resume sequence job, status lulus `gp_blender_parity` di HEAD) berstatus **tidak terverifikasi** di dokumen ini.
- Sisi Blender untuk domain non-GP bersumber dari kutipan source v5.3.1 di `AUDIT-PARITAS-BLENDER.md` (sparse checkout: blenkernel, bmesh, geometry, modifiers, nodes, draw, io, compositor, shader_fx, editors tertentu, cycles kernel/scene/util). Path di luar sparse set itu (mis. `source/blender/gpu`, `editors/space_sequencer`, `space_clip`, solver cloth implisit, Mantaflow extern, `ikplugin`) berstatus tidak terverifikasi di dokumen ini.
- UI secara eksplisit di luar scope (keputusan pemilik): penyebutan panel/viewport/TS di dokumen ini hanya sebagai penanda batas scope, bukan temuan gap.

## Lampiran B — Peta ringkas klaim dokumen → verdict

| Domain | Klaim indeks/laporan | Verdict audit ini |
|---|---|---|
| Geometry | 81,2% / 85% / 47,1% / 76,7% (indeks) | **Tidak terverifikasi** — dokumen sumber terhapus; temuan GEO-01…09 mayoritas masih terbuka kecuali GEO-02/03/05a sebagian besar tertutup |
| Rigging | SELESAI K-RIG1–24 | **Overclaim** — 3 PARTIAL (02/03/04/06), 4 STILL OPEN (01/05/07/08) |
| Animation | SELESAI (Engine) K-MOT1–14 | **Overclaim ringan** — MOT-01 fixed penuh; MOT-02/03/04/08 partial; MOT-05/06/07 still open |
| Shading | SELESAI (Engine/Bake) K-MAT1–20 | **Overclaim** — 13 kernel berlabel sebagian di laporannya sendiri; MAT-04/07 still open |
| Physics | K-SIM1–23 selesai | **Overclaim** — kernel luas terbukti, wiring produksi (cache/step/authoring) yang bolong |
| Rendering | SELESAI (Core) K-REN1–24 | **Overclaim** — hampir semua kernel parsial di laporannya; K-REN11 hilang dari laporan |
| Compositing | K-CMP1–20 SELESAI | **Selesai-dengan-deviasi** — breadth cocok hitungan, exactness & GPU & jalur master belum |
| Workflow | K-WF1–20 SELESAI | **Library lengkap, aplikasi yatim** — ≥6 subsistem 0 pemanggil produksi |
| Grease Pencil | 99% ada / 95,2% semantik (TABEL) | **Tidak reproducible** — FX 9/9 dan hitungan modifier 26 cocok probe; GeoNodes dan material adalah gap terbesar; bukti pixel belum hijau end-to-end |

*Dokumen ini dibuat dari audit read-only 15 Desember 2026. Ia tidak mengubah klaim di dokumen sumber mana pun — ia mencatat di mana klaim itu cocok, sebagian cocok, atau bertabrakan dengan code committed dan dengan Blender 5.3.1.*

