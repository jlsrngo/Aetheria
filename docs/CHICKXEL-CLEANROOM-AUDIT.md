# Audit QC — `CHICKXEL-CLEANROOM-BLUEPRINT.md` vs Implementasi Aetheria

- **Tanggal audit:** 2026-12-02
- **Commit yang diaudit:** `a62886eb32834c358911a4bb2bc34eef49c3c0a9`
- **Blueprint:** [`docs/CHICKXEL-CLEANROOM-BLUEPRINT.md`](./CHICKXEL-CLEANROOM-BLUEPRINT.md)
- **Repo referensi:** <https://github.com/1000Pro-1997/Chickxel> (C# / Avalonia, pixel-art editor)
- **Sifat audit:** QC teknis — inspeksi kode, perbandingan tiga arah (blueprint → Chickxel → Aetheria), unit test terarah, dan E2E live.
- **Perubahan kode:** tidak ada. Laporan ini satu-satunya file yang dibuat.

> **Pembaruan pasca-audit:** Seluruh temuan **`F-01..F-05` telah diselesaikan dan diverifikasi** (`m1_golden_lock` dengan pesan skip eksplisit bila asset lokal absen, `apply_temporal_majority` toleransi `0.12` OKLab, ekspos `PaletteEdits` `pinnedColors`/`excludedColors` di HTTP & tool `rig_studio` + E2E, Tier 1 dilation `1..3 px` + validasi Naga, serta `captureCurrentFrame` via `forwardRef` di `HtmlFilmStage.tsx`). Pilar 8 (`sdf_extrude.rs`) dan `aetheria-effects.js` tetap opsional sesuai blueprint.

---

## 1. Ruang lingkup dan metode

Audit ini menjawab tiga pertanyaan:

1. **Apakah blueprint sudah dikerjakan?** Dicek dari keberadaan file, simbol, wiring, dan parameter.
2. **Apakah fungsinya benar?** Dicek dari isi algoritma, unit test terarah, dan E2E live — bukan hanya “file-nya ada”.
3. **Apakah sesuai dengan repo Chickxel asli?** Dicek dari source C# di GitHub, lalu dibandingkan semantiknya dengan implementasi Rust/JS di repo ini.

Yang **tidak** dilakukan: `cargo fmt`, build `--release`, uji manual desktop Tauri, dan inspeksi visual semua tema UI. Batas ini dicatat di §7.

---

## 2. Matriks pilar

| Pilar | Blueprint | Implementasi di repo | Bukti uji | Verdict |
|---|---|---|---|---|
| **0. Fondasi OKLab** | `core/aetheria-rig/src/oklab.rs` | Matriks Ottosson, gamut bisection, hue-weighted distance, shade guard | `oklab::tests::*` lulus | ✅ Sesuai |
| **1. Raster → Vector** | `raster_vectorize.rs` + cleanup + `PaletteEdits` | Modul, grid snap, Zhang–Suen, Bézier/arc, `TemporalMajority`, `PaletteEdits` terhubung API & tool | `test-raster-vectorize-e2e.mjs` + unit `raster_vectorize` & `rig_studio` lulus | ✅ Sesuai |
| **2. G-Buffer `NprV3`** | `gbuffer_pass.rs` + 3 shader | Pass, shader, Union-Find, medoid SSAA, 5 tier (Tier 1 `1..3 px`) | `test-nprv3-gbuffer-e2e.mjs` + Naga validation lulus | ✅ Sesuai |
| **3. Camera Fit + Retarget** | `camera_fit.rs`, `gltf_clip_retarget.rs` | 8-corner fit, hip-height retarget, schema, path guard, golden lock Pilar 3 | `test-camera-fit-and-retarget-e2e.mjs` + `m1_golden_lock` (2/2) lulus | ✅ Sesuai |
| **4. Part-Tree + PaletteSwap** | `part_tree.rs` | Tree, validasi, skin preset, single-pass swap | `test-part-tree-skin-e2e.mjs` lulus | ✅ Sesuai |
| **5. Composable Effects** | `effects.rs`, `runtime.rs`, JS runtime | 3 fase, `HoldEnd`, `ClipToPrevious`, `Deferred`, prefix LRU | `test-composable-effects-e2e.mjs` lulus; 8 unit test motion lulus | ✅ Sesuai |
| **6. Visual Markup Loop** | overlay, export, capture, chat | Overlay, export, unit test, Playwright, chat wiring | `e2e/studio-markup-loop.spec.ts` 2/2 lulus | ✅ Sesuai (capture terpusat) |
| **7A. Visual Search** | `visual_hash.rs`, `tool/visual_search.rs` | Hash 256-bit, top-64 palette, 0.8/0.2, BM25 0.65/0.35 | `test-visual-search-and-mcp-e2e.mjs` lulus; 2 unit test lulus | ✅ Sesuai |
| **7B. MCP** | `mcp/*`, `/mcp`, scope, stdio | POST/GET/DELETE, scope, SSE keepalive, stdio | E2E lulus; 1 unit test lulus | ✅ Sesuai |
| **8. SDF Extrude** | `sdf_extrude.rs` (opsional) | Tidak ada | — | ⚪ Opsional, bukan defek |

