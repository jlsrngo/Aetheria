# Kebutuhan Grease Pencil (Animasi 2D di Ruang 3D) Setara Blender — Daftar Kerja Lengkap (0-Gap Audit Section 2)

- **Tanggal:** 11 Desember 2026
- **Acuan audit:** perbandingan langsung kode Blender `github.com/blender/blender` @ `065ab41fcccc5451775000235a745af0d48f4cb2` (HEAD `main`, 11 Des 2026) vs Aetheria HEAD `0904518`.
- **Ruang lingkup:** Section 2 (**Grease Pencil — Animasi 2D di Ruang 3D**): menggambar dan menganimasikan ilustrasi 2D (baik *frame-by-frame* maupun *rigged 2D*) langsung di dalam ruang 3D, lengkap dengan efek pencahayaan, kamera dinamis, animasi properti/F-Curve, boolean/edit kurva, compositor pass, dan export produksi.
- **Sifat dokumen:** daftar kebutuhan & sensus gap penuh tanpa pemangkasan (bukan laporan status selesai). Setiap klaim di bawah ini **terbukti dari pembacaan kode langsung kedua sisi**, bukan asumsi atau klaim dokumen lama.

---

## 0. Definisi "setara" yang dipakai dokumen ini

| Tingkat | Arti | Target |
|---|---|---|
| **A. Hasil akhir setara** | Untuk input stroke/kurva/rig/kamera/lampu yang sama, visual 2D-dalam-3D (okulasi, kedalaman, pencahayaan, layer blend, fill, FX, deformasi, compositor pass) setara Blender pada kasus umum yang diuji | Wajib untuk semua item di dokumen ini |
| **B. Algoritma setara** | Kelas algoritma sama (mis. ekspansi segmen + miter/hardness screen-space, interpolasi kurva padded + auto-flip, line-art occlusion, winding-number boolean 2D) | Dikejar untuk item yang ditandai `[B]` |
| **C. Workflow interaktif setara** | Pengalaman menggambar/sculpting/dope-sheet setara Blender desktop | Hanya bila ditandai `[C]`; proyek tetap mengutamakan alur deklaratif/headless + viewport Studio yang terhubung ke `UnifiedScene`, sehingga `[C]` berarti *setara perilaku*, bukan identik UX desktop |

### Baseline audit: apa yang sudah ada di Aetheria (dan kondisi kabelnya)

Audit kode Aetheria menemukan **enam pulau implementasi** yang masing-masing berfungsi secara lokal, tetapi **belum tersambung menjadi pipeline Animasi 2D-di-Ruang-3D**:

1. **Datablock GP & 28 fungsi helper modifier** (`core/scene-core/src/grease_pencil/mod.rs`, M14): sudah memiliki `GreasePencilDatablock`, `GpLayer`, `GpFrame`, `GpStroke`, `GpPoint` (`co: [f32; 3]`, `pressure`, `vertex_group_weight`, `color: [f32; 4]`), evaluasi *hold-last-keyframe* (`strokes_at`), registrasi aset `.gp.json` (`core/scene-core/src/asset_library.rs`), serta fungsi `gp_*` (`gp_simplify_stroke`, `gp_thickness`, `gp_dash_stroke`, `gp_time_offset`, `gp_length_trim`, `gp_subdivide_stroke`, `gp_smooth_stroke`, `gp_envelope_stroke`, `gp_noise_stroke`, `gp_offset_stroke`, `gp_opacity`, `gp_multiply_stroke`, `gp_mirror_stroke`, `gp_array_stroke`, `gp_hook_stroke`, `gp_lattice_stroke`, `gp_weight_angle`, `gp_weight_proximity`, `gp_tint`, `gp_color_from_pressure`, `gp_shrinkwrap`, `gp_color`, `gp_tint_ramp`, `gp_texture`, `gp_texture_checker`, `gp_build_stroke`, `gp_outline_stroke`, `gp_armature_stroke`). **Temuan audit:** `GreasePencilDatablock` **tidak dipakai di mana pun** di luar filenya sendiri — belum ada field GP di `UnifiedScene`, belum ada evaluasi GP di `depsgraph`/lookdev/export, belum ada jembatan ke `render-gpu` maupun `render-cpu`.
2. **Operasi stroke & 6 GP GeoNodes** (`core/geometry/src/grease_pencil/mod.rs`, M15; `core/geometry/src/nodes/{value.rs,graph.rs,eval_gp.rs}`): sudah ada `stroke_length`, `stroke_bounds`, `simplify_stroke`, `smooth_stroke`, `resample_stroke`, `offset_stroke_xy`, `triangulate_fill` (ear clipping polos tanpa lubang), serta `GeoGreasePencil`/`GeoGpStroke` dengan 6 node (`CurvesToGreasePencil`, `GreasePencilToCurves`, `SetGreasePencilColor`, `SetGreasePencilOpacity`, `SetGreasePencilSoftness`, `SetGreasePencilDepthMode`). **Temuan audit:** `GeoGreasePencil` hanya hidup di graph node; belum terhubung ke `GreasePencilDatablock` ber-frame maupun ke renderer. Di sisi kurva umum, `core/geometry/src/core/shaping/curves.rs` sudah memiliki `eval_bezier_3d`, `eval_nurbs_3d`, dan `triangulate_polygon_with_holes_2d` (sekarang baru dipakai oleh mesh ops/bevel/solidify/bisect, belum dimanfaatkan GP).
3. **Stroke FX 3D tubular** (`core/geometry/src/stroke_fx/mod.rs` → `UnifiedScene::add_stroke_fx_part`): mengubah polyline 3D (`AnimeStroke`, `SlashArc`) menjadi `PolyMesh` tabung tertutup via parallel-transport Frenet frame. Ini bagus untuk VFX pedang/speed-line 3D, **bukan** sistem ilustrasi 2D berlapis-lapis dengan fill/stroke screen-space/blend mode.
4. **Mesin Rigged 2D lengkap (`Rig2D`)** (`core/rigging/src/{core/anim/d2,bind/d2,solve/d2,lint/d2}/`): Aetheria sudah memiliki sistem Rigged 2D yang sangat kaya — `Rig2D`, `Link2D`, `Joint2D` (Fixed/Revolute/Prismatic/Distance/Spring/Wheel/Weld), `SkinnedMesh2D` (LBS, DualComplex, dan Le & Hodgins 2016 CoR), `Mesh2D`, `SvgPart` importer (`svg_import.rs`), `Clip2D` (unwrapped angles, `DrawOrderEvent2D`, `SlotSwap2D`, `SmearArc2D`, `FacialTrack`), `ClothGarment2D` (XPBD kain 2D), solver 2D (`fabrik`, `ik_2bone`, `ik_sdls`, `path_ik`, `xpbd`, `collision`), dan preset `build_biped_2d` dkk. **Temuan audit:** seluruh modul `d2` ini **100% terisolasi di `core/rigging`** — tidak ada integrasi ke `UnifiedScene`, `render-gpu`, maupun `GreasePencilDatablock`.
5. **Render 2.5D & Compositor terbatas** (`core/render-gpu/src/pipeline/renderer/frame.rs`, `shaders/toon.wgsl`, `shaders/shadow_25d.wgsl`, `core/scene-core/src/compositor/mod.rs`): `render-gpu` hanya punya `DrawKind::CutoutPart(i32)` (quad/mesh 2.5D bertekstur dengan `z_order` + *back-to-front sort*, shading sangat minim `mix(0.95, 1.02, smoothstep(0.0, 0.85, abs(dot(n, l))))`) dan `DrawKind::Backdrop25d` (kartu unlit). `AovChannel` di `compositor/mod.rs` baru memuat `{Combined, Depth, Normal, ObjectMask, Specular}` — belum ada `GreasePencil` AOV pass. **Tidak ada** pipeline GP di `render-gpu` maupun `render-cpu`.
6. **UI Studio lokal & LLM** (`apps/src/components/studio/panels/GreasePencilEditorPanel.tsx`, M16): panel `<canvas>` 2D terpisah yang hanya menyimpan state React lokal; di `apps/src/pages/UnifiedWorkstationPage.tsx` (baris 230) panel ini dirender tanpa props `datablock`/`onDatablockChange`, tanpa onion skin, dan tidak berada di dalam viewport 3D. Di `core/llm-runtime/src/`, pencarian simbol `GreasePencil`/`Rig2D`/`Clip2D` menghasilkan nol kecocokan.

---

## 2A. Kernel Matematika yang Diambil dari Blender — Arsitektur Tetap Milik Aetheria

Sama seperti Section 1, jalur eksekusi yang disahkan adalah: **ambil rumus dan perilaku kernel dari kode Blender GPv3 pada pin `065ab41f` sebagai spesifikasi, lalu tulis ulang secara idiomatik di crate owner Aetheria (`scene-core`, `geometry`, `rigging`, `motion`, `render-gpu`, `render-cpu`) — substrat Blender tidak ikut diport.**

### Aturan main (berlaku untuk semua kernel di bawah)

