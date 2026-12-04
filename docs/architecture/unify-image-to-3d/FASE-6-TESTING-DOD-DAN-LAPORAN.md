# Fase 6 — Pengujian Wajib, Strict Rules, Definition of Done & Laporan Akhir

## 1. Integration Tests Wajib (Tanpa Mock Output Rekonstruksi)

### Character Reconstruction
- Single-view anime character & multi-view turnaround sheet.
- Complex hairstyles, layered clothing, accessories.
- Partially occluded anatomy & varied character proportions.

### Geometry
- Forma operation execution, component assembly, & dependency ordering.
- Geometry validation & targeted component repair.

### Rigging & Deformation
- Skeleton compatibility & skin weight validation.
- Pose deformation, clothing deformation, & hair/accessory attachment.

### Architecture
- Bukti seluruh geometri dihasilkan melalui Forma.
- Image-to-Character beroperasi sebagai workflow tool, bukan engine terpisah.
- Workflow aset lain dapat menggunakan ulang Construction IR yang sama.
- Eksekusi browser/WASM berfungsi penuh.

---

## 2. Strict Implementation Rules

- Jangan berhenti setelah audit atau dokumen arsitektur saat eksekusi nanti; jangan hanya mengganti nama modul atau mendaftarkan tool dummy.
- Jangan meninggalkan dua geometry engine berjalan paralel atau mem-bypass Forma untuk geometri karakter.
- Jangan menghapus kemampuan semantik understanding atau rigging/animasi.
- Jangan menyembunyikan test gagal atau mengklaim selesai berdasarkan kompilasi semata.

---

## 3. Definition of Done (11 Syarat)

1. Image-to-Character beroperasi sebagai AI Workflow Tool.
2. Terdaftar dan dapat dipanggil melalui Aetheria AI Artist.
3. Shared Visual Understanding bekerja.
4. Universal Construction IR bekerja.
5. Seluruh geometri karakter dibangun melalui Forma.
6. Tidak tersisa character geometry engine duplikat.
7. Rigging dan animasi tetap berfungsi penuh.
8. Validation dan targeted repair berjalan.
9. Eksekusi Browser/WASM berjalan.
10. Seluruh regression tests lulus.
11. Arsitektur mendukung workflow `image-to-*` lain tanpa memperkenalkan geometry engine baru.

---

## 4. Kontrak Laporan Akhir Eksekusi

Cantumkan secara lengkap:
- Commit hash Aetheria terbaru (sebelum & sesudah).
- Arsitektur sebelum vs sesudah.
- Daftar file removed / migrated / created / modified.
- Daftar operasi Forma yang digunakan.
- Bukti eksekusi Image-to-Character, hasil validasi geometri, hasil rigging & deformasi, hasil uji Browser/WASM, serta limitasi tersisa.
