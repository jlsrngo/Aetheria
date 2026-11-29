# Laporan Benchmark Numerik M1 — Impor Klip Mocap `S2` & `S3` (`aetheria-rig`)

* **Tanggal ukur:** `2026-11-29`
* **Commit baseline:** `d0bdb85` (perubahan hanya pada lapisan impor BVH: [`bvh_retarget.rs`](../../core/aetheria-rig/src/bvh_retarget.rs), sambungan tipis di [`bvh.rs`](../../core/aetheria-rig/src/bvh.rs), skrip unduh [`fetch-motion-samples.mjs`](../../scripts/fetch-motion-samples.mjs) ke `data/motion-cache/` yang di-`.gitignore`, dan harness CPU [`motion_m1_bench.rs`](../../core/aetheria-rig/examples/motion_m1_bench.rs)). Generator prosedural (`procedural.rs`, `procedural_locomotion.rs`), renderer, shader, dan skill `mg-*` **tidak disentuh**.
* **Perintah reproduksi (debug build, tanpa `--release`):**
  ```powershell
  node scripts/fetch-motion-samples.mjs
  cargo run -p aetheria-rig --example motion_m1_bench
  ```
* **Prinsip evaluasi:** Hanya angka mentah yang dilaporkan; ambang M1 yang disahkan di STOP-0 **tidak diubah** setelah hasil dilihat.

---

## 1. Perbaikan Lapisan Impor yang Diterapkan di M1

1. **Mapper sendi sadar-konvensi (`resolve_bvh_joint_map`):** mendeteksi skema XSens/100STYLE (`LeftCollar`->`ClavicleL`, `LeftShoulder`->`UpperArmL`, `Chest2..4`->`SpineUpper`, `Hip/Knee/Ankle/Toe`->`Thigh/Shin/Foot/Toe`, 23/23 sendi terpetakan) tanpa merusak konvensi standar Mixamo/CMU.
2. **Skala berbasis panjang kaki nyata + auto Mirror-X:** menggunakan Forward Kinematics BVH penuh (`parent` + `offset`) sehingga `leg_scale = (thigh_len + shin_len) * scale / bvh_leg_len` — memperbaiki kesalahan skala 9,4× pada CMU sekaligus menyelaraskan sumbu `+X = kiri` (100STYLE & CMU) ke konvensi `ThighL = -X` pada `WorldSkeleton`.
3. **Deteksi otomatis Frame-0 T-pose + pemotongan jendela (`slice_frames`):** otomatis melewati frame-0 T-pose sintetis cgspeed CMU dan mendukung pemotongan segmen jalan lurus S2 berdasarkan `Frame_Cuts.csv`.
4. **Grounding dua arah + stance contact pinning C2 + Catmull-Rom 240 fps:** memetakan lantai nyata dari persentil-5 pergelangan terendah ke `ankle_height (0.055 m)`, mem-pin kaki tumpu selama fase *stance* dengan transisi *quintic smootherstep* ke *swing*, menjaga gerak akar asli (*root motion dipertahankan, tidak dihapus*), dan menghindari snap biner `ground_locked` maupun sudut tajam batas jangkauan IK.

---

## 2. Tabel Hasil Mentah M1 per Klip & per Sumber (Jendela Steady 12–88%)

Ambang yang disahkan di STOP-0:
* **Kunci kaki:** `≤ 0,05` · **Pangsa diam (`< 0,10 m/s`):** `≥ 0,90` · **Pergelangan terendah:** `0,055 ± 0,01 m` (`0,045–0,065 m`) · **Tekukan lutut kiri:** lapor saja · **Kontinuitas lutut 240 fps (`maks ÷ median`):** `≤ 4,0×` · **Tak meledak:** `0` pelanggaran.

### 2.1 Ringkasan pada 30 fps

