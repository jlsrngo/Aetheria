# Audit Integrasi TextureCraft — Aetheria / Forma

**Tanggal Audit:** 2026-12-07 (audit awal pada baseline `33ae227`, direkonsiliasi pada HEAD `fe612af`)  
**Status:** Audit Read-Only (tidak ada perubahan source code oleh auditor)  
**Repo Target (AetheriaNexus):** baseline audit `33ae227` — Rust Edition `2021`, `rust-version = "1.82"`, resolver `"2"`, `wgpu = "24"`, `naga = "24"`, `glam = "0.29"`, lisensi `GPL-3.0-or-later` (`Cargo.toml:1-81`, `core/aetheria-render/Cargo.toml:25-36`). Status implementasi terkini diverifikasi pada HEAD `fe612af` (lihat §0).  
**Repo Sumber (TextureCraft):** `https://github.com/storytold/texturecraft` (shallow clone read-only di `.cache/texturecraft`), commit `cdc63860974873a90e7e12674cabf214d0009fa7`, v`0.7.0` — Rust Edition `2024`, resolver `"3"`, `wgpu = "30"`, `naga = "30.0.1"`, `glam = "0.30"`, workspace `unsafe_code = "forbid"`, lisensi **`MIT OR Apache-2.0`** (`.cache/texturecraft/Cargo.toml:1-188`, `LICENSE-MIT`, `LICENSE-APACHE`)

---

## Ringkasan Eksekutif

> [!IMPORTANT]
> **Kesimpulan Arsitektur Utama:**
> 1. **Seluruh subsistem inti TextureCraft (`L0 core`, `L0 texel`, `L0 geom`, `L1 compose`, `L1 bake`, `L2 paint`) bersifat pure-CPU, `#![forbid(unsafe_code)]`, deterministik, dan memiliki nol dependensi `wgpu`/UI** (`.cache/texturecraft/docs/architecture.md:7-30`). Hal ini selaras dengan arsitektur 4 kernel pure-CPU Aetheria (`docs/ARAH-PENGERJAAN-MATERIAL.md:7-16`).
> 2. **Dilarang menambahkan crate TextureCraft secara mentah sebagai workspace member** karena konflik hard toolchain & versi: Rust Edition `2024` + resolver `3` vs `2021` (`MSRV 1.82`), `glam 0.30` vs `0.29`, `wgpu 30` vs `24`, ketergantungan `rayon` non-opsional terhadap target `wasm32` `material-core`, serta coupling langsung `bake`/`paint` ke `texturecraft_geom::Mesh` (yang melanggar prinsip *single geometry kernel* `forma_core::PolyMesh` pada `docs/ARAH-PENGERJAAN-FORMA.md:26-31`).
> 3. **Strategi yang direkomendasikan adalah porting/adaptasi selektif berbasis source code:** melengkapi fondasi geometri/surface pada `core/forma-core` (SAH BVH publik, MikkTSpace corner tangents, UV seam/island, bent normal, thickness), memindahkan algoritma texel, 10-map baker, smart masks, filter, serta 3D painting ke `core/material-core` + `core/material-lang`, dan melengkapi konsumsi `MaterialBundle` penuh di `core/aetheria-render` (termasuk memperbaiki 8 celah/drift kontrak eksisting sebelum menambah fitur baru).

```mermaid
flowchart LR
  subgraph F["Forma Core (Geometry Kernel)"]
    PM["PolyMesh (f64, Polyhedral)"]
    BVH["PolyMeshBvh (SAH 12-bin, f64 recheck)"]
    SIG["VertexSurfaceSignals (Curvature, AO, BentNormal, Thickness)"]
    UVT["UV Seams/Islands + Corner MikkTSpace Tangents"]
    PM --> BVH
    PM --> SIG
    PM --> UVT
  end

  subgraph M["Material Core & Material Lang (CPU Material & Paint Kernel)"]
    GB["UvGBuffer (Per-Texel Surface View)"]
    BK["10-Map Baker (Normal, AO, BentNormal, Thickness, Curvature, ID, Height, Pos, Opacity)"]
    CMP["Layer Stack, 32 BlendModes, Smart Masks, Filters, TileImage CoW"]
    PNT["3D Volume Stroke & Stencil Projection (Opsional P5)"]
    BVH --> BK
    UVT --> GB
    SIG --> BK
    GB --> BK
    GB --> CMP
    BK --> CMP
    BVH --> PNT
    GB --> PNT
  end

  subgraph R["Aetheria Render (Sole wgpu 24 GPU Renderer)"]
    GLB["rigged_glb / gltf_model / gltf_actor"]
    WGSL["toon.wgsl & toon_gbuffer.wgsl (Albedo, Normal, ORM, Emissive, Alpha, Height)"]
    CMP --> GLB
    GLB --> WGSL
  end
```

---

## 0. Status Implementasi Terkini (Rekonsiliasi HEAD `fe612af`)

> [!NOTE]
> Bagian §1–§9 di bawah adalah **audit awal terhadap baseline `33ae227`** dan tetap dipertahankan sebagai rujukan pemetaan sumber. Sejak audit itu, repo telah mengimplementasikan sebagian besar rekomendasi pada commit `ef5ec63`, `861407a`, `19c7f01`, dan `fe612af`. Bagian ini mencatat **status nyata pada HEAD `fe612af`** serta sisa celah yang belum ditutup, sehingga pembaca tidak salah menyimpulkan bahwa Forma/Material Core masih berada pada kondisi baseline.

### 0.1 Dasar Verifikasi

| Pemeriksaan | Hasil pada HEAD `fe612af` |
|---|---|
| Riwayat implementasi | `ef5ec63` (BVH/UV G-buffer/transfer), `861407a` (baking, blend, generator, layer, paint, smart preset), `19c7f01` (konsumsi channel MaterialBundle di render/engine), `fe612af` (pembersihan workspace/fast-gate) |
| Perubahan dependency | **Tidak ada** penambahan `texturecraft`, `mikktspace`, atau `rayon` pada `Cargo.toml`/`Cargo.lock`; satu-satunya perubahan `Cargo.toml` adalah penghapusan duplikat `core/material-core` dari daftar `members` (`fe612af`) |
| Atribusi | Header modul adaptasi mencantumkan `Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors` + `MIT OR Apache-2.0`; `core/forma-core/ATTRIBUTION.md` dan `core/material-core/ATTRIBUTION.md` mencantumkan sumber TextureCraft |
| `cargo check --workspace --tests` | **Kompilasi selesai tanpa error** pada eksekusi terakhir (`Finished dev profile`); PowerShell melaporkan exit code `1` karena cargo menulis progres ke stderr, bukan karena error kompilasi. **Tidak dijalankan ulang pada tree beku** karena working tree sedang diubah proses lain (lihat baris berikut). |
| `cargo test -p forma-core -p material-core -p material-lang --tests` | **Lulus** (27 test forma-core, termasuk test baru `surface_signals`; seluruh test material-core/material-lang lulus) |
| `cargo test -p material-core --test texturecraft_integration_tests` | **5/5 lulus** (`ten_mesh_maps...`, `bfs_dilation...`, `sixteen_generators...`, `smart_masks...`, `painting_crosses_uv_seams...`) |
| `cargo test -p aetheria-render --test material_contract_tests` | **3/3 lulus** (G5a/G5b/G5c/G6 + extended MaterialBundle roundtrip) |
| Working tree saat rekonsiliasi | **Tidak bersih**: proses lain (bukan auditor) aktif mengubah `core/forma-core` & `core/material-core` selama 11:59–12:11. Seluruh klaim §0 diverifikasi terhadap **commit `fe612af`** lewat `git show`/`git grep HEAD`, bukan terhadap perubahan yang belum di-commit. |

### 0.2 Rekomendasi Audit → Status Implementasi

| Rekomendasi audit | Status | Bukti / simbol utama |
|---|---|---|
| Perbaikan 8 bug/drift §3.4 | **Selesai seluruhnya** | Lihat §3.4 (semua item ditandai `[SELESAI]`) |
| Public SAH BVH di Forma | **Selesai** | `core/forma-core/src/enhanced/bvh.rs`: `MeshBvh::{build, intersect_closest, intersect_closest_filtered, intersect_any, intersect_occluded, nearest_point, query_aabb}`; `surface_signals.rs` sudah memakai `MeshBvh` |
| `bent_normals` + `thickness` di surface signals | **Selesai (sebagian)** | `enhanced/surface_signals.rs`: field `bent_normals`, `thickness`; `enhanced/transfer.rs`: `hemisphere_occlusion_and_bent_normal`, `thickness_at`. AO per-vertex masih memakai sampel Fibonacci, belum Hammersley cosine-weighted + attenuasi |
| Corner tangents kanonik | **Selesai (implementasi in-tree)** | `enhanced/uv_gbuffer.rs::compute_corner_tangents`; dipakai `material-core::bake` dan `maps.rs`; `character_preview.rs` menulis tangen hasil baker ke `Vertex::tangent` (bukan lagi di-drop) |
| UV seam & island metadata | **Selesai** | `enhanced/uv_gbuffer.rs`: `extract_uv_seams`, `partition_uv_islands`, `UvSeamEdge`, `UvIslandPartition`, `UvGBuffer` |
| Read-only triangulated view | **Belum** | Tidak ada `SurfaceTriMeshView`; `UvGBuffer::build` menerima `&PolyMesh` langsung |
| Ekstensi selector Forma | **Belum** | `selector.rs` masih `Tag/Op/Normal/And/Or/Not/...`; belum ada `MatId`, `MaterialName`, `Lineage`, `UvIsland`, `SpatialSphere`, `SpatialBox`, `EdgeSelector::UvSeam` |
| Cache BVH/signals di `Scene::CachedPart` | **Belum** | `CachedPart` hanya memiliki cache `overlap`, `self_ix`, `features`; belum ada `bvh`/`surface_signals` |
| `DilationMap` + pull-push diffusion | **Selesai** | `material-core/src/image_buf.rs`: `DilationMap`, `diffuse_f32_pull_push`, `diffuse_rgba_pull_push`; dipakai `bake.rs`, `maps.rs`, `paint.rs`, `layers.rs` |
| 10-map baker + high-to-low transfer | **Selesai sebagai API (belum tersambung ke engine)** | `material-core/src/maps.rs`: `MeshMapKind` (10), `BakedMeshMaps`, `BakeTracer`, `CpuBakeTracer`, `bake_mesh_maps`; hanya dipanggil test, bukan `character_preview`/`forma_texture_painter` |
| 32 blend mode + RNM | **Selesai** | `material-core/src/blend.rs`: `BlendMode` 32 varian, `blend1`, `blend3`, `mix3`, `rnm` |
| 16 generator + 5 proyeksi + EDT | **Selesai** | `material-core/src/generators.rs`: `GeneratorKind` 16, `ProjectionKind` 5, `evaluate_generator`, `sample_projection`, `compute_uv_border_distance`, `compute_dripping_field` |
| Smart mask/material berbasis JSON | **Selesai** | `material-core/src/layers.rs` + `presets/smart_masks.json` (24) + `presets/smart_materials.json` (21); `PresetRegistry::{get_smart_mask, get_smart_material, smart_mask_names, smart_material_names}` |
| Paint 2D UV + 3D BVH lintas seam | **Selesai sebagai API (belum tersambung ke engine/UI)** | `material-core/src/paint.rs`: `PaintCanvas`, `BrushStamp`, `rasterize_uv_stamp`, `rasterize_3d_stamp`, `commit_paint_onto_maps` |
| IR baru (`wear_mask`, `levels`, `blend`, attr baru) | **Selesai** | `material-core/src/ir.rs`: `AttrKind::{BentNormal, Thickness, WorldNormal, MatId}`, `NodeOp::{WearMask, Levels, Blend, ...}`; grammar `aetheria_material.gbnf` sudah memuat `wear_mask`, `levels`, `blend`, `mix`; `SPEC_MATERIAL` sudah disinkronkan |
| Konsumsi `height`/`alpha_cutoff`/`surface_mode` di renderer | **Selesai (parsial)** | `renderer.rs`/`gbuffer_pass.rs`: `extra_material = [has_height, height_scale, alpha_cutoff, surface_mode]`; `toon.wgsl`/`toon_gbuffer.wgsl`: `@binding(6) height_tex`, POM/parallax di NprV2; `gltf_model.rs` membaca `heightTextureIndex`/`opacityTextureIndex`/`surfaceMode`; `gltf_actor.rs` mengisi `height_texture_key`, `alpha_cutoff`, `surface_mode` |
| Perbaikan mipmap sRGB + normal renormalize | **Selesai** | `renderer.rs::downsample_rgba_box` sekarang mengonversi sRGB→linear→sRGB; normal map tetap di-re-normalize pada jalur baker/pasca-proses |
| `alphaMode`/`alphaCutoff`/`doubleSided` di GLB | **Selesai di exporter, belum lengkap di pemakaian** | `rigged_glb.rs` menulis `alphaMode=MASK/BLEND`, `alphaCutoff`, `doubleSided`; tetapi `character_preview.rs` mengisi `alpha_cutoff: None`, `alpha_blend: false`, `double_sided: false`; `gltf_actor.rs` masih merutekan `alpha_blend` ke `FacePatch` |
| `opacity` sebagai channel terpisah | **Belum terpakai** | `BakedMaterialMaps.opacity_map` diisi, `rigged_glb` menulis `extras.aetheria.opacityTextureIndex`, tetapi `gltf_actor.rs` tidak memakai `opacity_texture_idx` (hanya menginisialisasi `None` pada fixture) |
| `TileImage` CoW, ColorSpace/OKLab, PBR map classifier, channel packer, micro-detail | **Belum** | Tidak ada `tile.rs`, `colorspace.rs`, `color_math.rs`, `pbr_map.rs`, `pack.rs`, atau modul `micro_detail` di `core/material-core/src/` |

