# Laporan Status Paritas Blender — Grease Pencil (Section 2)

Tanggal mulai: 2026-12-13 · Pin Blender: `065ab41fcccc5451775000235a745af0d48f4cb2`
Dokumen spesifikasi: `DOKUMENTASI-GREASE-PENCIL-2D-3D-SETARA-BLENDER.md`
(Bagian II.1, kernel K-GP1–K-GP28). Indeks domain + aturan kerja:
`LAPORAN-STATUS-PARITAS.md`.

Owner utama: `core/scene-core/src/grease_pencil/` (datablock) +
`core/geometry/src/grease_pencil/` (algoritma stroke) + `core/render-gpu`
(shader/pass GP pure-leaf) + `core/rigging` (Rig2D) + `core/motion`
(F-Curve properti) + `core/llm-runtime` (tool) + `apps/` (panel Studio).
Fase eksekusi per §11 dokumen spesifikasi: A (fondasi hidup di 3D) → B
(material, layer & rigged 2D) → C (frame-by-frame, edit & interaksi 3D) →
D (katalog penuh, LineArt, FX, compositor & LLM).

Pola kerja (keputusan pemilik, sama seperti Compositing): satu
kernel/sub-langkah = satu commit terverifikasi → push `origin/main`.
Gate per push = test fokus modul kernel; test crate penuh di akhir tiap
fase; `test:fast` 1× di akhir kampanye. Kegagalan baseline yang
memblokir gate diperbaiki minimal di ownernya (tanpa melemahkan test)
dan dicatat di laporan ini.

Sebelum kampanye ini, Section 2 hanya dicatat menumpang di
`LAPORAN-STATUS-PARITAS-GEOMETRY.md` (K-GP8 inbetweening + K-GP18
simplify modes + `GpLayer::strokes_at_interpolated` selesai di sisi
geometri/datablock). Laporan ini memisahkannya menjadi domain sendiri
sesuai konvensi indeks.

## Sudah selesai (per kernel — satu commit terverifikasi per area)

