# KANAL-K7-BENCH — Evaluasi M3-LLM Live (`ComboMaut` via 9Router Lokal)

- **Tanggal:** 2026-12-01
- **Model:** `ComboMaut` via local `9router` (`http://127.0.0.1:20128/v1/chat/completions`, biaya API eksternal = `$0`)
- **Skrip:** [`scripts/bench-k7-channels.mjs`](../../scripts/bench-k7-channels.mjs) (maks `4` putaran perbaikan berbasis umpan balik `[PERIKSA]` / `qaV2` pada engine hidup `/api/studio/rig/qa`)

---

## 1. Hasil Per Tugas (Channel Motion vs Baseline `controlRigKeys`)

| Tugas | Mode | Putaran | Status Akhir | Ukuran JSON | Token (Prompt / Comp) | Isu Tersisa |
|---|---|---|---|---|---|---|
| `t1_breath` | **Channel** (`qaV2`) | `3` | `pass` | `426 B` | `24.147` / `637` | `[]` |
| `t1_breath` | Legacy (`qa`) | `1` | `pass` | `425 B` | `8.494` / `201` | `[]` |
| `t2_hip_sway` | **Channel** (`qaV2`) | `3` | `pass` | `1.264 B` | `27.277` / `1.825` | `[]` |
| `t2_hip_sway` | Legacy (`qa`) | `1` | `pass` | `768 B` | `5.261` / `411` | `[]` |
| `t3_double_spin` | **Channel** (`qaV2`) | `4` | `warn` | `2.313 B` | `46.352` / `3.592` | `ik_foot_drift` (`8.9 mm`), `seam_jump` (`6.59x`) |
| `t3_double_spin` | Legacy (`qa`) | `2` | `pass` *(blind)* | `3.767 B` | `24.266` / `3.322` | `[]` *(tidak cek drift di mode `idle`)* |
| `t4_wave` | **Channel** (`qaV2`) | `3` | `pass` | `1.417 B` | `31.961` / `1.960` | `[]` |
| `t4_wave` | Legacy (`qa`) | `1` | `pass` | `7.462 B` | `9.013` / `3.483` | `[]` |
| `t5_head_follow` | **Channel** (`qaV2`) | `2` | `pass` | `408 B` | `16.567` / `375` | `[]` |
| `t5_head_follow` | Legacy (`qa`) | `1` | `pass` | `1.125 B` | `9.960` / `572` | `[]` |

---

## 2. Ringkasan Temuan Nyata (`[TERBUKTI]`)

1. **Tingkat Lulus QA:** Mode kanal meraih **4/5 (`80%`) `pass`** di bawah gate ketat `qaV2` (`aetheria.channel_qa.v1`) dalam 2–3 putaran, dengan total **`5.828 B`** across 5 dokumen (vs **`13.547 B`** di baseline `controlRigKeys` — **2,32× lebih hemat**, dan pada `t4_wave` `1.417 B` vs `7.462 B` = **5,27× lebih ringkas**).
2. **Perbedaan Kejujuran Evaluator (`qaV2` vs `qa`):** Pada `t3_double_spin`, `qa` lama memberi `pass` palsu karena `qa.rs:148-152` tidak mengevaluasi slip kaki saat `base_action = "idle"`, sedangkan `qaV2` mendeteksi `ik_foot_drift: 8.9mm/frame` akibat putaran tubuh tanpa mengangkat kaki (`leg*.lift`).
3. **Biaya Token:** Karena sistem prompt mode kanal memuat katalog 33 kanal + `RIG_API.md` dan rata-rata butuh `2–3` putaran revisi terhadap umpan balik ketat `qaV2` (mis. saturasi / kecepatan sudut), token prompt total lebih besar (`146.304` vs `56.994`), terutama pada percobaan awal sebelum LLM hafal batas kecepatan sudut `720°/s`.