### 0.3 Celah / Temuan yang Masih Terbuka

1. **10-map baker belum masuk pipeline produksi.** `bake_mesh_maps` hanya dipanggil di `core/material-core/tests/texturecraft_integration_tests.rs`; `bake_part_with_material_system`/`bake_part_maps_for_studio` di `core/aetheria-engine/src/studio/forma_texture_painter.rs` masih memakai `bake_material`. Akibatnya `BakedMaterialMaps::{thickness_map, bent_normal, position_map, id_map}` tetap `None` untuk karakter yang benar-benar di-bake (`core/material-core/src/bake.rs`).
2. **`BakedMeshMaps.opacity` adalah coverage UV, bukan opacity material.** `maps.rs` mengisi opacity dari `gbuf.covered` (`255`/`0`); opacity authored hanya ada di `BakedMaterialMaps.albedo.a`/`opacity_map`.
3. **Reach frontal/rear belum berbeda.** `maps.rs::per_vertex_face_reach(_mesh, vertex_reach)` mengabaikan `mesh` dan mengembalikan `[r, r]`, sehingga `cage_reach` per-vertex tidak dipakai untuk dua arah; `max_frontal`/`max_rear` hanya berbeda bila diisi eksplisit.
4. **Risiko mismatch material ID high→low.** `trace_pt.mat_id` berasal dari BVH high-poly (`transfer_surface`), lalu dipakai untuk mengindeks `low.materials` di `maps.rs`; jika urutan slot material high dan low berbeda, `Id` map memakai warna material yang salah.
5. **Height map hanya bermakna dengan high-poly.** `bake_mesh_maps` menormalkan `raw_signed_h` hanya saat `high.is_some()`; tanpa high-poly, `height_map` tetap `0.5` (flat) meskipun `Height` diaktifkan.
6. **`bake_mesh_maps` masih single-threaded.** Loop texel `for i in 0..total` menjalankan AO (`ao_rays`, default 32) dan thickness (`thickness_rays`, default 24) tanpa `rayon`/paralelisasi; pada 1024–2048 px ini menjadi beban CPU besar. Tidak ada feature `parallel` di `material-core`/`forma-core`.
7. **Opacity & alpha belum lengkap di renderer.** `character_preview.rs` selalu mengisi `alpha_cutoff: None`, `alpha_blend: false`, `double_sided: false`; `gltf_actor.rs` masih memilih `DrawKind::FacePatch` untuk `alpha_blend && tkey.is_some()` (melewati MToon/ORM/emissive), dan `double_sided` hanya memilih `MToonNoOutline` tanpa mematikan backface culling. `opacity_texture_idx` dibaca dari GLB tetapi tidak dikonsumsi.
8. **BVH internal belum disatukan.** `spatial.rs::SpatialBvh` dan `features.rs` masih memakai implementasi BVH/raycast privat; `surface_signals.rs` sudah pindah ke `MeshBvh`, tetapi `spatial.rs`/`features.rs` belum.
9. **AO per-vertex belum cosine-weighted Hammersley.** `surface_signals.rs` masih memakai distribusi Fibonacci (`hemi_dirs`) dengan uji `intersect_any` biner; rekomendasi rotasi Cranley-Patterson/attenuasi jarak baru diterapkan pada baker `transfer.rs`, belum pada sinyal per-vertex.
10. **Modul pendukung P2/P6 belum ada.** `TileImage` CoW, `ColorSpace`/LUT sRGB, OKLab/Highpass, `pbr_map` classifier, `pack.rs` (17 preset), `micro_detail`, dan `SurfaceTriMeshView` belum diimplementasikan.
11. **Atribusi sudah memadai, tetapi ada cacat encoding kecil.** `core/material-core/ATTRIBUTION.md` mengandung karakter rusak (`�?"`) pada pemisah daftar; bukan masalah lisensi, hanya kualitas dokumen.

### 0.4 Kesimpulan Rekonsiliasi

- **Audit awal tetap benar untuk baseline `33ae227`**, tetapi **tidak lagi menggambarkan HEAD `fe612af`**. Klaim bahwa Forma belum punya BVH/tangents/seams/bent-normal/thickness, Material Core belum punya 10-map baker/blend/generator/layer/paint/smart-preset, dan renderer belum mengonsumsi height/alpha_cutoff/surface_mode **sudah tidak berlaku**.
- Integrasi yang dilakukan **nyata dan teruji** (bukan hanya dokumentasi): seluruh test baru lulus dan `cargo check --workspace --tests` hijau, tanpa menambah crate TextureCraft sebagai dependency.
- **Sisa pekerjaan bersifat penyambungan dan penyelesaian**, bukan porting dari nol: hubungkan `bake_mesh_maps` + smart material/paint ke engine, lengkapi opacity/alpha/double-sided, satukan BVH internal, dan tambahkan modul P2/P6 yang belum ada.

### 0.5 Penyelesaian Batch 1 & Batch 2

Pembaruan lanjutan di atas snapshot `fe612af` telah diselesaikan dalam dua batch tanpa menambah dependensi eksternal ataupun menyentuh `Cargo.toml`:

- **Batch 1 (commit `53d6186`, `118ec34`, `b826e63`)**:
  - `material-core`: memperluas `bake_mesh_maps` (per-vertex differential `per_vertex_face_reach`, pemetaan material ID high→low via nama material, normalisasi height berbasis permukaan/ray saat non-high-poly, dan `Id`/`Position`/mesh maps tambahan), `paint.rs`, serta `layers.rs` & preset smart material/mask.
  - `aetheria-render` & `aetheria-engine`: menyambungkan `alpha_cutoff`, `double_sided`, `opacity_texture_idx`, serta perbaikan pemisahan `BakedMeshMaps` coverage vs material opacity dan `ATTRIBUTION.md` UTF-8.
- **Batch 2A (`core/forma-core` & `scripts/forma-sync.mjs`)**:
  - Menyatukan seluruh query BVH internal `spatial.rs` dan `features.rs` ke `enhanced/bvh.rs::MeshBvh` (plus guard non-finite/OOB face vertex dan query `query_aabb_into` / `point_within_dist_sq` / `visit_closest_aabb`).
  - Menambahkan `enhanced/surface_view.rs::SurfaceTriMeshView`, `enhanced/tangents.rs` (`compute_welded_smooth_normals` opposing-shell 2-bucket + `compute_quad_aware_tangents` yang dihubungkan ke `uv_gbuffer::compute_corner_tangents`), Hammersley cosine-weighted + Cranley-Patterson + Hermite attenuation di `surface_signals.rs`, cache `OnceLock` `bvh` & `surface_signals` di `Scene::CachedPart`, serta varian selector `FaceSelector::{MatId, MaterialName, Lineage, UvIsland, SpatialSphere, SpatialBox}` dan `EdgeSelector::UvSeam`.
  - Mendaftarkan overlay dan patch baru di `scripts/forma-sync.mjs`, `core/forma-core/ATTRIBUTION.md`, `core/forma-upstream.lock.json`, serta `core/forma-patches/forma-core/`.
- **Batch 2B (`core/material-core` & `core/material-lang`)**:
  - Menambahkan `tile.rs` (`TileImage` 64×64 CoW `u16`), `colorspace.rs` (`ColorSpace` Bradford + 12-bit sRGB LUT), `color_math.rs` (OKLab, perceptual HSL, highpass), `micro_detail.rs` (Sobel/DoG curvature, 16-arah micro-occlusion, 8-radius `CurvatureSizes`, Amanatides-Woo DDA `SeamPadMap`), `filters.rs` (`blur_f32`, `sharpen_f32`, `slope_blur_f32`, `warp_f32`, `bevel_f32`, `histogram_scan_f32`, `hsl_adjust_rgba`), `pbr_map.rs` (`classify_pbr_filename` & `detect_pbr_set`), dan `pack.rs` (`ChannelPackPreset`, `height_to_normal_rgba`, `combine_normals_rnm`, `dither_bayer8_u8`, `pack_pbr_channels`).
  - Memperluas `layers.rs` (`MaskEffectDef`, `AnchorStageMap`, WASM-safe LRU `BelowCache`, `evaluate_smart_mask_with_anchors`, `bake_smart_material_with_cache`) dan `paint.rs` (`Symmetry`, `StrokeConfig`/`sample_stroke_points`, `EyeDepth`, `StencilSpec`, `PickupMode`, `SmudgeState`, `rasterize_3d_stroke_advanced`).
- **Batch 2C (`core/aetheria-render` & `core/aetheria-engine`)**:
  - Menambahkan dukungan `alpha_blend` MToon (`toon_blend_pipeline`/`toon_blend_nocull_pipeline` dan G-buffer `alpha_mtoon_*` tanpa menimpa MRT1–3) sehingga `gltf_actor.rs` tidak lagi mengalihkan `alpha_blend` ke `DrawKind::FacePatch`, serta menyambungkan `pbr_factors` scalar eksplisit ketika tanpa ORM texture (`has_explicit_pbr_factors`).
  - Menghubungkan `enrich_baked_maps_with_mesh_maps` pada `bake_part_with_material_system` di `forma_texture_painter.rs` (mempopulasikan `thickness_map`, `bent_normal`, `position_map`, `id_map`, dan raytraced `ao_map`) serta menyalurkan `ao_texture_png` dan `alpha_blend` bertahap di `character_preview.rs`.
