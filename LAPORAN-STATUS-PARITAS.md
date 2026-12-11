# Laporan Status Paritas Blender — Ringkasan & Aturan Kerja

Tanggal: 2026-12-11 · Pin Blender: `065ab41fcccc5451775000235a745af0d48f4cb2`
Dokumen induk (per section, di root repo): `DOKUMENTASI-GEOMETRI-RUMIT-SETARA-BLENDER.md`
(Bagian I: geometri rumit; Bagian II: audit Section 2–8) dan 8 dokumen per-section
(grease pencil, rigging, animation, shading, physics, rendering, compositing, workflow)
yang ditambahkan pada commit `58ba6dc`.

## 1. Sudah selesai (Bagian I, per kernel — satu commit terverifikasi per area)

| Kernel | Isi | Commit |
|---|---|---|
| K1 beautify | Angle-cost Blender + heap steepest-descent + anti-loop; perbaikan `op_try_flip_edge` yang sebelumnya no-op | `9538998` |
| K2 bevel profil | Strip multi-segmen superellipse (r=1 line, 2 circle, >2 square) pada jalur umum arbitrer; corner fan; `bevel_edges_with_profile`; fallback-warning dihapus | push ini |
| K3 inset/extrude | Inset individual vs region, even (miter) vs unit-bisector, relative offset; `extrude_verts`/`extrude_edges` | `4805933` |
| K4 poke | Center median/median-weighted/bounds + relative offset | `abfd144` |
| K5 sculpt falloff | `SculptFalloff` terparameter (WendlandC2 default legacy), mask + face-set restriction (`SculptParams`), stroke path dab interpolation | `fdd4aa3` |
| K6 solidify even-thickness (§8) | Multiplier sudut `1/|cos|` berbobot sudut sudut (tanpa clamp), `rim_crease` tagging, opsi modifier | `99ebbf9` |
| K8 laplacian smooth | Sistem implisit cotangent Blender (dense solve + fallback eksplisit >1500 unknown, guard panjang edge) | `1b2eea0` |
| K9 triangulate | Beauty (flip-flag precedence + angle cost), Fixed/Alternate/Short/Long dengan tie-breaking strict | `5579661` |
| K10 limited dissolve | Heap dua fase Blender, delimiter material/UV, union-boundary merge | `e3d0ac3` |
| K11 per-brush sculpt | Elastic grab (difusi displacement Laplacian), pose FK-lite sumbu tekuk, vertex-mask blur, surface-smooth angle masking, topology slide edge-aligned | `bbc66fa` |
| K12 laplacian deform | Modifier baru: cotangent L + differential coordinates + anchor least-squares + iterasi rotasi (cap dense 1200 vert) | `9eb6f5b` |
| K13 corrective smooth | Delta-mush penuh: delta cache tangent-frame per-loop, `scale`, length-weighted, rest = stack-base/explisit | `889324c` |
| K14 shrinkwrap | Method nearest-surface/vertex/project + 5 snap mode (`snap_with_side` persis Blender) | `4b28ee8` |
| K15 array fit | Count `(length+1e-6)/dist+1`, arc-length kurva, relative offset bounds | `f1cce34` |
| K17 placement | Slide vert along edge, fractal subdivide seeded deterministik, proportional weights graph-distance (Dijkstra) | `17b2761` |
| K18 knife cut | Interseksi segmen–segitiga (termasuk coplanar), chain per-face, split face + UV | `83d9d82` |
| K16 bevel vertex-only (vmesh) | `build_boundary_vertex_only`: BoundVert per edge terinsiden via `slide_dist`, profil antar-BoundVert dengan vertex asal sebagai middle (unit-square map superellipse), `M_POLY` seg=1 / `M_ADJ` seg>1 dengan center `find_profile_fullness` (tabel circle + regresi), `M_NONE` untuk vertex 2-edge, clamp `vertex_collide_offset` (kedua ujung terpilih bertemu di midpoint) | `e3a155f` |
| K7 boolean predicates | Predikat adaptif gaya Shewchuk `orient2d_sign`/`orient3d_sign`: filter f64 (bound konservatif `2^-40` × Σ|term|) + fallback eksak BigInt (mantissa×2^exp, skala bersama); dipakai di `point_in_tri_3d`, `clip_poly_2d_halfplane`, sign-test `tris_overlap_3d`; orkestrasi BVH+repair tetap | `d1bf16e` |
| §4 dyntopo lokal sejati | Jalur stroke lokal murni (tanpa fallback voxel global): collapse edge pendek `< max*0.4` (`EDGE_LENGTH_MIN_FACTOR` pin) ke endpoint terpilih (boundary-preference, guard link/flip/duplicate-face) lalu split edge panjang yang segmennya beririsan bola kuas di midpoint, iterasi collapse→split sampai stabil; `dyntopo_retessellate` voxel tetap sebagai API whole-mesh eksplisit | `50c7434` |
| §9 akselerasi sculpt | Grid lookup lokal di `deform_sculpt_inner`: affected-set via counting-sort grid seragam (cell=radius, margin 1 sel + predikat eksak `len()<radius` identik brute force; fallback brute-force <4096 vert/non-finite), loop mode di-skip di luar affected-set (SnakeHook query 1.5×radius); benchmark terukur ≥500k tris di `benchmarks/sculpt-locality/results.md` | `0051717` |
| §7 curve handles | Evaluasi handle dihormati: `resolve_curve_handles` mengikuti `calchandleNurb_intern` pin (Auto: tvec×2.5614 + clamp 5× + mirror endpoint; Vector: ±dvec/3; Align: kolinear pelestari panjang, skip bila Free) + `sample_attributed_curve` (Bezier 12 seg/span) di `curve_points_of` sehingga semua konsumen kurva (CurveToPoints/Resample/Fillet/…) mengevaluasi handle+tipe, bukan polyline kontrol mentah | `24badc6` |
| §5 hair curves + grooming | `nodes/hair.rs`: `HairStrand` (points+radii per-point+handles+root_face+parent_guide), distribusi root area-weighted seeded, interpolasi anak dari guide (jitter+c helix curl+variasi panjang/radius deterministik), grooming deklaratif comb-direction/smooth/straighten/length scale+clamp (root terpin), ekspor AttributedCurve (atribut `radius`), point-data motion, dan tube mesh per-point radii via `make_curve_tube` | `702f49b` |
| §6 wajah | Face-set sebagai data: `face_set_ids` (komponen terhubung via shared-edge, id stabil), `connected_face_component`, `extract_face_sets` → mesh baru (data face utuh), `face_set_sculpt_mask` kompatibel `SculptParams::mask` (restrict inside/outside); landmark-guided retopo di conditioning: kurva landmark di-snap ke vertex terdekat + shortest-path edge bila tak bersebelahan, edge constraint dilarang di-merge pairing quadrify dan dilarang di-flip retopo (endpointnya terkunci dari relaksasi) | `96b7429` |
| II.1 Grease Pencil | Inbetweening K-GP8 di `grease_pencil/interpolate.rs`: `compute_auto_flip` persis pin (uji perpotongan XY + sudut 15° + dot), `sample_stroke_padded` (distribusi proporsional panjang / arc-equidistant), interpolasi posisi+handle+radius+warna dengan 11 famili easing × In/Out/InOut (formula BLI persis, default operator back=1.702 amp/period=0.15) + post-smooth, `interpolate_sequence`; Simplify K-GP18: mode Fixed (2^step)/Adaptive/Sample/Merge (klaster arc-length interior-only) | `57a216c` |
| II.2 Rigging | K-RIG1 subset di `skeleton.rs`: `vec_roll_to_mat3`/`mat3_to_vec_roll` rumus pin (round-trip teruji), field `roll/hinge/inherit_scale(6 mode)/scale/deform/connected` di `RigBone` (serde-default), komposisi pose `evaluate_world_poses` menghormati hinge + 6 mode inherit-scale via polar dekomposisi linear-part parent (skin_mat kini memuat skala), `BoneCollection` + visibility/solo di `RigSkeleton`; K-RIG6 subset: iTaSC-style directional joint-limit weighting di SDLS (`joint_limit_weight_margin`, default off) | push ini |

