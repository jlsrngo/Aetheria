# LAPORAN-STATUS-PARITAS-SHADING.md — Section 5 (Shading/Texturing/UV, K-MAT1–K-MAT20)

Acuan: Blender @ `065ab41fcccc5451775000235a745af0d48f4cb2`; rumus diambil dari
sumber upstream per kernel (fetch `raw.githubusercontent.com`), diimplementasikan
idiomatis di Rust pada crate pemiliknya. Deviasi dicatat eksplisit per kernel.

| Kernel | Isi | Commit |
|---|---|---|
| K-MAT1 (sebagian) | `UnwrapOptions` (seams manual `BTreeSet<(usize,usize)>` yang tidak pernah diseberangi segmentasi/absorpsi chart, `pinned_verts`, `correct_aspect`+`image_aspect`, `fill_holes`, `use_subsurf_data`, `minimize_stretch_iterations`) + `unwrap_with_options`; pin pengguna menjadi jangkar LSCM (`PVERT_PIN`) dan ditahan di ARAP; **minimize-stretch persis Blender** `p_chart_stretch_minimize` (Sander tensor `sqrt(0.5(a+c))`, penalti flipped `1e8*(1+Σedge)`, trusted radius = mean incident UV edge/2, binary search 20 iter, revert bila tak membaik) di `uv/minimize.rs`; aspect pasca-pack `u *= aspect_y` persis `uv_parametrizer_pack`. Belum: solver ABF++ (angle-based flattening), SLIM library (`WITH_UV_SLIM`), `fill_holes` (chart belum tentu disk), `use_subsurf_data` (kontur subdivision), live unwrap | push ini |

| K-MAT2 (sebagian) | 7 proyeksi di `uv/projections.rs`: **Cube** (`axis_dominant` + `0.5+(co-loc)/cube_size` persis `uvedit_unwrap_cube_project`, mirror-fix winding ala `uv_map_mirror`, shelf-pack islands), **Smart UV** (grup normal `calculate_project_normals`: threshold half-cos, blend area_weight persis, face ke grup dot-terbaik, proyeksi axis-dominant, pack margin), **Cylinder/Sphere** (`map_to_tube`/`map_to_sphere` `math_geom.cc` persis incl. pole rule `u=0.5`, branch continuity `ceil(branch-0.5-u)` tak menyeberangi seam, fit bounds), **Project from View** (perspektif/ortho basis kamera + clip), **Follow Active Quads** (propagasi strip LengthAverage/Length/Even — deviasi: file operator upstream tak terlokalisasi di pin via raw path, perilaku diimplementasikan dari semantik operator Blender), **Lightmap Pack** (delegasi pipeline LSCM+pack), **Reset** (nol-kan UV). Belum: pole fan correction penuh, island_offset multi-UDIM di sphere/cylinder, pack exact-shape (K-MAT3) | push ini |

| K-MAT4 (sebagian) | Multi-UV layers di `PolyMesh`: `uv_layers: BTreeMap<String, Vec<Vec<[f32;2]>>>` + `active_uv_layer` (serde default, kompatibel), `Face::uvs` tetap alias layer aktif; API `create/set_active/store/remove/rename_uv_layer` dengan validasi `[CHECK]`; **UDIM** `udim_tile_of_uv` = `1001+floor(u)+floor(v)*10` + `udim_tile_origin` + `udim_tiles_used`; **`transfer_uv_layout`** (topologi sama: copy langsung dari layer mana pun; beda topologi: nearest-surface barycentric via `MeshBvh` dari UV aktif sumber). Belum: transfer dari layer non-aktif lintas topologi (butuh [CHECK] saat ini), UDIM tile management di paint (K-MAT7) | push ini |

| K-MAT6+K-MAT7 (sebagian material+scene) | **Paint Layer Stack** (`PaintLayer` per-slot Albedo/Roughness/Metallic/Height/Normal/Emissive/Opacity + blend + opacity + per-pixel mask, `PaintStack::composite_onto`), channel emissive/normal baru di `PaintCanvas` (+round-trip di `commit_paint_onto_maps`), **Soften/Sharpen** UV dab (Gaussian snapshot) + 3D (`soften_sharpen_3d_stamp` melintasi seam), **Flood Fill** (BFS toleransi jarak RGB ke warna seed) & **Gradient Fill**, **seam bleed** on-the-fly (`bleed_seams` dilasi semua channel), **Project Image** 3D (decal kamera bilinear lintas pulau), **UDIM paint set** (`tile_add/remove/fill_uv_grid`, routing stamp per tile `1001+floor(u)+floor(v)*10`), dan **wiring `UnifiedScene`** (`paint_sessions` per entitas + `paint_stroke_3d` auto-unwrap + bleed 4px + dirty tracking + `commit_entity_paint`). Belum: brush shelf/palette/stroke modes lanjutan, cavity/texture/face masks, stencil drag UI, `<UDIM>` image pack IO ke disk (K-MAT19) | push ini |

