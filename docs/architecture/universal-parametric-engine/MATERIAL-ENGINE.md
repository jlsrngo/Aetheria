# Aetheria Material Engine (Prompt 33 — M0..M8)

Evolusi `core/material-core` + `core/material-lang` menjadi **Generic Geometry-Aware Material & Texture Synthesis Kernel** yang simetris dengan tiga kernel domain lain (`forma-core`/`forma-lang`, `rig-core`/`rig-lang`, `motion-core`/`motion-lang`), dengan tetap menjaga kunci bahasa `forma-core` / `forma-lang` (`B1`), batas dependensi crate inti (`B3`), dan kompatibilitas jalur karakter (`B5`).

## 1. Arsitektur Lapisan (M1–M7)

- **Lapisan Geometri (`core/forma-core`, M1):**
  - Overlay `core/forma-core/src/enhanced/surface_signals.rs` + `core/forma-core/tests/surface_signals_tests.rs` menghitung sinyal permukaan per-vertex deterministik dari `PolyMesh`: kurvatura rata-rata (`curvature`), ambient occlusion hemisfer BVH terpagu anggaran ray (`ao`), jarak normal tepi terbuka (`boundary_dist`), kedekatan tepi dihedral tajam (`edge_wear`), dan orientasi permukaan (`normal`, `up_dot`).
  - Terdaftar pada `scripts/forma-sync.mjs`, `core/forma-upstream.lock.json`, dan `core/forma-core/ATTRIBUTION.md`. `node scripts/forma-sync.mjs --check` lulus (`pin=5cecae8`, `crates=4`, `files=81`, `patched=12`, `overlays=24`).
- **Representasi IR & Preset Generik (`core/material-core`, M2 & M6):**
  - `core/material-core/src/{noise3d.rs, ir.rs, evaluator.rs, presets.rs}` mendefinisikan `MaterialGraph` DAG generik (`NodeOp`, `SurfaceSample`, `CoordSpace::{Object3D, World3D, TangentUV}`, `SdfFrame::Anchored`, validasi asiklik `[PERIKSA]`), bebas kosakata objek spesifik (`G7`).
  - **11 preset JSON bawaan** di `core/material-core/presets/`: `anchored_visage.json`, `anisotropic_alloy.json`, `anisotropic_fiber.json`, `dappled_organic.json`, `draped_weave.json`, `matte_subsurface.json`, `pebbled_hide.json`, `ringed_grain.json`, `veined_mineral.json`, `woven_bordered.json`, `woven_plain.json`.
  - `facial_surface.rs` direfaktor menjadi adaptor tipis di atas `anchored_visage.json` dengan gerbang kedalaman 3D kontinyu (`smoothstep(-1.15, -0.55, depth)`) dan penjangkaran `compute_mesh_front_anchor`.
- **Baker 3D Tangent-Space & LSCM UV (`core/material-core` + `aetheria-engine`, M3):**
  - `core/material-core/src/bake.rs` melakukan bake berbasis LSCM `PolyMesh` ke 4 channel terpisah (`albedo` sRGB, `normal` tangent-space OpenGL `+Y` via basis MikkTSpace-style Gram-Schmidt `tangent.xyz` & `tangent.w`, `orm` linear `[AO, Roughness, Metallic]`, `emissive` sRGB) lengkap dengan bleeding tepi chart deterministik.
  - `core/material-core/src/invariants.rs` mengukur G2/G3/G4/G9/G10; `core/aetheria-render/src/rigged_glb.rs` menghapus fallback proyeksi silindris `atan2` diam-diam; `core/aetheria-engine/src/studio/forma_texture_painter.rs` & `character_preview.rs` mengaitkan `unwrap_lscm_with_policy` + `bake_material`.
- **Bahasa Deklaratif `material-lang` & Grammar (`core/material-lang`, M4):**
  - `grammar/aetheria_material.gbnf`, `core/material-lang/src/lib.rs`, dan `core/material-lang/tests/lang_gates_tests.rs` menyediakan `MaterialDocument`, `eval_material_doc` transaksional dengan `[PERIKSA]` dan rollback `state_hash()`, serta resolusi binding deterministik (`Tag > Part > MatId > Group > All`) tanpa heuristik substring nama bagian.
  - Sidecar fixture karakter di `benchmarks/anime-quality/fixtures/{anime_ranger,chibi_mage}.material.json`.
- **Kontrak Multi-Channel GLB / glTF / `wgpu` (`core/aetheria-render`, M5):**
  - `Vertex::tangent: [f32; 4]` dan `compute_uv_tangents` di `core/aetheria-render/src/mesh.rs` & `gltf_skinning.rs`.
  - `rigged_glb.rs` & `gltf_model.rs` menulis dan membaca atribut `TANGENT`, `normalTexture`, slot ORM bersama (`metallicRoughnessTexture` + `occlusionTexture`), serta `emissiveTexture`.
  - Pemisahan `TextureColorSpace::{Srgb, Linear}`, 6 binding `@group(2)`, tekstur netral 1×1 bawaan, dan seragam `material_flags`/`emissive_factor` pada 5 shader WGSL (`toon.wgsl`, `toon_gbuffer.wgsl`, `outline.wgsl`, `shadow_25d.wgsl`, `shadow_depth.wgsl`).