- **Non-goal / cakupan tersisa yang disengaja**:
  - `bake_mesh_maps` tetap single-threaded pure CPU (tanpa `rayon`/`std::thread::spawn`) demi menjaga keamanan WASM dan aturan pembekuan `Cargo.toml`.
  - UI interaktif Studio 3D painting belum disambungkan pada tahap ini; API stroke/mask 3D sudah tersedia dan teruji di `core/material-core/src/paint.rs` dan `layers.rs`.

---

## 1. Pemetaan Kode TextureCraft

Workspace TextureCraft terstruktur dalam arsitektur berlapis ketat yang dijaga oleh `cargo xtask layers` (`.cache/texturecraft/docs/architecture.md:9-30`, `.cache/texturecraft/Cargo.toml:2-5`):

| Layer | Crate / App | Dependensi Utama | GPU (`wgpu`) / UI | Ringkasan Kapabilitas & Simbol Kunci | Rekomendasi |
|---|---|---|---|---|---|
| `L0` | `crates/core` (`texturecraft-core`) | `serde`, `serde_json`, `thiserror` | Tidak (100% pure CPU & WASM-safe) | Model dokumen (`Project`, `TextureSet`, UDIM `TileGrid`), `Channel` (72 varian), `BlendMode` (32 mode + `blend1`/`blend3`/`rnm`), `oklab`, `HighpassSpace`, `Layer`, `Projection`, `ProceduralKind` (43 varian), `GeneratorKind` (16 varian), `Filter` (38+ varian), `BakedMap` (10 varian), `BakeSettings` | **Adopsi langsung** math/blend/oklab; **adaptasi** model filter/mask/generator ke `material-core` IR |
| `L0` | `crates/texel` (`texturecraft-texel`) | **Nol dependensi** (`std` only) | Tidak (100% pure CPU & WASM-safe) | `TileImage` (`TILE = 64`, `u16` CoW `Arc`, `changed_tiles`, `resampled_tile`), `DilationMap` (8-connected multi-source BFS per blok UDIM), `ColorSpace` (sRGB/Rec709/ACEScg/ACES2065 + Bradford), `srgb_lut`, noise `pcg3d`/`perlin`/`worley`/`cellular`/`fbm` | **Adopsi langsung** ke `material-core` |
| `L0` | `crates/geom` (`texturecraft-geom`) | `glam 0.30`, `rayon`, `serde`, `thiserror`, `mikktspace 0.3` | Tidak (CPU) | `Mesh`/`SubMesh`/`BaseColor`, `Bvh` (12-bin SAH, `closest`/`occluded`/`nearest`/`query_box`, `f64` `recheck_edge`), `UvGBuffer` (rasterisasi UV paralel per pita 32 baris), `compute_tangents` (MikkTSpace quad-aware), `UvSeam`, `TrianglePartition`, `auto_unwrap`, `OrbitCamera`, `primitives` | **Adaptasi** BVH/tangents/seams ke `forma-core`; **adaptasi** `UvGBuffer` ke `material-core`; **buang** `primitives`/`auto_unwrap`/`camera` |
| `L1` | `crates/bake` (`texturecraft-bake`) | `core`, `geom`, `texel`, `bytemuck`, `rayon`, `thiserror` | Tidak (trait `Tracer`/`RayScene`) | 10-map baker (Normal, WorldNormal, Id, AO, Curvature, Position, Thickness, Height, BentNormal, Opacity), high-to-low `FittedCage`/`ByMeshName`/`PreparedSkew`, SSAA `STRIP_TEXELS`, `CpuTracer` fallback, `map::diffuse` pull-push | **Adaptasi** di atas `PolyMesh`/BVH Forma ke `material-core` |
| `L1` | `crates/compose` (`texturecraft-compose`) | `core`, `texel`, `geom`, `rayon`, `half`, `sysinfo` (non-wasm) | Tidak (CPU reference oracle) | Compositor stack paralel per blok 16×16 tile (`composite_tiles*`), `BelowCache` + `StackKey`, `FieldCache`, `CurvatureSizes` (8 radius blur), `seam_padding::cross_seams`, `EffectKind::Anchor`, `micro_detail`, evaluator 16 smart mask & 43 procedural + `TileGenerator`, 7 proyeksi, filter neighbourhood (`Blur`/`Sharpen`/`SlopeBlur`/`Warp`/`Bevel`/`AnisotropicKuwahara`/`HeightToNormal`) | **Adopsi** EDT & `micro_detail`; **adaptasi** smart masks, filter, proyeksi, & cache ke `material-core` |
| `L2` | `crates/paint` (`texturecraft-paint`) | `core`, `texel`, `geom`, `compose`, `rayon`, `harfrust`, `skrifa`, `serde` | Tidak (CPU) | `Stroke` + lazy mouse + subdivisi siluet, `BrushSettings` + dynamics + `Symmetry` (8 oktan cermin + 32 radial), 7 `BrushAlpha` + `LibraryAlpha`, `rasterize_with_stencil` (stempel 3D lintas seam UV via `bvh.query_box`), `EyeDepth` visibility + BVH fallback, `Stencil`/`ProjectedDab`, `Pickup` Clone/Smudge, `commit` CoW | **Adaptasi** (opsional/P5) ke `material-core`; **kecualikan** `text.rs` (`harfrust`/`skrifa`) |
| `L2` | `crates/formats` (`texturecraft-formats`) | `craft-mesh`, `craft-usd`, `craft-image-codecs`, `craft-psd`, `craft-materialx`, `craft-tcraft`, `craft-mcmat`, `craft-cms`, `exr`, `icu_normalizer`, `cap-std` | Tidak | Impor 12 format mesh, ekspor OBJ/GLB/USD/MaterialX, 17 preset channel packing, 11 format gambar + ICC v2, `pbr_map` classifier | **Adaptasi** murni `presets.rs` (packer) & **adopsi** `pbr_map`; **jangan ambil** `craft-*` git deps |
| `L3` | `crates/engine` (`texturecraft-engine`) | `core`, `texel`, `geom`, `compose`, `paint`, `bake`, `formats`, `tokio`/`sysinfo`/`rustix` | Tidak (5 GPU device trait hooks) | `Session`, `Document` CoW undo/redo, orkestrasi 5 GPU device trait (`BrushDevice`, `DepthDevice`, `CompositeDevice`, `FlattenDevice`, `Tracer`), `CommandSpec`, 24 resep Smart Mask (`smart_masks.rs`), 70+ material & 21 Smart Material (`materials.rs`) | **Jadikan referensi resep** `smart_masks.rs`; **jangan ambil** runtime `Session`/`Document` |
| `L3` | `crates/render` (`texturecraft-render`) | `wgpu = "30"`, `naga = "30.0.1"`, `rayon`, `bytemuck`, `half`, `pollster` | **Ya (`wgpu 30`, 62 WGSL)** | Viewport PBR + IBL + POM + displacement + path tracer CPU/GPU + GPU compute compositor/brush/eye-depth/flatten/bake (`gpu_bake.rs`, `shaders/bake.wgsl`) | **Jangan ambil** (`wgpu 30` konflik + melanggar single-renderer) |
| `L4` | `crates/automation` | `engine`, `render`, `formats`, `rmcp 3.5`, `tokio`, `cap-std`, `craft-control`, `craft-automation` | Ya (tarik `render`) | Headless runner, MCP server (`rmcp`), JSON-lines RPC, IPC control | **Jangan ambil** |
| `L5` | `crates/ui-egui` (493 file) | `eframe`/`egui 0.37` (`storytold/egui` + `vello_cpu`), `egui-phosphor`, 13 `craft-*` git deps, `winsafe`/`xcap`/`x11rb`/`zbus`, `render`, `automation` | Ya | Shell IDE desktop/web lengkap berbasis `egui` | **Jangan ambil** |
| App | `apps/texturecraft`, `apps/texturecraft-cli`, `apps/texturecraft-web`, `xtask` | `ui-egui`, `clap`, `winit` fork, `wasm-bindgen` | Ya | Binary desktop, CLI, Web WASM wrapper, CI/layer checker | **Jangan ambil** |

### Detail Teknis Subsistem Kunci TextureCraft

1. **Baking (`crates/bake`)**:
   - **Alur eksekusi:** `bake` / `bake_on` / `bake_tiles_in` (`crates/bake/src/lib.rs:194-209`) atau `BakePasses` (`crates/bake/src/bake_passes.rs:11-107`) → `Geometry::new` (`geometry.rs:15`) membangun `MeshExtent`, `RayFrame`, `FittedCage` / `PreparedSkew`, serta `NamePair`/`part_key` → `bake_prepared` (`lib.rs:233-422`) merasterisasi G-buffer dalam strip maksimum `STRIP_TEXELS = 1 << 24` dengan SSAA `1x`/`2x2`/`4x4`/`8x8` → `bake_rows` (`lib.rs:425-541`) mengeksekusi transfer high-to-low, 4-ring curvature, serta pass hemisfer (`AO` + `BentNormal` di-deduplikasi dalam 1 pass bila config sama di `lib.rs:500`, `Thickness` di hemisfer terbalik `-nrm`).
   - **Abstraksi GPU opsional (`crates/bake/src/tracing/`):** Trait `Tracer` (`tracer.rs:4-13`) & `RayScene` (`ray_scene.rs:5-10`) memakai `#[repr(C)]` `Ray` (`ray.rs:4-11`) agar CPU (`CpuTracer`/`CpuScene`) maupun GPU compute tracer dapat bertukar tempat transparan dan fallback otomatis ke CPU bila `Err(BakeError::Tracer(_))` (`geometry.rs:35-50`).
   - **10 Map & Algoritma:**
     - `Normal` (`sampling.rs:71-76`): proyeksi normal high-poly ke frame tangen MikkTSpace low-poly (`n*0.5+0.5` OpenGL +Y).
     - `WorldNormal` (`bake_context.rs:238`): normal ruang dunia (`surface.nrm`).
     - `AmbientOcclusion` (`hemisphere.rs:24-108`): sekuens Hammersley + rotasi Cranley-Patterson (`splitmix64`), mode cosine/uniform cone, kurva atenuasi `None`/`Linear`/`Smooth`, `BackfaceMode`, `SelfOcclusion`, `ground_plane`.
     - `BentNormal` (`hemisphere.rs:84,93`, `bake_context.rs:73-77,234`): akumulasi vektor arah `dir * (1 - occ)` selama pass AO lalu di-encode ke ruang tangen low-poly.
     - `Thickness` (`hemisphere.rs:42,86,96`, `normalization.rs:45-55`): raycasting ke hemisfer dalam `-nrm`/`-geo`, dinormalisasi per UDIM tile.
     - `Curvature` — dua metode: `CurvatureMethod::Mesh` (`curvature.rs:36-223`, 4 cincin probe raytraced + cek dinding cekung + dead-zone `tight`) dan `CurvatureMethod::NormalMap` (`normal_curvature.rs:12-120`, turunan hingga `WorldNormal` sepanjang vektor `dP/du`, `dP/dv` + `fix_seams` lintas seam UV `seam.rs:4-74`).
     - `Position` (`position_projection.rs:12-44`): `BoundingBox` / `BoundingSphere` / mentah, filter `All`/`X`/`Y`/`Z`.
     - `Height` (`bake_context.rs:242-248`, `normalization.rs:56-70`): perpindahan bertanda `hit.front - hit.t` di sepanjang sinar transfer.
     - `Id` (`map/source.rs:90-114`): 5 sumber (`VertexColor`, `MaterialColor`, `FileId`, `MeshId`, `Submesh`) × 3 generator (`HueShift` rasio emas, `Grayscale`, `Random`).
     - `Opacity` (`map/source.rs:116-151`): `vertex_color.w * tex_alpha * factor.w`.
   - **Pasca-proses:** `DilationMap::try_in_rectangular_blocks` (`crates/texel/src/dilate.rs:46`) dipadukan `map::diffuse` (`crates/bake/src/map/diffusion.rs:3-94`) menggunakan mip-pyramid pull-push agar mipmap bebas *color bleeding*.