| K-MAT14 (sebagian) | Katalog math/vector/color Blender penuh di `graph/shader_math.rs` + wiring IR/evaluator: **Math 42 op** (`NODE_MATH_*` persis: log basis-b, snap floor, pingpong segitiga, wrap `x-(min-max)floor((x-max)/(min-max))`, smooth_min/max kubik `h³k/6`, floored_modulo, compare epsilon, safe-divide), **VectorMath 30 op** (project/reflect/refract GLSL/faceforward/wrap per-komponen/scale), **VectorRotate** (Euler/axis-angle/quaternion — deviasi: komponen ke-4 dari soket angle), **Separate/Combine XYZ & Color (RGB/HSV/HSL)**, **HsvAdjust** (hue-0.5 wrap), **BrightContrast** (`max((1+c)*col+b-c/2,0)` persis GLSL/SVM), **Gamma**, **RgbToBw** (0.2126/0.7152/0.0722), **MapRange** (Linear/Stepped/Smoothstep/Smootherstep), **Blackbody** (tabel aproksimasi Blender 800–12000K persis incl. endpoint rows, clamp ≥0), **Wavelength** (tabel CIE 380–780/5nm persis incl. baris duplikat upstream + matriks XYZ→linear-sRGB), **MixRotation** (slerp quaternion Euler), **ColorRamp 5 interp** (Linear/Constant/Ease/Cardinal-CatmullRom/BSpline pada node Gradient), blend **Hue** melengkapi set Photoshop di `blend.rs`. Belum: Float/RGB/Vector Curves, Bump/NormalMap/Displacement perturbation (K-MAT14 sisa), Mix node correctness rotasi-float/vector (sudah via Mix/Blend) | push ini |

Verifikasi K-MAT1: `cargo test -p geometry --lib` → 290 passed (termasuk oracle
`p_face_stretch`: identitas = 1, skala 2× = 2, flipped > 1e8);
`cargo test -p geometry --test uv_parity_tests` → 3 passed (seam membelah chart
sphere, aspect 2:1 menekan u_max ≤ 0.5, minimize+pin tanpa flip/NaN).

## Antrean berikutnya (urutan fase §9 dokumen)

1. K-MAT2: 7 proyeksi (Smart/Cube/Cylinder/Sphere/FollowActiveQuads/ProjectFromView/LightmapPack/Reset).
2. K-MAT4: multi-UV layers + UDIM tiles + transfer UV di `PolyMesh`.
3. K-MAT6/K-MAT7: paint layer stack, soften/sharpen, flood fill, gradient, project image, seam bleed, UDIM paint ops (`core/material`).
4. K-MAT14/K-MAT12/K-MAT13: node Mix 16-blend, ColorRamp interp, Math/VectorMath, Fresnel/LayerWeight, Voronoi Smooth F1/DistanceToEdge, ImageTexture.
5. K-MAT17/K-MAT18: animasi soket shader bebas + ekstensi glTF `KHR_materials_*`/`VRMC_materials_mtoon`.
6. K-MAT9/K-MAT10/K-MAT11/K-MAT15/K-MAT16/K-MAT20: ShaderGraph terpadu + dual compiler, closure penuh, ShaderToRGB, node groups, volume, world/light graphs (besar — parsial terjadwal).
7. K-MAT19: Studio Shader Editor/Paint/UV panels + ekspansi GBNF.
8. K-MAT3: exact concave packing (raster/NFP) di conditioning + konsolidasi unwrapper ganda.
9. K-MAT5: operasi edit UV (stitch/weld/rip/align/sculpt/copy-paste isomorfik/export layout/stretch heatmap).
10. K-MAT8: bake UDIM batch, custom cage, supersampling, target vertex-colors, filter Direct/Indirect/Color.
