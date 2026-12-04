# Fase 4 — Implementasi Selektif

Langsung integrasikan/porting seluruh kemampuan berstatus `MUST INTEGRATE` dan `IMPROVE` dari hasil Fase 3 ke Aetheria.

## Aturan Implementasi

1. **Adaptasi Arsitektur:** Adaptasikan algoritma dan logika Python Forma ke arsitektur Aetheria.
2. **Rust untuk Engine/Runtime:** Jika lebih tepat berada di engine/pipeline produksi, porting algoritmanya secara native ke Rust (`forma-core`/`forma-print`/`aetheria-rig`/`aetheria-engine`) lengkap dengan uji kesetaraan.
3. **Python khusus Dev QA/Benchmark:** Jika Python memberi nilai lebih sebagai alat verifikasi independen / benchmark suite, pertahankan di skrip dev/CI (mis. `scripts/` / `bench/`), **bukan** sebagai jalur runtime produksi.
4. **Satu Kernel Geometri:** Dilarang membuat geometry kernel kedua atau operasi geometri duplikat.
5. **Isolasi Browser & Dependensi:** Dilarang menjadikan Python dependency browser runtime atau menambah layanan eksternal yang tidak diperlukan.
6. **Tanpa Wrapper Kosong:** Dilarang membuat wrapper tipis tanpa implementasi perilaku inti.
7. **Pertahankan Kemampuan Terintegrasi & Unik Aetheria:** Pertahankan seluruh integrasi Forma Rust/WASM serta kemampuan unik Aetheria (AI Artist 3D, image reconstruction, organic modeling, anatomy, rigging, physics, animation, `wgpu` rendering).
8. **Kesetaraan Perilaku Algoritma:** Jika algoritma Python merupakan kunci ketelitian Forma (mis. Chamfer/Hausdorff/GWN IoU atau evaluator dimensi), porting dan validasi hingga perilakunya setara dengan referensi.