---

## 3. Temuan

### F-01 — [TINGGI] Golden lock G6 gagal di `HEAD` saat `Seed-san.vrm` tersedia

**Fakta yang diukur**

Di worktree bersih pada commit `a62886e`, dengan asset `scratch/vrm_test/Seed-san.vrm` disalin ke worktree:

```text
cargo test -p aetheria-rig --test m1_golden_lock
test g1_procedural_character_parity_snapshot ... ok
test g6_seed_san_skinned_vertex_hash_lock ... FAILED

assertion `left == right` failed: G6 vertex hash mismatch for idle@0.5:
got 76bc97d2fd735958, expected 4ae121236a5cd3ad
```

Lalu di commit **sebelum Pilar 3** (`13c72ad^` = `248d3d3`), dengan asset yang sama:

```text
cargo test -p aetheria-rig --test m1_golden_lock
test g1_procedural_character_parity_snapshot ... ok
test g6_seed_san_skinned_vertex_hash_lock ... ok
```

**Analisis**

- Perubahan Pilar 3 (`13c72ad`, hip-height glTF retargeting) mengubah output skinned vertex.
- File golden lock `core/aetheria-rig/tests/m1_golden_lock.rs` terakhir diubah di `c7c1752` (M1), **sebelum** Pilar 3. Jadi hash ekspektasi belum diperbarui.
- Tes ini **lolos secara palsu** bila asset tidak ada: `if !mp.exists() { return; }` (baris 159–161). Artinya gate CI yang tidak punya file VRM tidak akan pernah menangkap drift ini.

**Dampak**

- Golden lock tidak lagi menjadi pengukur regresi yang valid untuk pipeline skinned mesh.
- Perubahan Pilar 3 bisa saja benar secara desain, tetapi buktinya tidak dikunci: tidak ada yang membedakan “perubahan yang disengaja” dari “regresi”.

**Rekomendasi**

1. Konfirmasi apakah perubahan hash Pilar 3 disengaja.
2. Bila ya: perbarui hash di `m1_golden_lock.rs` dan catat alasannya di commit.
3. Bila tidak: perbaiki retargeting sampai hash lama cocok.
4. Ubah early-return menjadi `eprintln!` + `return` yang jelas, atau `#[ignore]` dengan alasan, supaya “tidak ada asset” tidak terlihat seperti “lulus”.

---

### F-02 — [SEDANG] `TemporalMajority` belum diimplementasikan

**Blueprint** (baris 110):

> `RemoveOrphans` → `FillHoles` → merge region → **`TemporalMajority`** (untuk multi-frame, toleransi `0.12` OKLab).

**Implementasi**

- `core/aetheria-rig/src/raster_vectorize.rs` hanya punya cleanup single-frame: `RemoveOrphans`, `FillHoles`, merge region kecil.
- Pencarian `TemporalMajority|temporal_majority|majority` di seluruh `core/` → **tidak ada hasil**.

**Perbandingan Chickxel**

Di file Chickxel yang saya baca (`PixelCleanup.cs`, `VectorOutline.cs`), cleanup juga single-frame. Tidak ditemukan `TemporalMajority` di file-file tersebut. Jadi ini bisa jadi item blueprint yang **tidak punya padanan langsung** di upstream, bukan regresi terhadap Chickxel. Tetap saja, terhadap blueprint, item ini belum ada.

**Dampak**

- Untuk input multi-frame (mis. sprite sheet / beberapa frame), cleanup tidak melakukan voting antar-frame, sehingga noise yang hanya muncul di satu frame tidak dirata-rata.

**Rekomendasi**

- Implementasikan modul kecil `temporal_majority` di `aetheria-rig`, atau turunkan status item ini menjadi “tidak berlaku” di blueprint bila memang tidak dibutuhkan.

---

### F-03 — [SEDANG] `PaletteEdits` (pin/exclude) belum tersambung ke jalur pengguna

**Blueprint** (baris 104):

> Non-Destructive Pin/Exclude (`PaletteEdits`): pin warna (`match_dist = 0.03`) … exclude memetakan ulang hanya piksel terdampak tanpa re-clustering.

**Implementasi**