1. **Sumber kebenaran rumus = kode Blender pada pin `065ab41f`.** Setiap kernel mencantumkan file/fungsi asal Blender; rumus tidak dikarang dari ingatan.
2. **Tulis ulang, jangan salin teks (aturan lisensi GPL di `AGENTS.md`).** Implementasi Rust/WGSL baru di owner Aetheria dengan tipe Aetheria (`Vec3` f64 di geometry/rigging, `wgpu`/WGSL f32 di `render-gpu`).
3. **Definisi input diselaraskan eksplisit.** Contoh: apakah `radius` dalam satuan meter world-space (konvensi GPv3 pasca-Blender 4.3, bukan konvensi legacy `1 px = 0.001`), bagaimana orientasi normal stroke terhadap kamera (`cross(cross(T, cam_z), T)`), dan bagaimana koordinat Z-up (`geometry`/`scene-core`/`rigging`) dikonversi ke Y-up (`render-gpu`/`render-cpu`) di bridge.
4. **Presisi domain f64 vs GPU f32.** Pemodelan stroke, triangulasi fill, interpolasi, boolean 2D, line-art occlusion, dan deformasi tulang berjalan di f64 (`geometry`/`rigging`); rasterisasi/extrusion/lighting/VFX di `render-gpu` berjalan di f32 WGSL dengan guard degenerasi (`len_sq > 1e-12`, clamping `thickness >= 0`).
5. **Kebijakan degeneratif mengikuti kernel asal** (mis. segmen di belakang kamera menghasilkan `discard_ndc()`, stroke 1 titik dirender sebagai dot, fill tanpa `fill_id` atau self-intersecting ditangani deterministik).
6. **Bukti penyetaraan = oracle test + visual parity test.** Setiap kernel wajib punya test numerik terhadap kasus referensi Blender dan/atau render oracle frame 3D + lampu + kamera dinamis. Tanpa oracle, item berstatus *parsial*.

### Kernel yang diambil (Section 2 — Lengkap K-GP1 s/d K-GP25)

