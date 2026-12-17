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
| **Geometry (3D Modeling, Sculpt, Boolean, UV, IO, GeoNodes)** | `core/geometry`, `core/conditioning` | **Selesai (`161/161 CLOSED`, `0 PARTIAL`, `0 OPEN`; `F40 Bone Info` out-of-scope)** | `feat/geometry-zero-gap` — [`AUDIT-GEOMETRY-KODE-BLENDER.md`](AUDIT-GEOMETRY-KODE-BLENDER.md) (33/33 live Blender 5.3.1 E2E, 0 findings) |

---

## 1. Geometry (`core/geometry` & `core/conditioning`) — Status Paritas

Rincian lengkap per ID (`A1–F40*`) ada di [`AUDIT-GEOMETRY-KODE-BLENDER.md`](AUDIT-GEOMETRY-KODE-BLENDER.md) (pada branch `feat/geometry-zero-gap`):
- **Total register:** **161 CLOSED**, **0 PARTIAL**, **0 OPEN**, **1 OUT-OF-SCOPE** (`F40 Bone Info`).
- **Slice A (`A1–A30` — Mesh Ops):** **100% CLOSED** (Batches G1–G3, G9 — attribute preservation, bevel, solidify, subdivide, extrude, inset, bisect, knife, symmetrize, poke, vertex group gates).
- **Slice B (`B1–B16` — Boolean):** **100% CLOSED** (Batch G4 — Exact IMesh / Coplanar / PWN / Manifold / attribute transfer).
- **Slice C (`C1–C28` — Subsurf / Curves / Deform):** **100% CLOSED** (Batches G5–G6 — Catmull-Clark crease/limit/boundary, NURBS/Bezier, SimpleDeform/Lattice/Shrinkwrap/CurveDeform).
- **Slice D (`D1–D27` — Sculpt):** **100% CLOSED** (Batches G7–G8 — unified `SculptSession`/brush kernels, Kelvinlet/Pose/Cloth/Trim/Paint, masks, face sets, automasking).
- **Slice E (`E1–E22` — Remesh / UV / Normals):** **100% CLOSED** (Batch G9 — Voxel/Blocks/Smooth/Sharp remesh, ABF/SLIM/LSCM/pack UV, WeightedNormal corner normals).
- **Slice F (`F1–F40*` — IO & GeoNodes):** **100% CLOSED** untuk cakupan audit (`F1–F18, F20–F25, F27–F40*`, dengan `F40 Bone Info` explicitly out-of-scope; Batches G10a, G10b, G11, G12 — full fidelity OBJ/GLB/FBX Binary 7.4/USDA/USDC/Alembic Ogawa/PLY/STL roundtrip dua arah dengan Blender 5.3.1 `hash 6dba84d`, CDT `FillCurve`, `JoinGeometry`, `StringToCurves`).
- **Verifikasi Live E2E Blender 5.3.1 (`hash 6dba84d`):** `cargo test -p geometry --test blender_golden -- --ignored --nocapture` — **33 passed, 0 failed**, 0 temuan tersisa.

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
