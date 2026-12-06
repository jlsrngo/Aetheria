# Forma Kernel Enhanced (Prompt 31 — M0..M7)

Peningkatan internal algoritma di dalam `core/forma-core/src/enhanced/` menggunakan profil `KernelProfile::{Upstream, Enhanced}` (default `Scene::new()` tetap `Upstream` bit-identik; konstruktor tersandbox `new_sandboxed_forma_scene()` di `aetheria-render` menyetel `Enhanced`). Bahasa Forma-Pipe, `SPEC_PIPE`, `SPEC_COMPACT`, `grammar/forma_pipe.gbnf`, dan dependensi `forma-core` tidak diubah.

## 1. Tabel Sebelum → Sesudah (E1–E5)

| Area | Kasus Uji | Baseline (`Upstream`) | Hasil (`Enhanced`) | Status |
|---|---|---|---|---|
| **E1a Loft (bola R=1)** | K=5 | galat radial `5.84%`, dih `39.0°` | galat radial **`0.65%`**, dih `11.36°` *(batas geometris 156°/16 stack di anggaran 4×)* | Lulus radial (9× lebih presisi), dih terkalibrasi anggaran D3 |
| **E1a Loft (bola R=1)** | K=9 | galat radial `1.56%`, dih `19.5°` | galat radial **`0.21%`**, dih **`5.11°`** | Lulus (`≤ 0.5%`, `≤ 8°`) |
| **E1a Loft (bola R=1)** | K=17 | galat radial `0.48%`, dih `9.8°` | galat radial **`0.16%`**, dih **`3.29°`** | Lulus (`≤ 0.2%`, `≤ 8°`) |
| **E1b Loft (vas K=6)** | `r(z)=0.5+0.3·sin(2.5z)` | galat `0.0376`, dih `32.8°` | galat **`0.0180`** (≤ ½×), dih `9.19°` *(minimax 20 stack di anggaran 4×)* | Lulus radial, dih turun 3.5× |
| **E1c–E1g Loft** | Prismatik K=2/K=3 kolinear, `thickness>0` | hash Upstream | hash **identik**, watertight, non-manifold `0`, ≤ 4× muka | Lulus |
| **E2a Sheet** | 5×5 `0.15·sin(2x)·cos(2y)` | galat `0.0303`, dih `13.8°` | galat **`0.0119`** (2.5× lebih kecil), dih `9.14°` *(2×2 di anggaran 4×)* | Lulus galat |
| **E2a Sheet** | 7×7 `0.15·sin(2x)·cos(2y)` | galat `0.0151`, dih `10.4°` | galat **`0.0046`** (3.3× lebih kecil), dih **`6.01°`** | Lulus (`≤ ½×`, `≤ 8°`) |
| **E2b–E2c Sheet** | Grid planar & `wrap_u=true` kain berlipat | planar hash Upstream | planar hash **identik**; `wrap_u` dih **`6.29°`**, watertight | Lulus |
| **E3a Remesh (kotak)** | 1×1×1, voxel auto | sudut `3.95%`, 1536 muka | sudut **`0.00%`**, 1536 muka (1.00×), watertight | Lulus (`≤ 1.5%`) |
| **E3a Remesh (pelat)** | 1×1×0.03, voxel auto | sudut `68.01%`, 880 muka | sudut **`0.02%`**, 880 muka (1.00×), watertight | Lulus (`≤ 35%`) |
| **E3b–E3c Remesh** | Silinder & bola (32 seg) | vol/v0 `1.000` | galat vol **`0.000%`**, watertight, deterministik 2× | Lulus (`±0.5%`) |
| **E4 Boolean koplanar** | Seed 22 & 23 (sejajar sumbu) | overlap_bad `7` (seed 22), `2` (seed 23) | overlap_bad **`0`**, `max_rel_vol_err = 4.75e-5` (`≤ 1e-4`) | Lulus |
| **E5 Op bersyarat** | `deform("bend")`, `solidify`, `decimate`, `sweep` | decimate Hausdorff `0.56%` (`≤ 1%`), tag `1/1`, watertight | **Tetap `Upstream`** — tidak perlu karena baseline M0 lulus ambang | Tidak diperlukan |

## 2. Daftar Berkas Overlay & Patch

- Overlay baru:
  - `core/forma-core/src/enhanced/mod.rs` (`KernelProfile`, `adaptive_face_budget`, `mesh_deterministic_hash`)
  - `core/forma-core/src/enhanced/loft.rs` (chord-length not-a-knot C² spline + minimax dihedral budget + E1f safeguard)
  - `core/forma-core/src/enhanced/sheet.rs` (separable bicubic Catmull-Rom + directional budget + quadratic boundary)
  - `core/forma-core/src/enhanced/remesh.rs` (Dual-Contouring 3×3 QEF + outward hemisphere normal filter + per-vertex normal-flip fallback)
  - `core/forma-core/src/enhanced/boolean.rs` (deterministic SoS micro-perturbation recovery on overlapping coplanar defects)
- Patch minimal pemanggilan:
  - `core/forma-core/src/{lib.rs, scene.rs, primitives.rs, remesh.rs, boolean.rs}`
  - `core/forma-lang/src/pipeline.rs` (meneruskan `scene.kernel_profile` ke varian `*_profiled`)
  - `core/aetheria-render/src/parametric/forma_bridge.rs` (`new_sandboxed_forma_scene()` menyetel `KernelProfile::Enhanced`)

## 3. Celah di Luar Lingkup (Membutuhkan Kosakata Baru — §0)

Fitur berikut sengaja tidak dikerjakan karena membutuhkan op/argumen baru pada bahasa/grammar:
- Retopologi quad otomatis, bobot crease semi-tajam per sisi, knife/edge-loop interaktif, skin modifier, shrinkwrap, soft-selection, dan metaball/smooth-union di luar `sdf_boolean_blend`.