| Sumber & Klip | Segmen | `v_body` (m/s) | Kunci kaki (`v_kaki/v_body`) | Pangsa diam (`<0,10`) | Pergelangan terendah (m) | Lutut kiri min/mean/maks (`<5°`) | `\|Δlutut\|` maks/med (`rasio`) | Pelanggaran |
|---|---|---:|---:|---:|---|---:|---:|---:|
| **Baseline Prosedural** (`walk 1.15`) | `t=1.0..13.0s` | `1.150` | `0.0059` | `1.000` | `0.0550–0.0730` *(dev `0.0180`)* | `5.0 / 27.9 / 65.0°` (`0.30`) | `34.19 / 6.70°` (`5.10×`) | `0` |
| **S2 `Neutral_FW`** (jalan lurus) | `f477..717` (`4.00s`) | `0.548` | **`0.0003`** | **`1.000`** | **`0.0550–0.0550`** *(dev `0.0000`)* | `14.5 / 29.9 / 68.6°` (`0.00`) | `18.33 / 2.72°` (`6.73×`) | **`0`** |
| **S2 `Neutral_ID`** (idle) | `f655..895` (`4.00s`) | `0.003` | **`0.0000`** *(0.0000 m/s)* | **`1.000`** | **`0.0550–0.0550`** *(dev `0.0000`)* | `19.1 / 19.3 / 19.4°` (`0.00`) | `0.030 / 0.004°` (`8.56×`) | **`0`** |
| **S2 `Proud_FW`** (gaya 2) | `f617..857` (`4.00s`) | `0.702` | **`0.0005`** | **`1.000`** | **`0.0550–0.0550`** *(dev `0.0000`)* | `13.2 / 30.3 / 63.4°` (`0.00`) | `19.47 / 3.80°` (`5.12×`) | **`0`** |
| **S2 `Depressed_FW`** (gaya 3) | `f4730..4970` (`4.00s`) | `0.441` | **`0.0004`** | **`1.000`** | **`0.0550–0.0550`** *(dev `0.0000`)* | `15.2 / 31.2 / 60.6°` (`0.00`) | `15.59 / 2.11°` (`7.38×`) | **`0`** |
| **S3 `07_01`** (jalan lurus) | `f1..316` (`2.62s`) | `0.914` | **`0.0001`** | **`1.000`** | **`0.0550–0.0550`** *(dev `0.0000`)* | `13.7 / 32.1 / 79.2°` (`0.00`) | `27.39 / 5.45°` (`5.02×`) | **`0`** |
| **S3 `77_02`** (idle berdiri) | `f1..481` (`4.00s`) | `0.086` | **`0.0000`** *(0.0000 m/s)* | **`1.000`** | **`0.0550–0.0550`** *(dev `0.0000`)* | `17.6 / 17.8 / 18.2°` (`0.00`) | `0.622 / 0.060°` (`10.39×`) | **`0`** |
| **S3 `07_12`** (brisk walk) | `f1..263` (`2.19s`) | `1.264` | **`0.0002`** | **`1.000`** | **`0.0550–0.0550`** *(dev `0.0000`)* | `12.9 / 37.2 / 78.7°` (`0.00`) | `31.41 / 7.83°` (`4.01×`) | **`0`** |

### 2.2 Ringkasan pada 240 fps (Metrik Kontinuitas Lutut & Status Ambang)

| Sumber & Klip | `v_body` (m/s) | Kunci kaki (`≤0,05`) | Pangsa diam (`≥0,90`) | Pergelangan terendah (`±0,01m`) | Lutut kiri min/mean/maks (`<5°`) | `\|Δlutut\|` @240fps maks/med (`≤4,0×`) | Pembanding BVH mentah (`maks/med` asli) | Status 6 Metrik |
|---|---:|---:|---:|---|---:|---:|---:|---|
| **Baseline Prosedural** | `1.150` | `0.0052` (OK) | `1.000` (OK) | `0.0550–0.0732` (**FAIL**) | `5.0 / 28.0 / 65.0°` (`0.30`) | `9.279 / 0.807°` = `11.50×` (**FAIL**) | — | 4/6 PASS |
| **S2 `Neutral_FW`** | `0.548` | `0.0001` (OK) | `1.000` (OK) | `0.0550–0.0550` (OK) | `14.4 / 30.0 / 68.6°` (`0.00`) | `2.429 / 0.289°` = **`8.41×`** (**FAIL**) | `6.93×` (`60 fps` asli) | **5/6 PASS** |
| **S2 `Neutral_ID`** *(idle)* | `0.003` | `0.0000` (OK) | `1.000` (OK) | `0.0550–0.0550` (OK) | `19.1 / 19.3 / 19.4°` (`0.00`) | `0.004 / 0.000°` *(diam total)* | — | **6/6 PASS** *(idle)* |
| **S2 `Proud_FW`** | `0.702` | `0.0002` (OK) | `1.000` (OK) | `0.0550–0.0550` (OK) | `13.0 / 30.2 / 63.5°` (`0.00`) | `2.737 / 0.484°` = **`5.65×`** (**FAIL**) | `4.54×` (`60 fps` asli) | **5/6 PASS** |
| **S2 `Depressed_FW`** | `0.441` | `0.0002` (OK) | `1.000` (OK) | `0.0550–0.0550` (OK) | `14.9 / 31.3 / 60.7°` (`0.00`) | `2.062 / 0.252°` = **`8.19×`** (**FAIL**) | `4.52×` (`60 fps` asli) | **5/6 PASS** |
| **S3 `07_01`** | `0.912` | `0.0000` (OK) | `1.000` (OK) | `0.0550–0.0550` (OK) | `13.4 / 32.1 / 84.6°` (`0.00`) | `3.832 / 0.567°` = **`6.76×`** (**FAIL**) | `13.91×` (`120 fps` asli) | **5/6 PASS** |
| **S3 `77_02`** *(idle)* | `0.086` | `0.0000` (OK) | `1.000` (OK) | `0.0550–0.0550` (OK) | `17.5 / 17.8 / 18.3°` (`0.00`) | `0.130 / 0.012°` *(hampir diam)* | — | **6/6 PASS** *(idle)* |
| **S3 `07_12`** | `1.264` | `0.0000` (OK) | `1.000` (OK) | `0.0550–0.0550` (OK) | `12.7 / 36.8 / 79.1°` (`0.00`) | `4.511 / 0.854°` = **`5.28×`** (**FAIL**) | `12.20×` (`120 fps` asli) | **5/6 PASS** |

