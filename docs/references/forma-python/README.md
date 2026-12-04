# Deep Clone, Audit & Selective Python Integration — Forma → Aetheria

**Status:** **Roadmap / Proposal** (belum dieksekusi ke kode; ikuti aturan di [`docs/README.md`](../../README.md)).  
**Repository Sumber:** `https://github.com/wrong-nebula/forma.git`  
**Repository Target:** `https://github.com/jlsrngo/Aetheria.git`

## Tujuan Utama

Melakukan reverse engineering menyeluruh terhadap repository **Forma** — khususnya seluruh implementasi **Python** (`sandbox/`, `bench/`, `research/`, subfolder lainnya) — melalui clone terpisah di luar source utama Aetheria, mengevaluasi nilai tambah nyata terhadap sistem Rust/WASM Aetheria yang sudah ada, lalu mem-porting/mengintegrasikan **hanya** kemampuan terpilih secara selektif (Rust untuk runtime/engine, Python khusus dev QA & benchmark) hingga tervalidasi setara dengan referensi Forma.

> [!IMPORTANT]
> Dokumen ini memecah spesifikasi kerja menjadi batch fase kecil agar eksekusi tetap terfokus. **Jangan langsung menyalin seluruh file Python** dan **jangan membuat geometry kernel kedua atau runtime Python di browser**.

## Daftar Fase & Dokumen

| Fase | File | Cakupan |
| :--- | :--- | :--- |
| **Fase 1** | [`FASE-1-CLONE-TERPISAH.md`](./FASE-1-CLONE-TERPISAH.md) | Clone Forma utuh di luar repo Aetheria, catat commit hash, audit seluruh file `.py` |
| **Fase 2** | [`FASE-2-AUDIT-PYTHON-FORMA.md`](./FASE-2-AUDIT-PYTHON-FORMA.md) | Audit mendalam helper (`forma.py`), verifikasi mesh (`verify*.py`), benchmark LLM (`tasks.py`, `eval_*.py`, `stress_matrix_*.py`), RAG (`build_rag.py`, `query_rag.py`, `validate_kb.py`), dan skrip riset |
| **Fase 3** | [`FASE-3-GAP-ANALYSIS.md`](./FASE-3-GAP-ANALYSIS.md) | Pemetaan celah vs Aetheria `HEAD` (`MUST INTEGRATE`, `ALREADY EXISTS`, `IMPROVE`, `NOT RELEVANT`, `RESEARCH ONLY`, `BLOCKED`) |
| **Fase 4** | [`FASE-4-IMPLEMENTASI-SELEKTIF.md`](./FASE-4-IMPLEMENTASI-SELEKTIF.md) | Aturan porting ke Rust/WASM vs dev-only Python, menjaga fitur unik Aetheria |
| **Fase 5** | [`FASE-5-VALIDASI-PARITAS.md`](./FASE-5-VALIDASI-PARITAS.md) | Uji paritas numerik & geometris (Chamfer, Hausdorff, volume, topology, benchmark) melawan referensi Forma |
| **Fase 6–7** | [`FASE-6-7-INTEGRASI-DAN-CLEANUP.md`](./FASE-6-7-INTEGRASI-DAN-CLEANUP.md) | Arsitektur workflow produksi vs QA offline & aturan pembersihan |
| **Fase 8 & DoD** | [`FASE-8-TESTING-DOD-DAN-LAPORAN.md`](./FASE-8-TESTING-DOD-DAN-LAPORAN.md) | Pengujian wajib (12 kategori), Strict Rules, 10-poin Definition of Done, & format laporan akhir |

## Strict Rules (Berlaku di Semua Fase)

- Jangan berhenti setelah clone, pembacaan source, atau pembuatan laporan rekomendasi.
- Jangan langsung menyalin folder Python secara membabi buta; jangan membuat sistem geometri Python kedua atau ketergantungan Python di browser runtime.
- Jangan mengklaim paritas tanpa pengujian langsung terhadap referensi Forma.
- Jangan menghapus kemampuan unik Aetheria (AI Artist, rekonstruksi gambar, organic modeling, anatomi, rigging, animasi).
- Lebih baik mengambil tiga algoritma yang benar-benar meningkatkan kualitas Aetheria daripada menyalin 32 file Python yang tidak seluruhnya dibutuhkan.