- **Pembersihan Warisan (`core/material-core`, M7):**
  - Menghapus `profile.rs` (`LookdevProfile`, `SurfaceClass`) dan `groom.rs`; menandai `sdf_lighting.rs` serta `character_style::classify_material_class` sebagai `#[deprecated]`; memperluas pemindaian anti-noun `G7` ke seluruh `.rs` di `core/material-core/src/`.

## 2. Tabel Gate Kualitas (G1–G10: M0 Baseline → M8 Final)

| Gate | Deskripsi Uji | Baseline M0 | Hasil Akhir M8 | Status |
|---|---|---|---|---|
| **G1a** | `hollow L-box` corner inner AO ratio (`≤ 0.60×` open face) | Belum ada sinyal AO geometris | **`0.3618`** (`g1aPassed: true`) | Lulus |
| **G1b** | `bevel_box` edge-wear concentration ratio (`> 2.0×`) | Belum ada `edge_wear` | **`121168.6954`** (`g1bPassed: true`) | Lulus |
| **G1c** | Rok pendek vs panjang: delta jarak pita trim dari tepi terbuka | Proyeksi UV terdistorsi | **`0.00102 m` / `0.52 texel`** (`z < 0.20`, `g1cPassed: true`) | Lulus |
| **G1d** | Galat analitik `mean_curvature` bola R=1 & silinder R=1 | Belum ada `curvature` | Bola **`0.049%`**, silinder **`0.000%`** | Lulus |
| **G2** | Diskontinuitas tepi UV LSCM di semua preset (`max meanSeam ≤ 2.0`) | `maxSeamRatioLscm = 20.9108` *(8 legacy)* | **`0.7462`** *(terburuk `veined_mineral` G-ch across 11 preset)* | Lulus |
| **G3** | Densitas texel pada atlas 512² (bola, silinder, torus; `minPctInBand ≥ 90%`) | `100.00%` (`433.15` / `506.88` / `449.11` tpm) | **`100.00%`** (`428.74` / `504.32` / `438.68` tpm) | Lulus |
| **G4** | Kesesuaian normal TBN baked glTF vs analitik pada bidang sinus (`mean ≤ 3°`) | `16.86°` mean / `55.53°` max | **`100.00%` unit, `0.254°` mean / `0.329°` max** | Lulus |
| **G5** | Kontrak GLB multi-channel & pembacaan `gltf_model` (`G5a`/`G5b`/`G5c`) | 0 normal / 0 ORM / 0 AO / 0 tangent | **`g5a = true`, `g5b = true`, `g5c = true`** (`material_contract_tests` 2/2; `anime_ranger` 35/35 prim, `chibi_mage` 27/28 bertekstur + 28/28 tangent) | Lulus |
| **G6** | Render diferensial GPU headless `wgpu` (`Intel(R) UHD Graphics 620`, normal + AO + sRGB/linear) | Tidak terukur / tidak aktif di toon shader | **`g5c_and_g6_gpu_color_space_and_differential_normal_and_ao` ok** | Lulus |
| **G7** | Nol noun objek pada `material-core`/`material-lang`/`.gbnf` + preset JSON runtime | Terikat kelas objek di `profile.rs` | **`g7_new_ir_modules_have_zero_object_nouns`, `g7_material_lang_and_gbnf_have_zero_object_nouns`, `g7_loads_runtime_rust_patina_and_scaled_hide_json_without_rust_changes` ok** | Lulus |
| **G8** | `grammar/aetheria_material.gbnf` (`≤ 1500` token), 30 valid + 30 invalid `[PERIKSA]` + rollback invariance | Belum ada bahasa material | **`g8_grammar_spec_size_and_30_valid_30_invalid_plus_rollback` ok** | Lulus |
| **G9** | Bake 2× bit-identik & latensi bake 1024² graf ~40 node (37 node) | Belum ada graf IR | **`bitDeterministic: true`**, `bake1024Ms = 14598.06 ms` *(native debug; WASM compile ok, benchmark runtime WASM tidak diukur)* | Lulus |
| **G10** | Tanpa pencahayaan / pita highlight ter-bake pada `albedo` (`|corr(luma, AO)|` & zero highlight band) | Highlight band ter-bake di albedo | **`anisotropicFiberCorr = 0.0825`**, `matteSubsurfaceCorr = 0.0` (`g10Passed: true`) | Lulus |

