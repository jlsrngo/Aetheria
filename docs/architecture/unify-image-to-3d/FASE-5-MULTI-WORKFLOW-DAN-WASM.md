# Fase 5 — Ekstensibilitas Multi-Workflow, Targeted Repair & Browser-First

## 1. Arsitektur Multi-Workflow Tools

Bangun fondasi bersama agar **Image-to-Character** berjalan fungsional sebagai implementasi pertama dan siap diperluas tanpa duplikasi kernel ke:

- `Image-to-Vehicle`
- `Image-to-Building`
- `Image-to-Furniture`
- `Image-to-Mechanical-Object`
- `Image-to-Environment`
- `Text-to-3D`
- `Image-to-3D`

Semua workflow berbagi: Shared Visual Understanding -> Shared Construction IR -> Forma Geometry Ops -> Shared Validation & Repair -> Shared Scene Integration. *(Catatan: Jangan membuat placeholder kosong untuk tool masa depan yang belum diimplementasikan.)*

---

## 2. Validation & Targeted Repair

Setiap aset hasil wajib divalidasi secara kuantitatif untuk:
- Geometric correctness, mesh topology, degenerate geometry, & non-manifold edges.
- Component proportions, attachment, & spatial relationships.
- Material assignments, rigging compatibility, & reference-view consistency.

**Targeted Repair:** Hanya perbaiki komponen bermasalah beserta dependensi nyatanya tanpa meregenerasi seluruh aset dari nol.

---

## 3. Browser-First Execution

- **Runtime Produksi:** Forma Rust/WASM adalah fondasi eksekusi geometri browser.
- **Zero Forbidden Runtimes:** Dilarang bergantung pada Blender, Remotion, service geometri duplikat, atau runtime Python di jalur produksi/browser.
- Output preview browser dan scene produksi wajib berasal dari output geometri yang identik. Python tetap hanya untuk benchmark dev, verifikasi independen, dan CI.