2. **Smart Masks, Generators & Compositing (`crates/compose` + `crates/engine/src/smart_masks.rs`)**:
   - Evaluasi tile `64×64` paralel per blok `16×16` (`eval.rs:4702-4793`), cache lapisan panas `BelowCache` + deteksi perubahan CoW O(tiles) `StackKey` (`below.rs:26-548`), `CurvatureSizes` (8 tingkat blur gaussian `1..128` px, `curvature_sizes.rs:19-254`), `seam_padding::cross_seams` hingga reach 32 px melintasi tepi UV 3D berpasangan (`seam_padding.rs:28-166`).
   - `micro_detail` (`crates/compose/src/micro_detail/mod.rs:108-319`) menghitung micro-curvature (`Standard`/`Sobel`/`Smooth` DoG) serta micro-AO horizon 16-arah × 16-langkah dari height/normal atau `EffectKind::Anchor`.
   - 24 resep Smart Mask siap pakai (`crates/engine/src/smart_masks.rs:45-171`: `edge_wear`, `dirt_cavities`, `dust_top`, `rust_leaks`, `paint_chips`, `moss_top`, dll.) tersusun sepenuhnya dari 16 `GeneratorKind` + 43 `ProceduralKind` (mode `Triplanar`).
3. **3D & Projected Painting (`crates/paint`)**:
   - `Stroke::feed` & `Stroke::advance` (`stroke.rs:114-404`): lazy mouse di ruang layar, BVH pick, subdivisi rekursif di siluet melengkung (hingga depth 4 / 64 langkah), simetri hingga 8 oktan cermin + 32 salinan radial.
   - `rasterize_with_stencil` (`crates/paint/src/raster.rs:209-464`): mengumpulkan semua segitiga dalam AABB 3D stamp via `bvh.query_box` dan memproyeksikannya ke `UvGBuffer` → **stempel otomatis menyeberangi UV seam tanpa celah**.
   - Visibilitas kamera `EyeDepth` (`visibility.rs:32-261`) dengan uji tetangga 3×3 + fallback sinar BVH `occluded` untuk sudut grazing, serta dukungan `Stencil`/`ProjectedDab` dan `Pickup` Clone/Smudge.

---

## 2. Pemetaan Kemampuan Forma Saat Ini (`core/forma-core`)

Berdasarkan inspeksi langsung pada `core/forma-core/src/`:

| Modul & File | Kemampuan yang Sudah Ada (Terverifikasi) | Simbol Utama | Celah Terhadap Kebutuhan Material Core / TextureCraft |
|---|---|---|---|
| `mesh.rs` (`804` baris) | `PolyMesh` `f64` polyhedral + `Face` (`verts`, `lineage`, `tags`, `op_id`, `mat_id`, `uvs`), `Material` skalar PBR (`color`, `metallic`, `roughness`, `emissive`, `transmission`, `ior`, `double_sided`), `compute_corner_normals` (angle+area weighted), `triangulate_face_corners`, `build_adjacency`, `dihedral_angle` | `PolyMesh`, `Face`, `Material`, `EdgeAdjacency` (`mesh.rs:22-147,174-578`) | Tidak menyimpan vertex color (`COLOR_0`), corner tangent (`TANGENT`), slot tekstur pada `Material`, `TEXCOORD_1`, atau BVH ter-cache |
| `enhanced/surface_signals.rs` (`530` baris) | Sinyal per-vertex deterministik `f64`: `curvature` (Meyer et al. cotangent), `ao` (32-sample Fibonacci hemisphere via `SurfaceTriBvh` privat), `boundary_dist` (Dijkstra tepi terbuka), `axis_height`, `edge_wear` (sudut dihedral konveks 12°–60°), `vertex_normals` | `VertexSurfaceSignals`, `SurfaceSignalBudget`, `compute_surface_signals` (`surface_signals.rs:15-48,263-530`) | **Tidak ada** `bent_normals` (vektor sinar AO dibuang di `:506-519`), **tidak ada** `thickness` per-vertex, **tidak ada** raycast high-to-low/cage, **tidak ada** sampling per-texel, BVH internal masih privat |
| `uv.rs` (`1847` baris) & `uv_policy.rs` (`768` baris) & `verify.rs` | LSCM sparse PCG + ARAP relaxation + OBB rotating calipers + splitting island cekung dengan contextual-bandit `int4` MLP + MaxRects packing + audit overlap (`verify_uv_layout`) | `UvStats`, `unwrap_lscm`, `unwrap_lscm_with_policy`, `verify_uv_layout` (`uv.rs:17-24,1386-1404`, `verify.rs:700`) | Struktur `Chart` & sisi tepi batas dihitung internal lalu **dibuang** setelah menulis `Face::uvs`; tidak ada ekspor daftar seam UV, ID island/chart, multi-tile UDIM, atau packing terpisah per `mat_id` |
| `spatial.rs` & `features.rs` | BVH internal `SpatialBvh` (hanya `closest_to_tri`, `query_overlap`), `pub(crate) closest_pt_on_tri`, brute-force `RayTri`, `WallThicknessReport` kasar per-mesh (64–128 sinar `-face_normal` tanpa BVH) | `clearance`, `classify_contact`, `section_z`, `MeshFeatures`, `extract_features`, `estimate_wall_thickness` (`spatial.rs:99,272,561,718`, `features.rs:933-1212`) | **Duplikasi internal:** ada 3 implementasi tri/BVH terpisah dan **tidak satu pun diekspos publik** (`SurfaceTriBvh`, `SpatialBvh`, `RayTri`) untuk raycast/nearest-point material baking & painting |
| `selector.rs` (`255` baris) | Selektor semantik wajah & tepi: `Top/Bottom/Sides/Normal/Tag/Op/MaxZ/And/Or/Not`, `Sharp/Boundary/Between/OnFaces` | `FaceSelector`, `EdgeSelector` (`selector.rs`) | Belum memiliki `FaceSelector::{MatId, MaterialName, Lineage, UvIsland, SpatialSphere, SpatialBox}` maupun `EdgeSelector::UvSeam` |
| `scene.rs` (`1574` baris) & `export.rs` | `Scene` CoW (`Arc<CachedPart>`) dengan lazy cache `OnceLock` untuk `MeshInvariants`, `OverlapCheck`, `MeshFeatures`; ekspor `.glb`/`.obj`/`.stl`/`.3mf`/`.step`/`.blend` | `Scene`, `CachedPart`, `build_gltf_material`, `export_mesh_bytes_with_unit` (`scene.rs:38-1574`, `export.rs:61-100,459,647`) | `CachedPart` belum men-cache BVH atau `VertexSurfaceSignals`; `export.rs` hanya menulis `POSITION`, `NORMAL`, `TEXCOORD_0` (tanpa `TANGENT` atau tekstur ter-bake) |

---

## 3. Pemetaan Kemampuan Material Core & Aetheria Render Saat Ini

### 3.1 `core/material-core` & `core/material-lang`

| Modul | Implementasi Terverifikasi | Celah vs Kebutuhan TextureCraft / PBR Lengkap |
|---|---|---|
| `ir.rs` | `MATERIAL_IR_VERSION = 1`; **26 `NodeOp`** (3 sumber: `Const`, `Param`, `Attr`; 4 medan: `Noise`, `Warp`, `Gradient`, `Stretch`; 5 pola: `Stripes`, `Weave`, `Cells`, `Sdf`, `Repeat`; 9 math; 5 blend: `Over`, `Multiply`, `Screen`, `Overlay`, `HeightBlend`); 9 `AttrKind` (`Position..TagMask`); `SdfFrame::Anchored`; `ToonOverride` (`SurfaceShaderMode`); `OutputSlots` (`base_color`, `roughness`, `metallic`, `height`, `ao`, `emissive`, `opacity`); `validate_graph` (Kahn topological sort) | Tidak ada stack **Layer/Mask/Effect/Group/Instance** non-destruktif; tidak ada node **Smart Mask Generator** siap pakai; mode blend kurang `Add`, `Subtract`, `Darken`, `Lighten`, `SoftLight`, `HardLight`, `ColorDodge`, `ColorBurn`, **RNM Normal Blend**; tidak ada **filter spasial** (`Blur`, `Sharpen`, `SlopeBlur`, `Levels`, `HistogramScan`, `HSL`, `Curves`, `ChannelSplit/Swizzle`); tidak ada node **Image/Decal Input**, **Triplanar Projection**, atau **Anchor Point** |
| `evaluator.rs` | `SurfaceSample` (`position_obj/world`, `normal`, `tangent`, `bitangent`, `uv`, `axis_height`, `boundary_dist`, `curvature`, `ao`, `edge_wear`, `tags`); `EvalResult` (`base_color`, `roughness`, `metallic`, `height`, `ao`, `emissive`, `opacity`); `CompiledGraph` dengan `height_op_indices` slicing (`:1060-1085`) | Tidak mendukung `SurfaceSample` per-texel langsung dari high-poly raycast atau input `BentNormal`/`Thickness`/`ID`; `evaluate_swatch_bundle` tidak memakai konversi sRGB |
| `bake.rs` | `BakeParams` (`texels_per_meter: 512`, `128..=2048`, `padding: 8`, `normal_strength`); `BakedMaterialMaps` (`albedo` sRGB+opacity alpha, `normal` linear OpenGL Y+, `orm` `R=AO/G=rough/B=metal`, `emissive` sRGB, `corner_tangents`); `compute_mesh_tangents` (area-weighted, bukan MikkTSpace); rasterisasi UV dengan toleransi tepi 0.5 barycentric; 4-tap finite-difference 3D height→normal; `dilate_rgba_gutters` iteratif (`image_buf.rs:231-292`) | **Tidak menghasilkan `height` map terpisah** maupun **`opacity` map / `alpha_mode` terpisah**; hanya self-bake dari sinyal per-vertex (bukan per-texel raycast atau high-to-low cage); **tidak ada ekspor 10 mesh map** (`BentNormal`, `Thickness`, `Position`, `Curvature`, `ID` map); single-threaded CPU; 4-tap normal baker **tidak menggeser `sample.uv`**, sehingga grafik height di ruang `CoordSpace::Uv` menghasilkan normal datar `[128,128,255]`; tidak ada pull-push mip diffusion |
| `presets.rs` & `presets/*.json` | `PresetRegistry` (komposisi rekursif max depth 8); **11 preset JSON bawaan** (`anchored_visage`, `anisotropic_alloy`, `anisotropic_fiber`, `dappled_organic`, `draped_weave`, `matte_subsurface`, `pebbled_hide`, `ringed_grain`, `veined_mineral`, `woven_bordered`, `woven_plain`) | Belum ada preset smart mask (edge wear, cavity dirt, top dust, dll.) maupun preset channel-packer ekspor |
| `facial_surface.rs`, `strand_tex.rs`, `invariants.rs`, `procedural.rs` | Adapter `anchored_visage` 3D; `StrandTextureParams`; metrik kualitas G2/G3/G4/G9/G10 (`evaluate_material_invariants`); `MaterialBundle` swatch (`albedo`, `normal`, `roughness_metallic`) | `MaterialBundle` baru untuk planar swatch (`procedural.rs:12-16`), belum membawa `height`, `ao`, `emissive`, `opacity`; `sdf_lighting.rs` sudah deprecated |
| `core/material-lang` & `grammar/aetheria_material.gbnf` | `BindingSelector` (`Tag`, `Part`, `MatId`, `Group`, `All`); `eval_material_doc` transaksional penuh + rollback; `resolve_binding`; `load_sidecar_material_system` | Grammar & spec memiliki drift (lihat §3.4); belum mendukung deklarasi filter/smart-mask/paint-layer atau `bake_maps` config |

