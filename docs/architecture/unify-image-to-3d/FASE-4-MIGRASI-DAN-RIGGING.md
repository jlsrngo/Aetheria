# Fase 4 — Penghapusan Engine Karakter Legacy & Pertahanan Rigging Aetheria

## 1. Migrasi & Penghapusan Duplikasi Geometri Karakter

Temukan dan hapus implementasi lama yang menduplikasi Forma hanya setelah penggantinya terbukti bekerja melalui Forma:

- Visual Hull geometry construction.
- Character Blueprint mesh generation.
- Cutout geometry generation.
- SDF Extrude.
- Character-specific primitive generators.
- Legacy parametric geometry & duplikasi merge/construction.

### Wajib Dipertahankan & Dimigrasikan (Jangan Dihapus Membabi Buta)

- Image understanding & semantic segmentation.
- Anatomy analysis & component identification.
- Rigging, skinning, animation, preview, validation, & workflow orchestration.

---

## 2. Batas Tanggung Jawab: Rigging & Animasi Tetap Milik Aetheria

Forma hanya mengurus konstruksi & validasi geometri (`PolyMesh` -> `MeshData` + topologi + fitur + export). **Aetheria** tetap menjadi penanggung jawab penuh atas:

- Skeleton creation & bone hierarchy.
- Skin weights (DQS / LBS) & joint constraints.
- Pose validation & animation playback.
- Character scene integration & renderer (`wgpu` / browser).

Hasil mesh yang dibangun oleh Forma harus kompatibel dan diuji deformasinya oleh pipeline rigging Aetheria (termasuk pakaian berlapis, rambut, dan aksesori).
