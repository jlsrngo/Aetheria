# Fase 1 — Clone Source Secara Terpisah

## Lokasi Clone

Clone repository sumber `https://github.com/wrong-nebula/forma.git` secara utuh ke direktori terpisah **di luar** root source Aetheria:

```text
workspace/
├── AetheriaNexus/         # Source utama Aetheria
└── references/
    └── forma/             # Source of truth Forma (terpisah)
        ├── bench/
        ├── sandbox/
        ├── research/
        ├── tests/
        ├── crates/
        ├── docs/
        └── ...
```

## Ketentuan Wajib Fase 1

1. Jangan clone Forma ke dalam source directory Aetheria (`AetheriaNexus/`).
2. Jangan memodifikasi repository asli Forma di folder referensi.
3. Jangan langsung menyalin seluruh folder Python ke Aetheria.
4. Catat **commit hash** Forma yang sedang diaudit.
5. Gunakan clone tersebut sebagai **source of truth** sepanjang audit & validasi paritas.
6. Daftarkan **seluruh** file `.py` (termasuk di seluruh subfolder `bench/`, `sandbox/`, `research/`, dll.).
7. Untuk setiap file `.py`, pelajari dari **implementasi aktual** (bukan hanya README/nama file):
   - Dependensi Python eksternal & standar.
   - Kontrak input & output.
   - Algoritma inti.
   - Hubungan setiap skrip dengan biner/crate Rust Forma.

## Output Fase 1

- Inventori lengkap seluruh `.py` pada commit hash Forma tercatat, lengkap dengan dependensi, I/O, dan keterkaitannya dengan `forma-core`/`forma-cli`/`forma-mcp`.
