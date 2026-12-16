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
| **Geometry (3D Modeling, Sculpt, Boolean, UV, IO, GeoNodes)** | `core/geometry` | **Aktif (sisa gap tersisa)** | PR #9 (`feat/geometry-gaps`) — register rinci di [`AUDIT-GEOMETRY-KODE-BLENDER.md`](AUDIT-GEOMETRY-KODE-BLENDER.md) |

---

## 1. Geometry (`core/geometry`) — Sisa Gap

Rincian lengkap per ID (`A1–F40`) ada di [`AUDIT-GEOMETRY-KODE-BLENDER.md`](AUDIT-GEOMETRY-KODE-BLENDER.md) (pada branch `feat/geometry-gaps`, PR #9):
- **Total register:** **53 CLOSED**, **43 PARTIAL** (masih ada residual), **64 OPEN**, **1 OUT-OF-SCOPE** (`F40 Bone Info`).

**Area prioritas tinggi yang tersisa:**
1. **Attribute Preservation (`A16`, `C7`, `F38`, + residual `B5`):** `E6` voxel remesh sudah selesai, tetapi masih ada ~25 titik rebuild (`inset`, `decimate`, `dual_mesh`, `solidify`, dll.) yang membutuhkan nearest-face + barycentric interpolation, serta transfer layer bernama/warna/tag/surface ref/generic attributes pada `ExactTri` (`B5`).
2. **Sculpt Core (`D2`, `D7`, `D8`, `D10–D12`, `D14–D21`, `D23`, `D26`, `D27`, + residual `D4`, `D9`):** Penyatuan semantik session vs stateless sculpt, Trim/Paint, brush topology/automask/falloff/modes, pose & Kelvinlet, persistent vertex mask (`D4`), serta cloth modes (`D9`).
3. **Boolean Solver Parity (`B1`, `B7`, `B10`, `B13`, `B15`, + residual `B3`, `B8`, `B12`):** Solver model, validasi PWN, Manifold solver, simetri validasi exact, kontrol toleransi coplanar.
4. **UV & Remesh (`E1`, `E3–E5`, `E7`, `E12–E15`, + residual `E8`, `E9`, `E16–E18`):** Voxel cavity/adaptivity/quad mode, UV packing & SLIM solver, ABF anchor-pair (`E8`), intra-chart overlap (`E9`).
5. **Mesh Ops, Subsurf/Curves/Deform, & IO/GeoNodes:**
   - **Mesh Ops (`A13`, `A26`, `A28`, + residual `A7–A30`):** Subdivide pattern family, connect/fit semantics, bare-edge representation (`A7`), asymmetric bevel (`A10`), corner seam collapse (`A15`).
   - **Subsurf/Curves/Deform (`C3–C6`, `C8–C10`, `C14–C17`, `C19`, `C25`, `C27`):** Field subsurf, adaptive/crease rules, NURBS/Bezier shaping, SimpleDeform/Shrinkwrap/curve-deform controls.
   - **IO & GeoNodes (`F7–F11`, `F13`, `F15`, `F17`, `F18`, `F21`, `F22`, `F24`, `F25`, `F31`, `F38`, `F39`, + residual `F4–F6`, `F14`, `F20`, `F23`, `F34–F37`):** Fidelitas FBX/USD/Alembic/PLY, generic attributes, STEP/3MF, `JoinGeometry` attrs, `StringToCurves`, tangent/joints/morph di GLB (`F5`).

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