| # | Kernel (asal Blender @ `065ab41f`) | Yang diambil | Kondisi Aetheria kini | Owner |
|---|---|---|---|---|
| K-GP1 | **Screen-space stroke extrusion, miter & hardness** — `draw_grease_pencil_lib.glsl`: `gpencil_vertex`, `gpencil_stroke_segment_mask`, `gpencil_stroke_hardess_mask`, `gpencil_decode_miter_limit` (`ROUND`/`BEVEL`/sudut cos), `gpencil_stroke_thickness_modulate` + `gpencil_frag.glsl` anti-alias tipis (`smoothstep(0, 1, thickness.y)`) | Matematika ekspansi quad segmen dari 4 titik adjasensi (`p0,p1,p2,p3`), bevel/miter break (`cos_angle > miter_limit`), round/flat caps, dan falloff tepi lembut (`pow(1-dist, mix(0,10,1-hardfac))`) | Tidak ada di `render-gpu`; `stroke_fx` memakai tabung 3D `PolyMesh` (lebar tetap dunia, bukan stroke GP dengan hardness/cap/miter screen-space) | `core/render-gpu` (shader + pass GP) |
| K-GP2 | **Dots & Squares placement + capsule intersection** — `gpencil_frag.glsl`: `uneven_capsule_intersection`, `point_i_to_local_t`, `local_t_to_point_i` (mode Count/Density/Radius dengan koreksi perspektif `screen_t_to_local_t`), `get_dot_color` (random size/strength/rotation/HSV), `get_rotation` (`STROKE`/`OBJECT`/`FIXED`) | Rumus batas segmen kapsul tak-simetris dan sampling titik dot/square sepanjang kurva 3D terhadap proyeksi kamera | Tidak ada | `core/render-gpu` |
| K-GP3 | **GP 3D Lighting** — `gpencil_frag.glsl`: `gpencil_lighting()` + `gpencil_draw_data.cc`: `gpencil_light_pool_populate` (`AMBIENT`, `SUN`, `POINT`, `SPOT` ellips/cone, `AREA` -> spot 90°, decay $1/d^2$, `light_power_get`) + vertex normal stroke `normalize(cross(cross(T, cam_z), T))` dan normal fill menghadap kamera | Rumus akumulasi pencahayaan multi-lampu pada stroke/fill 2D dalam ruang 3D, normal stroke menghadap kamera, dan flag `use_lights` per layer & objek | `CutoutPart` hanya punya `abs(dot(n, l))` dir-light tunggal dengan kontras `0.95..1.02`; tidak ada dukungan Point/Spot/Ambient/toggle `use_lights` | `core/render-gpu` (+ `core/scene-core` data lampu & flag layer) |
| K-GP4 | **Depth Order 2D vs 3D & Scene Depth Merge** — `gpencil_vert.glsl` + `gpencil_frag.glsl` (`gp_stroke_order3d`, manual test ke `gp_scene_depth_tx`, `gl_FragDepth`) + `gpencil_depth_merge.bsl.hh` (`frag_main`) | Dual depth mode: `2D Layers` (urutan `stroke_id`/`point_id` di dalam objek, lalu diproyeksikan via bidang objek saat merge ke depth scene 3D) vs `3D Location` (depth fragmen 3D asli saling okulasi dengan mesh 3D lain) | `GeoGreasePencil.depth_order_3d` ada sebagai bool di nodes saja; `render-gpu` belum merender GP atau melakukan depth-merge objek GP | `core/render-gpu` + `core/scene-core` |
| K-GP5 | **Multi-curve Fill Grouping, Intersection & Flood-Fill** — `BKE_grease_pencil.hh` (`FillCache`, `TriangleCache` + `intersection_points`), `grease_pencil_fills.cc` (`fill_cache_from_fill_ids`), `sculpt_paint/grease_pencil/fill.cc` (boundary raster + leak-size closing + Delaunay/triangulasi lubang) | Pengelompokan multi-kurva per `fill_id` (pulau + lubang), pemotongan titik temu self-intersecting, dan algoritma flood-fill tertutup celah (`leak_size`) | `triangulate_fill` hanya ear-clipping 1 polyline XY polos (tanpa lubang, tanpa `fill_id`, tanpa perpotongan, tanpa flood-fill); `triangulate_polygon_with_holes_2d` di `core/shaping/curves.rs` belum dipakai GP | `core/geometry/src/grease_pencil/` |
| K-GP6 | **Layer Compositing, Blend Modes & Masking** — `DNA_grease_pencil_types.h` (`GP_LAYER_BLEND_{NONE,HARDLIGHT,ADD,SUBTRACT,MULTIPLY,DIVIDE}`), `gpencil_engine_c.cc` (`draw_mask` / `mask_invert_ps`), `gpencil_layer_blend.bsl.hh`, `gpencil_blend_mode.bsl.hh` (termasuk 2-pass rewrite untuk HardLight/Overlay) | Render per-layer ke color+revealage buffer, render `mask_bits` (+ `mask_invert_bits`), lalu komposit layer dengan 6 blend mode × `layer.opacity` | `GpLayer` hanya punya `opacity` & `hide`; tidak ada `blend_mode`, `masks`, atau komposit framebuffer per-layer | `core/scene-core` + `core/render-gpu` |
| K-GP7 | **Holdout Materials & Revealage Buffer** — `gpencil_frag.glsl` (`GP_STROKE_HOLDOUT | GP_FILL_HOLDOUT`) + `gpencil_vfx.bsl.hh` (`Composite`) | Dual-target alpha/revealage compositing sehingga material holdout melubangi layer/stroke GP di belakangnya secara bersih | Tidak ada | `core/render-gpu` |
| K-GP8 | **Inbetweening / Stroke Interpolation & Sequence** — `sculpt_paint/grease_pencil/interpolate.cc`: `find_frames_interval`, `compute_auto_flip` (`isect_seg_seg_v2` + sudut `15°` + cek dot), `sample_curve_padded`, `interpolate_curves_with_samples` + 12 kurva easing (`Linear`, `Sine`, `Quad`..`Elastic`) + post-smooth + `GREASE_PENCIL_OT_interpolate_sequence` | Pemetaan pasangan kurva antar keyframe, deteksi auto-flip arah stroke, resampling padded ke jumlah titik maksimum, interpolasi seluruh atribut + easing + generasi seluruh rentang sequence | **Tidak ada** — `GpLayer::strokes_at` hanya melakukan *hold* keyframe terakhir | `core/geometry/src/grease_pencil/` + `core/scene-core/src/grease_pencil/` |
| K-GP9 | **3D Canvas Projection & Stabilizer** — `sculpt_paint/grease_pencil/paint.cc` (`DrawingPlacement`, `active_smoothing`), `draw_ops.cc` | Proyeksi pointer 2D layar ke ruang 3D: mode penempatan (`Origin`, `3D Cursor`, `Surface` + offset normal, `Stroke` endpoint/all), bidang kunci (`View`, `Front`, `Side`, `Top`, `Cursor`), dan active smoothing | `GreasePencilEditorPanel.tsx` menulis `co: [p.x, p.y, 0]` 2D datar ke state lokal React tanpa proyeksi kamera 3D atau raycast permukaan | `core/scene-core` + `core/geometry` + `core/studio-host` + `apps/` |
| K-GP10 | **GP Sculpt, Paint & Erase Brushes** — `sculpt_paint/grease_pencil/{sculpt_smooth,sculpt_thickness,sculpt_strength,sculpt_randomize,sculpt_grab,sculpt_push,sculpt_twist,sculpt_pinch,sculpt_clone,tint,vertex_*,weight_*,erase}.cc` | Rumus 9 brush sculpt stroke + vertex color paint (Average/Blur/Replace/Smear) + weight paint (Draw/Blur/Average/Smear) + 4 mode Erase (`HARD`, `SOFT`, `STROKE`, `KEEP_CAPS`) | Tidak ada operasi sculpt/paint/erase khusus GP | `core/geometry/src/grease_pencil/` |
| K-GP11 | **Noise Modifier Deterministic Hash & Bi-normal** — `MOD_grease_pencil_noise.cc` | Hash 2D deterministik (`BLI_hash_int_2d`), perpindahan sepanjang `cross(tangent, curve_plane_normal)`, modulasi terpisah posisi/radius/opacity/UV-rotasi, stepping per `step` frame atau per `keyframe`, plus `Influence` curve | `gp_noise_stroke` saat ini memakai sinus sederhana `(t * 1.7).sin()` pada XYZ tanpa bi-normal, tanpa modulasi radius/opacity/UV, dan tanpa stepping waktu | `core/scene-core/src/grease_pencil/` (+ `core/geometry`) |
| K-GP12 | **Outline Modifier View-Aligned** — `MOD_grease_pencil_outline.cc`: `create_curves_outline`, `reorder_cyclic_curve_points` | Kontur outline terhadap ketebalan stroke di ruang kamera (`viewmat`), `subdiv`, `keep_shape`, serta penyelarasan start-point siklik ke target objek | `gp_outline_stroke` hanya offset normal XY datar `(-dy, dx)` tanpa `viewmat`, `subdiv`, atau reordering | `core/geometry/src/grease_pencil/` + `core/scene-core` |
| K-GP13 | **Build, Time Offset, Envelope, Smooth & Dash Lengkap** — `MOD_grease_pencil_{build,time,envelope,smooth,dash,weight_angle,weight_proximity}.cc` | Build (`Sequential`/`Concurrent`/`Additive`, `Grow`/`Shrink`/`Fade`), Time (`Regular`/`CustomMap`/`Chain`/`Fixed`/`Scale`), Envelope (`DEFORM`/`FILLS`/`SEGMENTS`), Smooth (6 flag channel + `KEEP_SHAPE`/`SMOOTH_ENDS`), Dash (multi-segment + `USE_CYCLIC`), Weight (`INVERT_OUTPUT`/`MULTIPLY_DATA`/`SPACE_LOCAL`) | Baru sebagian fungsi sederhana per stroke di `scene-core/src/grease_pencil/mod.rs` tanpa mode/flag lengkap maupun `Influence` filter | `core/scene-core/src/grease_pencil/` + `core/geometry` |
| K-GP14 | **Line Art Modifier (3D Mesh → 2D Strokes)** — `MOD_lineart.cc` + `editors/grease_pencil/intern/grease_pencil_lineart.cc` | Proyeksi edge mesh 3D dari kamera aktif (Contour, Crease, Material Border, Edge Mark, Mesh Intersection) dengan perhitungan level oklusi (visible vs occluded) ke stroke GP | **Tidak ada** (render outline 3D `NprV3` bekerja di screen-space raster G-buffer, tidak menghasilkan stroke vektor GP yang bisa diedit/dimodifikasi/dianimasikan) | `core/geometry` (proyeksi + oklusi BVH) + `core/scene-core` |
| K-GP15 | **Armature Deform & Layer Bone Parenting (Rigged 2D-in-3D)** — `MOD_grease_pencil_armature.cc` (`BKE_armature_deform_coords_with_curves`) + `DNA_grease_pencil_types.h` (`GreasePencilLayer::parent`, `parsubstr`, `parentinv`) | Deformasi posisi + handle Bezier (`handle_positions_left`/`right`) oleh banyak tulang (multi-bone vertex groups), transform hierarki layer-parent ke bone tertentu (`keep transform` via `parentinv`), dan proyeksi `Rig2D` (`SkinnedMesh2D` CoR/LBS/DualComplex + `ClothGarment2D`) ke ruang 3D | `gp_armature_stroke` hanya menerima **1 matrix** dengan **1 scalar `vertex_group_weight`**; `GpLayer` tidak punya parent/bone; `Rig2D` terisolasi di `core/rigging` | `core/rigging` + `core/scene-core` + `core/render-gpu` |
| K-GP16 | **Shader FX Pipeline (9 VFX)** — `gpencil_shader_fx.cc` + `gpencil_vfx.bsl.hh` | Pipeline ping-pong offscreen color+revealage per objek GP untuk 9 FX: `Blur` (+ DoF CoC mode), `Colorize` (5 mode), `Flip`, `Glow` (threshold + blend), `Pixelize`, `Rim` (mask + offset), `Shadow` (transform + blur + wave), `Swirl`, `Wave` — dengan skala jarak kamera `world_pixel_scale * scale * winmat[1][1] * vp_y / w` | **Tidak ada** (`CompositorStack` di `scene-core` hanya post-process seluruh frame akhir, bukan per-objek GP di ruang 3D dengan skala jarak kamera) | `core/render-gpu` + `core/scene-core` |
| K-GP17 | **Onion Skinning & Keyframe Types** — `DNA_grease_pencil_types.h` (`GreasePencilOnionSkinningSettings`, `eBezTriple_KeyframeType`) | Mode `Absolute`/`Relative`/`Selected`, `num_frames_before`/`after`, `USE_FADE`, `USE_CUSTOM_COLORS`, filter tipe keyframe (`Keyframe`/`Extreme`/`Breakdown`/`Jitter`/`Movehold`), plus skip otomatis saat playback/final render | Tidak ada di datablock `scene-core` maupun `GreasePencilEditorPanel.tsx` | `core/scene-core` + `core/render-gpu` + `apps/` |
| K-GP18 | **Image-to-Stroke Trace & Simplify Alignment** — `sculpt_paint/grease_pencil/trace.cc` + `MOD_grease_pencil_simplify.cc` | Tracing bitmap/image sequence ke stroke vektor (Potrace-style contour + hole detection, mode `Single`/`Sequence`) dan 4 mode Simplify (`Fixed` step $2^k$, `Adaptive` RDP, `Sample` length, `Merge` distance) | `gp_simplify_stroke` baru mendukung Adaptive RDP (`tolerance`); belum ada Fixed/Sample/Merge dalam satu modifier maupun Image Trace | `core/geometry/src/grease_pencil/` + `core/scene-core` |
| K-GP19 | **Kurva Bézier, Catmull-Rom, NURBS & Pen Tool di GP** — `grease_pencil_pen.cc` (`GreasePencilPenToolOperation`) + `grease_pencil_edit.cc` (`set_curve_type`, `convert_curve_type`, `set_handle_type`, `set_curve_resolution`) | Dukungan spline non-poly langsung di stroke GP: tipe `Poly`/`Bezier`/`CatmullRom`/`NURBS`, handle kiri/kanan bertipe `Auto`/`Vector`/`Aligned`/`Free`, evaluasi resolusi adaptif, dan alat Pen Bézier 3D | `GpStroke` di `scene-core` hanya polyline polos; `eval_bezier_3d`/`eval_nurbs_3d` dan `AttributedCurve` baru ada di `core/geometry` | `core/geometry` + `core/scene-core` + `apps/` |
| K-GP20 | **Atribut Titik & Stroke Lengkap (Aspect, UV Rot, Corner, Caps, Draw Time)** — `draw_grease_pencil_lib.glsl`, `grease_pencil_pen.cc`, `grease_pencil_edit.cc` (`set_corner_type`, `caps_set`), `node_geo_grease_pencil_draw_time.cc` | Atribut built-in: `aspect_ratio`, `u_scale`, `rotation` (UV rot), `corner_type` (`Round`/`Bevel`/`Sharp` + `miter_angle`), `start_cap`/`end_cap` (`Round`/`Flat`), `fill_id`, `fill_color`, `fill_opacity`, `hide_stroke`, `.is_fill_guide`, `init_time`/`delta_time` | `GpPoint` hanya punya `co`, `pressure`, `vertex_group_weight`, `color`; `GeoGpStroke` punya `softness`/`fill_color`/`fill_opacity` tapi belum `aspect_ratio`/`u_scale`/`rotation`/`corner_type`/`caps`/`fill_id`/`draw_time` | `core/scene-core` + `core/geometry` |
| K-GP21 | **Stroke Boolean 2D & Carver** — `editors/grease_pencil/intern/grease_pencil_boolean.cc` & `grease_pencil_carver.cc` | Operasi boolean 2D (Union, Difference, Intersection) antar-shape tertutup (`fill_id`) memakai *signed winding number* (`point_in_tri_winding` + `WindingState` odd-even rule) di bidang stroke, plus alat `stroke_carver` | **Tidak ada** (boolean di `core/geometry/src/core/csg/boolean/` hanya untuk `PolyMesh` 3D) | `core/geometry/src/grease_pencil/` |
| K-GP22 | **Stroke Edit Topology, Reproject, Arrange Order & UV Matrix** — `editors/grease_pencil/intern/{grease_pencil_edit,grease_pencil_primitive,grease_pencil_trim,grease_pencil_merge,grease_pencil_join_selection,grease_pencil_layers}.cc` | 6 primitif (`Line`/`Polyline`/`Arc`/`Curve`/`Box`/`Circle`), trim segmen berpotongan (`stroke_trim`), `extrude`/`split`/`merge_by_distance`/`join_fills`/`separate_fills`, urutan tumpuk dalam layer (`stroke_reorder`: Top/Up/Down/Bottom), `reproject` (`Front`/`Side`/`Top`/`View`/`Surface`/`Cursor`), `texture_gradient` (matriks UV fill), `layer_merge` (`Active`/`All`/`Group`) | `core/geometry/src/grease_pencil/mod.rs` hanya punya 7 fungsi utilitas dasar (`stroke_length`, `stroke_bounds`, `simplify`, `smooth`, `resample`, `offset_xy`, `triangulate_fill`) | `core/geometry/src/grease_pencil/` + `core/scene-core` |
| K-GP23 | **Bake 3D Object/Animation → GP Keyframes & Convert Mesh/Curve/Text ↔ GP** — `grease_pencil_bake_animation.cc` & `grease_pencil_edit.cc` | Bake transformasi animasi objek 3D/kamera/empty per `step` frame (atau hanya pada keyframe terpilih) menjadi keyframe stroke GP, serta konversi Mesh/Curve/Text 3D ↔ GP | **Tidak ada** | `core/scene-core` + `core/geometry` |
| K-GP24 | **Animasi F-Curve / Driver untuk Properti Layer, Material, Modifier & FX** — `DNA_grease_pencil_types.h` (`GreasePencil.adt` / `AnimData`) | Evaluasi F-Curve/NLA/Driver atas `layer.{translation,rotation,scale,opacity}`, warna/mix material GP, parameter modifier (mis. `Build`, `Noise`, `Thickness`), dan parameter Shader FX (mis. `Wave.phase`, `Blur.radius`, `Glow`) per frame | `UnifiedScene` baru memiliki `bone_keyframes` dan `material_keyframes` untuk mesh; `core/motion/src/core/timeline/` belum dihubungkan ke properti GP | `core/motion` + `core/scene-core` |
| K-GP25 | **GP Render Pass (`AovChannel::GreasePencil`), Depth Pass Merge & Multi-Frame / Motion Blur** — `gpencil_render.cc` (`remap_depth`, `RE_PASSNAME_GREASE_PENCIL`), `gpencil_depth_merge.bsl.hh` (`frag_main_pass`), `gpencil_engine_c.cc` (`GP_USE_MULTI_FRAME_EDITING`) | Ekstraksi render pass GP terpisah + remap depth scene (`Combined` + `Depth` pass) ke `CompositorStack`/`CompositorGraph`, multi-frame editing dengan falloff temporal, serta motion blur stroke/layer GP pada kamera/objek bergerak | `AovChannel` di `scene-core/src/compositor/mod.rs` baru berisi `{Combined, Depth, Normal, ObjectMask, Specular}`; `render-gpu` belum punya multi-pass AOV GP atau motion blur GP | `core/render-gpu` + `core/scene-core` |
| K-GP26 | **GP SVG/PDF IO (`source/blender/io/grease_pencil/`)** — `grease_pencil_io_import_svg.cc`, `grease_pencil_io_export_svg.cc`, `grease_pencil_io_export_pdf.cc` | Import SVG langsung ke `GreasePencilDatablock` (layer, stroke, fill, material warna) + Export proyeksi kamera 3D→2D ke SVG & PDF multi-halaman/storyboard | `svg_import.rs` di `core/rigging` hanya mengimpor SVG ke `Mesh2D`/`Rig2D`; tidak ada SVG↔GP maupun PDF export | `core/scene-core` + `core/geometry` |
| K-GP27 | **Drawing Guides & Auto-Stroke Tool Flags** — `DNA_scene_types.h`: `GP_Sculpt_Guide` (`Circular`, `Grid`, `Iso`, `Parallel`, `Radial` + ref `Cursor`/`Custom`/`Object`) & `GP_TOOL_FLAG_{AUTOMERGE_STROKE,PAINT_ONBACK,CREATE_WEIGHTS}` | Snapping/constrain gambar mengikuti garis panduan geometris, penggabungan ujung stroke otomatis saat menggambar, menggambar di belakang stroke yang ada (`PAINT_ONBACK`), dan auto-create bone weights saat aktif armature | Tidak ada di `core/scene-core` maupun `GreasePencilEditorPanel.tsx` | `core/geometry/src/grease_pencil/` + `core/scene-core` + `apps/` |
| K-GP28 | **Perceptual Anti-Aliasing & SMAA Resolve** — `gpencil_antialiasing.cc` & `gpencil_antialiasing.bsl.hh` (`accumulation_frag`) | SMAA edge/weight/resolve pass + akumulasi multi-sample dalam ruang perseptual (`log2(color + 0.5)` / `exp2 - 0.5`) agar tepi stroke kontras tinggi tidak bergerigi atau gelap di tepian | `render-gpu` baru memakai MSAA 4× standar tanpa SMAA GP atau akumulasi perseptual | `core/render-gpu` |

