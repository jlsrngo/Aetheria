# KANAL-GERBANG — Gerbang Praregistrasi Ruang Kanal Numerik (Prompt 22 M0)

- **Tanggal registrasi:** 2026-12-01 (sebelum implementasi M1–M3)
- **Commit HEAD:** `838c276`
- **Catatan kontrak:** Angka bertanda `(*)` dikunci di sini sebelum pengukuran M1–M3; perubahan hanya oleh owner.

---

## 1. Tabel Gerbang K1–K10

| ID | Gerbang | Ambang Tetap `(*)` | Fase |
|---|---|---|---|
| **K1** | Kompatibilitas mundur | Untuk 6 gerak uji: dokumen kanal hanya-`keys` ≡ `controlRigKeys` lama, selisih `<= 1e-6` per kanal (33 kanal × 16 waktu) dan matriks tulang `WorldSkeleton::solve <= 1e-5`; `sanitized()` berbasis registry identik dengan implementasi lama untuk `10.000` input acak ber-seed (termasuk `NaN`/`Inf`/nilai ekstrem); semua tes existing (`control_rig.rs` 3, `qa.rs` 2+, `scene.rs` 1+) lulus tanpa diubah. | M1, M2 |
| **K2** | Kebenaran analitik & stateless | Operator `osc`, `rate`, `follow`, dan `env` cocok rumus tertutup Lampiran A dengan error `<= 1e-5` pada `>= 200` titik per operator; hash pose 64 waktu identik untuk urutan evaluasi maju, mundur, dan acak (seed tetap). | M2 |
| **K3** | Validator tahan serangan | `>= 25` kasus uji adversarial (`NaN`/`Inf`, `hz <= 0` atau `> 8`, `amp > lebar rentang`, kanal tak dikenal + `[PERIKSA]` + daftar valid, `t` tidak naik/ganda/di luar durasi, track `> 40`, key `> 64`, osc `> 3`, event `> 64`, siklus `follow`, kedalaman `follow > 3`, sumber dasar ganda, `rate` integral melebihi `8×` lebar rentang, `ease` tak dikenal, tuple salah bentuk menyebut indeks track & kunci, file `> 16 KiB`, path `..`/absolut, operator periodik pada kanal diskret): semuanya mengembalikan `Err("[PERIKSA] ...")` tanpa panic. | M2 |
| **K4** | Registry = sumber tunggal | (a) Himpunan ID di `control_channels.json` ≡ himpunan ID yang dikenali solver Rust (tes gagal bila beda); (b) daftar kanal di `rig_studio` aksi `describe` dan di `RIG_API.md` dihasilkan/tervalidasi dari registry tanpa array literal; (c) mengubah `max` satu kanal pada JSON uji mengubah hasil `sanitized` tanpa kompilasi ulang/edit Rust; (d) tiap kanal punya satuan dan `>= 2` jangkar nilai di dalam `[min, max]`. | M1, M3 |
| **K5** | Ringan | Setiap dokumen kanal dari 6 gerak uji **`<= 3 KiB` (`3.072 byte`)** `(*)`; untuk 3 gerak periodik/lag (`m2_hip_sway`, `m4_wave`, `m6_head_follow`), ukuran JSON dokumen kanal **`<= 1/3` (`<= 0,333×`)** dari representasi `controlRigKeys` padat setara (`3.075 B`, `700 B`, `1.171 B`), dan galat maksimum aproksimasi padat dilaporkan; alur `1 penulisan + <= 2 verifikasi`; respons QA **`<= 4 KiB` (`4.096 byte`)** `(*)`; total `RIG_API.md` **`<= 16 KiB` (`16.384 byte`)** `(*)` (bersama Prompt 21). | M3 |
| **K6** | Umpan balik angka deteksi cacat | `8` cacat suntikan: (1) saturasi `>= 25%` waktu (warn `>= 10%`, fail **`>= 40%`** `(*)`), (2) `rate` windup, (3) loncatan seam antar-kunci/loop (`jumpRatio > 6.5` `(*)`), (4) `hz > sampleFps / 2` (`aliasRisk`), (5) kaki `ground_locked` bergeser **`> 0,008 m/frame` (`fail >= 0,025 m`) tanpa beat walk** `(*)`, (6) penetrasi tanah **`> 0,005 m`** `(*)`, (7) kecepatan sudut sendi puncak (warn **`>= 720 °/s`**, fail **`>= 1.440 °/s`** `(*)`), (8) track mati (varians `<= 1e-6`). Target: `0` negatif palsu pada 8 cacat, `0` positif palsu pada 3 klip bersih (`pass`), keluaran JSON QA `<= 4.096 byte` `(*)`. | M3 |
| **K7** | Perbaikan dari angka (LLM) | `>= 5` tugas gerak via LLM (maks 4 putaran QA hingga `pass`); laporkan putaran, token masuk/keluar, tingkat lulus vs baseline `controlRigKeys`. **Dikunci — hanya jalan dengan `"GO M3-LLM <anggaran maks>"`.** | M3-LLM |
| **K8** | Determinisme CPU | Hash pose `16 waktu × 6 gerak` identik pada 2 pemanggilan/proses berbeda; JSON QA identik byte-per-byte pada 2 panggilan. | M2, M3 |
| **K9** | Tanpa regresi | `cargo test --workspace`, `npm run typecheck`, `npm run build`, `(cd apps && npx vitest run)`, E2E engine hidup AGENTS §3.3 (sukses + gagal kanal tak dikenal, 2× berturut-turut) semuanya lulus; aksi `rig_studio` & `qa` lama tidak berubah perilaku. | semua |
| **K10** | Kebersihan | `git diff --stat`; `Cargo.lock` tetap; file baru `<= ~500` baris; diff `control_rig.rs` per hunk dicatat; zero file model/gambar ter-commit. | semua |

---

## 2. Batas Validasi Input Lampiran A yang Dikunci (`M0 -> M2`)

- **Ukuran berkas maks:** `16 KiB` (`16.384 byte`)
- **Durasi:** `0.05 <= duration <= 60.0` detik
- **Jumlah track / keys per track / osc per track / events:** `<= 40` / `<= 64` / `<= 3` / `<= 64`
- **Frekuensi `hz`:** `0.0 < hz <= 8.0` Hz
- **Amplitudo `amp`:** `0.0 <= amp <= (max - min)` kanal
- **Jeda `lagSec` / `gain` / kedalaman `follow`:** `0.0 <= lagSec <= 2.0` s / `|gain| <= width(dst) * max_src_scale` (`<= width(dst)` atau konversi eksplisit; siklus `Err`) / kedalaman `<= 3`
- **Integral `|∫ rate|`:** `<= 8.0 × (max - min)` untuk kanal non-`wrap` (tak terbatas untuk `wrap: true`, seperti `turnYawDeg`)
- **Ambang QA kanal `(*)`: ** `satPct` warn `>= 10%` / fail `>= 40%`; `peakAngVelDegS` warn `>= 720°/s` / fail `>= 1440°/s`; `plantedDriftMaxM` warn `>= 0.008 m` / fail `>= 0.025 m`; `groundPenMaxM` fail `> 0.005 m`; `seam.jumpRatio` warn `> 6.5`.