| Kernel | Isi | Commit |
|---|---|---|
| (pra-kampanye) K-GP8 + K-GP18 | Inbetweening + interpolate sequence di `core/geometry/src/grease_pencil/interpolate.rs` (auto-flip, padded resampling, 11 famili easing); Simplify 4 mode (`Fixed`/`Adaptive`/`Sample`/`Merge`) di `geometry::grease_pencil::simplify_stroke_mode`; jembatan datablock `GpLayer::strokes_at_interpolated` di scene-core | lihat `LAPORAN-STATUS-PARITAS-GEOMETRY.md` |
| K-GP20.1 atribut stroke | `GpStroke` di `scene-core/src/grease_pencil/mod.rs` diperluas (semua `#[serde(default)]`, JSON lama tetap terbaca): enum `GpCurveType` (Poly/Bezier/CatmullRom/Nurbs), `GpCornerType` (Round/Bevel/Sharp), `GpCapType` (Round/Flat); field `miter_angle_deg` (default 180 = tak pernah break; semantik presisi dikonsumsi K-GP1), `fill_id` (default −1), `fill_color`/`fill_opacity` (default putih/1.0), `softness`, `hide_stroke`, `is_fill_guide`, `init_time`/`delta_time`. `impl Default for GpStroke`; semua literal konstruksi (`strokes_at_interpolated`, simplify/dash/trim/subdivide/smooth) kini meneruskan atribut sumber via `..stroke.clone()`. Deviasi v1: `fill_id` level-stroke (Blender per-point); pengelompokan multi-kurva tak berubah karena stroke se-id tetap satu grup | push ini |
| K-GP20.2 atribut point | `GpPoint` diperluas (semua `#[serde(default)]`): `handle_left`/`handle_right` (`Option<[f32;3]>`), `radius` (0 = unset; `effective_radius()` fallback ke `pressure` agar data lama identik), `aspect_ratio`/`u_scale` (default 1.0), `uv_rotation`; `impl Default for GpPoint`; interpolasi dash/subdivide/smooth/trim meneruskan field baru (`lerp_gp_opt3`); jembatan inbetweening kini memetakan handles geometry→datablock. Deviasi: handle tak lengkap (salah satu ujung `None`) → hasil interpolasi `None` | push ini |
| K-GP19 evaluasi kurva | File baru `core/geometry/src/grease_pencil/curve_eval.rs`: `evaluate_curve_samples` (Bezier kubik per-segmen via handles, Catmull-Rom uniform, NURBS via evaluator clamped Cox-de Boor existing `eval_nurbs_3d`; `Poly` identitas; cyclic wrap untuk Bezier/CR) + `GpCurveKind`/`GpCurveSample{point,segment}`. Jembatan scene-core `GpStroke::evaluated_points(resolution)`: sampel mewarisi atribut titik-awal segmennya, sampel terakhir mewarisi titik kontrol terakhir. Deviasi: NURBS selalu open (cyclic wrap menyusul), tanpa weights/knots per-point (datablock belum membawanya), atribusi segmen NURBS proporsional | push ini |
| K-GP-A3 wiring `UnifiedScene` | `UnifiedScene` memegang `grease_pencil_datablocks: BTreeMap<String, GreasePencilDatablock>`; API `register_grease_pencil` / `grease_pencil_datablock` / `remove_grease_pencil` (registrasi menandai pose revision dirty); `EvaluatedSceneFrame` memegang `gp_strokes: Vec<EvaluatedGpStroke>` (`EvaluatedGpStroke{datablock, layer_index, stroke}`); frame waktu → GP frame `round(time_s * GP_DEFAULT_FPS=24)`; `evaluate_grease_pencil_at_frame` interpolasi keyframe → sampling kurva (`evaluated_points(4)`) per layer/stroke; layer `hide` dan view-layer tanpa render mengurangi/menyisakan GP. Deviasi: fps hard-coded 24 (scene belum punya fps field) |
| K-GP24 layer properties (A4a) | `GpLayerProps` (translation `[f32;3]`, rotation_deg, scale `[f32;3]`, opacity) + `GpFrame.props` (`#[serde(default)]`, JSON lama tetap terbaca); `GpLayer::set_layer_props(frame, props)`; `GpLayer::layer_props_at(frame)`: exact keyframe, lerp linear antara frame beruntun, hold dari keyframe terdekat; `EvaluatedGpStroke` kini memegang `props` terisi dari layer di `evaluate_grease_pencil_at_frame`. Deviasi: `layer.opacity` hanya dipakai bila layer belum punya keyframe props |
| K-GP24 material override (A4b) | `GpLayer.material: Option<String>` (`#[serde(default)]`); `EvaluatedGpStroke.material: Option<String>` — layer override menang, tanpa override material di-resolve dari `datablock.materials[stroke.material_index]`. Deviasi: blend dua material per point/frame belum diimplementasikan (v1 override tunggal) |
| K-GP24 parameter overrides (A4c) | `UnifiedScene.gp_parameter_overrides: BTreeMap<String, (Vec<ScalarKeyframe>, FcurveSpec)>` + API `set_gp_parameter(path, keyframes)`; `EvaluatedSceneFrame.gp_parameters: BTreeMap<String, f64>` di-resolve per `time_s` via `motion::interpolate_keyframes_scalar_ex`. Deviasi: path abstrak (contoh `modifier:...` / `fx:...` belum diklasifikasi ke struktur modifier/FX khusus) |
| K-GP1 stroke expansion (A5a, inti) | Modul baru `core/render-gpu/src/pipeline/gp_strokes.rs` (port Blender 5.1.0 `draw_grease_pencil_lib.glsl`): decode packed point-data (`gp_decode_aspect/uvrot/hardness/miter_limit`, bit layout sama), oracle CPU `gp_hardness_mask` + `gp_segment_mask` (round/bevel/miter dari 4 titik adjasensi) + `gp_thickness_modulate`; builder segmen `gp_stroke_segments` (144 B/instance, adjacency open/cyclic, single-point degenerate untuk dot); WGSL `GP_STROKE_WGSL` (vertex expansion quad per segmen incl. jalur dot/square alignment, fragment mask analitik + AA tipis `smoothstep(thickness.y)`). Deviasi: material flag terpotong ke subset stroke (tanpa tekstur/lighting — K-GP3/K-GP5 menyusul); pipeline draw belum dihubungkan (A5b) |
| K-GP1 stroke expansion (A5b, pipeline) | Pass GP terintegrasi di `GbufferPipeline` mengikuti pola curves K-REN19: field `gp_stroke_pipeline/bgl/uniform_buf/sets`, pembuatan pipeline premultiplied-alpha di `gbuffer_pass/pipeline.rs`, draw setelah curves di `render.rs` (uniform `view_proj` sesi + `Camera3D::proj_11` sebagai `winmat[1][1]`, model identity — transform per-set dibake bridge), API `RigRenderer::{upload,remove}_gp_strokes` + `gp_stroke_count`. Deviasi: belum ada depth test scene (K-GP4 menyusul); model per-set identity |
| K-GP1 bridge scene-core (A5c) | `gp_pack_point_data` (port persis `pack_rotation_aspect_hardness_miter` Blender: aspect 9b, rot cos 9b+sign, hardness `1-softness` 8b, miter 6b dgn sentinel ROUND=0/BEVEL=π) + `gp_stroke_to_render_points` (transform layer scale→rotZ→translasi di ruang datablock, lalu Z-up→Y-up `(x,z,-y)`; diameter `2*effective_radius` bertanda end-cap, strength bertanda start-cap, alpha × opacity layer) + `evaluated_gp_segments`; `UnifiedScene::render_frame_rgba` meng-upload ke `RigRenderer` (key tetap, upload kosong membersihkan). Deviasi: strength per-point selalu magnitud 1 (atribut opacity point belum ada di datablock); skala thickness memakai rata-rata scale x/y layer |
| K-GP2 dots & squares | Builder `gp_dot_segments` (satu instance per point, adjacency tetangga untuk sumbu STROKE; flags alignment+dot/square) di render-gpu; datablock `GpStroke.alignment` (`Line`/`Stroke`/`Object`/`Fixed`) + `dots: bool` (serde default); bridge memilih dot builder untuk mode non-Line dan untuk stroke 1-point (FIXED dot, sesuai upstream). Deviasi: penempatan 1 quad per control point (perilaku GPv3); mode sampling legacy Count/Density sepanjang kurva (`uneven_capsule_intersection` dkk. dari shader GPencil lama) tidak ditemukan di source Blender 5.1.0 dan tidak diporting |
| K-GP7 holdout & revealage | Stroke normal kini dirender ke target akumulasi GP dan holdout ke target reveal terpisah (`GbufferTargets.gp_tex/reveal_tex` output-res), lalu pass composite premultiplied `(1-reveal)` di atas frame resolved — arsitektur sama dengan upstream. Segment berflag `GP_STROKE_HOLDOUT` dipisah saat upload; shader cabang `params.w` menulis alpha reveal. Datablock `GpStroke.holdout` (serde default). Deviasi: compositing terjadi di dalam frame yang sama (upstream memakai revealage di compositor untuk film/transparansi akhir) |
| K-GP4 depth merge | Mode 3D-location per segmen (flag `GP_STROKE_ORDER3D`, datablock `GpStroke.depth_order_3d`): fragment menguji manual `frag_depth > texture(gp_scene_depth_tx)` lalu discard (port `gpencil_frag.glsl`); depth_tex kini TEXTURE_BINDING + sampler nearest khusus. Mode 2D (default) menggambar atas scene. Deviasi: di mode 2D urutan overlap dalam satu stroke ditentukan urutan gambar (upstream menulis depth eksplisit per stroke/point ke buffer GP) |
| K-GP3 GP lighting | Port `gpencil_lighting()` + pool upstream: storage buffer 16 light (sentinel `-1`), spot ellipse/blend + cone mask, decay `1/d²` non-sun, Lambert dengan normal stroke `cross(cross(T,cam_back),T)` (dot = billboard right), faktor daya upstream (`1/π` sun, `1/4π²` point/spot, `1/4π` area). Builder CPU `GpLight::{ambient,sun,point,spot}` + `gp_lights_from_settings` (IBL ambient + sun + extra lights; area→spot 90°). Flag segment `GP_STROKE_USE_LIGHTS` (datablock `GpStroke.use_lights`); tanpa flag = shadeless. Deviasi: pool dibatasi 16 (upstream 128); tidak ada light linking per objek |
| K-GP5 fill grouping (A6a, geometry) | File baru `core/geometry/src/grease_pencil/fill.rs`: `triangulate_fill_groups` mengelompokkan kurva per `fill_id` (negatif = singleton), memproyeksikan ke bidang Newell grup, menentukan pulau/lubang dari kedalaman kontainment, dan mentriangulasi dengan `triangulate_polygon_with_holes_2d` existing (orientasi ulang CCW/CW). Deviasi: pemotongan titik-temu self-intersecting dan flood-fill `leak_size` (alat paint) belum diporting |
| K-GP5 fill render (A6b) | Pipeline fill di render-gpu (`GP_FILL_WGSL`: soup segitiga, lighting pool sama, depth test opsional per-fill, holdout→reveal) digambar di bawah stroke ke target akumulasi; bridge `evaluated_gp_fill_vertices` (stroke cyclic + `fill_opacity>0`, guide ikut membentuk grup tapi tak digambar sebagai stroke; warna dari stroke pertama grup). Deviasi: warna/flags fill diambil dari stroke pertama per grup |
| B1 `GpMaterialStyle` | Struct style per nama material di datablock (`material_styles`, serde default): `show_stroke`/`show_fill`, `stroke_color`, `fill_color`, `fill_opacity`, `vertex_color_mix`. Bridge mencampur warna material di bawah warna per-point (`mix = point_alpha * vertex_color_mix`, alpha material × point × layer) dan menghormati show flags untuk stroke & fill. Deviasi: mode tekstur/gradient material belum ada (solid saja); style gabungan antar-datablock memakai yang pertama |
| K-GP6 blend mode (B2a) | `GpLayer.blend_mode` (`None`/`Add`/`Subtract`/`Multiply`/`Divide`/`HardLight`) terbawa ke `EvaluatedGpStroke` dan di-upload per-layer (`RigRenderer::upload_gp_layer`); render-gpu kini mengomposit per layer (akumulasi → salin dst → operasi blend di shader terhadap salinan frame, replace blending). Reveal holdout tetap global lintas layer (pre-pass). Deviasi: mask layer menyusul di B2b; slot blend maks 64 layer |
| K-GP6 layer mask (B2b) | `GpLayer.masks` (`GpLayerMask{layer_name,invert,hide}`); evaluasi mempertahankan layer tersembunyi yang direferensikan sebagai sumber mask (`layer_visible=false`, mask `hide` juga menandai tak terlihat); render-gpu me-render sumber mask ke target mask per layer terpakai dan composite mengalikan alpha akumulasi dengan alpha mask (atau inversnya). Deviasi: hanya mask pertama per layer yang dievaluasi; sumber mask di-render ulang per layer pemakai |
| K-GP15 multi-bone + parenting (B3) | `deform_points_lbs` baru di owner rigging (`bind/cor.rs`, dipakai ulang oleh `deform_lbs`); datablock menyimpan top-4 `bone_indices`/`bone_weights` per point + tabel `bone_names`, helper `with_bone_weights`; `gp_armature_stroke_multibone` mendeform titik + handle Bezier. `GreasePencilDatablock.armature_entity` mengaktifkan deformasi dari pose rig scene saat evaluasi; `GpLayer.parent_bone`/`parent_inv` menempelkan layer ke tulang. Deviasi: parenting memakai `skin_mat(bone)*parent_inv` (aproksimasi keep-transform v1); bobot tidak terbawa jembatan inbetweening geometry |
| B4 jembatan Rig2D | `bridges/rig2d_bridge.rs`: `Rig2dPlacement` (Rig2D + FK root/joint values + `Rig2dTransform3D` SRT/billboard + warna) di `UnifiedScene.rig2d_placements`; evaluasi per render memakai FK + deformasi skinned mesh owner rigging lalu digambar sebagai mesh pipeline standar (lighting/depth gratis). Deviasi: pose dievaluasi saat export (belum masuk `EvaluatedSceneFrame`); cloth 2D XPBD & IK solvers belum terhubung |
| K-GP17 onion skinning (C1) | `GpOnionSettings` per datablock (mode Absolute/Relative/Selected, jumlah/step, fade, warna kustom, set frame terpilih); `evaluate_onion_skin_at_frame` menghasilkan ghost dengan fade per langkah per sisi (`0.5^rank`) dan arah before/after; bridge menerapkan fade alpha + tint; export mengupload grup ghost di bawah frame kini dengan blend Normal. Ghost hanya masuk frame bila `UnifiedScene.gp_onion_preview` (default mati — export final bersih). Deviasi: tint memakai mix `(1-fade)*0.7` (aproksimasi v1) |
| K-GP9 canvas placement + primitif (C2) | `core/geometry/src/grease_pencil/canvas.rs`: proyeksi ray pointer ke bidang `View`/`Front`/`Side`/`Top`/`Cursor` (mode Origin/Cursor), raycast permukaan brute-force segitiga (+offset normal), mode Stroke (jarak ray-segmen dalam toleransi); generator primitif Line/Arc/Circle/Box + pen Bezier via evaluator K-GP19. Wrapper scene-core `gp_canvas_point_for_camera` dari `Camera3D` + NDC. Deviasi: raycast permukaan O(n) tanpa BVH; guides/stabilizer pena (K-GP27) menyusul |
| C3 erase 4 mode | `core/geometry/src/grease_pencil/erase.rs`: Hard/KeepCaps memotong segmen pada batas bola penghapus (interval kuadratik, atribusi terlerp di titik potong, stroke terbelah), Soft memudarkan radius+alpha per titik (smoothstep setengah radius), Stroke menghapus stroke tersentuh. Wrapper datablock `gp_erase_datablock_stroke` + `GpLayer::erase_at` (KeepCaps memaksa cap Round di ujung belahan). Deviasi: bobot tulang tidak terbawa ke potongan hasil erase |
| C4 sculpt & vertex paint | `core/geometry/src/grease_pencil/sculpt.rs`: 9 brush modes (Smooth/Thickness/Strength/Randomize ber-hash deterministik/Grab/Push/Pinch/Twist sumbu/Clone offset) dengan falloff radial smoothstep + 4 mode vertex paint (Average/Blur/Replace/Smear). Wrapper datablock `gp_sculpt_datablock_stroke`/`gp_vertex_paint_datablock_stroke` + `GpLayer::sculpt_at` (Clone menambahkan stroke baru). Deviasi: falloff kurva kustom Blender tidak diteruskan (smoothstep saja) |
| C5 trim/reorder/reproject (K-GP22 subset) | `gp_reproject_points` (ortogonal per bidang) + `gp_reproject_points_surface` (titik terdekat pada segitiga, Ericson) di geometry canvas; ops datablock `gp_stroke_trim` (potong di perpotongan diri pertama), `gp_stroke_reorder`, `gp_stroke_reverse`, `gp_stroke_set_start_point`, `gp_stroke_split`, `gp_stroke_clean_loose`, `gp_merge_strokes_by_distance`, `gp_stroke_reproject`. Deviasi: extrude/join_fills/separate_fills belum diporting |
| K-GP21 boolean & carver (C6) | `core/geometry/src/grease_pencil/boolean.rs`: loop tertutup diproyeksikan ke bidang Newell, ring dipecah di semua perpotongan proper, sub-segmen diklasifikasi per midpoint (inside/outside) dan disaring per operasi (Union/Intersection/Difference/Xor, bagian dalam terbalik untuk lubang), lalu dijahit menjadi loop hasil. Carver = Difference. Wrapper datablock `gp_boolean_datablock_strokes`. Deviasi: loop diasumsikan sebidang; tepi kolinear tumpang-tindih tidak dipecah |
| K-GP25 multi-frame ops (C7) | `GpFrame.frame_type` (`Keyframe`/`Extreme`/`Breakdown`/`Jitter`/`MoveHold`, serde default) + ops layer `duplicate_frames` (lewati slot terisi), `mirror_frames` (x→−x + handle), `snap_frames` (ke kelipatan step terdekat), `set_frames_type`, `delete_frames`. Deviasi: falloff temporal kustom untuk transform/sculpt multi-frame belum diporting (ops bersifat per-frame diskrit) |
| C8 flood-fill & trace | `core/geometry/src/grease_pencil/flood.rs`: flood-fill raster dengan barrier `leak_size` (BFS + boundary stitching directed edges) dan marching-squares tracing (kasus saddle memakai nilai tengah sel, titik tepi ter-cache per edge). Wrapper datablock `gp_flood_fill_datablock_stroke` (bidang Newell grup, lift balik ke 3D) + `gp_trace_image_datablock_strokes`. Deviasi: flood-fill bekerja pada proyeksi bidang Newell grup (bukan raster kamera per-piksel upstream) |
| K-GP23 bake & convert (C9) | `gp_bake_transform_animation` (matriks per frame kolom-mayor → keyframe baru, titik+handle), `gp_convert_points_to_stroke`, dan `gp_convert_mesh_to_strokes` via `gp_mesh_boundary_loops` geometry (directed edges tanpa rantai balik, dijahit jadi loop). Deviasi: konversi teks tidak ada (tidak ada substrat geometri teks); bake kamera/empty mengikuti jalur matriks yang sama |
| K-GP27 guides (C10) | `core/geometry/src/grease_pencil/guides.rs`: snap 2D Circular/Grid/Iso/Parallel/Radial; settings datablock `GpGuidesSettings` + `snap_point` (bidang XY, z dipertahankan). Deviasi: wiring viewport Studio (panel TS) belum dikerjakan — fungsi murni tersedia untuk konsum UI |
| D1 `GpModifierStack` + Influence | Stack terurut per datablock membungkus operasi `gp_*` existing (Simplify/Thickness/Dash/Subdivide/Smooth/Envelope/Noise/LengthTrim/Build sekuensial/TimeOffset frame-shift) dengan `GpInfluence` (enabled, faktor blend, filter layer/material/vertex-group + invert). Evaluasi menerapkan stack di ruang objek sebelum armature; hasil di-blend ke stroke asal menurut influence bila jumlah titik sama. Deviasi: alignment algoritma modifier kunci menyusul di D2–D4 |
| D2 alignment Noise/Outline/Build | Noise v2: hash nilai 2D deterministik per posisi terkuantisasi, displace sepanjang bi-normal bidang stroke, kanal radius/opacity independen (`radius_strength`/`opacity_strength`). Outline aligned: loop tertutup offset sepanjang normal bidang layar `cross(tangent, view_dir)` dengan clamp sudut tajam saat keep_shape. Build: mode Sequential (arc-length)/Concurrent (per-indeks)/Additive (tumbuh dari kedua ujung)/Fade (alpha+pressure). Deviasi: arah view outline dari field modifier (default front), bukan kamera evaluasi |
| K-GP14 LineArt (D5) | `gp_lineart_strokes`: klasifikasi edge per kategori (contour siluet menghadap kamera, crease sudut antar-normal > ambang, material border, tag face `lineart`), oklusi raycast dari mata kamera melawan mesh sendiri, lalu penjahitan segmen menjadi polyline stroke. Deviasi: edge Mesh Intersection tidak dihitung; oklusi brute-force per segitiga (tanpa BVH) |
| D6 GP GeoNodes lengkap (14/14) | Field getter baru DrawTime/FillId/StrokeVisibility/MaterialIndex (konteks + expr); node setter Visibility/FillId/DrawTime; `NamedLayerSelection` (filter per `stroke.layer`), `MergeLayers`, `GreasePencilMaterialInfo` (output `material:<index>` — graph GP tanpa tabel material); `GreasePencilToCurves.all_strokes`. `GeoGpStroke` kini membawa fill_id/draw_times/visible/layer. Deviasi: MaterialInfo hanya membawa indeks (nama datablock tidak ada di ruang graph) |
| D8 AOV + motion blur (K-GP25 render) | `AovChannel::GreasePencil` (+ nama pass `GreasePencil`); `UnifiedScene::render_gp_aov_rgba` merender hanya akumulasi GP premultiplied di atas transparan (upload GP diekstrak ke helper bersama). Motion blur datablock (`GpMotionBlurSettings`): evaluasi GP mensampling jendela shutter (equal weight via `EvaluatedGpStroke.alpha_scale`, diterapkan bridge stroke+fill). Deviasi: bobot shutter seragam (tanpa kurva shutter kustom); sampling frame integer terdekat |
| D10 IO SVG/PDF/GLB (K-GP26) | Modul baru `core/scene-core/src/grease_pencil/io.rs`: export SVG per frame (path stroke + fill, viewBox dari bounds, Y terbalik), import SVG (parser path M/L/H/V/C/Z abs+rel + polyline/polygon, style dari atribut), export PDF minimal (content stream vektor + xref), export GLB (LINES per stroke, POSITION Y-up + COLOR_0 + indices u32). Deviasi: lebar stroke SVG memakai radius rata-rata stroke; PDF tanpa kompresi stream |
| D9 tool LLM `grease_pencil` | Grup tool baru di `core/llm-runtime/src/tool/grease_pencil/` (definition/dispatch/tests) terdaftar di katalog + dispatcher `tool/mod.rs`: aksi describe/create/evaluate/export_svg/export_pdf/export_glb/import_svg atas file `.gp.json` workspace (path guard), validasi datablock via serde scene-core. `GpPoint.pressure`/`vertexGroupWeight` kini serde-default agar JSON ringkas dari LLM valid. Deviasi: tool bekerja pada file datablock (tidak ada handle scene hidup di dispatch — registrasi scene tetap via API scene-core) |
| D3 alignment Envelope/Smooth/Dash/Simplify/Shrinkwrap/Weight | Simplify memakai `simplify_stroke_mode` geometry (Fixed/Sample/Merge/Adaptive, atribusi via kecocokan/lerp busur); Envelope v2 (flag deform/segments; fills mengikuti titik terdeformasi); Smooth v2 (Laplacian per kanal posisi/radius/warna + keep_shape/smooth_ends); Dash cyclic walker mandiri (pola berlanjut mengelilingi loop, dash wrap tergabung siklik); Shrinkwrap mode NearestSurface/NearestVertex (target entitas scene, dievaluasi di evaluation); WeightAngle/WeightProximity menulis kanal bobot tulang (bukan pressure) dengan invert/multiply. Deviasi: flag `fills` Envelope disimpan tapi deformasi fill mengikuti titik (tidak ada skala fill terpisah) |
| D7 Shader FX 9 efek (K-GP16) | Modul baru `core/scene-core/src/grease_pencil/fx.rs`: stack per-datablock (`shader_fx`) Blur/Colorize/Flip/Glow/Pixelize/Rim/Shadow/Swirl/Wave sebagai transformasi stroke-space di jembatan evaluasi (Glow/Shadow menghasilkan underlay sebelum stroke sumber). Deviasi: upstream menerapkan FX di ruang gambar atas buffer akumulasi; blur/glow adalah aproksimasi geometris |
| D4 mode Time | `GpModifier::TimeOffset` kini membawa mode `Regular`/`Fixed`/`Scale`/`CustomMap`/`Chain` + `mapped_frame(frame)` yang menerapkan entri berurutan; evaluasi memakai frame hasil mapping untuk sampling stroke & props |
| K-GP28 perceptual supersample | Target akumulasi GP + reveal kini 2× resolusi output; composite menurunkannya dengan rata-rata 4 subpiksel di ruang perseptual (port `colorspace_scene_to_perceptual`/`_to_scene`: `log2(c+0.5)`/`exp2(c)-0.5`, alpha linier) — matematika sama dengan accumulation shader upstream. Deviasi: tahap SMAA luma 3-pass upstream (edge/weight/resolve + search/area textures) tidak diporting; tepi GP di-antialias oleh supersampling 2× ini di atas SSAA medoid scene yang sudah ada |

