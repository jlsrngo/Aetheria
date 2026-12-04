# Fase 3 — Gap Analysis Dengan Aetheria (`HEAD`)

## Aturan Audit

- Audit source Aetheria **terbaru (`HEAD`)** terlebih dahulu (`core/forma-core`, `core/forma-lang`, `core/forma-print`, `core/forma-wasm`, `core/aetheria-rig`, `core/aetheria-engine`, `scripts/`).
- Jangan mengandalkan asumsi dari commit lama; adopsi kernel Rust/WASM Forma telah menyinkronkan banyak kemampuan `forma-core`, `forma-lang`, `forma-print`, `forma-wasm` (cek aktual di kode saat audit).

## Skema Klasifikasi Wajib

Setiap file `.py` / kemampuan di Forma wajib diberi salah satu status:

| Label | Makna |
| :--- | :--- |
| `MUST INTEGRATE` | Kemampuan penting yang memberikan peningkatan nyata dan belum dimiliki Aetheria |
| `ALREADY EXISTS` | Kemampuan sudah ada dan setara di Aetheria (termasuk lewat Rust/WASM) |
| `IMPROVE` | Implementasi Aetheria sudah ada namun lebih lemah dibanding referensi Python Forma |
| `NOT RELEVANT` | Tidak memberi manfaat nyata bagi Aetheria |
| `RESEARCH ONLY` | Berguna sebagai referensi konsep/eksperimen, tidak perlu masuk runtime |
| `BLOCKED` | Tidak dapat diintegrasikan karena alasan teknis eksplisit |

## 9 Kriteria Prioritas Seleksi

Prioritaskan hanya kemampuan yang meningkatkan secara nyata:
1. Kualitas geometri.
2. Akurasi konstruksi objek.
3. Ketepatan dimensi.
4. Validitas topologi.
5. Kualitas AI Artist Aetheria.
6. Kemampuan menangani objek kompleks.
7. Keandalan hasil konstruksi.
8. Efisiensi proses.
9. Kemampuan menguji dan memperbaiki kesalahan.

> Jangan mengintegrasikan file hanya demi mengejar jumlah file atau persentase adopsi.