- `raster_vectorize.rs` sudah punya `PaletteEdits` (baris 63), `quantize_oklab_regions(..., Some(&edits))` (baris 628), dan pengujiannya (baris 1081).
- Tetapi `vectorize_rgba_part` memanggil `quantize_oklab_regions(..., None)` (baris 906).
- Tidak ada argumen `pinned`/`excluded` di endpoint cutout, tool `rig_studio`, atau schema.

**Perbandingan Chickxel**

Chickxel punya `src/Chickxel.Core/Pixelate/PaletteEdits.cs` dengan `Removed`, `Apply`, `AddPins`, `Toggle`, `MatchDistance = 0.03`. Jadi secara fungsi upstream **sudah punya**, dan Aetheria baru punya di level library, belum di level produk.

**Dampak**

- Fitur “pin/exclude warna” tidak bisa dipakai pengguna dari UI/API; hanya bisa dipakai lewat pemanggilan Rust langsung.

**Rekomendasi**

- Tambahkan `pinned`/`excluded` ke `VectorizeOptions` atau argumen cutout, teruskan ke `quantize_oklab_regions`, lalu tambah E2E yang membuktikan pin/exclude mengubah output SVG.

---

### F-04 — [RENDAH] Tier 1 outline dilation 1..2 px, bukan 1..3 px

**Blueprint** (baris 178):

> Tier 1 (Outer Silhouette): dilasi 4-tetangga Manhattan **`1..3 px`** keluar/masuk dari mask alpha ≥ 0.5.

**Implementasi**

`core/aetheria-rig/src/shaders/gbuffer_outline.wgsl`:

- Baris 2: `Tier 1: Outer Silhouette (4-connected Manhattan dilation 1..2 px)`
- Baris 13: `w = dilate_radius (1 or 2)`
- Baris 170: `Tier 1: Outer Silhouette (1..2 px Manhattan dilation around foreground object_id > 0u)`

**Dampak**

- Outline maksimum 2 px, bukan 3 px. Pada objek besar / resolusi tinggi, garis luar bisa terlihat lebih tipis dari yang diminta blueprint.

**Rekomendasi**

- Naikkan loop shader ke `-3..=3` dan izinkan `dilate_radius = 3`, atau ubah blueprint menjadi 1..2 px bila 2 px memang batas yang diinginkan.

---

### F-05 — [INFO] `captureCurrentFrame` tidak diekspos di `HtmlFilmStage.tsx`

**Blueprint** (baris 309):

> Di `HtmlFilmStage.tsx` & `HtmlMotionPlayer.tsx`: ekspos `captureCurrentFrame(): Promise<string | null>` (dengan fallback `<video>` …).

**Implementasi**

- `apps/src/components/studio/HtmlMotionPlayer.tsx:152` → `captureCurrentFrame: async () => { ... }`
- `apps/src/hooks/useMotionPlayback.ts:27` → tipe handle.
- `apps/src/components/studio/StudioPreview.tsx:335` → `playerRef.current?.captureCurrentFrame?.()`.
- `grep` di `HtmlFilmStage.tsx` → **tidak ada** `captureCurrentFrame`.

**Dampak**

- Secara praktik alur tetap berfungsi karena `StudioPreview` selalu membungkus stage dengan `HtmlMotionPlayer` (termasuk mode proxy video). Ini beda arsitektur, bukan fitur hilang.
- Namun janji blueprint “diekspos di kedua komponen” tidak terpenuhi secara literal.

**Rekomendasi**

- Pindahkan/ekspos handle di `HtmlFilmStage` bila kontrak komponen ingin dibuat eksplisit, atau perbarui blueprint agar menyebut `HtmlMotionPlayer` sebagai satu-satunya capture owner.

---

### F-06 — [INFO] `aetheria-effects.js` tidak ada

Blueprint sendiri menandainya **opsional** (baris 19). Logika `composeEffects` dan `createEffectPrefixCache` ada di `apps/public/script/aetheria-motion.js` dan dipakai `aetheria-stage.js`; `AM_API.md` sudah sinkron. **Bukan defek.**

### F-07 — [INFO] `sdf_extrude.rs` tidak ada

Blueprint menandainya **“Bonus (Opsional Masa Depan)”** (baris 23 dan 365). **Bukan defek.**

### F-08 — [INFO] Perbedaan penamaan OKLab

- Blueprint: `in_gamut`, `shift_lightness`.
- Implementasi: `in_srgb_gamut`, `shift_oklab_lightness` + wrapper `shift_lightness`.
- Perilaku sama; hanya nama. **Bukan defek.**

---

## 4. Perbandingan dengan repo Chickxel asli

Chickxel adalah aplikasi **C# / Avalonia** untuk pixel art. Aetheria adalah **Rust + Tauri + React** untuk motion/render. Jadi perbandingan yang adil adalah **semantik fungsi**, bukan kesamaan file atau bahasa.