## Rencana fase (per §11 spesifikasi, dipecah per sub-langkah terverifikasi)

- **Fase A — Fondasi Hidup di 3D:** K-GP20.1 atribut stroke (selesai di
  atas) → K-GP20.2 atribut point (handles, aspect/u_scale/uv_rotation,
  radius) → K-GP19 evaluasi tipe kurva → wiring `UnifiedScene`
  (datablock → depsgraph/evaluasi) → K-GP24 F-Curve properti layer →
  K-GP1 stroke expansion GPU → K-GP2 dots/squares → K-GP5 render fill +
  K-GP7 holdout → K-GP4 depth merge → K-GP3 lighting → K-GP28 SMAA.
  **Selesai** (A1a–A5c, A4a–c, K-GP1–5, K-GP7, K-GP28 ter-commit di branch).
- **Fase B — Material, Layer & Rigged 2D:** `GpMaterialStyle` → triangulasi
  fill (selesai A6a) → layer blend/mask (K-GP6) → vertex-group multi-bone +
  armature (K-GP15) → layer parenting → jembatan `Rig2D` → `UnifiedScene`.
  **Selesai** (B1, B2a/b, B3, B4 ter-commit di branch).
- **Fase C — Frame-by-Frame, Edit & Interaksi 3D:** onion skinning
  (K-GP17) → multi-frame ops (K-GP25 edit) → canvas placement (K-GP9) →
  pen/primitif (K-GP19-alat/K-GP22) → erase → boolean/carver (K-GP21) →
  trim/reorder/reproject (K-GP22) → sculpt/paint (K-GP10) →
  flood-fill/trace (K-GP5/K-GP18) → bake 3D→GP (K-GP23) → guides/flags
  (K-GP27) → wiring viewport Studio.
  **Selesai di kernel** (C1–C10 ter-commit; wiring viewport Studio/TS
  ditunda sebagai deviasi terdokumentasi).