### Yang sengaja TIDAK diambil (substrat tetap milik Aetheria)

- Struktur C++ Blender `bke::CurvesGeometry` / `CustomData` / `ImplicitSharingPtr` / `OffsetIndices` dan DNA/RNA C struct — Aetheria tetap menggunakan tipe Rust (`GreasePencilDatablock`, `GeoGreasePencil`, `Rig2D`, `PolyMesh`) dan konvensi `Vec3` f64 di kernel domain.
- Konvensi radius legacy pra-Blender 4.3 (`1 px = 0.001`, `LEGACY_RADIUS_CONVERSION_FACTOR = 1/2000`) — Aetheria langsung mengikuti konvensi GPv3 modern (radius dalam meter world-space, konsisten dengan `docs/ARCHITECTURE.md` §5).
- Backend OpenGL/DRW GLSL (`DRW_render.hh`, `PassSimple`, `MemBlock`) — `core/render-gpu` tetap murni `wgpu` + WGSL dan **pure-leaf** tanpa ketergantungan ke `geometry`/`rigging`/`scene-core`.
- Sistem UI/WM internal Blender desktop (`BKE_crazyspace`, `WM_operator`, `ED_undo`) — `UnifiedScene` + `SceneDepsgraph` tetap menjadi satu-satunya otoritas scene & dirty-tracking di Aetheria.

---

## 2B. Sensus Sub-Katalog Blender GPv3 vs Aetheria

### 1. Sensus Struktur Datablock, Atribut & Animasi (`DNA_grease_pencil_types.h` vs `scene-core/src/grease_pencil/mod.rs`)

- **Blender GPv3:** Pohon hierarki `LayerGroup` + `Layer` (`root_group_ptr`), per-layer `translation`/`rotation`/`scale`, `parent` + `parsubstr` (bone) + `parentinv`, `blend_mode` (6 mode), `opacity`, `masks` (`GreasePencilLayerMask` + `invert`), `viewlayername`, flag `USE_LIGHTS` & `HIDE_ONION_SKINNING`, peta frame dengan **durasi eksplisit** (`GreasePencilFrame::end()`, `GP_FRAME_IMPLICIT_HOLD`, keyframe type `eBezTriple_KeyframeType`), array `drawings` terpisah sehingga banyak frame dapat me-**instance** drawing yang sama (`DrawingReference`), `AnimData *adt` (animasi F-Curve/Driver pada layer, material, modifier, FX), `vertex_group_names` multi-bone, `onion_skinning_settings`, flag `GREASE_PENCIL_STROKE_ORDER_3D`, serta tipe kurva `Poly`/`Bezier`/`CatmullRom`/`NURBS` + atribut built-in titik/kurva (`radius`, `opacity`, `vertex_color`, `fill_color`, `fill_opacity`, `fill_id`, `aspect_ratio`, `u_scale`, `rotation`, `corner_type`, `start_cap`, `end_cap`, `softness`, `hide_stroke`, `init_time`, `delta_time`).
- **Aetheria:** Daftar datar `Vec<GpLayer>` (`name`, `frames: BTreeMap<i32, GpFrame>`, `opacity`, `hide`). Belum ada `LayerGroup`, durasi/`end` frame (selalu hold), sharing drawing instance, transform/parenting layer, blend mode, mask layer, `use_lights`, `depth_order_3d` pada datablock (baru di `GeoGreasePencil`), onion skinning, `AnimData`/F-Curve properti GP, multi-bone vertex groups (`GpPoint` hanya menyimpan satu `vertex_group_weight: f32`), maupun kurva Bézier/atribut corner/cap/aspect/uv_rot/draw_time.

### 2. Sensus 25 GP Modifiers (`source/blender/modifiers/intern/MOD_grease_pencil_*.cc` + `MOD_lineart.cc`)

Blender pada pin `065ab41f` memiliki **25 file modifier GP** (`24 MOD_grease_pencil_*.cc` + `MOD_lineart.cc`; `MOD_grease_pencil_util.cc` adalah helper bersama). Aetheria memiliki 28 fungsi `gp_*` berdiri sendiri di `scene-core/src/grease_pencil/mod.rs` (belum masuk `ModifierStack` non-destruktif per frame dan belum memiliki filter `Influence`: Layer / Material / Vertex Group / Custom Falloff Curve):

| Kelompok | Modifier Blender (`065ab41f`) | Status di Aetheria | Gap spesifik |
|---|---|---|---|
| **Generate / Topology** | `Build`, `Dash`, `Length`, `Lineart`, `Outline`, `Subdiv` | Parsial (5/6 fungsi; `Lineart` **0**) | `Build` kurang mode `Sequential`/`Concurrent`/`Additive` & `Fade`; `Dash` kurang multi-segment & `USE_CYCLIC`; `Outline` tidak view-aligned (`viewmat`); `Lineart` tidak ada |
| **Deform** | `Armature`, `Envelope`, `Hook`, `Lattice`, `Mirror`, `Multiply`, `Noise`, `Offset`, `Shrinkwrap`, `Simplify`, `Smooth`, `Thickness` | Parsial (12/12 punya nama padanan fungsi, beda kedalaman) | `Armature` cuma 1 matrix + 1 weight (tanpa handles/multi-bone); `Envelope` kurang `DEFORM`/`FILLS`/`SEGMENTS`; `Noise` sinus polos bukan bi-normal + step seed; `Simplify` cuma RDP (kurang Fixed/Sample/Merge); `Smooth` tanpa 6 flag channel + `KEEP_SHAPE`/`SMOOTH_ENDS`; `Shrinkwrap` hanya nearest point tanpa normal/project |
| **Color / Time / Weight** | `Color`, `Opacity`, `Texture`, `Tint`, `Time`, `WeightAngle`, `WeightProximity` (+ `Array`) | Parsial (8/8 punya padanan fungsi dasar) | `Time` kurang `CustomMap`/`Chain`/`Fixed`/`Scale`; `WeightAngle`/`WeightProximity` menimpa `pressure`, bukan menulis weight channel dengan `INVERT_OUTPUT`/`MULTIPLY_DATA`/`SPACE_LOCAL`; `Texture` belum terhubung ke `MaterialSystem`/UV |