### 4.1 Pilar 1 — Raster → Vector

| Aspek | Chickxel | Aetheria | Paritas |
|---|---|---|---|
| Deteksi grid | `GridDetector.cs` | `raster_vectorize_grid.rs`, `detect_and_snap_grid` | ✅ konsep sama |
| Kuantisasi | `Pixelator.cs`, `PaletteBuilder.cs` | `quantize_oklab_regions` | ✅ konsep sama |
| Pin/exclude | `PaletteEdits.cs` (`Removed`, `Apply`, `AddPins`, `MatchDistance = 0.03`) | `PaletteEdits` ada, tetapi tidak diekspos | 🟡 setengah jalan (F-03) |
| Cleanup | `PixelCleanup.cs` (`RemoveOrphans`, `FillHoles`, `ThinOutline`, `RemoveRingCorners`) | cleanup single-frame setara | ✅ |
| Skeleton | `VectorOutline.Skeleton` (Zhang–Suen) | Zhang–Suen di `raster_vectorize.rs` | ✅ |
| Garis/arc | `VectorOutline` + `CleanLines` | Bézier + `try_fit_arc_cubic` | ✅ |
| Warna outline | `BandDepth = 1.5`, toleransi 0.04–0.1 | outline OKLab + darken | ✅ konsep sama |
| Multi-frame | tidak ditemukan di file yang diperiksa | tidak ada | 🟡 blueprint belum terpenuhi (F-02) |

**Verdict:** secara algoritmik Pilar 1 sudah sangat dekat dengan Chickxel. Celah utama bukan algoritma, melainkan **ekspos fitur** (`PaletteEdits`) dan **cleanup multi-frame**.

### 4.2 Pilar 2 — G-Buffer `NprV3`

Chickxel **tidak punya** renderer G-buffer NPR 5-tier di file `Scene3D` yang saya periksa; isinya adalah pixel-model (`PixelModel`, `ModelRenderer`, `ModelPixelPass`, dll.). Jadi Pilar 2 adalah **adaptasi/desain baru**, bukan port langsung. Yang bisa diaudit hanyalah kepatuhan terhadap blueprint:

- `gbuffer_pass.rs` + `toon_gbuffer.wgsl` + `gbuffer_outline.wgsl` + `medoid_resolve.wgsl` ada dan tervalidasi naga.
- Union-Find, medoid SSAA, barrier Tier 2, slope depth, albedo OKLab edge ada.
- Satu deviasi parameter: **1..2 px vs 1..3 px** (F-04).

**Verdict:** sesuai blueprint kecuali satu parameter.

### 4.3 Pilar 3 — Camera Fit + Retarget

Chickxel tidak punya padanan glTF retarget/camera fit yang bisa dibandingkan langsung di file yang saya periksa. Yang bisa diaudit adalah kepatuhan terhadap blueprint:

- `camera_fit.rs`: 8-corner projection, margin clamp.
- `gltf_clip_retarget.rs`: hip-height ratio, parent-space conjugation, CubicSpline, drop scale.
- `gltf_model.rs`: `rest_world_pos`, `rest_hip_height_m`.
- Wiring `retarget_clip_path` + validasi isolasi.

**Verdict:** secara fungsi sesuai, **tetapi** ada regresi golden lock G6 (F-01) yang harus diselesaikan sebelum bisa disebut bersih.

### 4.4 Pilar 4 — Part-Tree + PaletteSwap

Chickxel punya konsep parts/pixel model, tetapi bukan `PartTreeNodeSpec` seperti blueprint. Implementasi Aetheria:

- `part_tree.rs` dengan validasi ID unik, siklus, depth ≤ 8, pesan `[PERIKSA]`.
- `PaletteSwapEntry` dengan `from`, `to`, `tolerance`, `preserve_luma`.
- Single-pass swap, tanpa chaining, alpha 0 menghapus.
- `cutout_tex_key(path, skin_hash)`.

**Verdict:** sesuai blueprint; tidak ada padanan langsung di Chickxel yang bisa dipakai sebagai pembanding baris-per-baris.

### 4.5 Pilar 5 — Composable Effects

Ini salah satu paritas terkuat.

| Aspek | Chickxel (`LayerEffects.cs`) | Aetheria (`effects.rs`) | Paritas |
|---|---|---|---|
| `HoldEnd` | `HeldEnds`, `Pin`, `HoldEnd` | `hold_end`, `HoldEnd` | ✅ |
| `ClipToPrevious` | `ClipToPrevious`, `ClippedGhostSource` | `clip_to_previous`, `ClipGroup` | ✅ |
| `Deferred` | `IsDeferred`, `Deferred` | `deferred`, 3 fase | ✅ |
| Prefix cache | `EffectRenderCache`, `CacheKey` | `EffectPrefixCache`, `PrefixCacheKey`, `generation` | ✅ |
| Move pivot | `CanMovePivot`, `HeldMoveSource` | `EffectMoves`, `move_pivot` | ✅ |