- **Fase D — Katalog Penuh:** `GpModifierStack` + Influence → alignment
  Noise (K-GP11)/Outline (K-GP12)/Build·Time·Envelope·Smooth·Dash·Weight
  (K-GP13) → LineArt (K-GP14) → 14 GP GeoNodes → 9 Shader FX (K-GP16) →
  `AovChannel::GreasePencil` + motion blur (K-GP25 render) → tool LLM →
  IO SVG/PDF/GLB (K-GP26).

## Deviasi yang disengaja & terdokumentasi di kode

- K-GP20.1: `fill_id` disimpan di level stroke, bukan per-point seperti
  `CurvesGeometry` Blender; `miter_angle_deg` default 180° (tak pernah
  break) sampai K-GP1 menetapkan semantik threshold-nya.

## Verifikasi

- K-GP20.1: `cargo test -p scene-core --lib grease_pencil` → 10 passed
  (2 oracle baru: default atribut + pelestarian oleh simplify/dash +
  round-trip datablock; JSON lama pre-K-GP20 → default). Build dingin
  pertama di worktree `gp-campaign` (isolasi dari build agent lain di
  tree utama).
- K-GP20.2: `cargo test -p scene-core --lib grease_pencil` → 12 passed
  (2 oracle baru: default point + `effective_radius` + JSON point lama;
  lerp radius/aspect/u_scale/uv_rotation/handles di subdivide).
