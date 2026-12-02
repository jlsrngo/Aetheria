# Aetheria Documentation Index

Indeks dokumentasi repository. **Kode dan perilaku runtime menjadi sumber kebenaran implementasi.** Blueprint/roadmap menyatakan tujuan dan proposal, bukan bukti fitur tersedia.

## Struktur dokumentasi

| Direktori | Fungsi | Titik masuk |
|---|---|---|
| [`agents/`](agents/) | Aturan agent, workflow, coding standards, kolaborasi, dan verifikasi | [`AGENTS.md`](../AGENTS.md) · [Repo map](agents/REPO-MAP-AND-BENCHMARKS.md) · [Definition of done](agents/DEFINITION-OF-DONE.md) |
| [`architecture/chickxel-extension/`](architecture/chickxel-extension/) | Clean-room blueprint Pilar 0–8, ekstensi AI tooling Pilar 9–16, fase dan gap audit | [Indeks ekstensi](architecture/chickxel-extension/README.md) |
| [`architecture/final-project/`](architecture/final-project/) | Visi film studio dan roadmap pipeline produksi | [Visi](architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md) · [Indeks fase](architecture/final-project/README.md) |
| [`architecture/gerak/`](architecture/gerak/) | Character Motion Engine dan Universal Motion | [Indeks gerak](architecture/gerak/README.md) · [Contract spec](architecture/gerak/UNIVERSAL-MOTION-SPEC.md) |
| [`legal/`](legal/) | Lisensi data gerak/model dan atribusi | [Kredit gerak](legal/CREDITS-GERAK.md) · [Lisensi data](legal/LISENSI-DATA-GERAK.md) · [Lisensi model](legal/LISENSI-MODEL-KARAKTER.md) |

## Baca berdasarkan tugas

- **Aturan kerja agent:** mulai [`AGENTS.md`](../AGENTS.md), lalu dokumen yang relevan di `agents/`.
- **AI tooling / project context / evaluasi:** baca blueprint ekstensi Chickxel dan [indeks fasenya](architecture/chickxel-extension/README.md). Clean-room blueprint adalah fondasi teknis terpisah.
- **Pipeline produksi film penuh:** baca [visi final](architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md), lalu [fase final-project](architecture/final-project/README.md).
- **Runtime gerak / rig / kamera / motion graphics:** baca [roadmap gerak](architecture/gerak/README.md) dan [Universal Motion contract](architecture/gerak/UNIVERSAL-MOTION-SPEC.md). Source of truth implementation ada di `core/aetheria-motion/`.
- **Lisensi dan atribusi:** gunakan dokumen di `legal/` dan root `LICENSE`.

## Status dokumen dan perubahan

- Dokumen fase berstatus **roadmap/proposal** sampai kode terintegrasi dan acceptance criteria diuji.
- Persentase awal di roadmap bersifat historis; jangan gunakan sebagai readiness terkini tanpa audit pada commit target.
- Audit mencatat baseline commit dan gate yang benar-benar dijalankan. Temuan audit lama perlu diperiksa terhadap `HEAD`.
- Bila link/claim berbeda dari source code, catat konflik dan perbaiki rujukan. Jangan mengarang status implementasi, test, benchmark, atau kualitas artistik.
- Hindari salinan spesifikasi: visi mendefinisikan tujuan, blueprint menentukan persyaratan, indeks fase mengarahkan urutan kerja, kode menentukan perilaku aktual.
