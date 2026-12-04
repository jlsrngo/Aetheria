# Fase 8 — Pengujian Wajib, Definition of Done & Format Laporan

## Suite Pengujian Wajib

1. Rust workspace compilation (`cargo check --workspace --tests`).
2. Rust unit tests (`forma-core`, `forma-lang`, `forma-print`, `aetheria-rig`, `aetheria-engine`).
3. Rust integration tests.
4. WASM compilation (`forma-wasm` -> `wasm32-unknown-unknown`).
5. Browser runtime tests (Vitest + WebWorker WASM).
6. AI Artist integration tests (`artist_3d_integration`, benchmark teradaptasi).
7. Geometry regression tests (`forma_integration_tests`, `parametric_*`).
8. Independent mesh verification (Chamfer, Hausdorff, GWN IoU, topology).
9. Forma parity tests (perbandingan output vs referensi Forma).
10. Benchmark regression (stress & complex tasks).
11. Character reconstruction & rigging/animation regression (`m1..m6`, `p26`, `unified_motion_orchestration_e2e`).

Bila ada pengujian gagal: temukan akar masalah, perbaiki implementasinya, dan jalankan ulang — **jangan** mem-bypass kegagalan dengan skip atau menurunkan standar tes. Laporkan secara eksplisit bila ada keterbatasan lingkungan.

---

## Definition of Done (10 Syarat Selesai)

1. Repository Forma ter-clone utuh di folder terpisah di luar source Aetheria.
2. Seluruh file Python (`.py`) termasuk subfolder sudah diaudit.
3. Setiap file Python memiliki klasifikasi keputusan integrasi atau alasan eksklusi yang jelas.
4. Seluruh kemampuan `MUST INTEGRATE` / `IMPROVE` sudah diimplementasikan (bukan sekadar rencana).
5. Integrasi berjalan aktif di workflow Aetheria (`AI Artist / Rig Studio / Mesh QA / Dev Benchmark`).
6. Kemampuan terpilih sudah lulus uji paritas numerik & geometris melawan referensi Forma.
7. Tidak ada geometry kernel kedua.
8. Tidak ada dependency Python pada browser runtime.
9. Semua regression tests yang relevan lulus tanpa skip.
10. Dokumentasi & provenance kode sudah diperbarui.

---

## Template Laporan Akhir

Sajikan ringkasan audit & bukti eksekusi nyata menggunakan tabel berikut:

| File / Kemampuan Forma | Fungsi | Keputusan | Implementasi Aetheria | Bukti Tes |
|---|---|---|---|---|
| ... | ... | `MUST INTEGRATE` | ... | ... |
| ... | ... | `ALREADY EXISTS` | ... | ... |
| ... | ... | `IMPROVE` | ... | ... |
| ... | ... | `NOT RELEVANT` | ... | ... |

Serta cantumkan bagian wajib:
- Commit hash Forma yang digunakan.
- Commit hash Aetheria sebelum dan sesudah pekerjaan.
- Daftar file ditambahkan & diubah.
- Daftar file tidak diambil beserta alasannya.
- Hasil parity testing (toleransi & angka terukur).
- Hasil seluruh test suite yang dijalankan.
- Bottleneck tersisa.
- Kemampuan Forma yang berhasil diadopsi vs yang sengaja tidak diadopsi.
