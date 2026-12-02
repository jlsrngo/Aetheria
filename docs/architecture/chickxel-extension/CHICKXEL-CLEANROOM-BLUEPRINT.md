# Blueprint Teknis Implementasi Clean-Room: Adaptasi Arsitektur Chickxel ke Aetheria

> [!CAUTION]
> **Aturan Clean-Room & Lisensi (`GPL-3.0-or-later` vs Chickxel Source-Available):**
> Repo `1000Pro-1997/Chickxel` (`main`, setelah `v1.14.60`) menggunakan **Chickxel Source-Available License** (hanya untuk pemakaian pribadi; dilarang menyalin, mem-port baris-demi-baris, atau mendistribusikan kodenya).
> Seluruh spesifikasi di bawah ini adalah **rumus matematis, algoritma grafika standar, dan pola arsitektur clean-room** yang dipetakan ulang untuk stack Rust (`wgpu`, `axum`, `glam`, `tiny-skia`) + WGSL + React/TS Aetheria. Kolom **Rujukan Konsep Chickxel** disediakan semata-mata untuk verifikasi *behavior*, *edge case*, dan parameter desain — **dilarang menyalin kode sumber C# secara langsung**.

---

## 1. Master Mapping Rujukan 2-Arah (Aetheria ↔ Konsep Chickxel)

| Pilar | Target Baru di Aetheria | File Eksisting Aetheria yang Disambungkan | Rujukan Konsep di `1000Pro-1997/Chickxel` |
|---|---|---|---|
| **0. Fondasi OKLab** | `core/aetheria-rig/src/oklab.rs` | `core/aetheria-rig/src/lib.rs` | `src/Chickxel.Core/Pixelate/OkLab.cs`, `ColorDistance.cs` |
| **1. Raster → Quantized Region + Vector Outline → Smooth SVG/Cutout** | `core/aetheria-rig/src/raster_vectorize.rs` | `core/aetheria-rig/src/cutout_slice.rs`, `vector2d.rs`, `core/aetheria-engine/src/studio/rig_bridge/cutout_handlers.rs`, `tool/rig_studio.rs` | `src/Chickxel.Core/Pixelate/` (`Pixelator.cs`, `GridDetector.cs`, `PaletteBuilder.cs`, `PaletteEdits.cs`, `VectorOutline.cs`, `CleanLines.cs`, `PixelCleanup.cs`) |
| **2. 5-Tier G-Buffer Outline + Medoid SSAA (`NprV3`)** | `core/aetheria-rig/src/gbuffer_pass.rs`, `shaders/toon_gbuffer.wgsl`, `shaders/gbuffer_outline.wgsl`, `shaders/medoid_resolve.wgsl` | `core/aetheria-rig/src/renderer.rs`, `schema.rs`, `lib.rs` (`wgsl_shaders_validate_with_naga`) | `src/Chickxel.Core/Scene3D/` (`ModelRenderer.cs`, `ModelPixelPass.cs`, `ModelRenderSettings.cs`) |
| **3. Union-AABB Camera Fit + Hip-Height Retargeting** | `core/aetheria-rig/src/camera_fit.rs`, `core/aetheria-rig/src/gltf_clip_retarget.rs` | `core/aetheria-rig/src/camera.rs`, `gltf_model.rs`, `gltf_actor.rs`, `scene.rs`, `scene_assets.rs`, `schema.rs` | `src/Chickxel.Core/Scene3D/` (`ModelFrames.cs`, `ModelPose.cs`, `ModelAnimationImport.cs`) |
| **4. Part-Tree + `Skin` / `SkinPreset` + Single-Pass `PaletteSwap`** | `core/aetheria-rig/src/part_tree.rs` | `core/aetheria-rig/src/cutout_rig.rs`, `character_blueprint.rs`, `gltf_variant.rs`, `scene.rs`, `schema.rs` | `src/Chickxel.Core/Model/` (`ProjectParts.cs`, `SpriteProject.Tree.cs`, `SpriteProject.Skins.cs`), `Effects/PaletteSwapEffect.cs` |
| **5. Composable Effects (`MovePivot`, `HoldEnd`, `ClipToPrevious`, `Deferred`, Prefix Cache)** | `core/aetheria-motion/src/effects.rs`, `apps/public/script/aetheria-effects.js` (opsional) | `core/aetheria-motion/src/` (`contract.rs`, `runtime.rs`, `lib.rs`), `apps/public/script/` (`aetheria-stage.js`, `aetheria-motion.js`), `.aetheria/reference/AM_API.md`, `builtin_runtime.rs`, `film_static_server.rs`, `htmlStageBundle.ts` | `src/Chickxel.Core/Edit/` (`LayerEffects.cs`, `EffectRenderCache.cs`), `Model/Pivot.cs`, `Model/SpriteProject.Pivots.cs` |
| **6. Visual Markup Loop di Studio Preview** | `apps/src/components/studio/preview/StudioMarkupOverlay.tsx`, `studioMarkupExport.ts` (+ `.test.ts`) | `apps/src/components/studio/` (`htmlStageBridge.ts`, `HtmlFilmStage.tsx`, `HtmlMotionPlayer.tsx`, `StudioPreview.tsx`, `StudioPreviewHeader.tsx`), `WorkstationRightChat.tsx`, `ChatInputBox.tsx` | `src/Chickxel.App/Ai/` (`ImageMarkupWindow.cs`, `ChatImageInput.cs`, `AiCli.cs`), `Core/IO/ChatImageTokens.cs` |
| **7A. Zero-ML 256-Bit Visual Reference Search** | `core/aetheria-engine/src/studio/visual_hash.rs`, `core/aetheria-engine/src/tool/visual_search.rs` | `core/aetheria-engine/src/studio/asset_registry.rs`, `studio/mod.rs`, `tool/mod.rs`, `tool/catalog.rs`, `tool/profiles.rs` | `src/Chickxel.Core/References/` (`ReferenceAnalysis.cs`, `ReferenceSearch.cs`), `App/Ai/PixelTools.References.cs` |
| **7B. Scoped `/mcp` HTTP + `--mcp` Stdio Bridge + SSE Progress** | `core/aetheria-engine/src/mcp/` (`mod.rs`, `protocol.rs`, `scope.rs`, `http.rs`, `stdio.rs`) | `core/aetheria-engine/src/` (`main.rs`, `lib.rs`, `http_guard.rs`, `server_auth.rs`, `tool/profiles.rs`, `tool/render.rs`) | `src/Chickxel.App/Ai/` (`McpServer.cs`, `McpBridge.cs`, `ExternalAiDialog.cs`, `PixelTools.cs`) |
| **8. (Opsional) 2D-to-3D Smooth SDF + Naive Surface Nets** | `core/aetheria-rig/src/sdf_extrude.rs` (masa depan) | `core/aetheria-rig/src/mesh.rs`, `vector2d.rs` | `src/Chickxel.Core/Scene3D/` (`PixelModel.cs`, `PixelModelSmooth.cs`, `PixelModelGuide.cs`, `PixelModelPrimitive.DirectionalMesh.cs`) |

