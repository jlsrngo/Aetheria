# Tabel Persentase Paritas Grease Pencil — Aetheria vs Blender

- **Tanggal audit:** 14 Desember 2026
- **Pin Blender:** `065ab41fcccc5451775000235a745af0d48f4cb2` (diverifikasi tetap berlaku di `main` terkini: +33 commit, tidak ada file/fitur GP baru — hanya fix Time Offset + refactor RNA)
- **Kode Aetheria yang diaudit:** HEAD `255189e6` (Batch GP-1..GP-11 mendarat)
- **Dokumen sumber:** `DOKUMENTASI-GREASE-PENCIL-2D-3D-SETARA-BLENDER.md` (spesifikasi), `LAPORAN-STATUS-PARITAS-GREASE-PENCIL.md` (laporan status), dan harness ukur M0 (`core/scene-core/tests/gp_parity_harness.rs`).

## Metodologi perhitungan

```text
"% ada"     = entitas Blender yang punya padanan kode di Aetheria
"% setara"  = skor kesetaraan semantik/perilaku:
              Full = 1,0 | Parsial (ada kode, sub-fitur hilang) = 0,5 | Absent = 0
              Persentase dihitung dari sub-fitur yang terverifikasi langsung di kode
              (file:line di tabel kernel), bukan klaim dokumen.
```

**Hasil utama: ≈75% "ada implementasinya" (≈80% engine-only tanpa baris UI), tetapi hanya ≈47% "setara" penuh (≈49% engine-only).**

## 1. Tabel perbandingan per kategori

| # | Kategori | Blender | Aetheria | % ada | % setara |
|---|---|---|---|---|---|
| 1 | Kernel K-GP1–K-GP28 | 28 kernel | 28 punya kode (1 Full, 27 Parsial, 0 Absent) | 100% | **52%** |
| 2 | Modifier GP + LineArt | 26 jenis (25 GP + LineArt) | 26 nama (24 stack + Armature & LineArt standalone) | 100% nama / 92% stack | **60%** |
| 3 | Shader FX | 9 efek image-space | 9 nama, stroke-space | 100% | **35%** |
| 4 | GP Geometry Nodes | 14 node | 12 `GeoNodeKind` + 9 field getter (nama 14/14) | 100% | **80%** |
| 5 | Struktur datablock (LayerGroup, durasi, sharing, viewlayer…) | Pohon layer, frame berdurasi, `DrawingReference` | Flat `Vec<GpLayer>`, hold implisit, clone per frame | 70% | **55%** |
| 6 | Atribut point/stroke | ±18 atribut per-point | Ada, sebagian di level stroke | 85% | **55%** |
| 7 | Operator editor | ±62 (45 `edit.cc` + 17 `layers.cc` + frames/primitif/pen/boolean/trim/bake) | ±15 op bernama | 25% | **25%** |
| 8 | Tools sculpt/paint | 31 file (sculpt 9, erase 4, vertex 4, weight 4, fill, trace, draw) | Sculpt 9 + erase 4 + vertex 4 + fill + trace(single) | 75% | **55%** |
| 9 | Render GPU (`render-gpu`) | Ekspansi, dots legacy, pool 128 lampu, depth-merge, SMAA | Ekspansi penuh; sisanya parsial | 100% | **65%** |
| 10 | Render CPU (`render-cpu` / JolteonCpu) | Pass GP di jalur CPU | Rasterizer ter-wire di export | 100% | **40%** |
| 11 | Rig2D-in-3D | Armature GP + jembatan Rig2D penuh | FK + skinning saja di bridge | 50% | **30%** |
| 12 | IO (K-GP26) | SVG import/export, PDF multipage | SVG in/out, PDF 1 halaman, GLB LINES | 85% | **55%** |
| 13 | Tool LLM + grammar | Kontrak deklaratif + GBNF | 1 grup tool, 7 action; **grammar GP tidak ada** | 50% | **35%** |
| 14 | UI Studio | Viewport 3D + panel datablock | Panel `<canvas>` state React lokal | 10% | **10%** |
| | **RATA-RATA** | | | **1.050 ÷ 14 = 75%** | **652 ÷ 14 ≈ 47%** |

