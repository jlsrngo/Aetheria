# Fase 2 — Audit Seluruh Implementasi Python Forma

Periksa implementasi aktual seluruh file `.py` minimal pada 5 kategori berikut.

## A. Python Helper

- **Referensi:** `sandbox/forma.py`
- **Poin Audit:**
  - Cara memanggil Forma dan binary discovery.
  - Input/output handling dan error handling.
  - Mesh export dan preview rendering.
  - Grammar/spec retrieval dan integrasi dengan AI agent.
- **Batasan Seleksi:**
  - Ambil hanya kemampuan yang memberi nilai tambah nyata pada arsitektur Rust/WASM Aetheria.
  - **Dilarang** menciptakan ketergantungan runtime Python bila kemampuan yang sama sudah berjalan langsung di Rust atau WASM (lihat adopsi Rust/WASM sebelumnya di [`FULL-FORMA-ADOPTION-REPORT.md`](../../audit/FULL-FORMA-ADOPTION-REPORT.md)).

## B. Mesh Verification

- **Referensi:**
  - `bench/verify.py`
  - `bench/verify_tier1_parity.py`
  - `bench/gate_verify.py`
- **Poin Audit:**
  - Watertightness, non-manifold edges, degenerate faces, & mesh topology.
  - Chamfer distance, Hausdorff distance, & Generalized Winding Number IoU.
  - Surface comparison, mesh slicing, geometric deviation, reference mesh comparison, & independent validation.
- **Batasan Seleksi:**
  - Ambil algoritma dan pengujian yang secara nyata meningkatkan ketelitian QA Aetheria (baik di Rust QA maupun verifier Python independen saat dev/CI).
  - Jangan mengganti pemeriksaan lengkap Forma dengan pemeriksaan sederhana buatan sendiri apabila referensi jauh lebih akurat.

## C. LLM Evaluation & Benchmark

- **Referensi:**
  - `bench/tasks.py`
  - `bench/eval_baseline.py`
  - `bench/eval_ablation.py`
  - `bench/eval_matrix.py`
  - `bench/eval_complex_abc.py`
  - `bench/stress_matrix_100.py`
  - `bench/stress_matrix_scenes.py`
  - `bench/eval_mcp_ax.py`
  - `bench/verify.py`
- **Poin Audit:**
  - Definisi tugas pembuatan model & instruksi ambigu/kompleks.
  - Eksekusi pengujian model AI, perbandingan antarversi, dan stress matrix.
  - Pengukuran keberhasilan geometri, ketepatan dimensi, kualitas mesh, kompleksitas konstruksi, efisiensi token, dan waktu eksekusi.
- **Batasan Seleksi:**
  - Adaptasikan sistem benchmark yang relevan dengan AI Artist Aetheria (`artist_3d`, `rig_studio`).
  - Wajib mengukur kebenaran geometris dan kesesuaian dimensi terhadap instruksi — bukan sekadar sukses atau tidaknya output.

## D. RAG & Knowledge Retrieval

- **Referensi:**
  - `research/rag/build_rag.py`
  - `research/rag/query_rag.py`
  - `research/scripts/validate_kb.py`
- **Poin Audit:**
  - Knowledge indexing, chunking, hybrid BM25 & TF-IDF, metadata filtering, retrieval scoring, validasi KB, dan SQLite storage.
- **Batasan Seleksi:**
  - Ambil hanya kemampuan relevan untuk pengetahuan geometri, CAD, konstruksi, material, dan manufaktur.
  - Jangan memindah KB yang tidak relevan; gunakan infrastruktur knowledge/AI Aetheria yang ada kecuali terdapat celah teknis jelas.

## E. Historical Research & Eksperimen

- Audit skrip eksperimen & optimasi untuk mengidentifikasi algoritma/optimasi terbukti atau metode validasi lebih akurat yang belum masuk ke `forma-core` Rust.
- **Dilarang** menjalankan ulang patch historis secara membabi buta.