- K-GP19: `cargo test -p geometry --lib grease_pencil` → 16 passed
  (5 oracle curve_eval baru: identitas Poly, midpoint Bezier analitis
  (1, 1.5), wrap cyclic, midpoint Catmull-Rom (1.5, 1.125), endpoint
  clamped NURBS + midpoint (2, 1.5)); `cargo test -p scene-core --lib
  grease_pencil` → 13 passed (bridge `evaluated_points`: midpoint
  analitis + pewarisan atribut segmen, endpoint eksak).
- K-GP-A3: `cargo test -p scene-core --test geometry_parity_e2e
  grease_pencil_registers_and_evaluates_through_unified_scene` → 1 passed
  (registrasi/deregistrasi datablock, interpolasi frame 1↔11 pada frame
  6 → y=1.0, Bezier sampled resolution 4 → 5 sample dengan midpoint
  (1, 1.5, 0), layer `hide` menyumbang tidak ada, frame tanpa
  registrasi → `gp_strokes` kosong).
- K-GP24 (A4b): e2e `grease_pencil_registers_and_evaluates_through_unified_scene`
  → 1 passed (layer material override "ink2" menang untuk ink; layer tanpa
  override → material dari `datablock.materials[stroke.material_index]`
  ("pencil" untuk line)).