Bagian I per-section: §3 selesai (K3+K4), §8 selesai (K6). §1 bevel umum selesai di
level kernel (profil segmen arbitrer + clamp `limit_offset`-ekuivalen yang sudah ada);
gate watertight terverifikasi pada box `All` segs=4.

## 2. Belum dikerjakan (antrean lanjut)

1. **Bagian II.3–II.7** — dikerjakan per dokumen section secara berurutan (II.1, II.2 selesai di bawah).
2. **Gate akhir kampanye** — `cargo check --workspace --tests` + `npm run test:fast` 1×
   (belum dijalankan sejak sebelum rangkaian kernel ini; terakhir penuh sebelum G77).

Deviasi yang disengaja & terdokumentasi di kode: TargetProject shrinkwrap = fallback
nearest-surface (belum ada solver korespondensi boundary); pose = FK-lite satu-joint;
fractal subdivide = fan centroid (bukan quad-preserving); knife tanpa split untuk chain
<2 titik boundary (endpoint di interior face); bevel vertex-only: interior `M_ADJ` =
fan dari center fullness (bukan grid `cubic_subdiv`), fullness di-clamp `[0,1]`, dan
`vmesh_method=Cutoff` diabaikan Blender untuk vertex-only pada pin ini (nama
"Fan/Intersect" di tabel Bagian I tidak cocok dengan enum pin `ADJ`/`CUTOFF`);
dyntopo: predikat region = segmen-edge beririsan bola kuas (aproksimasi node
PBVH radius×1.25), preferensi kept-vertex = boundary lalu indeks (preferensi
mask Blender tidak ada padanannya di API ini); sculpt §9: loop Mask/FaceSets
(face-level) dan propagasi ElasticDeform/relaksasi Smooth tetap whole-mesh
secara inheren, bottleneck per-dab terukur adalah clone+normals+winding
(bukan scan kuas) — sesi persisten gaya PBVH dicatat sebagai langkah berikut
di `benchmarks/sculpt-locality/results.md`; §5: braid belum diimplementasikan
(set minimum dokumen = comb/smooth/straighten/length yang sudah ada), handoff
simulasi berupa point-data (konstruksi `HairStrand` motion di bridge, tanpa
dependensi geometry→motion), render via tube mesh (bukan kurva langsung ke
hair BSDF), dan gate pipeline penuh kepala→simulasi→render belum diklaim
sebagai satu alur uji; §6: primitif wajah prosedural tidak dikerjakan
(keputusan produk per dokumen), gate deformasi ekspresi bentuk-kepala penuh
belum diklaim — oracle §6 = constraint dihormati pairing/flip + face-set
extract/mask persis; jalur `all_quads` mensubdivisi face residual dengan
edge asal tetap ada sebagai rantai kolinear (tidak diuji khusus); II.1:
`GpLayer::strokes_at` scene-core tetap evaluasi hold (kernel inbetweening di
level geometry; integrasi layer belum diubah), post-smooth memakai Chaikin
lalu di-pad kembali ke jumlah titik hasil padding; II.2: `roll` disimpan +
konversi/rest-orientation tersedia tetapi belum dilipat ke komposisi pose
(konvensi rest-frame identitas Aetheria dipertahankan agar rig lama tidak
berubah), mode inherit-scale diaproksimasi pada level polar Gram-Schmidt
(bukan dekomposisi matriks penuh `armature.cc`; `NONE_LEGACY`=`NONE`
komposisional), SDLS weighting adalah kernel solver (wiring iTaSC sebagai
mode solver `RigConstraint` belum dikerjakan).