### Derivasi cepat per kategori

- **Modifiers ≈60%**: nama 26/26; skor semantik per variant — Generate/Topology 3,15/6 + Deform 7,7/12 + Color/Time/Weight 4,7/8 = 15,55/26 ≈ 60%.
- **Shader FX ≈35%**: 9 efek × skor kesetaraan image-space (≈0,1–0,6) ≈ 3,1/9 ≈ 35%; **0/9** yang image-space (Blur = smoothing titik, Glow/Shadow = underlay stroke).
- **GeoNodes ≈80%**: nama 14/14, dikurangi `GreasePencilMaterialInfo` stub, `CurvesToGreasePencil` hanya 1 stroke, `GreasePencilToCurves` meratakan batas stroke.
- **Editor ops ≈25%**: ±15 op.named ÷ ±62 operator Blender.
- **UI ≈10%**: panel tetap 100% state lokal React; `UnifiedWorkstationPage.tsx:230` tetap dirender tanpa props datablock — wiring viewport/onion/sculpt 0%.

## 2. Kenapa kernel = 52% (derivasi K-GP1–K-GP28)

```text
Paritas kernel = (1 × Full 1,0 + 27 × Parsial 0,5 + 0 × Absent 0) ÷ 28
               = 14,5 ÷ 28 = 51,8% ≈ 52%
```

Setiap kernel **punya kode**, tetapi hanya **K-GP1** yang setara penuh. Tabel GAP-nya:

| Kernel | Skor | GAP yang belum selesai (bukti di kode) |
|---|---|---|
| K-GP1 Stroke expansion (miter/hardness/caps/AA) | 1,0 | (minor) strength per-point di bridge selalu 1 |
| K-GP2 Dots & Squares | 0,5 | Legacy spacing Count/Density/Radius (`uneven_capsule_intersection` dll — ada di shader Blender, tidak diport); randomisasi dot absent. Aetheria: 1 quad/control point |
| K-GP3 GP Lighting 3D | 0,5 | Pool 16 dari 128; Area→spot 90° simulasi; `use_lights` per-stroke (bukan per-layer); shadow-receiving/DoF/fog **absent**; tanpa light linking |
| K-GP4 Depth merge | 0,5 | Mode 3D penuh; mode 2D hanya urutan gambar (tanpa depth buffer per-stroke / merge via bidang objek) |
| K-GP5 Fill grouping | 0,5 | Grouping Newell + lubang penuh; **pemotongan self-intersection absent** (`fill.rs:6-8`); flood `leak_size` tidak terintegrasi, lubang dibuang |
| K-GP6 Blend & mask | 0,5 | Blend 6 mode ada (`None/Add/Subtract/Multiply/Divide/HardLight` — sesuai daftar blend layer GPv3 Blender; Overlay tidak ada di GP Blender); HardLight tanpa 2-pass rewrite; hanya mask pertama dievaluasi; jalur CPU membuang mask |
| K-GP7 Holdout/revealage | 0,5 | Holdout dalam-frame penuh; **reveal AOV ke compositor/film absent** |
| K-GP8 Inbetweening | 0,5 | Auto-flip + padded + 11 easing ada; **CustomCurve absent** (12. easing Blender) |
| K-GP9 Canvas placement | 0,5 | Semua mode/bidang ada sbg fungsi murni; **stabilizer absent**; bidang Cursor = normal kamera; raycast O(n); UI tidak memanggilnya |
| K-GP10 Sculpt/Paint/Erase | 0,5 | **Weight paint 4 mode absent total**; Strength salah semantik (radius); Average ≡ Replace; sculpt tak menyentuh handle |
| K-GP11 Noise | 0,5 | Hash + bi-normal + pos/radius/opacity (`effective_radius`) + `seed` ada; **kanal UV-rotation absent**; noise halus (non-grid) & parameter `step` belum ada |
| K-GP12 Outline | 0,5 | `view_dir` = field statis, bukan kamera evaluasi; `subdiv` absent |
| K-GP13 Modifier stack | 0,5 | 24/26 stack variant (Armature & LineArt standalone); `custom_falloff_curve` absent; Dash single-segment, Smooth 5/6 flag, Shrinkwrap tanpa project/normal, Weight tanpa `SPACE_LOCAL`, Texture hanya checker |
| K-GP14 LineArt | 0,5 | Contour/Crease/Border/EdgeMark/Intersection ada, tapi **tidak ter-wire ke evaluasi scene**; chaining, level oklusi, BVH absent |
| K-GP15 Armature + parenting | 0,5 | Multi-bone LBS top-4 + handle + `strokes_at_interpolated_f64` bawa bobot titik sumber ada; parenting aproksimasi (bukan keep-transform hitungan sendiri); bobot hilang saat erase memotong titik & tak di-resample pada beda jumlah titik |
| K-GP16 Shader FX | 0,5 | 9 nama efek stroke-space; **0/9 image-space** (Blur=smoothing, Glow/Shadow=underlay, tanpa skala jarak kamera/CoC/threshold) |
| K-GP17 Onion skinning | 0,5 | Settings+evaluasi ada; filter keyframe-type hanya di mode Relative; flag `hide_onion_skinning` absent |
| K-GP18 Trace & Simplify | 0,5 | Simplify 4 mode **penuh**; trace hanya Single — **mode Sequence absent**, tanpa Potrace corner-opt |
| K-GP19 Curve types | 0,5 | Bézier/Catmull-Rom cyclic penuh; **NURBS selalu open, weights=1, tanpa knots**; **HandleType absent** |
| K-GP20 Atribut point/stroke | 0,5 | Atribut ada tapi `fill_id`/corner/caps/draw-time di level **stroke**, bukan per-point seperti Blender |
| K-GP21 Boolean 2D | 0,5 | 4 operasi + carver ada; **tepi kolinear tidak dipecah**; diasumsikan sebidang; odd-even (bukan winding number) |
| K-GP22 Edit ops | 0,5 | Subset ada (trim/reorder/split/reproject/primitif 5-6); **absent**: extrude, join_fills, separate_fills, texture_gradient, layer_merge + layer-ops, copy/paste, dissolve |
| K-GP23 Bake & convert | 0,5 | Bake matriks + mesh-boundary ada; **konversi Text absent**; mesh tertutup → 0 stroke |
| K-GP24 F-Curve properti | 0,5 | **Hanya 5 path diterapkan** (`opacity/thickness/offset_xyz`); path `modifier:`/`fx:` inert; lerp linear; rotasi Z saja; tanpa driver/NLA |
| K-GP25 AOV & motion blur | 0,5 | `AovChannel::GreasePencil` ada tapi **tidak diberi makan ke CompositorStack**; **depth remap absent**; shutter seragam; multi-frame edit diskrit |
| K-GP26 IO SVG/PDF/GLB | 0,5 | Parser SVG subset (M/L/H/V/C/Z); **PDF 1 halaman**; GLB tanpa fill/material; import membuang handle Bézier |
| K-GP27 Guides & flags | 0,5 | 5 snap type ada; referensi Cursor/Custom/Object absent; **Auto-Merge/Paint-on-Back/Auto-Create-Weights absent**; UI 0% |
| K-GP28 SMAA perseptual | 0,5 | Supersample 2× + `log2/exp2` ada; **SMAA 3-pass absent** |
| **Total** | **14,5 / 28 = 51,8% ≈ 52%** | |

## 3. Koreksi terhadap dokumen spesifikasi (vs Blender @ pin)