> [!IMPORTANT]
> **Catatan rekonsiliasi §3.1:** Tabel di atas menggambarkan kondisi baseline `33ae227`. Pada HEAD `fe612af`, baris `ir.rs` (layer/mask/blend/filter/attr), `bake.rs` (height/AO/opacity/thickness/bent/position/id + tangen kanonik), `presets.rs` (24 smart mask + 21 smart material), `procedural.rs` (`MaterialBundle` dan sRGB), serta `material-lang` (grammar/`SPEC_MATERIAL`/selector) sudah banyak berubah. Lihat §0.2 untuk status per item dan §0.3 untuk celah yang masih tersisa.

### 3.2 Peta Pemanggil (*Callers*) Aktif di Aetheria
1. `core/aetheria-engine/src/studio/forma_texture_painter.rs`:
   - `bake_part_with_material_system` (`L53-106`): `resolve_binding` → `compute_surface_signals` (`L96`) → `bake_material` (`L97-104`, `384 tpm, 128..512`).
   - `bake_part_maps_for_studio` (`L139-180`): fallback tanpa `MaterialSystem`; `paint_procedural_part_texture_png` (`L193-217`).
2. `core/aetheria-engine/src/studio/character_preview.rs`:
   - `forma_auto_rig_scene` (`L182-187`) & `forma_auto_rig_scene_with_materials` (`L192-416`): `unwrap_lscm_with_policy` (`L253`) → `bake_part_with_material_system` (`L335`) → `encode_baked` (`L315-328`, **menjatuhkan `corner_tangents`**) → `RiggedGlbPart` (`L385-403`) → `apply_toon_override` (`L382`).
3. `core/aetheria-engine/src/studio/character_style.rs:294-317`: `apply_toon_override`.
4. `core/aetheria-engine/src/tool/rig_studio.rs:742, 1376`: memanggil `forma_auto_rig_scene(sess, style_hint)` (`material_sys = None`); `eval_material_doc` & `SPEC_MATERIAL_GBNF` **belum disambungkan** ke tool agen runtime.
5. `core/aetheria-engine/examples/{anime_quality,material_quality}.rs` & `tests/universal_geometry_benchmarks.rs`.
6. `core/aetheria-render/src/atlas_packer.rs:163-177`: satu-satunya pemanggil langsung `material_core` di `aetheria-render` (hanya `dilate_rgba_gutters`).

### 3.3 Konsumsi Material di `core/aetheria-render` & Subsistem Painting Eksisting

| Kanal Material | `rigged_glb.rs` (GLB Export) | `gltf_model.rs` & `gltf_actor.rs` (Load & Upload) | `toon.wgsl` (`Legacy`/`NprV2`) & `toon_gbuffer.wgsl` (`NprV3`) | Status |
|---|---|---|---|---|
| **Albedo** | `baseColorTexture` (`part_texture_png`, `L497-505`) | `Rgba8UnormSrgb` (`gltf_actor.rs:583-596`, `renderer.rs:1009`) | Aktif pada `use_tex > 0.5` | **Penuh** (catatan: mipmap `downsample_rgba_box` di `renderer.rs:966-990` merata-ratakan byte sRGB tanpa linearisasi) |
| **Normal** | `normalTexture` + `TANGENT` `VEC4` (`L364-376,515-520`) | `Rgba8Unorm` (`gltf_actor.rs:611-624`), fallback `compute_uv_tangents` (`gltf_model.rs:241`) | Aktif global lewat TBN sebelum percabangan mode (`toon.wgsl:163-173`, `toon_gbuffer.wgsl:172-182`, masuk juga ke MRT normal) | **Penuh** (catatan: `downsample_rgba_box` merata-ratakan normal tanpa re-normalisasi; tangen dari `material-core` di-drop di `character_preview.rs`) |
| **AO** | `occlusionTexture` menunjuk `orm_tex_idx` (`R`, `L508-514`) | `Rgba8Unorm` (`gltf_actor.rs:625-695`, repack bila terpisah dari MR) | Aktif **hanya** di cabang MToon (`params.z > 1.5 && has_orm`) (`toon.wgsl:244-251`); diabaikan di solid Toon/FacePatch/CutoutPart | **Sebagian** |
| **Roughness & Metallic** | `metallicRoughnessTexture` menunjuk `orm_tex_idx` (`G/B`, memaksa faktor `1.0`, `L506-511`) | `Rgba8Unorm`; **bug:** faktor skalar `roughness_factor`/`metallic_factor` tidak dikalikan saat teksur ORM aktif | Aktif **hanya** di MToon `NprV2`/`NprV3` saat `orm_metal > 0.15 \|\| orm_rough < 0.45` (`toon.wgsl:269-277`) sebagai specular Blinn-Phong bergaya anime | **Sebagian** |
| **Emissive** | `emissiveTexture` (`L521-525`), tanpa `KHR_materials_emissive_strength` | `Rgba8UnormSrgb` (`gltf_actor.rs:597-610`) | Aktif **hanya** di cabang MToon bila `emissive_factor.w > 0.5` (`toon.wgsl:302-305`) | **Sebagian** |
| **Opacity / Alpha** | **Tidak menulis** `alphaMode` (`MASK`/`BLEND`), `alphaCutoff`, atau `doubleSided` | Membaca flag `Mask`/`Blend`/`double_sided`, **tidak membaca `mat.alpha_cutoff()`**. `alpha_blend` dialihkan ke `FacePatch` (melewati MToon/ORM/shadow/emissive!) | MToon memakai `discard < 0.45` hardcode (`toon.wgsl:199`); `gbuffer_pass::nocull_pipeline` memakai `BlendState::REPLACE` tanpa alpha-blending (`gbuffer_pass.rs:253`); `double_sided` tidak mematikan backface culling di `toon_pipeline` (`renderer.rs:534`); `shadow_depth.wgsl` tanpa alpha-cutout | **Celah besar** |
| **Height / Displacement** | **Tidak ada** | **Tidak ada** | **Tidak ada** di seluruh shader WGSL | **Belum ada** |

> [!IMPORTANT]
> **Catatan rekonsiliasi §3.3:** Kolom status di atas adalah baseline `33ae227`. Pada HEAD `fe612af`, **Height/POM** sudah dikonsumsi (`height_texture_key`, `height_scale`, `@binding(6) height_tex` di `toon.wgsl`/`toon_gbuffer.wgsl`), **`alpha_cutoff`** dan **`surface_mode`** sudah dibaca dan diteruskan, dan **mipmap sRGB** sudah diperbaiki. Namun **opacity channel terpisah masih belum dikonsumsi**, **`alpha_blend` masih dirutekan ke `FacePatch`**, dan **`double_sided` belum mematikan culling** untuk `MToonNoOutline` (lihat §0.3 item 7).

- **Subsistem Painting Eksisting (`core/aetheria-render/src/decal_paint.rs`, `decal_paint_brushes.rs`):**
  - Murni **2D vector canvas CPU via `tiny-skia`** (`PaintSpec -> Vec<u8>` RGBA8, batas keras `1024×1024`, 12 op: `Fill`/`Rect`/`Ellipse`/`Poly`/`Path`/`GradLinear`/`Repeat`/`BrushStroke`/`Wash`/`Hatch`/`Stitch`/`FacePreset`).
  - **Belum ada:** 3D raycast painting, proyeksi lintas UV seam, multi-channel PBR painting, layer stack/mask/undo, stencil proyeksi 3D, maupun live dirty-tile update.
  - **5 Pemanggil terverifikasi:** `gltf_variant.rs:227-315` (via `scene_assets.rs:253`), `part_attach.rs:119-243` (via `scene_assets.rs:418,430`), `unified_anime_base.rs:484-504`, `part_spec.rs:3`, dan `examples/part_spike.rs:1097-1099`. Nol pemanggil di `src-tauri`, `aetheria-engine`, maupun `material-core`.

### 3.4 Delapan Bug / Drift Pre-Existing di Pipeline Material Aetheria — **Semua `[SELESAI]` pada HEAD `fe612af`**

Audit awal menemukan delapan bug/drift pada baseline `33ae227`. Rekonsiliasi pada HEAD `fe612af` memverifikasi kedelapan item sudah diperbaiki (sebagian oleh `861407a`, sebagian oleh `19c7f01`):

1. **[SELESAI]** `grammar/aetheria_material.gbnf`: `op-name` kini memuat `"mix"` (dan juga `"wear_mask"`, `"levels"`, `"blend"`); grammar cocok dengan `NodeOp::Mix` yang dipakai preset bawaan.
2. **[SELESAI]** `core/material-lang/src/lib.rs::SPEC_MATERIAL` sudah disinkronkan: `stretch{axis, factor}`, `stripes{axis?}`, `weave{... depth ...}`, `multiply|screen|overlay{a,b,factor?}`, `threshold{input,cutoff,softness?}`, serta attr baru (`bent_normal`, `thickness`, `world_normal`, `mat_id`).
3. **[SELESAI]** Docstring dan implementasi `resolve_binding` sama-sama menyatakan `Tag > Part > MatId > Group > All`; kode pencocokan memakai urutan tersebut.
4. **[SELESAI]** `apply_toon_override` sekarang memetakan `ToonOverride::surface_mode` ke `spec.surface_mode` (`Standard = 0`, `FaceSdf = 1`, `AnisotropicStrand = 2`).
5. **[SELESAI]** `character_preview.rs` membawa `corner_tangents` hasil baker dan menuliskannya ke `Vertex::tangent` (konversi Z-up→Y-up yang benar); tidak lagi dihitung ulang dari `mesh.rs`.
6. **[SELESAI]** `rig_studio.rs` menyediakan parameter `materialDoc`/`.material.json`, memanggil `material_lang::eval_material_doc` secara transaksional, lalu meneruskan `MaterialSystem` ke `forma_auto_rig_scene_with_materials`.
7. **[SELESAI]** `noise3d.rs::fbm_3d` meng-clamp `octaves` ke `1..=8`, selaras dengan `validate_graph` (`ir.rs`) yang mengizinkan `1..=8`.
8. **[SELESAI]** `procedural.rs::evaluate_swatch_bundle` sekarang menulis sRGB via `linear_to_srgb` (konsisten dengan `bake_material`), dan `facial_surface.rs` memakai `FacialSurfaceParams::style` untuk memilih roughness/blush.

**Perbaikan tambahan yang juga terverifikasi:** 4-tap finite-difference normal di `bake.rs` sudah menggeser `sample.uv` memakai inverse UV Jacobian (bug normal datar pada `CoordSpace::Uv` hilang), dan `downsample_rgba_box` di `renderer.rs` sudah melakukan linearisasi sRGB sebelum averaging.

---

## 4. Daftar Kode yang Bisa Diadopsi Langsung

Komponen pure-CPU (`unsafe_code = "forbid"`, berlisensi `MIT OR Apache-2.0`) tanpa coupling ke `texturecraft_geom::Mesh`, `wgpu`, `glam`, atau `egui` — hanya butuh penyesuaian syntax Rust Edition `2024 → 2021` (MSRV `1.82`):

> [!NOTE]
> **Status adopsi pada HEAD `fe612af`:** `DilationMap` + pull-push diffusion, `BlendMode`/`rnm`, EDT `uv_border_distance`, dan generator/dripping sudah **diadopsi**. `TileImage`, `ColorSpace`/LUT, OKLab/Highpass, `pbr_map`, `micro_detail`, dan `pack.rs` **belum diadopsi**. Lihat §0.2/§0.3.

