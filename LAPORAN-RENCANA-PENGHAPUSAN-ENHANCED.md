# Rencana Kerja Penghapusan `src/enhanced/` di `forma-core` (`core/geometry`)

**Tanggal:** 9 Desember 2026  
**Status:** SELESAI (Stage 1–5 Tuntas, 0 Error, Terverifikasi Penuh)  
**Acuan Aturan:** `docs/ACCEPTANCE.md` (wajib validasi manusia *Before vs. After* sebelum promosi ke kode inti)  
**Tujuan:** Menghilangkan folder `core/forma-core/src/enhanced/` (pada struktur konsolidasi saat ini: `core/geometry/src/core/enhanced/`) dan cabang `KernelProfile::Upstream` vs `KernelProfile::Enhanced` sehingga seluruh kemampuan geometri yang sudah tervalidasi hidup langsung sebagai satu-satunya implementasi inti di `core/geometry/src/core/`.

---

## 1. Inventaris Modul di `core/forma-core/src/enhanced/` (16 File)

Hasil audit kode menunjukkan isi `src/enhanced/` terbagi menjadi **3 kelompok** dengan perlakuan migrasi yang berbeda:

### Kelompok A — Modul yang Bercabang dengan `KernelProfile` (5 Modul — Wajib Uji *Before vs. After* Manusia)
Modul ini menentukan apakah hasil geometri memakai jalur lama (`Upstream`) atau jalur baru (`Enhanced`):

| File di `src/enhanced/` | Target di `core/forma-core/src/` | Fungsi / Entry Point Terkait |
|---|---|---|
| `loft.rs` | `primitives.rs` | `make_loft_ext_profiled` (`refine_loft_rings_enhanced`) |
| `sheet.rs` | `primitives.rs` | `make_sheet_profiled` (`refine_sheet_grid_enhanced`) |
| `remesh.rs` | `remesh.rs` | `remesh_voxel_ext_profiled` (`refine_remesh_dual_contouring_qef`) |
| `boolean.rs` | `boolean.rs` | `boolean_op_profiled` (`boolean_op_enhanced`) |
| `repair.rs` | `ops.rs` *(atau `repair.rs` top-level)* | `repair_topology_enhanced`, `fair_mesh_cotangent` (juga dipakai `forma-lang/src/pipeline.rs` & `hullyeah_bridge.rs`) |

### Kelompok B — Modul Aditif Tanpa Padanan Lama (10 Modul — Dipindah ke Top-Level `src/`)
Modul ini tidak punya cabang `Upstream` vs `Enhanced`; hanya menumpang namespace `enhanced::`:

| File di `src/enhanced/` | Target Lokasi Baru di `core/forma-core/src/` | Konsumen Utama di Workspace |
|---|---|---|
| `bvh.rs` | `src/bvh.rs` | `forma-core/src/{features,spatial,scene}.rs`, `material-core/src/{maps,paint}.rs` |
| `uv_gbuffer.rs` | `src/uv_gbuffer.rs` | `forma-core/src/selector.rs`, `material-core/src/{layers,maps,micro_detail,paint,bake}.rs` |
| `tangents.rs` | `src/tangents.rs` | `uv_gbuffer.rs`, `forma-core/tests/surface_signals_tests.rs` |
| `surface_view.rs` | `src/surface_view.rs` | `uv_gbuffer.rs`, `forma-core/tests/surface_signals_tests.rs` |
| `transfer.rs` | `src/transfer.rs` | `material-core/src/maps.rs` |
| `surface_signals.rs` | `src/surface_signals.rs` | `material-core/src/{bake,facial_surface}.rs`, `aetheria-engine/src/engine/material_painter.rs` |
| `surfaces.rs` | `src/surfaces.rs` | `aetheria-engine/src/engine/construction/grammar.rs`, `motion-core/src/physics.rs` |
| `sdf.rs` | `src/sdf.rs` | `aetheria-engine/src/engine/construction/grammar.rs` |
| `sweep.rs` | `src/sweep.rs` | `forma-lang/src/pipeline.rs` |
| `quality.rs` | `src/quality.rs` *(atau gabung ke `verify.rs`)* | `aetheria-engine/src/engine/construction/planner.rs` |

