# Fase 6 & 7 — Integrasi Workflow & Cleanup

## Fase 6: Target Arsitektur di Workflow Aetheria

Pastikan kemampuan terpilih terpasang di jalur nyata, tanpa jalur produksi Python kedua dan tanpa membawa tool QA berat ke bundle browser.

### Jalur Produksi & Runtime Geometri

```text
AI Artist / LLM
       |
       v
Construction IR
       |
       v
Forma Rust Geometry Kernel
       |
       v
Aetheria Scene Adapter
       |
       v
Browser / WASM Runtime
       |
       v
Mesh QA & Validation
       |
       v
Final Asset
```

### Jalur QA & Benchmark Development (Dev / CI)

```text
Aetheria Output
       |
       v
Independent Python Verification
       |
       v
Forma Reference Comparison
       |
       v
Regression / Quality Report
```

---

## Fase 7: Cleanup Wajib

Setelah integrasi & paritas lulus:
1. Hapus implementasi sementara, skrip eksperimen sisa, serta benchmark duplikat.
2. Hapus wrapper kosong yang tidak memberi nilai tambah dan dependensi tidak terpakai.
3. Hindari dua sistem validasi yang mengerjakan tugas identik di produksi.
4. Pastikan tidak ada pemanggilan runtime Python yang tak disengaja di Aetheria production/browser path.
5. Simpan clone referensi `references/forma/` **di luar** paket distribusi Aetheria.
6. Pertahankan seluruh kemampuan unik Aetheria (`UnifiedAnimeRig`, karakter, rigging, animasi, fisika, renderer `wgpu`).