---

## 3. Analisis Empiris Metrik Kontinuitas Lutut (`maks ÷ median ≤ 4,0×`)

1. **5 dari 6 metrik lulus sempurna pada seluruh 7 klip (`S2` dan `S3`):** kunci kaki `0.0000–0.0005` (100× lebih ketat dari `0.05`), pangsa kaki diam `1.000`, tinggi pergelangan terendah `0.0550–0.0550 m` (`dev = 0.0000 m`), `0.00` fraksi lutut tertahan `< 5°` (dibanding `0.30` pada prosedural), dan `0` pelanggaran NaN/rentang `0–150°`.
2. **Mengapa `maks ÷ median` pada 5 klip jalan tetap berada di `5,28× – 8,41×` (melewati ambang `≤ 4,0×`):**
   * Pengukuran langsung pada **sudut sendi lutut mentah di berkas `.bvh` asli (sebelum retargeting/IK apa pun)** menunjukkan bahwa aktor manusia asli sendiri sudah memiliki rasio `maks ÷ median = 4,52× – 6,93×` pada S2 (XSens 60 fps) dan `12,20× – 13,91×` pada S3 (CMU 120 fps).
   * Penyebab biomekaniknya: dalam siklus jalan manusia nyata, fase *stance* (~60% siklus) bergerak lambat sehingga menentukan **median** rendah, sementara fase *swing* (~40% siklus) mengayun cepat 4,5–7× lebih cepat dari median *stance*.
   * Pada `@240fps`, nilai absolut `maks |Δlutut|` semua klip impor (`2.06°–4.51°`) sudah jauh di bawah baseline prosedural (`9.28°`, `11.50×`), dan pada S3 rasio turun separuh dari `13.91×`/`12.20×` mentah menjadi `6.76×`/`5.28×`.
3. **Ambang M1 tidak diubah.** Keputusan menerima hasil ini untuk lanjut ke uji visual A/B buta di M2 (atau meninjau ulang definisi metrik kontinuitas) diserahkan penuh kepada owner pada **STOP-1**.

---

## 4. Hash SHA-256 Berkas Cache Lokal (`data/motion-cache/`, di-`.gitignore`)

* `s2/Frame_Cuts.csv` (`10,036` byte): `E3C1D2BEAB6486E083622CEF6A5402FE9B20EDC75A9963EA30675C67EC29EE82`
* `s2/Neutral_FW.bvh` (`5,504,825` byte): `2F28800BAA299547C42C257D1C926172542A1E69B46A3D3E6AA0ADED0E9B40F6`
* `s2/Neutral_ID.bvh` (`1,465,227` byte): `71AEAD2E3246BDB47A5B839CB3E60E0574E9A1A046C071CC147E2922A35F259F`
* `s2/Proud_FW.bvh` (`4,608,339` byte): `DDE403F6E8A64F1FF13689354D6B3E495C41C295FE364C620965BA98BEEB7DCA`
* `s2/Depressed_FW.bvh` (`6,781,802` byte): `16E5A44AE16FBF732A52DCA8E59D2A9B6EEB7BE9822AD5758402F73828088B66`
* `s3/07_01.bvh` (`241,649` byte): `F8D82EA6ED1AAB0CB7D9EE680F476B65471E2322E1DA84ADD8A8527A2CB0B9A2`
* `s3/77_02.bvh` (`705,155` byte): `D6EEF8F4AB182BEF1BB5DB0C46CBEC0261B81A63CE1720B8A19777B7E79887A9`
* `s3/07_12.bvh` (`202,212` byte): `704B63C1ECB291CDE10625D2CD6B90D8F77D14763BA9931233AB2DC02148A578`