- K-GP24 (A4a): `cargo test -p scene-core --lib grease_pencil` → 14
  passed (1 oracle baru: `layer_props_keyframe_interpolation` —
  lerp translation y, scale, rotation dan opacity antara frame 1↔11
  pada frame 6; exact/hold/bare layer); `cargo test -p scene-core
  --test geometry_parity_e2e grease_pencil_registers_and_evaluates_through_unified_scene`
  → 1 passed (ink layer props interpolated t=0.5 → translation y=2.0,
  opacity=0.5).
- K-GP24 (A4c): `cargo test -p scene-core --test geometry_parity_e2e
  gp_parameter_overrides_resolve_per_frame` → 1 passed (parameter `build`
  keyframe 1.0→0.0 pada t=0..10, frame t=5 → 0.5).
- K-GP1 (A5a inti): `cargo test -p render-gpu --lib gp_strokes` → 6 passed
  (decode packed bit-exact, hardness mask hard/soft, segment mask round +
  miter-vs-bevel di sudut siku, thickness modulate identity/scale,
  builder open/cyclic/single 144 B, WGSL lolos validasi Naga).
- K-GP1 (A5b pipeline): `cargo test -p render-gpu --lib
  kgp1_gp_strokes_paint_over_frame_and_remove_cleanly` → 1 passed (stroke
  hijau mengecat piksel tengah sphere; removal memulihkan frame baseline
  persis).
- K-GP1 (A5c bridge): `cargo test -p scene-core --lib grease_pencil` →
  16 passed (2 oracle baru: `gp_pack_point_data_matches_blender_layout`,
  `gp_bridge_converts_datablock_point_to_render_point`); `cargo test -p
  scene-core --test geometry_parity_e2e
  gp_strokes_paint_through_unified_scene_render` → 1 passed (datablock
  ter-registrasi mengecat tengah frame lewat `render_frame_rgba`;
  deregistrasi memulihkan baseline persis).