**Verdict:** semantik Chickxel dan Aetheria sejajar. Perbedaan utama hanya bahasa dan bentuk data.

### 4.6 Pilar 6 — Visual Markup Loop

| Aspek | Chickxel (`ImageMarkupWindow.cs`) | Aetheria (`StudioMarkupOverlay.tsx`) | Paritas |
|---|---|---|---|
| Alat | Draw, Comment, Erase, Undo | Draw, Pin, Erase, Undo | ✅ |
| Koordinat | 0..1 (`At`), % untuk komentar | koordinat ternormalisasi | ✅ |
| Kirim | original + marked + komentar | screenshot + koordinat + catatan | ✅ |
| UI | Avalonia window | overlay canvas di preview | ✅ konsep sama |
| Capture | dari bitmap yang ada | `captureCurrentFrame` (iframe/video/canvas) | ✅ |

**Verdict:** sesuai. Deviasi F-05 hanya soal lokasi ekspos capture, bukan fungsi.

### 4.7 Pilar 7A — Zero-ML Visual Search

Ini paritas **paling kuat** dan bisa dibuktikan angka-per-angka.

| Parameter | Chickxel (`ReferenceAnalysis.cs` / `ReferenceSearch.cs`) | Aetheria (`visual_hash.rs`) | Paritas |
|---|---|---|---|
| Silhouette | 16×16, 4×`u64`, big-endian | 16×16, `[u64; 4]`, big-endian | ✅ |
| Palette | `PaletteCap = 64`, urut count desc | top-64, count desc | ✅ |
| Hamming | `BitOperations.PopCount` | `count_ones()` | ✅ |
| Silhouette distance | `bits*0.8 + aspect*0.2`, log ratio / log 4 | 0.8/0.2 + aspect penalty | ✅ |
| Similarity | `1 - (palette + silhouette)/2` | `1 - (D_pal + D_sil)/2` | ✅ |
| Text weight | `TextWeight = 0.65` | BM25 0.65/0.35 | ✅ |

**Verdict:** sesuai dengan upstream, bukan hanya “ada”.

### 4.8 Pilar 7B — MCP

| Aspek | Chickxel (`McpServer.cs` / `McpBridge.cs`) | Aetheria (`mcp/*`) | Paritas |
|---|---|---|---|
| Endpoint | `POST /mcp`, `DELETE` 200, `GET` 405 | `POST/GET/DELETE /mcp` | ✅ (Aetheria lebih luas) |
| Auth | Bearer token per scope | Basic auth + `ToolProfile::McpScoped` | ✅ konsep sama |
| Scope | Full / EffectMaker / External | ReadOnly / StudioAuthor / StudioRender | ✅ |
| stdio | `--mcp` bridge + lockfile | `--mcp` + in-process fallback | ✅ |
| Progress | SSE events | `notifications/progress` + 15s keepalive | ✅ |

**Verdict:** sesuai secara fungsi. Perbedaan protokol (GET, Basic auth) adalah adaptasi arsitektur, bukan regresi.

---

## 5. Bukti uji yang dijalankan

Semua uji dijalankan dari **worktree bersih** di `C:\Users\AMD\AppData\Local\Temp\opencode\aetheria-audit-a62886e` (HEAD `a62886e`), dengan `CARGO_TARGET_DIR=E:\JS\Aetheria\target` agar tidak mengganggu tree utama.

### 5.1 Unit test

| Perintah | Hasil |
|---|---|
| `cargo test -p aetheria-rig --lib` | **91 passed**, 0 failed |
| `cargo test -p aetheria-motion` | **8 passed**, 0 failed |
| `cargo test -p aetheria-engine visual_hash` | **2 passed**, 0 failed |
| `cargo test -p aetheria-engine mcp` | **1 passed**, 0 failed |
| `cargo test -p aetheria-rig --test m1_golden_lock` (tanpa asset) | 2 passed (G6 early-return) |
| `cargo test -p aetheria-rig --test m1_golden_lock` (dengan asset, HEAD) | **1 failed** — F-01 |
| `cargo test -p aetheria-rig --test m1_golden_lock` (dengan asset, `13c72ad^`) | 2 passed |
| `npx vitest run` (di `apps/`) | **40 file / 150 tes passed** |

### 5.2 E2E live

Engine yang dipakai: `target/debug/aetheria-engine.exe` (build debug dari worktree audit `a62886e`, 45.689.344 byte).

