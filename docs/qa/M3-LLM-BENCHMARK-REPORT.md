# M3.5 — Laporan Benchmark Authoring LLM (`9router` / `ComboMaut`)

- **Tanggal eksekusi:** 2026-12-01 (`2026-12-01T05:14:47Z`)
- **Router & Model:** Local `9router` CLI (`http://127.0.0.1:20128/v1/chat/completions`), model diminta `ComboMaut` → resolved upstream `gemini-4-hydrogen`
- **Biaya / Kuota:** Router lokal `9router` berjalan di langganan/CLI lokal pengguna dan field `usage.cost` tidak dikembalikan API (`$0.00` tagihan API langsung / memakai kuota lokal); seluruh angka **token aktual** (`prompt`, `completion`, `reasoning`, `total`) dicatat utuh di bawah.
- **Skrip reproduksi:** [bench-m3-llm.mjs](file:///e:/JS/ArunakiNexus/scripts/bench-m3-llm.mjs)
- **Telemetry mentah:** `scratch/m3_llm_bench/benchmark_results.json` (gitignored)

---

## 1. Hasil Protokol `PART-SPIKE-VOCAB.md §3` (`N = 3 × 2 = 6` run)

| Tugas | Kondisi A (0-round) | Kondisi B (1-round visual feedback) | Vertex (A / B) | Ukuran JSON (A / B) | Token (A / B) | G4 Error (`walk` 120f) |
|---|---|---|---|---|---|---|
| `task1_satchel` (tas selempang + decal) | **LULUS** (37,2 dtk) | **LULUS** (37,4 dtk) | 1.397 / 1.547 | 4.568 / 5.023 B | 13.186 / 16.427 | `0.000000 m` / `0.000000 m` |
| `task2_boots` (sepatu bot cermin + decal) | **LULUS** (53,5 dtk) | **LULUS** (70,7 dtk) | 4.104 / 4.104 | 4.798 / 4.822 B | 15.349 / 23.041 | `0.000000 m` / `0.000000 m` |
| `task3_cloak` (jubah `sweep` + bros + decal) | **LULUS** (36,0 dtk) | **LULUS** (75,9 dtk) | 988 / 1.003 | 2.771 / 2.816 B | 12.792 / 24.220 | `0.000000 m` / `0.000000 m` |

- **First-pass rate (Kondisi A):** **3 / 3 (100%)** lolos validator G2/G3/G4 dan merender 4 sudut tanpa error.
- **After-feedback rate (Kondisi B):** **3 / 3 (100%)**; menerima gambar `validate_sheet.png` (0°, 45°, 90°, 180°) dan mengembalikan revisi tervalidasi.
- **Total token (6 run `PART-SPIKE`):** **105.015 token** (`78.081` prompt + `15.344` output, termasuk `45.003` reasoning tokens pada metadata router).

### Lembar A/B Buta untuk Owner (`scratch/m3_llm_bench/`)
- `task1_satchel`: `blind_ab_task1_satchel_1.png` vs `blind_ab_task1_satchel_2.png`
- `task2_boots`: `blind_ab_task2_boots_1.png` vs `blind_ab_task2_boots_2.png`
- `task3_cloak`: `blind_ab_task3_cloak_1.png` vs `blind_ab_task3_cloak_2.png`
- Kunci rahasia buta: `scratch/m3_llm_bench/blind_ab_key.txt`

---

## 2. Hasil Authoring Terbuka `RIG_API.md` (Prompt 21 M3.5, lewat Engine `/api/studio/rig/qa`)

| Tugas | Round 0 | Round 1 (`[PERIKSA]` feedback) | Ukuran JSON (G6) | Token (R0 + R1) | Metrik QA Engine |
|---|---|---|---|---|---|
| `p21_chardef` (`inlineCharacterDef` + `controlRigKeys`) | **TOLAK `[PERIKSA]`** (slot palet `@bowtie` belum didefinisikan di `palette`) | **LULUS** (29,9 dtk) | **2.204 B** `<= 6 KiB` | 7.450 + 12.215 = 19.665 | `status: pass`, `ikFootDriftMaxM: 0.0`, `groundPenetrationMaxM: 0.0`, `ikClampFrames: 0` |
| `p21_motion` (`*.motion.json` 4 dtk) | **LULUS** (13,5 dtk) | — *(tidak perlu)* | **626 B** `<= 4 KiB` | 8.468 | `status: pass`, `ikFootDriftMaxM: 0.0`, `groundPenetrationMaxM: 0.0`, `120` frames |

- **Total keseluruhan benchmark (9 panggilan LLM):** **133.148 token**; **100% (5/5 tugas)** lolos penuh dalam `<= 1` revisi, seluruh artefak memenuhi batas ukuran G6 (`<= 6 KiB` karakter / `<= 4 KiB` klip gerak) serta lolos validasi Rust G2/G3/G4 dan QA engine.
- **Temuan berharga dari benchmark ini:**
  1. Terungkap bug `stage.preset = "studio_clean"` warisan di `examples/part_spike.rs` & `examples/motion_m2_ab.rs` (kini diganti ke `"studio_putih"`).
  2. Terungkap celah awal di `RIG_API.md` sebelum contoh `CharacterDef` ditambahkan — setelah contoh 1-blok ditambahkan ke `RIG_API.md` (`6.575 B <= 16 KiB`), `ComboMaut` menyusun `CharacterDef` lengkap dalam 1 putaran `[PERIKSA]` (`2.204 B`).
