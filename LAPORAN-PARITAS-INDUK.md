# Laporan Paritas Induk — Aetheria vs Blender 5.3.1

> Dokumen induk ringkasan status paritas lintas-domain setelah pembersihan 21 laporan paritas/audit lama (PR #22). Kontrak arsitektur dan aturan modul per domain tetap merujuk ke [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) dan [`docs/`](docs/README.md).

---

## Ringkasan Status per Domain

| Domain | Crate Pemilik | Status | PR / Gate Terkait |
|---|---|---|---|
| **Grease Pencil (2D/3D)** | `core/geometry`, `core/render-gpu`, `core/scene-core` | **Selesai** | Dijaga CI `Grease Pencil Direct Blender 5.3.1 Parity` |
| **Physics & Motion** | `core/motion` | **Selesai** | Merged via PR #15 & PR #19 |
| **Rigging & Skinning** | `core/rigging` | **Selesai** | Merged via PR #16 |
| **Rendering (GPU & CPU)** | `core/render-gpu`, `core/render-cpu` | **Selesai** | Merged via PR #18 |
| **Audio & Loudness** | `core/audio`, `core/scene-core` (`video_export.rs`) | **Selesai** | Merged via PR #21 (two-pass FFmpeg `loudnorm` `-16 LUFS`) |
| **Shading & Material** | `core/material`, `core/render-gpu` | **Selesai (kecuali limitasi kontrak/lintas-crate)** | Merged via PR #17 & PR #20 |
| **Geometry (3D Modeling, Sculpt, Boolean, UV, IO, GeoNodes)** | `core/geometry`, `core/conditioning` | **Belum Selesai / Partial (CI Blocker + Gap Teknis A–F)** | PR #26 (`feat/geometry-zero-gap`) `BLOCKED` (`enhanced_remesh_tests` gagal di CI) — rincian lengkap di [`AUDIT-GEOMETRY-KODE-BLENDER.md`](AUDIT-GEOMETRY-KODE-BLENDER.md) |

---

## 1. Geometry (`core/geometry` & `core/conditioning`) — Status Paritas

Audit forensik ulang (2026-12-17, commit `f384f87b`) menarik klaim `161/161 CLOSED / 0 temuan` sebelumnya karena ditemukan kegagalan CI aktif, bug live E2E Blender 5.3.1, gap algoritma/atribut, dan asersi longgar di suite uji. Rincian file, baris, dan rencana perbaikan 5 batch ada di [`AUDIT-GEOMETRY-KODE-BLENDER.md`](AUDIT-GEOMETRY-KODE-BLENDER.md):
- **Blocker CI Aktif (PR #26):** `Rust Workspace Tests` (`run 49951689969`) gagal di `core/geometry/tests/enhanced_remesh_tests.rs:68` (`e3b_e3c_cylinder_and_sphere_volume_and_determinism`: `silinder vol_rel_err=0.548% > 0.5%`).
- **Anomali Live E2E Blender 5.3.1:** Export `.abc` menghasilkan `uvs=0 cols=0` di Blender; export `.ply` menghasilkan `uvs=0`; `follow_active_quads` (`0.21755` vs `0.19355`) punya bug jarak diagonal (`let _ = anchor;`); `smart_uv_project` (`0.5891` vs `0.6358`) snap ke sumbu kardinal; `cube_project` default memanggil packing; `Remesh` belum punya `octree_depth` dualcon (`v=386` vs `v=296`) maupun Quadriflow asli di `RemeshMode::Quad`; selisih topologi pada `decimate_05` (`112` vs `90`) & `skin_l_elbow` (`16v/14f` vs `28v/26f`).
- **Gap Kode Utama (`Slice A–F`):** Hilangnya `color_layers` di `ops/`, `modifiers/`, dan Exact Boolean (`imesh.rs`), bug `subdivide_edges_ex` (`Path`/`StraightCut`), `spin_verts_ex` membuat sekat internal, `Subsurf` mengabaikan `uv_smooth`/`quality` dan merusak `Point` `NamedAttribute` pada quad/ngon, `SimpleDeform bend` mengabaikan `limits`, ~15 mode Sculpt men-clamp `direction < 0` menjadi no-op & Dyntopo tidak menyinkronkan `sculpt_mask`, `GeometryNodeGraph` terputus dari `lang/`, multi-spline `AttributedCurve` rusak, `CurveToMesh` mengabaikan `radius`/`tilt`, `StringToCurves` masih tabel garis ASCII, `Bone Info` (`F40`) absen, serta belum ada writer `.usdc` / rig+animasi FBX / tekstur GLB di `core/geometry/src/core/io/`.
- **Kelemahan Suite Uji:** Seluruh `blender_golden.rs` masih `#[ignore]`, banyak skenario hanya mengecek AABB/volume toleransi besar (hingga `1.25`) atau mem-print angka golden tanpa `assert`, dan `openvdb_real_fixtures_parse` menelan error pada 4 dari 6 fixture.

---

## 2. Shading / Material (`core/material` & `core/render-gpu`) — Sisa Setelah PR #20

- **Dikunci oleh kontrak / test saat ini:**
  - `WGSL Noise`, `Bevel`, `SkyTexture` (Nishita/HosekWilkie): sengaja ditolak dengan `[CHECK]` agar tetap di CPU bake sesuai kontrak test.
  - `agx_tonemap = false` default (`MAT-05`): sengaja opt-in di `render-gpu` agar Priority #1 Smooth Anime Film dan test NPR tetap hijau.
- **Limitasi arsitektur lintas-crate / `Cargo.toml`:**
  - **WGSL GPU Texture Binding (`MAT-02` / `MAT-03` / `MAT-07`):** `ImageTexture` / `EnvironmentTexture` / `Bump` di WGSL, serta normalisasi `TexCoord::Generated` di WGSL (ABI `eval_graph` 14-argumen di `render-gpu`).
  - **`MAT-04` Path-Traced Indirect Bake:** `bake_material_pass` menghitung pass dari `EvalResult + SurfaceSignals`, belum menjalankan multi-bounce path-tracing `render-cpu` untuk indirect color bleeding.
  - **`MAT-06` EXR:** `core/material/Cargo.toml` hanya mengaktifkan feature `png` (`.hdr` RGBE sudah ditambah di PR #20; EXR sudah tersedia di `render-cpu`).
- **5 node khusus Blender 5.3.1 yang tidak relevan / belum ada:** `ShaderNodeScript` (OSL compiler), `OutputLight` / `OutputLineStyle`, serta 3 node EEVEE custom light-loop (`LightAccumulation`, `LightEvaluation`, `ShadowRaycast`).

---

## 3. Dokumen Kanonik yang Dipertahankan

- [`AGENTS.md`](AGENTS.md) — Aturan kerja & batas kepemilikan crate
- [`README.md`](README.md) — Ringkasan proyek
- [`AUDIT-GEOMETRY-KODE-BLENDER.md`](AUDIT-GEOMETRY-KODE-BLENDER.md) — Register gap Geometry
- [`docs/`](docs/README.md) — Kontrak arsitektur & domain (`ARCHITECTURE.md`, `GEOMETRY.md`, `CONSTRUCTION.md`, `RIG.md`, `MOTION.md`, `MATERIAL.md`, `RENDER.md`, `STUDIO.md`)