- K-GP2: `cargo test -p render-gpu --lib gp_strokes` → 8 passed (1 oracle
  builder baru `gp_dot_segments_per_point_flags_and_adjacency`);
  `cargo test -p render-gpu --lib
  kgp2_gp_dots_and_squares_masks_paint_centre` → 1 passed (dot bulat
  mengecat tengah, tidak mencapai diagonal jauh; square mengecat
  diagonal; removal memulihkan baseline); `cargo test -p scene-core
  --lib grease_pencil` → 17 passed (bridge dots per-point + fallback
  single-point).
- K-GP7: `cargo test -p render-gpu --lib
  kgp7_gp_holdout_erases_gp_behind_it` → 1 passed (holdout vertikal
  menghapus stroke normal di tengah kembali ke baseline persis;
  holdout saja tidak mengubah scene); `cargo test -p scene-core --lib
  grease_pencil` → 18 passed (flag bridge holdout); `cargo test -p
  render-gpu --lib gp_strokes` → 8 passed (WGSL composite tervalidasi
  Naga; test K-GP1 tetap hijau di arsitektur accumulation baru).
- K-GP4: `cargo test -p render-gpu --lib
  kgp4_gp_depth_merge_occludes_behind_sphere` → 1 passed (stroke di
  belakang sphere: mode 2D mengecat, mode 3D terokulasi persis ke
  baseline; stroke di depan tetap mengecat); `cargo test -p scene-core
  --lib grease_pencil` → 19 passed (flag bridge `depth_order_3d`).
- K-GP3: `cargo test -p render-gpu --lib
  kgp3_gp_lighting_front_point_brightens_lit_stroke` → 1 passed (stroke
  tak-lit identik dengan/tanpa pool; lit dengan point light depan jauh
  lebih terang daripada belakang-lit); `cargo test -p render-gpu --lib
  gp_strokes` → 9 passed (oracle builder pool + sentinel + validasi
  Naga WGSL lighting).
- K-GP5 (A6a geometry): `cargo test -p geometry --lib grease_pencil` →
  20 passed (4 oracle baru fill: annulus area 16−4=12, grouping
  per-id/singleton, bidang miring Newell area √2, input degenerate).
- K-GP5 (A6b render+bridge): `cargo test -p render-gpu --lib
  kgp5_gp_fill_annulus_paints_ring_not_centre` → 1 passed (ring annulus
  terpaint merah, tengah lubang persis baseline, removal pulihkan
  baseline); `cargo test -p scene-core --lib grease_pencil` → 20 passed
  (bridge fill vertices: 6 soup verts persegi, alpha 0.4, mapping Y-up);
  e2e GP lama tetap hijau (2 passed + paint-through 1 passed).
- K-GP28: `cargo test -p render-gpu --lib
  kgp28_gp_supersample_covers_thin_diagonal` → 1 passed (garis diagonal
  tipis ~2px tercover ≥4/5 probe); `cargo test -p render-gpu --lib kgp`
  → 7 passed (semua kernel GP GPU Fase A tetap hijau di target 2×);
  `cargo test -p render-gpu --lib gp_strokes` → 10 passed (oracle
  perseptual roundtrip).
- B1: `cargo test -p scene-core --lib grease_pencil` → 21 passed (1 oracle
  baru `gp_material_style_blends_and_hides`: mix warna (0.5,0,0.5),
  alpha 0.25, show_stroke=false mengosongkan segmen, JSON lama tanpa
  `materialStyles` tetap terbaca).
- K-GP6 (B2a): `cargo test -p render-gpu --lib
  kgp6_gp_layer_blend_modes_composite_per_layer` → 1 passed (Normal
  mengecat, Multiply meruntuhkan kanal merah 29→3, Subtract
  menurunkan hijau, Divide meledakkan merah); `cargo test -p
  render-gpu --lib kgp` → 8 passed (semua kernel GP tetap hijau,
  termasuk holdout global); `cargo test -p scene-core --lib
  grease_pencil` → 21 passed; e2e paint-through tetap 1 passed.
- K-GP6 (B2b mask): `cargo test -p render-gpu --lib
  kgp6_gp_layer_mask_clips_to_mask_alpha` → 1 passed (layer hijau
  terlihat di dalam pita mask horizontal, terpotong persis ke baseline
  di luar pita); `cargo test -p scene-core --test geometry_parity_e2e
  gp_layer_mask_evaluates_hidden_source_and_ref` → 1 passed (layer
  pupil tersembunyi tetap terevaluasi sebagai sumber mask tak-terlihat,
  ref mask + invert terbawa ke stroke ink).
- K-GP15 (B3): `cargo test -p rigging --lib
  deform_points_lbs_blends_and_passes_unweighted_through` → 1 passed;
  `cargo test -p scene-core --lib grease_pencil` → 22 passed (blend
  multi-bone titik+handle, titik tak-terbobot tetap);
  `cargo test -p scene-core --test geometry_parity_e2e
  gp_armature_evaluation_deforms_by_bone_poses` → 1 passed (titik
  terbobot dan layer terparenting sama-sama bergeser +2x oleh pose).
- B4 (Rig2D bridge): `cargo test -p scene-core --lib rig2d_bridge` → 2
  passed (deformasi FK + transform, basis billboard menghadap kamera);
  `cargo test -p scene-core --test geometry_parity_e2e
  rig2d_placement_paints_through_unified_scene_render` → 1 passed (quad
  Rig2D merah mengecat tengah frame lewat `render_frame_rgba`).