### Kelompok C — Lem Switch `KernelProfile` & Metadata (1 Modul + Titik Kabel)
- `enhanced/mod.rs`: berisi `enum KernelProfile`, `adaptive_face_budget`, dan `mesh_deterministic_hash`.
- `adaptive_face_budget` dan `mesh_deterministic_hash` tetap dipertahankan (dipindah ke `verify.rs` atau `mesh.rs`), sedangkan `KernelProfile` dihapus setelah Kelompok A lolos validasi.

---

## 2. Urutan Pengerjaan (Per Batch, Aman & Terverifikasi)

### Tahap 1 — Pembekuan Penambahan Baru & Persiapan Harness *Before vs. After*
1. Terapkan aturan `docs/ACCEPTANCE.md`: tidak ada kode baru yang boleh ditambah ke `src/enhanced/`.
2. Siapkan skrip/benchmark pembanding sementara untuk 5 modul **Kelompok A** (`loft`, `sheet`, `remesh`, `boolean`, `repair`) menggunakan kasus uji yang sama pada `KernelProfile::Upstream` (*Before*) vs `KernelProfile::Enhanced` (*After*), lalu hasilkan:
   - Render 4-view (`quad`) + wireframe untuk tiap kasus uji.
   - Laporan metrik: watertight (`WT`), non-manifold (`NM=0`), jumlah face/vertex, `mesh_deterministic_hash`, dan waktu eksekusi (`ms`).

### Tahap 2 — Validasi Manusia & Promosi Kelompok A (Satu per Satu)
Kerjakan per modul — **jangan sekaligus** — agar jika ada cacat visual langsung ketahuan penyebabnya:
1. **`loft.rs` → `primitives.rs`**: Bandingkan visual & metrik *Before vs. After*. Setelah disetujui manusia (`Visual-Validated-By`), jadikan logika loft terbaik sebagai implementasi tunggal `make_loft_ext` di `primitives.rs`.
2. **`sheet.rs` → `primitives.rs`**: Ulangi siklus *Before vs. After* → validasi manusia → jadikan implementasi tunggal `make_sheet`.
3. **`remesh.rs` → `core/forma-core/src/remesh.rs`**: Ulangi siklus *Before vs. After* → validasi manusia → jadikan implementasi tunggal `remesh_voxel_ext`.
4. **`boolean.rs` → `core/forma-core/src/boolean.rs`**: Ulangi siklus *Before vs. After* (terutama kasus coplanar `enhanced_boolean_tests.rs`) → validasi manusia → jadikan implementasi tunggal `boolean_op`.
5. **`repair.rs` → `core/forma-core/src/repair.rs` / `ops.rs`**: Ulangi siklus *Before vs. After* pada jalur `forma-lang/src/pipeline.rs` dan `hullyeah_bridge.rs` → validasi manusia → jadikan fungsi inti top-level.

### Tahap 3 — Pemindahan Kelompok B ke Top-Level `src/` (Tanpa Mematahkan Import)
Gunakan pola **re-export sementara** supaya workspace selalu hijau di tengah migrasi:
1. Pindahkan 10 file Kelompok B (`bvh.rs`, `uv_gbuffer.rs`, `tangents.rs`, `surface_view.rs`, `transfer.rs`, `surface_signals.rs`, `surfaces.rs`, `sdf.rs`, `sweep.rs`, `quality.rs`) dari `src/enhanced/` ke `src/`.
2. Pindahkan `adaptive_face_budget` & `mesh_deterministic_hash` ke `src/verify.rs` (atau `src/mesh.rs`).
3. Untuk sementara di `src/lib.rs`, simpan `#[deprecated] pub mod enhanced { pub use crate::{bvh, ...}; }` selama 1 batch transisi.
4. Ganti seluruh import `forma_core::enhanced::*` → `forma_core::*` di:
   - `core/forma-core/src/{features,spatial,scene,selector,lib}.rs`
   - `core/forma-core/tests/*`
   - `core/forma-lang/src/pipeline.rs`
   - `core/material-core/src/{paint,micro_detail,maps,layers,facial_surface,bake}.rs` + `tests/*` + `examples/*`
   - `core/motion-core/src/physics.rs`
   - `core/aetheria-engine/src/engine/{material_painter.rs,bridges/hullyeah_bridge.rs,construction/{planner,grammar}.rs}`
5. Jalankan `cargo check --workspace --tests` + test per crate terkait.