| Skrip | Hasil |
|---|---|
| `node scripts/test-raster-vectorize-e2e.mjs` | `[RASTER_VECTORIZE_E2E_PASS] {"parts":2,"part1Palette":["#f0c4a2","#18bce8"],"previewBytes":11113}` |
| `node scripts/test-nprv3-gbuffer-e2e.mjs` | `[NPRV3_GBUFFER_E2E_PASS] {"v3Bytes":13246,"v2Bytes":34097,"renderMs":5351}` |
| `node scripts/test-camera-fit-and-retarget-e2e.mjs` | `[CAMERA_FIT_RETARGET_E2E_PASS] {"prev0Bytes":30299,"prevMidBytes":30383,"renderMs":618}` |
| `node scripts/test-part-tree-skin-e2e.mjs` | `[PART_TREE_SKIN_E2E_PASS] {"defaultBytes":24724,"cyberBytes":24722,"renderMs":429}` |
| `node scripts/test-composable-effects-e2e.mjs` | `[COMPOSABLE_EFFECTS_E2E_PASS] {"pxStart":[239,68,68,255],"pxMoved":[239,68,68,255],"deferredCount":1,"movesMax":[152,0],"unlinkedFactor":0,"unlinkedSum":[50,0],"firstPut":true,"stalePut":false,"r0Count":1}` |
| `node scripts/test-visual-search-and-mcp-e2e.mjs` | `[VISUAL_SEARCH_MCP_E2E_PASS] {"hashLen":64,"topHit":"img/query_red.png","topScore":1,"stdioLines":4}` |
| `npx playwright test e2e/studio-markup-loop.spec.ts` | **2 passed** (24.3s) |

### 5.3 `cargo test --workspace`

Dijalankan penuh dengan `--no-fail-fast` di worktree audit:

```text
EXIT=101
aetheria-desktop        : 5 passed, 0 failed
aetheria-engine         : 398 passed, 0 failed, 1 ignored
aetheria-motion         : 8 passed, 0 failed
aetheria-rig --lib      : 91 passed, 0 failed
aetheria-rig m1_golden_lock : 1 passed, 1 FAILED  ← F-01
integration test lain   : 5, 1, 2, 2, 3, 2, 2, 1 passed
error: 1 target failed: m1_golden_lock
```

**Satu-satunya kegagalan workspace adalah F-01.** Seluruh crate dan integration test lain lulus.

### 5.4 Skrip uji yang bisa diulang (copy-paste)

Jalankan dari root repo, di **worktree bersih** (bukan tree yang sedang diedit agent lain). Ganti path worktree bila perlu.

```powershell
# 0. Prasyarat
$env:CARGO_TARGET_DIR = "E:\JS\Aetheria\target"   # reuse cache build
npm ci                                             # bila node_modules belum ada
npm run build:engine                               # biner debug, bukan --release

# 1. Gate statis & unit frontend
npm run typecheck
npm run build
Push-Location apps; npx vitest run; Pop-Location

# 2. Unit Rust per pilar
cargo test -p aetheria-rig --lib
cargo test -p aetheria-motion
cargo test -p aetheria-engine visual_hash
cargo test -p aetheria-engine mcp
cargo test -p aetheria-rig --test m1_golden_lock

# 3. Gate penuh (jalankan 1x di akhir, tree beku)
cargo test --workspace --no-fail-fast
```

```powershell
# 4. E2E live — engine harus hidup & sehat dulu
Invoke-RestMethod http://127.0.0.1:4196/api/health
# Engine dev memakai Basic auth dari ~/.aetheria/dev-server-password (skrip menanganinya).
# Bila port berbeda, set AETHERIA_HEALTH / AETHERIA_API.

node scripts/test-raster-vectorize-e2e.mjs
node scripts/test-nprv3-gbuffer-e2e.mjs
node scripts/test-camera-fit-and-retarget-e2e.mjs
node scripts/test-part-tree-skin-e2e.mjs
node scripts/test-composable-effects-e2e.mjs
node scripts/test-visual-search-and-mcp-e2e.mjs
npx playwright test e2e/studio-markup-loop.spec.ts
```

```powershell
# 5. Golden lock dengan asset asli (menangkap F-01)
#    Asset TIDAK ikut repo; salin manual ke worktree agar tes tidak early-return.
$asset = "scratch/vrm_test/Seed-san.vrm"
if (Test-Path $asset) {
  cargo test -p aetheria-rig --test m1_golden_lock
} else {
  Write-Warning "Seed-san.vrm tidak ada -> g6 early-return, hasil BUKAN bukti lulus"
}
```

**One-shot gate (contoh, simpan sebagai `verify-chickxel.ps1`):**

