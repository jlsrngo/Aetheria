# Fase 4 — Codebase Consolidation & Legacy Cleanup

Dokumen rencana dan spesifikasi teknis untuk **Fase 4** (Area G: Legacy Cleanup 83% → 100%).

## 1. Tujuan
Memastikan tidak ada sistem ganda, kode mati, atau sumber kebenaran terduplikasi antara `aetheria-motion`, `aetheria-rig`, `aetheria-engine`, dan `apps/src/`.

## 2. Rencana Implementasi
1. **Inventaris & Dependency Graph:**
   - Memetakan entrypoint, crate (`aetheria-motion`, `aetheria-rig`, `aetheria-engine`, `src-tauri`), endpoint HTTP studio, dan modul frontend.
   - Memverifikasi arah dependensi satu arah (`aetheria-engine` → `aetheria-rig` → `aetheria-motion`, tanpa siklus).
2. **Konsolidasi Single Source of Truth:**
   - Delegasikan helper interpolasi/easing/quaternion yang duplikat di `aetheria-rig` ke `aetheria-motion` bila identik secara matematis (tanpa merusak paritas `m1_golden_lock`).
   - Pastikan registry channel, validasi schema, dan resolusi transform tidak terduplikasi di parser vs runtime.
3. **Audit Dampak Penghapusan & Dead-Code Verification:**
   - Memastikan penghapusan sebelumnya (`native_renderer`, `native_canvas`, `studio/timeline`) tidak menyisakan referensi yatim di Rust, TS, maupun skrip.
   - Hapus modul/fungsi hanya jika terbukti 0 consumer (termasuk dynamic import & registry).
4. **Sinkronisasi Dokumentasi & Kontrak:**
   - Perbarui `.aetheria/reference/RIG_API.md` dan `AGENTS.md` bila peta crate bertambah (`core/aetheria-motion/`).

## 3. Kriteria Verifikasi 100%
- `cargo test --workspace`, `npm run typecheck`, `npm run build`, dan `vitest` lulus penuh.
- Laporan audit dependency & zero-orphan-reference tercatat jelas di dokumen ini.