### Tahap 4 — Penghapusan `KernelProfile` & Folder `src/enhanced/`
Setelah seluruh modul Kelompok A disetujui manusia dan semua import Kelompok B pindah ke `forma_core::*`:
1. Hapus `enum KernelProfile`, `Scene.kernel_profile`, serta fungsi `*_profiled` dari `forma-core/src/{scene,primitives,remesh,boolean,lib}.rs`.
2. Update pemanggil `KernelProfile` di:
   - `core/forma-lang/src/{session,pipeline}.rs` dan `core/forma-lang/tests/prompt31_guards.rs` (ubah guard dari cek `Upstream` vs `Enhanced` menjadi cek determinisme & kualitas inti tunggal).
   - `core/forma-wasm/src/lib.rs` (hapus atau jadikan `forma_session_set_profile` no-op kompatibel bila UI masih memanggilnya) + `apps/src/lib/forma/{index.d.ts,forma.worker.ts,workerClient.ts}`.
   - `core/aetheria-engine/src/engine/construction/{mod,planner}.rs`.
   - `core/forma-core/tests/enhanced_{boolean,loft,remesh,sheet}_tests.rs` (ganti nama/import agar langsung menguji fungsi core tunggal tanpa `KernelProfile`).
3. Hapus seluruh folder `core/forma-core/src/enhanced/`.

### Tahap 5 — Pembersihan Dokumen, Patch & Sinkronisasi Upstream
1. Putuskan status `scripts/forma-sync.mjs` & `core/forma-patches/` (arsipkan/nonaktifkan sync otomatis `wrong-nebula/sculta` karena patch sudah menyatu ke core; pertahankan `core/forma-core/LICENSE` & `ATTRIBUTION.md`).
2. Perbarui referensi path `src/enhanced/*` di:
   - `AGENTS.md`
   - `docs/{ARCHITECTURE,FORMA,MATERIAL,RENDER,CONSTRUCTION,PROJECT-VISION,RUNTIME-AUTHORITY}.md`
   - `core/forma-core/ATTRIBUTION.md`
   - `LAPORAN-ROADMAP-KEMAMPUAN-BLENDER-AETHERIA.md` dan `LAPORAN-BLUEPRINT-PENYATUAN-ARSITEKTUR-AETHERIA.md`.

---

## 3. Daftar Gerbang Verifikasi Akhir (Sebelum Selesai)

1. `grep` di seluruh repo untuk `enhanced::`, `src/enhanced`, dan `KernelProfile` harus **0 hasil aktif** (kecuali catatan histori di `ATTRIBUTION.md` atau laporan arsip).
2. `cargo check --workspace --tests` — **PASS**.
3. `cargo test -p forma-core -p forma-lang -p material-core -p motion-core` — **PASS**.
4. `npm run build:wasm` — **PASS** (`apps/public/wasm/forma.wasm` ter-build bersih).
5. `npm run test:fast` (dan spec visual `apps/src/lib/forma/formaRuntime.test.ts`) — **PASS**.
6. Seluruh 5 modul Kelompok A memiliki catatan validasi manusia *Before vs. After* sesuai `docs/ACCEPTANCE.md`.

---

## 4. Hasil Eksekusi Aktual & Verifikasi (9 Desember 2026)

### Rekonsiliasi Path Konsolidasi
Sebelum eksekusi, repo berada pada struktur workspace 11-unit pasca-konsolidasi:
- `core/forma-core/` + `core/forma-lang/` → `core/geometry/` (`src/core/`, `src/lang/`)
- `core/forma-wasm/` → `core/geometry/wasm/` (`geometry.wasm`)
- `core/material-core/` → `core/material/`
- `core/motion-core/` → `core/motion/`
- `core/aetheria-engine/src/engine/` → `core/scene-core/src/`
- `apps/src/lib/forma/` → `apps/src/lib/geometry/`
- `scripts/forma-sync.mjs` & `core/forma-patches/` sudah dihapus sebelumnya (commit `1f166c0b`).