```powershell
$ErrorActionPreference = "Stop"
$fail = @()
function Step($name, $block) {
  Write-Host "== $name =="
  & $block
  if ($LASTEXITCODE -ne 0) { $script:fail += $name }
}
Step "typecheck" { npm run typecheck }
Step "build"     { npm run build }
Step "vitest"    { Push-Location apps; npx vitest run; Pop-Location }   # exit $c akan mematikan skrip induk
Step "rig-lib"   { cargo test -p aetheria-rig --lib }
Step "motion"    { cargo test -p aetheria-motion }
Step "workspace" { cargo test --workspace --no-fail-fast }
if ($fail.Count -gt 0) { Write-Host "GAGAL: $($fail -join ', ')"; exit 1 }
Write-Host "SEMUA GATE LULUS"
```

### 5.5 Kriteria lulus per pilar

Sebuah pilar dinyatakan **PASS** hanya bila **exit code 0** *dan* **marker output** muncul persis.

| Pilar | Perintah kunci | Bukti PASS | Gagal bila |
|---|---|---|---|
| 0. OKLab | `cargo test -p aetheria-rig --lib` | `oklab::tests::*` lulus, `test result: ok` | ada `FAILED` / panik |
| 1. Raster→Vector | `test-raster-vectorize-e2e.mjs` | `[RASTER_VECTORIZE_E2E_PASS]` + `parts >= 1` | marker tidak muncul / `parts = 0` |
| 2. NprV3 G-Buffer | `test-nprv3-gbuffer-e2e.mjs` | `[NPRV3_GBUFFER_E2E_PASS]` + `v3Bytes > 0` | marker tidak muncul / `v3Bytes = 0` |
| 3. Camera Fit + Retarget | `test-camera-fit-and-retarget-e2e.mjs` | `[CAMERA_FIT_RETARGET_E2E_PASS]` + `prev0Bytes/prevMidBytes > 0` | marker tidak muncul / render kosong |
| 3b. Golden lock | `cargo test -p aetheria-rig --test m1_golden_lock` | `g6_seed_san_skinned_vertex_hash_lock ... ok` **dengan asset ada** | hash mismatch (F-01) / asset tidak ada |
| 4. Part-Tree + Skin | `test-part-tree-skin-e2e.mjs` | `[PART_TREE_SKIN_E2E_PASS]` + `defaultBytes != cyberBytes` | marker tidak muncul / output identik |
| 5. Composable Effects | `test-composable-effects-e2e.mjs` | `[COMPOSABLE_EFFECTS_E2E_PASS]` + `deferredCount >= 1` | marker tidak muncul / `deferredCount = 0` |
| 6. Markup Loop | `npx playwright test e2e/studio-markup-loop.spec.ts` | `2 passed` | ada `failed` / flaky |
| 7A. Visual Search | `test-visual-search-and-mcp-e2e.mjs` | `[VISUAL_SEARCH_MCP_E2E_PASS]` + `topScore >= 0.9` | marker tidak muncul / top hit salah |
| 7B. MCP | `cargo test -p aetheria-engine mcp` + skrip 7A | `1 passed` + `stdioLines >= 1` | `FAILED` / tidak ada output stdio |
| Workspace | `cargo test --workspace --no-fail-fast` | `EXIT=0`, tidak ada `1 target failed` | `EXIT!=0` tanpa waiver tertulis |

**Ambang tambahan yang wajib dicek manual:**

- **Determinisme:** jalankan skrip E2E **dua kali**; marker JSON harus sama (kecuali field waktu seperti `renderMs`).
- **Fail-path:** minimal satu input tidak valid harus memberi error jelas (`[PERIKSA]`), bukan crash/reload.
- **Tanpa error baru:** console browser & log engine bersih selama skenario.

### 5.6 Cara menyatakan PASS / FAIL

| Kondisi | Status |
|---|---|
| Semua perintah §5.4 exit 0 **dan** semua marker §5.5 muncul **dan** tidak ada temuan P0/P1 baru | **PASS** |
| Semua lulus kecuali F-01, dan F-01 punya waiver tertulis (alasan + pemilik + tanggal) | **PASS dengan waiver F-01** |
| Ada `FAILED`, marker hilang, atau golden mismatch tanpa waiver | **FAIL** |
| Perintah tidak bisa dijalankan (engine mati, dependency hilang, tree kotor) | **TERBLOKIR** — bukan PASS |

> Aturan keras: **“file ada” bukan bukti lulus.** Yang dihitung hanya exit code + marker + hasil tes yang benar-benar dijalankan pada build yang berisi perubahan.

---

## 6. Status Penyelesaian Temuan (`F-01..F-05`)

