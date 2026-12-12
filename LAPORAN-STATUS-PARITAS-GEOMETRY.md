# Laporan Status Paritas Blender — Geometry (Section 1 + kernel geometri)

Tanggal: 2026-12-11 · Pin Blender: `065ab41fcccc5451775000235a745af0d48f4cb2`
Dokumen induk: `DOKUMENTASI-GEOMETRI-RUMIT-SETARA-BLENDER.md` (Bagian I)
dan `DOKUMENTASI-GREASE-PENCIL-2D-3D-SETARA-BLENDER.md` untuk II.1.
Indeks semua domain + aturan kerja: `LAPORAN-STATUS-PARITAS.md`.

## Sudah selesai (per kernel — satu commit terverifikasi per area)

| Kernel | Isi | Commit |
|---|---|---|
| K1 beautify | Angle-cost Blender + heap steepest-descent + anti-loop; perbaikan `op_try_flip_edge` yang sebelumnya no-op | `9538998` |
| K2 bevel profil | Strip multi-segmen superellipse (r=1 line, 2 circle, >2 square) pada jalur umum arbitrer; corner fan; `bevel_edges_with_profile`; fallback-warning dihapus | `8ea13f3` |
| K3 inset/extrude | Inset individual vs region, even (miter) vs unit-bisector, relative offset; `extrude_verts`/`extrude_edges` | `4805933` |
| K4 poke | Center median/median-weighted/bounds + relative offset | `abfd144` |
| K5 sculpt falloff | `SculptFalloff` terparameter (WendlandC2 default legacy), mask + face-set restriction (`SculptParams`), stroke path dab interpolation | `fdd4aa3` |
| K6 solidify even-thickness (§8) | Multiplier sudut `1/\|cos\|` berbobot sudut sudut (tanpa clamp), `rim_crease` tagging, opsi modifier | `99ebbf9` |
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
| K7 boolean predicates | Predikat adaptif gaya Shewchuk `orient2d_sign`/`orient3d_sign`: filter f64 (bound konservatif `2^-40` × Σ\|term\|) + fallback eksak BigInt (mantissa×2^exp, skala bersama); dipakai di `point_in_tri_3d`, `clip_poly_2d_halfplane`, sign-test `tris_overlap_3d`; orkestrasi BVH+repair tetap | `d1bf16e` |
| §4 dyntopo lokal sejati | Jalur stroke lokal murni (tanpa fallback voxel global): collapse edge pendek `< max*0.4` (`EDGE_LENGTH_MIN_FACTOR` pin) ke endpoint terpilih (boundary-preference, guard link/flip/duplicate-face) lalu split edge panjang yang segmennya beririsan bola kuas di midpoint, iterasi collapse→split sampai stabil; `dyntopo_retessellate` voxel tetap sebagai API whole-mesh eksplisit | `50c7434` |
| §9 akselerasi sculpt | Grid lookup lokal di `deform_sculpt_inner`: affected-set via counting-sort grid seragam (cell=radius, margin 1 sel + predikat eksak `len()<radius` identik brute force; fallback brute-force <4096 vert/non-finite), loop mode di-skip di luar affected-set (SnakeHook query 1.5×radius); benchmark terukur ≥500k tris di `benchmarks/sculpt-locality/results.md` | `0051717` |
| §7 curve handles | Evaluasi handle dihormati: `resolve_curve_handles` mengikuti `calchandleNurb_intern` pin (Auto: tvec×2.5614 + clamp 5× + mirror endpoint; Vector: ±dvec/3; Align: kolinear pelestari panjang, skip bila Free) + `sample_attributed_curve` (Bezier 12 seg/span) di `curve_points_of` sehingga semua konsumen kurva (CurveToPoints/Resample/Fillet/…) mengevaluasi handle+tipe, bukan polyline kontrol mentah | `24badc6` |
| §5 hair curves + grooming | `nodes/hair.rs`: `HairStrand` (points+radii per-point+handles+root_face+parent_guide), distribusi root area-weighted seeded, interpolasi anak dari guide (jitter+c helix curl+variasi panjang/radius deterministik), grooming deklaratif comb-direction/smooth/straighten/length scale+clamp (root terpin), ekspor AttributedCurve (atribut `radius`), point-data motion, dan tube mesh per-point radii via `make_curve_tube` | `702f49b` |
| §6 wajah | Face-set sebagai data: `face_set_ids` (komponen terhubung via shared-edge, id stabil), `connected_face_component`, `extract_face_sets` → mesh baru (data face utuh), `face_set_sculpt_mask` kompatibel `SculptParams::mask` (restrict inside/outside); landmark-guided retopo di conditioning: kurva landmark di-snap ke vertex terdekat + shortest-path edge bila tak bersebelahan, edge constraint dilarang di-merge pairing quadrify dan dilarang di-flip retopo (endpointnya terkunci dari relaksasi) | `96b7429` |
| II.1 Grease Pencil | Inbetweening K-GP8 di `grease_pencil/interpolate.rs`: `compute_auto_flip` persis pin (uji perpotongan XY + sudut 15° + dot), `sample_stroke_padded` (distribusi proporsional panjang / arc-equidistant), interpolasi posisi+handle+radius+warna dengan 11 famili easing × In/Out/InOut (formula BLI persis, default operator back=1.702 amp/period=0.15) + post-smooth, `interpolate_sequence`; Simplify K-GP18: mode Fixed (2^step)/Adaptive/Sample/Merge (klaster arc-length interior-only) | `57a216c` |
| Batch 1: dyntopo tri-split, cavity automask, `SculptSession`, individual extrude, quad edgering | `dyntopo::split_long_edges` murni menghasilkan segitiga (Loop 4-tri / 1-edge 2-tri / 2-edge 3-tri / centroid fan), `SculptParams::{cavity_automask, cavity_invert}` + `compute_cavity_weight`, `SculptSession` persisten gaya PBVH dengan grid locality & update normal 1-ring O(\|affected\|) (`1.012 ms/dab` vs `1713.7 ms/dab` pada 525.312 verts, ~1.693× lebih cepat), `extrude_faces_individual`, quad-strip `subdivide_edgering` | `6a34353` |
| Batch 2: bevel miter/corner rings, delimited `join_triangles`, `bridge_edge_loops`, NURBS/cyclic/taper/endpoint | `BevelMiter::{Sharp, Patch, Average}` + corner quad rings konsentrik multi-segmen (`bevel_edges_ex`), `join_triangles_delimited` berprioritas error dengan `JoinDelimit`, `bridge_edge_loops`/`bridge_face_loops_ex` (`use_merge`, `twist_offset`), Cox-de Boor uniform NURBS + `resolve_curve_handles_cyclic` + span Bezier siklik, `GeoNodeKind::EndpointSelection`, `CurveToMesh` (`profile_curve`/`taper_curve`) | `feea5ef` |
| Batch 3: Forma-Pipe, GBNF, modifiers, `HairGroomCurves`, bridge `scene-core` & gate E2E §5/§6/II.1 | Upgrade `ModifierKind::Bevel` (`super_r`, `miter_outer`, `miter_inner`, `clamp_overlap`, `vertex_only`), kabel penuh di `Forma-Pipe` & `grammar/forma_pipe.gbnf` (`bevel`, `extrude`, `inset`, `solidify`, `bridge`, `knife`, `join_triangles`, `dissolve_limited`, `subdivide_edgering`, `subdivide_fractal`, `sculpt`, `extract_face_set`, `laplacian_deform`), `GeoNodeKind::HairGroomCurves`, `hullyeah_quadrify_with_landmarks_forma`, `UnifiedScene::{apply_viewport_brush_ex, extract_entity_face_set}`, `GpLayer::strokes_at_interpolated`, plus `scene-core/tests/geometry_parity_e2e.rs` (3/3 lulus: §5 rambut→simulasi→tube, §6 wajah landmark→`ShapeKeyBank`, II.1 GP inbetweening) | `31c080c` + Batch 3B |
| Batch 4: §1C GeoNodes lanjutan | `GeoValue::{Bundle, List, Closure}`, `CombineBundle`/`JoinBundle`/`SeparateBundle`/`CombineList`/`GetListItem`/`Closure`/`EvaluateClosure`, 17 operator Volume Grid (`GridAdvect`, `GridClip`, `GridCurl`, `GridDivergence`, `GridGradient`, `GridLaplacian`, `GridMean`, `GridMedian`, `GridPoisson`, `GridPrune`, `GridDilate`, `GridErode`, `GridTopologyBoolean`, `GridSample`, `GridVoxelInfo`, `GridResample`, `GridMath`), `SimulationZone`, `BakeGeometry`, dan `Import{Obj, Stl, Csv, Text, Ply}` terverifikasi via `geonodes_parity.rs` | Batch 4 |