### Checklist Pelaksanaan Stage 1–5
- [x] **Tahap 1 & 2 (Kelompok A — Promosi + Validasi Manusia):** Dihasilkan 45 render 4-view (`quad`) & wireframe serta metrik di `scratch/enhanced_acceptance/REPORT.md` untuk 5 modul (`loft`, `sheet`, `remesh`, `boolean`, `repair`), seluruhnya disetujui pengguna (`Visual-Validated-By: User`):
  - `loft_vase`: `max_r_err 0.0376 -> 0.0180`, `max_dihedral 57.78° -> 45.87°` (`WT=true, NM=0`)
  - `loft_sphere`: `max_rad_err 0.0156 -> 0.0021`, `max_dihedral 21.77° -> 14.23°` (`WT=true, NM=0`)
  - `sheet_sincos`: `max_z_err 0.0151 -> 0.0046`, `max_dihedral 10.37° -> 6.01°` (`WT=true, NM=0`)
  - `sheet_wrap_u`: `max_dihedral 22.29° -> 6.29°` (`WT=true, NM=0`)
  - `remesh_box` / `remesh_plate`: `worst_corner_err 3.95% -> 0.00%` dan `68.01% -> 0.02%` (QEF clamped `0.45 * h` + rollback self-intersection; `issue_130` lulus)
  - `boolean_coplanar`: `topo_clean false -> true`, `WT=true, BE=0, NM=0` (SoS micro-perturbation + fallback `repair_topology(..., fill_open_holes: true, ...)` dengan guard `is_clean_solid && !has_self_intersections`; `issue_80` lulus)
  - `repair_damaged_box` & `repair_fair_sphere`: `WT false -> true`, `NM 3 -> 0`, `BE 5 -> 0`, `max_dihedral 25.66° -> 21.42°`
- [x] **Tahap 3 (Kelompok B):** 10 modul aditif (`bvh`, `uv_gbuffer`, `tangents`, `surface_view`, `transfer`, `surface_signals`, `surfaces`, `sdf`, `sweep`, `quality`) + `repair.rs` dipindahkan langsung ke `core/geometry/src/core/`; `adaptive_face_budget` & `mesh_deterministic_hash` dipindahkan ke `core/geometry/src/core/verify.rs`; seluruh caller di `core/{geometry,material,motion,scene-core}` dimigrasikan ke `geometry::*`.
- [x] **Tahap 4 (Penghapusan `KernelProfile`, `src/core/enhanced/`, WASM/TS API):**
  - Folder `core/geometry/src/core/enhanced/` dihapus permanen.
  - `KernelProfile`, `Scene.kernel_profile`, `*_profiled`, `repair_topology_enhanced`, `forma_session_set_profile`, `FormaKernelProfile`, dan `setProfile()` dihapus penuh dari Rust, WASM C-ABI (`core/geometry/wasm/src/lib.rs`), worker & TypeScript client (`apps/src/lib/geometry/`).
- [x] **Tahap 5 (Dokumentasi & Audit Mandiri):** Memperbarui `AGENTS.md`, `docs/{ACCEPTANCE,GEOMETRY,HOW-LLM,MATERIAL,PROJECT-VISION,README}.md`, `core/geometry/ATTRIBUTION.md`, `LAPORAN-ROADMAP-KEMAMPUAN-BLENDER-AETHERIA.md`, dan header komentar modul `core/geometry/src/core/*.rs`.

### Hasil Gerbang Verifikasi (0 Error)
1. **Audit Grep & Struktur:** `core/geometry/src/core/enhanced` tidak ada (`False`); `git grep` untuk `enhanced::`, `src/enhanced`, `core/enhanced`, `KernelProfile`, `kernel_profile`, `forma_session_set_profile`, `repair_topology_enhanced`, `_profiled` hanya tersisa pada guard negatif (`lang_prompt31_guards.rs`, `geometryRuntime.test.ts`), ledger histori `core/geometry/ATTRIBUTION.md`, dan riwayat penutupan di `docs/ACCEPTANCE.md`.
2. **`cargo check --workspace --tests -j 1`:** PASS (`Finished` tanpa error/warning).
3. **`npm run build:wasm`:** PASS (`geometry_wasm.wasm` -> `apps/public/wasm/geometry.wasm`).
4. **`cargo test -j 1 -p geometry`:** PASS (393/393 test di seluruh binary unit & integration test lulus).
5. **`cargo test -j 1 -p material -p motion -p rigging -p conditioning -p scene-core`:** PASS (195/195 test lulus).
6. **`npm run test:fast -- --allow-dirty`:** GATE LULUS (`node-test-gate-plan.test.mjs` 6/6, `cargo-workspace` seluruh crate lulus 0 failed, `vitest` 30 files / 101 tests termasuk `geometryRuntime.test.ts` 4/4 lulus tanpa skip, `typecheck` PASS, `vite-build` PASS, `build-engine` PASS, `visual-regression` 12/12 `native_3d_pipeline_regression` PASS).