| Klaim dokumen | Fakta di Blender @ `065ab41f` |
|---|---|
| "25 modifier (24 + LineArt)" | **26**: 25 `MOD_grease_pencil_*.cc` + `MOD_lineart.cc` (tabel dokumen sendiri menjumlah 26) |
| 14 GP GeoNodes | Benar: 12 file GP + `input_named_layer_selection` + `merge_layers` (daftar §8 dokumen mencantumkan 9 nama untuk "8 node hilang") |
| 44+ operator `edit.cc`, 17 `layers.cc`, 31 file sculpt | Benar (aktual: 45, 17, 31) |
| *(tidak terdaftar)* | Konversi **legacy GPv2→GPv3**, **LineArt chaining + shadow lines**, Subdiv = `GEO_subdivide_curves`, flag material GP lengkap (pattern/clamp/dots-randomization), eyedropper GP, slotted actions/drivers |

## 4. GAP prioritas (yang harus ditutup untuk naik ke >80% setara)

**P0 — fungsional:**
1. Wire UI Studio (`apps/` di luar scope engine) atau jadikan harness headless M0 sebagai gate utama.
2. `gp_parameters`: terapkan path `modifier:`/`fx:`/`material:` (kini baru 5 path: `opacity`, `thickness`, `offset_x/y/z`).
3. LineArt + Armature sebagai variant stack beneran; LineArt ter-wire ke evaluasi dengan chaining & oklusi analitik.
4. Rig2D bridge: IK solvers + ClothGarment2D + Clip2D events; pose masuk `EvaluatedSceneFrame`; jalur CPU ikut.

**P1 — render:** depth-merge 2D sejati, SMAA 3-pass, pool lampu 16→128, Area light asli, shadow/DoF/fog GP, multi-mask, revealage+depth AOV ke compositor, render-CPU lighting/mask/miter + depth (kini di-pass `None`, `export.rs:464`), legacy dots spacing.

**P2 — datablock/semantik:** LayerGroup + durasi frame + `DrawingReference` sharing + viewlayer, material texture/gradient/UV, HandleType + NURBS weights/knots/cyclic, fill self-intersection + flood terintegrasi, weight paint, stabilizer, boolean kolinear, trace Sequence, extrude/join_fills/separate_fills/texture_gradient/layer-ops, teks→GP + legacy GPv2 convert, grammar GBNF GP, LLM actions (`gp_boolean`, `gp_add_modifier`, `gp_bake_object`, `rig2d_place_in_3d`, dst).

## 5. Verifikasi audit (dijalankan, bukan klaim dokumen)

| Command | Hasil |
|---|---|
| `cargo test -p scene-core --lib grease_pencil` | **40 passed, 0 failed** |
| `cargo test -p geometry --lib grease_pencil` | **37 passed, 0 failed** |
| `cargo test -p render-gpu --lib gp_strokes` | **10 passed, 0 failed** |
| `cargo test -p scene-core --test geometry_parity_e2e grease_pencil` | 2 passed |
| `cargo test -p scene-core --test geometry_parity_e2e gp_` | 6 passed |
| `cargo test -p llm-runtime --lib grease_pencil` | **1 passed, 0 failed** |
| `cargo test -p render-cpu --lib cpu_gp_rasterizes_stroke_and_fill` | **1 passed, 0 failed** |
| GitHub API Blender @ `065ab41f` vs `main` | Sensus terverifikasi; +33 commit tanpa fitur GP baru |
| `npm run test:fast` | Di luar scope batch per-crate (dijalankan 1× di akhir milestone) |

> Catatan: persentase adalah skor judgement dari bukti kode per sub-fitur (dirinci di atas), bukan pengukuran pixel-diff terhadap Blender. Dua arah koreksi tercatat: beberapa GAP laporan lama **sudah** ditutup commit 14 Des (LineArt intersection, Envelope.fills, rasterizer CPU, radius CPU) — tetapi itu tidak mengubah verdict per kernel di atas, karena penutupan tersebut berada di dalam sub-fitur yang memang sudah dinilai parsial.