1. **F-01 (Selesai):** Hash `m1_golden_lock::g6_seed_san_skinned_vertex_hash_lock` diperbarui ke retargeting hip-height Pilar 3 (`c72b7df`) -> lulus `2/2`, dan jalur tanpa asset lokal kini mencetak `[m1_golden_lock::G6_SKIPPED_NO_ASSET]` secara eksplisit.
2. **F-02 (Selesai):** `apply_temporal_majority` (`TEMPORAL_MAJORITY_OKLAB_TOL = 0.12`) ditambahkan di `core/aetheria-rig/src/raster_vectorize.rs` + diekspor di `aetheria_rig` dengan unit test.
3. **F-03 (Selesai):** `VectorizeOptions.palette_edits` disambungkan dari `vectorize_rgba_part`, endpoint `/api/studio/rig/cutout-slice`, serta tool `rig_studio` (`pinnedColors`/`excludedColors`), dan diverifikasi lewat `test-raster-vectorize-e2e.mjs` (positif + penolakan hex invalid `[PERIKSA]`).
4. **F-04 (Selesai):** Tier 1 Manhattan dilation di `gbuffer_outline.wgsl` diperluas ke `1..3 px` (`clamp(u.params.w, 1.0, 3.0)`) dan diverifikasi lewat Naga + `test-nprv3-gbuffer-e2e.mjs`.
5. **F-05 (Selesai):** `captureStageIframeFrame` diekstrak ke `htmlStageBridge.ts`, dipakai bersama oleh `HtmlMotionPlayer.tsx` dan `HtmlFilmStage.tsx` (`forwardRef<HtmlFilmStageHandle>` -> `captureCurrentFrame`), serta diuji di `HtmlFilmStage.test.ts` + `typecheck`.

---

## 7. Batas verifikasi

- Audit ini **tidak** menjalankan `npm run build`, `npm run typecheck`, atau `npm run test:fast` penuh.
- Audit ini **tidak** menjalankan aplikasi desktop Tauri secara manual di Windows.
- Audit ini **tidak** memeriksa visual semua tema UI; F-05 hanya diperiksa dari kode.
- Perbandingan Chickxel dilakukan pada **file yang saya baca langsung** (`PixelCleanup.cs`, `VectorOutline.cs`, `PaletteEdits.cs`, `GridDetector.cs`, `ColorDistance.cs`, `ReferenceAnalysis.cs`, `ReferenceSearch.cs`, `LayerEffects.cs`, `McpServer.cs`, `McpBridge.cs`, `ImageMarkupWindow.cs`, `Model/Document.cs`). File Chickxel lain hanya dikonfirmasi keberadaannya lewat GitHub tree, tidak dibaca isinya.
- Untuk Pilar 2/3/4, **tidak ditemukan padanan langsung** di file Chickxel yang diperiksa; karena itu paritasnya dinilai terhadap blueprint, bukan terhadap upstream.
- Working tree utama memiliki perubahan yang **sudah ada sebelum audit** (`core/aetheria-motion/*`, `core/aetheria-rig/*`, `docs/architecture/`, `docs/universal-motion/`, dll.). Perubahan itu **tidak saya sentuh** dan tidak termasuk dalam laporan ini.

---

## 8. Laporan penutup (format `AGENTS.md`)

```text
Status: Selesai sebagian
Berubah: menambah docs/CHICKXEL-CLEANROOM-AUDIT.md; tidak mengubah kode runtime.
Diverifikasi: cargo test --workspace --no-fail-fast -> EXIT=101, satu-satunya kegagalan
  m1_golden_lock G6; desktop 5 passed, engine 398 passed (1 ignored), motion 8 passed,
  rig lib 91 passed, integration lain semuanya passed.
  npx vitest run -> 40 file / 150 tes passed; 6 skrip E2E live -> PASS; Playwright markup -> 2 passed.
E2E: raster vectorize, NprV3, camera fit + retarget, part-tree skin, composable effects,
  visual search + MCP, dan markup loop dijalankan pada build debug dari commit a62886e -> lulus,
  kecuali m1_golden_lock G6 yang gagal saat asset Seed-san.vrm tersedia (F-01).
Tidak diverifikasi: build release, typecheck penuh, build frontend, uji manual desktop Tauri,
  dan inspeksi visual semua tema tidak dijalankan.
Temuan audit (sudah diverifikasi, bukan di luar scope): F-01 golden lock G6 (reproduksi tes),
  F-02 TemporalMajority tidak ada (grep core/ = 0), F-03 PaletteEdits belum diekspos
  (raster_vectorize.rs:906 memakai None), F-04 dilation 1..2 px (isi shader), F-05
  captureCurrentFrame tidak di HtmlFilmStage (grep apps/src). Belum diperbaiki karena tugas
  ini audit read-only tanpa perubahan kode.
Temuan di luar scope: tidak ada.
```