### 3. Sensus 9 Shader FX (`source/blender/shader_fx/intern/FX_shader_*.cc`)

Blender memiliki **9 efek shader per-objek GP** (`Blur`, `Colorize`, `Flip`, `Glow`, `Pixelize`, `Rim`, `Shadow`, `Swirl`, `Wave`). Aetheria memiliki **0/9** pada level objek GP (`CompositorStack` di `scene-core` hanya bekerja pada buffer akhir seluruh frame, bukan per-objek GP dengan depth/revealage buffer dan skala perspektif kamera).

### 4. Sensus 14 Geometry Nodes GP & Layer (`source/blender/nodes/geometry/nodes/`)

Blender memiliki **14 node GP/Layer** pada pin `065ab41f`; Aetheria memiliki **6 varian** di `core/geometry/src/nodes/graph.rs` (`eval_gp.rs`):
- **Sudah ada (6):** `CurvesToGreasePencil`, `GreasePencilToCurves` (terbatas 1 `stroke_index`), `SetGreasePencilColor`, `SetGreasePencilOpacity`, `SetGreasePencilSoftness`, `SetGreasePencilDepthMode`.
- **Belum ada (8):** `GreasePencilColor` (getter), `GreasePencilOpacity` (getter), `GreasePencilStrokeSoftness` (getter), `GreasePencilStrokeVisibility` (getter/setter), `GreasePencilDrawTime`, `GreasePencilFillId` (getter/setter `fill_id`), `GreasePencilMaterialInfo`, serta `NamedLayerSelection` & `MergeLayers` (karena `GeoGreasePencil` belum memodelkan layer).

### 5. Sensus Operator Editor, Sculpt & Paint (`editors/grease_pencil/intern/` & `editors/sculpt_paint/grease_pencil/`)

- **`editors/grease_pencil/intern/` (26 file, 44+ `GREASE_PENCIL_OT_*` di `edit.cc` + 17 di `layers.cc` + 6 primitif + Pen + Boolean + Carver + Trim + Bake Animation + LineArt):** Aetheria saat ini memiliki **0** operator edit/boolean/carver/trim/pen/primitif/reproject/bake di `core/geometry` atau `scene-core` (selain 7 fungsi utilitas di `geometry/src/grease_pencil/mod.rs` dan panel 2D dasar di `GreasePencilEditorPanel.tsx`).
- **`editors/sculpt_paint/grease_pencil/` (31 file: Draw, 4-mode Erase, Flood-Fill, Trace Image/Sequence, Interpolate/Interpolate Sequence, 9 Sculpt Brushes, Tint, 5 Vertex Paint, 4 Weight Paint):** Aetheria baru memiliki `GreasePencilEditorPanel.tsx` untuk menggambar polyline 2D datar dan menghapus frame aktif; **0/31** kemampuan sculpt, paint, trace, flood-fill, erase stroke/soft, dan interpolate tersedia di `core/geometry`.

### 6. Sensus IO GP (`source/blender/io/grease_pencil/`) & Rigged 2D (`core/rigging/src/*/d2/`)

- **IO GP (`io/grease_pencil/intern/`):** Blender menyediakan `grease_pencil_io_import_svg.cc`, `grease_pencil_io_export_svg.cc`, dan `grease_pencil_io_export_pdf.cc`. Aetheria baru memiliki `svg_import.rs` untuk `Rig2D`/`Mesh2D` (belum untuk `GreasePencilDatablock`, SVG export GP, maupun PDF storyboard export).
- **Rigged 2D (`core/rigging/src/*/d2/`):** Aetheria unggul pada solver mekanik 2D (`Rig2D`, `SkinnedMesh2D` dengan CoR/DualComplex/LBS, `ClothGarment2D` XPBD, `SvgPart`, `Clip2D`, `ik_2bone`/`fabrik`/`ik_sdls`/`path_ik`), tetapi belum memiliki jembatan untuk menempatkan, menyinari, dan merender `Rig2D` tersebut sebagai entitas 2D di dalam adegan 3D (`UnifiedScene` + `render-gpu` + kamera dinamis), serta belum menyatukan deformasi tulang `Rig2D`/`RigSystem` dengan kurva stroke GP.

---

## 1. Penyatuan Datablock GP, Atribut Lengkap, Kurva Bézier & Animasi Properti ke `UnifiedScene` `[A]`

**Gap terverifikasi:** `GreasePencilDatablock` di `core/scene-core/src/grease_pencil/mod.rs` terisolasi dari `UnifiedScene` (`types.rs`, `evaluation.rs`), tidak menyimpan kurva Bézier/Catmull-Rom/NURBS, kekurangan atribut titik/kurva GPv3 (`aspect_ratio`, `u_scale`, `uv_rotation`, `corner_type`, `caps`, `fill_id`, `draw_time`), tidak punya `LayerGroup`/durasi frame/`end()`, dan belum terhubung ke animasi F-Curve/Driver untuk properti layer, material, modifier, dan FX.

**Kebutuhan:**
- Tambahkan entitas Grease Pencil sebagai warga kelas satu di `UnifiedScene` (transform 3D penuh di ruang dunia, `depth_order_3d`, `use_lights`, `onion_skinning_settings`, stack modifier GP, dan stack Shader FX GP).
- Tingkatkan `GreasePencilDatablock` (`scene-core/src/grease_pencil/`):
  - Pohon `LayerGroup` + `Layer`, `layer_merge` (`Active`/`All`/`Group`), durasi frame eksplisit + marker `end()`, referensi `Drawing` bersama antar-keyframe, transform lokal per layer (`translation`/`rotation`/`scale`), `blend_mode`, `masks`, serta tipe keyframe.
  - **Tipe kurva & atribut penuh (K-GP19, K-GP20):** dukung `CurveType` (`Poly`, `Bezier`, `CatmullRom`, `NURBS`) beserta `handles_left`/`handles_right` dan `HandleType` (`Auto`, `Vector`, `Aligned`, `Free`); lengkapi atribut per titik/stroke: `radius` (world-space meter), `opacity`, `color`, `softness`, `aspect_ratio`, `u_scale`, `rotation` (UV rot), `corner_type` (`Round`/`Bevel`/`Sharp` + `miter_angle`), `start_cap`/`end_cap` (`Round`/`Flat`), `fill_id`, `fill_color`, `fill_opacity`, `hide_stroke`, `.is_fill_guide`, `init_time`/`delta_time`.
- **Animasi Properti F-Curve / Driver (K-GP24):** hubungkan evaluator timeline `core/motion/src/core/timeline/` ke `UnifiedScene` untuk menganimasikan `layer.{translation,rotation,scale,opacity}`, warna/mix material GP, parameter modifier GP, dan parameter Shader FX GP per frame.
- Integrasikan evaluasi frame GP ke `SceneDepsgraph` & `DatablockStore` + jembatan dua arah `GreasePencilDatablock` ↔ `GeoGreasePencil` (`core/geometry/src/nodes/`).

**Owner:** `core/scene-core/src/grease_pencil/` + `core/scene-core/src/unified_scene/` (`depsgraph.rs`, `evaluation.rs`) + `core/motion/src/core/timeline/`.
**Gate:** satu scene `UnifiedScene` berisi objek GP multi-layer (campuran kurva `Bezier` + `Poly`, transform layer ber-keyframe F-Curve, parameter FX beranimasi) dievaluasi pada beberapa frame; dirty hash hanya menghitung ulang komponen terdampak; round-trip `.gp.json` & scene utuh.

---

## 2. Pipeline Render GPU 2D-in-3D (`wgpu`): Ekspansi Stroke, Dots/Squares, Fills, AA & Depth Merge `[A]`

**Gap terverifikasi:** `core/render-gpu` tidak memiliki render pass untuk stroke atau fill GP. `DrawKind::CutoutPart(i32)` hanya menggambar mesh bertekstur 2.5D, sedangkan `stroke_fx` memaksa semua stroke diubah menjadi tabung `PolyMesh` 3D (tidak mendukung radius perspektif/screen-space, hardness/softness tepi, miter/bevel/round caps, dots/squares, holdout, atau depth-order 2D-vs-3D per objek).

**Kebutuhan:**
- Tambah `DrawKind::GreasePencil` atau batch khusus `GpDrawBatch` di `core/render-gpu/src/pipeline/` (tetap **pure-leaf**: menerima buffer siap gambar dari `scene-core`, tanpa impor `geometry`/`rigging`).
- **Stroke line shader (K-GP1, K-GP20):** ekspansi segmen dari 4 titik adjasensi (`p0, p1, p2, p3`) di vertex shader WGSL, mendukung ketebalan dunia (`radius` meter × proyeksi kamera), pembatas miter (`ROUND`, `BEVEL`, atau sudut cos `corner_type`), tutup ujung (`ROUND`/`FLAT`), `softness`/`hardness`, dan anti-aliasing sub-piksel (`smoothstep` pada stroke tipis).
- **Dots & Squares mode (K-GP2):** evaluasi kapsul tak-simetris (`uneven_capsule_intersection`) untuk penempatan titik/kotak per `Count`/`Density`/`Radius` dengan rotasi (`Follow Path`/`Object`/`Fixed`), `aspect_ratio`, dan randomisasi deterministik.
- **Fill & Holdout (K-GP5, K-GP7):** render segitiga hasil triangulasi fill di belakang stroke pasangannya (`offset` depth kecil di mode `2D Layers`), serta dukungan target `color + revealage` agar material Holdout melubangi objek GP di belakangnya.
- **Anti-Aliasing SMAA & Perceptual Accumulation (K-GP28):** selain MSAA 4×, tambahkan pass resolve SMAA + akumulasi perseptual `log2(color + 0.5)` (`gpencil_antialiasing.bsl.hh`) untuk garis kontras tinggi.
- **Dual Depth Order & Scene Depth Merge (K-GP4):**
  - Mode `2D Layers` (`depth_order_3d = false`): stroke dan fill diurutkan deterministik oleh urutan layer & indeks stroke di dalam framebuffer objek GP, lalu digabungkan ke `targets.depth_view` milik scene 3D (memakai bidang objek) sambil tetap melakukan *manual depth test* terhadap objek 3D yang berada di depan objek GP.
  - Mode `3D Location` (`depth_order_3d = true`): setiap fragmen memakai `frag_coord.z` 3D asli sehingga stroke GP bisa melingkari dan saling menembus/mengokulasi mesh 3D secara akurat saat kamera bergerak.