Bagian I per-section: §1–§9 kernel inti & kabel lintas-layer (`modifiers`, `Forma-Pipe`, `grammar/forma_pipe.gbnf`, `nodes/graph`, `scene-core` + E2E) selesai.

## Belum selesai (di luar kernel inti Bagian I / non-goal)

- **§2 Boolean Fase D (non-goal kecuali dibutuhkan kasus nyata):** kernel aritmetika rasional eksak gaya GMP/CGAL belum dikejar karena predikat adaptif Shewchuk + fallback `BigInt` (`d1bf16e`) sudah menutup predikat `orient2d`/`orient3d` sambil menjaga orkestrasi BVH+repair.
- **Node UI interaktif (out of scope headless):** gizmo/tool/viewer desktop interaktif tidak dikejar per aturan headless engine.
- **Grease Pencil Section 2 sisa:** dari 25 kernel K-GP di `DOKUMENTASI-GREASE-PENCIL-2D-3D-SETARA-BLENDER.md`, baru K-GP8 + K-GP18 + interpolasi layer `GpLayer::strokes_at_interpolated` yang selesai di sisi geometri/datablock. Sisa §1–§10 (render GPU, pencahayaan 3D, material multi-kurva, Rig2D multi-bone, 25 modifier, 9 shader FX, export) merupakan kampanye Section 2 terpisah.

