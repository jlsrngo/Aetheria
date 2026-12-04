# Fase 5 — Validasi Paritas Dengan Referensi Forma

Kompilasi sukses **bukan** bukti paritas. Setiap kemampuan terpilih wajib diuji banding langsung melawan implementasi referensi Forma (`references/forma/`).

## Protokol Perbandingan 9 Langkah (Per Kemampuan)

1. Gunakan input identik.
2. Jalankan implementasi referensi Forma.
3. Jalankan implementasi Aetheria.
4. Bandingkan hasil keluaran secara kuantitatif.
5. Ukur deviasi geometris & numerik.
6. Periksa konsistensi error handling (termasuk `[PERIKSA]`).
7. Uji kasus ekstrem & input cacat.
8. Tetapkan & catat batas toleransi.
9. Iterasi perbaikan hingga memenuhi ambang kesetaraan.

## Metrik Perbandingan Wajib

- **Nilai numerik / skor:** gunakan toleransi numerik eksplisit.
- **Output mesh 3D:** bandingkan:
  - Bounding box & ketepatan dimensi.
  - Statistik vertex & face.
  - Volume.
  - Surface deviation, **Chamfer distance**, & **Hausdorff distance**.
  - **Generalized Winding Number IoU** (bila relevan).
  - Invarian topologi, **watertightness**, dan **non-manifold conditions**.
- **AI Artist Benchmark:** gunakan definisi tugas identik (`tasks.py` teradaptasi) dan evaluasi memakai metrik ketepatan geometri & dimensi yang sama.

> Jangan mengklaim setara hanya dari kemiripan visual sekilas.