## 3. Aturan cara pengerjaan (berlaku untuk lanjutan)

1. **Satu area = satu commit terverifikasi.** Ambil rumus perilaku dari file sumber Blender
   pada pin yang sama (raw fetch), implementasikan idiomatis di Rust di owner crate-nya
   (fix-at-the-owner); jangan port substrat Blender (BMesh/PBVH/GMP) dan jangan buat
   solver/engine paralel di luar owner.
2. **Oracle test diskriminatif wajib.** Fixture yang membuktikan hasil berbeda dari
   implementasi lama (bukan hanya "tidak error"): nilai analitis, simetri,
   identitas rigid, atau tanda biaya kernel. Tanpa oracle, status tetap "parsial".
3. **Pertahankan API & skema.** Signature publik tidak berubah kecuali tambahan baru;
   field serde baru wajib `#[serde(default)]` agar JSON lama tetap ter-deserialisasi;
   error validasi memakai prefiks `[CHECK]`.
4. **Jangan lemahkan test/baseline** untuk membuat gate hijau; perbaiki di owner-nya.
   Test lama yang mengunci perilaku hasil-alignment diubah maksudnya secara eksplisit.
5. **Rangkaian verifikasi per area:** test fokus (`cargo test -p <crate> --lib -- <filter>`)
   → test crate penuh → `cargo check --workspace --tests` bila menyentuh API lintas crate.
   `test:fast` hanya 1× di akhir rangkaian pada tree beku. Dilarang `--release` untuk dev/E2E,
   dilarang dua perintah Cargo bersamaan, jangan edit `Cargo.toml` tanpa alasan spesifik.
6. **Edit file besar** memakai script bedah per-rentang (PowerShell di `%TEMP%\opencode\`)
   atau edit terarah; hati-hati: (a) jangan jalankan `rustfmt` pada module root
   (`ops.rs`) — memformat 14 submodule sekaligus; (b) output `Write-Output` di dalam
   fungsi PowerShell ikut tertangkap ke array hasil dan merusak file — hindari.
7. **Dokumentasikan deviasi** di doc-comment kode pada commit yang sama (bukan diam-diam).

## 4. Aturan push

1. Push **hanya** bila verifikasi area lulus penuh; commit per area dengan pesan
   `feat(<scope>): ... (kernel K#)` (1–2 topik, lihat `AGENTS.md` §2).
2. Stage **file spesifik saja** (`git add <paths>`), jangan `git add -A` — cegah file
   asing ikut ter-commit.
3. Sebelum push selalu `git log --oneline -3` + `git status --short`: repo ini bisa
   menerima commit eksternal di tengah jalan (contoh `58ba6dc`); push normal (fast-forward)
   selama tidak divergen — jangan force-push.
4. Urutan: `git add` → `git commit` → `git push origin main` → verifikasi
   `git log --oneline -2` menampilkan commit baru di puncak.
5. Pengecualian sekali ini (atas instruksi pemilik, 2026-12-11): K2 + laporan ini
   di-push dalam satu commit.