| Sumber TextureCraft (`.cache/texturecraft/`) | Simbol Utama | Dependensi Sumber | Crate & File Tujuan Aetheria | Nilai Tambah Konkret |
|---|---|---|---|---|
| `crates/texel/src/tile.rs`, `tile_identity.rs` | `TileImage`, `TileData`, `TileIdentity`, `changed_tiles`, `resampled_tile`, `remapped_tile`, `to_u16`/`from_u16` | **Nol** (`std` only) | `core/material-core/src/tile.rs` | Buffer tile 64×64 CoW `u16` presisi tinggi, hemat memori untuk undo & *dirty-tile* recompositing |
| `crates/texel/src/dilate.rs`, `dilation_error.rs` | `DilationMap`, `try_in_rectangular_blocks`, `fill`, `apply` | **Nol** | `core/material-core/src/image_buf.rs` | Menggantikan `dilate_rgba_gutters` (`O(R·W·H)`) dengan BFS multisumber `O(N)` deterministik & mendukung blok UDIM |
| `crates/texel/src/colorspace.rs`, `lib.rs` | `ColorSpace` (`Srgb`, `LinearRec709`, `AcesCg`, `Aces2065`), `srgb_lut` | **Nol** | `core/material-core/src/colorspace.rs` | LUT 12-bit percepatan konversi `u16 → sRGB8` + dukungan ACEScg linear tanpa dependensi tambahan |
| `crates/core/src/blend.rs` | `BlendMode` (32 mode), `blend1`, `blend3`, `rnm`, `lum`, `mix3` | **Nol** (`serde`) | `core/material-core/src/blend.rs` | Menambah 27 mode blend yang hilang dari `ir.rs` termasuk **Reoriented Normal Mapping (`rnm`)** standar industri |
| `crates/core/src/oklab.rs`, `highpass_space.rs` | `from_linear`, `to_linear`, `HighpassSpace` | **Nol** | `core/material-core/src/color_math.rs` | Mengaktifkan filter `Hsl { perceptive: true }` (OKLCh) & HighPass berbasis ruang warna tepat |
| `crates/bake/src/map/diffusion.rs` | `diffuse` (mip-pyramid pull-push `fill`) | Slice `f32`/`[f32; N]` murni | `core/material-core/src/bake/diffusion.rs` | Menghapus artefak *mip bleeding* pada area latar belakang UV kosong saat ekspor/render |
| `crates/compose/src/uv_border_distance.rs` | `uv_border_distance` (Felzenszwalb-Huttenlocher EDT 2D) | Buffer bool & float murni | `core/material-core/src/masks/uv_border_distance.rs` | Generator jarak tepi UV eksak O(W·H) untuk smart mask & border trim |
| `crates/compose/src/micro_detail/mod.rs` | `micro_curvature` (`Standard`/`Sobel`/`Smooth` DoG), `occlusion_factor` (16×16 horizon micro-AO) | Buffer tinggi/normal `f32` | `core/material-core/src/masks/micro_detail.rs` | Memberi detail micro-wear & micro-AO di atas peta tinggi/normal hasil layer atau `Anchor` |
| `crates/formats/src/pbr_map/mod.rs` | `PbrSet`, `MapKind`, classifier nama file artist | `serde` (opsional) | `core/material-core/src/pbr_map.rs` | Deteksi otomatis set PBR (Albedo/ORM/ARM/NormalGL/NormalDX/Height/AO) saat impor tekstur eksternal |

---

## 5. Daftar Kode yang Harus Diadaptasi

Komponen berikut **tidak dapat di-copy mentah** karena bergantung pada `texturecraft_geom::{Mesh, Bvh, UvGBuffer}`, `glam::Vec3` (`0.30`), `rayon` non-opsional, atau struktur `Project` TextureCraft:

> [!NOTE]
> **Status adopsi pada HEAD `fe612af`:** adaptasi BVH, UV G-buffer, high-to-low transfer, 10-map baker, blend/generator/layer, dan paint sudah **ada sebagai kode** di `forma-core`/`material-core`. Yang belum: migrasi penuh `SpatialBvh`/`features.rs` ke `MeshBvh`, `SurfaceTriMeshView`, `rayon`/feature `parallel`, serta penyambungan baker/paint ke engine. Lihat §0.2/§0.3.

| Sumber TextureCraft | Ketergantungan yang Mengikat | Target Adaptasi di Aetheria | Strategi Adaptasi Spesifik |
|---|---|---|---|
| `crates/geom/src/bvh.rs` | `glam 0.30` `Vec3`/`Vec3A`/`DVec3`, `rayon`, `&Mesh` | `core/forma-core/src/enhanced/bvh.rs` | Port 12-bin SAH `Bvh` + traversal `closest`/`occluded`/`nearest`/`query_box` + `f64` `recheck_edge` ke `forma_core::math::Vec3` (`f64`). Ganti `SurfaceTriBvh` & `SpatialBvh` privat. Buat `rayon` opsional via feature flag `parallel` (nonaktif pada `wasm32`). |
| `crates/geom/src/mesh.rs::compute_tangents` + `welded_normal.rs` | `glam 0.30`, `mikktspace 0.3`, `Mesh::diagonals` | `core/forma-core/src/enhanced/tangents.rs` | Adaptasi untuk bekerja di atas `&PolyMesh` (`compute_corner_normals()` & quad intact dari `Face::verts` sebelum triangulasi). |
| `crates/geom/src/uv_seam.rs` & `triangle_partition.rs` | `&Mesh`, `glam::Vec3` | `core/forma-core/src/uv.rs` | Adaptasi memakai `PolyMesh::verts` (`f64`) + `Face::uvs` untuk menghasilkan `UvSeamEdge` & `UvIslandPartition`. |
| `crates/geom/src/gbuffer.rs` (`UvGBuffer`) | `&Mesh`, `rayon`, `glam` | `core/material-core/src/gbuffer.rs` | Adaptasi agar membaca `SurfaceTriMeshView` (tampilan baca-saja dari `PolyMesh`). Simpan `tri`, `bary`, `overlaps`, `shared_surfaces`; jalankan band 32-row paralel saat feature `parallel` aktif. |
| `crates/bake/src/` (10 baker, `FittedCage`, `ByMeshName`, `PreparedSkew`, `CurvatureMethod::Mesh/NormalMap`, `fix_seams`, `Tracer`/`RayScene`) | `&texturecraft_geom::Mesh`, `&Bvh`, `glam`, `rayon` | `core/material-core/src/bake/` | Jembatan melalui `SurfaceTriMeshView` + `PolyMeshBvh` milik `forma-core`. Pertahankan trait `Tracer`/`RayScene` (dengan `#[repr(C)]` `Ray`) sebagai pemisah murni agar `material-core` tetap pure CPU dan siap menerima GPU raytracer opsional dari `aetheria-render` nanti. |
| `crates/compose/src/` (16 `GeneratorKind`, `CurvatureSizes`, `seam_padding::cross_seams`, 43 `ProceduralKind`, 7 `Projection`, filter neighbourhood, `BelowCache`, `Anchor`) + `crates/engine/src/smart_masks.rs` (24 preset) | `Project`/`Layer`, `UvGBuffer`, `UvSeam`, `rayon`, `sysinfo` | `core/material-core/src/{ir.rs,evaluator.rs,filters/,masks/}`, `core/material-core/presets/masks/*.json`, `core/material-lang/src/lib.rs` | Ganti referensi `Project` dengan node/layer `MaterialGraph` & `MaterialSystem`; jadikan 24 preset di `smart_masks.rs` sebagai file JSON generik di `presets/masks/` (wajib bebas hardcoded object nouns sesuai `docs/ARAH-PENGERJAAN-MATERIAL.md:22-24`); ganti `sysinfo` dengan budget konfigurasi deterministik. |
| `crates/paint/src/` (`Stroke`, `BrushSettings`, `Symmetry`, `rasterize_with_stencil`, `EyeDepth`, `Stencil`/`ProjectedDab`, `Pickup`, `commit`) | `Mesh`, `Bvh`, `UvGBuffer`, `OrbitCamera`, `PixelStore`, `harfrust`/`skrifa` | `core/material-core/src/paint/` (Fase P5 opsional) | Adaptasi stempel 3D volume & `EyeDepth` memakai `PolyMeshBvh` + `UvGBuffer` + `TileImage`; pakai `glam 0.29` atau array `[[f32; 4]; 4]` agar kompatibel WASM & `aetheria-render`. |
| `crates/formats/src/{presets.rs, export/mod.rs}` | `craft-image-codecs`, `craft-cms`, `Project` | `core/material-core/src/pack.rs` | Ambil **hanya** definisi `ChannelPackPreset` (glTF, Unreal, Unity, Godot, Blender, OpenPBR), Sobel height-to-normal + `rnm`, serta dithering 8×8; ekspor file gambar tetap lewat crate `image` yang sudah ada. |

---

## 6. Daftar API Forma yang Perlu Dilengkapi (`core/forma-core`) — Status per HEAD `fe612af`

Sesuai `docs/ARAH-PENGERJAAN-FORMA.md:25-90` (seluruh inovasi geometri di `core/forma-core`, deterministik `f64`, WASM-safe, 100% kompatibel mundur tanpa mengubah kontrak Forma-Pipe atau grammar GBNF):

1. **Public Unified SAH BVH (`core/forma-core/src/enhanced/bvh.rs`): — `[SELESAI]`**
   - `pub struct MeshBvh` dengan 12-bin SAH + fallback median + edge-slack recheck `f64`.
   - Method publik (nama implementasi saat ini): `build(mesh)`, `intersect_closest`, `intersect_closest_filtered`, `intersect_any`, `intersect_occluded`, `nearest_point`, `query_aabb`, `bounds`, `tris`, `tri_count`.
   - `surface_signals.rs` sudah memakai `MeshBvh`. **Sisa:** `spatial.rs::SpatialBvh` dan `features.rs` belum dimigrasikan ke `MeshBvh`.
2. **Ekstensi `VertexSurfaceSignals` (`core/forma-core/src/enhanced/surface_signals.rs`): — `[SELESAI SEBAGIAN]`**
   - `pub bent_normals: Vec<Vec3>` dan `pub thickness: Vec<f32>` sudah ada; `thickness_at` di `enhanced/transfer.rs`.
   - **Sisa:** sampling AO per-vertex masih Fibonacci (`hemi_dirs`) dengan uji biner, belum cosine-weighted Hammersley + rotasi Cranley-Patterson + attenuasi jarak seperti pada baker `transfer.rs`.
3. **Canonical Corner Tangent Basis API (`core/forma-core/src/enhanced/uv_gbuffer.rs`): — `[SELESAI]`**
   - `pub fn compute_corner_tangents(mesh: &PolyMesh) -> Result<Vec<Vec<[f32; 4]>>, String>` sudah ada dan dipakai `material-core::bake`/`maps`.
   - Catatan: implementasinya mengakumulasi tangent per `(vertex, quantized UV)` dari triangulasi + corner normal, bukan port MikkTSpace penuh; hasilnya deterministik dan sudah menggantikan perhitungan terpisah di `aetheria-render/src/mesh.rs` untuk jalur karakter.
4. **UV Seam & Island Metadata API: — `[SELESAI]`**
   - `enhanced/uv_gbuffer.rs`: `extract_uv_seams`, `partition_uv_islands`, `UvSeamEdge`, `UvIslandPartition`, `UvGBuffer`. (Ditempatkan di `enhanced/uv_gbuffer.rs`, bukan `uv.rs`.)
   - Opsional "pertahankan ID chart pada hasil `unwrap_lscm_with_policy`" belum dilakukan.