---

## 2. Fondasi Bersama: Ruang Warna Perseptual OKLab (`core/aetheria-rig/src/oklab.rs`)

Digunakan oleh **Pilar 1, 2, 4, dan 7A**. Menggunakan rumus standar Björn Ottosson (2020) dan metrik jarak perseptual.

### 2.1 Rumus Konversi & Gamut Mapping
1. **sRGB 8-bit (`u8`) → Linear (`[0, 1]`):** untuk $c = u / 255$:
   $$f_{\text{lin}}(c) = \begin{cases} c / 12.92 & c \le 0.04045 \\ ((c + 0.055)/1.055)^{2.4} & c > 0.04045 \end{cases}$$
2. **Linear RGB → OKLab** (clamp input $\ge 0$):
   $$\begin{aligned}
   l &= \sqrt[3]{0.4122214708 r + 0.5363325363 g + 0.0514459929 b} \\
   m &= \sqrt[3]{0.2119034982 r + 0.6806995451 g + 0.1073969566 b} \\
   s &= \sqrt[3]{0.0883024619 r + 0.2817188376 g + 0.6299787005 b} \\
   L &= 0.2104542553 l + 0.7936177850 m - 0.0040720468 s \\
   a &= 1.9779984951 l - 2.4285922050 m + 0.4505937099 s \\
   b &= 0.0259040371 l + 0.7827717662 m - 0.8086757660 s
   \end{aligned}$$
3. **OKLab → Linear RGB:**
   $$l' = (L + 0.3963377774 a + 0.2158037573 b)^3,\; m' = (L - 0.1055613458 a - 0.0638541728 b)^3,\; s' = (L - 0.0894841775 a - 1.2914855480 b)^3$$
   $$\begin{aligned}
   r &= 4.0767416621 l' - 3.3077115913 m' + 0.2309699292 s' \\
   g &= -1.2684380046 l' + 2.6097574011 m' - 0.3413193965 s' \\
   b &= -0.0041960863 l' - 0.7034186147 m' + 1.7076147010 s'
   \end{aligned}$$
4. **Linear → sRGB 8-bit:** clamp $c \in [0, 1]$; $v = 12.92 c$ jika $c \le 0.0031308$, else $1.055 c^{1/2.4} - 0.055$; hasil `round(255.0 * v).clamp(0.0, 255.0) as u8`.
5. **`shift_lightness(rgb, amount)`** ($\text{amount} \in [-1, 1]$ — untuk cel-colored outline & shade ramp):
   $$L' = \text{clamp}\!\left(\begin{cases} L(1 + \text{amount}) & \text{amount} < 0 \\ L + (1 - L)\text{amount} & \text{amount} \ge 0 \end{cases},\; 0,\; 1\right)$$
   - Cek `in_gamut(L', a, b)`: ketiga channel linear RGB di $[-\epsilon, 1+\epsilon]$ dengan $\epsilon = 10^{-4}$.
   - Jika keluar gamut, lakukan **16 iterasi binary search** atas faktor skala chroma $s \in [0, 1]$ untuk mempertahankan hue & lightness, kembalikan `oklab_to_srgb_u8(L', a * lo, b * lo)`.
6. **Metrik Jarak & Shade-Family Guard:**
   - **OKLab:** $d_{\text{OK}} = \sqrt{\Delta L^2 + \Delta a^2 + \Delta b^2}$.
   - **OKLCh Hue-Weighted** (`w_L=1, w_C=1, w_H=2`): $C_i = \sqrt{a_i^2+b_i^2}$, $\Delta C = C_1 - C_2$, $\Delta H^2 = \max(0, \Delta a^2+\Delta b^2-\Delta C^2)$, $d = \sqrt{(w_L\Delta L)^2 + (w_C\Delta C)^2 + (w_H\Delta H)^2}$.
   - **Shade-Family Priority:** saat query dan warna terdekat sama-sama kromatik ($C \ge 0.04$) namun beda hue $> 20^\circ$, ganti ke kandidat palet dengan $|\Delta L|$ terkecil ($\le 0.20$) yang satu keluarga hue ($\Delta H \le 20^\circ$, $C_y \in [C_x/2, 2 C_x]$).

---

## 3. Pilar 1: Raster → OKLab Quantized Region + Vector Outline → Smooth SVG / Cutout

**Tujuan:** Mewujudkan alur *"gambar raster / AI → kuantisasi warna & struktur grid/region bersih → LLM menamai & menghaluskan jadi SVG Bezier / 2.5D cutout rig yang tajam"*.