## Deviasi yang disengaja & terdokumentasi di kode

TargetProject shrinkwrap = fallback nearest-surface (belum ada solver korespondensi
boundary); pose = FK-lite satu-joint; fractal subdivide = fan centroid (bukan
quad-preserving); knife tanpa split untuk chain <2 titik boundary (endpoint di
interior face); bevel vertex-only: interior `M_ADJ` = fan dari center fullness
(bukan grid `cubic_subdiv`), fullness di-clamp `[0,1]`, dan `vmesh_method=Cutoff`
diabaikan Blender untuk vertex-only pada pin ini (nama "Fan/Intersect" di tabel
Bagian I tidak cocok dengan enum pin `ADJ`/`CUTOFF`); dyntopo: predikat region =
segmen-edge beririsan bola kuas (aproksimasi node PBVH radius×1.25), preferensi
kept-vertex = boundary lalu indeks (preferensi mask Blender tidak ada padanannya
di API ini); `SculptSession` persisten menurunkan biaya per-dab dari `1713.7 ms` menjadi
`1.012 ms` pada 525.312 verts dengan grid lokal (`deform_sculpt_inner`), sementara
mode global (`ElasticDeform`/`SurfaceSmooth`) tetap whole-mesh; §5: braid belum
diimplementasikan (set minimum dokumen = comb/smooth/straighten/length yang sudah
ada), handoff simulasi berupa point-data (`HairStrand` motion) dan render via tube
mesh (gate E2E penuh terverifikasi di `core/scene-core/tests/geometry_parity_e2e.rs`);
§6: primitif wajah prosedural tetap di `Construction`, sedangkan jalur landmark
retopo→`ShapeKeyBank` deform terverifikasi penuh di gate E2E; II.1:
`GpLayer::strokes_at` scene-core tetap evaluasi hold kompatibel mundur, sementara
`GpLayer::strokes_at_interpolated` memanggil kernel inbetweening.