5. **Read-Only Triangulated View (`core/forma-core/src/enhanced/surface_view.rs`): — `[BELUM]`**
   - Tidak ada `SurfaceTriMeshView`; `UvGBuffer::build` menerima `&PolyMesh` langsung dan menurunkan `face/mat/lineage` dari mesh.
6. **Ekstensi Selector (`core/forma-core/src/selector.rs`): — `[BELUM]`**
   - `FaceSelector` masih `All/Top/.../Normal/Tag/Op/MaxZ/.../And/Or/Not`; belum ada `MatId`, `MaterialName`, `Lineage`, `UvIsland`, `SpatialSphere`, `SpatialBox`, atau `EdgeSelector::UvSeam`.
7. **Lazy Cache BVH & Surface Signals pada `Scene::CachedPart` (`core/forma-core/src/scene.rs`): — `[BELUM]`**
   - `CachedPart` baru memiliki `overlap`, `self_ix`, dan `features`; belum ada `bvh: OnceLock<Arc<MeshBvh>>` atau `surface_signals: OnceLock<Arc<VertexSurfaceSignals>>`.

---

## 7. Daftar Kode yang Tidak Perlu Diambil

| Kode / Crate TextureCraft | Lokasi (`.cache/texturecraft/`) | Alasan Ditolak (Dengan Bukti) |
|---|---|---|
| `texturecraft-render` + 62 shader WGSL | `crates/render/` | Menggunakan `wgpu = "30"` & `naga = "30.0.1"` (`.cache/texturecraft/Cargo.toml:55`, `crates/render/Cargo.toml:26,55`) sedangkan Aetheria memakai `wgpu = "24"` & `naga = "24"` (`core/aetheria-render/Cargo.toml:26,36`). Melanggar aturan single renderer `docs/ARAH-PENGERJAAN-RENDER.md:9`. |
| `texturecraft-ui-egui` (493 file) + `vendor/egui-phosphor` | `crates/ui-egui/`, `vendor/` | UI desktop egui `0.37` (terikat fork `storytold/egui.git` + `vello_cpu` + 13 git deps `craft-*` + crate OS window/eyedropper `winsafe`/`xcap`/`x11rb`/`zbus`). Aetheria memakai Tauri v2 + React. |
| `texturecraft`, `texturecraft-cli`, `texturecraft-web`, `texturecraft-automation`, `xtask` | `apps/*`, `crates/automation/`, `xtask/` | Aplikasi standalone, `clap` CLI, WASM UI app, dan `rmcp 3.5` MCP server kedua yang menduplikasi single-path `aetheria-engine` & `rig_studio`. |
| `texturecraft-engine` runtime (`Session`, `Document`, `commands.rs`) | `crates/engine/` | Duplikasi state/undo/command registry milik `aetheria-engine` & `material-lang`. Hanya resep JSON di `smart_masks.rs` yang dijadikan rujukan data. |
| `geom::{primitives, unwrap, camera}` | `crates/geom/src/{primitives,unwrap,camera}.rs` | Duplikasi langsung terhadap `forma-core::primitives`, `forma-core::uv` (LSCM+ARAP+policy `int4` milik Forma lebih unggul dari proyeksi planar `unwrap.rs`), dan `aetheria-render::camera`. |
| `formats` heavy I/O & `storytold/craft-libs` git crates | `crates/formats/Cargo.toml:12-38`, `.cache/texturecraft/Cargo.toml:72-100` | Menarik 9+ git crate eksternal (`craft-mesh`, `craft-usd`, `craft-psd`, `craft-materialx`, `craft-tcraft`, `craft-mcmat`, `craft-image-codecs`, `craft-zip`, `craft-cms`) serta `exr`/`icu_normalizer`/`cap-std` untuk format `.tcraft`/`.psd`/`.usd` di luar kebutuhan Aetheria. |
| `paint::text` | `crates/paint/src/text.rs` | Menarik `harfrust`, `skrifa`, `epaint_default_fonts` (~font/text shaping stack besar) hanya untuk cap teks — tidak relevan dengan kebutuhan baking/material saat ini. |
| `docs/brand/*` & font pihak ketiga | `docs/brand/`, `ATTRIBUTION.md:44-52`, `NOTICE:6-8` | **Hak cipta & merek dagang ArtCraft Team — bukan open source**; font memakai lisensi terpisah (`Ubuntu Font Licence 1.0`, `OFL 1.1`). |

---

## 8. Dependency, Performa, GPU Compatibility, dan Lisensi

### 8.1 Lisensi & Kepatuhan
- **Kompatibilitas Lisensi:** Kode TextureCraft dan konten proseduralnya berlisensi **`MIT OR Apache-2.0`** (`.cache/texturecraft/LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE:1-5`, `ATTRIBUTION.md:67-73`). Keduanya kompatibel dengan lisensi **`GPL-3.0-or-later`** milik AetheriaNexus (`Cargo.toml:32`).
- **Kewajiban Atribusi:** Setiap kode algoritma/file yang diadaptasi dari TextureCraft wajib menyertakan pemberitahuan hak cipta `Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors` dan mencantumkan lisensi `MIT OR Apache-2.0` di berkas `ATTRIBUTION.md` / header modul Aetheria terkait.
- **Dependensi Baru Minimal (Opsional):** Jika memilih crate `mikktspace = "0.3"` (`no_std`/WASM-safe, `crates/geom/Cargo.toml:15`) di `core/forma-core`, lakukan audit lisensi Cargo sebelum menyentuh `Cargo.toml`; alternatifnya implementasi MikkTSpace/tangen dapat ditulis langsung atau memakai crate tersebut secara tunggal. `crates/texel` & math `crates/core` membutuhkan **0 dependensi baru**.

### 8.2 Kompatibilitas Toolchain, Memory Safety & WASM
- **Edition & MSRV:** Porting dari Rust Edition `2024` ke `2021` (`MSRV 1.82` di `Cargo.toml:30`). Tidak ada fitur nightly/unsafe yang dipakai karena seluruh crate TextureCraft menegakkan `#![forbid(unsafe_code)]` dan `#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]` — lebih ketat daripada aturan `unwrap_used = "warn"` di `Cargo.toml:39`.
- **WASM Compatibility (`forma-wasm` & pure-CPU `material-core`):**
  - TextureCraft membungkus paralelisme per-tile melalui `rayon` (terlihat di `crates/{geom,bake,compose,paint}/Cargo.toml`) dan mendefinisikan `wasm-release` di `.cache/texturecraft/Cargo.toml:174-183`.
  - Karena `AGENTS.md` melarang penambahan dependensi yang merusak WASM atau mengubah `Cargo.toml` tanpa perlu, `material-core` dan `forma-core` wajib membungkus `rayon` di balik `#[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]` (atau menyediakan helper iterasi fallback sekuensial di target WASM) agar `cargo check -p forma-wasm` tetap hijau 100%.

### 8.3 Analisis Performa & Kompatibilitas GPU (`wgpu 24`)
- **Status performa pada HEAD `fe612af`:**
  1. `DilationMap` BFS multisumber `O(N)` + `diffuse_f32_pull_push` sudah **dipakai** di `image_buf.rs`, `bake.rs`, `maps.rs`, `paint.rs`, dan `layers.rs`.
  2. `TileImage` CoW 64×64 (`changed_tiles`) + `BelowCache` **belum diadopsi**; recompositing masih mengevaluasi seluruh peta.
  3. `STRIP_TEXELS` bounded SSAA **belum diadopsi**; `UvGBuffer`/`bake_mesh_maps` mengalokasikan buffer per resolusi penuh.
  4. `MeshBvh` 12-bin SAH sudah ada, tetapi **belum di-cache** di `Scene::CachedPart`; `surface_signals.rs` membangun BVH per pemanggilan, dan `spatial.rs`/`features.rs` masih memakai BVH privat.
  5. `bake_mesh_maps` masih **single-threaded** (tanpa `rayon`/feature `parallel`); AO/thickness pada 1K–2K px berpotensi lambat.
- **Kompatibilitas GPU (`wgpu 24` di `core/aetheria-render`):**
  - `toon.wgsl` dan `toon_gbuffer.wgsl` kini memiliki `@group(2) @binding(6) height_tex` dan mengonsumsi `extra_material = [has_height, height_scale, alpha_cutoff, surface_mode]`; `toon.wgsl` menerapkan parallax/POM pada `NprV2`. `alpha_cutoff` sudah dikonsumsi (bukan lagi hardcode 0.45), dan `surface_mode` diteruskan ke shader.
  - **Sisa:** `opacity_texture_idx` belum dikonsumsi; `alpha_blend` masih memilih `DrawKind::FacePatch` (melewati MToon/ORM/emissive); `double_sided` belum mematikan culling untuk `MToonNoOutline`.
  - Arsitektur `Tracer`/`RayScene` milik TextureCraft (`crates/bake/src/tracing/`) tetap relevan sebagai pola. `material-core` sudah memiliki trait `BakeTracer` + `CpuBakeTracer`; implementasi GPU `wgpu 24` belum dibuat.

---

## 9. Rencana Integrasi Bertahap

Setiap fase hanya dijalankan setelah persetujuan laporan audit ini dan wajib diverifikasi bertahap (`cargo check --workspace --tests`, `cargo test -p <crate>`, serta `cargo check -p forma-wasm`).

> [!NOTE]
> **Status per HEAD `fe612af`:** P0 **[SELESAI]**, P1 **[SELESAI sebagian]** (BVH/UV G-buffer/transfer/tangents/seams ada; `SurfaceTriMeshView` & ekstensi selector & cache `CachedPart` belum), P2 **[SELESAI sebagian]** (10-map baker + `DilationMap`/diffusion ada; `TileImage`/`ColorSpace`/`color_math` belum, baker belum tersambung ke engine), P3 **[SELESAI sebagian]** (blend/generator/layer/smart preset ada; `micro_detail`/filter nodes `Blur`/`SlopeBlur`/`Bevel`/`Warp` belum), P4 **[SELESAI sebagian]** (height/alpha_cutoff/surface_mode/tangents/mipmap sudah; opacity channel, `alpha_blend`, dan `double_sided` culling belum), P5 **[API selesai, integrasi UI/engine belum]**, P6 **[BELUM]**. Rujukan detail: §0.2 dan §0.3.

### P0 — Perbaikan Bug & Drift Kontrak Eksisting *(Prasyarat Sebelum Fitur Baru)* — **[SELESAI]**
- **File target:**
  - `grammar/aetheria_material.gbnf` (tambah `"mix"` pada `op-name` di `:30-37`)
  - `core/material-lang/src/lib.rs` (sinkronkan `SPEC_MATERIAL` di `:20-35` dengan `ir.rs`, selaraskan docstring spesifisitas di `:359`)
  - `core/material-core/src/noise3d.rs` (samakan batas `octaves` `:122` dengan `ir.rs:672`)
  - `core/material-core/src/procedural.rs` (terapkan `linear_to_srgb` konsisten dengan `bake.rs:420-422`)
  - `core/aetheria-engine/src/studio/character_style.rs` (konsumsi `ToonOverride::surface_mode`)
  - `core/aetheria-engine/src/studio/character_preview.rs` & `core/aetheria-engine/src/tool/rig_studio.rs` (pakai tangen hasil baker jika tersedia; siapkan jalur sidecar `.material.json` / `eval_material_doc` di `rig_studio`)