### 3.1 Kontrak & Titik Sambung di Aetheria
* **Modul baru:** `core/aetheria-rig/src/raster_vectorize.rs`
* **Hook eksisting:**
  * [cutout_slice.rs](../../../core/aetheria-rig/src/cutout_slice.rs#L15-L59): tambah `pub vectorize: Option<VectorizeOptions>` di `CutoutSliceOptions`, serta `pub svg_file: Option<String>` + `pub palette_hex: Vec<String>` di `CutoutSlicePart`.
  * [cutout_handlers.rs](../../../core/aetheria-engine/src/studio/rig_bridge/cutout_handlers.rs#L21-L83) & [rig_studio.rs](../../../core/aetheria-engine/src/tool/rig_studio.rs#L33-L540): tambah opsi `vectorize: Option<bool>`, `max_colors: Option<usize>`, `grid_snap: Option<bool>`, `outline_width_px: Option<f32>` pada `POST /api/studio/rig/cutout-slice` dan aksi `"cutout_slice"`.
  * Semua I/O tetap wajib melalui `resolve_isolated_path` / `contains_path` (AGENTS.md §4).

### 3.2 Algoritma Langkah-demi-Langkah & Konstanta Eksak

#### Tahap A (Opsional — untuk gambar AI bergaya pixel/mixel): Grid Scale Detection & DP `FitCuts`
* **Batasan skala:** `MAX_SCALE = 256`, `MAX_SPAN = 640`, `max_cell = (min(W, H) / 5).clamp(1, 256)`. Grid kandidat: mulai `3.0`, step `+0.25` ($s < 12$), `+0.5` ($12 \le s < 48$), `+1.0` ($s \ge 48$).
* **Adaptive Block Edge Map:**
  * Kekuatan tepi $S(t) = +\infty$ jika transparan↔opak, $0$ jika sama-sama transparan, else $\max(d_{\text{OK}}(t, t-1),\; 0.7 \cdot d_{\text{OK}}(t+1, t-2))$.
  * Threshold adaptif dari histogram 2048-bin (lebar `0.001`) pada baris/kolom genap: $\tau = \max(0.04,\; (\text{median} + 5 \cdot 1.4826 \cdot \text{MAD}) / 1000)$.
  * 1D Non-Maximum Suppression per baris/kolom → hitung histogram jarak antar-tepi `Pairs[d]` ($1 \le d \le 640$).
* **3 Estimator Skala:**
  1. `OutlineThickness` (`darkness = 0.24`, `min_samples = 30`, `max_run = 96`): hitung ketebalan garis gelap terluar + koreksi ekor *anti-aliasing* sub-pixel proyeksi terhadap interior `far = end + 3*dir`.
  2. `ColorEdges`: histogram panjang run (resolusi $0.5$ px, `RunEdge = 40` RGB, merge tepi $\le 2$ px) → skor Gaussian kernel $K(r, s) = \exp(-\frac{1}{2}(|r - ns| / \max(1, \sigma s \sqrt{n}))^2)$ terkoreksi *chance*.
  3. `BlockScale`: korelasi kosinus $\sum h[d]\cos(2\pi d/s) / \sum h[d]$ terhadap `Pairs[d]` dikurangi *chance* rata-rata lokal, dengan promosi kelipatan integer $k \in \{2, 3\}$ jika skornya $\ge \text{best} - 0.15$.
* **DP `FitCuts(e, lo, hi, scale, jitter = 0.15)`:**
  * Haluskan profil 3-tap $g[i] = 0.5 e[i] + 0.25 e[i-1] + 0.25 e[i+1]$; $\text{mean} = \text{avg}(g[\text{lo}..\text{hi}])$.
  * Rentang langkah $d_{\min} = \max(1, \text{round}(\text{scale}(1 - \text{jitter})))$, $d_{\max} = \max(d_{\min}+1, \text{round}(\text{scale}(1 + \text{jitter})))$, penalti kuadratik $\lambda = 16 \cdot \max(\text{mean}, 10^{-6})$:
    $$\text{best}[k] = \max_{d \in [d_{\min}, d_{\max}]} \left(\text{best}[k-d] + (g[p] - \text{mean}) - \lambda \left(\frac{d - \text{scale}}{\text{scale}}\right)^2\right)$$
  * *Confidence score:* $\text{clamp}((\text{mean}_{\text{cuts}} - \text{mean}_{\text{all}}) / \text{mean}_{\text{cuts}}, 0, 1)$.

#### Tahap B: Edge-Weighted OKLab Histogram & Auto-`k` K-Means + Distinct-Hue Guard
1. **5-bit RGB Binning:** `key = ((r >> 3) << 10) | ((g >> 3) << 5) | (b >> 3)`.
2. **Anti-AA Downweighting (`edge_weight = 0.25`, `darkness = 0.24`):**
   * Pixel gelap ($L_{\text{OK}} \le 0.24$) tetap berbobot `1.0`.
   * Pixel selain itu diturunkan bobotnya ke `0.25` jika bertetangga dengan transparan ATAU `is_blend(p, a, b)` (pada pasangan kiri–kanan atau atas–bawah):
     * Syarat `is_blend`: $\min(d_{\text{OK}}(p, a), d_{\text{OK}}(p, b)) \ge 0.05$, proyeksi $t = \frac{(p-a)\cdot(b-a)}{\|b-a\|^2} \in (0, 1)$, dan jarak ke segmen $d_{\text{OK}}(p, a + t(b-a)) \le 0.03$.
3. **OKLab K-Means Deterministik:**
   * Bobot klaster $w_i = \sqrt{\text{count}_i}$. Seed ke-0 = $\arg\max w_i$; seed ke-$c$ = $\arg\max (d_i^2 \cdot \sqrt{w_i})$. Maksimal **24 iterasi** Lloyd.
   * **Auto-`k` (`2..32`):** hitung rata-rata error $\text{err}[k]$ dan persentil ke-98 $\text{tail}[k]$. Ambil $\max(\text{elbow}, \text{tailK})$, di mana `tailK` adalah $k$ terkecil dengan $\text{tail}[k] \le 0.04$, dan `elbow` = $\arg\max_k (1 - x_k - y_k)$ pada kurva ternormalisasi.
4. **Representatif Asli + Proteksi Warna Mayor & Aksen Hue:**
   * Ambil warna piksel nyata dengan kerapatan tertinggi dalam radius `ModeRadius = 0.04` OKLab (bukan rata-rata pudar).
   * `keep_major_colors`: puncak lokal dengan share $\ge 1\%$ yang berjarak $> 0.02$ dari palet wajib masuk.
   * `keep_distinct_hues`: proteksi warna aksen kromatik ($C \ge 0.04$, beda hue $\ge 20^\circ$, luas $\ge 4$ bin, bukan *palette blend* berjarak $\le 0.02$ dari segmen 2 warna palet), maksimal 8 aksen.
5. **Non-Destructive Pin/Exclude (`PaletteEdits`):** simpan `source_colors` mentah sebelum kuantisasi; pin warna (`match_dist = 0.03`) menarik piksel yang `source_color`-nya lebih dekat ke pin, dan exclude memetakan ulang hanya piksel terdampak tanpa re-clustering.

#### Tahap C: Vector Outline (BFS Ink + Zhang–Suen + Douglas–Peucker/Arc) & Smooth Bezier SVG
1. **Ekstraksi Ink & Cleanup:**
   * BFS 4-terhubung dari tepi gelap ($L_{\text{OK}} \le 0.24$) hingga kedalaman `1.5 × thickness`, toleransi ink $\text{clamp}(3 \cdot \text{median}(\text{spread}), 0.04, 0.10)$.
   * **Zhang–Suen Thinning** (2 sub-pass sinkron: $2 \le B \le 6$, $A = 1$) → potong *spur* berderajat $1 \leftrightarrow \ge 3$ yang lebih pendek dari `max(cell, band)`.
   * **Cleanup berurutan:** `RemoveOrphans` (`OrphanMaxContrast = 0.18` OKLab — mata/highlight kontras tinggi aman!) → `FillHoles` (lubang 1px 4-terhubung) → merge region `< min_region_px` ke tetangga terdekat di OKLab → `TemporalMajority` (untuk multi-frame, toleransi `0.12` OKLab).
2. **Crack-Edge Contour + Curve Fitting → Smooth SVG & Crisp Cutout:**
   * Trace kontur *crack-edge* pada grid verteks $(W+1) \times (H+1)$ sehingga dua region bertetangga berbagi tepi tepat tanpa celah (*gap-free*).
   * Deteksi sudut tajam (`corner_angle_deg = 40°`) lalu lakukan fitting **Least-Squares Cubic Bézier (Schneider)** per span dengan error $\le \text{bezier\_error\_px}$ (atau **Least-Squares Arc Fitting** untuk kurva melingkar: $t = \sum a_i b_i / \sum b_i^2$, `tol >= 0.25`, `R ∈ [1.2, 10000]`).
   * **Output ganda untuk LLM & `CutoutRigSpec`:**
     1. `parts/part_XX.svg`: `<svg viewBox="0 0 W H">` dengan `<path data-palette-idx="k" fill="#RRGGBB" d="M... C... Z"/>` + stroke outline OKLab-darkened. **LLM bisa langsung membaca/mengedit path & warna semantiknya!**
     2. `parts/part_XX.png`: rasterisasi ulang ultra-tajam via `tiny-skia` (`render_scale = 2.0`) bebas noise JPEG/AI, langsung siap masuk `CutoutRigSpec` & Pilar 4 `PaletteSwap`, serta `vector2d::extrude_contour_plate` untuk plat 2.5D!

### 3.3 Struct Rust Target (`core/aetheria-rig/src/raster_vectorize.rs`)
```rust
pub struct VectorizeOptions {
    pub max_colors: usize,          // 0 = auto elbow (2..32)
    pub oklab_merge_dist: f32,      // default 0.03
    pub min_region_px: usize,       // default 8
    pub bezier_error_px: f32,       // default 0.75
    pub corner_angle_deg: f32,      // default 40.0
    pub outline_width_px: f32,      // default 1.5
    pub outline_darken_l: f32,      // default 0.50 (OKLab ShiftLightness)
    pub render_scale: f32,          // default 2.0 (tiny-skia crisp output)
    pub grid_snap: bool,            // true untuk input pixel/mixel
}

pub struct VectorizedRegion {
    pub palette_idx: usize,
    pub color_hex: String,
    pub color_oklab: crate::oklab::Oklab,
    pub area_px: usize,
    pub outer_path: Vec<CubicSeg>,
    pub holes: Vec<Vec<CubicSeg>>,
}
```

### 3.4 Skenario Verifikasi
* **Unit test:** `oklab` roundtrip error $< 1$ level 8-bit; `is_blend` menolak halo AA; `quantize_oklab_regions` mempertahankan warna mata/aksen kecil; `emit_svg` valid XML dengan `<path>` tertutup dan `tiny-skia` rasterizer menghasilkan alpha bersih.
* **E2E API:** `POST /api/studio/rig/cutout-slice` dengan `vectorize: true` pada gambar sheet karakter sintetis di `os.tmpdir()` → menghasilkan `parts/part_XX.svg` + `parts/part_XX.png` + `palette_hex`, lalu `cutout-bind` berhasil merender frame bersih tanpa error; uji jalur gagal (path di luar workspace ditolak `path_guard`).

---

## 4. Pilar 2: 5-Tier G-Buffer Stylized Outline & Medoid SSAA Resolve (`NprV3`)

**Tujuan:** Membuat garis luar & lipatan 3D anime di `aetheria-rig` tajam di segala sudut rotasi 360° tanpa *self-outlining* pada wajah/torso lengkung dan tanpa halo abu-abu MSAA.

### 4.1 Titik Sambung di Aetheria
* **Kode eksisting:** [renderer.rs](../../../core/aetheria-rig/src/renderer.rs#L23-L276) (`RenderProfile { Legacy, NprV2 }`, `DrawItem`, `ObjectUniform`, `MSAA_SAMPLES = 4`, `downlevel_defaults()` → **`max_color_attachments = 4`**!).
* **Catatan penting:** `Legacy` dan `NprV2` **wajib tidak berubah** demi tes regresi G7/K7. Tambahkan `RenderProfile::NprV3` (`"npr_v3"` di `schema.rs`).
* **Modul & shader baru:**
  * `core/aetheria-rig/src/gbuffer_pass.rs`
  * `core/aetheria-rig/src/shaders/toon_gbuffer.wgsl`
  * `core/aetheria-rig/src/shaders/gbuffer_outline.wgsl`
  * `core/aetheria-rig/src/shaders/medoid_resolve.wgsl`
  * Daftarkan ketiga WGSL ke `wgsl_shaders_validate_with_naga` di [lib.rs](../../../core/aetheria-rig/src/lib.rs#L184).

### 4.2 Arsitektur 4-Pass MRT (`sample_count = 1`, resolusi `ssaa_w = W * S`, `ssaa_h = H * S`, `S ∈ {1, 2}`)
* **Pass 0:** Shadow Depth (`shadow_depth_pipeline` eksisting).
* **Pass 1 (`toon_gbuffer.wgsl` — pas 4 Color Attachments, aman untuk `downlevel_defaults`):**
  * `@location(0)` `shaded_tex`: `Rgba8Unorm` (warna lit NprV2).
  * `@location(1)` `normal_tex`: `Rgba16Float` (view-space normal `.xyz` + linear view-Z `.w` ternormalisasi `1 / scene_radius`).
  * `@location(2)` `albedo_tex`: `Rgba8Unorm` (warna flat albedo *pre-lighting* + alpha).
  * `@location(3)` `object_id_tex`: `R32Uint` (ID objek dari `DrawItem.object_id`, atau ID komponen terhubung hasil **Union-Find** dengan *vertex welding* `1e-5 * radius` saat load mesh!).
  * Depth attachment: `gbuffer_depth_tex` (`Depth32Float`, `RENDER_ATTACHMENT | TEXTURE_BINDING`).
* **Pass 2 (`gbuffer_outline.wgsl` — 5-Tier Priority Cascade, 4-Connected Manhattan):**
  Untuk setiap pasangan piksel model `i` (coverage/alpha $\ge 0.5$) dan tetangga **Kanan** `(x+1, y)` / **Bawah** `(x, y+1)` `j`:
  * Urutkan kedalaman: `near` (lebih dekat kamera), `far` (lebih jauh), langkah unit `(stepX, stepY)` dari `far` menuju `near`.
  * **Rumus Slope-Predicted `DepthEdge`:**
    $$\text{ps} = \text{pixel\_size}(\text{far}),\quad z_{\text{pred}} = d[\text{far}] + \frac{n_{\text{far},x} \cdot \text{stepX} - n_{\text{far},y} \cdot \text{stepY}}{\max(n_{\text{far},z},\; 0.05)} \cdot \text{ps}$$
    $$\text{overlap} \iff d[\text{near}] < z_{\text{pred}} - (0.05 + 1.5 \cdot \text{ps})$$
    *(Permukaan lengkung halus memprediksi kedalaman tetangganya sendiri → **0 garis palsu**; lengan di depan torso menembus threshold → garis 1px tajam pada piksel `far`!)*
  * **Hierarki Prioritas (first-match wins):**
    1. **Tier 1 (Outer Silhouette):** dilasi 4-tetangga Manhattan `1..3 px` keluar/masuk dari mask alpha $\ge 0.5$.
    2. **Tier 2 (Inner Overlap):** jika `overlap` → gambar di piksel `far`.
    3. **Tier 3 (Object Boundary):** jika `object_id[i] != object_id[j]` → gambar di piksel `far` (menangkap sambungan menempel seperti poni–dahi & kerah–leher!).
    4. *(Barrier: jika `overlap` aktif tapi Tier 2 dimatikan, stop agar tidak muncul crease/color palsu.)*
    5. **Tier 4 (Normal Crease):** jika $\vec{n}_i \cdot \vec{n}_j < \cos(\theta_{\text{crease}})$ → gambar di piksel yang lebih miring (`min(n.z)`).
    6. **Tier 5 (Pre-Lit Albedo OKLab Edge):** jika $d_{\text{OK}}^2(\text{albedo}_i, \text{albedo}_j) > (\text{thresh} / 100)^2$ → gambar di piksel lebih gelap (`min(L)`), 100% kebal terhadap batas bayangan lighting!
  * **Pewarnaan Garis:** mode `Fixed` (RGB tetap) atau **`Darken`** memakai `oklab_shift_lightness(source_color, -outline_darken)` (default `0.50`) di WGSL → garis tinta anime natural!
* **Pass 3 (`medoid_resolve.wgsl` — Resolusi `W × H`):**
  * Untuk setiap blok $S \times S$ piksel di `outlined_ssaa_tex`, pilih **sampel medoid** yang meminimalkan $\sum_j \|\text{oklab}(c_i) - \text{oklab}(c_j)\|_2$ (atau untuk resolve normal: $\arg\max_k (\hat{n}_k \cdot \sum \hat{n}_m)$).
  * Hasilnya: garis tinta 1px tetap tajam tanpa halo kabur abu-abu.

### 4.3 Skenario Verifikasi
* **Unit / Shader test:** `wgsl_shaders_validate_with_naga` lulus 100%; unit test Rust untuk Union-Find connected-component object ID.
* **E2E Render:** Render turntable 360° karakter anime dengan `render_profile: "npr_v3"` vs `"npr_v2"`, verifikasi tanpa flicker, wajah lengkung bebas garis palsu, dan batas lengan–torso memiliki garis 1px tajam.

---

## 5. Pilar 3: Global Union-AABB Camera Fit & Hip-Height Ratio Retargeting

### 5.1 Global Multi-Frame Union-AABB Camera Fit (`core/aetheria-rig/src/camera_fit.rs`)
* **Titik sambung:** [camera.rs](../../../core/aetheria-rig/src/camera.rs#L9-L17), [schema.rs](../../../core/aetheria-rig/src/schema.rs#L531-L560) (`CameraBeat`), [scene.rs](../../../core/aetheria-rig/src/scene.rs#L439-L462).
* **Algoritma:**
  1. Sampling pose aktor target (atau semua aktor) pada $K$ titik waktu merata di $[t_{\text{start}}, t_{\text{end}}]$ (`fit_samples`, default `24`).
  2. Akumulasikan `WorldAabb { min: Vec3, max: Vec3 }` dari seluruh posisi sendi + radius kapsul anggota badan / bounding box mesh ter-skin.
  3. Proyeksikan 8 sudut `WorldAabb` ke basis kamera $(\hat{r}, \hat{u}, \hat{f})$ dari `(yaw_deg, pitch_deg)`. Hitung jarak minimum:
     $$d = \max_{i=0..7} \left(\frac{|p_i \cdot \hat{u}|}{(1 - m)\tan(\text{fov}_y / 2)} - p_i \cdot \hat{f},\; \frac{|p_i \cdot \hat{r}|}{(1 - m)\tan(\text{fov}_x / 2)} - p_i \cdot \hat{f}\right)$$
     dengan `margin` $m \in [0, 0.4]$ (default `0.08`).
  4. Simpan hasil `Camera3D` di cache `RigScene` untuk `CameraBeat { mode: "union_fit" }` → kamera 100% bebas *jitter* & karakter melompat/berputar tidak pernah terpotong tepi frame.

### 5.2 Hip-Height Ratio Skeletal Retargeting (`core/aetheria-rig/src/gltf_clip_retarget.rs`)
* **Titik sambung:**
  * [gltf_model.rs](../../../core/aetheria-rig/src/gltf_model.rs#L95-L110): simpan `pub rest_world_pos: Vec<Vec3>` (dari `compute_rest_world_transforms` yang saat ini dibuang di baris 338!) dan `pub rest_hip_height_m: f32` (`rest_world_pos[pelvis].y - min_y`, fallback `rest_height_m * 0.52`).
  * [gltf_actor.rs](../../../core/aetheria-rig/src/gltf_actor.rs#L137-L144): perbaiki `apply_world_skeleton_retarget` agar memakai rasio `model.rest_hip_height_m / (skel.props.pelvis_height * skel.scale)` pada ketiga sumbu `(dx, dy, dz)` (bukan hanya `rest_height_m / 1.65` dengan `dz = 0`).
  * Tambah `retarget_clip_path: Option<String>` di `ActorSpec` / `TimelineBeat` (`schema.rs`).
* **Rumus Retargeting Klip Eksternal (Mixamo / glTF → VRM / Rig Target):**
  1. **Normalisasi kunci tulang:** ambil substring setelah `:` atau `|` terakhir, lowercase; prioritaskan node yang masuk daftar `skins.joints`.
  2. **Rasio tinggi pinggul:**
     $$\text{ratio} = \frac{W^{(t)}_{\text{hip}, y} - \min_j W^{(t)}_{j, y}}{W^{(s)}_{\text{hip}, y} - \min_j W^{(s)}_{j, y}}$$
     (Fallback ke rasio panjang vektor translasi rest pinggul di world space jika selisih tinggi $\le 10^{-6}$, else `1.0`; clamp `[0.25, 4.0]`.)
  3. **Matriks konversi delta translasi akar (hanya untuk 1 node akar terdangkal `Hips`):**
     $$\Delta = \text{Lin}(W^{(s)}_{\text{parent}}) \cdot \text{Lin}(W^{(t)}_{\text{parent}})^{-1} \cdot \text{ratio}$$
  4. **Penerapan pada keyframe & tangent `CubicSpline`:**
     * Untuk indeks `k` pada track `CubicSpline` (format `[inTangent, value, outTangent]`): jika `k % 3 != 1` (tangent) → $v'_k = v_k \cdot \Delta$; jika `k % 3 == 1` (posisi) → $v'_k = t_{\text{rest}}^{(t)} + (v_k - t_{\text{rest}}^{(s)}) \cdot \Delta$.
     * Rotasi disalin dengan konjugasi basis rest-pose $(R^{(t)}_{\text{parent}})^{-1} R^{(s)}_{\text{parent}}$; channel `Scale` dibuang agar proporsi target tidak rusak.

---

## 6. Pilar 4: Part-Tree + `Skin` / `SkinPreset` + Single-Pass `PaletteSwap`

### 6.1 Titik Sambung di Aetheria
* **Modul baru:** `core/aetheria-rig/src/part_tree.rs`
* **Hook eksisting:**
  * [cutout_rig.rs](../../../core/aetheria-rig/src/cutout_rig.rs#L32-L93): tambah field opsional `#[serde(default)]` `part_tree`, `skins`, `skin_presets` pada `CutoutRigSpec` (100% *backward-compatible* dengan `aetheria.cutout_rig.v1`). Kunci cache tekstur diperluas dengan `skin_hash` (`cutout_tex_key(&img_path, skin_hash)` di [cutout_rig.rs](../../../core/aetheria-rig/src/cutout_rig.rs#L413-L549)).
  * [character_blueprint.rs](../../../core/aetheria-rig/src/character_blueprint.rs#L96-L105) & [schema.rs](../../../core/aetheria-rig/src/schema.rs#L242): tambah `skin_preset: Option<String>` dan `palette_swap: Option<PaletteSwapSpec>` pada `ActorSpec` dan `TimelineBeat`.

### 6.2 Struktur Data & Algoritma Single-Pass `PaletteSwap`
```rust
pub struct PartTreeNodeSpec {
    pub id: String,
    pub parent: Option<String>,
    pub slot: Option<String>,         // slot target untuk SkinSlotOverride
    pub bone: Option<String>,         // opsional ikat ke BoneId
    pub local_offset: [f32; 3],
    pub local_rot_deg: [f32; 3],
    pub local_scale: [f32; 3],
    pub z_order: i32,
    pub visible: bool,
}

pub struct SkinPresetSpec {
    pub id: String,
    pub label: String,
    pub skins: Vec<String>,           // overlay parsial: mis. ["expr_happy", "outfit_cyber"]
    pub palette_swap: Option<PaletteSwapSpec>,
}

pub struct PaletteSwapEntry {
    pub from: String,                 // "#RRGGBB"
    pub to: String,                   // "#RRGGBB" atau "#RRGGBBAA" (alpha=0 untuk erase)
    pub tolerance: f32,               // jarak OKLab (mis. 0.04)
    pub preserve_luma: bool,          // pertahankan ΔL shading cel
}
```
* **Validasi Part-Tree:** cek ID unik, deteksi siklus (*topological sort*), maks kedalaman `8`, gagal eksplisit dengan pesan `[PERIKSA]` bila slot/preset tidak ditemukan.
* **Single-Pass `PaletteSwap`:** pre-konversi semua `(from_lab, to_lab)` ke `Oklab`. Untuk tiap piksel opak, lakukan **1 kali scan** mencari kecocokan pertama/terdekat dalam `tolerance` lalu petakan langsung — sehingga tukar silang `A ↔ B` tidak saling menimpa (*no chaining*), dan bila `preserve_luma = true`, pertahankan selisih $\Delta L = L_{\text{px}} - L_{\text{from}}$ saat menulis warna `to` via `to_gamut_color`.

---

## 7. Pilar 5: Composable Effects (`MovePivot`, `HoldEnd`, `ClipToPrevious`, `Deferred`) + Prefix Cache

### 7.1 Titik Sambung di Aetheria
* **Rust (`core/aetheria-motion/`):**
  * Modul baru: `core/aetheria-motion/src/effects.rs` (diekspor di [lib.rs](../../../core/aetheria-motion/src/lib.rs)).
  * Hook: [contract.rs](../../../core/aetheria-motion/src/contract.rs) (`#[serde(default)] pub effects: Vec<EffectSpec>` pada `UniversalTimelineItem` / `UniversalObject`), [runtime.rs](../../../core/aetheria-motion/src/runtime.rs) (`UniversalFrameSnapshot.deferred_passes` + `evaluate_frame_with_cache`).
* **JavaScript (`window.AM` / `AetheriaStage`):**
  * [aetheria-stage.js](../../../apps/public/script/aetheria-stage.js) (`addLayer`, `resolveWorldState`, `render`) + [aetheria-motion.js](../../../apps/public/script/aetheria-motion.js) (`const API = { ... }`) + [AM_API.md](../../../.aetheria/reference/AM_API.md) (wajib sinkron untuk [motionHarnessSpec.test.ts](../../../apps/src/lib/motionHarnessSpec.test.ts)).
  * Bila ditambah file baru `aetheria-effects.js`, wajib daftarkan di [builtin_runtime.rs](../../../core/aetheria-engine/src/studio/builtin_runtime.rs), [film_static_server.rs](../../../core/aetheria-engine/src/studio/film_static_server.rs#L65-L82), dan [htmlStageBundle.ts](../../../apps/src/components/studio/htmlStageBundle.ts).

### 7.2 State Machine & Aturan Eksak
1. **Cumulative Pivot Propagation (`EffectMoves` + `movePivot: true`):**
   * Tuple state: `EffectMoves { shift: Vec2, sum: Vec2, min: Vec2, max: Vec2 }`.
   * Efek non-clipped: `sum += reported`; jika `movePivot`, `shift += reported`; perbarui bounds `[min, max]` dengan `sum`.
   * Efek clipped (`clipToPrevious: true`): `shift` & `sum` **tetap**; hanya perluas `[min, max]` dengan `sum + reported` (untuk menghitung padding otomatis agar efek tidak terpotong).
   * Sebelum mengeksekusi efek animasi berikutnya, suntikkan pivot efektif `effectivePivot = basePivot + moves.shift`.
2. **Delta-Pixel `ClipToPrevious` (`ClipGroup`):**
   * Jika efek anchor $i$ diikuti oleh $i+1$ yang memiliki `clipToPrevious: true`, simpan snapshot `before` sebelum efek $i$.
   * Setelah efek $i$ selesai (`anchored`), hitung mask piksel berubah `changed[p] = (before[p] != anchored[p])`; jika piksel terhapus (`changed && anchored.a == 0`), kosongkan `under[p]` agar gambar lama tidak bocor kembali.
   * Salin hanya piksel `changed` ke kanvas sementara `clip.layer`. Seluruh efek `clipToPrevious` berurutan berjalan di `clip.layer` (sehingga glow/percikan tetap boleh melebar keluar batas!), lalu di-komposit ke target hanya pada piksel yang berubah dari baseline.
3. **3-Phase Execution Order (Mencegah Rekursi):**
   * **Fase 1 (Immediate):** jalankan efek non-deferred berurutan; kumpulkan efek `deferred && clipToPrevious` ke daftar `clippedDeferred`.
   * **Fase 2 (Non-Clipped Deferred):** jalankan efek temporal seperti `afterimage` / `motionBlur` menggunakan hasil render frame sebelumnya (tanpa memicu rekursi deferred).
   * **Fase 3 (Clipped Deferred):** alokasikan `group.newLayer()` baru untuk tiap `(effect, group)` dan kompositkan hasilnya di atas target.
4. **`HoldEnd` State Machine:**
   * Untuk efek berjangka waktu `[t0, t1]` dengan `holdEnd: true` saat `t > t1`:
     * Jika konten/artwork layer **sama (linked)** dengan saat `t1` → kunci (*pin*) seluruh hasil evaluasi di `t = t1`.
     * Jika konten **berubah (unlinked)** dan efek memiliki `movePivot` → evaluasi perpindahan pada state `t1` lalu wariskan **hanya delta translasi + pivot shift-nya** ke konten baru.
5. **Prefix-Checkpointed LRU Render Cache:**
   * Cache LRU ber-anggaran byte + **`generation: u64`** monoton (naik tiap `clear()`; hasil render async yang *generation*-nya usang langsung dibuang pada `put()`).
   * **Syarat eligible checkpoint:** jumlah efek $\ge 2$ DAN tidak ada efek aktif yang `clipToPrevious && deferred`.
   * **Batas aman checkpoint (`i`):** `i < count - 1` DAN efek `i + 1` bukan `clipToPrevious` (tidak pernah memotong tengah-tengah `ClipGroup`). Saat parameter efek ke-$k$ diubah, sistem mundur mencari checkpoint terbesar $\le k - 1$ dan langsung melanjutkan dari sana!

---

## 8. Pilar 6: Visual Markup Feedback Loop di Studio Preview

**Tujuan:** User bisa pause frame video/motion di Studio Preview, mencoret tanda merah & menaruh pin komentar bernomor `#1 (42%, 68%)`, lalu klik **Kirim ke Agent** — mengirim **2 gambar** (frame bersih + frame bertanda merah) plus daftar koordinat terstruktur langsung ke LLM.

### 8.1 Alur Data & Titik Sambung Nyata di Aetheria
1. **Frame Capture menembus `<iframe sandbox="allow-scripts">`:**
   * Di [htmlStageBridge.ts](../../../apps/src/components/studio/htmlStageBridge.ts): tambah pesan `STAGE_MSG_CAPTURE_FRAME` dan `STAGE_MSG_CAPTURE_FRAME_RESULT`.
   * **Krusial (WebGL `preserveDrawingBuffer: false`):** di dalam handler sandbox, **panggil `window.renderAt(window.__aetheriaHostTime ?? 0)` secara sinkron tepat sebelum `ctx.drawImage(canvas, 0, 0)` / `toDataURL("image/png")`** pada microtask yang sama! Gabungkan semua `<canvas>` (dan inline `<svg>` via `XMLSerializer`) ke offscreen canvas maks sisi `1280px`.
   * Di [HtmlFilmStage.tsx](../../../apps/src/components/studio/HtmlFilmStage.tsx) & [HtmlMotionPlayer.tsx](../../../apps/src/components/studio/HtmlMotionPlayer.tsx): ekspos `captureCurrentFrame(): Promise<string | null>` (dengan fallback `<video>` untuk `ProxyVideoStage`).
2. **Overlay Anotasi Modular:**
   * Baru: `apps/src/components/studio/preview/StudioMarkupOverlay.tsx` — diposisikan persis seperti `<SafeZoneGuideOverlay>` memakai `(canvasOriginX, canvasOriginY, renderedW, renderedH)` dari [StudioPreview.tsx](../../../apps/src/components/studio/StudioPreview.tsx#L201-L324).
   * Alat: `Draw` (kurva Bezier merah `#EF4444`), `Pin` (pin bernomor `#1..#N` + editor catatan inline), `Erase`, `Undo`. Semua koordinat disimpan ternormalisasi `[0.0 .. 1.0]` sehingga tahan resize/zoom.
   * Tombol toggle "Markup" di `StudioPreviewHeader.tsx` otomatis memanggil `playerRef.current?.pause()` dan menonaktifkan pan/drag kanvas selama `markupMode === true`.
3. **Export Dual-Image & Sambungan ke Chat (`studioMarkupExport.ts` + `.test.ts`):**
   * Merender komposit `markedFrameDataUrl` (frame bersih + coretan merah + badge nomor tajam).
   * Format teks terstruktur:
     ```markdown
     [Studio Visual Markup — t=4.20s (frame 126), 1080×1920]
     - [Image #1]: Frame asli bersih
     - [Image #2]: Frame dengan tanda merah & pin komentar
     Catatan:
     #1 (42%, 68% | 454, 1306 px): Geser teks judul ke atas agar tidak menabrak karakter
     #2 (78%, 22% | 842, 422 px): Kurangi glow di sudut kanan atas
     ```
   * Dispatch `CustomEvent("aetheria:studio-markup-feedback", { detail: { text, files: [cleanPng, markedPng], autoSend } })` → ditangkap hook tipis di `WorkstationRightChat.tsx` / `ChatInputBox.tsx` → masuk jalur `POST /api/session/:id/prompt` eksisting (backend Rust di `ui_mapper.rs:459` sudah mendukung multimodal `data:image/png;base64,...`!).

### 8.2 Skenario Verifikasi
* **Unit test (Vitest):** `studioMarkupExport.test.ts` memverifikasi konversi koordinat ternormalisasi `(0..1)` → `(x%, y%)` & `(pxX, pxY)` serta pemformatan markdown pin.
* **E2E Playwright:** buka Studio Preview → klik Markup (pastikan player pause) → gambar 1 stroke + taruh 2 pin → klik Kirim → pastikan 2 lampiran PNG (`clean` + `marked`) + teks koordinat terkirim ke chat tanpa error console; uji pula saat stage kosong (tombol tampilkan pesan error ramah, tidak crash).

---

## 9. Pilar 7: Zero-ML 256-Bit Visual Search & Scoped `/mcp` + `--mcp` Bridge

### 9.1 Zero-ML 256-Bit Visual Reference Search
* **Modul baru:** `core/aetheria-engine/src/studio/visual_hash.rs` & `core/aetheria-engine/src/tool/visual_search.rs`.
* **Hook eksisting:** [asset_registry.rs](../../../core/aetheria-engine/src/studio/asset_registry.rs) (tambah `visual_hash_256: Option<String>` + `palette_top64`), [tool/mod.rs](../../../core/aetheria-engine/src/tool/mod.rs), [tool/catalog.rs](../../../core/aetheria-engine/src/tool/catalog.rs), [tool/profiles.rs](../../../core/aetheria-engine/src/tool/profiles.rs).
* **Algoritma & Rumus Eksak (Zero ML, Zero API Cost):**
  1. **Palet Top-64:** hitung frekuensi piksel opak per ARGB, ambil maks 64 warna teratas.
  2. **Siluet 256-Bit (`[u64; 4]`):** hitung tight opaque bbox `(X, Y, W, H)`; bagi menjadi grid $16 \times 16$; bit $i = 16 c_y + c_x$ bernilai `1` iff $2 \cdot \text{opaque} \ge \text{total}$ ($\ge 50\%$). Simpan big-endian di 4 `u64` (serialisasi 64 hex) + simpan `aspect = W / H`.
  3. **Jarak Siluet (`popcnt` hardware `u64::count_ones()`):**
     $$D_{\text{sil}}(A, B) = 0.8 \cdot \frac{\text{Hamming}(A, B)}{256} + 0.2 \cdot \min\!\left(1,\; \frac{|\ln(\text{aspect}_A / \text{aspect}_B)|}{\ln 4}\right)$$
  4. **Jarak Palet Dua Arah:**
     $$D_{\text{pal}}(A, B) = \frac{\text{OneWay}(A, B) + \text{OneWay}(B, A)}{2},\quad \text{OneWay}(X, Y) = \frac{1}{|X|} \sum_{c \in X} \frac{\min_{d \in Y} \|c - d\|_{\text{RGB}}}{\sqrt{3 \cdot 255^2}}$$
  5. **Skor Kemiripan Gabungan:**
     $$\text{Sim}(A, B) = 1 - \frac{D_{\text{pal}}(A, B) + D_{\text{sil}}(A, B)}{2}$$
     Jika dikombinasikan dengan pencarian teks BM25: $\text{Score} = 0.65 \cdot (\text{BM25}/\text{topBM25}) + 0.35 \cdot \text{Sim}$.
  6. **Isolasi:** Hanya mengindeks workspace aktif (`ref/extracted/frames/`, `img/`) dan `.aetheria/skills/*/assets/` — **dilarang keras** mengindeks `benchmarks/` (patuh AGENTS.md §1 & §4).

### 9.2 Scoped `/mcp` Streamable HTTP Endpoint + `aetheria-engine --mcp` Stdio Bridge
* **Modul baru:** `core/aetheria-engine/src/mcp/` (`mod.rs`, `protocol.rs`, `scope.rs`, `http.rs`, `stdio.rs`).
* **Hook eksisting:**
  * [lib.rs](../../../core/aetheria-engine/src/lib.rs): mount `.merge(mcp::router())` (`/mcp` `POST`/`GET`/`DELETE`) di bawah `cors_and_auth_middleware`.
  * [http_guard.rs](../../../core/aetheria-engine/src/http_guard.rs): tambah `Accept, Mcp-Session-Id, Mcp-Protocol-Version, Last-Event-ID` ke `ACCESS_CONTROL_ALLOW_HEADERS` dan `Mcp-Session-Id` ke `ACCESS_CONTROL_EXPOSE_HEADERS`.
  * [tool/profiles.rs](../../../core/aetheria-engine/src/tool/profiles.rs): tambah `ToolProfile::McpScoped(McpScope)` dengan 3 tier (`ReadOnly`, `StudioAuthor`, `StudioRender`) — secara default **menolak** `bash`, `codemode`, `task`, `webfetch` di level server (baik di `tools/list` maupun `tools/call`).
  * [main.rs](../../../core/aetheria-engine/src/main.rs): tambah flag `--mcp [--workspace <dir>] [--scope readonly|studio|render]`. **Aturan ketat stdio:** saat `--mcp` aktif, seluruh log wajib ke `stderr`, `stdout` murni JSON-RPC 2.0 per baris!
* **Zero-Restart Bridge & SSE Progress:**
  * Pada setiap baris JSON-RPC dari `stdin`, `stdio.rs` membaca ulang `~/.aetheria/engine-info.json` + `~/.aetheria/dev-server-password` (validasi loopback `127.0.0.1`/`localhost`) dan mem-forward via HTTP POST ke `/mcp` (atau fallback in-process `handle_local_request` jika daemon mati). Restart engine **tidak memutus** sesi Claude Code / Codex / Cursor.
  * Untuk tool berat (`render`, `extract_video_reference`, dll.) saat klien mengirim `Accept: text/event-stream` + `_meta.progressToken`: `http.rs` berlangganan `session::get_event_sender().subscribe()`, memfilter event `session.next.tool.progress` berdasarkan `callID`, memancarkan `notifications/progress` + `: keepalive` setiap **15 detik**, dan membatalkan task bila koneksi terputus.

---

## 10. Bonus (Opsional Masa Depan): 2D-to-3D Smooth SDF + Naive Surface Nets

Disimpan lengkap di sini bila suatu saat Aetheria ingin membuat fitur **"Sketsa 2D + Garis Panduan Vektor → Prop/Aksesoris 3D Mulus"** (`core/aetheria-rig/src/sdf_extrude.rs`):
1. **Sub-voxel refinement:** $f \in \{4, 3, 2\}$ diturunkan agar $(Wf)(Hf)(Df) \le 3{,}000{,}000$.
2. **2D Profile SDF (`Limit = 2.0`):** trace poligon tepi piksel (`[Right, Straight, Left]` untuk memisah sentuhan diagonal), inisialisasi parity even-odd scanline $\pm 2.0$, lalu hitung jarak segmen eksak.
3. **Convex-Hull Vector Guide Union:** untuk tiap garis panduan $(A, B, W)$, bentuk 8 sudut kotak $W \times W$ di $A$ dan $B$ → *Andrew's monotone chain* (heksagon miring) → union $\min(v, d_{\text{convex}})$ agar tangga piksel diagonal menjadi bidang 3D datar sempurna.
4. **3D CSG Composition:** irisan ($\max$) antar pandangan ortografis (`Front/Back/Left/Right/Top/Bottom`) atau fallback `Round` lathe ($|z - D/2| - \max(0.5, \sqrt{\max(0, r^2-dx^2)} \cdot \text{scale})$).
5. **Naive Surface Nets:** untuk tiap sel kubus dengan perubahan tanda, tempatkan 1 verteks pada rata-rata *zero-crossing* sisi kubus ($t = c_a / (c_a - c_b)$), dan hitung **normal halus analitik dari gradien beda pusat 8 sudut**:
   $$g_x = (c_1-c_0)+(c_3-c_2)+(c_5-c_4)+(c_7-c_6)$$
   (analog untuk $g_y, g_z$), lalu emit 2 segitiga per sisi grid yang berubah tanda dengan cek orientasi *cross product*.

---

## 11. Rekomendasi Urutan Eksekusi (Bertahap & Terisolasi)

Agar perubahan selalu *surgical*, mudah diverifikasi lewat `npm run test:fast`, dan langsung terasa dampaknya bagi pengguna:

| Urutan | Paket Pekerjaan | Crate / Layer | Dampak Langsung |
|---|---|---|---|
| **Fase A** | **Fondasi `oklab.rs` + Pilar 1** (Raster → OKLab Quantized Region → Smooth SVG & Crisp `tiny-skia` Cutout) | `aetheria-rig`, `aetheria-engine` | Menjawab langsung alur *"gambar → pixel/region bersih → LLM haluskan jadi SVG/cutout"*. |
| **Fase B** | **Pilar 6** (Studio Preview Visual Markup Loop: coret merah + pin `#1 (x%, y%)` → dual-image chat) | `apps/src` (UI) | Upgrade UX paling drastis untuk revisi video/motion bareng agen AI. |
| **Fase C** | **Pilar 2 & 3** (`NprV3` 5-Tier G-Buffer Outline + Medoid SSAA + Union-AABB Camera Fit + Hip-Height Retargeting) | `aetheria-rig` | Lompatan kualitas visual 3D anime & dukungan klip animasi Mixamo/glTF eksternal. |
| **Fase D** | **Pilar 4** (Part-Tree + `Skin` / `SkinPreset` + Single-Pass `PaletteSwap`) | `aetheria-rig` | Ganti ekspresi, kostum, dan skema warna karakter dalam 1 klik/baris JSON. |
| **Fase E** | **Pilar 5** (Composable Effects `MovePivot`, `HoldEnd`, `ClipToPrevious`, `Deferred` + Prefix Cache) | `aetheria-motion`, `window.AM` | Efek motion & VFX jauh lebih kaya, komposabel, dan cepat saat scrubbing. |
| **Fase F** | **Pilar 7A & 7B** (Zero-ML 256-Bit Visual Search + Scoped `/mcp` & `--mcp` Bridge) | `aetheria-engine` | Referensi visual otomatis tanpa biaya embedding + integrasi live Claude Code / Codex / Cursor. |