- K-GP17 (C1): `cargo test -p scene-core --test geometry_parity_e2e
  gp_onion_skin_evaluates_ghost_frames_with_fade` → 1 passed (frame 4:
  before frame2 fade .5, frame0 fade .25, after fade .5; nonaktif →
  kosong); lib grease_pencil 22 passed; paint-through tetap hijau.
- K-GP9 (C2): `cargo test -p geometry --lib grease_pencil` → 23 passed
  (3 oracle baru canvas: proyeksi bidang Top/Cursor + miss paralel,
  permukaan+offset & stroke toleransi, primitif arc/circle/box/pen
  midpoint analitis); scene-core lib grease_pencil 22 passed (wrapper
  kamera terkompilasi).
- C3 erase: `cargo test -p geometry --lib grease_pencil` → 26 passed
  (3 oracle baru: hard split di x=±1, soft radius/alpha→0 di pusat,
  stroke-mode hapus tersentuh); `cargo test -p scene-core --lib
  grease_pencil` → 23 passed (split layer + KeepCaps Round + hapus total).
- C4 sculpt/paint: `cargo test -p geometry --lib grease_pencil` → 29
  passed (3 oracle baru: smooth/grab/pinch/thickness, twist+randomize
  deterministik, vertex paint replace/blur); `cargo test -p scene-core
  --lib grease_pencil` → 24 passed (grab layer + clone append).
- C5 trim/edit ops: `cargo test -p geometry --lib grease_pencil` → 30
  passed (reproject bidang Top/Front + permukaan); `cargo test -p
  scene-core --lib grease_pencil` → 25 passed (trim bowtie di (1,1),
  reorder/split/reverse/set-start/clean/merge/reproject).
- K-GP21 (C6): `cargo test -p geometry --lib grease_pencil` → 32 passed
  (2 oracle baru boolean: persegi tumpang-tindih union 7 / interseksi 1 /
  diff 3 / xor 6 / carver, disjoint + contained hole); `cargo test -p
  scene-core --lib grease_pencil` → 26 passed (wrapper union area 7).
- K-GP25 (C7): `cargo test -p scene-core --lib grease_pencil` → 27 passed
  (duplicate/mirror/snap/type/delete multi-frame).
- C8 flood/trace: `cargo test -p geometry --lib grease_pencil` → 34 passed
  (2 oracle baru: area boundary flood-fill ≈4 raster, contour trace blob
  3×3); `cargo test -p scene-core --lib grease_pencil` → 28 passed
  (wrapper flood loop siklik + trace stroke ter-skala).
- K-GP23 (C9): `cargo test -p geometry --lib grease_pencil` → 35 passed
  (boundary loop quad terbuka; box tertutup kosong); `cargo test -p
  scene-core --lib grease_pencil` → 29 passed (bake translasi frame
  1/5 + convert mesh quad menjadi stroke siklik).
- K-GP27 (C10): `cargo test -p geometry --lib grease_pencil` → 36 passed
  (oracle snap grid/circular/parallel/iso/radial); `cargo test -p
  scene-core --lib grease_pencil` → 30 passed (wrapper XY snap + z tetap).
- D1 modifier stack: `cargo test -p scene-core --lib grease_pencil` →
  31 passed (1 oracle baru: filter layer ink vs sketch, blend influence
  0.5 = pressure 0.625, TimeOffset hanya yang enabled, Build per frame).
- D2 alignment: `cargo test -p scene-core --lib grease_pencil` → 32 passed
  (1 oracle baru: noise deterministik dua kanal, outline loop 2n titik
  offset ±0.2, Build Fade alpha 0.5 / Concurrent 2 titik / Additive).
- D3 alignment lanjutan: `cargo test -p scene-core --lib grease_pencil`
  → 33 passed (1 oracle baru: envelope segments-only, smooth v2
  position-only, dash cyclic wrap tergabung, weight-angle ke kanal).
- D4 mode Time: `cargo test -p scene-core --lib grease_pencil` → 34 passed
  (1 oracle baru: Scale 3→6, Fixed →7, CustomMap lookup + clamp).
- D7 Shader FX: `cargo test -p scene-core --lib grease_pencil` → 36 passed
  (1 oracle baru fx: wave sin(π/2)·0.5, flip X, pixelize snap 0.6,
  shadow underlay offset+alpha, glow underlay warna).
- K-GP14 (D5): `cargo test -p scene-core --lib grease_pencil` → 35 passed
  (1 oracle baru: box menghasilkan stroke pada permukaan; dua quad
  beda material hanya menghasilkan edge bersama x=1).
- D6 GeoNodes: `cargo test -p geometry --lib grease_sdf` → 4 passed
  (1 oracle baru: fill_id=5, draw_times per titik, visibility off,
  merge+layer selection, material info, all-strokes curve 6 titik).
- D8 AOV+MB: `cargo test -p scene-core --test geometry_parity_e2e
  gp_aov_and_motion_blur_evaluate` → 1 passed (AOV opaque hijau di
  tengah, transparan di sudut; shutter frame 0+2 alpha 0.5); lib
  grease_pencil 36 passed; paint-through lama tetap hijau.
- D10 IO: `cargo test -p scene-core --lib grease_pencil` → 38 passed
  (2 oracle baru io: SVG roundtrip export→import, PDF header/xref +
  GLB magic/version/length valid).
- D9 LLM tool: `cargo test -p llm-runtime --lib grease_pencil` → 1 passed
  (create→evaluate→export_svg→import_svg roundtrip via file workspace,
  definisi tool bernama `grease_pencil`).
- Pasca-Batch A (`b5b6527b`): `gp_parameter_overrides` terhubung ke jalur
  `fx:<db>/<idx>/<field>` di CPU stroke & GPU image-space `gp_shader_fx_to_gpu`;
  `scene-core --lib` **220 passed, 0 failed**, `geometry --lib` **458 passed (1 ignored)**,
  `render-cpu --lib` **46 passed**, `render-gpu --lib` **64 passed**.