### P1 — Fondasi Geometri & Surface Signals pada Forma (`core/forma-core`) — **[SELESAI sebagian]**
- **File target baru / diperbarui:**
  - `core/forma-core/src/enhanced/bvh.rs` — `PolyMeshBvh` 12-bin SAH (`f64` recheck), migrasi pemanggil internal `surface_signals.rs`, `spatial.rs`, `features.rs`.
  - `core/forma-core/src/enhanced/surface_signals.rs` — tambah `bent_normals` (0 sinar ekstra) & `thickness` (inward BVH raycast) + sampling Hammersley cosine-weighted.
  - `core/forma-core/src/enhanced/tangents.rs` — kanonikalisasi quad-aware MikkTSpace corner tangents (`Vec<Vec<[f32; 4]>>`).
  - `core/forma-core/src/enhanced/surface_view.rs` — `SurfaceTriMeshView` baca-saja untuk rasterisasi & baking.
  - `core/forma-core/src/uv.rs`, `selector.rs`, `scene.rs` — `extract_uv_seams`, `partition_uv_islands`, `FaceSelector::{MatId, MaterialName, Lineage, UvIsland}`, `EdgeSelector::UvSeam`, dan `OnceLock` cache di `CachedPart`.

### P2 — Material Core: Fondasi Texel & 10-Map Baker (`core/material-core`) — **[SELESAI sebagian]**
- **File target baru / diperbarui:**
  - `core/material-core/src/{tile.rs,colorspace.rs,color_math.rs}` — `TileImage` CoW 64×64, `ColorSpace`/LUT sRGB, OKLab.
  - `core/material-core/src/image_buf.rs` — ganti `dilate_rgba_gutters` dengan `DilationMap` BFS 8-arah + `diffusion.rs` pull-push mip pyramid.
  - `core/material-core/src/gbuffer.rs` — `UvGBuffer` di atas `SurfaceTriMeshView` (per-texel `tri` + `bary` + seam-cross info).
  - `core/material-core/src/bake.rs` (atau submodul `core/material-core/src/bake/*.rs`) — port trait `Tracer`/`RayScene` + `CpuTracer`, high-to-low `FittedCage`/`ByMeshName`/`PreparedSkew`, baker 10 map (`Normal`, `WorldNormal`, `Id`, `AmbientOcclusion`, `Curvature` mesh+normal+`fix_seams`, `Position`, `Thickness`, `Height`, `BentNormal`, `Opacity`), perbaikan 4-tap normal UV derivative, serta perluasan `BakedMaterialMaps` & `MaterialBundle` (menambahkan `height: Option<TextureGray/Rgba>`, `opacity: Option<TextureGray>`, `alpha_mode`, `alpha_cutoff`, dan opsional `mesh_maps`).

### P3 — Material Core: Blend Modes, Filters, Projections & Smart Masks (`core/material-core` + `core/material-lang`) — **[SELESAI sebagian]**
- **File target:**
  - `core/material-core/src/blend.rs` — 32 `BlendMode` termasuk `rnm`.
  - `core/material-core/src/{ir.rs,evaluator.rs}` + `core/material-core/src/{filters/,masks/}` — tambah node `Filter` (`Blur`, `Sharpen`, `SlopeBlur`, `Warp`, `Levels`, `HistogramScan`, `Hsl`, `Bevel`, `HeightToNormal`), `Projection` (`Triplanar`, `Planar`, `Spherical`, `Cylindrical`), `UvBorderDistance` (EDT), `MicroDetail` (DoG + horizon micro-AO), `DrippingRust`, `Anchor`, serta kanal `EdgeWear`/`Dirt`/`ThinAreas`/`Direction` berbasis `BakedMaps`.
  - `core/material-core/presets/masks/*.json` — adaptasi 24 resep `smart_masks.rs` menjadi graf JSON generik (bebas object nouns).
  - `core/material-lang/src/lib.rs` & `grammar/aetheria_material.gbnf` — pembaruan grammar opsional mundur-kompatibel untuk smart mask, filter, & layer stack.

### P4 — Konsumsi `MaterialBundle` Lengkap di Aetheria Render (`core/aetheria-render`) — **[SELESAI sebagian]**
- **File target:**
  - `core/aetheria-render/src/mesh.rs` & `core/aetheria-engine/src/studio/character_preview.rs` — konsumsi langsung `corner_tangents` kanonik dari `forma-core`/`material-core`.
  - `core/aetheria-render/src/rigged_glb.rs` — ekspor `alphaMode` (`OPAQUE`/`MASK`/`BLEND`), `alphaCutoff`, `doubleSided`, `KHR_materials_emissive_strength`, dan ekstensi/channel height opsional.
  - `core/aetheria-render/src/gltf_model.rs` & `gltf_actor.rs` — baca `mat.alpha_cutoff()`, kalikan `roughness_factor`/`metallic_factor` pada tekstur ORM, pertahankan shading MToon/ORM/emissive saat alpha-blend (tidak dilempar mentah ke `FacePatch`), dan hormati `double_sided` pada culling pipeline (`renderer.rs:534`, `gbuffer_pass.rs:312`).
  - `core/aetheria-render/src/renderer.rs`, `gbuffer_pass.rs`, `shaders/toon.wgsl`, `shaders/toon_gbuffer.wgsl` — perbaiki mipmap `downsample_rgba_box` (sRGB linearize + normal renormalize), tambahkan konsumsi slot/kanal `height` (bump/POM opsional pada `NprV2`/`NprV3` tanpa merusak `Legacy`), dan pastikan AO/roughness/metallic/emissive/opacity aktif konsisten.

### P5 — 3D & Projected Painting *(Opsional / Terikat Kebutuhan Authoring Studio)* — **[API selesai, integrasi belum]**
- **File target:** `core/material-core/src/paint/` (`stroke.rs`, `brush.rs`, `raster.rs`, `visibility.rs` `EyeDepth`, `pickup.rs`, `commit.rs`) + command transaksional di `core/aetheria-engine/` + evaluasi bertahap 5 caller `decal_paint.rs` di `core/aetheria-render/` (hanya memindahkan kasus proyeksi 3D, mempertahankan rasterisasi kartu 2D `tiny-skia` bila lebih ringan).

### P6 — Channel Packing Ekspor & Opsional GPU Bake Tracer `wgpu 24` — **[BELUM]**
- **File target:** `core/material-core/src/pack.rs` (adaptasi murni 17 preset packer glTF/Unreal/Unity/Godot/Blender/OpenPBR tanpa `craft-*`) + opsional `core/aetheria-render/src/gpu_bake_tracer.rs` yang mengimplementasikan trait `material_core::bake::Tracer` di atas `wgpu 24`.

---

### Pemisahan Tegas: Fakta Terverifikasi vs Asumsi / Keputusan Terbuka

| Kategori | Poin Spesifik |
|---|---|
| **Fakta Terverifikasi (baseline `33ae227`, audit awal)** | 1. Commit TextureCraft teraudit adalah `cdc6386` (Edition `2024`, `wgpu 30`, `glam 0.30`, lisensi `MIT OR Apache-2.0`); AetheriaNexus `33ae227` memakai Edition `2021`, `MSRV 1.82`, `wgpu 24`, `glam 0.29`, `GPL-3.0-or-later`.<br>2. `crates/{core,texel,geom,bake,compose,paint}` tidak memiliki dependensi `wgpu` maupun `egui`; `crates/texel` berdependensi nol.<br>3. `forma-core::enhanced::surface_signals` (baseline) hanya menghitung `curvature`, `ao`, `boundary_dist`, `axis_height`, `edge_wear` per-vertex, tanpa `MeshBvh`, `bent_normals`, `thickness`, `TANGENT`, `UvSeam`/`UvIslandPartition`.<br>4. `material-core::bake` (baseline) menghasilkan `albedo` (+opacity alpha), `normal`, `orm`, `emissive`, dan tangen, tetapi tidak mengeluarkan `height`/`opacity` terpisah, 10 mesh maps, smart masks, atau 3D painting.<br>5. `aetheria-render` (baseline) tidak mengonsumsi `height`, `alpha_cutoff`, `double_sided`, dan melewatkan MToon/ORM saat `alpha_blend`.<br>6. Ada 8 bug/drift konkret pada pipeline material baseline (§3.4). |
| **Fakta Terverifikasi (HEAD `fe612af`, rekonsiliasi)** | 1. Seluruh 8 bug/drift baseline sudah diperbaiki dan diverifikasi (§3.4); `cargo test -p forma-core -p material-core -p material-lang --tests` serta `cargo test -p aetheria-render --test material_contract_tests` lulus; `cargo check --workspace --tests` selesai tanpa error.<br>2. Forma kini mengekspor `enhanced::bvh::MeshBvh`, `enhanced::uv_gbuffer::{UvGBuffer, compute_corner_tangents, extract_uv_seams, partition_uv_islands}`, `enhanced::transfer::{cage_reach, transfer_surface, hemisphere_occlusion_and_bent_normal, thickness_at}`, dan `surface_signals::{bent_normals, thickness}`.<br>3. Material Core kini memiliki `maps.rs` (10 `MeshMapKind`, `BakedMeshMaps`, `BakeTracer`/`CpuBakeTracer`, `bake_mesh_maps`), `blend.rs` (32 mode + `rnm`), `generators.rs` (16 `GeneratorKind`, 5 proyeksi, EDT), `layers.rs` + `presets/smart_{masks,materials}.json` (24/21), `paint.rs`, serta `image_buf::{DilationMap, diffuse_rgba_pull_push}`.<br>4. Tidak ada crate `texturecraft`/`mikktspace`/`rayon` yang ditambahkan ke `Cargo.toml`; adaptasi dilakukan in-tree dengan atribusi per-modul + `ATTRIBUTION.md` crate.<br>5. Renderer mengonsumsi `height` (POM di `toon.wgsl`), `alpha_cutoff`, `surface_mode`, tangen kanonik, serta memperbaiki mipmap sRGB.<br>6. Celah yang masih terbuka tercantum di §0.3 (penyambungan baker/paint ke engine, opacity/alpha-blend/double-sided, penyatuan BVH internal, modul P2/P6). |
| **Asumsi** | 1. Adaptasi `mikktspace = "0.3"` ke `forma-core` tidak berbenturan dengan target `wasm32-unknown-unknown` (*perlu verifikasi aktual `cargo check -p forma-wasm` pada tahap P1*).<br>2. Budget performa `compute_surface_signals` & `UvGBuffer` CPU cukup cepat untuk workflow authoring karakter Aetheria (aset 50k–100k tri di 512–1024 px) tanpa perlu langsung menulis compute baker `wgpu 24` di P2 (*harus diukur benchmark pada P2*). |
| **Keputusan Terbuka (Menunggu Persetujuan)** | 1. **Konsumsi `height` di `aetheria-render` (P4):** apakah profil `NprV2`/`NprV3` memakai *Parallax Occlusion Mapping / Bump* di fragment shader, *vertex displacement*, atau cukup micro-normal via Sobel+RNM agar selaras dengan lookdev *Anime Film Halus* (`docs/ARAH-PENGERJAAN-RENDER.md:13-34`)?<br>2. **Cakupan Fase P5 (3D Texture Painting):** apakah `rig_studio` / UI Studio membutuhkan tool brush/stempel 3D interaktif sekarang, atau prioritas berhenti setelah P0–P4 (perbaikan kontrak + `forma-core` signals/BVH/tangents + 10-map baker + smart masks + shader lengkap)?<br>3. **Dependensi `mikktspace` vs pure-Rust in-tree:** apakah `Cargo.toml` boleh menambah `mikktspace = "0.3"` untuk paritas glTF/wgpu penuh, atau diimplementasikan murni tanpa crate baru? |