## 3. Tabel Invarian (B1–B6) & Audit UV Runtime F4

| Invarian | Deskripsi | Hasil Verifikasi | Status |
|---|---|---|---|
| **B1** | `forma-lang` (`SPEC_PIPE`, `SPEC_COMPACT`, `forma_pipe.gbnf`, tabel argumen interpreter) bit-identik dengan M0 | `b1MatchesM0Baseline: true` (`specPipeHash=cc29ed6711dc0372`, `specCompactHash=239669c7819d62d1`, `formaPipeGbnfHash=86b4394d93c2ea7c`, `interpreterArgTablesHash=6fa335321da87f01`) + `prompt31_guards` ok | Lulus |
| **B2** | Seluruh suite uji crate inti tetap lulus tanpa regresi | `forma-core` `143/143`, `forma-lang` `61/61`, `forma-print` `76/76`, `motion-core` `18/18`, `rig-core` `4/4` (`material-core` `12/12`, `material-lang` `3/3`, `aetheria-render` `129/129` lib + `2/2` contract) | Lulus |
| **B3** | `cargo tree -p forma-core` hanya bergantung pada `{serde, serde_json, smallvec, thiserror}` | `forma-core` hanya bergantung pada `serde 1.0.229`, `serde_json 1.0.154`, `smallvec 1.16.3`, `thiserror 2.0.21` | Lulus |
| **B4** | Build `wasm32-unknown-unknown`, `clippy --no-deps`, dan kebersihan format kode baru | `wasm32` build 0 error; `clippy --no-deps -p material-core -p material-lang -p aetheria-render --tests` exit 0 (0 error, 0 warning baru pada file P33 di `material-core`); file baru terformat `rustfmt` (`material-lang` `fmt --check` exit 0; 556 file workspace lain berstatus pre-existing) | Lulus |
| **B5** | Paritas jalur `anime_quality` & tabel `character_style.json` tidak berubah | `anime_quality --phase p33_final`: `anime_ranger` (`35/35` prim, `35` MToon, `nanVerts=0`, `glbVerificationPassed=true`) & `chibi_mage` (`28/28` prim, `28` MToon, `nanVerts=0`, `glbVerificationPassed=true`); tidak ada perubahan skema gaya | Lulus |
| **B6** | `forma_auto_rig_scene` tetap kompatibel lewat delegasi ke pipeline baru | Berjalan bersih pada seluruh test & benchmark studio | Lulus |

**Temuan Audit UV Runtime (F4):**
Pada baseline M0, `FormaSceneSession` menghasilkan `PolyMesh` mentah dengan **`rawFormaAnyFaceHasUvs = false`** untuk 100% bagian `anime_ranger` (35 part) maupun `chibi_mage` (28 part), sehingga `rigged_glb.rs` sebelumnya menimpa koordinat UV melalui proyeksi silindris `atan2` tanpa `TANGENT`, `normalTexture`, `metallicRoughnessTexture`, ataupun `occlusionTexture`. Dengan M3+M5, LSCM unwrap menyematkan UV bersih berbatas margin sebelum ekspor dan `rigged_glb.rs` mengekspor tangent mikktspace-like beserta seluruh peta PBR/ORM ke GLB.

## 4. Visual Inspection Grid (D11)

- Grid hasil render `RigRenderer`: `benchmarks/material-quality/d11_visual_grid.png` (`report.json` → `d11VisualGrid.rendered = true`).
  - Crop 0: `draped_weave` pada lembaran kain berlipat (*folded sheet*).
  - Crop 1: `pebbled_hide` pada `hollow L-box` (AO sudut dalam).
  - Crop 2: `anisotropic_alloy` pada `bevel box` (*edge wear* + relief anisotropik).
  - Crop 3: `woven_bordered` pada rok tinggi (pita trim berbasis jarak dunia dari tepi terbuka).
  - Crop 4: `anime_ranger.forma` + `anime_ranger.material.json` (tampak 3/4).
  - Crop 5: `chibi_mage.forma` + `chibi_mage.material.json` (closeup wajah/busana dengan `anchored_visage`).
- Strip peta tekstur individu (albedo, normal, AO, roughness, metallic) tersimpan di `benchmarks/material-quality/strips/`.

## 5. Celah Terencana (P34 / P35)

- **P34 (Mesh-baked SDF & Screen-Space Polish):** Mengganti `sdf_lighting.rs` lama yang masih ditandai `#[deprecated]` dengan SDF wajah hasil bake mesh langsung, serta penambahan bloom / SSAO / multi-lobe SSS screen-space di `core/aetheria-render`.
- **P35 (Hair Shader & Curve/Strand Groom):** Penambahan highlight rambut anisotropik Kajiya-Kay / Marschner pada shader WGSL dan sistem groom curve/strand khusus setelah arsitektur kurva/permukaan rambut difinalisasi.