**Owner:** `core/render-gpu/src/pipeline/` + `core/render-gpu/src/shaders/` + `core/scene-core/src/bridges/`.
**Gate:** stroke GP (Bezier & Poly) dengan berbagai ketebalan, corner `Round`/`Bevel`/`Sharp`, softness, dan dots dirender mulus pada MSAA 4× tanpa patahan sudut; karakter 3D yang berdiri di antara dua stroke pada mode `3D Location` terokulasi presisi dari segala sudut kamera.

---

## 3. Pencahayaan 3D & Integrasi Kamera Dinamis pada Ilustrasi 2D `[A]`

**Gap terverifikasi:** Pencahayaan pada jalur 2D di `core/render-gpu/src/shaders/toon.wgsl` (`CutoutPart`) hanya memakai `abs(dot(n, l))` dengan modulasi `0.95..1.02` dari satu `light_dir` arah matahari, sedangkan `Backdrop25d` unlit. Tidak ada dukungan lampu Point/Spot/Ambient untuk objek 2D/GP, tidak ada normal per-stroke menghadap kamera, dan tidak ada sinkronisasi `use_lights`.

**Kebutuhan:**
- **Pencahayaan GP multi-lampu (K-GP3):** hubungkan pool lampu aktif di `UnifiedScene`/`NprV3Settings` (Ambient/World + Directional Sun + Point + Spot dengan attenuasi $1/d^2$ dan kerucut spot ellips) ke shader GP di `render-gpu`:
  - Stroke: hitung normal shading menghadap kamera (`B = cross(T, cam_z)`, `N = normalize(cross(B, T))`) sehingga garis 2D bereaksi alami terhadap lampu di ruang 3D saat kamera mengorbit.
  - Fill: gunakan normal bidang stroke/layer (Newell's method, menghadap kamera atau mengikuti orientasi layer 3D).
  - Sediakan pilihan kurva respons cahaya **Lambertian** (setara Blender `gpencil_lighting`) dan **Cel/Toon stepped ramp** (opsional selaras dengan `RenderProfile::NprV3` anime Aetheria).
  - Dukungan flag `use_lights` per **layer** dan per **objek** (mis. layer *ink/lineart* shadeless sementara layer *fill/shading* menerima lampu 3D).
  - Integrasi opsional ke `shadow_map` (objek 2D menerima bayangan dari karakter/bangunan 3D via `sample_shadow_pcf`) serta DoF & atmospheric fog di ruang 3D.
- **Kamera dinamis (`Camera3D` & `ShotSequencer`):**
  - Proyeksi perspektif & ortografis penuh dengan `Camera3D::view_proj(aspect)`.
  - Opsi scaling ketebalan stroke terhadap jarak kamera (world-space perspective *by default* ala GPv3, atau *screen-space constant thickness* opsional untuk lineart konsisten saat zoom).
  - Opsi *billboard / camera-facing* per objek atau per layer di ruang 3D.
- **Paritas CPU Oracle (`core/render-cpu`):** tambahkan representasi stroke/fill GP pada IR `core/render-cpu` agar scene 2D-in-3D juga dapat dirender oleh `JolteonCpu` untuk uji visual oracle dan *offline path-traced* lighting/refleksi.

**Owner:** `core/render-gpu`, `core/render-cpu`, `core/scene-core`.
**Gate:** animasi kamera orbit 360° mengelilingi ilustrasi GP + objek 3D yang disinari lampu Point/Spot bergerak: pencahayaan pada fill & stroke berubah konsisten mengikuti posisi lampu, bayangan jatuh di atas permukaan 2D, dan ketebalan stroke tetap terjaga tanpa flicker depth.

---

## 4. Sistem Material GP, Fill Multi-Kurva (Lubang) & Layer Compositing `[A]`

**Gap terverifikasi:** `GreasePencilDatablock` hanya punya `materials: Vec<String>` tanpa properti shader/tekstur/gradient, `triangulate_fill` di `core/geometry/src/grease_pencil/mod.rs` hanya melakukan ear-clipping 1 polyline XY sederhana tanpa lubang maupun normal bidang 3D, dan `GpLayer` tidak punya `blend_mode` maupun `masks`.

**Kebutuhan:**
- **Definisi `GpMaterialStyle` (`scene-core` + `material`):** pisahkan pengaturan Stroke (`Show`, `Line`/`Dots`/`Squares`, `Solid`/`Texture`, `base_color`, `mix_factor`, `u_scale`, `alignment_mode`, `holdout`) dan Fill (`Show`, `Solid`/`Texture`/`Gradient Linear|Radial`, `fill_color`, `secondary_color`, UV offset/scale/rotation, `holdout`), plus opsi `disable_stencil`/overlap.
- **Triangulasi Fill Multi-Kurva & Lubang (K-GP5):** proyeksikan stroke pada bidang Newell-nya (bukan asumsi XY datar), kelompokkan kurva berdasarkan `fill_id` (pulau dan lubang), potong perpotongan diri, dan hubungkan ke `triangulate_polygon_with_holes_2d` yang **sudah tersedia** di `core/geometry/src/core/shaping/curves.rs`.
- **Layer Blending & Masking (K-GP6):** tambahkan `blend_mode` (`None`, `HardLight` 2-pass, `Add`, `Subtract`, `Multiply`, `Divide`) dan daftar `masks: Vec<GpLayerMask>` (`layer_name`, `invert`, `hide`) pada `GpLayer`, dievaluasi lewat pass framebuffer per-layer di `render-gpu`.

**Owner:** `core/geometry/src/grease_pencil/` (fill triangulation), `core/scene-core/src/grease_pencil/` (material & layer data), `core/render-gpu` (layer blend & mask pass).
**Gate:** satu karakter 2D dengan layer terpisah (`BaseFill`, `MultiplyShadow`, `AddRimGlow`, `LineArt`) + mask pupil mata di dalam sklera terkomposit persis di viewport 3D dengan gradient radial & tekstur kertas.

---

## 5. Animasi Frame-by-Frame: Inbetweening, Sequence, Multi-Frame Edit & Onion Skinning `[A]`/`[B]`

**Gap terverifikasi:** `GpLayer::strokes_at` hanya mendukung evaluasi *hold* keyframe terakhir. Tidak ada kernel inbetweening tunggal maupun *interpolate sequence*, tidak ada multi-frame editing, dan tidak ada konfigurasi/render onion skinning.

**Kebutuhan:**
- **Kernel Inbetweening & Interpolate Sequence (K-GP8 `[B]`):** di `core/geometry/src/grease_pencil/`, implementasikan `interpolate_strokes_between_frames` dan `interpolate_sequence`:
  - Penjodohan pasangan stroke antar-keyframe (`from_drawing` → `to_drawing` berdasarkan urutan indeks atau seleksi).
  - `compute_auto_flip` (uji perpotongan segmen ujung + sudut $15^\circ$ + tanda dot product arah stroke) agar stroke yang digambar berlawanan arah tidak berputar terbalik.
  - `sample_curve_padded` untuk menyamakan jumlah titik ke `max(len_from, len_to)` pada polylines terbuka maupun siklik.
  - Interpolasi posisi, handle Bezier, radius, warna, opacity, softness dengan 12 fungsi easing (`Linear`, `Sine`..`Elastic`, `CustomCurve`) + *post-smooth* + opsi *Interpolate Sequence* (mengisi seluruh frame kosong di antara dua keyframe menjadi breakdown frames).
- **Multi-Frame Editing & Dope Sheet Keyframe Ops (`GP_USE_MULTI_FRAME_EDITING`, `grease_pencil_frames.cc`, K-GP25):** izinkan transformasi, sculpt, dan edit stroke berlaku sekaligus di banyak keyframe terpilih dengan kurva *falloff* temporal, ditambah operasi timeline/dope-sheet GP (`snap_selected_frames` ke frame/detik/marker, `mirror_selected_frames`, `duplicate_selected_frames`, `set_selected_frames_type`).
- **Onion Skinning (K-GP17 `[A]`):** tambahkan `GpOnionSkinningSettings` pada `GreasePencilDatablock` (`mode`: Absolute/Relative/Selected, `num_before`, `num_after`, `use_fade`, `use_custom_colors`, `color_before`, `color_after`, filter `keyframe_type`: `Keyframe`/`Extreme`/`Breakdown`/`Jitter`/`MoveHold`) + pass ghosting transparan di `render-gpu` (otomatis mati saat render final/playback), serta flag additive drawing (*retain last*).

**Owner:** `core/geometry/src/grease_pencil/` (algoritma interpolasi & multi-frame), `core/scene-core/src/grease_pencil/` (keyframe types & onion settings), `core/render-gpu` & `apps/` (ghost overlay).
**Gate:** oracle test `interpolate_sequence` menghasilkan rangkaian breakdown frame mulus tanpa simpul terbalik pada stroke berjumlah titik berbeda; onion skin menampilkan frame sebelum/sesudah dengan fade bertingkat dan mati otomatis saat export video.

---

## 6. Animasi Rigged 2D di Ruang 3D: Jembatan `Rig2D` + Armature GP Multi-Bone `[A]`

**Gap terverifikasi:**
1. `gp_armature_stroke` hanya menerima **1 matriks 4×4** dan **1 skalar `vertex_group_weight: f32`** per `GpPoint`, tanpa multi-bone vertex groups dan tanpa deformasi `handle_positions_left`/`right`.
2. `GpLayer` tidak memiliki parent object/bone (`parent`, `parsubstr`, `parentinv`).
3. `Rig2D`, `SkinnedMesh2D` (CoR/LBS/DualComplex), `ClothGarment2D`, `SvgPart`, dan `Clip2D` di `core/rigging/src/*/d2/` terisolasi dan tidak terhubung ke `UnifiedScene` maupun `render-gpu`.

**Kebutuhan:**
- **Multi-bone Vertex Groups pada GP (K-GP15):** perluas titik GP untuk menyimpan bobot multi-tulang (top-4 `[u16; 4]` + `[f32; 4]` atau tabel `vertex_group_names` + sparse weights), ikut mendeformasi posisi titik **dan** handle kurva Bézier, serta hubungkan evaluator deformasinya ke `core/rigging` (`RigSystem` 3D maupun `Rig2D`) tanpa menduplikasi math LBS/DQS/CoR di `scene-core`.
- **Layer Bone Parenting:** dukung `parent_entity` + `parent_bone` + `parent_inv` pada `GpLayer` agar layer gambar dapat mengikuti transform tulang 2D maupun tulang 3D secara rigid (*keep transform*).
- **Jembatan `Rig2D` → `UnifiedScene` → `render-gpu`:**
  - Izinkan `UnifiedScene` menampung entitas `Rig2D` (hasil dari `SvgPart`, `build_*_2d`, atau gambar GP yang di-skinning sebagai `SkinnedMesh2D` + `ClothGarment2D`) dengan `Transform3D` penuh (posisi, rotasi, skala, opsi *billboard*) di ruang 3D.
  - Evaluasi pose `Rig2D` (`Clip2D` + 2D IK + 2D XPBD cloth + `DrawOrderEvent2D` + `SlotSwap2D`) setiap frame di `UnifiedScene::evaluate_frame`, lalu kirim mesh terdeformasi + outline vektornya ke pipeline render GP/2.5D di `render-gpu` (lengkap dengan pencahayaan 3D & kamera dinamis dari §3).

**Owner:** `core/rigging` (deformasi kurva/mesh 2D & evaluasi `Rig2D`/`Clip2D`), `core/scene-core` (bridging ke `UnifiedScene` & layer parenting), `core/render-gpu` (render terpadu dengan lighting & depth 3D).
**Gate:** satu karakter `Rig2D` (dengan cape XPBD `ClothGarment2D`) + satu karakter GP ber-rigged tulang multi-bone ditempatkan di dalam panggung 3D; karakter berjalan dengan 2-bone IK + kain berkibar + swap draw order, disinari lampu Spot 3D yang bergerak, dan dirender dari kamera tracking dinamis.

---

## 7. Menggambar & Mengedit 2D Langsung di Ruang 3D (Canvas Placement, Pen, Primitives, Boolean/Trim, Sculpt/Paint, Bake) `[A]`/`[C]`

**Gap terverifikasi:** `GreasePencilEditorPanel.tsx` hanya menggambar polyline 2D datar pada `<canvas>` lokal terpisah. Belum ada proyeksi 3D *drawing placement*, Bezier Pen Tool (`grease_pencil_pen.cc`), 6 primitif (`grease_pencil_primitive.cc`), 4 mode Erase (`erase.cc`), Boolean 2D & Carver (`grease_pencil_boolean.cc`, `grease_pencil_carver.cc`), 44 operator edit (`grease_pencil_edit.cc`), boundary flood-fill (`fill.cc`), image tracing (`trace.cc`), bake animation (`grease_pencil_bake_animation.cc`), maupun sculpt/paint GP.

**Kebutuhan:**
- **3D Canvas Projection & Pen/Primitives (K-GP9, K-GP19, K-GP22):**
  - Proyeksi pointer 2D layar → 3D space: mode `Origin`, `3D Cursor`, `Surface` (raycast BVH `PolyMesh` + offset normal), dan `Stroke`; bidang kunci `View`, `Front`, `Side`, `Top`, `Cursor`; *active smoothing* stabilizer + tekanan/tilt pena; **5 mode Drawing Guides (`Circular`, `Grid`, `Iso`, `Parallel`, `Radial` — K-GP27)** serta opsi **`Auto-Merge Stroke`**, **`Draw on Back` (`PAINT_ONBACK`)**, dan **`Auto-Create Weights`**.
  - **Bezier Pen Tool (`grease_pencil_pen.cc`)** + **6 Primitif (`Line`, `Polyline`, `Arc`, `Curve`, `Box`, `Circle`)** langsung di bidang 3D.
  - **4 Mode Erase (`erase.cc`):** `Hard` (potong tepat di radius penghapus), `Soft` (kurangi opacity/radius bertahap), `Stroke` (hapus seluruh stroke tersentuh), dan `KeepCaps`.
- **Boolean 2D, Trim, Topology & Reproject (K-GP21, K-GP22):**
  - **Stroke Boolean & Carver:** Union, Difference, Intersection antar-stroke tertutup (`fill_id`) memakai winding number + odd-even rule (`grease_pencil_boolean.cc`), plus cutter interaktif (`grease_pencil_carver.cc`).
  - **Trim & Edit Kurva:** `stroke_trim` (potong segmen berpotongan), `extrude`, `split`, `merge_by_distance`, `clean_loose`, `join_fills`/`separate_fills`, `cyclical_set`, `switch_direction`, `set_start_point`, **`stroke_reorder` (urutan tumpuk depan/belakang di dalam layer)**, **`reproject` (`Front`/`Side`/`Top`/`View`/`Surface`/`Cursor`)**, serta `texture_gradient` (transform matriks UV fill per stroke).
- **Sculpt & Paint GP Deklaratif (K-GP10):** 9 sculpt brush modes (`Smooth`, `Thickness`, `Strength`, `Randomize`, `Grab`, `Push`, `Twist`, `Pinch`, `Clone`), Vertex Color Paint (`Average`, `Blur`, `Replace`, `Smear`), dan Weight Paint (`Draw`, `Blur`, `Average`, `Smear`).
- **Boundary Flood-Fill, Image Trace & Bake 3D→GP (K-GP5, K-GP18, K-GP23):**
  - Flood-fill area tertutup dengan *leak closing* (`fill.cc`) menghasilkan stroke fill ber-`fill_id`.
  - Trace bitmap/image sequence (`trace.cc`, `Single`/`Sequence`) menjadi stroke GP.
  - **Bake 3D Object/Animation → GP (`grease_pencil_bake_animation.cc`)** & **Convert Mesh/Curve/Text ↔ GP**.
- **Integrasi Viewport 3D Studio `[C]`:** hubungkan tool gambar/pen/boolean/sculpt GP langsung ke viewport 3D via `core/studio-host`, dan sambungkan `GreasePencilEditorPanel.tsx` (layer/dope-sheet/onion-skin/material inspector) ke `UnifiedScene`.

**Owner:** `core/geometry/src/grease_pencil/` (algoritma proyeksi/boolean/trim/sculpt/fill/trace), `core/scene-core` (state, bake, transaksi), `core/studio-host` + `apps/` (tool viewport & inspector).
**Gate:** stroke dapat digambar di mode `View` & `Surface` di atas mesh 3D, dipotong dengan Boolean Difference & Trim, diatur urutannya via `stroke_reorder`, di-flood-fill dengan celah kecil tertutup, serta bake animasi rotasi objek 3D menjadi keyframe GP.

---

## 8. Paritas 25 GP Modifiers, Line Art 3D→2D & 14 GP Geometry Nodes `[A]`/`[B]`

**Gap terverifikasi:** Fungsi `gp_*` di `scene-core` tidak terorganisir sebagai stack modifier dengan filter `Influence`, beberapa modifier memiliki celah mode/algoritma besar dibanding Blender (`Noise`, `Outline`, `Build`, `Time`, `Simplify`, `Smooth`, `Envelope`, `Dash`, `Shrinkwrap`, `Weight*`), `Line Art` belum ada, dan baru 6 dari 14 GP GeoNodes yang ada di `core/geometry/src/nodes/`.

**Kebutuhan:**
- **Arsitektur `GpModifierStack` & `GpInfluence`:** setiap modifier mendukung filter `layer_name` (invert), `material_index` (invert), `vertex_group` (invert), dan `custom_falloff_curve`.
- **Penyelarasan Modifier Kunci (K-GP11, K-GP12, K-GP13, K-GP18):**
  - `Noise`: hash 2D deterministik, arah bi-normal, modulasi independen posisi/radius/opacity/UV, `step`/per-keyframe seed.
  - `Outline`: kontur menghadap `viewmat` kamera aktif + `subdiv` + `keep_shape` + `reorder_cyclic`.
  - `Build` & `Time`: `Sequential`/`Concurrent`/`Additive`/`Fade` pada `Build`; `Regular`/`CustomMap`/`Chain`/`Fixed`/`Scale` pada `Time`.
  - `Envelope` (`DEFORM`/`FILLS`/`SEGMENTS`), `Smooth` (6 flag channel + `KEEP_SHAPE`/`SMOOTH_ENDS`), `Dash` (multi-segment + `USE_CYCLIC`), `Simplify` (`Fixed`/`Adaptive`/`Sample`/`Merge`), `Shrinkwrap` (normal/project modes).
  - `WeightAngle` & `WeightProximity`: menulis ke weight channel/vertex group target dengan `INVERT_OUTPUT`/`MULTIPLY_DATA`/`SPACE_LOCAL` (bukan menimpa `pressure` secara destruktif).
- **Line Art Modifier (K-GP14 `[B]`):** proyeksi edge mesh 3D (`Contour`, `Crease`, `Material Border`, `Edge Mark`, `Mesh Intersection`) relatif terhadap `Camera3D` aktif dengan uji oklusi BVH menjadi layer stroke GP dinamis.
- **Kelengkapan 14 GP Geometry Nodes:** lengkapi 8 node yang belum ada (`GreasePencilColor`, `GreasePencilOpacity`, `GreasePencilStrokeSoftness`, `GreasePencilStrokeVisibility`, `GreasePencilDrawTime`, `GreasePencilFillId`, `GreasePencilMaterialInfo`, serta `NamedLayerSelection` & `MergeLayers`), dan perluas `GeoGreasePencil` agar membawa layer, `fill_id`, dan tipe kurva.

**Owner:** `core/geometry/src/{grease_pencil,nodes}/`, `core/scene-core/src/grease_pencil/`.
**Gate:** mesh 3D dengan `LineArt` + `Noise` + `Smooth` menghasilkan garis tepi vektor GP yang mengikuti kamera bergerak tanpa garis tersembunyi yang bocor; semua 14 GP GeoNodes lulus unit test & round-trip.

---

## 9. Efek Visual GP per-Objek (9 Shader FX), GP Compositor Pass & Motion Blur `[A]`

**Gap terverifikasi:** `core/render-gpu` dan `core/scene-core` tidak memiliki 9 Shader FX per-objek GP (`FX_shader_*.cc`), belum memisahkan render pass GP di `CompositorStack` (`AovChannel` di `scene-core/src/compositor/mod.rs` belum memiliki `GreasePencil`), dan belum memiliki motion blur khusus untuk stroke/layer GP.

**Kebutuhan:**
- **9 Shader FX per-objek GP (K-GP16):** tambah pass ping-pong framebuffer (`color + revealage`) per objek GP di `core/render-gpu`: `Blur` (+ DoF CoC mode), `Colorize` (5 mode), `Flip`, `Glow` (threshold + `Glow Under`), `Pixelize`, `Rim` (offset + mask warna), `Shadow` (offset/rotasi/skala pivot + blur + wave), `Swirl`, dan `Wave`, dengan radius terskala jarak kamera (`world_pixel_scale * scale * winmat[1][1] * vp_y / w`).
- **GP Render Pass & Depth Merge ke Compositor (K-GP25):** tambah varian `AovChannel::GreasePencil` di `core/scene-core/src/compositor/` dan ekspor pass warna + depth ter-remap (`remap_depth` / `frag_main_pass`) dari `render-gpu` agar `CompositorStack`/`CompositorGraph` dapat memproses GP terpisah dari render 3D (glare, color balance, DoF pasca-render).
- **Motion Blur GP:** dukung akumulasi sub-frame atau velocity buffer untuk objek/layer GP dan `Rig2D` saat kamera atau karakter bergerak cepat.

**Owner:** `core/scene-core/src/{grease_pencil,compositor}/`, `core/render-gpu`.
**Gate:** objek GP dengan FX `Shadow` + `Glow` dirender dari dua jarak kamera berbeda dengan skala FX konsisten; pass `AovChannel::GreasePencil` terpisah bersih di `CompositorGraph` tanpa merusak tepi anti-aliasing di atas render 3D.

---

## 10. Integrasi Agent / LLM & Export Produksi `[A]`

**Gap terverifikasi:** `core/llm-runtime/src/` dan grammar `.gbnf` belum memiliki tool atau kontrak IR untuk membuat/mengedit `GreasePencilDatablock` maupun `Rig2D`-in-3D (`AnimeStroke`/`SlashArc` hanya membangun mesh tabung 3D statis).

**Kebutuhan:**
- Tambahkan kontrak deklaratif & tool di `core/llm-runtime` (mis. `gp_create`, `gp_add_strokes`, `gp_bezier_pen`, `gp_boolean`, `gp_interpolate`, `gp_set_material`, `gp_add_modifier`, `gp_add_fx`, `gp_bake_object`, serta `rig2d_place_in_3d`) dengan validasi deterministik `[CHECK]` di `scene-core`.
- **Export:**
  - Video MP4/AAC (`video_export.rs`) & sequence PNG/EXR otomatis menyertakan layer GP, FX, pass compositor, & `Rig2D`.
  - Export **SVG & PDF** terproyeksi dari kamera aktif (`grease_pencil_io_export_svg.cc`, `grease_pencil_io_export_pdf.cc`, K-GP26), ditambah **Import SVG langsung ke `GreasePencilDatablock`** (`grease_pencil_io_import_svg.cc`) melengkapi `SvgPart` milik `Rig2D`.
  - Export **glTF / `.glb`**: *bake* frame aktif atau sequence GP ke mesh/ribbon atau curve primitives saat export `.glb`, serta simpan `.gp.json` sebagai aset sumber non-destruktif.

**Owner:** `core/llm-runtime/src/tool/`, `core/scene-core/src/unified_scene/export.rs`.
**Gate:** prompt agen membuat adegan hibrid (karakter 2D GP Bézier + karakter `Rig2D` + properti 3D + lampu bergerak + kamera pan) → ter-render menjadi video MP4 dengan pencahayaan, FX, dan compositor pass utuh.

---

## 11. Urutan Pengerjaan yang Disarankan

| Fase | Isi | Nilai |
|---|---|---|
| **A — Fondasi Hidup di 3D** | §1 Penyatuan `GreasePencilDatablock` (atribut lengkap, kurva Bézier/Poly, F-Curve properti) ke `UnifiedScene`/Depsgraph + §2 GPU Stroke/Fill/DepthMerge + §3 Pencahayaan 3D & Kamera Dinamis | Mengubah GP dari file mati menjadi objek 2D nyata di ruang 3D yang bisa disinari & direkam kamera |
| **B — Material, Layer & Rigged 2D-in-3D** | §4 `GpMaterialStyle`, Fill berlubang (`fill_id`), Layer Blend/Mask + §6 Multi-bone Armature GP (termasuk handles), Layer Parenting & Jembatan `Rig2D` ke `UnifiedScene`/`render-gpu` | Membuka produksi animasi 2D penuh (cutout/rigged 2D maupun vektor GP ber-tulang) di dalam dunia 3D |
| **C — Frame-by-Frame, Edit & Interaksi 3D** | §5 Inbetweening + `InterpolateSequence` + Multi-Frame + Onion Skinning + §7 3D Placement, Pen Bézier, 6 Primitif, 4 Erase, Boolean 2D/Carver, Trim/Reorder/Reproject, Flood-Fill, Trace, Sculpt/Paint GP, Bake 3D→GP, Viewport Studio wiring | Menutup seluruh kebutuhan gambar, edit vektor, dan animasi frame-by-frame langsung di ruang 3D |
| **D — Katalog Penuh, Line Art, FX, Compositor & LLM** | §8 25 Modifiers + `LineArt` 3D→2D + 14 GP GeoNodes + §9 9 Shader FX + `AovChannel::GreasePencil` + Motion Blur + §10 Tool Agent/LLM & Export SVG/GLB | Paritas 0-gap untuk produksi anime hybrid 2D+3D setara Blender |

---

## 12. Non-Goals (sengaja tidak dikejar)

- **Porting teks kode GPL Blender:** seluruh algoritma ditulis ulang secara idiomatik di crate owner Aetheria (`AGENTS.md`).
- **Mengganti jalur 3D anime `NprV3` yang sudah ada:** Grease Pencil melengkapi produksi 2D-in-3D & hybrid 2D+3D, bukan menghapus renderer 3D toon/MToon atau `stroke_fx` tubular.
- **Menduplikasi domain math di `render-gpu` atau `apps/`:** triangulasi fill, boolean 2D, interpolasi kurva, line-art BVH, dan deformasi tulang `Rig2D` tetap hidup di `core/geometry` & `core/rigging`; `render-gpu` tetap *pure-leaf* dan React UI hanya menampilkan & mengirim perintah ke `studio-host`.
- **Reproduksi pixel-for-pixel UI desktop Blender:** perilaku backend (penempatan 3D, pen/boolean, onion skin, layer blend, brush falloff) dikejar setara `[A]`/`[B]`; tata letak tombol mengikuti konvensi Studio Aetheria.

---

## 13. Cara Verifikasi Berlaku untuk Semua Item

Per item:
1. **Oracle & unit test domain:** bandingkan hasil numerik/geometris (posisi titik & handle hasil interpolasi/boolean, jumlah/area segitiga fill berlubang, bobot deformasi tulang, arah normal pencahayaan, parameter modifier & F-Curve) terhadap kasus uji acuan dari kernel Blender pin `065ab41f`.
2. **Visual & 3D integration test:** render multi-sudut (`front`, `orbit 45°`, `orbit 135°`) dengan kombinasi lampu Point/Spot/Sun + objek 3D pengokulasi + kamera bergerak untuk memastikan depth merge, alpha/revealage holdout, compositor AOV pass, dan skala stroke/FX bebas flicker.
3. **Gate Rust & Workspace (sesuai `AGENTS.md` §2):**
   - Per iterasi: `cargo check -p <crate> --tests` dan `cargo test -p <crate>`.
   - Sebelum gate penuh: `cargo check --workspace --tests`.
   - Akhir rangkaian pada tree beku: `npm run test:fast` 1× + uji visual regresi terkait.
